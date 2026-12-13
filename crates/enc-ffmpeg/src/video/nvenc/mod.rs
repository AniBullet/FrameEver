#[allow(
    dead_code,
    unused_imports,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    clippy::all
)]
mod sys;

use std::{
    collections::VecDeque,
    ffi::c_void,
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
    time::Duration,
};

use sys::*;
use windows::{
    Win32::{
        Foundation::{HANDLE, HMODULE},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
            },
            Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC},
            Dxgi::{IDXGIAdapter, IDXGIDevice, IDXGIKeyedMutex, IDXGIResource},
        },
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
    core::{Interface, s, w},
};

pub(crate) const SLOTS: usize = 16;
const OUTPUT_DELAY: usize = 8;
const MINIMUM_API: u32 = (NVENCAPI_MAJOR_VERSION << 4) | NVENCAPI_MINOR_VERSION;
const KEY_FOR_ENCODER: u64 = 1;
const KEY_FOR_CONVERTER: u64 = 0;
const HANDOVER_TIMEOUT_MS: u32 = 0;

const H264: GUID = GUID {
    Data1: 0x6bc82762,
    Data2: 0x4e63,
    Data3: 0x4ca4,
    Data4: [0xaa, 0x85, 0x1e, 0x50, 0xf3, 0x21, 0xf6, 0xbf],
};
const HIGH_PROFILE: GUID = GUID {
    Data1: 0xe7cbc309,
    Data2: 0x4f7a,
    Data3: 0x4b89,
    Data4: [0xaf, 0x2a, 0xd5, 0x37, 0xc9, 0x2b, 0xe3, 0x10],
};
const PRESET_P4: GUID = GUID {
    Data1: 0x90a7b826,
    Data2: 0xdf06,
    Data3: 0x4862,
    Data4: [0xb9, 0xd2, 0xcd, 0x6d, 0x73, 0xa0, 0x86, 0x81],
};

#[derive(thiserror::Error, Debug)]
pub enum NativeNvencError {
    #[error("nvEncodeAPI64.dll is not available")]
    Library,
    #[error("The NVIDIA driver supports NVENC API {0:#x}, older than 12.1")]
    DriverTooOld(u32),
    #[error("NVENC {call} failed with status {status}")]
    Call { call: &'static str, status: i32 },
    #[error("D3D11 for NVENC: {0}")]
    D3D11(#[from] windows::core::Error),
    #[error("Every NVENC frame slot is still waiting to be encoded")]
    SlotBusy,
    #[error("The NVENC encoder thread stopped")]
    Stopped,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub gop: u32,
}

#[derive(Debug)]
pub(crate) struct EncodedFrame {
    pub data: Vec<u8>,
    pub pts: i64,
    pub keyframe: bool,
}

struct Api(NV_ENCODE_API_FUNCTION_LIST);

unsafe impl Send for Api {}

enum Job {
    Frame { slot: usize, pts: i64 },
    End,
}

struct SharedSlot {
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
}

pub(crate) struct NativeNvenc {
    context: ID3D11DeviceContext,
    slots: Vec<SharedSlot>,
    next: usize,
    jobs: Sender<Job>,
    packets: Receiver<Result<EncodedFrame, NativeNvencError>>,
    worker: Option<JoinHandle<()>>,
    header: Vec<u8>,
    submitted: u64,
}

unsafe impl Send for NativeNvenc {}

impl NativeNvenc {
    pub(crate) fn new(
        device: &ID3D11Device,
        settings: NativeSettings,
    ) -> Result<Self, NativeNvencError> {
        let api = Api(load_api()?);
        let context = unsafe { device.GetImmediateContext() }?;
        let mut slots = Vec::with_capacity(SLOTS);
        let mut handles = Vec::with_capacity(SLOTS);
        for _ in 0..SLOTS {
            let texture = nv12_texture(
                device,
                settings,
                (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32,
            )?;
            let handle = unsafe { texture.cast::<IDXGIResource>()?.GetSharedHandle() }?;
            handles.push(handle.0 as isize);
            let mutex = texture.cast::<IDXGIKeyedMutex>()?;
            slots.push(SharedSlot { texture, mutex });
        }
        let adapter = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter() }?;
        let adapter_raw = adapter.into_raw() as isize;
        let (jobs, job_rx) = mpsc::channel();
        let (packet_tx, packets) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("nvenc-native".into())
            .spawn(move || {
                let adapter = unsafe { IDXGIAdapter::from_raw(adapter_raw as *mut c_void) };
                let api = api;
                let session = Session::open(api.0, &adapter, settings, &handles);
                match session {
                    Ok(mut session) => {
                        let _ = ready_tx.send(Ok(session.header.clone()));
                        session.run(job_rx, packet_tx);
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                    }
                }
            })
            .map_err(|_| NativeNvencError::Stopped)?;
        let header = match ready_rx.recv() {
            Ok(Ok(header)) => header,
            Ok(Err(error)) => {
                let _ = worker.join();
                return Err(error);
            }
            Err(_) => return Err(NativeNvencError::Stopped),
        };
        tracing::info!(
            width = settings.width,
            height = settings.height,
            fps = settings.fps,
            bitrate = settings.bitrate,
            slots = SLOTS,
            output_delay = OUTPUT_DELAY,
            "Encoding with NVENC directly on its own D3D11 device"
        );
        Ok(Self {
            context,
            slots,
            next: 0,
            jobs,
            packets,
            worker: Some(worker),
            header,
            submitted: 0,
        })
    }

    pub(crate) fn sequence_header(&self) -> &[u8] {
        &self.header
    }

    pub(crate) fn submit(
        &mut self,
        nv12: &ID3D11Texture2D,
        index: u32,
        pts: i64,
    ) -> Result<(), NativeNvencError> {
        let slot = self.next;
        self.next = (self.next + 1) % SLOTS;
        let shared = &self.slots[slot];
        let acquired = unsafe {
            (Interface::vtable(&shared.mutex).AcquireSync)(
                shared.mutex.as_raw(),
                KEY_FOR_CONVERTER,
                HANDOVER_TIMEOUT_MS,
            )
        };
        if acquired.is_err() {
            return Err(windows::core::Error::from_hresult(acquired).into());
        }
        if acquired.0 != 0 {
            return Err(NativeNvencError::SlotBusy);
        }
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            shared.texture.GetDesc(&mut desc);
            self.context.CopySubresourceRegion(
                &shared.texture,
                0,
                0,
                0,
                0,
                nv12,
                index,
                Some(&D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: desc.Width,
                    bottom: desc.Height,
                    back: 1,
                }),
            );
            shared.mutex.ReleaseSync(KEY_FOR_ENCODER)?;
            self.context.Flush();
        }
        self.submitted += 1;
        self.jobs
            .send(Job::Frame { slot, pts })
            .map_err(|_| NativeNvencError::Stopped)
    }

    pub(crate) fn ready(&mut self) -> Result<Vec<EncodedFrame>, NativeNvencError> {
        let mut ready = Vec::new();
        while let Ok(packet) = self.packets.try_recv() {
            ready.push(packet?);
        }
        Ok(ready)
    }

    pub(crate) fn finish(&mut self) -> Result<Vec<EncodedFrame>, NativeNvencError> {
        let _ = self.jobs.send(Job::End);
        let mut ready = Vec::new();
        while let Ok(packet) = self.packets.recv_timeout(Duration::from_secs(10)) {
            ready.push(packet?);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        Ok(ready)
    }
}

impl Drop for NativeNvenc {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::End);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn nv12_texture(
    device: &ID3D11Device,
    settings: NativeSettings,
    bind: u32,
    misc: u32,
) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: settings.width,
        Height: settings.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        CPUAccessFlags: 0,
        MiscFlags: misc,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    texture.ok_or_else(windows::core::Error::from_thread)
}

fn version(struct_version: u32) -> u32 {
    NVENCAPI_VERSION | (struct_version << 16) | (0x7 << 28)
}

fn check(call: &'static str, status: NVENCSTATUS) -> Result<(), NativeNvencError> {
    if status == NV_ENC_SUCCESS {
        Ok(())
    } else {
        Err(NativeNvencError::Call {
            call,
            status: status as i32,
        })
    }
}

fn load_api() -> Result<NV_ENCODE_API_FUNCTION_LIST, NativeNvencError> {
    type CreateInstance = unsafe extern "C" fn(*mut NV_ENCODE_API_FUNCTION_LIST) -> NVENCSTATUS;
    type MaxVersion = unsafe extern "C" fn(*mut u32) -> NVENCSTATUS;
    let module: HMODULE =
        unsafe { LoadLibraryW(w!("nvEncodeAPI64.dll")) }.map_err(|_| NativeNvencError::Library)?;
    let max_version = unsafe { GetProcAddress(module, s!("NvEncodeAPIGetMaxSupportedVersion")) }
        .ok_or(NativeNvencError::Library)?;
    let create = unsafe { GetProcAddress(module, s!("NvEncodeAPICreateInstance")) }
        .ok_or(NativeNvencError::Library)?;
    let max_version: MaxVersion = unsafe { std::mem::transmute(max_version) };
    let create: CreateInstance = unsafe { std::mem::transmute(create) };
    let mut supported = 0;
    check("NvEncodeAPIGetMaxSupportedVersion", unsafe {
        max_version(&mut supported)
    })?;
    if supported < MINIMUM_API {
        return Err(NativeNvencError::DriverTooOld(supported));
    }
    let mut api = NV_ENCODE_API_FUNCTION_LIST {
        version: version(2),
        ..Default::default()
    };
    check("NvEncodeAPICreateInstance", unsafe { create(&mut api) })?;
    Ok(api)
}

struct Input {
    shared: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
    texture: ID3D11Texture2D,
    registered: NV_ENC_REGISTERED_PTR,
    bitstream: NV_ENC_OUTPUT_PTR,
}

struct Pending {
    slot: usize,
    mapped: NV_ENC_INPUT_PTR,
    pts: i64,
}

struct Session {
    api: NV_ENCODE_API_FUNCTION_LIST,
    encoder: *mut c_void,
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    inputs: Vec<Input>,
    pending: VecDeque<Pending>,
    settings: NativeSettings,
    header: Vec<u8>,
    frame_index: u32,
}

impl Session {
    fn open(
        api: NV_ENCODE_API_FUNCTION_LIST,
        adapter: &IDXGIAdapter,
        settings: NativeSettings,
        shared_handles: &[isize],
    ) -> Result<Self, NativeNvencError> {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }?;
        let device: ID3D11Device = device.ok_or_else(windows::core::Error::from_thread)?;
        let context: ID3D11DeviceContext = context.ok_or_else(windows::core::Error::from_thread)?;
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = multithread.SetMultithreadProtected(true);
            }
        }

        let mut session = Self {
            api,
            encoder: std::ptr::null_mut(),
            _device: device.clone(),
            context,
            inputs: Vec::new(),
            pending: VecDeque::new(),
            settings,
            header: Vec::new(),
            frame_index: 0,
        };
        let mut open = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS {
            version: version(1),
            deviceType: NV_ENC_DEVICE_TYPE_DIRECTX,
            device: device.as_raw(),
            apiVersion: NVENCAPI_VERSION,
            ..Default::default()
        };
        check("nvEncOpenEncodeSessionEx", unsafe {
            (session.api.nvEncOpenEncodeSessionEx.unwrap())(&mut open, &mut session.encoder)
        })?;

        let mut preset = NV_ENC_PRESET_CONFIG {
            version: version(4) | (1 << 31),
            presetCfg: NV_ENC_CONFIG {
                version: version(8) | (1 << 31),
                ..Default::default()
            },
            ..Default::default()
        };
        check("nvEncGetEncodePresetConfigEx", unsafe {
            (session.api.nvEncGetEncodePresetConfigEx.unwrap())(
                session.encoder,
                H264,
                PRESET_P4,
                NV_ENC_TUNING_INFO_HIGH_QUALITY,
                &mut preset,
            )
        })?;
        let mut config = preset.presetCfg;
        config.version = version(8) | (1 << 31);
        config.profileGUID = HIGH_PROFILE;
        config.gopLength = settings.gop;
        config.frameIntervalP = 1;
        config.rcParams.version = version(1);
        config.rcParams.rateControlMode = NV_ENC_PARAMS_RC_VBR;
        config.rcParams.averageBitRate = settings.bitrate;
        config.rcParams.maxBitRate = settings.bitrate.saturating_mul(3) / 2;
        config.rcParams.vbvBufferSize = settings.bitrate;
        config.rcParams.set_enableAQ(1);
        unsafe {
            let h264 = &mut config.encodeCodecConfig.h264Config;
            h264.idrPeriod = settings.gop;
            h264.set_repeatSPSPPS(1);
            h264.h264VUIParameters.videoSignalTypePresentFlag = 1;
            h264.h264VUIParameters.videoFullRangeFlag = 0;
            h264.h264VUIParameters.colourDescriptionPresentFlag = 1;
            h264.h264VUIParameters.colourPrimaries = 1;
            h264.h264VUIParameters.transferCharacteristics = 1;
            h264.h264VUIParameters.colourMatrix = 1;
        }
        let mut init = NV_ENC_INITIALIZE_PARAMS {
            version: version(6) | (1 << 31),
            encodeGUID: H264,
            presetGUID: PRESET_P4,
            encodeWidth: settings.width,
            encodeHeight: settings.height,
            darWidth: settings.width,
            darHeight: settings.height,
            frameRateNum: settings.fps,
            frameRateDen: 1,
            enablePTD: 1,
            encodeConfig: &mut config,
            maxEncodeWidth: settings.width,
            maxEncodeHeight: settings.height,
            tuningInfo: NV_ENC_TUNING_INFO_HIGH_QUALITY,
            ..Default::default()
        };
        check("nvEncInitializeEncoder", unsafe {
            (session.api.nvEncInitializeEncoder.unwrap())(session.encoder, &mut init)
        })?;

        for handle in shared_handles {
            let mut shared: Option<ID3D11Texture2D> = None;
            unsafe { device.OpenSharedResource(HANDLE(*handle as *mut c_void), &mut shared) }?;
            let shared = shared.ok_or_else(windows::core::Error::from_thread)?;
            let mutex = shared.cast::<IDXGIKeyedMutex>()?;
            let texture = nv12_texture(&device, settings, D3D11_BIND_RENDER_TARGET.0 as u32, 0)?;
            let mut register = NV_ENC_REGISTER_RESOURCE {
                version: version(4),
                resourceType: NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX,
                width: settings.width,
                height: settings.height,
                resourceToRegister: texture.as_raw(),
                bufferFormat: NV_ENC_BUFFER_FORMAT_NV12,
                bufferUsage: NV_ENC_INPUT_IMAGE,
                ..Default::default()
            };
            check("nvEncRegisterResource", unsafe {
                (session.api.nvEncRegisterResource.unwrap())(session.encoder, &mut register)
            })?;
            let mut bitstream = NV_ENC_CREATE_BITSTREAM_BUFFER {
                version: version(1),
                ..Default::default()
            };
            check("nvEncCreateBitstreamBuffer", unsafe {
                (session.api.nvEncCreateBitstreamBuffer.unwrap())(session.encoder, &mut bitstream)
            })?;
            session.inputs.push(Input {
                shared,
                mutex,
                texture,
                registered: register.registeredResource,
                bitstream: bitstream.bitstreamBuffer,
            });
        }

        let mut header = vec![0u8; 1024];
        let mut size = 0u32;
        let mut payload = NV_ENC_SEQUENCE_PARAM_PAYLOAD {
            version: version(1),
            inBufferSize: header.len() as u32,
            spsppsBuffer: header.as_mut_ptr().cast(),
            outSPSPPSPayloadSize: &mut size,
            ..Default::default()
        };
        check("nvEncGetSequenceParams", unsafe {
            (session.api.nvEncGetSequenceParams.unwrap())(session.encoder, &mut payload)
        })?;
        header.truncate(size as usize);
        session.header = header;
        Ok(session)
    }

    fn run(
        &mut self,
        jobs: Receiver<Job>,
        packets: Sender<Result<EncodedFrame, NativeNvencError>>,
    ) {
        while let Ok(Job::Frame { slot, pts }) = jobs.recv() {
            let result = self.encode(slot, pts).and_then(|()| {
                while self.pending.len() > OUTPUT_DELAY {
                    let frame = self.collect()?;
                    let _ = packets.send(Ok(frame));
                }
                Ok(())
            });
            if let Err(error) = result {
                tracing::error!(%error, "NVENC could not encode a frame");
                let _ = packets.send(Err(error));
                return;
            }
        }
        let mut end = NV_ENC_PIC_PARAMS {
            version: version(6) | (1 << 31),
            encodePicFlags: NV_ENC_PIC_FLAG_EOS as u32,
            ..Default::default()
        };
        let _ = unsafe { (self.api.nvEncEncodePicture.unwrap())(self.encoder, &mut end) };
        while !self.pending.is_empty() {
            match self.collect() {
                Ok(frame) => {
                    let _ = packets.send(Ok(frame));
                }
                Err(error) => {
                    let _ = packets.send(Err(error));
                    return;
                }
            }
        }
    }

    fn encode(&mut self, slot: usize, pts: i64) -> Result<(), NativeNvencError> {
        let started = std::time::Instant::now();
        let input = &self.inputs[slot];
        unsafe {
            input.mutex.AcquireSync(KEY_FOR_ENCODER, u32::MAX)?;
            slow_step("taking a frame from the converter", started);
            self.context.CopyResource(&input.texture, &input.shared);
            input.mutex.ReleaseSync(KEY_FOR_CONVERTER)?;
        }
        let mut map = NV_ENC_MAP_INPUT_RESOURCE {
            version: version(4),
            registeredResource: input.registered,
            ..Default::default()
        };
        check("nvEncMapInputResource", unsafe {
            (self.api.nvEncMapInputResource.unwrap())(self.encoder, &mut map)
        })?;
        let mut picture = NV_ENC_PIC_PARAMS {
            version: version(6) | (1 << 31),
            inputWidth: self.settings.width,
            inputHeight: self.settings.height,
            inputPitch: 0,
            frameIdx: self.frame_index,
            inputTimeStamp: pts as u64,
            inputBuffer: map.mappedResource,
            outputBitstream: input.bitstream,
            bufferFmt: map.mappedBufferFmt,
            pictureStruct: NV_ENC_PIC_STRUCT_FRAME,
            ..Default::default()
        };
        self.frame_index = self.frame_index.wrapping_add(1);
        let encoding = std::time::Instant::now();
        let status = unsafe { (self.api.nvEncEncodePicture.unwrap())(self.encoder, &mut picture) };
        slow_step("nvEncEncodePicture", encoding);
        if status != NV_ENC_SUCCESS && status != NV_ENC_ERR_NEED_MORE_INPUT {
            unsafe {
                (self.api.nvEncUnmapInputResource.unwrap())(self.encoder, map.mappedResource)
            };
            return check("nvEncEncodePicture", status);
        }
        self.pending.push_back(Pending {
            slot,
            mapped: map.mappedResource,
            pts,
        });
        Ok(())
    }

    fn collect(&mut self) -> Result<EncodedFrame, NativeNvencError> {
        let pending = self.pending.pop_front().ok_or(NativeNvencError::Stopped)?;
        let input = &self.inputs[pending.slot];
        let mut lock = NV_ENC_LOCK_BITSTREAM {
            version: version(1) | (1 << 31),
            outputBitstream: input.bitstream,
            ..Default::default()
        };
        let locking = std::time::Instant::now();
        let locked = check("nvEncLockBitstream", unsafe {
            (self.api.nvEncLockBitstream.unwrap())(self.encoder, &mut lock)
        });
        slow_step("nvEncLockBitstream", locking);
        let frame = locked.map(|()| {
            let data = unsafe {
                std::slice::from_raw_parts(
                    lock.bitstreamBufferPtr as *const u8,
                    lock.bitstreamSizeInBytes as usize,
                )
            }
            .to_vec();
            unsafe { (self.api.nvEncUnlockBitstream.unwrap())(self.encoder, input.bitstream) };
            EncodedFrame {
                data,
                pts: pending.pts,
                keyframe: lock.pictureType == NV_ENC_PIC_TYPE_IDR
                    || lock.pictureType == NV_ENC_PIC_TYPE_I,
            }
        });
        unsafe { (self.api.nvEncUnmapInputResource.unwrap())(self.encoder, pending.mapped) };
        frame
    }
}

fn slow_step(step: &str, started: std::time::Instant) {
    let elapsed_ms = started.elapsed().as_millis();
    if elapsed_ms > 50 {
        tracing::warn!(step, elapsed_ms, "A direct NVENC step was slow");
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.encoder.is_null() {
            return;
        }
        while let Some(pending) = self.pending.pop_front() {
            unsafe { (self.api.nvEncUnmapInputResource.unwrap())(self.encoder, pending.mapped) };
        }
        for input in self.inputs.drain(..) {
            unsafe {
                (self.api.nvEncUnregisterResource.unwrap())(self.encoder, input.registered);
                (self.api.nvEncDestroyBitstreamBuffer.unwrap())(self.encoder, input.bitstream);
            }
        }
        unsafe { (self.api.nvEncDestroyEncoder.unwrap())(self.encoder) };
    }
}
