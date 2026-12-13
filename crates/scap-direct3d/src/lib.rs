#![cfg(windows)]

mod windows_version;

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
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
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

const MAX_FRAMES_WAITING_FOR_THE_ENCODER: usize = 16;

struct RecyclePool<T> {
    state: Mutex<RecycleState<T>>,
    limit: usize,
}

struct RecycleState<T> {
    free: Vec<T>,
    live: usize,
}

impl<T> RecyclePool<T> {
    fn with_limit(limit: usize) -> Self {
        Self {
            state: Mutex::new(RecycleState {
                free: Vec::new(),
                live: 0,
            }),
            limit,
        }
    }

    fn take_where<E>(
        &self,
        keep: impl Fn(&T) -> bool,
        create: impl FnOnce() -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(item) = state.free.pop() {
            if keep(&item) {
                return Ok(Some(item));
            }
            state.live -= 1;
        }
        if state.live >= self.limit {
            return Ok(None);
        }
        state.live += 1;
        drop(state);
        create().map(Some).inspect_err(|_| {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .live -= 1;
        })
    }

    fn give(&self, item: T) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .free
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

        let direct3d_device = (|| {
            let dxgi_device = d3d_device.cast::<IDXGIDevice>()?;
            let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }?;
            inspectable.cast::<IDirect3DDevice>()
        })()
        .map_err(NewCapturerError::Direct3DDevice)?;

        let frame_pool_size = settings
            .fps
            .map(|fps| ((fps as f32 / 30.0 * 4.0).ceil() as i32).clamp(4, 8))
            .unwrap_or(2);

        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d_device,
            settings.pixel_format.as_directx(),
            frame_pool_size,
            item.Size().map_err(NewCapturerError::ItemSize)?,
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
        let copy_pool = Arc::new(RecyclePool::<ID3D11Texture2D>::with_limit(
            MAX_FRAMES_WAITING_FOR_THE_ENCODER,
        ));
        let create_copy_texture = {
            let d3d_device = d3d_device.clone();
            let pixel_format = settings.pixel_format;
            move |width: u32, height: u32| -> windows::core::Result<ID3D11Texture2D> {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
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
                texture.ok_or_else(windows::core::Error::from_thread)
            }
        };
        if let Some(crop) = crop_data {
            if let Some(texture) = copy_pool
                .take_where(
                    |_| true,
                    || create_copy_texture(crop.right - crop.left, crop.bottom - crop.top),
                )
                .map_err(NewCapturerError::CropTexture)?
            {
                copy_pool.give(texture);
            }
        }

        let frame_arrived_token = frame_pool
            .FrameArrived(
                &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new({
                    let d3d_context = d3d_context.clone();
                    let d3d_device = d3d_device.clone();
                    let stop_flag = stop_flag.clone();
                    let staging_pool = staging_pool.clone();
                    let callback_activity = callback_activity.clone();
                    let copy_pool = copy_pool.clone();

                    move |frame_pool, _| {
                        let _activity_guard = callback_activity.enter();

                        if stop_flag.load(Ordering::Relaxed) {
                            return Ok(());
                        }

                        let Some(frame_pool) = frame_pool.as_ref() else {
                            return Ok(());
                        };

                        let frame = newest_frame(
                            || frame_pool.TryGetNextFrame(),
                            |stale| {
                                let _ = stale.Close();
                            },
                        )?;
                        let system_relative_time = frame.SystemRelativeTime()?;

                        if !(admit.lock().unwrap_or_else(PoisonError::into_inner))(
                            system_relative_time,
                        ) {
                            return Ok(());
                        }

                        let size = frame.ContentSize()?;
                        let surface = frame.Surface()?;
                        let dxgi_interface = surface.cast::<IDirect3DDxgiInterfaceAccess>()?;
                        let source = unsafe { dxgi_interface.GetInterface::<ID3D11Texture2D>() }?;
                        let mut source_desc = D3D11_TEXTURE2D_DESC::default();
                        unsafe { source.GetDesc(&mut source_desc) };

                        let region = copy_region(
                            crop_data,
                            (size.Width.max(0) as u32, size.Height.max(0) as u32),
                            (source_desc.Width, source_desc.Height),
                        );
                        let (width, height) =
                            (region.right - region.left, region.bottom - region.top);
                        if width == 0 || height == 0 {
                            return Ok(());
                        }

                        let Some(texture) = copy_pool.take_where(
                            |t| texture_size(t) == (width, height),
                            || create_copy_texture(width, height),
                        )?
                        else {
                            let _ = frame.Close();
                            return Ok(());
                        };
                        unsafe {
                            d3d_context.CopySubresourceRegion(
                                &texture,
                                0,
                                0,
                                0,
                                0,
                                &source,
                                0,
                                Some(&region),
                            );
                            d3d_context.Flush();
                        }
                        drop(source);
                        drop(dxgi_interface);
                        drop(surface);
                        let _ = frame.Close();

                        let frame = Frame {
                            width,
                            height,
                            pixel_format: settings.pixel_format,
                            system_relative_time,
                            texture,
                            d3d_context: d3d_context.clone(),
                            d3d_device: d3d_device.clone(),
                            staging_pool: staging_pool.clone(),
                            recycle: Some(copy_pool.clone()),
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
    system_relative_time: TimeSpan,
    texture: ID3D11Texture2D,
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    staging_pool: Arc<StagingTexturePool>,
    recycle: Option<Arc<RecyclePool<ID3D11Texture2D>>>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(pool) = self.recycle.take() {
            pool.give(self.texture.clone());
        }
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
        self.system_relative_time
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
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
            &self.texture,
            &self.staging_pool,
            self.width,
            self.height,
            self.pixel_format,
        )
    }
}

fn texture_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}

fn newest_frame<T, E>(
    mut next: impl FnMut() -> Result<T, E>,
    mut release: impl FnMut(T),
) -> Result<T, E> {
    let mut newest = next()?;
    while let Ok(newer) = next() {
        release(std::mem::replace(&mut newest, newer));
    }
    Ok(newest)
}

fn copy_region(
    crop: Option<D3D11_BOX>,
    (content_width, content_height): (u32, u32),
    (surface_width, surface_height): (u32, u32),
) -> D3D11_BOX {
    let even = |length: u32| length - length % 2;
    let (left, top, right, bottom) = match crop {
        Some(crop) => (
            crop.left.min(surface_width),
            crop.top.min(surface_height),
            crop.right.min(surface_width),
            crop.bottom.min(surface_height),
        ),
        None => (
            0,
            0,
            even(content_width.min(surface_width)),
            even(content_height.min(surface_height)),
        ),
    };
    D3D11_BOX {
        left,
        top,
        right: right.max(left),
        bottom: bottom.max(top),
        front: 0,
        back: 1,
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
    use super::{D3D11_BOX, RecyclePool, copy_region, newest_frame};

    fn size(region: D3D11_BOX) -> (u32, u32) {
        (region.right - region.left, region.bottom - region.top)
    }

    #[test]
    fn an_odd_sized_window_is_trimmed_to_the_even_size_the_encoder_expects() {
        assert_eq!(
            size(copy_region(None, (3440, 1399), (3440, 1399))),
            (3440, 1398)
        );
        assert_eq!(
            size(copy_region(None, (1601, 931), (1608, 940))),
            (1600, 930)
        );
    }

    #[test]
    fn a_cross_display_piece_with_an_odd_width_is_copied_whole_so_the_seam_has_no_gap() {
        let crop = D3D11_BOX {
            left: 11,
            top: 7,
            right: 11 + 501,
            bottom: 7 + 301,
            front: 0,
            back: 1,
        };
        assert_eq!(
            size(copy_region(Some(crop), (3440, 1440), (3440, 1440))),
            (501, 301)
        );
    }

    #[test]
    fn a_frame_pool_buffer_wider_than_the_content_is_cut_to_the_content() {
        assert_eq!(
            size(copy_region(None, (1920, 1080), (2048, 1152))),
            (1920, 1080)
        );
    }

    #[test]
    fn a_held_item_is_never_handed_out_again() {
        let pool = RecyclePool::<u32>::with_limit(4);
        let mut next = 0;
        let mut create = || -> Result<u32, ()> {
            next += 1;
            Ok(next)
        };

        let first = pool.take_where(|_| true, &mut create).unwrap().unwrap();
        let second = pool.take_where(|_| true, &mut create).unwrap().unwrap();
        assert_ne!(first, second);

        pool.give(first);
        let third = pool.take_where(|_| true, &mut create).unwrap().unwrap();
        assert_eq!(third, first);
        assert_ne!(third, second);
    }

    #[test]
    fn when_the_encoder_falls_behind_no_more_copies_are_made_than_the_limit() {
        let pool = RecyclePool::<u32>::with_limit(3);
        let mut next = 0;
        let mut create = || -> Result<u32, ()> {
            next += 1;
            Ok(next)
        };

        let held: Vec<_> = (0..3)
            .map(|_| pool.take_where(|_| true, &mut create).unwrap().unwrap())
            .collect();
        assert_eq!(pool.take_where(|_| true, &mut create), Ok(None));

        pool.give(held[0]);
        assert_eq!(pool.take_where(|_| true, &mut create), Ok(Some(held[0])));
        assert_eq!(next, 3);
    }

    #[test]
    fn a_copy_of_an_old_size_frees_its_place_under_the_limit() {
        let pool = RecyclePool::<u32>::with_limit(1);
        let mut next = 0;
        let mut create = || -> Result<u32, ()> {
            next += 1;
            Ok(next)
        };

        let old = pool.take_where(|_| true, &mut create).unwrap().unwrap();
        pool.give(old);
        let resized = pool.take_where(|item| *item != old, &mut create).unwrap();
        assert_eq!(resized, Some(2));
    }

    #[test]
    fn frames_piled_up_in_the_pool_are_released_and_only_the_newest_is_kept() {
        let mut pool = vec![3, 2, 1];
        let mut released = Vec::new();
        let newest = newest_frame(
            || pool.pop().ok_or(()),
            |old| released.push(old),
        );
        assert_eq!(newest, Ok(3));
        assert_eq!(released, vec![1, 2]);
        assert!(pool.is_empty());
    }

    #[test]
    fn an_empty_pool_gives_no_frame() {
        let newest = newest_frame(|| Err::<u32, _>(()), |_| unreachable!());
        assert_eq!(newest, Err(()));
    }
}
