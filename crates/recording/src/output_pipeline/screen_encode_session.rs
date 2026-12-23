use super::core::SharedHealthSender;
use super::win::reference_video_frame;
use super::win_fragmented_m4s::{FrameDropTracker, report_encode_result, report_replaced_encoder};
use crate::frame_overlays::FrameBaker;
use crate::screen_capture;
use crate::sources::screen_capture::frame_accounting::ScreenFrameAccounting;
use anyhow::anyhow;
use frameever_enc_ffmpeg::segmented_stream::SegmentedVideoEncoder;
use frameever_media_info::VideoInfo;
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicBool},
    time::{Duration, Instant},
};
use tracing::*;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};

const SLOW_STEP: Duration = Duration::from_millis(5);
const TRACK: &str = "screen";

pub(super) struct ScreenEncodeSessionParts {
    pub encoder: Arc<Mutex<SegmentedVideoEncoder>>,
    pub video_config: VideoInfo,
    pub overlays: Option<FrameBaker>,
    pub accounting: Option<Arc<ScreenFrameAccounting>>,
    pub encoder_replaced: Arc<AtomicBool>,
    pub health_tx: SharedHealthSender,
}

pub(super) struct ScreenEncodeSession {
    parts: ScreenEncodeSessionParts,
    painter: Option<(ID3D11Device, scap_direct3d::LayerPainter)>,
    canvas: Option<Canvas>,
    latest_frame: Option<screen_capture::ScreenFrame>,
    last_picture: Option<ffmpeg::frame::Video>,
    first_timestamp: Option<Duration>,
    failures: Cell<u64>,
    drops: RefCell<FrameDropTracker>,
    encoded: u64,
    repeated: u64,
    slow_conversions: SlowSteps,
    slow_encodes: SlowSteps,
}

impl ScreenEncodeSession {
    pub fn new(parts: ScreenEncodeSessionParts) -> Self {
        let drops = FrameDropTracker::new(parts.health_tx.clone(), "encoder:windows-fragmented");
        Self {
            parts,
            painter: None,
            canvas: None,
            latest_frame: None,
            last_picture: None,
            first_timestamp: None,
            failures: Cell::new(0),
            drops: RefCell::new(drops),
            encoded: 0,
            repeated: 0,
            slow_conversions: SlowSteps::new("converting a captured frame"),
            slow_encodes: SlowSteps::new("handing a frame to the encoder"),
        }
    }

    pub fn show(
        &mut self,
        frame: screen_capture::ScreenFrame,
        timestamp: Duration,
    ) -> anyhow::Result<()> {
        if self.encodes_textures() {
            self.latest_frame = Some(frame);
            return self.encode_latest_frame(timestamp, false);
        }
        match self.convert(&frame) {
            Ok(picture) => {
                self.last_picture = Some(reference_video_frame(&picture));
                self.encode_picture(picture, timestamp, false)
            }
            Err(error) => {
                warn!("Failed to convert D3D11 frame: {error:?}");
                self.count_encoded(false, false, None);
                self.repeated += 1;
                match self.last_picture.as_ref().map(reference_video_frame) {
                    Some(picture) => self.encode_picture(picture, timestamp, true),
                    None => Ok(()),
                }
            }
        }
    }

    pub fn repeat(&mut self, timestamp: Duration) -> anyhow::Result<()> {
        if self.encodes_textures() {
            return self.encode_latest_frame(timestamp, true);
        }
        let Some(last) = &self.last_picture else {
            return Ok(());
        };
        self.repeated += 1;
        let repainted = self
            .parts
            .overlays
            .as_mut()
            .and_then(|overlays| overlays.repeated(last, Instant::now()));
        let picture = match repainted {
            Some(picture) => {
                self.last_picture = Some(reference_video_frame(&picture));
                picture
            }
            None => reference_video_frame(last),
        };
        self.encode_picture(picture, timestamp, true)
    }

    pub fn show_queued(
        &mut self,
        frame: screen_capture::ScreenFrame,
        timestamp: Duration,
    ) -> anyhow::Result<()> {
        match self.convert(&frame) {
            Ok(picture) => self.encode_picture(picture, timestamp, false),
            Err(_) => {
                self.count_encoded(false, false, None);
                Ok(())
            }
        }
    }

    pub fn skip(&self, frames: u64) {
        for _ in 0..frames {
            self.count_encoded(false, false, None);
        }
    }

    pub fn takes_queued_frames_at_the_end(&self) -> bool {
        !self.encodes_textures()
    }

    pub fn log_summary(&self) {
        if self.encoded > 0 {
            debug!(
                total_frames = self.encoded,
                duplicated_frames = self.repeated,
                slow_converts = self.slow_conversions.count,
                slow_encodes = self.slow_encodes.count,
                "Windows M4S encoder timing summary (using SegmentedVideoEncoder)"
            );
        }
    }

    fn encodes_textures(&self) -> bool {
        self.parts
            .encoder
            .lock()
            .is_ok_and(|encoder| encoder.is_native_nvenc())
    }

    fn lock_encoder(&self) -> anyhow::Result<MutexGuard<'_, SegmentedVideoEncoder>> {
        self.parts
            .encoder
            .lock()
            .map_err(|_| anyhow!("Encoder mutex poisoned - all subsequent frames would be lost"))
    }

    fn since_the_first(&mut self, timestamp: Duration) -> Duration {
        timestamp.saturating_sub(*self.first_timestamp.get_or_insert(timestamp))
    }

    fn count_encoded(&self, repeat: bool, encoded: bool, packets: Option<u64>) {
        if let Some(accounting) = &self.parts.accounting {
            accounting.record_encoded(repeat, encoded, packets);
        }
    }

    fn convert(
        &mut self,
        frame: &screen_capture::ScreenFrame,
    ) -> anyhow::Result<ffmpeg::frame::Video> {
        let started = Instant::now();
        let encodes_on_gpu = self
            .parts
            .encoder
            .lock()
            .is_ok_and(|encoder| encoder.is_d3d11_hw_input());
        let painter = &mut self.painter;
        let painted_on_gpu = self.parts.overlays.as_mut().is_none_or(|overlays| {
            encodes_on_gpu
                && paint_overlays_on_gpu(
                    overlays,
                    painter,
                    frame.texture(),
                    (frame.width(), frame.height()),
                    started,
                )
        });
        let converted = encoder_frame(&self.parts.encoder, frame, painted_on_gpu);
        self.slow_conversions.observe(started.elapsed());
        let mut picture = converted?;
        if let Some(overlays) = self.parts.overlays.as_mut().filter(|_| !painted_on_gpu) {
            overlays.captured(&mut picture, Instant::now());
        }
        Ok(picture)
    }

    fn encode_picture(
        &mut self,
        picture: ffmpeg::frame::Video,
        timestamp: Duration,
        repeat: bool,
    ) -> anyhow::Result<()> {
        let timestamp = self.since_the_first(timestamp);
        self.queue_picture(picture, timestamp, repeat)?;
        read_back_once_off_d3d11(
            &mut self.last_picture,
            &self.parts.encoder,
            &self.parts.video_config,
        );
        Ok(())
    }

    fn queue_picture(
        &mut self,
        picture: ffmpeg::frame::Video,
        timestamp: Duration,
        repeat: bool,
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        let mut encoder = self.lock_encoder()?;
        let result = encoder.queue_frame(picture, timestamp);
        let encoded = self.report(&mut encoder, result);
        self.count_encoded(repeat, encoded, Some(encoder.packets_written()));
        drop(encoder);
        self.slow_encodes.observe(started.elapsed());
        self.encoded += u64::from(encoded);
        Ok(())
    }

    fn report(
        &self,
        encoder: &mut SegmentedVideoEncoder,
        result: Result<(), frameever_enc_ffmpeg::segmented_stream::QueueFrameError>,
    ) -> bool {
        report_encode_result(
            encoder,
            result,
            &self.failures,
            &self.drops,
            &self.parts.health_tx,
            TRACK,
            Some(&self.parts.encoder_replaced),
        )
    }

    fn encode_latest_frame(&mut self, timestamp: Duration, repeat: bool) -> anyhow::Result<()> {
        let Some(frame) = &self.latest_frame else {
            return Ok(());
        };
        let now = Instant::now();
        let canvas = match Canvas::draw(&mut self.canvas, frame) {
            Ok(canvas) => canvas,
            Err(error) => {
                warn!(%error, "Could not copy the captured frame onto the canvas");
                return Ok(());
            }
        };
        if let Some(overlays) = &mut self.parts.overlays {
            paint_overlays_on_gpu(
                overlays,
                &mut self.painter,
                &canvas.texture,
                canvas.size,
                now,
            );
        }
        let texture = canvas.texture.clone();
        let timestamp = self.since_the_first(timestamp);
        let started = Instant::now();
        let mut encoder = self.lock_encoder()?;
        let result = encoder.queue_texture(&texture, timestamp);
        if !encoder.is_native_nvenc() {
            report_replaced_encoder(
                &mut encoder,
                &self.parts.health_tx,
                TRACK,
                Some(&self.parts.encoder_replaced),
            );
            if let Some(accounting) = &self.parts.accounting {
                accounting.record_encoder_replaced(encoder.packets_written());
            }
            drop(encoder);
            return self.continue_with_pictures(timestamp, repeat, now);
        }
        let fresh = matches!(result, Ok(frameever_enc_ffmpeg::nvenc::Queued::Encoded));
        let encoded = self.report(&mut encoder, result.map(|_| ()));
        self.count_encoded(repeat || !fresh, encoded, Some(encoder.packets_written()));
        drop(encoder);
        self.slow_encodes.observe(started.elapsed());
        self.repeated += u64::from(repeat);
        self.encoded += u64::from(encoded);
        Ok(())
    }

    fn continue_with_pictures(
        &mut self,
        timestamp: Duration,
        repeat: bool,
        now: Instant,
    ) -> anyhow::Result<()> {
        let Some(frame) = self.latest_frame.take() else {
            return Ok(());
        };
        match frame.as_ffmpeg() {
            Ok(mut picture) => {
                if let Some(overlays) = &mut self.parts.overlays {
                    overlays.captured(&mut picture, now);
                }
                self.last_picture = Some(reference_video_frame(&picture));
                self.queue_picture(picture, timestamp, repeat)
            }
            Err(error) => {
                warn!(%error, "Could not read back the frame direct NVENC refused");
                self.count_encoded(repeat, false, None);
                Ok(())
            }
        }
    }
}

struct SlowSteps {
    step: &'static str,
    count: u32,
}

impl SlowSteps {
    fn new(step: &'static str) -> Self {
        Self { step, count: 0 }
    }

    fn observe(&mut self, elapsed: Duration) {
        if elapsed <= SLOW_STEP {
            return;
        }
        self.count += 1;
        if self.count <= 5 || self.count.is_multiple_of(100) {
            debug!(
                elapsed_ms = elapsed.as_millis(),
                count = self.count,
                step = self.step,
                "Slow step while recording the screen"
            );
        }
    }
}

fn paint_overlays_on_gpu(
    baker: &mut crate::frame_overlays::FrameBaker,
    painter: &mut Option<(ID3D11Device, scap_direct3d::LayerPainter)>,
    texture: &ID3D11Texture2D,
    size: (u32, u32),
    now: std::time::Instant,
) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    if (desc.Width, desc.Height) != size || desc.BindFlags & D3D11_BIND_RENDER_TARGET.0 as u32 == 0
    {
        return false;
    }
    let Ok(device) = (unsafe { texture.GetDevice() }) else {
        return false;
    };
    if painter.as_ref().is_none_or(|(owner, _)| *owner != device) {
        *painter = scap_direct3d::LayerPainter::new(&device)
            .map(|painter| (device, painter))
            .inspect_err(|error| warn!(%error, "Overlays cannot be drawn on the GPU"))
            .ok();
    }
    let Some((_, painter)) = painter else {
        return false;
    };
    let clicks = baker.click_layers(now, size);
    let input = baker
        .input_layer(size)
        .map(|(origin, extent, picture)| (origin, extent, picture.to_vec()));
    input.iter().chain(clicks.iter()).enumerate().all(
        |(slot, ((left, top), (width, height), picture))| {
            painter
                .paint(
                    texture,
                    size,
                    slot,
                    (*left as u32, *top as u32),
                    (*width as u32, *height as u32),
                    picture,
                )
                .inspect_err(|error| warn!(%error, "Drawing overlays on the GPU failed"))
                .is_ok()
        },
    )
}

struct Canvas {
    texture: ID3D11Texture2D,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    size: (u32, u32),
}

impl Canvas {
    fn draw<'a>(
        canvas: &'a mut Option<Canvas>,
        frame: &screen_capture::ScreenFrame,
    ) -> windows::core::Result<&'a Canvas> {
        let source = frame.texture();
        let size = (frame.width(), frame.height());
        let device = unsafe { source.GetDevice() }?;
        if canvas
            .as_ref()
            .is_none_or(|canvas| canvas.size != size || canvas.device != device)
        {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe { source.GetDesc(&mut desc) };
            desc.Width = size.0;
            desc.Height = size.1;
            desc.MipLevels = 1;
            desc.ArraySize = 1;
            desc.Usage = D3D11_USAGE_DEFAULT;
            desc.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
            desc.CPUAccessFlags = 0;
            desc.MiscFlags = 0;
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
            let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
            scap_direct3d::keep_resident(&texture);
            *canvas = Some(Canvas {
                texture,
                context: unsafe { device.GetImmediateContext() }?,
                device,
                size,
            });
        }
        let canvas = canvas
            .as_ref()
            .ok_or_else(windows::core::Error::from_thread)?;
        unsafe {
            canvas.context.CopySubresourceRegion(
                &canvas.texture,
                0,
                0,
                0,
                0,
                source,
                0,
                Some(&D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: size.0,
                    bottom: size.1,
                    back: 1,
                }),
            );
        }
        Ok(canvas)
    }
}

fn encoder_frame(
    encoder: &Mutex<SegmentedVideoEncoder>,
    frame: &screen_capture::ScreenFrame,
    pixels_untouched: bool,
) -> anyhow::Result<ffmpeg::frame::Video> {
    let started = std::time::Instant::now();
    let mut encoder = encoder
        .lock()
        .map_err(|_| anyhow!("Encoder mutex poisoned"))?;
    let lock_ms = started.elapsed().as_millis();
    if pixels_untouched && encoder.is_d3d11_hw_input() {
        let texture = frame.texture();
        let fence_ms = started.elapsed().as_millis() - lock_ms;
        if lock_ms + fence_ms > 20 {
            debug!(lock_ms, fence_ms, "Waited before converting one frame");
        }
        match encoder.d3d11_frame(texture, frame.width(), frame.height()) {
            Ok(hw_frame) => return Ok(hw_frame),
            Err(error) => {
                warn!(%error, "Leaving the zero-copy D3D11 path for the readback path");
                encoder.leave_d3d11_input()?;
            }
        }
    }
    drop(encoder);
    Ok(frame.as_ffmpeg()?)
}

fn read_back_once_off_d3d11(
    last: &mut Option<ffmpeg::frame::Video>,
    encoder: &Mutex<SegmentedVideoEncoder>,
    video_config: &VideoInfo,
) {
    let Some(frame) = last
        .as_ref()
        .filter(|frame| frame.format() == ffmpeg::format::Pixel::D3D11)
    else {
        return;
    };
    if !encoder
        .lock()
        .is_ok_and(|encoder| !encoder.is_d3d11_hw_input())
    {
        return;
    }
    *last = frameever_enc_ffmpeg::d3d11_hw::download(
        frame,
        video_config.pixel_format,
        (video_config.width, video_config.height),
    )
    .inspect_err(|error| warn!(%error, "Could not read back the last zero-copy frame"))
    .ok();
}
