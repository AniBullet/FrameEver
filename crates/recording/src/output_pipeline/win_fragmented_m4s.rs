use super::core::{
    BlockingThreadFinish, DiskSpaceMonitor, HealthSender, PipelineHealthEvent, SharedHealthSender,
    combine_finish_errors, wait_for_blocking_thread_finish,
};
use super::frame_pacing::{FramePacer, Paced};
use super::win::reference_video_frame;
use crate::{
    AudioFrame, AudioMuxer, Muxer, SharedPauseState, TaskPool, VideoMuxer,
    frame_overlays::FrameOverlays,
    output_pipeline::{NativeCameraFrame, camera_frame_to_ffmpeg},
    screen_capture::{
        self,
        frame_accounting::{FrameLossCarry, LossWindow, ScreenFrameAccounting, ScreenFrameTotals},
    },
    stop_progress::StopProgress,
};
use anyhow::{Context, anyhow};
use frameever_enc_ffmpeg::h264::{H264EncoderBuilder, H264Preset};
use frameever_enc_ffmpeg::segmented_stream::{
    DiskSpaceCallback, QueueFrameError, SegmentedVideoEncoder, SegmentedVideoEncoderConfig,
};
use frameever_media_info::{AudioInfo, Pixel, VideoInfo};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tracing::*;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};

const DEFAULT_MUXER_BUFFER_SIZE: usize = 240;

fn get_muxer_buffer_size() -> usize {
    std::env::var("FRAMEEVER_MUXER_BUFFER_SIZE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_MUXER_BUFFER_SIZE)
}

struct FrameDropTracker {
    drops_in_window: u32,
    frames_in_window: u32,
    total_drops: u64,
    total_frames: u64,
    last_check: std::time::Instant,
    health_tx: SharedHealthSender,
    source: &'static str,
}

impl FrameDropTracker {
    fn new(health_tx: SharedHealthSender, source: &'static str) -> Self {
        Self {
            drops_in_window: 0,
            frames_in_window: 0,
            total_drops: 0,
            total_frames: 0,
            last_check: std::time::Instant::now(),
            health_tx,
            source,
        }
    }

    fn record_frame(&mut self) {
        self.frames_in_window += 1;
        self.total_frames += 1;
        self.check_drop_rate();
    }

    fn record_drop(&mut self) {
        self.drops_in_window += 1;
        self.total_drops += 1;
        self.check_drop_rate();
    }

    fn check_drop_rate(&mut self) {
        if self.last_check.elapsed() >= Duration::from_secs(5) {
            let total_in_window = self.frames_in_window + self.drops_in_window;
            if total_in_window > 0 {
                let drop_rate = 100.0 * self.drops_in_window as f64 / total_in_window as f64;
                if drop_rate > 5.0 {
                    warn!(
                        frames = self.frames_in_window,
                        drops = self.drops_in_window,
                        drop_rate_pct = format!("{:.1}%", drop_rate),
                        total_frames = self.total_frames,
                        total_drops = self.total_drops,
                        "Windows M4S muxer frame drop rate exceeds 5% threshold"
                    );
                    self.health_tx.emit(PipelineHealthEvent::FrameDropRateHigh {
                        source: self.source.to_string(),
                        rate_pct: drop_rate,
                    });
                } else if self.drops_in_window > 0 {
                    debug!(
                        frames = self.frames_in_window,
                        drops = self.drops_in_window,
                        drop_rate_pct = format!("{:.1}%", drop_rate),
                        "Windows M4S muxer frame stats"
                    );
                }
            }
            self.drops_in_window = 0;
            self.frames_in_window = 0;
            self.last_check = std::time::Instant::now();
        }
    }
}

fn report_encode_result(
    encoder: &mut SegmentedVideoEncoder,
    result: Result<(), QueueFrameError>,
    failures: &Cell<u64>,
    encode_drops: &RefCell<FrameDropTracker>,
    health_tx: &SharedHealthSender,
    track: &'static str,
    replaced: Option<&AtomicBool>,
) -> bool {
    let encoded = result.is_ok();
    if let Err(error) = result {
        let count = failures.get() + 1;
        failures.set(count);
        if count <= 3 || count.is_multiple_of(300) {
            warn!(track, failures = count, "Failed to encode frame: {error}");
        }
        encode_drops.borrow_mut().record_drop();
    } else {
        encode_drops.borrow_mut().record_frame();
    }
    report_replaced_encoder(encoder, health_tx, track, replaced);
    encoded
}

fn report_replaced_encoder(
    encoder: &mut SegmentedVideoEncoder,
    health_tx: &SharedHealthSender,
    track: &'static str,
    replaced: Option<&AtomicBool>,
) {
    if let Some(fallback) = encoder.take_encoder_fallback() {
        warn!(
            track,
            failed_encoder = %fallback.failed_encoder,
            error = %fallback.error,
            replacement = %fallback.replacement,
            "Video encoder replaced mid-recording"
        );
        health_tx.emit(PipelineHealthEvent::EncoderRebuilt {
            backend: fallback.replacement,
            attempt: 1,
        });
        if let Some(replaced) = replaced {
            replaced.store(true, Ordering::Release);
        }
    }
}

fn finish_and_report_flush_failure(
    encoder: &mut SegmentedVideoEncoder,
    finish_label: &str,
    health_tx: &SharedHealthSender,
    limit: Duration,
) -> anyhow::Result<()> {
    let result = encoder
        .finish_within(limit)
        .map_err(|error| anyhow!("{finish_label}: {error:#}"));
    if let Some(failure) = encoder.take_flush_failure() {
        warn!(
            encoder = %failure.encoder,
            error = %failure.error,
            "{finish_label}: frames the encoder held at stop were lost"
        );
        health_tx.emit(PipelineHealthEvent::EncoderTailLost {
            encoder: failure.encoder,
        });
    }
    result
}

fn warn_frame_loss(lost: ScreenFrameTotals, health_tx: &SharedHealthSender) {
    warn!(
        displayed = lost.displayed,
        lost = lost.lost(),
        lost_pct = format!("{:.1}%", lost.lost_pct()),
        lost_in_capture = lost.lost_in_capture,
        lost_before_encoder = lost.lost_before_encoder,
        lost_in_encoder = lost.lost_in_encoder,
        "Screen recording is losing frames"
    );
    health_tx.emit(PipelineHealthEvent::FramesLost {
        source: "screen".to_string(),
        displayed: lost.displayed,
        lost_in_capture: lost.lost_in_capture,
        lost_before_encoder: lost.lost_before_encoder,
        lost_in_encoder: lost.lost_in_encoder,
    });
}

fn log_frame_totals(accounting: &ScreenFrameAccounting, path: &std::path::Path) {
    let totals = accounting.totals();
    info!(
        path = %path.display(),
        displayed = totals.displayed,
        delivered = totals.delivered,
        handed_to_encoder = totals.handed_to_encoder,
        written = totals.written,
        lost = totals.lost(),
        lost_pct = format!("{:.2}%", totals.lost_pct()),
        lost_in_capture = totals.lost_in_capture,
        lost_before_encoder = totals.lost_before_encoder,
        lost_in_encoder = totals.lost_in_encoder,
        "Screen frame accounting"
    );
}

const ENCODER_FINISH_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default)]
pub struct EncoderFinishWait {
    deadline: Arc<OnceLock<Instant>>,
    progress: StopProgress,
}

impl EncoderFinishWait {
    pub fn wait_until(&self, deadline: Instant) {
        if self.deadline.set(deadline).is_err() {
            trace!("Encoder finish deadline was already set");
        }
    }

    pub(crate) fn progress(&self) -> &StopProgress {
        &self.progress
    }

    fn limit(wait: Option<&Self>) -> Duration {
        match wait.and_then(|wait| wait.deadline.get()) {
            Some(deadline) => deadline.saturating_duration_since(Instant::now()),
            None => ENCODER_FINISH_LIMIT,
        }
    }

    fn watch(wait: Option<&Self>, encoder: &mut SegmentedVideoEncoder) {
        if let Some(wait) = wait {
            wait.progress
                .watch_packets(encoder.packets_written_counter());
            wait.progress
                .watch_storage_calls(encoder.watch_storage_calls());
        }
    }
}

fn finish_encoder_thread(
    handle: JoinHandle<anyhow::Result<()>>,
    label: &str,
    limit: Duration,
) -> BlockingThreadFinish {
    wait_for_blocking_thread_finish(handle, limit, label)
}

trait FinishableEncoderState {
    fn close_channel(&self, thread_label: &str);
    fn take_handle(&mut self) -> Option<JoinHandle<anyhow::Result<()>>>;
    fn finish_encoder(
        &self,
        finish_label: &str,
        health_tx: &SharedHealthSender,
        limit: Duration,
    ) -> anyhow::Result<()>;
}

impl FinishableEncoderState for EncoderState {
    fn close_channel(&self, thread_label: &str) {
        if let Err(error) = self.video_tx.send(None) {
            trace!("{thread_label} channel already closed during finish: {error}");
        }
    }

    fn take_handle(&mut self) -> Option<JoinHandle<anyhow::Result<()>>> {
        self.encoder_handle.take()
    }

    fn finish_encoder(
        &self,
        finish_label: &str,
        health_tx: &SharedHealthSender,
        limit: Duration,
    ) -> anyhow::Result<()> {
        match self.encoder.lock() {
            Ok(mut encoder) => {
                finish_and_report_flush_failure(&mut encoder, finish_label, health_tx, limit)
            }
            Err(_) => Err(anyhow!(
                "{finish_label}: encoder mutex poisoned - recording may be corrupt or incomplete"
            )),
        }
    }
}

impl FinishableEncoderState for CameraEncoderState {
    fn close_channel(&self, thread_label: &str) {
        if let Err(error) = self.video_tx.send(None) {
            trace!("{thread_label} channel already closed during finish: {error}");
        }
    }

    fn take_handle(&mut self) -> Option<JoinHandle<anyhow::Result<()>>> {
        self.encoder_handle.take()
    }

    fn finish_encoder(
        &self,
        finish_label: &str,
        health_tx: &SharedHealthSender,
        limit: Duration,
    ) -> anyhow::Result<()> {
        match self.encoder.lock() {
            Ok(mut encoder) => {
                finish_and_report_flush_failure(&mut encoder, finish_label, health_tx, limit)
            }
            Err(_) => Err(anyhow!(
                "{finish_label}: encoder mutex poisoned - recording may be corrupt or incomplete"
            )),
        }
    }
}

fn finish_segmented_encoder_impl(
    state: &mut impl FinishableEncoderState,
    thread_label: &str,
    finish_label: &str,
    health_tx: &SharedHealthSender,
    wait: Option<&EncoderFinishWait>,
) -> anyhow::Result<()> {
    state.close_channel(thread_label);

    let thread_result = state
        .take_handle()
        .map(|handle| finish_encoder_thread(handle, thread_label, EncoderFinishWait::limit(wait)))
        .unwrap_or(BlockingThreadFinish::Clean);

    let thread_error = match thread_result {
        BlockingThreadFinish::Clean => None,
        BlockingThreadFinish::Failed(error) => Some(error),
        BlockingThreadFinish::TimedOut(error) => return Err(error),
    };

    let storage_stage = wait.map(|wait| {
        wait.progress.step();
        wait.progress.storage_stage(thread_label)
    });
    let finalize_error = state
        .finish_encoder(finish_label, health_tx, EncoderFinishWait::limit(wait))
        .err();
    drop(storage_stage);

    match (thread_error, finalize_error) {
        (None, None) => Ok(()),
        (Some(error), None) | (None, Some(error)) => Err(error),
        (Some(primary), Some(secondary)) => Err(combine_finish_errors(primary, secondary)),
    }
}

struct EncoderState {
    video_tx: SyncSender<Option<(screen_capture::ScreenFrame, Duration)>>,
    encoder: Arc<Mutex<SegmentedVideoEncoder>>,
    encoder_handle: Option<JoinHandle<anyhow::Result<()>>>,
}

pub struct WindowsFragmentedM4SMuxer {
    timed_fragments: bool,
    base_path: PathBuf,
    video_config: VideoInfo,
    segment_duration: Duration,
    preset: H264Preset,
    bpp: f32,
    video_bitrate: Option<u32>,
    output_size: Option<(u32, u32)>,
    state: Option<EncoderState>,
    pause: SharedPauseState,
    frame_drops: FrameDropTracker,
    started: bool,
    disk_space_callback: Option<DiskSpaceCallback>,
    segment_tx: Option<
        std::sync::mpsc::Sender<frameever_enc_ffmpeg::segmented_stream::SegmentCompletedEvent>,
    >,
    health_tx: SharedHealthSender,
    overlays: FrameOverlays,
    finish_wait: Option<EncoderFinishWait>,
    offload_segment_bookkeeping: bool,
    stop_cut: Option<super::core::StopCut>,
    frame_accounting: Option<Arc<ScreenFrameAccounting>>,
    encoder_packets: Option<Arc<AtomicU64>>,
    loss_window: LossWindow,
    zero_copy_device: Option<windows::Win32::Graphics::Direct3D11::ID3D11Device>,
    smooth: bool,
    encoder_replaced: Arc<AtomicBool>,
}

pub struct WindowsFragmentedM4SMuxerConfig {
    pub timed_fragments: bool,
    pub segment_duration: Duration,
    pub preset: H264Preset,
    pub bpp: f32,
    pub video_bitrate: Option<u32>,
    pub output_size: Option<(u32, u32)>,
    pub shared_pause_state: Option<SharedPauseState>,
    pub disk_space_callback: Option<DiskSpaceCallback>,
    pub segment_tx: Option<
        std::sync::mpsc::Sender<frameever_enc_ffmpeg::segmented_stream::SegmentCompletedEvent>,
    >,
    pub overlays: FrameOverlays,
    pub finish_wait: Option<EncoderFinishWait>,
    pub offload_segment_bookkeeping: bool,
    pub frame_accounting: Option<Arc<ScreenFrameAccounting>>,
    pub zero_copy_device: Option<windows::Win32::Graphics::Direct3D11::ID3D11Device>,
    pub smooth: bool,
}

impl Default for WindowsFragmentedM4SMuxerConfig {
    fn default() -> Self {
        Self {
            timed_fragments: false,
            segment_duration: Duration::from_secs(2),
            preset: H264Preset::Ultrafast,
            bpp: H264EncoderBuilder::QUALITY_BPP,
            video_bitrate: None,
            output_size: None,
            shared_pause_state: None,
            disk_space_callback: None,
            segment_tx: None,
            overlays: FrameOverlays::default(),
            finish_wait: None,
            offload_segment_bookkeeping: false,
            frame_accounting: None,
            zero_copy_device: None,
            smooth: false,
        }
    }
}

impl Muxer for WindowsFragmentedM4SMuxer {
    type Config = WindowsFragmentedM4SMuxerConfig;

    async fn setup(
        config: Self::Config,
        output_path: PathBuf,
        video_config: Option<VideoInfo>,
        _audio_config: Option<AudioInfo>,
        pause_flag: Arc<AtomicBool>,
        _tasks: &mut TaskPool,
    ) -> anyhow::Result<Self>
    where
        Self: Sized,
    {
        let video_config =
            video_config.ok_or_else(|| anyhow!("invariant: video config expected"))?;

        std::fs::create_dir_all(&output_path)
            .with_context(|| format!("Failed to create segments directory: {output_path:?}"))?;

        let pause = config
            .shared_pause_state
            .unwrap_or_else(|| SharedPauseState::new(pause_flag));
        if let Some(accounting) = &config.frame_accounting {
            accounting.attach();
        }

        let mut muxer = Self {
            timed_fragments: config.timed_fragments,
            base_path: output_path,
            video_config,
            segment_duration: config.segment_duration,
            preset: config.preset,
            bpp: config.bpp,
            video_bitrate: config.video_bitrate,
            output_size: config.output_size,
            state: None,
            pause,
            frame_drops: FrameDropTracker::new(
                SharedHealthSender::new(),
                "muxer:windows-fragmented",
            ),
            started: false,
            disk_space_callback: config.disk_space_callback,
            segment_tx: config.segment_tx,
            health_tx: SharedHealthSender::new(),
            overlays: config.overlays,
            finish_wait: config.finish_wait,
            offload_segment_bookkeeping: config.offload_segment_bookkeeping,
            stop_cut: super::core::StopCut::current(),
            frame_accounting: config.frame_accounting,
            encoder_packets: None,
            loss_window: LossWindow::default(),
            zero_copy_device: config.zero_copy_device,
            smooth: config.smooth,
            encoder_replaced: Arc::default(),
        };

        muxer.start_encoder()?;

        Ok(muxer)
    }

    fn stop(&mut self) {
        if let Some(state) = &self.state
            && let Err(e) = state.video_tx.send(None)
        {
            trace!("Windows M4S encoder channel already closed during stop: {e}");
        }
    }

    fn finish(&mut self, _timestamp: Duration) -> anyhow::Result<anyhow::Result<()>> {
        let result = match self.state.take() {
            Some(mut state) => finish_segmented_encoder_impl(
                &mut state,
                "Windows M4S encoder",
                "Failed to finish segmented encoder",
                &self.health_tx,
                self.finish_wait.as_ref(),
            ),
            None => Ok(()),
        };
        if let Some(accounting) = &self.frame_accounting {
            accounting.record_finished(
                self.encoder_packets
                    .as_ref()
                    .map(|packets| packets.load(Ordering::Relaxed)),
            );
            if let Some(lost) = self.loss_window.finish(accounting.totals()) {
                warn_frame_loss(lost, &self.health_tx);
            }
            log_frame_totals(accounting, &self.base_path);
        }

        Ok(result)
    }

    fn set_health_sender(&mut self, tx: HealthSender) {
        self.health_tx.set(tx);
        self.frame_drops.health_tx = self.health_tx.clone();
    }

    fn video_encoder_replaced(&self) -> Option<Arc<AtomicBool>> {
        Some(self.encoder_replaced.clone())
    }
}

impl WindowsFragmentedM4SMuxer {
    fn start_encoder(&mut self) -> anyhow::Result<()> {
        let buffer_size = get_muxer_buffer_size();
        debug!(
            buffer_size = buffer_size,
            "Windows M4S muxer encoder channel buffer size"
        );

        let (video_tx, video_rx) =
            sync_channel::<Option<(screen_capture::ScreenFrame, Duration)>>(buffer_size);
        let (ready_tx, ready_rx) = sync_channel::<anyhow::Result<()>>(1);

        let encoder_config = SegmentedVideoEncoderConfig {
            segment_duration: self.segment_duration,
            preset: self.preset,
            bpp: self.bpp,
            video_bitrate: self.video_bitrate,
            output_size: self.output_size,
            prefer_videotoolbox_hw_input: false,
            d3d11_hw_input: self.zero_copy_device.clone(),
            native_nvenc: self.smooth,
            ..Default::default()
        };

        let mut encoder = SegmentedVideoEncoder::init_with_timed_fragments(
            self.base_path.clone(),
            self.video_config,
            encoder_config,
            self.timed_fragments,
        )?;
        if let Some(callback) = &self.disk_space_callback {
            encoder.set_disk_space_callback(callback.clone());
        }
        if self.offload_segment_bookkeeping
            && let Err(error) = encoder.offload_segment_bookkeeping()
        {
            warn!(%error, "Segment bookkeeping thread unavailable, keeping it on the encoder thread");
        }
        if let Some(tx) = self.segment_tx.take() {
            encoder.set_segment_callback(tx);
        }
        self.encoder_packets = Some(encoder.packets_written_counter());
        EncoderFinishWait::watch(self.finish_wait.as_ref(), &mut encoder);
        let encoder = Arc::new(Mutex::new(encoder));
        let encoder_clone = encoder.clone();

        let video_config = self.video_config;
        let health_tx = self.health_tx.clone();
        let base_path = self.base_path.clone();
        let pause_flag = self.pause.flag();
        let stop_cut = self.stop_cut.clone();
        let frame_accounting = self.frame_accounting.clone();
        let smooth = self.smooth;
        let encoder_replaced = self.encoder_replaced.clone();
        let mut baker = std::mem::take(&mut self.overlays).baker();
        let mut layer_painter: Option<(ID3D11Device, scap_direct3d::LayerPainter)> = None;
        if let Some(baker) = &mut baker {
            baker.expect_frames_of((video_config.width, video_config.height));
        }
        let encoder_handle = std::thread::Builder::new()
            .name("win-m4s-segment-encoder".to_string())
            .spawn(move || {
                frameever_mediafoundation_utils::thread_init();

                if ready_tx.send(Ok(())).is_err() {
                    return Err(anyhow!("Failed to send ready signal - receiver dropped"));
                }

                let mut pacer = FramePacer::new(video_config.fps()).stopping_at(stop_cut);
                if smooth {
                    pacer = pacer.on_fixed_clock();
                    info!(fps = video_config.fps(), "Sending frames to the encoder on a fixed clock");
                }
                let mut last_ffmpeg_frame: Option<ffmpeg::frame::Video> = None;
                let mut latest_frame: Option<screen_capture::ScreenFrame> = None;
                let mut canvas: Option<Canvas> = None;
                let mut first_timestamp: Option<Duration> = None;

                let mut slow_convert_count = 0u32;
                let mut slow_encode_count = 0u32;
                let mut total_frames = 0u64;
                let mut duplicated_frames = 0u64;
                let mut disk_monitor = DiskSpaceMonitor::new();
                let mut disk_exhausted = false;
                const SLOW_THRESHOLD_MS: u128 = 5;
                let encode_failures = Cell::new(0u64);
                let encode_drops = RefCell::new(FrameDropTracker::new(
                    health_tx.clone(),
                    "encoder:windows-fragmented",
                ));

                let normalize_timestamp =
                    |ts: Duration, first: &mut Option<Duration>| -> Duration {
                        if let Some(first_ts) = *first {
                            ts.checked_sub(first_ts).unwrap_or(Duration::ZERO)
                        } else {
                            *first = Some(ts);
                            Duration::ZERO
                        }
                    };

                let encode_frame_fn = |ffmpeg_frame: ffmpeg::frame::Video,
                                       timestamp: Duration,
                                       repeat: bool,
                                       slow_encode_count: &mut u32,
                                       total_frames: &mut u64,
                                       encoder: &Arc<Mutex<SegmentedVideoEncoder>>|
                 -> anyhow::Result<()> {
                    let encode_start = std::time::Instant::now();

                    let encoded = match encoder.lock() {
                        Ok(mut enc) => {
                            let result = enc.queue_frame(ffmpeg_frame, timestamp);
                            let encoded = report_encode_result(
                                &mut enc,
                                result,
                                &encode_failures,
                                &encode_drops,
                                &health_tx,
                                "screen",
                                Some(&encoder_replaced),
                            );
                            if let Some(accounting) = &frame_accounting {
                                accounting.record_encoded(
                                    repeat,
                                    encoded,
                                    Some(enc.packets_written()),
                                );
                            }
                            encoded
                        }
                        Err(_) => {
                            return Err(anyhow!(
                                "Encoder mutex poisoned - all subsequent frames would be lost"
                            ));
                        }
                    };

                    let encode_elapsed_ms = encode_start.elapsed().as_millis();

                    if encode_elapsed_ms > SLOW_THRESHOLD_MS {
                        *slow_encode_count += 1;
                        if *slow_encode_count <= 5 || slow_encode_count.is_multiple_of(100) {
                            debug!(
                                elapsed_ms = encode_elapsed_ms,
                                count = *slow_encode_count,
                                "encoder.queue_frame exceeded {}ms threshold",
                                SLOW_THRESHOLD_MS
                            );
                        }
                    }

                    if encoded {
                        *total_frames += 1;
                    }
                    Ok(())
                };

                loop {
                    if matches!(
                        disk_monitor.poll(&base_path, &health_tx),
                        super::core::DiskSpacePollResult::Exhausted { .. }
                            | super::core::DiskSpacePollResult::Stopped
                    ) {
                        disk_exhausted = true;
                    }
                    if disk_exhausted {
                        break;
                    }

                    let convert_start = std::time::Instant::now();

                    let paced = pacer.next(&video_rx, &pause_flag);
                    for _ in 0..pacer.take_dropped() {
                        if let Some(accounting) = &frame_accounting {
                            accounting.record_encoded(false, false, None);
                        }
                    }
                    let native = encoder_clone
                        .lock()
                        .is_ok_and(|encoder| encoder.is_native_nvenc());
                    if native {
                        let (timestamp, repeat) = match paced {
                            Paced::Frame(frame, ts) => {
                                latest_frame = Some(frame);
                                (ts, false)
                            }
                            Paced::Repeat(ts) => (ts, true),
                            Paced::End => break,
                        };
                        let Some(frame) = &latest_frame else {
                            continue;
                        };
                        let now = std::time::Instant::now();
                        let canvas = match Canvas::draw(&mut canvas, frame) {
                            Ok(canvas) => canvas,
                            Err(error) => {
                                warn!(%error, "Could not copy the captured frame onto the canvas");
                                continue;
                            }
                        };
                        if let Some(baker) = baker.as_mut() {
                            paint_overlays_on_gpu(
                                baker,
                                &mut layer_painter,
                                &canvas.texture,
                                canvas.size,
                                now,
                            );
                        }
                        let normalized_ts = normalize_timestamp(timestamp, &mut first_timestamp);
                        let encode_start = std::time::Instant::now();
                        let Ok(mut enc) = encoder_clone.lock() else {
                            return Err(anyhow!(
                                "Encoder mutex poisoned - all subsequent frames would be lost"
                            ));
                        };
                        let result = enc.queue_texture(&canvas.texture, normalized_ts);
                        if !enc.is_native_nvenc() {
                            report_replaced_encoder(
                                &mut enc,
                                &health_tx,
                                "screen",
                                Some(&encoder_replaced),
                            );
                            if let Some(accounting) = &frame_accounting {
                                accounting.record_encoder_replaced(enc.packets_written());
                            }
                            drop(enc);
                            let picture = frame.as_ffmpeg();
                            latest_frame = None;
                            match picture {
                                Ok(mut picture) => {
                                    if let Some(baker) = baker.as_mut() {
                                        baker.captured(&mut picture, now);
                                    }
                                    last_ffmpeg_frame = Some(reference_video_frame(&picture));
                                    encode_frame_fn(
                                        picture,
                                        normalized_ts,
                                        repeat,
                                        &mut slow_encode_count,
                                        &mut total_frames,
                                        &encoder_clone,
                                    )?;
                                }
                                Err(error) => {
                                    warn!(%error, "Could not read back the frame direct NVENC refused");
                                    if let Some(accounting) = &frame_accounting {
                                        accounting.record_encoded(repeat, false, None);
                                    }
                                }
                            }
                            continue;
                        }
                        let fresh = matches!(
                            result,
                            Ok(frameever_enc_ffmpeg::nvenc::Queued::Encoded)
                        );
                        let encoded = report_encode_result(
                            &mut enc,
                            result.map(|_| ()),
                            &encode_failures,
                            &encode_drops,
                            &health_tx,
                            "screen",
                            Some(&encoder_replaced),
                        );
                        if let Some(accounting) = &frame_accounting {
                            accounting.record_encoded(
                                repeat || !fresh,
                                encoded,
                                Some(enc.packets_written()),
                            );
                        }
                        drop(enc);
                        if repeat {
                            duplicated_frames += 1;
                        }
                        if encoded {
                            total_frames += 1;
                        }
                        let encode_ms = encode_start.elapsed().as_millis();
                        if encode_ms > SLOW_THRESHOLD_MS {
                            slow_encode_count += 1;
                            if slow_encode_count <= 5 || slow_encode_count.is_multiple_of(100) {
                                debug!(
                                    elapsed_ms = encode_ms,
                                    count = slow_encode_count,
                                    "Rendering and handing one frame to NVENC was slow"
                                );
                            }
                        }
                        continue;
                    }
                    let (ffmpeg_frame, timestamp, repeat) = match paced
                    {
                        Paced::Frame(frame, ts) => {
                            let gpu_start = std::time::Instant::now();
                            let encodes_on_gpu = encoder_clone
                                .lock()
                                .is_ok_and(|encoder| encoder.is_d3d11_hw_input());
                            let painted_on_gpu = baker.as_mut().is_none_or(|baker| {
                                encodes_on_gpu
                                    && paint_overlays_on_gpu(
                                        baker,
                                        &mut layer_painter,
                                        frame.texture(),
                                        (frame.width(), frame.height()),
                                        gpu_start,
                                    )
                            });
                            let converted = encoder_frame(&encoder_clone, &frame, painted_on_gpu);
                            let gpu_ms = gpu_start.elapsed().as_millis();
                            if gpu_ms > 20 {
                                debug!(gpu_ms, "Zero-copy conversion of one captured frame was slow");
                            }
                            match converted {
                                Ok(mut f) => {
                                    if let Some(baker) = baker.as_mut().filter(|_| !painted_on_gpu) {
                                        baker.captured(&mut f, std::time::Instant::now());
                                    }
                                    last_ffmpeg_frame = Some(reference_video_frame(&f));
                                    (Some(f), ts, false)
                                }
                                Err(e) => {
                                    warn!("Failed to convert D3D11 frame: {e:?}");
                                    if let Some(accounting) = &frame_accounting {
                                        accounting.record_encoded(false, false, None);
                                    }
                                    duplicated_frames += 1;
                                    (
                                        last_ffmpeg_frame.as_ref().map(reference_video_frame),
                                        ts,
                                        true,
                                    )
                                }
                            }
                        }
                        Paced::Repeat(ts) => {
                            let Some(f) = &last_ffmpeg_frame else {
                                continue;
                            };
                            duplicated_frames += 1;
                            let repainted = baker
                                .as_mut()
                                .and_then(|baker| baker.repeated(f, std::time::Instant::now()));
                            match repainted {
                                Some(frame) => {
                                    last_ffmpeg_frame = Some(reference_video_frame(&frame));
                                    (Some(frame), ts, true)
                                }
                                None => (Some(reference_video_frame(f)), ts, true),
                            }
                        }
                        Paced::End => {
                            let mut drained = 0u64;
                            let drain_start = std::time::Instant::now();
                            let drain_timeout = Duration::from_millis(500);

                            loop {
                                match video_rx.recv_timeout(Duration::from_millis(10)) {
                                    Ok(Some((frame, ts))) => {
                                        match encoder_frame(&encoder_clone, &frame, baker.is_none())
                                        {
                                            Ok(mut f) => {
                                                if let Some(baker) = &mut baker {
                                                    baker.captured(
                                                        &mut f,
                                                        std::time::Instant::now(),
                                                    );
                                                }
                                                let normalized_ts =
                                                    normalize_timestamp(ts, &mut first_timestamp);
                                                if let Err(e) = encode_frame_fn(
                                                    f,
                                                    normalized_ts,
                                                    false,
                                                    &mut slow_encode_count,
                                                    &mut total_frames,
                                                    &encoder_clone,
                                                ) {
                                                    warn!("Failed to encode drained frame: {e}");
                                                    break;
                                                }
                                                drained += 1;
                                            }
                                            Err(_) => {
                                                if let Some(accounting) = &frame_accounting {
                                                    accounting.record_encoded(false, false, None);
                                                }
                                            }
                                        }
                                    }
                                    Ok(None) => break,
                                    Err(RecvTimeoutError::Timeout) => {
                                        if drain_start.elapsed() > drain_timeout {
                                            break;
                                        }
                                    }
                                    Err(RecvTimeoutError::Disconnected) => break,
                                }
                            }

                            if drained > 0 {
                                debug!(drained = drained, "Drained remaining frames before exit");
                            }
                            break;
                        }
                    };

                    let convert_elapsed_ms = convert_start.elapsed().as_millis();

                    let Some(ffmpeg_frame) = ffmpeg_frame else {
                        continue;
                    };

                    if convert_elapsed_ms > SLOW_THRESHOLD_MS {
                        slow_convert_count += 1;
                        if slow_convert_count <= 5 || slow_convert_count.is_multiple_of(100) {
                            debug!(
                                elapsed_ms = convert_elapsed_ms,
                                count = slow_convert_count,
                                "D3D11 frame conversion exceeded {}ms threshold",
                                SLOW_THRESHOLD_MS
                            );
                        }
                    }

                    let normalized_ts = normalize_timestamp(timestamp, &mut first_timestamp);
                    if let Err(e) = encode_frame_fn(
                        ffmpeg_frame,
                        normalized_ts,
                        repeat,
                        &mut slow_encode_count,
                        &mut total_frames,
                        &encoder_clone,
                    ) {
                        error!("Encoder mutex poisoned - encoder thread likely panicked, stopping");
                        return Err(e);
                    }
                    read_back_once_off_d3d11(&mut last_ffmpeg_frame, &encoder_clone, &video_config);
                }

                if total_frames > 0 {
                    debug!(
                        total_frames = total_frames,
                        duplicated_frames = duplicated_frames,
                        slow_converts = slow_convert_count,
                        slow_encodes = slow_encode_count,
                        slow_convert_pct = format!(
                            "{:.1}%",
                            100.0 * slow_convert_count as f64 / total_frames as f64
                        ),
                        slow_encode_pct = format!(
                            "{:.1}%",
                            100.0 * slow_encode_count as f64 / total_frames as f64
                        ),
                        "Windows M4S encoder timing summary (using SegmentedVideoEncoder)"
                    );
                }

                Ok(())
            })?;

        ready_rx
            .recv()
            .map_err(|_| anyhow!("Windows M4S encoder thread ended unexpectedly"))??;

        self.state = Some(EncoderState {
            video_tx,
            encoder,
            encoder_handle: Some(encoder_handle),
        });

        self.started = true;

        info!(
            path = %self.base_path.display(),
            "Started Windows M4S fragmented video encoder"
        );

        Ok(())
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

fn hand_to_encoder<T>(
    video_tx: Option<&SyncSender<Option<(T, Duration)>>>,
    frame: T,
    timestamp: Duration,
    accounting: Option<&ScreenFrameAccounting>,
) -> anyhow::Result<bool> {
    let Some(video_tx) = video_tx else {
        return Ok(false);
    };
    if let Some(accounting) = accounting {
        accounting.record_accepted(FrameLossCarry::default(), true);
    }
    if video_tx.send(Some((frame, timestamp))).is_err() {
        if let Some(accounting) = accounting {
            accounting.record_muxer_dropped(false);
        }
        return Err(anyhow!("Windows M4S encoder channel disconnected"));
    }
    if let Some(accounting) = accounting {
        accounting.record_handed_to_encoder(false);
    }
    Ok(true)
}

impl VideoMuxer for WindowsFragmentedM4SMuxer {
    type VideoFrame = screen_capture::VideoFrame;

    fn send_video_frame(
        &mut self,
        frame: Self::VideoFrame,
        timestamp: Duration,
    ) -> anyhow::Result<()> {
        let Some(adjusted_timestamp) = self.pause.adjust(timestamp)? else {
            return Ok(());
        };

        let accounting = self.frame_accounting.as_deref();
        if hand_to_encoder(
            self.state.as_ref().map(|state| &state.video_tx),
            frame.frame,
            adjusted_timestamp,
            accounting,
        )? {
            self.frame_drops.record_frame();
        }

        if let Some(accounting) = accounting
            && let Some(lost) = self
                .loss_window
                .observe(std::time::Instant::now(), accounting.totals())
        {
            warn_frame_loss(lost, &self.health_tx);
        }

        Ok(())
    }
}

impl AudioMuxer for WindowsFragmentedM4SMuxer {
    fn send_audio_frame(&mut self, _frame: AudioFrame, _timestamp: Duration) -> anyhow::Result<()> {
        Ok(())
    }
}

struct CameraEncoderState {
    video_tx: SyncSender<Option<(NativeCameraFrame, Duration)>>,
    encoder: Arc<Mutex<SegmentedVideoEncoder>>,
    encoder_handle: Option<JoinHandle<anyhow::Result<()>>>,
}

pub struct WindowsFragmentedM4SCameraMuxer {
    base_path: PathBuf,
    video_config: VideoInfo,
    segment_duration: Duration,
    preset: H264Preset,
    bpp: f32,
    output_size: Option<(u32, u32)>,
    state: Option<CameraEncoderState>,
    pause: SharedPauseState,
    frame_drops: FrameDropTracker,
    started: bool,
    disk_space_callback: Option<DiskSpaceCallback>,
    health_tx: SharedHealthSender,
    finish_wait: Option<EncoderFinishWait>,
    offload_segment_bookkeeping: bool,
    stop_cut: Option<super::core::StopCut>,
}

pub struct WindowsFragmentedM4SCameraMuxerConfig {
    pub segment_duration: Duration,
    pub preset: H264Preset,
    pub bpp: f32,
    pub output_size: Option<(u32, u32)>,
    pub shared_pause_state: Option<SharedPauseState>,
    pub disk_space_callback: Option<DiskSpaceCallback>,
    pub finish_wait: Option<EncoderFinishWait>,
    pub offload_segment_bookkeeping: bool,
}

impl Default for WindowsFragmentedM4SCameraMuxerConfig {
    fn default() -> Self {
        Self {
            segment_duration: Duration::from_secs(3),
            preset: H264Preset::Ultrafast,
            bpp: H264EncoderBuilder::QUALITY_BPP,
            output_size: None,
            shared_pause_state: None,
            disk_space_callback: None,
            finish_wait: None,
            offload_segment_bookkeeping: false,
        }
    }
}

impl Muxer for WindowsFragmentedM4SCameraMuxer {
    type Config = WindowsFragmentedM4SCameraMuxerConfig;

    async fn setup(
        config: Self::Config,
        output_path: PathBuf,
        video_config: Option<VideoInfo>,
        _audio_config: Option<AudioInfo>,
        pause_flag: Arc<AtomicBool>,
        _tasks: &mut TaskPool,
    ) -> anyhow::Result<Self>
    where
        Self: Sized,
    {
        let video_config =
            video_config.ok_or_else(|| anyhow!("invariant: video config expected for camera"))?;

        std::fs::create_dir_all(&output_path).with_context(|| {
            format!("Failed to create camera segments directory: {output_path:?}")
        })?;

        let pause = config
            .shared_pause_state
            .unwrap_or_else(|| SharedPauseState::new(pause_flag));

        let mut muxer = Self {
            base_path: output_path,
            video_config,
            segment_duration: config.segment_duration,
            preset: config.preset,
            bpp: config.bpp,
            output_size: config.output_size,
            state: None,
            pause,
            frame_drops: FrameDropTracker::new(
                SharedHealthSender::new(),
                "muxer:windows-fragmented-camera",
            ),
            started: false,
            disk_space_callback: config.disk_space_callback,
            health_tx: SharedHealthSender::new(),
            finish_wait: config.finish_wait,
            offload_segment_bookkeeping: config.offload_segment_bookkeeping,
            stop_cut: super::core::StopCut::current(),
        };

        muxer.start_encoder()?;

        Ok(muxer)
    }

    fn stop(&mut self) {
        if let Some(state) = &self.state
            && let Err(e) = state.video_tx.send(None)
        {
            trace!("Windows M4S camera encoder channel already closed during stop: {e}");
        }
    }

    fn finish(&mut self, _timestamp: Duration) -> anyhow::Result<anyhow::Result<()>> {
        if let Some(mut state) = self.state.take()
            && let Err(error) = finish_segmented_encoder_impl(
                &mut state,
                "Windows M4S camera encoder",
                "Failed to finish camera segmented encoder",
                &self.health_tx,
                self.finish_wait.as_ref(),
            )
        {
            return Ok(Err(error));
        }

        Ok(Ok(()))
    }

    fn set_health_sender(&mut self, tx: HealthSender) {
        self.health_tx.set(tx);
        self.frame_drops.health_tx = self.health_tx.clone();
    }
}

impl WindowsFragmentedM4SCameraMuxer {
    fn normalize_video_config_for_frame(&mut self, frame: &NativeCameraFrame) {
        let mut updated = false;

        let desired_pixel_format = match frame.pixel_format {
            frameever_camera_windows::PixelFormat::UYVY422 => Pixel::YUYV422,
            _ => self.video_config.pixel_format,
        };

        if desired_pixel_format != self.video_config.pixel_format {
            self.video_config.pixel_format = desired_pixel_format;
            updated = true;
        }

        if frame.width != self.video_config.width {
            self.video_config.width = frame.width;
            updated = true;
        }

        if frame.height != self.video_config.height {
            self.video_config.height = frame.height;
            updated = true;
        }

        if updated {
            info!(
                width = self.video_config.width,
                height = self.video_config.height,
                pixel_format = ?self.video_config.pixel_format,
                "Adjusted camera video config to match native frame"
            );
        }
    }

    fn ensure_encoder_started(&mut self, frame: &NativeCameraFrame) -> anyhow::Result<()> {
        if self.started {
            return Ok(());
        }

        self.normalize_video_config_for_frame(frame);
        self.start_encoder()
    }

    fn start_encoder(&mut self) -> anyhow::Result<()> {
        let buffer_size = get_muxer_buffer_size();
        debug!(
            buffer_size = buffer_size,
            "Windows M4S camera muxer encoder channel buffer size"
        );

        let (video_tx, video_rx) =
            sync_channel::<Option<(NativeCameraFrame, Duration)>>(buffer_size);
        let (ready_tx, ready_rx) = sync_channel::<anyhow::Result<()>>(1);

        let encoder_config = SegmentedVideoEncoderConfig {
            segment_duration: self.segment_duration,
            preset: self.preset,
            bpp: self.bpp,
            video_bitrate: None,
            output_size: self.output_size,
            prefer_videotoolbox_hw_input: false,
            ..Default::default()
        };

        let mut encoder = SegmentedVideoEncoder::init_with_timed_fragments(
            self.base_path.clone(),
            self.video_config,
            encoder_config,
            true,
        )?;
        if let Some(callback) = &self.disk_space_callback {
            encoder.set_disk_space_callback(callback.clone());
        }
        if self.offload_segment_bookkeeping
            && let Err(error) = encoder.offload_segment_bookkeeping()
        {
            warn!(%error, "Camera segment bookkeeping thread unavailable, keeping it on the encoder thread");
        }
        EncoderFinishWait::watch(self.finish_wait.as_ref(), &mut encoder);
        let encoder = Arc::new(Mutex::new(encoder));
        let encoder_clone = encoder.clone();

        let video_config = self.video_config;
        let health_tx = self.health_tx.clone();
        let base_path = self.base_path.clone();
        let pause_flag = self.pause.flag();
        let stop_cut = self.stop_cut.clone();
        let encoder_handle = std::thread::Builder::new()
            .name("win-m4s-camera-segment-encoder".to_string())
            .spawn(move || {
                frameever_mediafoundation_utils::thread_init();

                if ready_tx.send(Ok(())).is_err() {
                    return Err(anyhow!(
                        "Failed to send ready signal - camera receiver dropped"
                    ));
                }

                let mut pacer = FramePacer::new(video_config.fps()).stopping_at(stop_cut);
                let mut last_frame: Option<NativeCameraFrame> = None;
                let mut first_timestamp: Option<Duration> = None;

                let mut slow_convert_count = 0u32;
                let mut slow_encode_count = 0u32;
                let mut total_frames = 0u64;
                let mut duplicated_frames = 0u64;
                let mut disk_monitor = DiskSpaceMonitor::new();
                let mut disk_exhausted = false;
                const SLOW_THRESHOLD_MS: u128 = 5;
                let encode_failures = Cell::new(0u64);
                let encode_drops = RefCell::new(FrameDropTracker::new(
                    health_tx.clone(),
                    "encoder:windows-fragmented-camera",
                ));

                let normalize_timestamp =
                    |ts: Duration, first: &mut Option<Duration>| -> Duration {
                        if let Some(first_ts) = *first {
                            ts.checked_sub(first_ts).unwrap_or(Duration::ZERO)
                        } else {
                            *first = Some(ts);
                            Duration::ZERO
                        }
                    };

                let encode_camera_frame_fn =
                    |camera_frame: &NativeCameraFrame,
                     timestamp: Duration,
                     slow_convert_count: &mut u32,
                     slow_encode_count: &mut u32,
                     total_frames: &mut u64,
                     encoder: &Arc<Mutex<SegmentedVideoEncoder>>|
                     -> anyhow::Result<()> {
                        let convert_start = std::time::Instant::now();
                        let ffmpeg_frame_result = camera_frame_to_ffmpeg(camera_frame);
                        let convert_elapsed_ms = convert_start.elapsed().as_millis();

                        if convert_elapsed_ms > SLOW_THRESHOLD_MS {
                            *slow_convert_count += 1;
                            if *slow_convert_count <= 5 || slow_convert_count.is_multiple_of(100) {
                                debug!(
                                    elapsed_ms = convert_elapsed_ms,
                                    count = *slow_convert_count,
                                    "Camera frame conversion exceeded {}ms threshold",
                                    SLOW_THRESHOLD_MS
                                );
                            }
                        }

                        let encoded = match ffmpeg_frame_result {
                            Ok(ffmpeg_frame) => {
                                let encode_start = std::time::Instant::now();

                                let encoded = match encoder.lock() {
                                    Ok(mut enc) => {
                                        let result = enc.queue_frame(ffmpeg_frame, timestamp);
                                        report_encode_result(
                                            &mut enc,
                                            result,
                                            &encode_failures,
                                            &encode_drops,
                                            &health_tx,
                                            "camera",
                                            None,
                                        )
                                    }
                                    Err(_) => {
                                        return Err(anyhow!(
                                            "Camera encoder mutex poisoned - all subsequent frames would be lost"
                                        ));
                                    }
                                };

                                let encode_elapsed_ms = encode_start.elapsed().as_millis();

                                if encode_elapsed_ms > SLOW_THRESHOLD_MS {
                                    *slow_encode_count += 1;
                                    if *slow_encode_count <= 5
                                        || slow_encode_count.is_multiple_of(100)
                                    {
                                        debug!(
                                            elapsed_ms = encode_elapsed_ms,
                                            count = *slow_encode_count,
                                            "Camera encoder.queue_frame exceeded {}ms threshold",
                                            SLOW_THRESHOLD_MS
                                        );
                                    }
                                }
                                encoded
                            }
                            Err(e) => {
                                warn!("Failed to convert camera frame: {e:?}");
                                false
                            }
                        };

                        if encoded {
                            *total_frames += 1;
                        }
                        Ok(())
                    };


                loop {
                    if matches!(
                        disk_monitor.poll(&base_path, &health_tx),
                        super::core::DiskSpacePollResult::Exhausted { .. }
                            | super::core::DiskSpacePollResult::Stopped
                    ) {
                        disk_exhausted = true;
                    }
                    if disk_exhausted {
                        break;
                    }

                    let (camera_frame, timestamp) = match pacer.next(&video_rx, &pause_flag) {
                        Paced::Frame(frame, ts) => {
                            last_frame = Some(frame.clone());
                            (frame, ts)
                        }
                        Paced::Repeat(ts) => {
                            let Some(frame) = &last_frame else {
                                continue;
                            };
                            duplicated_frames += 1;
                            (frame.clone(), ts)
                        }
                        Paced::End => {
                            let mut drained = 0u64;
                            let drain_start = std::time::Instant::now();
                            let drain_timeout = Duration::from_millis(500);

                            loop {
                                match video_rx.recv_timeout(Duration::from_millis(10)) {
                                    Ok(Some((frame, ts))) => {
                                        let normalized_ts =
                                            normalize_timestamp(ts, &mut first_timestamp);
                                        if let Err(e) = encode_camera_frame_fn(
                                            &frame,
                                            normalized_ts,
                                            &mut slow_convert_count,
                                            &mut slow_encode_count,
                                            &mut total_frames,
                                            &encoder_clone,
                                        ) {
                                            warn!("Failed to encode drained camera frame: {e}");
                                            break;
                                        }
                                        drained += 1;
                                    }
                                    Ok(None) => break,
                                    Err(RecvTimeoutError::Timeout) => {
                                        if drain_start.elapsed() > drain_timeout {
                                            break;
                                        }
                                    }
                                    Err(RecvTimeoutError::Disconnected) => break,
                                }
                            }

                            if drained > 0 {
                                debug!(
                                    drained = drained,
                                    "Drained remaining camera frames before exit"
                                );
                            }
                            break;
                        }
                    };

                    let normalized_ts = normalize_timestamp(timestamp, &mut first_timestamp);
                    if let Err(e) = encode_camera_frame_fn(
                        &camera_frame,
                        normalized_ts,
                        &mut slow_convert_count,
                        &mut slow_encode_count,
                        &mut total_frames,
                        &encoder_clone,
                    ) {
                        error!("Camera encoder mutex poisoned - encoder thread likely panicked, stopping");
                        return Err(e);
                    }
                }

                if total_frames > 0 {
                    debug!(
                        total_frames = total_frames,
                        duplicated_frames = duplicated_frames,
                        slow_converts = slow_convert_count,
                        slow_encodes = slow_encode_count,
                        slow_convert_pct = format!(
                            "{:.1}%",
                            100.0 * slow_convert_count as f64 / total_frames as f64
                        ),
                        slow_encode_pct = format!(
                            "{:.1}%",
                            100.0 * slow_encode_count as f64 / total_frames as f64
                        ),
                        "Windows M4S camera encoder timing summary"
                    );
                }

                Ok(())
            })?;

        ready_rx
            .recv()
            .map_err(|_| anyhow!("Windows M4S camera encoder thread ended unexpectedly"))??;

        self.state = Some(CameraEncoderState {
            video_tx,
            encoder,
            encoder_handle: Some(encoder_handle),
        });

        self.started = true;

        info!(
            path = %self.base_path.display(),
            "Started Windows M4S fragmented camera encoder"
        );

        Ok(())
    }
}

impl VideoMuxer for WindowsFragmentedM4SCameraMuxer {
    type VideoFrame = NativeCameraFrame;

    fn send_video_frame(
        &mut self,
        frame: Self::VideoFrame,
        timestamp: Duration,
    ) -> anyhow::Result<()> {
        let Some(adjusted_timestamp) = self.pause.adjust(timestamp)? else {
            return Ok(());
        };

        self.ensure_encoder_started(&frame)?;

        if let Some(state) = &self.state {
            match state.video_tx.send(Some((frame, adjusted_timestamp))) {
                Ok(()) => {
                    self.frame_drops.record_frame();
                }
                Err(_) => {
                    return Err(anyhow!("Windows M4S camera encoder channel disconnected"));
                }
            }
        }

        Ok(())
    }
}

impl AudioMuxer for WindowsFragmentedM4SCameraMuxer {
    fn send_audio_frame(&mut self, _frame: AudioFrame, _timestamp: Duration) -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EncoderFinishWait, FinishableEncoderState, ScreenFrameAccounting, SharedHealthSender,
        finish_segmented_encoder_impl, hand_to_encoder, reference_video_frame,
    };
    use crate::frame_overlays::FrameOverlays;
    use std::{sync::mpsc::sync_channel, thread::JoinHandle, time::Duration};

    #[test]
    fn every_counted_screen_frame_is_written_or_lost() {
        let accounting = ScreenFrameAccounting::default();
        let (video_tx, video_rx) = sync_channel(4);

        assert!(hand_to_encoder(Some(&video_tx), 1u8, Duration::ZERO, Some(&accounting)).unwrap());
        drop(video_rx);
        assert!(hand_to_encoder(Some(&video_tx), 2u8, Duration::ZERO, Some(&accounting)).is_err());
        assert!(
            !hand_to_encoder(
                None::<&std::sync::mpsc::SyncSender<Option<(u8, Duration)>>>,
                3u8,
                Duration::ZERO,
                Some(&accounting),
            )
            .unwrap()
        );
        accounting.record_encoded(false, true, Some(1));
        accounting.record_finished(Some(1));

        let totals = accounting.totals();
        assert_eq!(totals.delivered, 2, "{totals:?}");
        assert_eq!(totals.handed_to_encoder, 1, "{totals:?}");
        assert_eq!(totals.written, 1, "{totals:?}");
        assert_eq!(totals.lost_before_encoder, 1, "{totals:?}");
        assert_eq!(
            totals.displayed,
            totals.written + totals.lost(),
            "{totals:?}"
        );
    }

    struct ExitedEncoder(Option<JoinHandle<anyhow::Result<()>>>);

    impl FinishableEncoderState for ExitedEncoder {
        fn close_channel(&self, _: &str) {}

        fn take_handle(&mut self) -> Option<JoinHandle<anyhow::Result<()>>> {
            self.0.take()
        }

        fn finish_encoder(
            &self,
            _: &str,
            _: &SharedHealthSender,
            _: Duration,
        ) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn late_stop_gives_up_on_an_encoder_thread_still_running_at_its_deadline() {
        let wait = EncoderFinishWait::default();
        wait.wait_until(std::time::Instant::now() + Duration::from_millis(300));
        let (release, released) = std::sync::mpsc::channel::<()>();
        let hung = std::thread::spawn(move || {
            released.recv().ok();
            Ok(())
        });

        let started = std::time::Instant::now();
        let error = finish_segmented_encoder_impl(
            &mut ExitedEncoder(Some(hung)),
            "test encoder",
            "Failed to finish test encoder",
            &SharedHealthSender::new(),
            Some(&wait),
        )
        .expect_err("an encoder thread still running at the deadline must fail the finish");

        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(
            error
                .chain()
                .any(|cause| cause.is::<super::super::core::BlockingThreadStillRunning>()),
            "{error:#}"
        );
        release.send(()).unwrap();
    }

    #[test]
    fn late_stop_still_ends_promptly_when_the_encoder_thread_died() {
        let wait = EncoderFinishWait::default();
        wait.wait_until(std::time::Instant::now() + Duration::from_secs(600));
        let failed = std::thread::spawn(|| Err(anyhow::anyhow!("encoder failed")));
        let panicked = std::thread::spawn(|| -> anyhow::Result<()> { panic!("encoder panicked") });
        for (thread, expected) in [(failed, "encoder failed"), (panicked, "panicked")] {
            let started = std::time::Instant::now();
            let error = finish_segmented_encoder_impl(
                &mut ExitedEncoder(Some(thread)),
                "test encoder",
                "Failed to finish test encoder",
                &SharedHealthSender::new(),
                Some(&wait),
            )
            .expect_err("an encoder thread that died must fail the finish");
            assert!(started.elapsed() < Duration::from_secs(2));
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
    }

    async fn record_solid_frames(
        encoder_device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        frame_device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        texture_size: Option<(u32, u32)>,
    ) -> usize {
        record_solid_frames_every(
            encoder_device,
            frame_device,
            texture_size,
            33,
            false,
            FrameOverlays::default(),
        )
        .await
    }

    async fn record_solid_frames_every(
        encoder_device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        frame_device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        texture_size: Option<(u32, u32)>,
        every_ms: u64,
        smooth: bool,
        overlays: FrameOverlays,
    ) -> usize {
        record_frames_from(
            encoder_device,
            &[(frame_device, 128)],
            texture_size,
            every_ms,
            smooth,
            overlays,
            async {},
        )
        .await
        .written
    }

    struct Recorded {
        written: usize,
        expected: usize,
        last_frame: std::ops::RangeInclusive<u8>,
        started_on_direct_nvenc: bool,
        encoder_replaced: bool,
        totals: super::ScreenFrameTotals,
    }

    async fn record_frames_from(
        encoder_device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        parts: &[(&windows::Win32::Graphics::Direct3D11::ID3D11Device, u8)],
        texture_size: Option<(u32, u32)>,
        every_ms: u64,
        smooth: bool,
        overlays: FrameOverlays,
        before_stop: impl std::future::Future<Output = ()>,
    ) -> Recorded {
        use super::{WindowsFragmentedM4SMuxer, WindowsFragmentedM4SMuxerConfig};
        use crate::{Muxer, TaskPool, VideoMuxer, screen_capture};
        use frameever_media_info::{RawVideoFormat, VideoInfo};
        use std::{
            io::Write,
            sync::{Arc, atomic::AtomicBool},
            time::Instant,
        };

        let (width, height) = (640, 360);
        let dir = tempfile::tempdir().unwrap();
        let segments = dir.path().join("display");
        let mut tasks = TaskPool::default();
        let accounting = Arc::new(ScreenFrameAccounting::default());
        let mut muxer = <WindowsFragmentedM4SMuxer as Muxer>::setup(
            WindowsFragmentedM4SMuxerConfig {
                frame_accounting: Some(accounting.clone()),
                zero_copy_device: Some(encoder_device.clone()),
                smooth,
                overlays,
                ..Default::default()
            },
            segments.clone(),
            Some(VideoInfo::from_raw(RawVideoFormat::Bgra, width, height, 30)),
            None,
            Arc::new(AtomicBool::new(false)),
            &mut tasks,
        )
        .await
        .unwrap();

        let started_on_direct_nvenc = muxer
            .state
            .as_ref()
            .is_some_and(|state| state.encoder.lock().unwrap().is_native_nvenc());
        let start = Instant::now();
        for index in 0..40 {
            let (frame_device, level) = parts[index * parts.len() / 40];
            muxer
                .send_video_frame(
                    screen_capture::VideoFrame {
                        frame: screen_capture::ScreenFrame::solid_bgra_in_texture(
                            frame_device,
                            width,
                            height,
                            texture_size.unwrap_or((width, height)),
                            level,
                        ),
                        timestamp: frameever_timestamp::Timestamp::Instant(Instant::now()),
                    },
                    start.elapsed(),
                )
                .unwrap();
            tokio::time::sleep(Duration::from_millis(every_ms)).await;
        }
        before_stop.await;
        muxer.stop();
        tasks.join().await.unwrap();
        let expected = (start.elapsed().as_secs_f64() * 30.0).round() as usize;
        muxer.finish(start.elapsed()).unwrap().unwrap();

        let joined = dir.path().join("joined.mp4");
        let mut file = std::fs::File::create(&joined).unwrap();
        file.write_all(&std::fs::read(segments.join("init.mp4")).unwrap())
            .unwrap();
        let mut parts: Vec<_> = std::fs::read_dir(&segments)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        parts.sort();
        for part in parts {
            file.write_all(&std::fs::read(part).unwrap()).unwrap();
        }
        drop(file);
        let mut input = ffmpeg::format::input(&joined).unwrap();
        let index = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .index();
        let mut decoder =
            ffmpeg::codec::Context::from_parameters(input.stream(index).unwrap().parameters())
                .unwrap()
                .decoder()
                .video()
                .unwrap();
        let mut decoded = ffmpeg::frame::Video::empty();
        let mut written = 0;
        let mut last_frame = 0..=0;
        let luma_range = |frame: &ffmpeg::frame::Video| {
            let rows = (0..frame.height() as usize).flat_map(|row| {
                let start = row * frame.stride(0);
                &frame.data(0)[start..start + frame.width() as usize]
            });
            rows.clone().copied().min().unwrap()..=rows.copied().max().unwrap()
        };
        for (stream, packet) in input.packets() {
            if stream.index() == index {
                written += 1;
                decoder.send_packet(&packet).unwrap();
                while decoder.receive_frame(&mut decoded).is_ok() {
                    last_frame = luma_range(&decoded);
                }
            }
        }
        decoder.send_eof().unwrap();
        while decoder.receive_frame(&mut decoded).is_ok() {
            last_frame = luma_range(&decoded);
        }
        Recorded {
            written,
            expected,
            last_frame,
            started_on_direct_nvenc,
            encoder_replaced: muxer
                .video_encoder_replaced()
                .is_some_and(|replaced| replaced.load(std::sync::atomic::Ordering::Acquire)),
            totals: accounting.totals(),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_smooth_engine_shows_new_frames_after_the_capture_device_is_rebuilt() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();
        let rebuilt = crate::capture_pipeline::create_d3d_device().unwrap();

        let recorded = record_frames_from(
            &device,
            &[(&device, 0), (&rebuilt, 255)],
            None,
            33,
            true,
            FrameOverlays::default(),
            async {},
        )
        .await;

        assert!(
            *recorded.last_frame.start() > 225,
            "the recording ends on luma {:?}, not on the white frames of the new device",
            recorded.last_frame
        );
        assert!(
            recorded.written.abs_diff(recorded.expected) <= 8,
            "{} frames written for {} at 30 fps",
            recorded.written,
            recorded.expected
        );
        assert_eq!(
            recorded.encoder_replaced, recorded.started_on_direct_nvenc,
            "the user is told"
        );
        let totals = recorded.totals;
        assert_eq!(
            totals.handed_to_encoder,
            totals.written + totals.lost_in_encoder,
            "{totals:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn overlays_do_not_leave_old_pixels_behind_after_the_encoder_is_replaced() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();
        let rebuilt = crate::capture_pipeline::create_d3d_device().unwrap();
        let display = crate::live_input_display::LiveInputDisplay::new(
            crate::live_input_display::InstantInputDisplay {
                shown: true,
                ..Default::default()
            },
        );
        display.set_visible(true);

        let recorded = record_frames_from(
            &device,
            &[(&device, 0), (&rebuilt, 60), (&rebuilt, 255)],
            None,
            33,
            true,
            FrameOverlays {
                click_highlight: None,
                input_display: Some(display.clone()),
            },
            async {
                display.set_visible(false);
                tokio::time::sleep(Duration::from_millis(300)).await;
            },
        )
        .await;

        assert!(
            *recorded.last_frame.start() > 225,
            "a hidden input display left luma {:?} on a white frame",
            recorded.last_frame
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn studio_frames_reach_the_file_whether_or_not_they_share_the_encoder_device() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();
        let other_device = crate::capture_pipeline::create_d3d_device().unwrap();

        let same = record_solid_frames(&device, &device, None).await;
        assert!(
            (36..=44).contains(&same),
            "zero-copy wrote {same} of 40 frames"
        );

        let moved = record_solid_frames(&device, &other_device, None).await;
        assert!(
            (36..=44).contains(&moved),
            "after a device change {moved} of 40 frames were written"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_smooth_engine_writes_a_steady_thirty_frames_a_second_from_a_source_sending_ten() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();
        let written =
            record_solid_frames_every(&device, &device, None, 100, true, FrameOverlays::default())
                .await;
        assert!(
            (115..=135).contains(&written),
            "the fixed clock wrote {written} frames for 40 sent over four seconds"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_smooth_engine_keeps_its_pace_with_the_input_display_drawn_on_the_gpu() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();
        let display = crate::live_input_display::LiveInputDisplay::new(
            crate::live_input_display::InstantInputDisplay {
                shown: true,
                ..Default::default()
            },
        );
        display.set_visible(true);
        let started = std::time::Instant::now();
        let written = record_solid_frames_every(
            &device,
            &device,
            None,
            33,
            true,
            FrameOverlays {
                click_highlight: None,
                input_display: Some(display),
            },
        )
        .await;
        assert!(
            started.elapsed() < Duration::from_secs(5) && (40..=75).contains(&written),
            "with the input display {written} frames in {:?}",
            started.elapsed()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn studio_frames_the_gpu_cannot_convert_reach_the_file_through_the_readback_path() {
        ffmpeg::init().unwrap();
        let device = crate::capture_pipeline::create_d3d_device().unwrap();

        let written = record_solid_frames(&device, &device, Some((320, 180))).await;

        assert!(
            (36..=44).contains(&written),
            "with a capture texture smaller than the frame {written} of 40 frames were written"
        );
    }

    #[test]
    fn instant_fragment_frames_reuse_reference_counted_pixels() {
        let mut original = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::BGRA, 16, 12);
        original.set_pts(Some(91));
        original.data_mut(0)[0] = 63;
        let retained = reference_video_frame(&original);
        let replay = reference_video_frame(&retained);

        assert_eq!(retained.data(0).as_ptr(), original.data(0).as_ptr());
        assert_eq!(replay.data(0).as_ptr(), original.data(0).as_ptr());
        assert_eq!(replay.pts(), Some(91));
        let buffer = unsafe { (*original.as_ptr()).buf[0] };
        assert_eq!(unsafe { ffmpeg::ffi::av_buffer_get_ref_count(buffer) }, 3);

        drop(original);
        drop(retained);

        assert_eq!(replay.data(0)[0], 63);
    }
}
