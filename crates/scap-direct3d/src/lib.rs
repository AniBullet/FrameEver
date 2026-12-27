#![cfg(windows)]

mod bridge;
mod cursor;
mod duplication;

pub use cursor::LayerPainter;
pub use duplication::DuplicationCapturer;
mod fit;
mod windows_version;

pub use fit::{Placement, ResizedRegion, fitted};

pub use windows_version::WindowsVersion;

use std::{
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::RecvError,
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::{Metadata::ApiInformation, TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ,
                D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
                ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
            },
            Dxgi::{
                Common::{
                    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_SAMPLE_DESC,
                },
                DXGI_ERROR_UNSUPPORTED, IDXGIDevice,
            },
        },
        System::WinRT::Direct3D11::{
            CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
        },
    },
    core::{HSTRING, IInspectable, Interface},
};

#[derive(Default, Clone, Copy, Debug)]
#[repr(i32)]
pub enum PixelFormat {
    #[default]
    R8G8B8A8Unorm,
    B8G8R8A8Unorm,
}

impl PixelFormat {
    pub fn as_directx(&self) -> DirectXPixelFormat {
        match self {
            Self::R8G8B8A8Unorm => DirectXPixelFormat::R8G8B8A8UIntNormalized,
            Self::B8G8R8A8Unorm => DirectXPixelFormat::B8G8R8A8UIntNormalized,
        }
    }

    pub fn as_dxgi(&self) -> DXGI_FORMAT {
        match self {
            Self::R8G8B8A8Unorm => DXGI_FORMAT_R8G8B8A8_UNORM,
            Self::B8G8R8A8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
        }
    }
}

const STAGING_POOL_SIZE: usize = 3;

struct CallbackActivity {
    active: Mutex<usize>,
    idle: Condvar,
}

impl CallbackActivity {
    fn new() -> Self {
        Self {
            active: Mutex::new(0),
            idle: Condvar::new(),
        }
    }

    fn enter(self: &Arc<Self>) -> CallbackActivityGuard {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active += 1;

        CallbackActivityGuard {
            activity: self.clone(),
        }
    }

    fn leave(&self) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if *active > 0 {
            *active -= 1;
        }

        if *active == 0 {
            self.idle.notify_all();
        }
    }

    fn wait_idle(&self, timeout: Duration) {
        let started = Instant::now();
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        while *active > 0 {
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                break;
            }

            match self.idle.wait_timeout(active, remaining) {
                Ok((next_guard, wait_result)) => {
                    active = next_guard;
                    if wait_result.timed_out() {
                        break;
                    }
                }
                Err(poisoned) => {
                    let (next_guard, _) = poisoned.into_inner();
                    active = next_guard;
                }
            }
        }
    }
}

struct CallbackActivityGuard {
    activity: Arc<CallbackActivity>,
}

impl Drop for CallbackActivityGuard {
    fn drop(&mut self) {
        self.activity.leave();
    }
}

struct PooledStagingTexture {
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
}

struct RecyclePool<T> {
    free: Mutex<Vec<T>>,
}

impl<T> Default for RecyclePool<T> {
    fn default() -> Self {
        Self {
            free: Mutex::new(Vec::new()),
        }
    }
}

impl<T> RecyclePool<T> {
    fn take<E>(&self, create: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let free = self
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        match free {
            Some(item) => Ok(item),
            None => create(),
        }
    }

    fn give(&self, item: T) {
        self.free
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(item);
    }
}

pub struct StagingTexturePool {
    textures: Mutex<Vec<PooledStagingTexture>>,
    d3d_device: ID3D11Device,
    pixel_format: PixelFormat,
    next_index: AtomicUsize,
}

impl StagingTexturePool {
    pub fn new(d3d_device: ID3D11Device, pixel_format: PixelFormat) -> Self {
        Self {
            textures: Mutex::new(Vec::with_capacity(STAGING_POOL_SIZE)),
            d3d_device,
            pixel_format,
            next_index: AtomicUsize::new(0),
        }
    }

    fn get_or_create_texture(
        &self,
        width: u32,
        height: u32,
    ) -> windows::core::Result<ID3D11Texture2D> {
        let mut textures = self
            .textures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let index = self.next_index.fetch_add(1, Ordering::Relaxed) % STAGING_POOL_SIZE;

        if let Some(pooled) = textures.get(index)
            && pooled.width == width
            && pooled.height == height
        {
            return Ok(pooled.texture.clone());
        }

        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: self.pixel_format.as_dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };

        let mut texture = None;
        unsafe {
            self.d3d_device
                .CreateTexture2D(&texture_desc, None, Some(&mut texture))?;
        };

        let texture = texture.ok_or_else(windows::core::Error::from_thread)?;

        if index < textures.len() {
            textures[index] = PooledStagingTexture {
                texture: texture.clone(),
                width,
                height,
            };
        } else {
            textures.push(PooledStagingTexture {
                texture: texture.clone(),
                width,
                height,
            });
        }

        Ok(texture)
    }
}

pub fn is_supported() -> windows::core::Result<bool> {
    Ok(ApiInformation::IsApiContractPresentByMajor(
        &HSTRING::from("Windows.Foundation.UniversalApiContract"),
        8,
    )? && GraphicsCaptureSession::IsSupported()?)
}

fn create_d3d_device_with_type(
    driver_type: D3D_DRIVER_TYPE,
    flags: D3D11_CREATE_DEVICE_FLAG,
    device: *mut Option<ID3D11Device>,
) -> windows::core::Result<()> {
    unsafe {
        D3D11CreateDevice(
            None,
            driver_type,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(device),
            None,
            None,
        )
    }
}

fn create_d3d_device_on_pinned_adapter(
    flags: D3D11_CREATE_DEVICE_FLAG,
    device: *mut Option<ID3D11Device>,
) -> Result<String, String> {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;

    let selected = frameever_d3d_adapter::select_capture_adapter(None)?;

    unsafe {
        D3D11CreateDevice(
            Some(&selected.adapter),
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(device),
            None,
            None,
        )
        .map_err(|e| {
            format!(
                "D3D11CreateDevice failed on '{}': {e:?}",
                selected.description
            )
        })?;
    }

    Ok(selected.description)
}

fn create_d3d_device_with_warp_fallback() -> windows::core::Result<(ID3D11Device, bool)> {
    let mut device = None;
    let flags = D3D11_CREATE_DEVICE_FLAG::default();

    match create_d3d_device_on_pinned_adapter(flags, &mut device) {
        Ok(description) => {
            tracing::info!(
                adapter = %description,
                "scap-direct3d: D3D11 device created on pinned hardware adapter"
            );
            let device = device.ok_or_else(windows::core::Error::from_thread)?;
            return Ok((device, false));
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "scap-direct3d: pinned-adapter device creation failed, attempting default-hardware path"
            );
        }
    }

    let result = create_d3d_device_with_type(D3D_DRIVER_TYPE_HARDWARE, flags, &mut device);

    match result {
        Ok(()) => Ok((device.ok_or_else(windows::core::Error::from_thread)?, false)),
        Err(e) if e.code() == DXGI_ERROR_UNSUPPORTED => {
            tracing::info!("Hardware D3D11 device unavailable, attempting WARP fallback");
            create_d3d_device_with_type(D3D_DRIVER_TYPE_WARP, flags, &mut device)?;
            Ok((device.ok_or_else(windows::core::Error::from_thread)?, true))
        }
        Err(e) => Err(e),
    }
}

#[derive(Clone, Default, Debug)]
pub struct Settings {
    pub is_border_required: Option<bool>,
    pub is_cursor_capture_enabled: Option<bool>,
    pub min_update_interval: Option<Duration>,
    pub pixel_format: PixelFormat,
    pub crop: Option<D3D11_BOX>,
    pub fps: Option<u32>,
    pub own_capture_device: bool,
    pub resized: Option<ResizedRegion>,
}

impl Settings {
    pub fn can_is_border_required() -> windows::core::Result<bool> {
        ApiInformation::IsPropertyPresent(
            &HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession"),
            &HSTRING::from("IsBorderRequired"),
        )
    }

    pub fn can_is_cursor_capture_enabled() -> windows::core::Result<bool> {
        ApiInformation::IsPropertyPresent(
            &HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession"),
            &HSTRING::from("IsCursorCaptureEnabled"),
        )
    }

    pub fn can_min_update_interval() -> windows::core::Result<bool> {
        ApiInformation::IsPropertyPresent(
            &HSTRING::from("Windows.Graphics.Capture.GraphicsCaptureSession"),
            &HSTRING::from("MinUpdateInterval"),
        )
    }
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum NewCapturerError {
    #[error("Screen capture requires Windows 10 version 1903 (build 18362) or later")]
    WindowsVersionTooOld,
    #[error(
        "Windows Graphics Capture API is disabled or unavailable. This may be due to group policy or missing system components."
    )]
    GraphicsCaptureDisabled,
    #[error("NotSupported")]
    NotSupported,
    #[error("BorderNotSupported")]
    BorderNotSupported,
    #[error("CursorNotSupported")]
    CursorNotSupported,
    #[error("UpdateIntervalNotSupported")]
    UpdateIntervalNotSupported,
    #[error("CreateDevice: {0}")]
    CreateDevice(windows::core::Error),
    #[error("CreateDevice: {0}")]
    Context(windows::core::Error),
    #[error("Direct3DDevice: {0}")]
    Direct3DDevice(windows::core::Error),
    #[error("CreateDevice: {0}")]
    ItemSize(windows::core::Error),
    #[error("FramePool: {0}")]
    FramePool(windows::core::Error),
    #[error("CaptureSession: {0}")]
    CaptureSession(windows::core::Error),
    #[error("CropTexture: {0}")]
    CropTexture(windows::core::Error),
    #[error("RegisterFrameArrived: {0}")]
    RegisterFrameArrived(windows::core::Error),
    #[error("RegisterClosed: {0}")]
    RegisterClosed(windows::core::Error),
    #[error("RecvTimeout")]
    RecvTimeout(#[from] RecvError),
    #[error("Other: {0}")]
    Other(#[from] windows::core::Error),
}

struct PoolDevice(IDirect3DDevice);

unsafe impl Send for PoolDevice {}

impl PoolDevice {
    fn get(&self) -> &IDirect3DDevice {
        &self.0
    }
}

pub struct Capturer {
    settings: Settings,
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    session: GraphicsCaptureSession,
    frame_pool: Direct3D11CaptureFramePool,
    frame_arrived_token: i64,
    stop_flag: Arc<AtomicBool>,
    callback_activity: Arc<CallbackActivity>,
    is_using_warp: bool,
}

impl Capturer {
    pub fn new(
        item: GraphicsCaptureItem,
        settings: Settings,
        callback: impl FnMut(Frame) -> windows::core::Result<()> + Send + 'static,
        closed_callback: impl FnMut() -> windows::core::Result<()> + Send + 'static,
        d3d_device: Option<ID3D11Device>,
    ) -> Result<Capturer, NewCapturerError> {
        Self::new_with_admission(
            item,
            settings,
            |_| true,
            callback,
            closed_callback,
            d3d_device,
        )
    }

    pub fn new_with_admission(
        item: GraphicsCaptureItem,
        settings: Settings,
        admit: impl FnMut(TimeSpan) -> bool + Send + 'static,
        callback: impl FnMut(Frame) -> windows::core::Result<()> + Send + 'static,
        closed_callback: impl FnMut() -> windows::core::Result<()> + Send + 'static,
        d3d_device: Option<ID3D11Device>,
    ) -> Result<Capturer, NewCapturerError> {
        if let Some(version) = WindowsVersion::detect() {
            tracing::debug!(
                version = %version.display_name(),
                meets_requirements = version.meets_minimum_requirements(),
                "Initializing screen capture"
            );

            if !version.meets_minimum_requirements() {
                tracing::error!(
                    version = %version.display_name(),
                    required = "Windows 10 version 1903 (build 18362)",
                    "Windows version does not meet minimum requirements"
                );
                return Err(NewCapturerError::WindowsVersionTooOld);
            }
        }

        let api_present = ApiInformation::IsApiContractPresentByMajor(
            &HSTRING::from("Windows.Foundation.UniversalApiContract"),
            8,
        )
        .unwrap_or(false);

        if !api_present {
            return Err(NewCapturerError::WindowsVersionTooOld);
        }

        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(NewCapturerError::GraphicsCaptureDisabled);
        }

        if settings.is_border_required.is_some() && !Settings::can_is_border_required()? {
            return Err(NewCapturerError::BorderNotSupported);
        }

        if settings.is_cursor_capture_enabled.is_some()
            && !Settings::can_is_cursor_capture_enabled()?
        {
            return Err(NewCapturerError::CursorNotSupported);
        }

        if settings.min_update_interval.is_some() && !Settings::can_min_update_interval()? {
            return Err(NewCapturerError::UpdateIntervalNotSupported);
        }

        let shares_consumer_device = d3d_device.is_some();
        let (d3d_device, is_using_warp) = if let Some(device) = d3d_device {
            (device, false)
        } else {
            create_d3d_device_with_warp_fallback().map_err(NewCapturerError::CreateDevice)?
        };

        let (d3d_device, d3d_context) = Some(d3d_device)
            .map(|d| unsafe { d.GetImmediateContext() }.map(|v| (d, v)))
            .transpose()
            .map_err(NewCapturerError::Context)?
            .unwrap();

        if let Ok(multithread) = d3d_device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = multithread.SetMultithreadProtected(true);
            }
        }

        let staging_pool = Arc::new(StagingTexturePool::new(
            d3d_device.clone(),
            settings.pixel_format,
        ));

        let item = item.clone();
        let settings = settings.clone();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let callback_activity = Arc::new(CallbackActivity::new());
        let callback = Mutex::new(callback);
        let admit = Mutex::new(admit);
        let closed_callback = Mutex::new(closed_callback);

        let bridge = (shares_consumer_device && settings.own_capture_device)
            .then(|| bridge::Bridge::new(&d3d_device, settings.pixel_format))
            .and_then(|bridge| {
                bridge
                    .inspect_err(|error| {
                        tracing::warn!(%error, "Capturing on the consumer device; no separate capture device")
                    })
                    .ok()
            });
        let pool_device = bridge
            .as_ref()
            .map(|bridge| bridge.capture_device.clone())
            .unwrap_or_else(|| d3d_device.clone());

        let direct3d_device = (|| {
            let dxgi_device = pool_device.cast::<IDXGIDevice>()?;
            let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }?;
            inspectable.cast::<IDirect3DDevice>()
        })()
        .map_err(NewCapturerError::Direct3DDevice)?;

        let frame_pool_size = settings
            .fps
            .map(|fps| ((fps as f32 / 30.0 * 2.0).ceil() as i32).clamp(2, 4))
            .unwrap_or(2);

        let start_size = item.Size().map_err(NewCapturerError::ItemSize)?;
        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d_device,
            settings.pixel_format.as_directx(),
            frame_pool_size,
            start_size,
        )
        .map_err(NewCapturerError::FramePool)?;

        let session = frame_pool
            .CreateCaptureSession(&item)
            .map_err(NewCapturerError::CaptureSession)?;

        if let Some(border_required) = settings.is_border_required {
            session
                .SetIsBorderRequired(border_required)
                .map_err(NewCapturerError::Other)?;
        }

        if let Some(cursor_capture_enabled) = settings.is_cursor_capture_enabled {
            session
                .SetIsCursorCaptureEnabled(cursor_capture_enabled)
                .map_err(NewCapturerError::Other)?;
        }

        if let Some(min_update_interval) = settings.min_update_interval {
            session
                .SetMinUpdateInterval(min_update_interval.into())
                .map_err(NewCapturerError::Other)?;
        }

        let crop_data = settings.crop;
        let crop_pool = Arc::new(RecyclePool::<ID3D11Texture2D>::default());
        let create_crop_texture = {
            let d3d_device = d3d_device.clone();
            let pixel_format = settings.pixel_format;
            move |crop: D3D11_BOX| -> windows::core::Result<ID3D11Texture2D> {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: crop.right - crop.left,
                    Height: crop.bottom - crop.top,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: pixel_format.as_dxgi(),
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };

                let mut texture = None;
                unsafe { d3d_device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
                let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
                keep_resident(&texture);
                Ok(texture)
            }
        };
        if let Some(crop) = crop_data {
            crop_pool.give(create_crop_texture(crop).map_err(NewCapturerError::CropTexture)?);
        }

        let frame_arrived_token = frame_pool
            .FrameArrived(
                &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new({
                    let d3d_context = d3d_context.clone();
                    let d3d_device = d3d_device.clone();
                    let direct3d_device = PoolDevice(direct3d_device.clone());
                    let settings = settings.clone();
                    let stop_flag = stop_flag.clone();
                    let staging_pool = staging_pool.clone();
                    let callback_activity = callback_activity.clone();
                    let crop_pool = crop_pool.clone();
                    let bridge = bridge.clone();
                    let pool_size = Mutex::new(start_size);
                    let missing_region = AtomicBool::new(false);
                    let fitter = Mutex::new(None::<fit::Fitter>);
                    let out = crop_data
                        .map(|crop| (crop.right - crop.left, crop.bottom - crop.top))
                        .unwrap_or((
                            start_size.Width.max(0) as u32,
                            start_size.Height.max(0) as u32,
                        ));

                    move |frame_pool, _| {
                        let _activity_guard = callback_activity.enter();

                        if stop_flag.load(Ordering::Relaxed) {
                            return Ok(());
                        }

                        let Some(frame_pool) = frame_pool.as_ref() else {
                            return Ok(());
                        };

                        let frame = frame_pool.TryGetNextFrame()?;
                        let time = frame.SystemRelativeTime()?;

                        if !(admit.lock().unwrap_or_else(PoisonError::into_inner))(time) {
                            return Ok(());
                        }

                        let size = frame.ContentSize()?;

                        let surface = frame.Surface()?;
                        let dxgi_interface = surface.cast::<IDirect3DDxgiInterfaceAccess>()?;
                        let texture = unsafe { dxgi_interface.GetInterface::<ID3D11Texture2D>() }?;

                        let frame = if let Some(bridge) = &bridge {
                            let mut desc = D3D11_TEXTURE2D_DESC::default();
                            unsafe { texture.GetDesc(&mut desc) };
                            let region = crop_data.unwrap_or(D3D11_BOX {
                                left: 0,
                                top: 0,
                                right: (size.Width.max(0) as u32).min(desc.Width),
                                bottom: (size.Height.max(0) as u32).min(desc.Height),
                                front: 0,
                                back: 1,
                            });
                            let slot = bridge.hand_over(&texture, region)?;
                            drop(frame);
                            let consumer = slot.consumer.clone();
                            let ready = Some((bridge.clone(), slot.ready_at));
                            let bridge = bridge.clone();
                            Frame {
                                width: region.right - region.left,
                                height: region.bottom - region.top,
                                pixel_format: settings.pixel_format,
                                time,
                                held: None,
                                ready,
                                waited: AtomicBool::new(false),
                                texture: consumer,
                                d3d_context: d3d_context.clone(),
                                d3d_device: d3d_device.clone(),
                                staging_pool: staging_pool.clone(),
                                recycle: Some(Box::new(move || bridge.give_back(slot))),
                            }
                        } else {
                            let mut desc = D3D11_TEXTURE2D_DESC::default();
                            unsafe { texture.GetDesc(&mut desc) };
                            let release_frame = || -> windows::core::Result<()> {
                                drop(frame);
                                let mut pool_size =
                                    pool_size.lock().unwrap_or_else(PoisonError::into_inner);
                                if settings.resized.is_some()
                                    && size != *pool_size
                                    && size.Width > 0
                                    && size.Height > 0
                                {
                                    unsafe { d3d_device.GetDeviceRemovedReason() }?;
                                    frame_pool.Recreate(
                                        direct3d_device.get(),
                                        settings.pixel_format.as_directx(),
                                        frame_pool_size,
                                        size,
                                    )?;
                                    *pool_size = size;
                                }
                                Ok(())
                            };
                            let content = (
                                (size.Width.max(0) as u32).min(desc.Width),
                                (size.Height.max(0) as u32).min(desc.Height),
                            );
                            let dynamic = settings.resized.as_ref()
                                .filter(|r| r.client_only || size != start_size);
                            let region = if let Some(resized) = dynamic {
                                let Some(region) = resized.within(content) else {
                                    if !missing_region.swap(true, Ordering::Relaxed) {
                                        tracing::warn!("Skipping frames until the capture region fits the window");
                                    }
                                    release_frame()?;
                                    return Ok(());
                                };
                                missing_region.store(false, Ordering::Relaxed);
                                Some(region)
                            } else {
                                None
                            };
                            let refit = region.filter(|r| {
                                (r.right - r.left, r.bottom - r.top) != out
                            });
                            let crop = if refit.is_some() {
                                D3D11_BOX {
                                    left: 0,
                                    top: 0,
                                    right: out.0,
                                    bottom: out.1,
                                    front: 0,
                                    back: 1,
                                }
                            } else {
                                region.or(crop_data).unwrap_or(D3D11_BOX {
                                    left: 0,
                                    top: 0,
                                    right: content.0,
                                    bottom: content.1,
                                    front: 0,
                                    back: 1,
                                })
                            };
                            let mut cropped_texture =
                                crop_pool.take(|| create_crop_texture(crop))?;
                            let mut own = D3D11_TEXTURE2D_DESC::default();
                            unsafe { cropped_texture.GetDesc(&mut own) };
                            if own.Width != crop.right - crop.left
                                || own.Height != crop.bottom - crop.top
                            {
                                cropped_texture = create_crop_texture(crop)?;
                            }
                            if let Some(region) = refit {
                                let mut fitter =
                                    fitter.lock().unwrap_or_else(PoisonError::into_inner);
                                if fitter.is_none() {
                                    *fitter = Some(fit::Fitter::new(&d3d_device)?);
                                }
                                if let Some(fitter) = fitter.as_mut() {
                                    fitter.draw(
                                        &texture,
                                        region,
                                        &cropped_texture,
                                        out,
                                        &create_crop_texture,
                                    )?;
                                }
                            } else {
                                unsafe {
                                    d3d_context.CopySubresourceRegion(
                                        &cropped_texture,
                                        0,
                                        0,
                                        0,
                                        0,
                                        &texture,
                                        0,
                                        Some(&crop),
                                    );
                                }
                            }

                            release_frame()?;
                            let crop_pool = crop_pool.clone();
                            let returned = cropped_texture.clone();
                            Frame {
                                width: crop.right - crop.left,
                                height: crop.bottom - crop.top,
                                pixel_format: settings.pixel_format,
                                time,
                                held: None,
                                ready: None,
                                waited: AtomicBool::new(false),
                                texture: cropped_texture,
                                d3d_context: d3d_context.clone(),
                                d3d_device: d3d_device.clone(),
                                staging_pool: staging_pool.clone(),
                                recycle: Some(Box::new(move || crop_pool.give(returned))),
                            }
                        };

                        (callback.lock().unwrap_or_else(PoisonError::into_inner))(frame)
                    }
                }),
            )
            .map_err(NewCapturerError::RegisterFrameArrived)?;

        item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                (closed_callback
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner))()
            }),
        )
        .map_err(NewCapturerError::RegisterClosed)?;

        if is_using_warp {
            tracing::warn!(
                "Hardware GPU unavailable, using WARP software rasterizer for screen capture"
            );
        }

        Ok(Capturer {
            settings,
            d3d_device,
            d3d_context,
            session,
            frame_pool,
            frame_arrived_token,
            stop_flag,
            callback_activity,
            is_using_warp,
        })
    }

    pub fn is_using_software_rendering(&self) -> bool {
        self.is_using_warp
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn session(&self) -> &GraphicsCaptureSession {
        &self.session
    }

    pub fn d3d_device(&self) -> &ID3D11Device {
        &self.d3d_device
    }

    pub fn d3d_context(&self) -> &ID3D11DeviceContext {
        &self.d3d_context
    }
}

impl Capturer {
    pub fn start(&mut self) -> windows::core::Result<()> {
        self.session.StartCapture()
    }
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum StopCapturerError {
    #[error("NotStarted")]
    NotStarted,
    #[error("PostMessageFailed")]
    PostMessageFailed,
    #[error("ThreadJoinFailed")]
    ThreadJoinFailed,
}

impl Capturer {
    pub fn stop(&mut self) -> windows::core::Result<()> {
        if self.stop_flag.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let _ = self.frame_pool.RemoveFrameArrived(self.frame_arrived_token);
        self.callback_activity.wait_idle(Duration::from_secs(2));
        let _ = self.session.Close();
        self.frame_pool.Close()
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub struct Frame {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    time: TimeSpan,
    held: Option<Direct3D11CaptureFrame>,
    ready: Option<(Arc<bridge::Bridge>, u64)>,
    waited: AtomicBool,
    texture: ID3D11Texture2D,
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    staging_pool: Arc<StagingTexturePool>,
    recycle: Option<Box<dyn FnOnce() + Send>>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(recycle) = self.recycle.take() {
            recycle();
        }
        self.held.take();
    }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl Frame {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }

    pub fn system_relative_time(&self) -> TimeSpan {
        self.time
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
        if let Some((bridge, value)) = &self.ready
            && !self.waited.swap(true, Ordering::AcqRel)
            && let Err(error) = bridge.wait_ready(*value)
        {
            tracing::warn!(%error, "Could not wait for the captured frame on the encoder device");
        }
        &self.texture
    }

    pub fn d3d_device(&self) -> &ID3D11Device {
        &self.d3d_device
    }

    pub fn d3d_context(&self) -> &ID3D11DeviceContext {
        &self.d3d_context
    }

    pub fn as_buffer(&self) -> windows::core::Result<FrameBuffer<'_>> {
        read_texture(
            &self.d3d_context,
            self.texture(),
            &self.staging_pool,
            self.width,
            self.height,
            self.pixel_format,
        )
    }
}

pub fn read_texture<'a>(
    d3d_context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    staging_pool: &'a StagingTexturePool,
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
) -> windows::core::Result<FrameBuffer<'a>> {
    let staging_texture = staging_pool.get_or_create_texture(width, height)?;

    unsafe {
        d3d_context.CopyResource(&staging_texture, texture);
    };

    let mut mapped_resource = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        d3d_context.Map(
            &staging_texture,
            0,
            D3D11_MAP_READ,
            0,
            Some(&mut mapped_resource),
        )?;
    };

    let data = unsafe {
        std::slice::from_raw_parts(
            mapped_resource.pData.cast(),
            (height * mapped_resource.RowPitch) as usize,
        )
    };

    Ok(FrameBuffer {
        data,
        width,
        height,
        stride: mapped_resource.RowPitch,
        pixel_format,
        staging_texture,
        d3d_context: d3d_context.clone(),
    })
}

pub struct FrameBuffer<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    stride: u32,
    pixel_format: PixelFormat,
    staging_texture: ID3D11Texture2D,
    d3d_context: ID3D11DeviceContext,
}

impl Drop for FrameBuffer<'_> {
    fn drop(&mut self) {
        unsafe {
            self.d3d_context.Unmap(&self.staging_texture, 0);
        }
    }
}

impl FrameBuffer<'_> {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn stride(&self) -> u32 {
        self.stride
    }

    pub fn data(&self) -> &[u8] {
        self.data
    }

    pub fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }
}

#[cfg(test)]
mod tests {
    use super::RecyclePool;

    #[test]
    fn a_held_item_is_never_handed_out_again() {
        let pool = RecyclePool::<u32>::default();
        let mut next = 0;
        let mut create = || -> Result<u32, ()> {
            next += 1;
            Ok(next)
        };

        let first = pool.take(&mut create).unwrap();
        let second = pool.take(&mut create).unwrap();
        assert_ne!(first, second);

        pool.give(first);
        let third = pool.take(&mut create).unwrap();
        assert_eq!(third, first);
        assert_ne!(third, second);
    }
}

pub fn keep_resident(texture: &ID3D11Texture2D) {
    if let Ok(resource) = texture.cast::<windows::Win32::Graphics::Dxgi::IDXGIResource>() {
        let _ = unsafe {
            resource
                .SetEvictionPriority(windows::Win32::Graphics::Dxgi::DXGI_RESOURCE_PRIORITY_MAXIMUM)
        };
    }
}
