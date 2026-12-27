use super::AppAudioMonitor;
use super::process_audio::{self, ProcessAudioCapture};
use crate::capture_plan::{CaptureApi, CapturePlan, GraphicsCaptureSupport, PlannedTarget};
use crate::{
    AudioFrame, SetupCtx, output_pipeline,
    screen_capture::{
        ComposedFrame, CropBounds, ScreenCaptureConfig, ScreenCaptureFormat, SpanCompositor,
        cadence::FrameCadenceGate,
        frame_accounting::{FrameLossCarry, ScreenFrameAccounting},
        span::{PixelRect, SpanLayout},
    },
};
use ::windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11Texture2D,
};
use ::windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use anyhow::anyhow;
use cpal::traits::{DeviceTrait, HostTrait};
use frameever_media_info::{AudioInfo, VideoInfo};
use frameever_timestamp::{PerformanceCounterTimestamp, Timestamp};
use futures::{
    FutureExt, StreamExt,
    channel::{mpsc, oneshot},
};
use scap_ffmpeg::*;
use scap_targets::{
    Display, DisplayId, Window, WindowId,
    bounds::{PhysicalBounds, PhysicalPosition, PhysicalSize},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{self, AtomicBool, AtomicU32},
    },
    time::Duration,
};
use tokio_util::{future::FutureExt as _, sync::CancellationToken};
use tracing::*;

// const WINDOW_DURATION: Duration = Duration::from_secs(3);
// const LOG_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Direct3DCapture;

impl Direct3DCapture {
    pub const PIXEL_FORMAT: scap_direct3d::PixelFormat = scap_direct3d::PixelFormat::R8G8B8A8Unorm;
}

impl ScreenCaptureFormat for Direct3DCapture {
    type VideoFormat = scap_direct3d::Frame;

    fn pixel_format() -> ffmpeg::format::Pixel {
        scap_direct3d::PixelFormat::R8G8B8A8Unorm.as_ffmpeg()
    }

    fn audio_info() -> AudioInfo {
        let host = cpal::default_host();
        let Some(output_device) = host.default_output_device() else {
            warn!("No default audio output device available, using fallback audio config");
            return AudioInfo::new(
                ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
                48_000,
                2,
            )
            .expect("fallback audio config");
        };
        let Ok(supported_config) = output_device.default_output_config() else {
            warn!("Failed to get default output config, using fallback audio config");
            return AudioInfo::new(
                ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
                48_000,
                2,
            )
            .expect("fallback audio config");
        };

        let mut info = AudioInfo::from_stream_config(&supported_config);
        let sample_format = info.sample_format;
        info.sample_format = match sample_format {
            ffmpeg::format::Sample::U8(_) => {
                ffmpeg::format::Sample::U8(ffmpeg::format::sample::Type::Packed)
            }
            ffmpeg::format::Sample::I16(_) => {
                ffmpeg::format::Sample::I16(ffmpeg::format::sample::Type::Packed)
            }
            ffmpeg::format::Sample::I32(_) => {
                ffmpeg::format::Sample::I32(ffmpeg::format::sample::Type::Packed)
            }
            ffmpeg::format::Sample::I64(_) => {
                ffmpeg::format::Sample::I64(ffmpeg::format::sample::Type::Packed)
            }
            ffmpeg::format::Sample::F32(_) => {
                ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed)
            }
            ffmpeg::format::Sample::F64(_) => {
                ffmpeg::format::Sample::F64(ffmpeg::format::sample::Type::Packed)
            }
            other => other,
        };

        info
    }
}

pub enum ScreenFrame {
    Captured(scap_direct3d::Frame),
    Scaled(ScaledScreenFrame),
    Composed(ComposedFrame),
}

pub struct ScaledScreenFrame {
    texture: ID3D11Texture2D,
    pixel_data: Vec<u8>,
    width: u32,
    height: u32,
    pixel_format: scap_direct3d::PixelFormat,
}

unsafe impl Send for ScaledScreenFrame {}

impl ScreenFrame {
    pub fn texture(&self) -> &ID3D11Texture2D {
        match self {
            ScreenFrame::Captured(frame) => frame.texture(),
            ScreenFrame::Scaled(scaled) => &scaled.texture,
            ScreenFrame::Composed(composed) => composed.texture(),
        }
    }

    pub fn width(&self) -> u32 {
        match self {
            ScreenFrame::Captured(frame) => frame.width(),
            ScreenFrame::Scaled(scaled) => scaled.width,
            ScreenFrame::Composed(composed) => composed.width(),
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            ScreenFrame::Captured(frame) => frame.height(),
            ScreenFrame::Scaled(scaled) => scaled.height,
            ScreenFrame::Composed(composed) => composed.height(),
        }
    }

    pub fn as_ffmpeg(&self) -> Result<ffmpeg::frame::Video, ::windows::core::Error> {
        match self {
            ScreenFrame::Captured(frame) => {
                use scap_ffmpeg::AsFFmpeg;
                frame.as_ffmpeg()
            }
            ScreenFrame::Composed(composed) => composed.as_ffmpeg(),
            ScreenFrame::Scaled(scaled) => {
                let ffmpeg_pixel = match scaled.pixel_format {
                    scap_direct3d::PixelFormat::R8G8B8A8Unorm => ffmpeg::format::Pixel::RGBA,
                    scap_direct3d::PixelFormat::B8G8R8A8Unorm => ffmpeg::format::Pixel::BGRA,
                };
                let mut ff_frame =
                    ffmpeg::frame::Video::new(ffmpeg_pixel, scaled.width, scaled.height);
                let dest_stride = ff_frame.stride(0);
                let dest_bytes = ff_frame.data_mut(0);
                let row_length = (scaled.width * 4) as usize;

                for row in 0..scaled.height as usize {
                    let src_start = row * row_length;
                    let dst_start = row * dest_stride;
                    let copy_len = row_length.min(
                        scaled
                            .pixel_data
                            .len()
                            .saturating_sub(src_start)
                            .min(dest_bytes.len().saturating_sub(dst_start)),
                    );
                    if copy_len > 0 {
                        dest_bytes[dst_start..dst_start + copy_len]
                            .copy_from_slice(&scaled.pixel_data[src_start..src_start + copy_len]);
                    }
                }

                Ok(ff_frame)
            }
        }
    }
}

struct FrameScalerState {
    context: ffmpeg::software::scaling::Context,
    source_width: u32,
    source_height: u32,
}

unsafe impl Send for FrameScalerState {}

struct WindowsFrameScaler {
    target_width: u32,
    target_height: u32,
    pixel_format: scap_direct3d::PixelFormat,
    d3d_device: ID3D11Device,
    state: Option<FrameScalerState>,
}

impl WindowsFrameScaler {
    fn new(
        target_width: u32,
        target_height: u32,
        pixel_format: scap_direct3d::PixelFormat,
        d3d_device: ID3D11Device,
    ) -> Self {
        Self {
            target_width,
            target_height,
            pixel_format,
            d3d_device,
            state: None,
        }
    }

    fn replace_device(&mut self, d3d_device: ID3D11Device) {
        self.d3d_device = d3d_device;
        self.state = None;
    }

    fn scale_frame(&mut self, frame: &ScreenFrame) -> Option<ScreenFrame> {
        match frame {
            ScreenFrame::Captured(frame) => {
                let buffer = frame.as_buffer().ok()?;
                self.scale_pixels(
                    buffer.width(),
                    buffer.height(),
                    buffer.data(),
                    buffer.stride() as usize,
                )
            }
            ScreenFrame::Composed(composed) => composed.with_pixels(|data, stride| {
                self.scale_pixels(composed.width(), composed.height(), data, stride)
            })?,
            ScreenFrame::Scaled(scaled) => self.scale_pixels(
                scaled.width,
                scaled.height,
                &scaled.pixel_data,
                scaled.width as usize * 4,
            ),
        }
    }

    fn scale_pixels(
        &mut self,
        src_width: u32,
        src_height: u32,
        src_data: &[u8],
        src_stride: usize,
    ) -> Option<ScreenFrame> {
        let needs_reinit = self
            .state
            .as_ref()
            .is_none_or(|s| s.source_width != src_width || s.source_height != src_height);

        if needs_reinit {
            let src_pixel = match self.pixel_format {
                scap_direct3d::PixelFormat::R8G8B8A8Unorm => ffmpeg::format::Pixel::RGBA,
                scap_direct3d::PixelFormat::B8G8R8A8Unorm => ffmpeg::format::Pixel::BGRA,
            };

            let context = ffmpeg::software::scaling::Context::get(
                src_pixel,
                src_width,
                src_height,
                src_pixel,
                self.target_width,
                self.target_height,
                ffmpeg::software::scaling::Flags::BILINEAR,
            )
            .ok()?;

            self.state = Some(FrameScalerState {
                context,
                source_width: src_width,
                source_height: src_height,
            });
        }

        let row_length = (src_width * 4) as usize;

        let src_pixel = match self.pixel_format {
            scap_direct3d::PixelFormat::R8G8B8A8Unorm => ffmpeg::format::Pixel::RGBA,
            scap_direct3d::PixelFormat::B8G8R8A8Unorm => ffmpeg::format::Pixel::BGRA,
        };

        let mut src_frame = ffmpeg::frame::Video::new(src_pixel, src_width, src_height);
        let ff_stride = src_frame.stride(0);
        let ff_data = src_frame.data_mut(0);

        for row in 0..src_height as usize {
            let s_start = row * src_stride;
            let d_start = row * ff_stride;
            let copy_len = row_length.min(
                src_data
                    .len()
                    .saturating_sub(s_start)
                    .min(ff_data.len().saturating_sub(d_start)),
            );
            if copy_len > 0 {
                ff_data[d_start..d_start + copy_len]
                    .copy_from_slice(&src_data[s_start..s_start + copy_len]);
            }
        }

        let state = self.state.as_mut()?;
        let mut dst_frame =
            ffmpeg::frame::Video::new(src_pixel, self.target_width, self.target_height);
        state.context.run(&src_frame, &mut dst_frame).ok()?;

        let dst_stride = dst_frame.stride(0);
        let dst_row_length = (self.target_width * 4) as usize;
        let total_bytes = dst_row_length * self.target_height as usize;
        let mut pixel_data = vec![0u8; total_bytes];
        let dst_data = dst_frame.data(0);

        for row in 0..self.target_height as usize {
            let s_start = row * dst_stride;
            let d_start = row * dst_row_length;
            let copy_len = dst_row_length.min(
                dst_data
                    .len()
                    .saturating_sub(s_start)
                    .min(pixel_data.len().saturating_sub(d_start)),
            );
            if copy_len > 0 {
                pixel_data[d_start..d_start + copy_len]
                    .copy_from_slice(&dst_data[s_start..s_start + copy_len]);
            }
        }

        let dxgi_format = match self.pixel_format {
            scap_direct3d::PixelFormat::R8G8B8A8Unorm => {
                ::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM
            }
            scap_direct3d::PixelFormat::B8G8R8A8Unorm => {
                ::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM
            }
        };

        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: self.target_width,
            Height: self.target_height,
            MipLevels: 1,
            ArraySize: 1,
            Format: dxgi_format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };

        let subresource_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixel_data.as_ptr() as *const _,
            SysMemPitch: dst_row_length as u32,
            SysMemSlicePitch: 0,
        };

        let texture = unsafe {
            let mut tex = None;
            self.d3d_device
                .CreateTexture2D(&texture_desc, Some(&subresource_data), Some(&mut tex))
                .ok()?;
            tex?
        };

        Some(ScreenFrame::Scaled(ScaledScreenFrame {
            texture,
            pixel_data,
            width: self.target_width,
            height: self.target_height,
            pixel_format: self.pixel_format,
        }))
    }
}

#[cfg(test)]
impl ScreenFrame {
    pub(crate) fn solid_bgra(device: &ID3D11Device, width: u32, height: u32) -> Self {
        Self::solid_bgra_in_texture(device, width, height, (width, height), 128)
    }

    pub(crate) fn solid_bgra_in_texture(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        (texture_width, texture_height): (u32, u32),
        level: u8,
    ) -> Self {
        let pixel_data =
            vec![level; (width.max(texture_width) * height.max(texture_height) * 4) as usize];
        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: texture_width,
            Height: texture_height,
            MipLevels: 1,
            ArraySize: 1,
            Format: ::windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0
                | ::windows::Win32::Graphics::Direct3D11::D3D11_BIND_RENDER_TARGET.0)
                as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let subresource_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixel_data.as_ptr() as *const _,
            SysMemPitch: texture_width * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe {
            device.CreateTexture2D(&texture_desc, Some(&subresource_data), Some(&mut texture))
        }
        .unwrap();
        ScreenFrame::Scaled(ScaledScreenFrame {
            texture: texture.unwrap(),
            pixel_data,
            width,
            height,
            pixel_format: scap_direct3d::PixelFormat::B8G8R8A8Unorm,
        })
    }
}

pub struct VideoFrame {
    pub frame: ScreenFrame,
    pub timestamp: Timestamp,
}

impl output_pipeline::VideoFrame for VideoFrame {
    fn timestamp(&self) -> Timestamp {
        self.timestamp
    }
}

pub(crate) fn window_on_display(
    window: &Window,
    display: &Display,
) -> Option<(PhysicalBounds, PhysicalSize)> {
    let window = window.raw_handle().physical_bounds()?;
    let display = display.raw_handle().physical_bounds()?;
    Some((
        PhysicalBounds::new(
            PhysicalPosition::new(
                window.position().x() - display.position().x(),
                window.position().y() - display.position().y(),
            ),
            window.size(),
        ),
        display.size(),
    ))
}

pub(crate) fn window_client_bounds(
    frame: PhysicalBounds,
    client: Option<PhysicalBounds>,
) -> Option<PhysicalBounds> {
    let client = client?;
    let origin = frame.position();
    let relative = PhysicalBounds::new(
        PhysicalPosition::new(
            client.position().x() - origin.x(),
            client.position().y() - origin.y(),
        ),
        client.size(),
    );
    let clipped = super::window_crop_on_display(relative, frame.size())?;
    Some(PhysicalBounds::new(
        PhysicalPosition::new(
            origin.x() + clipped.position().x(),
            origin.y() + clipped.position().y(),
        ),
        clipped.size().map(|v| (v / 2.0).floor() * 2.0),
    ))
}

fn window_client_crop(id: &WindowId) -> Option<D3D11_BOX> {
    let window = Window::from_id_direct(id)?;
    let frame = window.raw_handle().physical_bounds()?;
    let client = window_client_bounds(frame, window.raw_handle().physical_client_bounds())?;
    Some(window_frame_crop(client, frame.position()))
}

fn window_frame_crop(visible: CropBounds, frame_origin: PhysicalPosition) -> D3D11_BOX {
    let position = visible.position();
    let size = visible.size().map(|v| (v / 2.0).floor() * 2.0);
    let left = (position.x() - frame_origin.x()).max(0.0) as u32;
    let top = (position.y() - frame_origin.y()).max(0.0) as u32;
    D3D11_BOX {
        left,
        top,
        right: left + size.width().max(0.0) as u32,
        bottom: top + size.height().max(0.0) as u32,
        front: 0,
        back: 1,
    }
}

impl ScreenCaptureConfig<Direct3DCapture> {
    pub async fn to_sources(
        &self,
    ) -> anyhow::Result<(VideoSourceConfig, Option<SystemAudioSourceConfig>)> {
        let window_id = self.config.window.clone();
        let client_area = self.config.client_area;
        let crop = match &window_id {
            Some(window) if client_area => {
                let region = window_client_crop(window)
                    .ok_or_else(|| anyhow!("Window client area unavailable"))?;
                let size = self
                    .config
                    .crop_bounds
                    .ok_or_else(|| anyhow!("Missing window client bounds"))?
                    .size();
                if (region.right - region.left, region.bottom - region.top)
                    != (size.width() as u32, size.height() as u32)
                {
                    return Err(anyhow!(
                        "Window client size changed during capture setup. Retry recording"
                    ));
                }
                Some(region)
            }
            None if client_area => {
                return Err(anyhow!("Client capture requires an isolated window"));
            }
            None => self
                .config
                .crop_bounds
                .map(|b| window_frame_crop(b, PhysicalPosition::new(0.0, 0.0))),
            Some(window) => self.config.crop_bounds.and_then(|visible| {
                let display = Display::from_id(&self.config.display)?;
                let (window, _) = window_on_display(&Window::from_id(window)?, &display)?;
                Some(window_frame_crop(visible, window.position()))
            }),
        };
        let resized = window_id.clone().map(|window| {
            if client_area {
                return scap_direct3d::ResizedRegion::client(move || window_client_crop(&window));
            }
            scap_direct3d::ResizedRegion::new(move || {
                let window = Window::from_id_direct(&window)?;
                let (window, display) = window_on_display(&window, &window.display()?)?;
                let visible = super::window_crop_on_display(window, display)?;
                Some(window_frame_crop(visible, window.position()))
            })
        });
        let plan = CapturePlan::new(
            self.config.engine,
            if window_id.is_some() {
                PlannedTarget::Window
            } else if self.config.span.is_some() {
                PlannedTarget::AreaAcrossDisplays
            } else {
                PlannedTarget::Display {
                    refresh_hz: Display::from_id(&self.config.display)
                        .map(|display| display.refresh_rate()),
                }
            },
            self.config.fps,
            self.config.show_cursor,
            GraphicsCaptureSupport::detect(),
        );
        info!(?plan, "Planned the screen capture");
        let settings = scap_direct3d::Settings {
            pixel_format: Direct3DCapture::PIXEL_FORMAT,
            crop,
            own_capture_device: plan.own_capture_device,
            is_border_required: plan.border_required,
            is_cursor_capture_enabled: plan.cursor_captured,
            min_update_interval: plan.min_update_interval,
            fps: Some(self.config.fps),
            resized,
            ..Default::default()
        };

        // Store the display ID instead of GraphicsCaptureItem to avoid COM threading issues
        // The GraphicsCaptureItem will be created on the capture thread
        Ok((
            VideoSourceConfig {
                video_info: self.video_info,
                display_id: self.config.display.clone(),
                span: self.config.span.clone().filter(|_| window_id.is_none()),
                window_id,
                settings,
                plan,
                d3d_device: self.d3d_device.clone(),
                frame_accounting: Arc::new(ScreenFrameAccounting::default()),
            },
            if self.system_audio {
                let app = match &self.audio_window {
                    Some((window, monitor)) => Some((sound_process(window)?, monitor.clone())),
                    None => None,
                };
                Some(SystemAudioSourceConfig { app })
            } else {
                None
            },
        ))
    }
}

#[derive(thiserror::Error, Clone, Copy, Debug)]
pub enum VideoSourceError {
    #[error("Screen capture closed")]
    Closed,
}

pub struct VideoSourceConfig {
    video_info: VideoInfo,
    display_id: DisplayId,
    window_id: Option<WindowId>,
    span: Option<SpanLayout<DisplayId>>,
    settings: scap_direct3d::Settings,
    plan: CapturePlan,
    pub d3d_device: ID3D11Device,
    frame_accounting: Arc<ScreenFrameAccounting>,
}

impl VideoSourceConfig {
    pub(crate) fn plan(&self) -> &CapturePlan {
        &self.plan
    }

    pub fn frame_accounting(&self) -> Arc<ScreenFrameAccounting> {
        self.frame_accounting.clone()
    }
}

pub struct VideoSource {
    video_info: VideoInfo,
    ctrl_tx: Arc<std::sync::mpsc::Sender<VideoControl>>,
    first_frame: Option<oneshot::Receiver<Result<(), String>>>,
}

type SharedFirstScreenFrameSender = Arc<Mutex<Option<oneshot::Sender<Result<(), String>>>>>;

#[derive(Clone)]
struct FirstScreenFrame(SharedFirstScreenFrameSender);

impl FirstScreenFrame {
    fn complete(&self, result: Result<(), String>) {
        if let Ok(mut sender) = self.0.lock()
            && let Some(sender) = sender.take()
        {
            let _ = sender.send(result);
        }
    }
}

async fn wait_for_first_screen_frame(
    receiver: oneshot::Receiver<Result<(), String>>,
    timeout: Duration,
) -> anyhow::Result<()> {
    tokio::time::timeout(timeout, receiver)
        .await
        .map_err(|_| anyhow!("Windows screen capture produced no accepted frame within 5s"))?
        .map_err(|_| anyhow!("Windows screen capture closed before its first frame"))?
        .map_err(anyhow::Error::msg)
}

enum VideoControl {
    Start(oneshot::Sender<anyhow::Result<()>>),
    Stop(oneshot::Sender<anyhow::Result<()>>),
    Restart,
    RecreateDevice,
}

const MAX_CAPTURE_RESTARTS: u32 = 3;
const RESTART_DELAY: Duration = Duration::from_secs(1);

fn ask_device_state_at_stop(device: &ID3D11Device, report: impl FnOnce(bool) + Send + 'static) {
    let device = device.clone();
    let stop_requested = std::time::Instant::now();
    let spawned = std::thread::Builder::new()
        .name("frameever-capture-device-state".to_owned())
        .spawn(move || {
            let called = std::time::Instant::now();
            let removed = unsafe { device.GetDeviceRemovedReason() }
                .err()
                .map(|error| error.code().0);
            let call_us = called.elapsed().as_micros() as u64;
            report(removed.is_none());
            let since_stop_request_us = stop_requested.elapsed().as_micros() as u64;
            match removed {
                Some(hresult) => warn!(
                    hresult = format!("0x{hresult:08x}"),
                    call_us,
                    since_stop_request_us,
                    "Screen capture device was removed before the recording stopped"
                ),
                None => debug!(
                    call_us,
                    since_stop_request_us, "Screen capture device is present at stop"
                ),
            }
        });
    if let Err(error) = spawned {
        warn!(%error, "Could not ask the screen capture device for its state at stop");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureClosureKind {
    DeviceRemoved { hresult: i32 },
    TargetLost,
    Transient,
}

fn classify_capture_closure(device: &ID3D11Device) -> CaptureClosureKind {
    unsafe {
        if let Err(e) = device.GetDeviceRemovedReason() {
            return CaptureClosureKind::DeviceRemoved {
                hresult: e.code().0,
            };
        }
    }
    CaptureClosureKind::TargetLost
}

#[derive(Debug, Clone)]
struct CaptureClosureEvent {
    kind: CaptureClosureKind,
    message: String,
}

struct CreateCapturerParams<'a> {
    display_id: &'a DisplayId,
    window_id: Option<&'a WindowId>,
    span: Option<&'a SpanLayout<DisplayId>>,
    settings: &'a scap_direct3d::Settings,
    plan: &'a CapturePlan,
    d3d_device: &'a ID3D11Device,
    video_tx: &'a mpsc::Sender<VideoFrame>,
    video_frame_counter: &'a Arc<AtomicU32>,
    video_drop_counter: &'a Arc<AtomicU32>,
    video_decimated_counter: &'a Arc<AtomicU32>,
    cadence_interval_hns: Option<i64>,
    expected_width: u32,
    expected_height: u32,
    frame_scaler: Arc<Mutex<WindowsFrameScaler>>,
    scaling_logged: Arc<AtomicBool>,
    scaled_frame_count: Arc<AtomicU32>,
    stall_health_tx: output_pipeline::HealthSender,
    first_frame: FirstScreenFrame,
    frame_accounting: Arc<ScreenFrameAccounting>,
}

struct SourceGaps {
    last: atomic::AtomicI64,
    over_50ms: AtomicU32,
    longest: atomic::AtomicI64,
}

impl SourceGaps {
    const fn new() -> Self {
        Self {
            last: atomic::AtomicI64::new(0),
            over_50ms: AtomicU32::new(0),
            longest: atomic::AtomicI64::new(0),
        }
    }

    fn arrived(&self, time_100ns: i64) {
        let last = self.last.swap(time_100ns, atomic::Ordering::Relaxed);
        if last == 0 || time_100ns <= last {
            return;
        }
        let gap = time_100ns - last;
        if gap > 100_000_000 {
            return;
        }
        if gap > 500_000 {
            self.over_50ms.fetch_add(1, atomic::Ordering::Relaxed);
        }
        self.longest.fetch_max(gap, atomic::Ordering::Relaxed);
    }

    fn take(&self) -> (u32, f64) {
        (
            self.over_50ms.swap(0, atomic::Ordering::Relaxed),
            self.longest.swap(0, atomic::Ordering::Relaxed) as f64 / 10_000.0,
        )
    }
}

static SOURCE_GAPS: SourceGaps = SourceGaps::new();

struct FrameDelivery {
    video_frame_counter: Arc<AtomicU32>,
    video_drop_counter: Arc<AtomicU32>,
    tx: mpsc::Sender<VideoFrame>,
    expected_width: u32,
    expected_height: u32,
    frame_scaler: Arc<Mutex<WindowsFrameScaler>>,
    scaling_logged: Arc<AtomicBool>,
    scaled_frame_count: Arc<AtomicU32>,
    stall_health_tx: output_pipeline::HealthSender,
    first_frame: FirstScreenFrame,
    frame_accounting: Arc<ScreenFrameAccounting>,
}

struct CadenceAdmission {
    gate: Option<FrameCadenceGate>,
    decimated: Arc<AtomicU32>,
}

impl CadenceAdmission {
    fn new(params: &CreateCapturerParams) -> Self {
        Self {
            gate: params.cadence_interval_hns.map(FrameCadenceGate::new),
            decimated: params.video_decimated_counter.clone(),
        }
    }

    fn admit(&mut self, capture_time: i64) -> bool {
        let admitted = self
            .gate
            .as_mut()
            .is_none_or(|gate| gate.admit(capture_time));
        if !admitted {
            self.decimated.fetch_add(1, atomic::Ordering::Relaxed);
        }
        admitted
    }
}

impl FrameDelivery {
    fn new(params: &CreateCapturerParams) -> Self {
        Self {
            video_frame_counter: params.video_frame_counter.clone(),
            video_drop_counter: params.video_drop_counter.clone(),
            tx: params.video_tx.clone(),
            expected_width: params.expected_width,
            expected_height: params.expected_height,
            frame_scaler: params.frame_scaler.clone(),
            scaling_logged: params.scaling_logged.clone(),
            scaled_frame_count: params.scaled_frame_count.clone(),
            stall_health_tx: params.stall_health_tx.clone(),
            first_frame: params.first_frame.clone(),
            frame_accounting: params.frame_accounting.clone(),
        }
    }

    fn drop_frame(&self) {
        self.video_drop_counter
            .fetch_add(1, atomic::Ordering::Relaxed);
        self.frame_accounting
            .record_callback_dropped(FrameLossCarry::default());
    }

    fn deliver(&mut self, capture_time: i64, frame: ScreenFrame) {
        SOURCE_GAPS.arrived(capture_time);
        let timestamp =
            Timestamp::PerformanceCounter(PerformanceCounterTimestamp::from_100ns(capture_time));
        let frame_width = frame.width();
        let frame_height = frame.height();
        let expected_width = self.expected_width;
        let expected_height = self.expected_height;

        let screen_frame = if frame_width != expected_width || frame_height != expected_height {
            let Ok(mut scaler_guard) = self.frame_scaler.lock() else {
                self.drop_frame();
                return;
            };

            if !self.scaling_logged.load(atomic::Ordering::Relaxed) {
                info!(
                    expected_width,
                    expected_height,
                    frame_width,
                    frame_height,
                    "Display resolution changed, scaling frames to match original dimensions"
                );
                self.scaling_logged.store(true, atomic::Ordering::Relaxed);
            }

            let scaled = scaler_guard.scale_frame(&frame);
            drop(scaler_guard);
            match scaled {
                Some(scaled) => {
                    let count = self
                        .scaled_frame_count
                        .fetch_add(1, atomic::Ordering::Relaxed)
                        + 1;
                    if count.is_multiple_of(300) {
                        debug!(scaled_frames = count, "Scaling frames");
                    }
                    scaled
                }
                None => {
                    self.drop_frame();
                    return;
                }
            }
        } else {
            if self.scaling_logged.swap(false, atomic::Ordering::Relaxed) {
                let count = self.scaled_frame_count.swap(0, atomic::Ordering::Relaxed);
                info!(
                    scaled_frames = count,
                    "Display dimensions restored, resuming direct capture"
                );
                if let Ok(mut guard) = self.frame_scaler.lock() {
                    guard.state = None;
                }
            }
            frame
        };

        match output_pipeline::send_with_stall_budget_futures(
            &mut self.tx,
            VideoFrame {
                frame: screen_frame,
                timestamp,
            },
            "screen-video",
            &self.stall_health_tx,
        ) {
            output_pipeline::StallSendOutcome::Sent => {
                self.video_frame_counter
                    .fetch_add(1, atomic::Ordering::Relaxed);
                self.first_frame.complete(Ok(()));
            }
            output_pipeline::StallSendOutcome::StalledAndDropped { .. } => self.drop_frame(),
            output_pipeline::StallSendOutcome::Disconnected => {
                self.video_drop_counter
                    .fetch_add(1, atomic::Ordering::Relaxed);
            }
        }
    }
}

struct SpanDelivery {
    compositor: SpanCompositor,
    admission: CadenceAdmission,
    delivery: FrameDelivery,
    last_capture_time: Option<i64>,
    waiting: SpanStartGate,
}

const SPAN_START_WAIT_HNS: i64 = 2_500_000;

struct SpanStartGate {
    unseen: Vec<bool>,
    first_arrival: Option<i64>,
}

impl SpanStartGate {
    fn new(pieces: usize) -> Self {
        Self {
            unseen: vec![true; pieces],
            first_arrival: None,
        }
    }

    fn ready(&mut self, piece: usize, capture_time: i64) -> bool {
        if let Some(unseen) = self.unseen.get_mut(piece) {
            *unseen = false;
        }
        let first = *self.first_arrival.get_or_insert(capture_time);
        !self.unseen.contains(&true) || capture_time - first >= SPAN_START_WAIT_HNS
    }
}

impl SpanDelivery {
    fn arrive(
        &mut self,
        piece: usize,
        frame: scap_direct3d::Frame,
        dest_x: u32,
        dest_y: u32,
    ) -> windows::core::Result<()> {
        let capture_time = frame.system_relative_time().Duration;
        self.compositor.place(
            frame.texture(),
            frame.width(),
            frame.height(),
            dest_x,
            dest_y,
        );
        drop(frame);
        let capture_time = match self.last_capture_time {
            Some(last) if capture_time <= last => last + 1,
            _ => capture_time,
        };
        self.last_capture_time = Some(capture_time);
        if !self.waiting.ready(piece, capture_time) || !self.admission.admit(capture_time) {
            return Ok(());
        }
        match self.compositor.compose() {
            Ok(composed) => self
                .delivery
                .deliver(capture_time, ScreenFrame::Composed(composed)),
            Err(error) => {
                warn!(%error, "Failed to compose cross-display frame");
                self.delivery.drop_frame();
            }
        }
        Ok(())
    }
}

fn piece_crop(source: PixelRect) -> D3D11_BOX {
    let left = source.x.max(0) as u32;
    let top = source.y.max(0) as u32;
    D3D11_BOX {
        left,
        top,
        right: left + source.width,
        bottom: top + source.height,
        front: 0,
        back: 1,
    }
}

fn display_capture_item(
    display_id: &DisplayId,
) -> anyhow::Result<::windows::Graphics::Capture::GraphicsCaptureItem> {
    Display::from_id(display_id)
        .ok_or_else(|| anyhow!("Display not found for ID: {display_id:?}"))?
        .raw_handle()
        .try_as_capture_item()
        .map_err(|e| anyhow!("Failed to create GraphicsCaptureItem: {e}"))
}

fn closed_callback(
    params: &CreateCapturerParams,
    error_tx: &mpsc::Sender<CaptureClosureEvent>,
) -> impl FnMut() -> windows::core::Result<()> + Send + 'static {
    let first_frame = params.first_frame.clone();
    let mut err_tx = error_tx.clone();
    let device_for_callback = params.d3d_device.clone();
    move || {
        let kind = classify_capture_closure(&device_for_callback);
        let message = match kind {
            CaptureClosureKind::DeviceRemoved { hresult } => {
                format!("d3d11 device removed (hresult=0x{hresult:08x})")
            }
            CaptureClosureKind::TargetLost => "capture target lost".to_string(),
            CaptureClosureKind::Transient => "capture closed".to_string(),
        };
        first_frame.complete(Err(message.clone()));
        drop(err_tx.try_send(CaptureClosureEvent { kind, message }));
        Ok(())
    }
}

enum Capture {
    Graphics(scap_direct3d::Capturer),
    Duplication(scap_direct3d::DuplicationCapturer),
}

impl Capture {
    fn start(&mut self) -> windows::core::Result<()> {
        match self {
            Self::Graphics(capturer) => capturer.start(),
            Self::Duplication(capturer) => capturer.start(),
        }
    }

    fn stop(&mut self) -> windows::core::Result<()> {
        match self {
            Self::Graphics(capturer) => capturer.stop(),
            Self::Duplication(capturer) => capturer.stop(),
        }
    }
}

fn capture_window(id: &WindowId) -> anyhow::Result<Window> {
    Window::from_id(id).ok_or_else(|| anyhow!("Window not found for ID: {id:?}"))
}

fn create_d3d_capturers(
    params: &CreateCapturerParams,
    error_tx: &mpsc::Sender<CaptureClosureEvent>,
) -> anyhow::Result<Vec<Capture>> {
    match params.span {
        Some(span) => Ok(create_span_capturers(params, span, error_tx)?
            .into_iter()
            .map(Capture::Graphics)
            .collect()),
        None if params.plan.apis.contains(&CaptureApi::DesktopDuplication) => {
            let capture = display_capture(
                create_duplication_capturer(params, error_tx).map(Capture::Duplication),
                || create_d3d_capturer(params, error_tx, None).map(Capture::Graphics),
            )?;
            Ok(vec![capture])
        }
        None => {
            let window = params.window_id.map(capture_window).transpose()?;
            Ok(vec![Capture::Graphics(create_d3d_capturer(
                params, error_tx, window,
            )?)])
        }
    }
}

fn display_capture<T>(
    duplication: anyhow::Result<T>,
    wgc: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    duplication.or_else(|error| {
        warn!(%error, "Desktop duplication unavailable, capturing the display with WGC");
        wgc().map_err(|wgc| anyhow!("Desktop duplication failed: {error:#}; WGC failed: {wgc:#}"))
    })
}

fn create_duplication_capturer(
    params: &CreateCapturerParams,
    error_tx: &mpsc::Sender<CaptureClosureEvent>,
) -> anyhow::Result<scap_direct3d::DuplicationCapturer> {
    let monitor = Display::from_id(params.display_id)
        .ok_or_else(|| anyhow!("Display not found for ID: {:?}", params.display_id))?
        .raw_handle()
        .inner();
    let mut admission = CadenceAdmission::new(params);
    let mut delivery = FrameDelivery::new(params);
    let capturer = scap_direct3d::DuplicationCapturer::new(
        monitor,
        params.settings.crop,
        params.d3d_device.clone(),
        params.settings.is_cursor_capture_enabled.unwrap_or(true),
        move |capture_time: ::windows::Foundation::TimeSpan| admission.admit(capture_time.Duration),
        move |frame| {
            let capture_time = frame.system_relative_time();
            delivery.deliver(capture_time.Duration, ScreenFrame::Captured(frame));
            Ok(())
        },
        closed_callback(params, error_tx),
    )?;
    info!("Capturing the display with desktop duplication");
    Ok(capturer)
}

fn create_span_capturers(
    params: &CreateCapturerParams,
    span: &SpanLayout<DisplayId>,
    error_tx: &mpsc::Sender<CaptureClosureEvent>,
) -> anyhow::Result<Vec<scap_direct3d::Capturer>> {
    let compositor = SpanCompositor::new(
        params.d3d_device,
        span.width,
        span.height,
        params.settings.pixel_format,
    )
    .map_err(|e| anyhow!("Failed to create cross-display canvas: {e}"))?;
    info!(
        width = span.width,
        height = span.height,
        displays = span.pieces.len(),
        "Capturing an area across displays"
    );
    let shared = Arc::new(Mutex::new(SpanDelivery {
        compositor,
        admission: CadenceAdmission::new(params),
        delivery: FrameDelivery::new(params),
        last_capture_time: None,
        waiting: SpanStartGate::new(span.pieces.len()),
    }));
    span.pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            let settings = scap_direct3d::Settings {
                crop: Some(piece_crop(piece.source)),
                ..params.settings.clone()
            };
            let shared = shared.clone();
            let first_frame = params.first_frame.clone();
            let (dest_x, dest_y) = (piece.dest_x, piece.dest_y);
            scap_direct3d::Capturer::new(
                display_capture_item(&piece.display)?,
                settings,
                move |frame| {
                    let result = shared
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .arrive(index, frame, dest_x, dest_y);
                    if let Err(error) = &result {
                        first_frame
                            .complete(Err(format!("Windows first screen frame failed: {error}")));
                    }
                    result
                },
                closed_callback(params, error_tx),
                Some(params.d3d_device.clone()),
            )
            .map_err(|e| anyhow!("{e}"))
        })
        .collect()
}

fn create_d3d_capturer(
    params: &CreateCapturerParams,
    error_tx: &mpsc::Sender<CaptureClosureEvent>,
    window: Option<Window>,
) -> anyhow::Result<scap_direct3d::Capturer> {
    let capture_item = match window {
        Some(window) => window
            .raw_handle()
            .try_as_capture_item()
            .map_err(|e| anyhow!("Failed to create GraphicsCaptureItem: {e}"))?,
        None => display_capture_item(params.display_id)?,
    };

    let mut admission = CadenceAdmission::new(params);
    let mut delivery = FrameDelivery::new(params);
    let first_frame = params.first_frame.clone();
    scap_direct3d::Capturer::new_with_admission(
        capture_item,
        params.settings.clone(),
        move |capture_time: ::windows::Foundation::TimeSpan| admission.admit(capture_time.Duration),
        move |frame| {
            let result = (|| {
                let capture_time = frame.system_relative_time();
                if frame.width() == 0 || frame.height() == 0 {
                    return Err(windows::core::Error::new(
                        windows::Win32::Foundation::E_INVALIDARG,
                        "Empty screen frame",
                    ));
                }
                delivery.deliver(capture_time.Duration, ScreenFrame::Captured(frame));
                Ok(())
            })();
            if let Err(error) = &result {
                first_frame.complete(Err(format!("Windows first screen frame failed: {error}")));
            }
            result
        },
        closed_callback(params, error_tx),
        Some(params.d3d_device.clone()),
    )
    .map_err(|e| anyhow!("{e}"))
}

fn report_creation_failure(
    error: anyhow::Error,
    ctrl_rx: &std::sync::mpsc::Receiver<VideoControl>,
) {
    let message = format!("Failed to create D3D capturer: {error:#}");
    error!("{message}");
    while let Ok(control) = ctrl_rx.recv() {
        match control {
            VideoControl::Start(reply) => {
                let _ = reply.send(Err(anyhow!(message.clone())));
            }
            VideoControl::Stop(reply) => {
                let _ = reply.send(Ok(()));
                break;
            }
            VideoControl::Restart | VideoControl::RecreateDevice => {}
        }
    }
}

fn start_capturers(capturers: &mut [Capture]) -> anyhow::Result<()> {
    if capturers.is_empty() {
        return Err(anyhow!("No capturer available"));
    }
    for capturer in capturers.iter_mut() {
        capturer.start()?;
    }
    Ok(())
}

fn stop_capturers(capturers: &mut Vec<Capture>) -> anyhow::Result<()> {
    let mut result = Ok(());
    for mut capturer in capturers.drain(..) {
        if let Err(error) = capturer.stop() {
            result = Err(error.into());
        }
    }
    result
}

impl output_pipeline::VideoSource for VideoSource {
    type Config = VideoSourceConfig;
    type Frame = VideoFrame;

    async fn setup(
        VideoSourceConfig {
            video_info,
            display_id,
            window_id,
            span,
            settings,
            plan,
            d3d_device,
            frame_accounting,
        }: Self::Config,
        video_tx: mpsc::Sender<Self::Frame>,
        ctx: &mut output_pipeline::SetupCtx,
    ) -> anyhow::Result<Self>
    where
        Self: Sized,
    {
        let (error_tx, mut error_rx) = mpsc::channel::<CaptureClosureEvent>(4);
        let (ctrl_tx, ctrl_rx) = std::sync::mpsc::channel::<VideoControl>();
        let ctrl_tx = Arc::new(ctrl_tx);
        let monitor_ctrl_tx = Arc::downgrade(&ctrl_tx);

        let (first_tx, first_rx) = oneshot::channel();
        let first_frame = FirstScreenFrame(Arc::new(Mutex::new(Some(first_tx))));
        let tokio_rt = tokio::runtime::Handle::current();
        let restart_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));

        let expected_width = video_info.width;
        let expected_height = video_info.height;
        let frame_scaler = Arc::new(Mutex::new(WindowsFrameScaler::new(
            expected_width,
            expected_height,
            Direct3DCapture::PIXEL_FORMAT,
            d3d_device.clone(),
        )));
        let scaling_logged: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        let scaled_frame_count: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));

        let cadence_interval_hns = if std::env::var("FRAMEEVER_DISABLE_CAPTURE_CADENCE").is_ok() {
            info!("Capture cadence gate disabled via FRAMEEVER_DISABLE_CAPTURE_CADENCE");
            None
        } else {
            let fps = video_info.fps();
            (fps > 0).then(|| 10_000_000i64 / fps as i64)
        };

        let stats_health_tx = ctx.health_tx().clone();
        let capture_at_stop = ctx.screen_capture_at_stop();
        ctx.tasks().spawn_thread("d3d-capture-thread", {
            let restart_counter = restart_counter.clone();
            let frame_scaler = frame_scaler.clone();
            let scaling_logged = scaling_logged.clone();
            let scaled_frame_count = scaled_frame_count.clone();
            let stats_health_tx = stats_health_tx.clone();
            move || {
                frameever_mediafoundation_utils::thread_init();

                let video_frame_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
                let video_drop_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
                let video_decimated_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
                let cancel_token = CancellationToken::new();
                let mut error_tx = error_tx;
                let mut d3d_device = d3d_device;

                macro_rules! build_params {
                    ($device:expr) => {
                        CreateCapturerParams {
                            display_id: &display_id,
                            window_id: window_id.as_ref(),
                            span: span.as_ref(),
                            settings: &settings,
                            plan: &plan,
                            d3d_device: $device,
                            video_tx: &video_tx,
                            video_frame_counter: &video_frame_counter,
                            video_drop_counter: &video_drop_counter,
                            video_decimated_counter: &video_decimated_counter,
                            cadence_interval_hns,
                            expected_width,
                            expected_height,
                            frame_scaler: frame_scaler.clone(),
                            scaling_logged: scaling_logged.clone(),
                            scaled_frame_count: scaled_frame_count.clone(),
                            stall_health_tx: stats_health_tx.clone(),
                            first_frame: first_frame.clone(),
                            frame_accounting: frame_accounting.clone(),
                        }
                    };
                }

                let mut capturers = match create_d3d_capturers(&build_params!(&d3d_device), &error_tx) {
                    Ok(capturers) => capturers,
                    Err(error) => {
                        report_creation_failure(error, &ctrl_rx);
                        return Ok(());
                    }
                };

                let reply = match ctrl_rx.recv() {
                    Ok(VideoControl::Start(reply)) => reply,
                    Ok(VideoControl::Stop(reply)) => {
                        let _ = reply.send(stop_capturers(&mut capturers));
                        return Ok(());
                    }
                    _ => return Err(anyhow!("Control channel disconnected before Start")),
                };
                tokio_rt.spawn(
                    {
                        let video_frame_counter = video_frame_counter.clone();
                        let video_drop_counter = video_drop_counter.clone();
                        let video_decimated_counter = video_decimated_counter.clone();
                        let restart_counter = restart_counter.clone();
                        let scaled_frame_count = scaled_frame_count.clone();
                        let stats_health_tx = stats_health_tx.clone();
                        async move {
                            loop {
                                tokio::time::sleep(Duration::from_secs(5)).await;
                                let captured = video_frame_counter.load(atomic::Ordering::Relaxed);
                                let dropped = video_drop_counter.load(atomic::Ordering::Relaxed);
                                let decimated =
                                    video_decimated_counter.load(atomic::Ordering::Relaxed);
                                let restarts = restart_counter.load(atomic::Ordering::Relaxed);
                                let scaled = scaled_frame_count.load(atomic::Ordering::Relaxed);
                                // Decimated frames are the cadence gate doing
                                // its job on a high-refresh monitor, not a
                                // health problem; keep them out of drop rate.
                                let total = captured + dropped;
                                if dropped > 0 || restarts > 0 || scaled > 0 {
                                    let drop_pct = if total > 0 {
                                        100.0 * dropped as f64 / total as f64
                                    } else {
                                        0.0
                                    };
                                    warn!(
                                        captured = captured,
                                        dropped = dropped,
                                        drop_pct = format!("{:.1}%", drop_pct),
                                        decimated = decimated,
                                        restarts = restarts,
                                        scaled_frames = scaled,
                                        "Screen capture stats"
                                    );
                                    if drop_pct > 5.0 {
                                        output_pipeline::emit_health(
                                            &stats_health_tx,
                                            output_pipeline::PipelineHealthEvent::FrameDropRateHigh {
                                                source: "screen-video".to_string(),
                                                rate_pct: drop_pct,
                                            },
                                        );
                                    }
                                } else {
                                    let (gaps_over_50ms, longest_gap_ms) = SOURCE_GAPS.take();
                                    debug!(
                                        captured = captured,
                                        decimated = decimated,
                                        gaps_over_50ms,
                                        longest_gap_ms,
                                        "Screen capture frames"
                                    );
                                }
                            }
                        }
                    }
                    .with_cancellation_token_owned(cancel_token.clone())
                    .in_current_span(),
                );
                let drop_guard = cancel_token.drop_guard();

                trace!("Starting D3D capturer");
                let _composing = plan
                    .keep_composing
                    .then(|| Display::from_id(&display_id))
                    .flatten()
                    .and_then(|display| display.raw_handle().physical_position())
                    .and_then(|at| {
                        crate::keep_composing::KeepComposing::at((at.x() as i32, at.y() as i32))
                    });
                let start_result = start_capturers(&mut capturers);
                if let Err(ref e) = start_result {
                    error!("Failed to start D3D capturer: {}", e);
                }
                if reply.send(start_result).is_err() {
                    warn!("Windows capture startup cancelled, waiting for Stop");
                }

                loop {
                    match ctrl_rx.recv() {
                        Ok(VideoControl::Stop(reply)) => {
                            let at_stop = capture_at_stop.clone();
                            ask_device_state_at_stop(&d3d_device, move |delivering| {
                                at_stop.report(delivering)
                            });
                            let _ = reply.send(stop_capturers(&mut capturers));
                            break;
                        }
                        Ok(VideoControl::RecreateDevice) => {
                            warn!("Recreating D3D device after device-lost");
                            drop(stop_capturers(&mut capturers));
                            match crate::capture_pipeline::create_d3d_device(plan.engine) {
                                Ok(new_device) => {
                                    info!("Recreated D3D device after device-lost");
                                    d3d_device = new_device;
                                    frame_scaler
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .replace_device(d3d_device.clone());
                                }
                                Err(e) => {
                                    error!(error = %e, "Failed to recreate D3D device");
                                    let _ = error_tx.try_send(CaptureClosureEvent {
                                        kind: CaptureClosureKind::Transient,
                                        message: format!("recreate_device_failed: {e}"),
                                    });
                                    continue;
                                }
                            }
                            match create_d3d_capturers(&build_params!(&d3d_device), &error_tx) {
                                Ok(mut new_caps) => match start_capturers(&mut new_caps) {
                                    Ok(()) => {
                                        info!(
                                            "Windows screen capture resumed after device recreation"
                                        );
                                        output_pipeline::emit_health(
                                            &stats_health_tx,
                                            output_pipeline::PipelineHealthEvent::SourceRestarted,
                                        );
                                        capturers = new_caps;
                                    }
                                    Err(e) => {
                                        warn!(error = %e, "Failed to start capturer after device recreation");
                                        let _ = error_tx.try_send(CaptureClosureEvent {
                                            kind: CaptureClosureKind::Transient,
                                            message: format!("recreate_start_failed: {e}"),
                                        });
                                    }
                                },
                                Err(e) => {
                                    warn!(error = %e, "Failed to recreate capturer after device recreation");
                                    let _ = error_tx.try_send(CaptureClosureEvent {
                                        kind: CaptureClosureKind::Transient,
                                        message: format!("recreate_capturer_failed: {e}"),
                                    });
                                }
                            }
                        }
                        Ok(VideoControl::Restart) => {
                            info!("Restarting Windows screen capture");
                            output_pipeline::emit_health(
                                &stats_health_tx,
                                output_pipeline::PipelineHealthEvent::SourceRestarting,
                            );
                            drop(stop_capturers(&mut capturers));

                            match create_d3d_capturers(&build_params!(&d3d_device), &error_tx) {
                                Ok(mut new_caps) => match start_capturers(&mut new_caps) {
                                    Ok(()) => {
                                        let count = restart_counter
                                            .fetch_add(1, atomic::Ordering::Relaxed)
                                            + 1;
                                        info!(
                                            restart_count = count,
                                            "Windows screen capture restarted successfully"
                                        );
                                        output_pipeline::emit_health(
                                            &stats_health_tx,
                                            output_pipeline::PipelineHealthEvent::SourceRestarted,
                                        );
                                        capturers = new_caps;
                                    }
                                    Err(e) => {
                                        warn!(error = %e, "Failed to start restarted capturer");
                                        let _ = error_tx.try_send(CaptureClosureEvent {
                                            kind: CaptureClosureKind::Transient,
                                            message: format!("restart_start_failed: {e}"),
                                        });
                                    }
                                },
                                Err(e) => {
                                    warn!(error = %e, "Failed to recreate capturer");
                                    let _ = error_tx.try_send(CaptureClosureEvent {
                                        kind: CaptureClosureKind::Transient,
                                        message: format!("restart_create_failed: {e}"),
                                    });
                                }
                            }
                        }
                        Ok(VideoControl::Start(_)) => {}
                        Err(_) => break,
                    }
                }

                drop(drop_guard);

                Ok(())
            }
        });

        let monitor_health_tx = ctx.health_tx().clone();
        ctx.tasks().spawn("d3d-capture", async move {
            let mut restart_count = 0u32;

            while let Some(event) = error_rx.next().await {
                let is_device_lost = matches!(event.kind, CaptureClosureKind::DeviceRemoved { .. });
                match event.kind {
                    CaptureClosureKind::DeviceRemoved { hresult } => {
                        error!(
                            hresult = format!("0x{:08x}", hresult),
                            message = %event.message,
                            "Windows D3D device removed"
                        );
                        output_pipeline::emit_health(
                            &monitor_health_tx,
                            output_pipeline::PipelineHealthEvent::DeviceLost {
                                subsystem: "d3d11".to_string(),
                            },
                        );
                    }
                    CaptureClosureKind::TargetLost => {
                        warn!(message = %event.message, "Windows capture target lost");
                        output_pipeline::emit_health(
                            &monitor_health_tx,
                            output_pipeline::PipelineHealthEvent::CaptureTargetLost {
                                target: "display".to_string(),
                            },
                        );
                        return Err(anyhow!("Windows capture target lost: {}", event.message));
                    }
                    CaptureClosureKind::Transient => {}
                }

                if restart_count < MAX_CAPTURE_RESTARTS {
                    restart_count += 1;
                    warn!(
                        restart_count,
                        max_restarts = MAX_CAPTURE_RESTARTS,
                        message = %event.message,
                        "Windows capture interrupted, attempting restart"
                    );
                    tokio::time::sleep(RESTART_DELAY).await;
                    let control = if is_device_lost {
                        VideoControl::RecreateDevice
                    } else {
                        VideoControl::Restart
                    };
                    let Some(sender) = monitor_ctrl_tx.upgrade() else {
                        return Ok(());
                    };
                    if sender.send(control).is_err() {
                        return Err(anyhow!("Failed to send restart signal to capture thread"));
                    }
                    continue;
                }

                return Err(anyhow!(
                    "Windows screen capture failed after {} restart attempts: {}",
                    MAX_CAPTURE_RESTARTS,
                    event.message
                ));
            }

            Ok(())
        });

        Ok(Self {
            video_info,
            ctrl_tx,
            first_frame: Some(first_rx),
        })
    }

    fn video_info(&self) -> VideoInfo {
        self.video_info
    }

    fn start(&mut self) -> futures::future::BoxFuture<'_, anyhow::Result<()>> {
        let (tx, rx) = oneshot::channel();
        let sent = self.ctrl_tx.send(VideoControl::Start(tx));

        let first_frame = self.first_frame.take();
        async move {
            tokio::time::timeout(Duration::from_secs(5), async move {
                sent.map_err(|_| anyhow!("Windows capture thread exited before Start"))?;
                rx.await
                    .map_err(|_| anyhow!("Windows capture thread lost Start acknowledgement"))??;
                wait_for_first_screen_frame(
                    first_frame.ok_or_else(|| anyhow!("Windows screen source already started"))?,
                    Duration::from_secs(5),
                )
                .await
            })
            .await
            .map_err(|_| {
                anyhow!("Windows screen startup did not acknowledge an accepted frame within 5s")
            })?
        }
        .boxed()
    }

    fn stop(&mut self) -> futures::future::BoxFuture<'_, anyhow::Result<()>> {
        let (tx, rx) = oneshot::channel();
        let sent = self.ctrl_tx.send(VideoControl::Stop(tx));

        async move {
            sent.map_err(|_| anyhow!("Windows capture thread exited before Stop"))?;
            rx.await
                .map_err(|_| anyhow!("Windows capture thread lost Stop acknowledgement"))?
        }
        .boxed()
    }
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum StartCapturingError {
    #[error("AlreadyCapturing")]
    AlreadyCapturing,
    #[error("CreateCapturer/{0}")]
    CreateCapturer(scap_direct3d::NewCapturerError),
    #[error("StartCapturer/{0}")]
    StartCapturer(::windows::core::Error),
}

const DEVICE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const SILENCE_CHUNK_DURATION: Duration = Duration::from_millis(20);
const SILENCE_CHUNKS_ON_SWITCH: usize = 5;

#[derive(Clone, Debug, Default)]
pub struct SystemAudioSourceConfig {
    app: Option<(u32, AppAudioMonitor)>,
}

enum SystemAudioCapturer {
    Device(scap_cpal::Capturer),
    Process(ProcessAudioCapture),
}

impl SystemAudioCapturer {
    fn play(&self) -> anyhow::Result<()> {
        match self {
            Self::Device(capturer) => capturer.play().map_err(|e| anyhow!("{e}")),
            Self::Process(capturer) => {
                capturer.play();
                Ok(())
            }
        }
    }

    fn pause(&self) -> anyhow::Result<()> {
        match self {
            Self::Device(capturer) => capturer.pause().map_err(|e| anyhow!("{e}")),
            Self::Process(capturer) => {
                capturer.pause();
                Ok(())
            }
        }
    }
}

struct CapturerState {
    capturer: Option<SystemAudioCapturer>,
    is_started: bool,
    device_name: String,
}

pub struct SystemAudioSource {
    state: Arc<std::sync::Mutex<CapturerState>>,
    cancel_token: CancellationToken,
    audio_info: AudioInfo,
}

struct SystemAudioResampler {
    context: ffmpeg::software::resampling::Context,
}

impl SystemAudioResampler {
    fn create(source_info: &AudioInfo, target_info: &AudioInfo) -> Option<Self> {
        // The capture frames come from `scap_ffmpeg::DataExt::as_ffmpeg`, which tags
        // them with `ChannelLayout::default(channels)`. swr revalidates each frame's
        // layout against the context and silently drops it on a mismatch, so the
        // context must use the same `default` layout — the named `channel_layout()`
        // masks diverge for 3/4/5/6-channel devices (e.g. a 5.1 loopback output) and
        // would silence system audio entirely.
        let source_layout = source_info.packed_channel_layout();
        let context = ffmpeg::software::resampler(
            (
                source_info.sample_format,
                source_layout,
                source_info.sample_rate,
            ),
            (
                target_info.sample_format,
                target_info.channel_layout(),
                target_info.sample_rate,
            ),
        )
        .ok()?;
        Some(Self { context })
    }

    fn resample(
        &mut self,
        input: ffmpeg::frame::Audio,
        timestamp: Timestamp,
    ) -> Option<AudioFrame> {
        let input_samples = input.samples();
        let src_rate = self.context.input().rate.max(1) as u64;
        let target = *self.context.output();
        let dst_rate = target.rate.max(1) as u64;

        let pending_output_samples = self
            .context
            .delay()
            .map(|d| d.output.max(0) as u64)
            .unwrap_or(0);
        let resampled_from_input = (input_samples as u64)
            .saturating_mul(dst_rate)
            .div_ceil(src_rate);
        let capacity = pending_output_samples
            .saturating_add(resampled_from_input)
            .saturating_add(16)
            .min(i32::MAX as u64) as usize;

        let mut output = ffmpeg::frame::Audio::new(target.format, capacity, target.channel_layout);
        self.context.run(&input, &mut output).ok()?;
        if output.samples() == 0 {
            return None;
        }
        // Use the input frame's capture timestamp directly (no resampler-delay offset):
        // the muxer reconciles the timeline via capture timestamps + sample counts, and
        // subtracting the swr delay makes resampled frames overlap, causing the muxer to
        // drop ~0.8s of audio up front (see the mic path for the same fix).
        Some(AudioFrame::new(output, timestamp))
    }
}

fn sound_process(window: &WindowId) -> anyhow::Result<u32> {
    if !process_audio::is_supported() {
        return Err(anyhow!("This Windows version cannot isolate app audio"));
    }
    Window::from_id_direct(window)
        .and_then(|window| window.raw_handle().app_process_id())
        .ok_or_else(|| {
            anyhow!("Cannot isolate app audio because the window's process is unavailable")
        })
}

fn get_current_device_name() -> String {
    let host = cpal::default_host();
    host.default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default()
}

fn create_silence_frame(info: &AudioInfo, sample_count: usize) -> ffmpeg::frame::Audio {
    let mut frame =
        ffmpeg::frame::Audio::new(info.sample_format, sample_count, info.channel_layout());
    for i in 0..frame.planes() {
        frame.data_mut(i).fill(0);
    }
    frame.set_rate(info.sample_rate);
    frame
}

fn deliver_system_audio(
    tx: &mut mpsc::Sender<AudioFrame>,
    frame: AudioFrame,
    frame_counter: &AtomicU32,
    drop_counter: &AtomicU32,
    last_timestamp: &std::sync::Mutex<Option<Timestamp>>,
    stall_health_tx: &output_pipeline::HealthSender,
) {
    if let Ok(mut guard) = last_timestamp.lock() {
        *guard = Some(frame.timestamp);
    }
    match output_pipeline::send_with_stall_budget_futures(
        tx,
        frame,
        "screen-system-audio",
        stall_health_tx,
    ) {
        output_pipeline::StallSendOutcome::Sent => {
            frame_counter.fetch_add(1, atomic::Ordering::Relaxed);
        }
        output_pipeline::StallSendOutcome::StalledAndDropped { .. }
        | output_pipeline::StallSendOutcome::Disconnected => {
            drop_counter.fetch_add(1, atomic::Ordering::Relaxed);
        }
    }
}

fn create_system_audio_capturer(
    mut tx: mpsc::Sender<AudioFrame>,
    frame_counter: Arc<AtomicU32>,
    drop_counter: Arc<AtomicU32>,
    error_flag: Arc<AtomicBool>,
    last_timestamp: Arc<std::sync::Mutex<Option<Timestamp>>>,
    _target_info: AudioInfo,
    stall_health_tx: output_pipeline::HealthSender,
    app: Option<(u32, AppAudioMonitor)>,
) -> anyhow::Result<SystemAudioCapturer> {
    if let Some((process_id, monitor)) = app {
        let on_audio = move |samples: &[f32], timestamp| {
            let mut frame = create_silence_frame(
                &process_audio::INFO,
                samples.len() / process_audio::INFO.channels,
            );
            let bytes = size_of_val(samples);
            frame.data_mut(0)[..bytes].copy_from_slice(unsafe {
                std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), bytes)
            });
            deliver_system_audio(
                &mut tx,
                AudioFrame::new(frame, timestamp),
                &frame_counter,
                &drop_counter,
                &last_timestamp,
                &stall_health_tx,
            );
        };
        let on_error = move |error| {
            warn!(%error, "App sound stream error");
            error_flag.store(true, atomic::Ordering::Relaxed);
        };
        return ProcessAudioCapture::monitored(process_id, monitor, on_audio, on_error)
            .map(SystemAudioCapturer::Process);
    }
    let device_info = Direct3DCapture::audio_info();
    let target_info = crate::sources::audio_mixer::AudioMixer::INFO;
    let device_differs_from_target = !device_info.matches_format(&target_info);
    let mut capture_clock =
        crate::sources::capture_clock::CaptureClock::new(frameever_timestamp::Timestamps::now());

    let mut resampler = if device_differs_from_target {
        info!(
            device_rate = device_info.sample_rate,
            device_channels = device_info.channels,
            device_format = ?device_info.sample_format,
            target_rate = target_info.sample_rate,
            target_channels = target_info.channels,
            target_format = ?target_info.sample_format,
            "System audio device differs from output target, creating resampler"
        );
        SystemAudioResampler::create(&device_info, &target_info)
    } else {
        None
    };

    scap_cpal::create_capturer(
        {
            let frame_counter = frame_counter.clone();
            let drop_counter = drop_counter.clone();
            let last_timestamp = last_timestamp.clone();
            move |data, info, config| {
                use scap_ffmpeg::*;

                thread_local! {
                    static MMCSS_HANDLE: std::cell::RefCell<
                        Option<frameever_mediafoundation_utils::MmcssAudioHandle>,
                    > = const { std::cell::RefCell::new(None) };
                }
                MMCSS_HANDLE.with(|cell| {
                    let mut h = cell.borrow_mut();
                    if h.is_none() {
                        *h = frameever_mediafoundation_utils::MmcssAudioHandle::register_audio();
                    }
                });

                let buffer_duration = Duration::from_secs_f64(
                    data.len() as f64
                        / f64::from(config.channels.max(1))
                        / f64::from(config.sample_rate.0.max(1)),
                );
                let timestamp = capture_clock.timestamp(
                    Timestamp::from_cpal(info.timestamp().capture),
                    std::time::Instant::now(),
                    buffer_duration,
                );
                let raw_frame = data.as_ffmpeg(config);

                let frame = if let Some(ref mut ctx) = resampler {
                    match ctx.resample(raw_frame, timestamp) {
                        Some(f) => f,
                        None => {
                            drop_counter.fetch_add(1, atomic::Ordering::Relaxed);
                            return;
                        }
                    }
                } else {
                    AudioFrame::new(raw_frame, timestamp)
                };

                deliver_system_audio(
                    &mut tx,
                    frame,
                    &frame_counter,
                    &drop_counter,
                    &last_timestamp,
                    &stall_health_tx,
                );
            }
        },
        {
            let error_flag = error_flag.clone();
            move |e| {
                warn!("System audio CPAL stream error: {e}");
                error_flag.store(true, atomic::Ordering::Relaxed);
            }
        },
    )
    .map(SystemAudioCapturer::Device)
    .map_err(|e| anyhow!("{e}"))
}

impl output_pipeline::AudioSource for SystemAudioSource {
    type Config = SystemAudioSourceConfig;

    fn setup(
        SystemAudioSourceConfig { app }: Self::Config,
        tx: mpsc::Sender<AudioFrame>,
        ctx: &mut SetupCtx,
    ) -> impl Future<Output = anyhow::Result<Self>> + 'static
    where
        Self: Sized,
    {
        let cancel_token = ctx.stop_token().child_token();

        ctx.tasks().spawn("system-audio", {
            let cancel = cancel_token.clone();
            async move {
                cancel.cancelled().await;
                Ok(())
            }
        });

        let audio_info = crate::sources::audio_mixer::AudioMixer::INFO;
        let device_name = get_current_device_name();

        let frame_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
        let drop_counter: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
        let error_flag = Arc::new(AtomicBool::new(false));
        let last_timestamp: Arc<std::sync::Mutex<Option<Timestamp>>> =
            Arc::new(std::sync::Mutex::new(None));
        let device_switch_count: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));
        let silence_frame_count: Arc<AtomicU32> = Arc::new(AtomicU32::new(0));

        let process_id = app.as_ref().map(|(pid, _)| *pid);
        let stall_health_tx_for_setup = ctx.health_tx().clone();
        let setup_result = create_system_audio_capturer(
            tx.clone(),
            frame_counter.clone(),
            drop_counter.clone(),
            error_flag.clone(),
            last_timestamp.clone(),
            audio_info,
            stall_health_tx_for_setup,
            app.clone(),
        );

        let state = Arc::new(std::sync::Mutex::new(CapturerState {
            capturer: None,
            is_started: false,
            device_name,
        }));

        let stall_health_tx_for_watcher = ctx.health_tx().clone();
        let runtime = tokio::runtime::Handle::current();
        ctx.tasks().spawn_thread("system-audio-watcher", {
            let state = state.clone();
            let mut watcher_tx = tx.clone();
            let frame_counter = frame_counter.clone();
            let drop_counter = drop_counter.clone();
            let error_flag = error_flag.clone();
            let last_timestamp = last_timestamp.clone();
            let cancel = cancel_token.clone();
            let device_switch_count = device_switch_count.clone();
            let silence_frame_count = silence_frame_count.clone();
            let stall_health_tx = stall_health_tx_for_watcher;

            move || {
                let silence_chunk_samples = (audio_info.sample_rate as f64
                    * SILENCE_CHUNK_DURATION.as_secs_f64())
                .ceil() as usize;

                loop {
                    if runtime
                        .block_on(async {
                            tokio::time::timeout(DEVICE_POLL_INTERVAL, cancel.cancelled()).await
                        })
                        .is_ok()
                    {
                        break;
                    }

                    let current_name = get_current_device_name();
                    let mut guard = match state.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };

                    let stream_error = error_flag.swap(false, atomic::Ordering::Relaxed);
                    let device_changed = process_id.is_none() && current_name != guard.device_name;
                    let needs_retry = guard.capturer.is_none() && guard.is_started;

                    if !device_changed && !stream_error && !needs_retry {
                        continue;
                    }

                    if device_changed {
                        info!(
                            old_device = guard.device_name,
                            new_device = current_name,
                            "Default audio output device changed"
                        );
                        device_switch_count.fetch_add(1, atomic::Ordering::Relaxed);
                    } else if stream_error {
                        info!("System audio stream error detected, recreating capturer");
                    } else {
                        info!("Retrying system audio capturer creation");
                    }

                    let was_started = guard.is_started;

                    if let Some(old_capturer) = guard.capturer.take() {
                        if was_started {
                            let _ = old_capturer.pause();
                        }
                        drop(old_capturer);
                    }

                    let base_ts = last_timestamp.lock().ok().and_then(|g| *g);
                    if let Some(mut ts) = base_ts {
                        let chunk_duration = Duration::from_secs_f64(
                            silence_chunk_samples as f64 / audio_info.sample_rate as f64,
                        );
                        for _ in 0..SILENCE_CHUNKS_ON_SWITCH {
                            ts = ts + chunk_duration;
                            let silence = create_silence_frame(&audio_info, silence_chunk_samples);
                            let frame = AudioFrame::new(silence, ts);
                            match output_pipeline::send_with_stall_budget_futures(
                                &mut watcher_tx,
                                frame,
                                "screen-system-audio:silence-fill",
                                &stall_health_tx,
                            ) {
                                output_pipeline::StallSendOutcome::Sent => {
                                    silence_frame_count.fetch_add(1, atomic::Ordering::Relaxed);
                                }
                                output_pipeline::StallSendOutcome::StalledAndDropped { .. } => {
                                    drop_counter.fetch_add(1, atomic::Ordering::Relaxed);
                                    break;
                                }
                                output_pipeline::StallSendOutcome::Disconnected => break,
                            }
                        }
                        if let Ok(mut lt) = last_timestamp.lock() {
                            *lt = Some(ts);
                        }
                    }

                    match create_system_audio_capturer(
                        watcher_tx.clone(),
                        frame_counter.clone(),
                        drop_counter.clone(),
                        error_flag.clone(),
                        last_timestamp.clone(),
                        audio_info,
                        stall_health_tx.clone(),
                        app.clone(),
                    ) {
                        Ok(new_capturer) => {
                            if was_started {
                                match new_capturer.play() {
                                    Ok(()) => {
                                        info!(
                                            device = current_name,
                                            "System audio capturer restarted on new device"
                                        );
                                    }
                                    Err(e) => {
                                        warn!(
                                            device = current_name,
                                            error = %e,
                                            "Failed to start capturer on new device, will retry"
                                        );
                                        guard.device_name = current_name;
                                        continue;
                                    }
                                }
                            }
                            guard.capturer = Some(new_capturer);
                            guard.device_name = current_name;
                        }
                        Err(e) => {
                            warn!(
                                device = current_name,
                                error = %e,
                                "Failed to create capturer for new audio device, will retry"
                            );
                            guard.device_name = current_name;
                        }
                    }
                }

                Ok(())
            }
        });

        let cancel = cancel_token.clone();

        async move {
            let capturer = setup_result?;
            match &capturer {
                SystemAudioCapturer::Process(_) => {
                    info!(process_id, "Recording the sound of one app");
                }
                SystemAudioCapturer::Device(capturer) if capturer.has_silence_keepalive() => {
                    info!("System audio loopback silence keepalive active");
                }
                SystemAudioCapturer::Device(_) => warn!(
                    "System audio loopback has no silence keepalive; \
                     capture will only produce packets while other apps play audio"
                ),
            }
            if let Ok(mut guard) = state.lock() {
                guard.capturer = Some(capturer);
            }

            tokio::spawn({
                let cancel = cancel.clone();
                async move {
                    loop {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                            _ = cancel.cancelled() => break,
                        }
                        let captured = frame_counter.load(atomic::Ordering::Relaxed);
                        let dropped = drop_counter.load(atomic::Ordering::Relaxed);
                        let switches = device_switch_count.load(atomic::Ordering::Relaxed);
                        let silence = silence_frame_count.load(atomic::Ordering::Relaxed);
                        let total = captured + dropped;

                        if dropped > 0 || switches > 0 {
                            let drop_pct = if total > 0 {
                                100.0 * dropped as f64 / total as f64
                            } else {
                                0.0
                            };
                            warn!(
                                captured = captured,
                                dropped = dropped,
                                drop_pct = format!("{:.1}%", drop_pct),
                                device_switches = switches,
                                silence_frames = silence,
                                "System audio capture stats"
                            );
                        } else if captured > 0 {
                            debug!(captured = captured, "System audio frames captured");
                        }
                    }
                }
            });

            Ok(Self {
                state,
                cancel_token: cancel,
                audio_info,
            })
        }
    }

    fn audio_info(&self) -> frameever_media_info::AudioInfo {
        self.audio_info
    }

    fn start(&mut self) -> impl Future<Output = anyhow::Result<()>> {
        let result = match self.state.lock() {
            Ok(mut guard) => {
                guard.is_started = true;
                match &guard.capturer {
                    Some(c) => c.play(),
                    None => Ok(()),
                }
            }
            Err(_) => Err(anyhow!("System audio state lock poisoned")),
        };
        async move { result }
    }

    fn stop(&mut self) -> impl Future<Output = anyhow::Result<()>> {
        self.cancel_token.cancel();
        if let Ok(guard) = self.state.lock()
            && let Some(ref capturer) = guard.capturer
            && let Err(err) = capturer.pause()
        {
            warn!("system audio capturer pause failed: {err}");
        }
        async { Ok(()) }
    }
}

#[cfg(test)]
mod update_interval_tests {
    use crate::capture_plan::wgc_min_update_interval;

    const EARLY_OR_LATE: f64 = 0.000_2;

    fn refreshes_taken(interval: f64, refresh: f64, jitter: f64) -> f64 {
        ((interval - jitter) / refresh).floor() + 1.0
    }

    #[test]
    fn windows_keeps_whole_multiples_itself_and_offers_every_refresh_otherwise() {
        for (reported, actual) in [
            (50.0, 50.0),
            (59.0, 59.94),
            (60.0, 59.94),
            (60.0, 60.0),
            (75.0, 75.0),
            (120.0, 120.0),
            (144.0, 144.0),
            (165.0, 165.0),
            (240.0, 240.0),
        ] {
            let refresh = 1.0 / actual;
            for fps in [15u32, 24, 25, 30, 48, 50, 60, 90, 100, 120, 144, 165, 240] {
                if f64::from(fps) > reported {
                    continue;
                }
                let interval = wgc_min_update_interval(fps, reported).as_secs_f64();
                let ratio = actual / f64::from(fps);
                let expected = if (ratio - ratio.round()).abs() <= 0.03 * ratio.round() {
                    ratio.round()
                } else {
                    1.0
                };
                for jitter in [EARLY_OR_LATE, -EARLY_OR_LATE] {
                    let taken = refreshes_taken(interval, refresh, jitter);
                    assert_eq!(
                        taken, expected,
                        "{fps} fps on {actual} Hz (reported {reported}): takes every {taken} refreshes"
                    );
                }
            }
        }
    }

    #[test]
    fn never_longer_than_a_frame_whatever_the_display_reports() {
        for reported in [
            0.0,
            1.0,
            24.0,
            30.0,
            59.0,
            59.94,
            60.0,
            64.0,
            120.0,
            144.0,
            240.0,
            1000.0,
            f64::NAN,
            f64::INFINITY,
        ] {
            for fps in [0u32, 1, 15, 24, 25, 30, 48, 50, 60, 90, 120, 144, 240] {
                let interval = wgc_min_update_interval(fps, reported).as_secs_f64();
                assert!(
                    interval < 1.0 / f64::from(fps.max(1)),
                    "{fps} fps with a reported {reported} Hz: {interval} s is not shorter than a frame"
                );
            }
        }
    }
}

#[cfg(test)]
mod span_start_tests {
    use super::*;

    #[test]
    fn composed_frames_wait_for_every_display_or_a_quarter_second() {
        let mut gate = SpanStartGate::new(2);
        assert!(!gate.ready(0, 1_000));
        assert!(!gate.ready(0, 2_000));
        assert!(gate.ready(1, 3_000));

        let mut silent = SpanStartGate::new(2);
        assert!(!silent.ready(0, 0));
        assert!(!silent.ready(0, SPAN_START_WAIT_HNS - 1));
        assert!(silent.ready(0, SPAN_START_WAIT_HNS));
    }
}

#[cfg(test)]
mod first_screen_frame_tests {
    use super::*;

    #[tokio::test]
    async fn area_startup_accepts_first_wgc_frame_after_duplication_failure() {
        let (frame, receiver) = signal();
        display_capture(Err(anyhow!("DXGI_ERROR_UNSUPPORTED")), || {
            frame.complete(Ok(()));
            Ok(())
        })
        .unwrap();
        wait_for_first_screen_frame(receiver, Duration::from_secs(1))
            .await
            .unwrap();
    }

    fn test_source() -> (VideoSource, std::sync::mpsc::Receiver<VideoControl>) {
        let (ctrl_tx, ctrl_rx) = std::sync::mpsc::channel();
        let ctrl_tx = Arc::new(ctrl_tx);
        let (_, first_rx) = signal();
        let source = VideoSource {
            video_info: VideoInfo::from_raw(frameever_media_info::RawVideoFormat::Bgra, 16, 16, 30),
            ctrl_tx,
            first_frame: Some(first_rx),
        };
        (source, ctrl_rx)
    }

    #[tokio::test]
    async fn area_startup_cancelled_before_creation_failure_still_confirms_stop() {
        use crate::output_pipeline::VideoSource as _;
        let (mut source, controls) = test_source();
        drop(source.start());
        let worker = std::thread::spawn(move || {
            report_creation_failure(anyhow!("cancelled"), &controls);
        });
        tokio::time::timeout(Duration::from_secs(1), source.stop())
            .await
            .unwrap()
            .unwrap();
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn area_startup_distinguishes_worker_loss_from_creation_failure() {
        use crate::output_pipeline::VideoSource as _;
        let (mut source, controls) = test_source();
        drop(controls);
        let start = source.start().await.unwrap_err();
        let stop = source.stop().await.unwrap_err();
        assert!(start.to_string().contains("before Start"), "{start}");
        assert!(stop.to_string().contains("before Stop"), "{stop}");
    }

    #[tokio::test]
    async fn area_startup_reports_creation_failure_and_confirms_stop() {
        use crate::output_pipeline::VideoSource as _;
        let (mut source, ctrl_rx) = test_source();
        let worker = std::thread::spawn(move || {
            let error = display_capture::<()>(Err(anyhow!("DXGI_ERROR_UNSUPPORTED")), || {
                Err(anyhow!("CropTexture: E_INVALIDARG"))
            })
            .unwrap_err();
            report_creation_failure(error, &ctrl_rx);
        });
        let error = source.start().await.unwrap_err();
        let stop = source.stop().await;
        worker.join().unwrap();
        assert!(
            error.to_string().contains("DXGI_ERROR_UNSUPPORTED"),
            "{error}"
        );
        assert!(
            error.to_string().contains("CropTexture: E_INVALIDARG"),
            "{error}"
        );
        stop.unwrap();
    }

    fn signal() -> (FirstScreenFrame, oneshot::Receiver<Result<(), String>>) {
        let (sender, receiver) = oneshot::channel();
        (
            FirstScreenFrame(Arc::new(Mutex::new(Some(sender)))),
            receiver,
        )
    }

    #[tokio::test]
    async fn accepted_frame_acknowledges_startup_once() {
        let (signal, receiver) = signal();
        signal.complete(Ok(()));
        signal.complete(Err("later close".into()));
        wait_for_first_screen_frame(receiver, Duration::from_millis(20))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn early_closed_source_cannot_become_ready_on_a_late_frame() {
        let (signal, receiver) = signal();
        signal.complete(Err("capture target lost".into()));
        signal.complete(Ok(()));
        let error = wait_for_first_screen_frame(receiver, Duration::from_millis(20))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("capture target lost"));
    }

    #[tokio::test]
    async fn no_accepted_screen_frame_is_a_startup_error() {
        let (_signal, receiver) = signal();
        let error = wait_for_first_screen_frame(receiver, Duration::from_millis(1))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("no accepted frame"));
    }

    #[tokio::test]
    async fn dropped_capture_thread_is_not_startup_success() {
        let (signal, receiver) = signal();
        drop(signal);
        let error = wait_for_first_screen_frame(receiver, Duration::from_millis(20))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("closed before its first frame"));
    }
}

#[cfg(test)]
mod window_frame_crop_tests {
    use super::*;
    use scap_targets::bounds::{PhysicalBounds, PhysicalPosition, PhysicalSize};

    #[test]
    fn window_client_area_uses_the_frame_origin_and_keeps_even_pixels() {
        let bounds =
            |x, y, w, h| PhysicalBounds::new(PhysicalPosition::new(x, y), PhysicalSize::new(w, h));
        let frame = bounds(-2314.0, -46.0, 1936.0, 1134.0);
        let client = bounds(-2306.0, 0.0, 1921.0, 1081.0);
        let visible = window_client_bounds(frame, Some(client)).unwrap();
        let crop = window_frame_crop(visible, frame.position());
        assert_eq!(
            (crop.left, crop.top, crop.right, crop.bottom),
            (8, 46, 1928, 1126)
        );
        for client in [frame, bounds(-2400.0, -50.0, 3000.0, 2000.0)] {
            let clipped = window_client_bounds(frame, Some(client)).unwrap();
            let crop = window_frame_crop(clipped, frame.position());
            assert_eq!(
                (crop.left, crop.top, crop.right, crop.bottom),
                (0, 0, 1936, 1134)
            );
        }
        assert!(window_client_bounds(frame, None).is_none());
        assert!(window_client_bounds(frame, Some(bounds(0.0, 0.0, 20.0, 20.0))).is_none());
    }

    #[test]
    #[ignore = "shows a synthetic titled window for a few seconds"]
    fn window_client_area_captures_the_first_row_below_the_caption() {
        use ::windows::{
            Win32::{
                Foundation::{COLORREF, RECT},
                Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC},
                UI::{
                    HiDpi::{
                        GetProcessDpiAwareness, PROCESS_PER_MONITOR_DPI_AWARE, SetProcessDpiAwareness,
                    },
                    WindowsAndMessaging::{
                        CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect, MSG,
                        PM_REMOVE, PeekMessageW, WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                        WS_POPUP, WS_VISIBLE,
                    },
                },
            },
            core::w,
        };
        let hwnd = unsafe {
            if GetProcessDpiAwareness(None).expect("read process DPI awareness")
                != PROCESS_PER_MONITOR_DPI_AWARE
            {
                SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE)
                    .expect("match CLI per-monitor DPI awareness");
            }
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("FrameEver client area test"),
                WS_POPUP | WS_VISIBLE | WS_CAPTION,
                60,
                60,
                420,
                260,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let id: WindowId = (hwnd.0 as u64).to_string().parse().unwrap();
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect) }.unwrap();
        let crop = window_client_crop(&id).unwrap();
        assert!(crop.top > 0);
        let item = Window::from_id_direct(&id)
            .unwrap()
            .raw_handle()
            .try_as_capture_item()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut capturer = scap_direct3d::Capturer::new(
            item,
            scap_direct3d::Settings {
                crop: Some(crop),
                resized: Some(scap_direct3d::ResizedRegion::client(move || {
                    window_client_crop(&id)
                })),
                pixel_format: Direct3DCapture::PIXEL_FORMAT,
                ..Default::default()
            },
            move |frame| {
                let pixels = frame.as_buffer()?;
                let x = (pixels.width() / 2 * 4) as usize;
                let rgb = &pixels.data()[x..x + 3];
                if rgb[0] > 180 && rgb[1] < 30 && rgb[2] < 30 {
                    let _ = tx.send((pixels.width(), pixels.height()));
                }
                Ok(())
            },
            || Ok(()),
            None,
        )
        .unwrap();
        capturer.start().unwrap();
        let mut seen = None;
        for tick in 0..100 {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                let dc = GetDC(Some(hwnd));
                let brush = CreateSolidBrush(COLORREF(200 + tick % 50));
                FillRect(dc, &rect, brush);
                let _ = DeleteObject(brush.into());
                ReleaseDC(Some(hwnd), dc);
            }
            if let Ok(size) = rx.recv_timeout(Duration::from_millis(20)) {
                seen = Some(size);
                break;
            }
        }
        capturer.stop().unwrap();
        drop(capturer);
        unsafe { DestroyWindow(hwnd) }.unwrap();
        assert_eq!(
            seen,
            Some((rect.right as u32 & !1, rect.bottom as u32 & !1))
        );
    }

    #[test]
    fn area_dpi_preserves_physical_edges_for_landscape_and_portrait() {
        use scap_targets::bounds::{LogicalBounds, LogicalPosition, LogicalSize};
        for (w, h) in [
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (3440, 1440),
            (1366, 768),
        ] {
            for (width, height) in [(w, h), (h, w)] {
                for dpi in [96, 120, 144, 168, 192, 216, 240, 288] {
                    let scale = f64::from(dpi) / 96.0;
                    let point = |px: u32| f64::from((f64::from(px) / scale) as f32);
                    for (x, y, dx, dy) in [
                        (0, 0, width, height),
                        (111, 79, 402, 302),
                        (width - 602, height - 448, 602, 448),
                    ] {
                        let physical = crate::screen_capture::logical_area_to_physical_bounds(
                            LogicalBounds::new(
                                LogicalPosition::new(point(x), point(y)),
                                LogicalSize::new(point(dx), point(dy)),
                            ),
                            LogicalSize::new(f64::from(width) / scale, f64::from(height) / scale),
                            PhysicalSize::new(f64::from(width), f64::from(height)),
                        )
                        .unwrap();
                        let rect = window_frame_crop(physical, PhysicalPosition::new(0.0, 0.0));
                        assert_eq!(
                            (rect.left, rect.top, rect.right, rect.bottom),
                            (x, y, x + dx, y + dy),
                            "{width}x{height} at {dpi} dpi"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn display_capture_prefers_duplication_and_reports_every_failed_attempt() {
        let selected = display_capture(Ok("DXGI"), || panic!("working duplication must win"));
        assert_eq!(selected.unwrap(), "DXGI");
        let error = display_capture::<()>(Err(anyhow!("DXGI unavailable")), || {
            Err(anyhow!("WGC unavailable"))
        })
        .unwrap_err();
        for cause in ["DXGI unavailable", "WGC unavailable"] {
            assert!(error.to_string().contains(cause), "{error}");
        }
    }

    #[test]
    fn a_maximized_window_with_offscreen_borders_is_cut_to_its_visible_part_on_the_gpu() {
        let visible = PhysicalBounds::new(
            PhysicalPosition::new(0.0, 0.0),
            PhysicalSize::new(3440.0, 1400.0),
        );
        let crop = window_frame_crop(visible, PhysicalPosition::new(-8.0, -8.0));
        assert_eq!(
            (crop.left, crop.top, crop.right, crop.bottom),
            (8, 8, 3448, 1408)
        );
    }

    #[test]
    fn a_window_fully_on_screen_is_copied_whole() {
        let visible = PhysicalBounds::new(
            PhysicalPosition::new(100.0, 50.0),
            PhysicalSize::new(1600.0, 900.0),
        );
        let crop = window_frame_crop(visible, PhysicalPosition::new(100.0, 50.0));
        assert_eq!(
            (crop.left, crop.top, crop.right, crop.bottom),
            (0, 0, 1600, 900)
        );
    }
}

#[cfg(test)]
mod area_source_tests {
    use super::*;
    use scap_targets::bounds::{PhysicalBounds, PhysicalSize};
    use std::time::SystemTime;

    #[test]
    fn window_recording_distinguishes_silence_from_missing_samples_across_segments() {
        use crate::screen_capture::AppAudioStatus;
        let monitor = AppAudioMonitor::default();
        let mut status = monitor.subscribe();
        monitor.observe(&[]);
        monitor.observe(&[f32::NAN]);
        assert_eq!(monitor.status(), AppAudioStatus::NoSamples);
        monitor.observe(&[0.0, -0.0]);
        assert_eq!(*status.borrow_and_update(), AppAudioStatus::Silent);
        monitor.observe(&[0.0]);
        assert!(!status.has_changed().unwrap());
        let resumed = monitor.clone();
        resumed.observe(&[0.0, -0.0001]);
        assert_eq!(*status.borrow_and_update(), AppAudioStatus::Signal);
        resumed.observe(&[0.0]);
        assert!(!status.has_changed().unwrap());
        assert_eq!(monitor.status(), AppAudioStatus::Signal);
        assert_eq!(
            AppAudioMonitor::default().status(),
            AppAudioStatus::NoSamples
        );
    }

    #[tokio::test]
    async fn window_recording_never_widens_missing_app_audio_to_the_system() {
        let engine = crate::capture_engine::CaptureEngine::Smooth;
        let device = crate::capture_pipeline::create_d3d_device(engine).unwrap();
        let config = ScreenCaptureConfig::<Direct3DCapture>::init(
            Display::primary(),
            None,
            false,
            60,
            None,
            SystemTime::now(),
            true,
            None,
            device,
            engine,
        )
        .await
        .unwrap();
        let (_, all) = config.to_sources().await.unwrap();
        assert!(all.unwrap().app.is_none());
        let mut app =
            config.with_sound_of(Some("0".parse().unwrap()), Some(AppAudioMonitor::default()));
        match app.to_sources().await {
            Err(error) => assert!(error.to_string().contains("app audio"), "{error}"),
            Ok(_) => panic!("A missing window must not start system-wide sound capture"),
        }
        app.system_audio = false;
        assert!(app.to_sources().await.unwrap().1.is_none());
    }

    #[tokio::test]
    async fn an_area_always_records_the_display_never_a_single_window_under_it() {
        unsafe {
            ::windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
                ::windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
        let device = crate::capture_pipeline::create_d3d_device(
            crate::capture_engine::CaptureEngine::Smooth,
        )
        .unwrap();
        let display = Display::primary();
        let size = display.physical_size().unwrap();
        for column in 1..8 {
            for row in 1..8 {
                let area = PhysicalBounds::new(
                    PhysicalPosition::new(
                        (size.width() * f64::from(column) / 8.0).floor(),
                        (size.height() * f64::from(row) / 8.0).floor(),
                    ),
                    PhysicalSize::new(16.0, 16.0),
                );
                let config = ScreenCaptureConfig::<Direct3DCapture>::init(
                    display.clone(),
                    Some(area),
                    true,
                    60,
                    None,
                    SystemTime::now(),
                    false,
                    None,
                    device.clone(),
                    crate::capture_engine::CaptureEngine::Smooth,
                )
                .await
                .unwrap();
                let (source, _) = config.to_sources().await.unwrap();
                assert!(
                    source.window_id.is_none(),
                    "the area at {area:?} records one window, so windows above it are missing"
                );
                let crop = source.settings.crop.unwrap();
                assert_eq!(
                    (crop.left, crop.top, crop.right, crop.bottom),
                    (
                        area.position().x() as u32,
                        area.position().y() as u32,
                        area.position().x() as u32 + 16,
                        area.position().y() as u32 + 16
                    )
                );
            }
        }
    }
}
