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
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver, Sender},
    },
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

use super::nv12_shader::ShaderNv12;

pub(crate) const ENCODE_TEXTURES: usize = 10;
const NVENC_BUFFERS: usize = 12;
const OUTPUT_DELAY: usize = NVENC_BUFFERS - 1;
const MINIMUM_API: u32 = (NVENCAPI_MAJOR_VERSION << 4) | NVENCAPI_MINOR_VERSION;
const KEY_FOR_ENCODER: u64 = 1;
const KEY_FOR_RENDERER: u64 = 0;
const INFINITE: u32 = u32::MAX;
const FINISH_LIMIT: Duration = Duration::from_secs(5);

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
    #[error("the picture belongs to another D3D11 device")]
    OtherDevice,
    #[error("nvEncodeAPI64.dll is not available")]
    Library,
    #[error("The NVIDIA driver supports NVENC API {0:#x}, older than 12.1")]
    DriverTooOld(u32),
    #[error("NVENC {call} failed with status {status}")]
    Call { call: &'static str, status: i32 },
    #[error("D3D11 for NVENC: {0}")]
    D3D11(#[from] windows::core::Error),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Encoded,
    Repeated,
    Dropped,
}

struct Api(NV_ENCODE_API_FUNCTION_LIST);

unsafe impl Send for Api {}

struct EncodeTexture {
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
}

#[derive(Clone, Copy)]
struct QueuedFrame {
    index: usize,
    pts: i64,
    count: u32,
    again: bool,
}

#[derive(Default)]
struct Queues {
    avail: VecDeque<usize>,
    released: Vec<bool>,
    queued: VecDeque<QueuedFrame>,
    stopping: bool,
}

struct Handoff {
    queues: Mutex<Queues>,
    posted: Condvar,
    #[cfg(test)]
    break_after: std::sync::atomic::AtomicUsize,
}

pub(crate) struct NativeNvenc {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    shader: ShaderNv12,
    textures: Vec<EncodeTexture>,
    handoff: Arc<Handoff>,
    packets: Receiver<Result<EncodedFrame, NativeNvencError>>,
    worker: Option<JoinHandle<()>>,
    header: Vec<u8>,
    interval: i64,
    repeated: u64,
    failure: Option<NativeNvencError>,
}

unsafe impl Send for NativeNvenc {}

impl NativeNvenc {
    pub(crate) fn new(
        device: &ID3D11Device,
        settings: NativeSettings,
        interval: i64,
    ) -> Result<Self, NativeNvencError> {
        let api = Api(load_api()?);
        let context = unsafe { device.GetImmediateContext() }?;
        let shader = ShaderNv12::new(device, (settings.width, settings.height))?;
        let mut textures = Vec::with_capacity(ENCODE_TEXTURES);
        let mut handles = Vec::with_capacity(ENCODE_TEXTURES);
        for _ in 0..ENCODE_TEXTURES {
            let texture = nv12_texture(
                device,
                settings,
                (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32,
            )?;
            let handle = unsafe { texture.cast::<IDXGIResource>()?.GetSharedHandle() }?;
            handles.push(handle.0 as isize);
            let mutex = texture.cast::<IDXGIKeyedMutex>()?;
            unsafe { mutex.AcquireSync(KEY_FOR_RENDERER, INFINITE) }?;
            textures.push(EncodeTexture { texture, mutex });
        }
        let handoff = Arc::new(Handoff {
            queues: Mutex::new(Queues {
                avail: (0..ENCODE_TEXTURES).collect(),
                released: vec![false; ENCODE_TEXTURES],
                ..Default::default()
            }),
            posted: Condvar::new(),
            #[cfg(test)]
            break_after: std::sync::atomic::AtomicUsize::new(usize::MAX),
        });
        let adapter = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter() }?;
        let adapter_raw = adapter.into_raw() as isize;
        let (packet_tx, packets) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker_handoff = handoff.clone();
        let worker = std::thread::Builder::new()
            .name("nvenc-native".into())
            .spawn(move || {
                let adapter = unsafe { IDXGIAdapter::from_raw(adapter_raw as *mut c_void) };
                let api = api;
                match Session::open(api.0, &adapter, settings, &handles) {
                    Ok(mut session) => {
                        let _ = ready_tx.send(Ok(session.header.clone()));
                        session.run(&worker_handoff, interval, packet_tx);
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
            encode_textures = ENCODE_TEXTURES,
            nvenc_buffers = NVENC_BUFFERS,
            output_delay = OUTPUT_DELAY,
            "Encoding with NVENC directly on its own D3D11 device, handing frames over like OBS"
        );
        Ok(Self {
            device: device.clone(),
            context,
            shader,
            textures,
            handoff,
            packets,
            worker: Some(worker),
            header,
            interval,
            repeated: 0,
            failure: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn break_after(&self, frames: usize) {
        self.handoff
            .break_after
            .store(frames, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn sequence_header(&self) -> &[u8] {
        &self.header
    }

    pub(crate) fn queue(
        &mut self,
        picture: &ID3D11Texture2D,
        pts: i64,
    ) -> Result<Queued, NativeNvencError> {
        if unsafe { picture.GetDevice() }? != self.device {
            return Err(NativeNvencError::OtherDevice);
        }
        let (index, released) = {
            let mut queues = self.lock();
            if queues.stopping {
                return Ok(Queued::Dropped);
            }
            let Some(index) = queues.avail.pop_front() else {
                return Ok(match queues.queued.back_mut() {
                    Some(last) => {
                        last.count += 1;
                        drop(queues);
                        self.handoff.posted.notify_one();
                        self.repeated += 1;
                        if self.repeated.is_power_of_two() {
                            tracing::warn!(
                                repeated = self.repeated,
                                "NVENC is behind; encoding the previous frame again like OBS"
                            );
                        }
                        Queued::Repeated
                    }
                    None => Queued::Dropped,
                });
            };
            (index, queues.released[index])
        };
        let target = &self.textures[index];
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { picture.GetDesc(&mut desc) };
        let converted = (|| -> Result<(), NativeNvencError> {
            if released {
                unsafe { target.mutex.AcquireSync(KEY_FOR_RENDERER, INFINITE) }?;
            }
            let result = self.shader.convert(
                picture,
                D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: desc.Width,
                    bottom: desc.Height,
                    back: 1,
                },
                &target.texture,
                0,
            );
            unsafe { target.mutex.ReleaseSync(KEY_FOR_ENCODER) }?;
            unsafe { self.context.Flush() };
            result.map_err(Into::into)
        })();
        let mut queues = self.lock();
        queues.released[index] = true;
        if let Err(error) = converted {
            queues.avail.push_back(index);
            queues.released[index] = false;
            return Err(error);
        }
        queues.queued.push_back(QueuedFrame {
            index,
            pts,
            count: 1,
            again: false,
        });
        drop(queues);
        self.handoff.posted.notify_one();
        Ok(Queued::Encoded)
    }

    pub(crate) fn ready(&mut self) -> Vec<EncodedFrame> {
        let mut ready = Vec::new();
        loop {
            match self.packets.try_recv() {
                Ok(Ok(packet)) => ready.push(packet),
                Ok(Err(error)) => {
                    self.failure.get_or_insert(error);
                }
                Err(mpsc::TryRecvError::Empty) => return ready,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.failure.get_or_insert(NativeNvencError::Stopped);
                    return ready;
                }
            }
        }
    }

    pub(crate) fn failure(&self) -> Option<&NativeNvencError> {
        self.failure.as_ref()
    }

    pub(crate) fn finish(&mut self) -> Vec<EncodedFrame> {
        self.stop();
        let deadline = std::time::Instant::now() + FINISH_LIMIT;
        let mut ready = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.packets.recv_timeout(left) {
                Ok(Ok(packet)) => ready.push(packet),
                Ok(Err(error)) => {
                    self.failure.get_or_insert(error);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    tracing::error!(
                        limit_secs = FINISH_LIMIT.as_secs(),
                        "NVENC did not finish in time; saving what it encoded"
                    );
                    self.worker.take();
                    return ready;
                }
            }
        }
        if self.failure.is_none() {
            while self
                .worker
                .as_ref()
                .is_some_and(|worker| !worker.is_finished())
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        if let Some(worker) = self.worker.take()
            && worker.is_finished()
        {
            let _ = worker.join();
        }
        ready
    }

    fn stop(&self) {
        self.lock().stopping = true;
        self.handoff.posted.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queues> {
        self.handoff
            .queues
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for NativeNvenc {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take()
            && worker.is_finished()
        {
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
    let texture: ID3D11Texture2D = texture.ok_or_else(windows::core::Error::from_thread)?;
    keep_resident(&texture);
    Ok(texture)
}

fn keep_resident(texture: &ID3D11Texture2D) {
    if let Ok(resource) = texture.cast::<IDXGIResource>() {
        let _ = unsafe {
            resource
                .SetEvictionPriority(windows::Win32::Graphics::Dxgi::DXGI_RESOURCE_PRIORITY_MAXIMUM)
        };
    }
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

struct Shared {
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
}

struct Input {
    texture: ID3D11Texture2D,
    registered: NV_ENC_REGISTERED_PTR,
    bitstream: NV_ENC_OUTPUT_PTR,
}

struct Pending {
    buffer: usize,
    mapped: NV_ENC_INPUT_PTR,
    pts: i64,
}

struct Session {
    api: NV_ENCODE_API_FUNCTION_LIST,
    encoder: *mut c_void,
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    shared: Vec<Shared>,
    inputs: Vec<Input>,
    next_buffer: usize,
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
        if let Ok(dxgi) = device.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>() {
            let _ = unsafe { dxgi.SetGPUThreadPriority(7) };
        }

        let mut session = Self {
            api,
            encoder: std::ptr::null_mut(),
            _device: device.clone(),
            context,
            shared: Vec::new(),
            inputs: Vec::new(),
            next_buffer: 0,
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
            let texture = shared.ok_or_else(windows::core::Error::from_thread)?;
            keep_resident(&texture);
            let mutex = texture.cast::<IDXGIKeyedMutex>()?;
            session.shared.push(Shared { texture, mutex });
        }
        for _ in 0..NVENC_BUFFERS {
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
        handoff: &Handoff,
        interval: i64,
        packets: Sender<Result<EncodedFrame, NativeNvencError>>,
    ) {
        loop {
            let frame = {
                let mut queues = handoff
                    .queues
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                loop {
                    if let Some(frame) = queues.queued.pop_front() {
                        break Some(frame);
                    }
                    if queues.stopping {
                        break None;
                    }
                    queues = handoff
                        .posted
                        .wait(queues)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            };
            let Some(frame) = frame else {
                break;
            };
            let key = if frame.again {
                KEY_FOR_RENDERER
            } else {
                KEY_FOR_ENCODER
            };
            #[cfg(test)]
            let broken = handoff
                .break_after
                .fetch_update(
                    std::sync::atomic::Ordering::Relaxed,
                    std::sync::atomic::Ordering::Relaxed,
                    |left| left.checked_sub(1),
                )
                .is_err();
            #[cfg(not(test))]
            let broken = false;
            let encoded = if broken {
                Err(NativeNvencError::Stopped)
            } else {
                self.encode(frame.index, key, frame.pts)
            };
            let result = encoded.and_then(|()| {
                if self.pending.len() >= OUTPUT_DELAY {
                    let encoded = self.collect()?;
                    let _ = packets.send(Ok(encoded));
                }
                Ok(())
            });
            if let Err(error) = result {
                tracing::error!(%error, "NVENC could not encode a frame");
                let _ = packets.send(Err(error));
                return;
            }
            {
                let mut queues = handoff
                    .queues
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if frame.count > 1 {
                    queues.queued.push_front(QueuedFrame {
                        index: frame.index,
                        pts: frame.pts + interval,
                        count: frame.count - 1,
                        again: true,
                    });
                } else {
                    queues.avail.push_back(frame.index);
                }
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

    fn encode(&mut self, index: usize, key: u64, pts: i64) -> Result<(), NativeNvencError> {
        let started = std::time::Instant::now();
        let buffer = self.next_buffer;
        self.next_buffer = (self.next_buffer + 1) % NVENC_BUFFERS;
        let shared = &self.shared[index];
        let input = &self.inputs[buffer];
        unsafe {
            shared.mutex.AcquireSync(key, INFINITE)?;
            slow_step("taking a frame from the renderer", started);
            self.context.CopyResource(&input.texture, &shared.texture);
            shared.mutex.ReleaseSync(KEY_FOR_RENDERER)?;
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
            buffer,
            mapped: map.mappedResource,
            pts,
        });
        Ok(())
    }

    fn collect(&mut self) -> Result<EncodedFrame, NativeNvencError> {
        let pending = self.pending.pop_front().ok_or(NativeNvencError::Stopped)?;
        let input = &self.inputs[pending.buffer];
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
