use super::fragment_metadata::read_fragment_metadata;
use ffmpeg::{format, frame};
use frameever_media_info::VideoInfo;
use serde::Serialize;
use std::{
    ffi::CString,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::base::PacketSink;
use crate::video::h264::{
    DEFAULT_KEYFRAME_INTERVAL_SECS, H264Encoder, H264EncoderBuilder, H264EncoderError, H264Preset,
    QueueFrameError as EncodeError, VideoEncoderChoice,
};

const HARDWARE_FAILURES_BEFORE_FALLBACK: u32 = 3;

const HARDWARE_FAILURES_IN_WINDOW_BEFORE_FALLBACK: u32 = 8;

const RUNTIME_SOFTWARE_FALLBACK: bool = cfg!(any(windows, target_os = "macos"));

#[derive(Debug, Default, Clone, Copy)]
struct CodecFailureHistory {
    consecutive: u32,
    recent: u64,
}

impl CodecFailureHistory {
    fn record(&mut self, failed: bool) {
        self.recent = (self.recent << 1) | u64::from(failed);
        self.consecutive = if failed {
            self.consecutive.saturating_add(1)
        } else {
            0
        };
    }

    fn recent_failures(&self) -> u32 {
        self.recent.count_ones()
    }

    fn warrants_fallback(&self) -> bool {
        self.consecutive >= HARDWARE_FAILURES_BEFORE_FALLBACK
            || self.recent_failures() >= HARDWARE_FAILURES_IN_WINDOW_BEFORE_FALLBACK
    }
}

#[derive(Clone, Debug, Default)]
pub struct StorageCall(Arc<AtomicBool>);

impl StorageCall {
    pub fn in_progress(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, in_progress: bool) {
        self.0.store(in_progress, Ordering::Relaxed);
    }

    fn around<R>(call: Option<&Self>, storage_call: impl FnOnce() -> R) -> R {
        let Some(call) = call else {
            return storage_call();
        };
        call.set(true);
        let returned = storage_call();
        call.set(false);
        returned
    }
}

struct SinkProbe<'a, S: ?Sized> {
    inner: &'a mut S,
    storage_call: Option<&'a StorageCall>,
    failed: bool,
    written: u64,
}

impl<'a, S: PacketSink + ?Sized> SinkProbe<'a, S> {
    fn new(inner: &'a mut S, storage_call: Option<&'a StorageCall>) -> Self {
        Self {
            inner,
            storage_call,
            failed: false,
            written: 0,
        }
    }
}

impl<S: PacketSink + ?Sized> PacketSink for SinkProbe<'_, S> {
    fn stream_time_base(&self, stream_index: usize) -> ffmpeg::Rational {
        self.inner.stream_time_base(stream_index)
    }

    fn write_packet(&mut self, packet: ffmpeg::Packet) -> Result<(), ffmpeg::Error> {
        let result = StorageCall::around(self.storage_call, || self.inner.write_packet(packet));
        self.failed |= result.is_err();
        self.written += u64::from(result.is_ok());
        result
    }
}

#[derive(Debug, Clone)]
pub struct EncoderFallback {
    pub failed_encoder: String,
    pub error: ffmpeg::Error,
    pub replacement: String,
}

#[derive(Debug, Clone)]
pub struct EncoderFlushFailure {
    pub encoder: String,
    pub error: ffmpeg::Error,
}

const INIT_SEGMENT_NAME: &str = "init.mp4";

#[derive(Debug, Clone)]
pub struct DiskSpaceWarning {
    pub available_mb: u64,
    pub threshold_mb: u64,
    pub path: String,
    pub is_critical: bool,
}

pub type DiskSpaceCallback = Arc<dyn Fn(DiskSpaceWarning) + Send + Sync>;

fn atomic_write_json<T: Serialize>(path: &Path, data: &T) -> std::io::Result<()> {
    atomic_write_json_unless(path, data, || false)
}

fn atomic_write_json_unless<T: Serialize>(
    path: &Path,
    data: &T,
    cancelled: impl Fn() -> bool,
) -> std::io::Result<()> {
    let temp_path = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let mut file = std::fs::File::create(&temp_path)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;

    if cancelled() {
        drop(file);
        if let Err(error) = std::fs::remove_file(&temp_path) {
            tracing::debug!(%error, path = %temp_path.display(), "Could not remove an unpublished manifest");
        }
        return Ok(());
    }

    std::fs::rename(&temp_path, path)?;

    if let Some(parent) = path.parent()
        && let Ok(dir) = std::fs::File::open(parent)
        && let Err(e) = dir.sync_all()
    {
        tracing::warn!(
            "Directory fsync failed after rename for {}: {e}",
            parent.display()
        );
    }

    Ok(())
}

fn sync_file(path: &Path) {
    if let Err(e) = crate::sync_media_file(path) {
        tracing::warn!("File fsync failed for {}: {e}", path.display());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

type SegmentSender = Arc<Mutex<Option<std::sync::mpsc::Sender<SegmentCompletedEvent>>>>;

#[derive(Debug, Clone)]
pub struct SegmentCompletedEvent {
    pub path: PathBuf,
    pub index: u32,
    pub duration: f64,
    pub file_size: u64,
    pub is_init: bool,
    pub media_type: SegmentMediaType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentMediaType {
    Video,
    Audio,
}

pub struct SegmentedVideoEncoder {
    base_path: PathBuf,

    encoder: H264Encoder,
    output: format::context::Output,

    segment_duration: Duration,

    frames_since_segment_scan: u32,
    bookkeeping: Bookkeeping,

    disk_space_callback: Option<DiskSpaceCallback>,
    segment_tx: SegmentSender,

    runtime_fallback: bool,
    codec_failures: CodecFailureHistory,
    pending_fallback: Option<EncoderFallback>,
    unrecovered_codec_failure: Option<(String, ffmpeg::Error)>,
    flush_failure: Option<EncoderFlushFailure>,
    packets_written: Arc<AtomicU64>,
    storage_call: Option<StorageCall>,
}

struct SegmentLedger {
    base_path: PathBuf,
    current_index: u32,
    completed_segments: Vec<VideoSegmentInfo>,
    codec_info: CodecInfo,
    segment_tx: SegmentSender,
    init_notified: bool,
    cancelled: Arc<AtomicBool>,
}

enum Bookkeeping {
    Inline(SegmentLedger),
    Background(BackgroundBookkeeping),
}

impl Bookkeeping {
    fn frame_queued(&mut self, scan: bool) {
        match self {
            Self::Inline(ledger) => {
                ledger.try_notify_init_segment();
                if scan {
                    ledger.flush_pending_segments();
                }
            }
            Self::Background(background) => background.request(scan),
        }
    }

    fn try_notify_init_segment(&mut self) {
        match self {
            Self::Inline(ledger) => ledger.try_notify_init_segment(),
            Self::Background(background) => background.request(false),
        }
    }

    fn read<R>(&self, f: impl FnOnce(&SegmentLedger) -> R) -> R {
        match self {
            Self::Inline(ledger) => f(ledger),
            Self::Background(background) => f(lock(&background.shared.ledger)
                .as_ref()
                .expect("segment ledger is only taken when bookkeeping stops")),
        }
    }

    fn move_to_background(&mut self) -> std::io::Result<()> {
        let Self::Inline(ledger) = self else {
            return Ok(());
        };
        let shared = Arc::new(BookkeepingShared {
            ledger: Mutex::new(None),
            requests: Mutex::new(BookkeepingRequests::default()),
            changed: Condvar::new(),
            init_notified: AtomicBool::new(ledger.init_notified),
            cancelled: ledger.cancelled.clone(),
        });
        let thread = std::thread::Builder::new()
            .name("segment-bookkeeping".to_string())
            .spawn({
                let shared = shared.clone();
                move || run_bookkeeping(&shared)
            })?;
        let Self::Inline(ledger) = std::mem::replace(
            self,
            Self::Background(BackgroundBookkeeping {
                shared: shared.clone(),
                thread: Some(thread),
            }),
        ) else {
            unreachable!("checked above");
        };
        *lock(&shared.ledger) = Some(ledger);
        Ok(())
    }

    fn reclaim_within(&mut self, limit: Duration) -> Option<&mut SegmentLedger> {
        if let Self::Background(background) = self {
            *self = Self::Inline(background.stop_within(limit)?);
        }
        match self {
            Self::Inline(ledger) => Some(ledger),
            Self::Background(_) => unreachable!("bookkeeping reclaimed above"),
        }
    }
}

#[derive(Default)]
struct BookkeepingRequests {
    pending: bool,
    scan: bool,
    busy: bool,
    stop: bool,
    exited: bool,
}

struct BookkeepingShared {
    ledger: Mutex<Option<SegmentLedger>>,
    requests: Mutex<BookkeepingRequests>,
    changed: Condvar,
    init_notified: AtomicBool,
    cancelled: Arc<AtomicBool>,
}

struct BackgroundBookkeeping {
    shared: Arc<BookkeepingShared>,
    thread: Option<JoinHandle<()>>,
}

impl BackgroundBookkeeping {
    fn request(&self, scan: bool) {
        if !scan && self.shared.init_notified.load(Ordering::Acquire) {
            return;
        }
        let mut requests = lock(&self.shared.requests);
        requests.pending = true;
        requests.scan |= scan;
        drop(requests);
        self.shared.changed.notify_one();
    }

    fn stop_within(&mut self, limit: Duration) -> Option<SegmentLedger> {
        if let Some(thread) = self.thread.take() {
            let deadline = std::time::Instant::now().checked_add(limit);
            let mut requests = lock(&self.shared.requests);
            requests.stop = true;
            self.shared.changed.notify_all();
            while !requests.exited {
                requests = match deadline {
                    None => self
                        .shared
                        .changed
                        .wait(requests)
                        .unwrap_or_else(|poisoned| poisoned.into_inner()),
                    Some(deadline) => {
                        let remaining =
                            deadline.saturating_duration_since(std::time::Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        self.shared
                            .changed
                            .wait_timeout(requests, remaining)
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .0
                    }
                };
            }
            if !requests.exited {
                drop(requests);
                self.shared.cancelled.store(true, Ordering::Release);
                tracing::warn!(
                    limit_ms = limit.as_millis() as u64,
                    "Segment bookkeeping did not finish in time; leaving the segments for recovery"
                );
                return None;
            }
            drop(requests);
            if thread.join().is_err() {
                tracing::error!("Segment bookkeeping thread panicked");
            }
        }
        lock(&self.shared.ledger).take()
    }
}

struct BookkeepingExit<'a>(&'a BookkeepingShared);

impl Drop for BookkeepingExit<'_> {
    fn drop(&mut self) {
        lock(&self.0.requests).exited = true;
        self.0.changed.notify_all();
    }
}

impl Drop for BackgroundBookkeeping {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.shared.cancelled.store(true, Ordering::Release);
        let busy = {
            let mut requests = lock(&self.shared.requests);
            requests.stop = true;
            requests.busy
        };
        self.shared.changed.notify_all();
        if !busy && thread.join().is_err() {
            tracing::error!("Segment bookkeeping thread panicked");
        }
    }
}

fn run_bookkeeping(shared: &BookkeepingShared) {
    let _exit = BookkeepingExit(shared);
    loop {
        let scan = {
            let mut requests = lock(&shared.requests);
            requests.busy = false;
            loop {
                if requests.stop {
                    return;
                }
                if std::mem::take(&mut requests.pending) {
                    requests.busy = true;
                    break std::mem::take(&mut requests.scan);
                }
                requests = shared
                    .changed
                    .wait(requests)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let mut ledger = lock(&shared.ledger);
        let Some(ledger) = ledger.as_mut().filter(|ledger| !ledger.is_cancelled()) else {
            return;
        };
        ledger.try_notify_init_segment();
        if ledger.init_notified {
            shared.init_notified.store(true, Ordering::Release);
        }
        if scan {
            ledger.flush_pending_segments();
        }
    }
}

#[derive(Debug, Clone)]
pub struct VideoSegmentInfo {
    pub path: PathBuf,
    pub index: u32,
    pub duration: Duration,
    pub file_size: Option<u64>,
}

#[derive(Serialize)]
struct SegmentEntry {
    path: String,
    index: u32,
    duration: f64,
    is_complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_size: Option<u64>,
}

#[derive(Serialize, Clone)]
struct CodecInfo {
    width: u32,
    height: u32,
    frame_rate_num: i32,
    frame_rate_den: i32,
    time_base_num: i32,
    time_base_den: i32,
    pixel_format: String,
}

const MANIFEST_VERSION: u32 = 5;

#[derive(Serialize)]
struct Manifest {
    version: u32,
    #[serde(rename = "type")]
    manifest_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    init_segment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    codec_info: Option<CodecInfo>,
    segments: Vec<SegmentEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_duration: Option<f64>,
    is_complete: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    encoder_tail_lost: bool,
}

#[derive(thiserror::Error, Debug)]
pub enum InitError {
    #[error("FFmpeg: {0}")]
    FFmpeg(#[from] ffmpeg::Error),
    #[error("Encoder: {0}")]
    Encoder(#[from] H264EncoderError),
    #[error("IO: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(thiserror::Error, Debug)]
pub enum QueueFrameError {
    #[error("FFmpeg: {0}")]
    FFmpeg(#[from] ffmpeg::Error),
    #[error("Init: {0}")]
    Init(#[from] InitError),
    #[error(transparent)]
    Encode(#[from] crate::video::h264::QueueFrameError),
    #[error("Init segment validation failed: {0}")]
    InitSegmentInvalid(String),
}

#[derive(thiserror::Error, Debug)]
pub enum FinishError {
    #[error("FFmpeg: {0}")]
    FFmpeg(#[from] ffmpeg::Error),
    #[error("IO: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "The {encoder} video encoder stopped working ({error}); the segments recorded before it stopped are kept"
    )]
    EncoderStopped {
        encoder: String,
        error: ffmpeg::Error,
    },
    #[error(
        "Segment bookkeeping did not finish in time; the segments are left on disk for recovery"
    )]
    BookkeepingStalled,
}

pub struct SegmentedVideoEncoderConfig {
    pub segment_duration: Duration,
    pub preset: H264Preset,
    pub bpp: f32,
    pub video_bitrate: Option<u32>,
    pub output_size: Option<(u32, u32)>,
    /// On macOS, try to open the encoder for zero-copy VideoToolbox input
    /// (IOSurface-backed NV12 CVPixelBuffers queued via
    /// [`SegmentedVideoEncoder::queue_hw_pixel_buffer`]) before falling back
    /// to the software-frame path. Ignored on other platforms.
    pub prefer_videotoolbox_hw_input: bool,
    #[cfg(windows)]
    pub d3d11_hw_input: Option<windows::Win32::Graphics::Direct3D11::ID3D11Device>,
    pub native_nvenc: bool,
    pub video_encoder: VideoEncoderChoice,
}

impl Default for SegmentedVideoEncoderConfig {
    fn default() -> Self {
        Self {
            segment_duration: Duration::from_secs(DEFAULT_KEYFRAME_INTERVAL_SECS as u64),
            preset: H264Preset::Ultrafast,
            bpp: H264EncoderBuilder::QUALITY_BPP,
            video_bitrate: None,
            output_size: None,
            prefer_videotoolbox_hw_input: false,
            #[cfg(windows)]
            d3d11_hw_input: None,
            native_nvenc: false,
            video_encoder: VideoEncoderChoice::Automatic,
        }
    }
}

impl SegmentedVideoEncoder {
    pub fn init(
        base_path: PathBuf,
        video_config: VideoInfo,
        config: SegmentedVideoEncoderConfig,
    ) -> Result<Self, InitError> {
        Self::init_with_timed_fragments(base_path, video_config, config, false)
    }

    pub fn init_with_timed_fragments(
        base_path: PathBuf,
        video_config: VideoInfo,
        config: SegmentedVideoEncoderConfig,
        timed_fragments: bool,
    ) -> Result<Self, InitError> {
        Self::init_with_options(base_path, video_config, config, timed_fragments, None)
    }

    fn init_with_options(
        base_path: PathBuf,
        video_config: VideoInfo,
        config: SegmentedVideoEncoderConfig,
        timed_fragments: bool,
        encoder_priority: Option<&'static [&'static str]>,
    ) -> Result<Self, InitError> {
        std::fs::create_dir_all(&base_path)?;

        let manifest_path = base_path.join("dash_manifest.mpd");

        #[cfg(target_os = "windows")]
        let manifest_path_str = manifest_path.to_string_lossy().replace('\\', "/");
        #[cfg(not(target_os = "windows"))]
        let manifest_path_str = manifest_path.to_string_lossy().to_string();

        let mut output = super::dash_output::create(&manifest_path_str)?;

        let init_seg_str = INIT_SEGMENT_NAME;
        let media_seg_str = "segment_$Number%03d$.m4s";

        unsafe {
            let opts = output.as_mut_ptr();

            let set_opt = |key: &str, value: &str| {
                let k = CString::new(key).unwrap();
                let v = CString::new(value).unwrap();
                ffmpeg::ffi::av_opt_set((*opts).priv_data, k.as_ptr(), v.as_ptr(), 0);
            };

            set_opt("init_seg_name", init_seg_str);
            set_opt("media_seg_name", media_seg_str);
            set_opt(
                "seg_duration",
                &config.segment_duration.as_secs_f64().to_string(),
            );
            set_opt("use_timeline", "1");
            set_opt("use_template", "1");
            set_opt("single_file", "0");
            set_opt("hls_playlist", "1");
            if timed_fragments {
                set_opt("frag_type", "duration");
                set_opt("frag_duration", "2");
                set_opt("streaming", "1");
            }
        }

        let mut builder = H264EncoderBuilder::new(video_config)
            .with_preset(config.preset)
            .with_bpp(config.bpp)
            .with_video_bitrate(config.video_bitrate)
            .with_video_encoder(config.video_encoder)
            .with_native_nvenc(config.native_nvenc);
        if let Some(priority) = encoder_priority {
            builder = builder.with_encoder_priority_override(priority);
        }

        if let Some((width, height)) = config.output_size {
            builder = builder.with_output_size(width, height)?;
        }

        #[cfg(target_os = "macos")]
        let hw_attempt = if config.prefer_videotoolbox_hw_input {
            match builder.clone().build_videotoolbox_hw_input(&mut output) {
                Ok(encoder) => Some(encoder),
                Err(error) => {
                    tracing::info!(
                        %error,
                        "VideoToolbox zero-copy input unavailable, using software frame path"
                    );
                    None
                }
            }
        } else {
            None
        };
        #[cfg(windows)]
        let hw_attempt = match &config.d3d11_hw_input {
            Some(device) => match builder.clone().build_d3d11_hw_input(&mut output, device) {
                Ok(encoder) => Some(encoder),
                Err(error) => {
                    tracing::info!(
                        %error,
                        "D3D11 zero-copy input unavailable, using software frame path"
                    );
                    None
                }
            },
            None => None,
        };
        #[cfg(not(any(target_os = "macos", windows)))]
        let hw_attempt: Option<H264Encoder> = None;

        let encoder = match hw_attempt {
            Some(encoder) => encoder,
            None => builder.build(&mut output)?,
        };

        output.write_header()?;

        let init_path = base_path.join(INIT_SEGMENT_NAME);
        let manifest_exists = manifest_path.exists();
        let init_exists = init_path.exists();
        tracing::debug!(
            manifest_path = %manifest_path.display(),
            manifest_exists = manifest_exists,
            init_path = %init_path.display(),
            init_exists = init_exists,
            "FFmpeg DASH muxer state after write_header()"
        );

        let codec_info = CodecInfo {
            width: video_config.width,
            height: video_config.height,
            frame_rate_num: video_config.frame_rate.0,
            frame_rate_den: video_config.frame_rate.1,
            time_base_num: video_config.time_base.0,
            time_base_den: video_config.time_base.1,
            pixel_format: format!("{:?}", video_config.pixel_format),
        };

        tracing::info!(
            path = %base_path.display(),
            segment_duration_secs = config.segment_duration.as_secs(),
            width = codec_info.width,
            height = codec_info.height,
            "Initialized segmented video encoder with FFmpeg DASH muxer (init.mp4 + m4s segments)"
        );

        let segment_tx = SegmentSender::default();
        let ledger = SegmentLedger {
            base_path: base_path.clone(),
            current_index: 1,
            completed_segments: Vec::new(),
            codec_info,
            segment_tx: segment_tx.clone(),
            init_notified: false,
            cancelled: Arc::default(),
        };
        ledger.write_in_progress_manifest();

        Ok(Self {
            base_path,
            encoder,
            output,
            segment_duration: config.segment_duration,
            frames_since_segment_scan: 0,
            bookkeeping: Bookkeeping::Inline(ledger),
            disk_space_callback: None,
            segment_tx,
            runtime_fallback: RUNTIME_SOFTWARE_FALLBACK,
            codec_failures: CodecFailureHistory::default(),
            pending_fallback: None,
            unrecovered_codec_failure: None,
            flush_failure: None,
            packets_written: Arc::new(AtomicU64::new(0)),
            storage_call: None,
        })
    }

    pub fn set_disk_space_callback(&mut self, callback: DiskSpaceCallback) {
        self.disk_space_callback = Some(callback);
    }

    pub fn set_segment_callback(&mut self, tx: std::sync::mpsc::Sender<SegmentCompletedEvent>) {
        *lock(&self.segment_tx) = Some(tx);
        self.bookkeeping.try_notify_init_segment();
    }

    pub fn offload_segment_bookkeeping(&mut self) -> std::io::Result<()> {
        self.bookkeeping.move_to_background()
    }

    pub fn watch_storage_calls(&mut self) -> StorageCall {
        self.storage_call
            .get_or_insert_with(StorageCall::default)
            .clone()
    }

    /// Whether frames should be queued as CVPixelBuffers via
    /// [`Self::queue_hw_pixel_buffer`] instead of software frames.
    #[cfg(target_os = "macos")]
    pub fn is_videotoolbox_hw_input(&self) -> bool {
        self.encoder.is_videotoolbox_hw_input()
    }

    /// Queues an IOSurface-backed NV12 `CVPixelBufferRef` without copying its
    /// planes. Only valid when [`Self::is_videotoolbox_hw_input`] is true.
    ///
    /// # Safety
    /// `pixel_buffer` must be a valid `CVPixelBufferRef` matching the
    /// encoder's dimensions with a biplanar 4:2:0 pixel format.
    #[cfg(target_os = "macos")]
    pub unsafe fn queue_hw_pixel_buffer(
        &mut self,
        pixel_buffer: *mut std::ffi::c_void,
        timestamp: Duration,
    ) -> Result<(), QueueFrameError> {
        let frame = unsafe { self.encoder.wrap_videotoolbox_pixel_buffer(pixel_buffer) }
            .map_err(InitError::Encoder)?;
        self.queue_frame(frame, timestamp)
    }

    #[cfg(windows)]
    pub fn is_d3d11_hw_input(&self) -> bool {
        self.encoder.is_d3d11_hw_input()
    }

    #[cfg(windows)]
    pub fn leave_d3d11_input(&mut self) -> Result<(), crate::h264::H264EncoderError> {
        if !self.encoder.is_d3d11_hw_input() {
            return Ok(());
        }
        let failed_encoder = self.encoder.codec_name();
        self.encoder.replace_with_software()?;
        let replacement = self.encoder.codec_name();
        tracing::warn!(
            failed_encoder = %failed_encoder,
            replacement = %replacement,
            "Zero-copy D3D11 input stopped working; recording continues on the software video encoder"
        );
        self.pending_fallback = Some(EncoderFallback {
            failed_encoder,
            error: ffmpeg::Error::External,
            replacement,
        });
        Ok(())
    }

    #[cfg(windows)]
    pub fn d3d11_frame(
        &self,
        texture: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> Result<frame::Video, crate::d3d11_hw::D3D11HwError> {
        self.encoder.d3d11_frame(texture, width, height)
    }

    pub fn queue_frame(
        &mut self,
        frame: frame::Video,
        timestamp: Duration,
    ) -> Result<(), QueueFrameError> {
        // Encode with the frame's real capture-derived timestamp. The encoder
        // anchors pts at the first frame, so capture gaps (static content,
        // stream restarts, dropped frames) stay in the timeline instead of
        // compressing it and drifting video ahead of audio.
        let mut sink = SinkProbe::new(&mut self.output, self.storage_call.as_ref());
        let result = self.encoder.queue_frame_to(frame, timestamp, &mut sink);
        let sink_failed = sink.failed;
        self.packets_written
            .fetch_add(sink.written, Ordering::Relaxed);
        match result {
            Ok(()) => self.codec_failures.record(false),
            Err(EncodeError::Encode(error)) if !sink_failed => {
                if !self.recover_from_codec_failure(error) {
                    return Err(EncodeError::Encode(error).into());
                }
            }
            Err(error) => return Err(error.into()),
        }

        self.frames_since_segment_scan += 1;
        let scan = self.frames_since_segment_scan >= 10;
        if scan {
            self.frames_since_segment_scan = 0;
        }
        let inline = matches!(self.bookkeeping, Bookkeeping::Inline(_));
        StorageCall::around(self.storage_call.as_ref().filter(|_| inline), || {
            self.bookkeeping.frame_queued(scan)
        });

        Ok(())
    }

    #[cfg(windows)]
    pub fn is_native_nvenc(&self) -> bool {
        self.encoder.is_native_nvenc()
    }

    #[cfg(windows)]
    pub fn queue_texture(
        &mut self,
        picture: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        timestamp: Duration,
    ) -> Result<crate::video::nvenc::Queued, QueueFrameError> {
        let mut sink = SinkProbe::new(&mut self.output, self.storage_call.as_ref());
        let result = self.encoder.queue_texture_to(picture, timestamp, &mut sink);
        self.packets_written
            .fetch_add(sink.written, Ordering::Relaxed);
        let sink_failed = sink.failed;
        let queued = match result {
            Ok(queued) => {
                self.codec_failures.record(false);
                queued
            }
            Err(EncodeError::Encode(error)) if !sink_failed => {
                if !self.recover_from_codec_failure(error) {
                    return Err(EncodeError::Encode(error).into());
                }
                crate::video::nvenc::Queued::Dropped
            }
            Err(error) => return Err(error.into()),
        };
        self.frames_since_segment_scan += 1;
        let scan = self.frames_since_segment_scan >= 10;
        if scan {
            self.frames_since_segment_scan = 0;
        }
        let inline = matches!(self.bookkeeping, Bookkeeping::Inline(_));
        StorageCall::around(self.storage_call.as_ref().filter(|_| inline), || {
            self.bookkeeping.frame_queued(scan)
        });
        Ok(queued)
    }

    fn recover_from_codec_failure(&mut self, error: ffmpeg::Error) -> bool {
        self.codec_failures.record(true);
        if !self.runtime_fallback
            || !self.encoder.is_hardware()
            || !self.codec_failures.warrants_fallback()
        {
            return false;
        }
        let failed_encoder = self.encoder.codec_name();
        if !self.encoder.can_replace_with_software() {
            self.unrecovered_codec_failure
                .get_or_insert((failed_encoder, error));
            return false;
        }

        tracing::warn!(
            encoder = %failed_encoder,
            %error,
            consecutive_failures = self.codec_failures.consecutive,
            recent_failures = self.codec_failures.recent_failures(),
            "Hardware video encoder stopped working mid-recording; switching to the software encoder"
        );
        #[cfg(windows)]
        {
            let mut sink = SinkProbe::new(&mut self.output, self.storage_call.as_ref());
            if let Err(error) = self.encoder.finish_native_nvenc(&mut sink) {
                tracing::warn!(%error, "Could not keep the last frames of the failed encoder");
            }
            self.packets_written
                .fetch_add(sink.written, Ordering::Relaxed);
        }
        match self.encoder.replace_with_software() {
            Ok(()) => {
                let replacement = self.encoder.codec_name();
                tracing::info!(
                    failed_encoder = %failed_encoder,
                    replacement = %replacement,
                    "Recording continues on the software video encoder"
                );
                self.codec_failures = CodecFailureHistory::default();
                self.pending_fallback = Some(EncoderFallback {
                    failed_encoder,
                    error,
                    replacement,
                });
                true
            }
            Err(replace_error) => {
                tracing::error!(
                    encoder = %failed_encoder,
                    %error,
                    %replace_error,
                    "Software video encoder could not replace the failed hardware encoder"
                );
                self.unrecovered_codec_failure = Some((failed_encoder, error));
                false
            }
        }
    }

    pub fn take_encoder_fallback(&mut self) -> Option<EncoderFallback> {
        self.pending_fallback.take()
    }

    pub fn unrecovered_encoder_failure(&self) -> Option<(&str, ffmpeg::Error)> {
        self.unrecovered_codec_failure
            .as_ref()
            .map(|(encoder, error)| (encoder.as_str(), *error))
    }

    pub fn take_flush_failure(&mut self) -> Option<EncoderFlushFailure> {
        self.flush_failure.take()
    }

    pub fn packets_written(&self) -> u64 {
        self.packets_written.load(Ordering::Relaxed)
    }

    pub fn packets_written_counter(&self) -> Arc<AtomicU64> {
        self.packets_written.clone()
    }

    #[cfg(test)]
    pub(crate) fn init_libx264(
        base_path: PathBuf,
        video_config: VideoInfo,
        config: SegmentedVideoEncoderConfig,
    ) -> Result<Self, InitError> {
        Self::init_with_options(base_path, video_config, config, false, Some(&["libx264"]))
    }

    #[cfg(test)]
    fn force_runtime_fallback(&mut self, enabled: bool) {
        self.runtime_fallback = enabled;
    }

    pub fn finish(&mut self) -> Result<(), FinishError> {
        self.finish_within(Duration::MAX)
    }

    pub fn finish_within(&mut self, bookkeeping_limit: Duration) -> Result<(), FinishError> {
        let tolerate_codec_flush_failure = self.runtime_fallback
            && self.encoder.is_hardware()
            && self.unrecovered_codec_failure.is_none();
        let mut sink = SinkProbe::new(&mut self.output, self.storage_call.as_ref());
        let flush_result = self.encoder.flush_to(&mut sink);
        let sink_failed = sink.failed;
        self.packets_written
            .fetch_add(sink.written, Ordering::Relaxed);
        let flush_result = match flush_result {
            Err(error) if tolerate_codec_flush_failure && !sink_failed => {
                let encoder = self.encoder.codec_name();
                tracing::warn!(
                    %encoder,
                    %error,
                    "Hardware video encoder failed while flushing; keeping the frames it already produced"
                );
                self.flush_failure = Some(EncoderFlushFailure { encoder, error });
                Ok(())
            }
            result => result,
        }
        .inspect_err(|error| {
            tracing::warn!(%error, "Video encoder flush failed");
        });
        let trailer_result = self.output.write_trailer().inspect_err(|error| {
            tracing::warn!(%error, "Video trailer publication failed");
        });

        let encoder_tail_lost = self.flush_failure.is_some();
        let Some(ledger) = self.bookkeeping.reclaim_within(bookkeeping_limit) else {
            return Err(FinishError::BookkeepingStalled);
        };
        ledger.try_notify_init_segment();
        ledger.finalize_pending_tmp_files();
        ledger.flush_pending_segments();

        ledger.collect_orphaned_segments();

        if let Err(error) = flush_result.and(trailer_result) {
            ledger.write_in_progress_manifest();
            return Err(match self.unrecovered_codec_failure.clone() {
                Some((encoder, error)) => FinishError::EncoderStopped { encoder, error },
                None => error.into(),
            });
        }
        if let Err(error) = super::dash_output::verify_final_manifest(&ledger.base_path) {
            ledger.write_in_progress_manifest();
            return Err(error.into());
        }
        ledger.finalize_manifest(encoder_tail_lost)?;

        Ok(())
    }

    pub fn finish_with_timestamp(&mut self, _timestamp: Duration) -> Result<(), FinishError> {
        self.finish()
    }
}

impl SegmentLedger {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn notify_segment(&self, event: SegmentCompletedEvent) {
        if let Some(tx) = lock(&self.segment_tx).as_ref()
            && let Err(e) = tx.send(event)
        {
            tracing::warn!("Failed to send segment completed event: {e}");
        }
    }

    fn try_notify_init_segment(&mut self) {
        if self.init_notified {
            return;
        }
        let init_path = self.base_path.join(INIT_SEGMENT_NAME);
        if let Ok(meta) = std::fs::metadata(&init_path)
            && meta.len() > 0
        {
            self.init_notified = true;
            self.notify_segment(SegmentCompletedEvent {
                path: init_path,
                index: 0,
                duration: 0.0,
                file_size: meta.len(),
                is_init: true,
                media_type: SegmentMediaType::Video,
            });
        }
    }

    fn flush_pending_segments(&mut self) {
        let first_index = self.current_index;
        loop {
            let index = self.current_index;
            let segment_path = self.base_path.join(format!("segment_{index:03}.m4s"));
            let metadata = match read_fragment_metadata(&segment_path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        tracing::debug!(index, %error, "Waiting for finalized segment media");
                    }
                    break;
                }
            };
            if self.is_cancelled() {
                return;
            }
            sync_file(&segment_path);
            if self.is_cancelled() {
                return;
            }

            self.completed_segments.push(VideoSegmentInfo {
                path: segment_path.clone(),
                index,
                duration: metadata.duration,
                file_size: Some(metadata.file_size),
            });
            self.notify_segment(SegmentCompletedEvent {
                path: segment_path,
                index,
                duration: metadata.duration.as_secs_f64(),
                file_size: metadata.file_size,
                is_init: false,
                media_type: SegmentMediaType::Video,
            });
            self.current_index += 1;
        }

        if self.current_index != first_index && !self.is_cancelled() {
            self.write_in_progress_manifest();
        }
    }

    fn current_segment_path(&self) -> PathBuf {
        self.base_path
            .join(format!("segment_{:03}.m4s", self.current_index))
    }

    fn write_in_progress_manifest(&self) {
        let mut segments: Vec<SegmentEntry> = self
            .completed_segments
            .iter()
            .map(|s| SegmentEntry {
                path: s
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                index: s.index,
                duration: s.duration.as_secs_f64(),
                is_complete: true,
                file_size: s.file_size,
            })
            .collect();

        segments.push(SegmentEntry {
            path: self
                .current_segment_path()
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            index: self.current_index,
            duration: 0.0,
            is_complete: false,
            file_size: None,
        });

        let manifest = Manifest {
            version: MANIFEST_VERSION,
            manifest_type: "m4s_segments",
            init_segment: Some(INIT_SEGMENT_NAME.to_string()),
            codec_info: Some(self.codec_info.clone()),
            segments,
            total_duration: None,
            is_complete: false,
            encoder_tail_lost: false,
        };

        let manifest_path = self.base_path.join("manifest.json");
        if let Err(e) = atomic_write_json_unless(&manifest_path, &manifest, || self.is_cancelled())
        {
            tracing::warn!(
                "Failed to write in-progress manifest to {}: {e}",
                manifest_path.display()
            );
        }
    }

    fn finalize_pending_tmp_files(&self) {
        let Ok(entries) = std::fs::read_dir(&self.base_path) else {
            return;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.starts_with("segment_")
                && name.ends_with(".m4s.tmp")
                && let Ok(metadata) = read_fragment_metadata(&path)
            {
                let final_name = name.trim_end_matches(".tmp");
                let final_path = self.base_path.join(final_name);
                let file_size = metadata.file_size;

                let rename_result = Self::rename_with_retry(&path, &final_path);

                match rename_result {
                    Ok(()) => {
                        tracing::debug!(
                            "Finalized pending segment: {} ({} bytes)",
                            final_path.display(),
                            file_size
                        );
                        sync_file(&final_path);
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to rename tmp segment {} to {}: {}",
                            path.display(),
                            final_path.display(),
                            e
                        );
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
        const MAX_RETRIES: u32 = 10;
        const RETRY_DELAY_MS: u64 = 50;

        let mut last_error = None;
        for attempt in 0..MAX_RETRIES {
            match std::fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let is_sharing_violation =
                        e.raw_os_error() == Some(32) || e.raw_os_error() == Some(33);

                    if !is_sharing_violation {
                        return Err(e);
                    }

                    if attempt < MAX_RETRIES - 1 {
                        tracing::trace!(
                            "Rename attempt {} failed (file locked), retrying in {}ms",
                            attempt + 1,
                            RETRY_DELAY_MS
                        );
                        std::thread::sleep(std::time::Duration::from_millis(RETRY_DELAY_MS));
                    }
                    last_error = Some(e);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| std::io::Error::other("rename failed after retries")))
    }

    #[cfg(not(target_os = "windows"))]
    fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }

    fn collect_orphaned_segments(&mut self) {
        let completed_indices: std::collections::HashSet<u32> =
            self.completed_segments.iter().map(|s| s.index).collect();

        let Ok(entries) = std::fs::read_dir(&self.base_path) else {
            return;
        };

        let mut orphaned: Vec<(u32, PathBuf)> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.starts_with("segment_")
                && name.ends_with(".m4s")
                && !name.contains(".tmp")
                && let Some(index_str) = name
                    .strip_prefix("segment_")
                    .and_then(|s| s.strip_suffix(".m4s"))
                && let Ok(index) = index_str.parse::<u32>()
                && !completed_indices.contains(&index)
            {
                orphaned.push((index, path));
            }
        }

        orphaned.sort_by_key(|(idx, _)| *idx);

        for (index, segment_path) in orphaned {
            let metadata = match read_fragment_metadata(&segment_path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    tracing::warn!(index, %error, "Cannot finalize invalid segment media");
                    continue;
                }
            };
            sync_file(&segment_path);
            self.completed_segments.push(VideoSegmentInfo {
                path: segment_path.clone(),
                index,
                duration: metadata.duration,
                file_size: Some(metadata.file_size),
            });
            self.notify_segment(SegmentCompletedEvent {
                path: segment_path,
                index,
                duration: metadata.duration.as_secs_f64(),
                file_size: metadata.file_size,
                is_init: false,
                media_type: SegmentMediaType::Video,
            });
        }

        self.completed_segments.sort_by_key(|s| s.index);
    }

    fn finalize_manifest(&self, encoder_tail_lost: bool) -> std::io::Result<()> {
        let total_duration: Duration = self.completed_segments.iter().map(|s| s.duration).sum();

        let manifest = Manifest {
            version: MANIFEST_VERSION,
            manifest_type: "m4s_segments",
            init_segment: Some(INIT_SEGMENT_NAME.to_string()),
            codec_info: Some(self.codec_info.clone()),
            segments: self
                .completed_segments
                .iter()
                .map(|s| SegmentEntry {
                    path: s
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    index: s.index,
                    duration: s.duration.as_secs_f64(),
                    is_complete: true,
                    file_size: s.file_size,
                })
                .collect(),
            total_duration: Some(total_duration.as_secs_f64()),
            is_complete: true,
            encoder_tail_lost,
        };

        let manifest_path = self.base_path.join("manifest.json");
        atomic_write_json(&manifest_path, &manifest)
    }
}

impl SegmentedVideoEncoder {
    pub fn completed_segments(&self) -> Vec<VideoSegmentInfo> {
        self.bookkeeping
            .read(|ledger| ledger.completed_segments.clone())
    }

    pub fn current_encoder(&self) -> Option<&H264Encoder> {
        Some(&self.encoder)
    }

    pub fn current_encoder_mut(&mut self) -> Option<&mut H264Encoder> {
        Some(&mut self.encoder)
    }

    pub fn base_path(&self) -> &Path {
        &self.base_path
    }

    pub fn segment_duration(&self) -> Duration {
        self.segment_duration
    }

    pub fn current_index(&self) -> u32 {
        self.bookkeeping.read(|ledger| ledger.current_index)
    }

    pub fn init_segment_path(&self) -> PathBuf {
        self.base_path.join(INIT_SEGMENT_NAME)
    }

    pub fn validate_init_segment(&self) -> Result<(), String> {
        let init_path = self.init_segment_path();

        if !init_path.exists() {
            return Err(format!(
                "init.mp4 is missing at {}. M4S segments will be unplayable without it.",
                init_path.display()
            ));
        }

        match std::fs::metadata(&init_path) {
            Ok(metadata) => {
                let size = metadata.len();
                if size < 100 {
                    return Err(format!(
                        "init.mp4 at {} is too small ({} bytes). It may be corrupted.",
                        init_path.display(),
                        size
                    ));
                }
                Ok(())
            }
            Err(e) => Err(format!(
                "Cannot read init.mp4 metadata at {}: {}",
                init_path.display(),
                e
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameever_media_info::VideoInfo;
    use std::sync::mpsc;

    fn test_video_info() -> VideoInfo {
        VideoInfo {
            pixel_format: frameever_media_info::Pixel::NV12,
            width: 320,
            height: 240,
            time_base: ffmpeg::Rational(1, 1_000_000),
            frame_rate: ffmpeg::Rational(30, 1),
        }
    }

    fn create_test_frame(width: u32, height: u32) -> ffmpeg::frame::Video {
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, width, height);
        for plane_idx in 0..frame.planes() {
            let data = frame.data_mut(plane_idx);
            for byte in data.iter_mut() {
                *byte = 128;
            }
        }
        frame
    }

    #[test]
    fn video_manifest_and_events_match_muxer_playlist() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();
        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig::default(),
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        encoder.set_segment_callback(tx);
        let mut snapshots = Vec::new();
        for i in 0..200 {
            encoder
                .queue_frame(
                    create_test_frame(320, 240),
                    Duration::from_micros(i * 33_320),
                )
                .unwrap();
            for event in rx.try_iter().filter(|event| !event.is_init) {
                assert_eq!(event.path.extension().unwrap(), "m4s");
                let bytes = std::fs::read(&event.path).unwrap();
                snapshots.push((event, bytes));
            }
        }
        encoder
            .finish_with_timestamp(Duration::from_secs(9))
            .unwrap();
        for event in rx.try_iter().filter(|event| !event.is_init) {
            let bytes = std::fs::read(&event.path).unwrap();
            snapshots.push((event, bytes));
        }

        let playlist = std::fs::read_to_string(base_path.join("media_0.m3u8")).unwrap();
        let durations: Vec<f64> = playlist
            .lines()
            .filter_map(|line| line.strip_prefix("#EXTINF:"))
            .map(|line| line.trim_end_matches(',').parse().unwrap())
            .collect();
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(base_path.join("manifest.json")).unwrap())
                .unwrap();
        let segments = manifest["segments"].as_array().unwrap();
        assert!(durations.len() >= 2);
        assert_eq!(snapshots.len(), durations.len());
        assert_eq!(segments.len(), durations.len());
        for ((event, bytes), (segment, duration)) in
            snapshots.iter().zip(segments.iter().zip(&durations))
        {
            assert_eq!(*bytes, std::fs::read(&event.path).unwrap());
            assert_eq!(event.file_size, bytes.len() as u64);
            assert_eq!(event.index, segment["index"].as_u64().unwrap() as u32);
            assert!((event.duration - duration).abs() <= 1e-6);
            assert!((segment["duration"].as_f64().unwrap() - duration).abs() <= 1e-6);
        }
        assert!(
            (manifest["total_duration"].as_f64().unwrap() - durations.iter().sum::<f64>()).abs()
                <= 1e-5
        );
    }

    #[test]
    fn failed_dash_manifest_publication_retains_video_without_claiming_completion() {
        ffmpeg::init().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let base_path = directory.path().to_path_buf();
        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig::default(),
        )
        .unwrap();
        for i in 0..600 {
            encoder
                .queue_frame(
                    create_test_frame(320, 240),
                    Duration::from_secs_f64(f64::from(i) / 30.0),
                )
                .unwrap();
            if !encoder.completed_segments().is_empty() {
                break;
            }
        }
        let retained_segments: Vec<_> = encoder
            .completed_segments()
            .iter()
            .map(|segment| (segment.path.clone(), std::fs::read(&segment.path).unwrap()))
            .collect();
        assert!(
            !retained_segments.is_empty(),
            "Video encoder did not publish a complete segment within 600 frames"
        );
        let manifest_path = base_path.join("dash_manifest.mpd");
        if manifest_path.exists() {
            std::fs::remove_file(&manifest_path).unwrap();
        }
        std::fs::create_dir(&manifest_path).unwrap();

        assert!(encoder.finish().is_err());

        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(base_path.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["is_complete"], false);
        assert!(!encoder.completed_segments().is_empty());
        assert!(encoder.init_segment_path().is_file());
        for (path, bytes) in retained_segments {
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn segments_are_encoded_at_the_video_bitrate() {
        ffmpeg::init().ok();
        let config = VideoInfo {
            width: 640,
            height: 360,
            frame_rate: ffmpeg::Rational(60, 1),
            ..test_video_info()
        };
        for target in [2_000_000u32, 6_000_000] {
            let temp = tempfile::tempdir().unwrap();
            let mut encoder = SegmentedVideoEncoder::init_libx264(
                temp.path().to_path_buf(),
                config,
                SegmentedVideoEncoderConfig {
                    video_bitrate: Some(target),
                    ..Default::default()
                },
            )
            .unwrap();
            let mut state = 0x9E37_79B9u32;
            for index in 0..180u32 {
                let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 640, 360);
                for plane in 0..frame.planes() {
                    for byte in frame.data_mut(plane) {
                        state ^= state << 13;
                        state ^= state >> 17;
                        state ^= state << 5;
                        *byte = 112 + (state >> 27) as u8;
                    }
                }
                encoder
                    .queue_frame(frame, Duration::from_secs_f64(f64::from(index) / 60.0))
                    .unwrap();
            }
            encoder.finish().unwrap();
            let bytes: u64 = std::fs::read_dir(temp.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "m4s"))
                .map(|path| std::fs::metadata(path).unwrap().len())
                .sum();
            let actual = bytes as f64 * 8.0 / 3.0;
            assert!(
                (actual / f64::from(target) - 1.0).abs() < 0.15,
                "{actual} for {target}"
            );
        }
    }

    #[test]
    fn segment_callback_fires_for_init_segment() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let (tx, _rx) = mpsc::channel::<SegmentCompletedEvent>();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path,
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_secs(1),
                ..Default::default()
            },
        )
        .unwrap();
        encoder.set_segment_callback(tx);

        let frame = create_test_frame(320, 240);
        encoder
            .queue_frame(frame, Duration::from_millis(0))
            .unwrap();

        let init_exists = encoder.init_segment_path().exists();
        assert!(init_exists, "init.mp4 should exist after first frame");
    }

    #[test]
    fn segment_callback_fires_on_boundary() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let (tx, rx) = mpsc::channel::<SegmentCompletedEvent>();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(100),
                ..Default::default()
            },
        )
        .unwrap();
        encoder.set_segment_callback(tx);

        for i in 0..30 {
            let frame = create_test_frame(320, 240);
            let ts = Duration::from_millis(i * 33);
            encoder.queue_frame(frame, ts).unwrap();
        }

        encoder.finish().unwrap();

        let events: Vec<SegmentCompletedEvent> = rx.try_iter().collect();

        let non_init_events: Vec<&SegmentCompletedEvent> =
            events.iter().filter(|e| !e.is_init).collect();
        assert!(
            !non_init_events.is_empty(),
            "should have at least one segment boundary event"
        );

        for event in &non_init_events {
            assert_eq!(event.media_type, SegmentMediaType::Video);
            assert!(!event.is_init);
            assert!(event.duration > 0.0);
        }

        let all_video = events
            .iter()
            .all(|e| e.media_type == SegmentMediaType::Video);
        assert!(all_video, "all events should be video type");
    }

    #[test]
    fn encoded_pts_preserve_capture_timestamps_across_gaps() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(500),
                ..Default::default()
            },
        )
        .unwrap();

        // Three frames at ~30fps, a 1.9s capture gap (static screen /
        // stream restart), then three more frames. The encoded pts must
        // reflect the gap instead of collapsing to a frame-counter grid,
        // otherwise every dropped frame desyncs video from audio.
        let timestamps_ms: [u64; 6] = [0, 33, 66, 2000, 2033, 2066];
        for ts_ms in timestamps_ms {
            let frame = create_test_frame(320, 240);
            encoder
                .queue_frame(frame, Duration::from_millis(ts_ms))
                .unwrap();
        }

        encoder.finish().unwrap();

        // fMP4 segments concatenated after the init segment form a valid mp4.
        let mut segment_paths: Vec<PathBuf> = std::fs::read_dir(&base_path)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segment_paths.sort();
        assert!(
            !segment_paths.is_empty(),
            "encoder should have produced media segments"
        );

        let concat_path = base_path.join("concat_test.mp4");
        let mut concatenated = std::fs::read(base_path.join(INIT_SEGMENT_NAME)).unwrap();
        for segment in &segment_paths {
            concatenated.extend(std::fs::read(segment).unwrap());
        }
        std::fs::write(&concat_path, concatenated).unwrap();

        let mut input = format::input(&concat_path).unwrap();
        let stream_index = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .index();
        let time_base = input.stream(stream_index).unwrap().time_base();
        let tb = time_base.numerator() as f64 / time_base.denominator() as f64;

        let mut pts_secs: Vec<f64> = input
            .packets()
            .filter_map(|(stream, packet)| {
                (stream.index() == stream_index)
                    .then_some(packet.pts())
                    .flatten()
            })
            .map(|pts| pts as f64 * tb)
            .collect();
        pts_secs.sort_by(|a, b| a.partial_cmp(b).unwrap());

        assert_eq!(pts_secs.len(), timestamps_ms.len());

        for (pts, expected_ms) in pts_secs.iter().zip(timestamps_ms) {
            let expected = expected_ms as f64 / 1000.0;
            assert!(
                (pts - expected).abs() < 0.005,
                "encoded pts {pts:.3}s should match capture timestamp {expected:.3}s \
                 (all pts: {pts_secs:?})"
            );
        }
    }

    // A capture gap whose post-gap frame lands on a segment cut: the dash
    // muxer anchors each fragment at the accumulated duration of the previous
    // one, and the last sample of a fragment takes its packet duration
    // verbatim. Without real packet durations the first post-gap frame is
    // pulled back onto the pre-gap timeline (one frame period after the last
    // pre-gap frame) and its content plays DURING the gap — a multi-second
    // desync for that frame and a collapsed hold for the viewer.
    #[test]
    fn gap_crossing_segment_cut_preserves_post_gap_pts() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(500),
                ..Default::default()
            },
        )
        .unwrap();

        // ~30fps up to 0.4s, a 2.6s gap, then more frames. The post-gap
        // frame is forced to a keyframe so the dash muxer cuts the segment
        // exactly at the gap — the shape that loses the gap.
        let pre_gap_ms: Vec<u64> = (0..12).map(|i| i * 33).collect();
        let post_gap_ms: Vec<u64> = (0..12).map(|i| 3000 + i * 33).collect();
        for &ts_ms in &pre_gap_ms {
            let frame = create_test_frame(320, 240);
            encoder
                .queue_frame(frame, Duration::from_millis(ts_ms))
                .unwrap();
        }
        for (i, &ts_ms) in post_gap_ms.iter().enumerate() {
            let mut frame = create_test_frame(320, 240);
            if i == 0 {
                frame.set_kind(ffmpeg::picture::Type::I);
            }
            encoder
                .queue_frame(frame, Duration::from_millis(ts_ms))
                .unwrap();
        }

        encoder.finish().unwrap();

        let mut segment_paths: Vec<PathBuf> = std::fs::read_dir(&base_path)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segment_paths.sort();

        let concat_path = base_path.join("concat_test.mp4");
        let mut concatenated = std::fs::read(base_path.join(INIT_SEGMENT_NAME)).unwrap();
        for segment in &segment_paths {
            concatenated.extend(std::fs::read(segment).unwrap());
        }
        std::fs::write(&concat_path, concatenated).unwrap();

        let mut input = format::input(&concat_path).unwrap();
        let stream_index = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .index();
        let time_base = input.stream(stream_index).unwrap().time_base();
        let tb = time_base.numerator() as f64 / time_base.denominator() as f64;

        let mut pts_secs: Vec<f64> = input
            .packets()
            .filter_map(|(stream, packet)| {
                (stream.index() == stream_index)
                    .then_some(packet.pts())
                    .flatten()
            })
            .map(|pts| pts as f64 * tb)
            .collect();
        pts_secs.sort_by(|a, b| a.partial_cmp(b).unwrap());

        assert_eq!(pts_secs.len(), pre_gap_ms.len() + post_gap_ms.len());

        let expected: Vec<f64> = pre_gap_ms
            .iter()
            .chain(post_gap_ms.iter())
            .map(|&ms| ms as f64 / 1000.0)
            .collect();
        for (pts, expected) in pts_secs.iter().zip(&expected) {
            assert!(
                (pts - expected).abs() < 0.04,
                "encoded pts {pts:.3}s should match capture timestamp {expected:.3}s \
                 (all pts: {pts_secs:?})"
            );
        }
    }

    #[test]
    fn manifest_updated_on_segment_boundary() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(100),
                ..Default::default()
            },
        )
        .unwrap();

        for i in 0..15 {
            let frame = create_test_frame(320, 240);
            let ts = Duration::from_millis(i * 33);
            encoder.queue_frame(frame, ts).unwrap();
        }

        let manifest_path = base_path.join("manifest.json");
        assert!(manifest_path.exists(), "manifest.json should exist");

        let manifest_content = std::fs::read_to_string(&manifest_path).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest_content).unwrap();

        assert_eq!(manifest["version"], 5);
        assert_eq!(manifest["type"], "m4s_segments");
        assert!(manifest["init_segment"].is_string());
        assert!(!manifest["is_complete"].as_bool().unwrap());

        encoder.finish().unwrap();

        let final_content = std::fs::read_to_string(&manifest_path).unwrap();
        let final_manifest: serde_json::Value = serde_json::from_str(&final_content).unwrap();
        assert!(final_manifest["is_complete"].as_bool().unwrap());
    }

    #[test]
    fn init_segment_is_valid_after_creation() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path,
            test_video_info(),
            SegmentedVideoEncoderConfig::default(),
        )
        .unwrap();

        // The encoder holds one packet to stamp real durations (and hardware
        // encoders add their own delay), so the init segment lands once
        // enough frames have pushed the first packet through.
        for i in 0..10u64 {
            let frame = create_test_frame(320, 240);
            encoder
                .queue_frame(frame, Duration::from_millis(i * 33))
                .unwrap();
        }

        assert!(encoder.validate_init_segment().is_ok());
    }

    #[test]
    fn segment_events_contain_correct_indices() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let (tx, rx) = mpsc::channel::<SegmentCompletedEvent>();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(50),
                ..Default::default()
            },
        )
        .unwrap();
        encoder.set_segment_callback(tx);

        for i in 0..60 {
            let frame = create_test_frame(320, 240);
            let ts = Duration::from_millis(i * 33);
            encoder.queue_frame(frame, ts).unwrap();
        }

        encoder.finish().unwrap();

        let events: Vec<SegmentCompletedEvent> = rx.try_iter().collect();
        let boundary_events: Vec<&SegmentCompletedEvent> =
            events.iter().filter(|e| !e.is_init).collect();

        if boundary_events.len() >= 2 {
            for i in 1..boundary_events.len() {
                assert!(
                    boundary_events[i].index > boundary_events[i - 1].index,
                    "segment indices should be strictly increasing"
                );
            }
        }
    }

    #[test]
    fn jittery_capture_timestamps_still_produce_decodable_segments() {
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(250),
                ..Default::default()
            },
        )
        .unwrap();

        for i in 0_u64..120 {
            let frame = create_test_frame(320, 240);
            let base_ms = i * 33;
            let timestamp_ms = if i > 0 && i % 17 == 0 {
                base_ms.saturating_sub(90)
            } else if i > 0 && i % 29 == 0 {
                base_ms.saturating_sub(33)
            } else {
                base_ms
            };
            encoder
                .queue_frame(frame, Duration::from_millis(timestamp_ms))
                .unwrap();
        }

        encoder.finish().unwrap();

        let manifest_path = base_path.join("manifest.json");
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert!(manifest["is_complete"].as_bool().unwrap());

        let segment_paths: Vec<PathBuf> = manifest["segments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|segment| segment["is_complete"].as_bool().unwrap_or(false))
            .filter_map(|segment| {
                let duration = segment["duration"].as_f64()?;
                assert!(
                    duration > 0.0,
                    "completed segment duration must be positive"
                );
                let path = base_path.join(segment["path"].as_str()?);
                path.exists().then_some(path)
            })
            .collect();
        assert!(!segment_paths.is_empty());

        let output_path = temp.path().join("jittery-output.mp4");
        crate::remux::concatenate_m4s_segments_with_init(
            &base_path.join(INIT_SEGMENT_NAME),
            &segment_paths,
            &output_path,
        )
        .unwrap();

        assert!(crate::remux::probe_video_can_decode(&output_path).unwrap_or(false));
    }

    #[test]
    fn stall_recovery_burst_with_same_microsecond_timestamps_survives() {
        // Replays the 0.5.8 field-failure timeline shape end to end: normal
        // cadence with nanosecond-fraction timestamps, a multi-second system
        // stall, then a recovery burst of backlogged frames landing hundreds
        // of nanoseconds apart (same microsecond, same 90kHz tick), plus an
        // exact duplicate and a backwards blip. The instant-mode encoder must
        // accept every frame, keep encoded PTS strictly monotonic, and the
        // production remux + decode of the segments must succeed.
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_millis(500),
                ..Default::default()
            },
        )
        .unwrap();

        let frame_ns = 33_333_333u64;
        let mut timestamps: Vec<Duration> = Vec::new();
        for i in 0..60u64 {
            timestamps.push(Duration::from_nanos(i * frame_ns + 400));
        }
        let stall_end = 60 * frame_ns + 2_000_000_000;
        for i in 0..12u64 {
            timestamps.push(Duration::from_nanos(stall_end + i * 300));
        }
        timestamps.push(Duration::from_nanos(stall_end + 11 * 300));
        timestamps.push(Duration::from_nanos(stall_end.saturating_sub(5_000_000)));
        for i in 1..=60u64 {
            timestamps.push(Duration::from_nanos(stall_end + i * frame_ns));
        }

        for (i, &ts) in timestamps.iter().enumerate() {
            let frame = create_test_frame(320, 240);
            encoder
                .queue_frame(frame, ts)
                .unwrap_or_else(|e| panic!("frame {i} at {ts:?} rejected: {e}"));
        }

        encoder.finish().unwrap();

        let mut segment_paths: Vec<PathBuf> = std::fs::read_dir(&base_path)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segment_paths.sort();
        assert!(
            segment_paths.len() >= 3,
            "expected multiple media segments, got {segment_paths:?}"
        );

        let concat_path = base_path.join("concat_test.mp4");
        let mut concatenated = std::fs::read(base_path.join(INIT_SEGMENT_NAME)).unwrap();
        for segment in &segment_paths {
            concatenated.extend(std::fs::read(segment).unwrap());
        }
        std::fs::write(&concat_path, concatenated).unwrap();

        let mut input = format::input(&concat_path).unwrap();
        let stream_index = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .index();

        let mut pts_ticks: Vec<i64> = input
            .packets()
            .filter_map(|(stream, packet)| {
                (stream.index() == stream_index)
                    .then_some(packet.pts())
                    .flatten()
            })
            .collect();
        pts_ticks.sort_unstable();

        assert_eq!(
            pts_ticks.len(),
            timestamps.len(),
            "every queued frame must be encoded (ties bumped, never dropped)"
        );
        for pair in pts_ticks.windows(2) {
            assert!(
                pair[1] > pair[0],
                "encoded pts must be strictly monotonic, found {} then {} (duplicate PTS is the \
                 -16364 failure class)",
                pair[0],
                pair[1]
            );
        }

        let remuxed_path = temp.path().join("stall-burst-output.mp4");
        crate::remux::concatenate_m4s_segments_with_init(
            &base_path.join(INIT_SEGMENT_NAME),
            &segment_paths,
            &remuxed_path,
        )
        .unwrap();
        assert!(crate::remux::probe_video_can_decode(&remuxed_path).unwrap_or(false));
    }

    #[test]
    fn default_config_cuts_segments_from_encoder_keyframe_cadence() {
        // Production always runs segment_duration == the encoder GOP
        // (DEFAULT_KEYFRAME_INTERVAL_SECS), so segment cuts depend on the
        // encoder emitting keyframes at its configured cadence — no caller
        // forces I-frames. Pin that contract: if the GOP options regress
        // (g/keyint_min or the default interval), segments stop cutting and
        // this fails. Test helpers that force I-frames at shorter cadences
        // cannot catch that.
        ffmpeg::init().ok();

        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();

        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.clone(),
            test_video_info(),
            SegmentedVideoEncoderConfig::default(),
        )
        .unwrap();

        // 6.6s at 30fps with untouched frame kinds.
        for i in 0..200u64 {
            let frame = create_test_frame(320, 240);
            encoder
                .queue_frame(frame, Duration::from_nanos(i * 33_333_333))
                .unwrap();
        }
        encoder.finish().unwrap();

        let mut segment_paths: Vec<PathBuf> = std::fs::read_dir(&base_path)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segment_paths.sort();
        assert!(
            (2..=5).contains(&segment_paths.len()),
            "6.6s at the default 2s segment/GOP cadence must cut ~3 media segments \
             from the encoder's own keyframes, got {}: {segment_paths:?}",
            segment_paths.len()
        );

        let remuxed_path = temp.path().join("default-cadence-output.mp4");
        crate::remux::concatenate_m4s_segments_with_init(
            &base_path.join(INIT_SEGMENT_NAME),
            &segment_paths,
            &remuxed_path,
        )
        .unwrap();
        let duration = crate::remux::get_media_duration(&remuxed_path)
            .expect("assembled duration readable")
            .as_secs_f64();
        assert!(
            (6.0..=7.2).contains(&duration),
            "assembled output must carry the full 6.6s of content, got {duration:.2}s"
        );
        assert!(crate::remux::probe_video_can_decode(&remuxed_path).unwrap_or(false));
    }
}

#[cfg(test)]
mod encoder_fallback_tests {
    use super::*;

    const HARDWARE_FAILURE: ffmpeg::Error = ffmpeg::Error::Other {
        errno: ffmpeg::error::EIO,
    };

    fn test_video_info() -> VideoInfo {
        VideoInfo {
            pixel_format: frameever_media_info::Pixel::NV12,
            width: 320,
            height: 240,
            time_base: ffmpeg::Rational(1, 1_000_000),
            frame_rate: ffmpeg::Rational(30, 1),
        }
    }

    fn create_test_frame() -> ffmpeg::frame::Video {
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 320, 240);
        for plane_idx in 0..frame.planes() {
            frame.data_mut(plane_idx).fill(128);
        }
        frame
    }

    fn libx264_encoder(base_path: &Path, preset: H264Preset) -> SegmentedVideoEncoder {
        let mut encoder = SegmentedVideoEncoder::init_libx264(
            base_path.to_path_buf(),
            test_video_info(),
            SegmentedVideoEncoderConfig {
                preset,
                ..Default::default()
            },
        )
        .unwrap();
        encoder.force_runtime_fallback(true);
        encoder
    }

    fn queue(encoder: &mut SegmentedVideoEncoder, frame: u64) -> Result<(), QueueFrameError> {
        encoder.queue_frame(create_test_frame(), Duration::from_micros(frame * 33_333))
    }

    fn read_manifest(base_path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(base_path.join("manifest.json")).unwrap()).unwrap()
    }

    fn recorded_track(base_path: &Path) -> PathBuf {
        let mut segment_paths: Vec<PathBuf> = std::fs::read_dir(base_path)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segment_paths.sort();
        let mut track = std::fs::read(base_path.join(INIT_SEGMENT_NAME)).unwrap();
        for segment in &segment_paths {
            track.extend(std::fs::read(segment).unwrap());
        }
        let path = base_path.join("recorded_track.mp4");
        std::fs::write(&path, track).unwrap();
        path
    }

    struct DecodedTrack {
        frames: usize,
        last_pts_secs: f64,
        in_band_sps_profiles: Vec<u8>,
    }

    fn decode_every_packet(path: &Path) -> DecodedTrack {
        let mut input = format::input(&path).unwrap();
        let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
        let stream_index = stream.index();
        let time_base = f64::from(stream.time_base());
        let mut context =
            ffmpeg::codec::context::Context::from_parameters(stream.parameters()).unwrap();
        let explode = unsafe {
            ffmpeg::ffi::av_opt_set(
                context.as_mut_ptr().cast(),
                c"err_detect".as_ptr(),
                c"explode".as_ptr(),
                0,
            )
        };
        assert_eq!(explode, 0);
        let mut decoder = context.decoder().video().unwrap();
        let mut decoded = DecodedTrack {
            frames: 0,
            last_pts_secs: 0.0,
            in_band_sps_profiles: Vec::new(),
        };
        let mut frame = ffmpeg::frame::Video::empty();
        let mut receive = |decoder: &mut ffmpeg::decoder::Video, decoded: &mut DecodedTrack| {
            while decoder.receive_frame(&mut frame).is_ok() {
                assert_eq!(unsafe { (*frame.as_ptr()).decode_error_flags }, 0);
                decoded.frames += 1;
                if let Some(pts) = frame.pts() {
                    decoded.last_pts_secs = decoded.last_pts_secs.max(pts as f64 * time_base);
                }
            }
        };
        for (stream, packet) in input.packets() {
            if stream.index() != stream_index {
                continue;
            }
            let mut nal_units = packet.data().unwrap_or_default();
            while nal_units.len() > 4 {
                let length = u32::from_be_bytes(nal_units[..4].try_into().unwrap()) as usize;
                let nal = &nal_units[4..(4 + length).min(nal_units.len())];
                if nal.len() > 1 && nal[0] & 0x1f == 7 {
                    decoded.in_band_sps_profiles.push(nal[1]);
                }
                nal_units = &nal_units[(4 + length).min(nal_units.len())..];
            }
            decoder
                .send_packet(&packet)
                .expect("every recorded packet decodes");
            receive(&mut decoder, &mut decoded);
        }
        decoder.send_eof().unwrap();
        receive(&mut decoder, &mut decoded);
        decoded
    }

    #[cfg(windows)]
    #[test]
    fn leaving_the_zero_copy_input_reports_the_replacement_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let mut encoder = SegmentedVideoEncoder::init(
            temp.path().to_path_buf(),
            VideoInfo::from_raw_ffmpeg(ffmpeg::format::Pixel::RGBA, 320, 240, 30),
            SegmentedVideoEncoderConfig {
                d3d11_hw_input: Some(device),
                ..Default::default()
            },
        )
        .unwrap();
        if !encoder.is_d3d11_hw_input() {
            eprintln!("skipped: no NVENC zero-copy input on this machine");
            return;
        }

        encoder.leave_d3d11_input().unwrap();

        let fallback = encoder
            .take_encoder_fallback()
            .expect("leaving the zero-copy input is reported");
        assert_eq!(fallback.failed_encoder, "h264_nvenc");
        assert_ne!(fallback.replacement, "h264_nvenc");
        assert!(!encoder.is_d3d11_hw_input());
    }

    #[cfg(windows)]
    #[test]
    fn direct_nvenc_that_breaks_mid_recording_hands_over_to_the_software_encoder() {
        use windows::Win32::Graphics::{
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT,
            },
            Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
        };
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let mut encoder = SegmentedVideoEncoder::init(
            temp.path().to_path_buf(),
            VideoInfo::from_raw_ffmpeg(ffmpeg::format::Pixel::RGBA, 320, 240, 30),
            SegmentedVideoEncoderConfig {
                d3d11_hw_input: Some(device.clone()),
                native_nvenc: true,
                ..Default::default()
            },
        )
        .unwrap();
        if !encoder.is_native_nvenc() {
            eprintln!("skipped: no direct NVENC on this machine");
            return;
        }
        let mut picture = None;
        unsafe {
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: 320,
                    Height: 240,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    ..Default::default()
                },
                None,
                Some(&mut picture),
            )
        }
        .unwrap();
        let picture = picture.unwrap();
        encoder.encoder.break_native_nvenc_after(50);

        let total_frames = 150u64;
        let mut switched_at = None;
        for index in 0..total_frames {
            let timestamp = Duration::from_secs_f64(index as f64 / 30.0);
            if encoder.is_native_nvenc() {
                let _ = encoder.queue_texture(&picture, timestamp);
                std::thread::sleep(Duration::from_millis(10));
            }
            if !encoder.is_native_nvenc() {
                switched_at.get_or_insert(index);
                let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::RGBA, 320, 240);
                frame.data_mut(0).fill(index as u8);
                encoder.queue_frame(frame, timestamp).unwrap();
            }
        }

        let switched_at = switched_at.expect("a broken encoder is replaced");
        assert!(
            (50..70).contains(&switched_at),
            "switched at frame {switched_at}"
        );
        let fallback = encoder.take_encoder_fallback().expect("reported");
        assert_eq!(fallback.failed_encoder, "h264_nvenc");
        assert_eq!(fallback.replacement, "libx264");
        encoder.finish().unwrap();

        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert_eq!(decoded.frames as u64, encoder.packets_written());
        assert!(
            decoded.frames as u64 >= total_frames - switched_at + 50 - 12,
            "{} frames, switched at {switched_at}",
            decoded.frames
        );
        assert!((decoded.last_pts_secs - (total_frames - 1) as f64 / 30.0).abs() < 0.01);
        assert_eq!(read_manifest(temp.path())["is_complete"], true);
    }

    #[test]
    fn hardware_encoder_failure_mid_recording_continues_on_the_software_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut encoder = libx264_encoder(temp.path(), H264Preset::Medium);
        encoder.encoder.inject_codec_failure_after(
            50,
            HARDWARE_FAILURE,
            Some(H264Preset::Ultrafast),
        );

        let total_frames = 150u64;
        let rejected = (0..total_frames)
            .filter(|frame| queue(&mut encoder, *frame).is_err())
            .count();
        let fallback = encoder.take_encoder_fallback().expect("encoder replaced");
        assert_eq!(fallback.replacement, "libx264");
        assert_eq!(fallback.error, HARDWARE_FAILURE);
        assert!(encoder.take_encoder_fallback().is_none());
        assert_eq!(rejected, HARDWARE_FAILURES_BEFORE_FALLBACK as usize - 1);
        encoder.finish().unwrap();

        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert_eq!(
            decoded.frames,
            total_frames as usize - HARDWARE_FAILURES_BEFORE_FALLBACK as usize
        );
        assert_eq!(
            encoder.packets_written(),
            decoded.frames as u64,
            "the frame that triggered the switch is not counted as written"
        );
        assert!(
            (decoded.last_pts_secs - (total_frames - 1) as f64 / 30.0).abs() < 0.01,
            "frames after the switch keep the capture timeline, last pts {:.3}s",
            decoded.last_pts_secs
        );
        let baseline = 66;
        assert!(decoded.in_band_sps_profiles.first() != Some(&baseline));
        assert_eq!(decoded.in_band_sps_profiles.last(), Some(&baseline));

        let manifest = read_manifest(temp.path());
        assert_eq!(manifest["is_complete"], true);
        assert!(manifest["total_duration"].as_f64().unwrap() > 4.5);
    }

    fn record_with_intermittent_failures(
        base_path: &Path,
        healthy_frames_between_failures: usize,
        total_frames: u64,
    ) -> (SegmentedVideoEncoder, usize) {
        let mut encoder = libx264_encoder(base_path, H264Preset::Ultrafast);
        encoder.encoder.inject_intermittent_codec_failures(
            healthy_frames_between_failures,
            HARDWARE_FAILURE,
            Some(H264Preset::Ultrafast),
        );
        let rejected = (0..total_frames)
            .filter(|frame| queue(&mut encoder, *frame).is_err())
            .count();
        (encoder, rejected)
    }

    #[test]
    fn hardware_encoder_failing_every_other_frame_continues_on_the_software_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let total_frames = 150;
        let (mut encoder, rejected) =
            record_with_intermittent_failures(temp.path(), 1, total_frames);

        let fallback = encoder
            .take_encoder_fallback()
            .expect("an encoder failing every other frame is replaced");
        assert_eq!(fallback.replacement, "libx264");
        assert!(
            rejected < 16,
            "{rejected} frames rejected before the switch"
        );
        encoder.finish().unwrap();

        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert_eq!(decoded.frames, total_frames as usize - rejected - 1);
    }

    #[test]
    fn hardware_encoder_with_rare_failures_is_kept() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let total_frames = 150;
        let (mut encoder, rejected) =
            record_with_intermittent_failures(temp.path(), 15, total_frames);

        assert!(encoder.take_encoder_fallback().is_none());
        assert_eq!(rejected, total_frames as usize / 16);
        encoder.finish().unwrap();
        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert_eq!(decoded.frames, total_frames as usize - rejected);
    }

    fn encoder_failing_at_flush(base_path: &Path) -> SegmentedVideoEncoder {
        let mut encoder = libx264_encoder(base_path, H264Preset::Ultrafast);
        let total_frames = 90;
        encoder.encoder.inject_codec_failure_after(
            total_frames,
            HARDWARE_FAILURE,
            Some(H264Preset::Ultrafast),
        );
        for frame in 0..total_frames as u64 {
            queue(&mut encoder, frame).unwrap();
        }
        encoder
    }

    #[test]
    fn hardware_encoder_failure_while_flushing_keeps_the_recording_and_marks_the_lost_tail() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut encoder = encoder_failing_at_flush(temp.path());

        encoder.finish().unwrap();

        let manifest = read_manifest(temp.path());
        assert_eq!(manifest["is_complete"], true);
        assert_eq!(manifest["encoder_tail_lost"], true);
        let failure = encoder
            .take_flush_failure()
            .expect("the tolerated flush failure is reported");
        assert_eq!(failure.error, HARDWARE_FAILURE);
        assert_eq!(failure.encoder, "libx264");
        assert!(encoder.take_flush_failure().is_none());
        assert!(encoder.take_encoder_fallback().is_none());
        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert!(decoded.frames >= 89);
        assert_eq!(encoder.packets_written(), decoded.frames as u64);
    }

    #[test]
    fn clean_finish_leaves_the_manifest_unmarked() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut encoder = libx264_encoder(temp.path(), H264Preset::Ultrafast);
        for frame in 0..90u64 {
            queue(&mut encoder, frame).unwrap();
        }

        encoder.finish().unwrap();

        let manifest = read_manifest(temp.path());
        assert_eq!(manifest["is_complete"], true);
        assert!(manifest.get("encoder_tail_lost").is_none());
        assert!(encoder.take_flush_failure().is_none());
        assert_eq!(encoder.packets_written(), 90);
        assert_eq!(
            encoder
                .packets_written_counter()
                .load(std::sync::atomic::Ordering::Relaxed),
            90,
            "a counter taken from the encoder follows its writes"
        );
    }

    #[test]
    fn hardware_encoder_without_a_replacement_fails_naming_the_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut encoder = libx264_encoder(temp.path(), H264Preset::Ultrafast);
        encoder
            .encoder
            .inject_codec_failure_after(60, HARDWARE_FAILURE, None);
        for frame in 0..120u64 {
            assert_eq!(queue(&mut encoder, frame).is_ok(), frame < 60);
        }

        let error = encoder.finish().unwrap_err();

        assert!(matches!(
            error,
            FinishError::EncoderStopped { error, .. } if error == HARDWARE_FAILURE
        ));
        assert!(
            error
                .to_string()
                .contains("libx264 video encoder stopped working")
        );
        assert_eq!(
            encoder.unrecovered_encoder_failure(),
            Some(("libx264", HARDWARE_FAILURE))
        );
        assert!(temp.path().join(INIT_SEGMENT_NAME).is_file());
        let manifest = read_manifest(temp.path());
        assert_eq!(manifest["is_complete"], false);
        assert!(!manifest["segments"].as_array().unwrap().is_empty());
    }

    #[test]
    fn encoder_failures_without_runtime_fallback_keep_their_previous_outcome() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut encoder = libx264_encoder(temp.path(), H264Preset::Ultrafast);
        encoder.force_runtime_fallback(false);
        encoder.encoder.inject_codec_failure_after(
            30,
            HARDWARE_FAILURE,
            Some(H264Preset::Ultrafast),
        );
        for frame in 0..60u64 {
            assert_eq!(queue(&mut encoder, frame).is_ok(), frame < 30);
        }

        assert!(encoder.take_encoder_fallback().is_none());
        assert!(matches!(
            encoder.finish(),
            Err(FinishError::FFmpeg(error)) if error == HARDWARE_FAILURE
        ));
    }

    #[test]
    fn codec_failure_history_trips_on_streaks_and_sustained_failure_rates() {
        let mut history = CodecFailureHistory::default();
        for _ in 0..HARDWARE_FAILURES_BEFORE_FALLBACK - 1 {
            history.record(true);
            assert!(!history.warrants_fallback());
        }
        history.record(true);
        assert!(history.warrants_fallback());

        let mut history = CodecFailureHistory::default();
        let mut frames = 0;
        while !history.warrants_fallback() {
            history.record(frames % 2 == 1);
            frames += 1;
        }
        assert_eq!(frames, 16);

        let mut history = CodecFailureHistory::default();
        for frame in 0..10_000 {
            history.record(frame % 16 == 15);
            assert!(!history.warrants_fallback());
        }

        let mut history = CodecFailureHistory::default();
        history.record(true);
        history.record(true);
        for _ in 0..10_000 {
            history.record(false);
            assert!(!history.warrants_fallback());
        }
        assert_eq!(history.recent_failures(), 0);
    }

    #[cfg(target_os = "macos")]
    fn sized_test_frame(width: u32, height: u32) -> ffmpeg::frame::Video {
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, width, height);
        for plane_idx in 0..frame.planes() {
            frame.data_mut(plane_idx).fill(128);
        }
        frame
    }

    #[cfg(target_os = "macos")]
    fn record_videotoolbox_input(
        base_path: &Path,
        total_frames: u64,
        failure: Option<(usize, Option<H264Preset>)>,
    ) -> Option<(SegmentedVideoEncoder, Vec<bool>)> {
        let (width, height) = (640, 360);
        let mut encoder = SegmentedVideoEncoder::init(
            base_path.to_path_buf(),
            VideoInfo {
                width,
                height,
                ..test_video_info()
            },
            SegmentedVideoEncoderConfig {
                prefer_videotoolbox_hw_input: true,
                ..Default::default()
            },
        )
        .unwrap();
        if !encoder.is_videotoolbox_hw_input() {
            assert!(
                std::env::var_os("FRAMEEVER_REQUIRE_VIDEOTOOLBOX").is_none(),
                "zero-copy VideoToolbox input is required but unavailable"
            );
            eprintln!("skipped: zero-copy VideoToolbox input unavailable");
            return None;
        }
        assert_eq!(encoder.encoder.codec_name(), "h264_videotoolbox");
        if let Some((healthy_frames, replacement)) = failure {
            encoder.encoder.inject_codec_failure_after(
                healthy_frames,
                HARDWARE_FAILURE,
                replacement,
            );
        }
        let accepted = (0..total_frames)
            .map(|i| {
                let pixel_buffer = encoder
                    .encoder
                    .test_videotoolbox_frame(&sized_test_frame(width, height));
                let pixel_buffer = unsafe { (*pixel_buffer.as_ptr()).data[3] }.cast();
                unsafe {
                    encoder.queue_hw_pixel_buffer(pixel_buffer, Duration::from_micros(i * 33_333))
                }
                .is_ok()
            })
            .collect();
        Some((encoder, accepted))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn videotoolbox_input_failure_mid_recording_continues_on_the_software_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let healthy_frames = 30;
        let total_frames = 120;
        let Some((mut encoder, accepted)) = record_videotoolbox_input(
            temp.path(),
            total_frames,
            Some((healthy_frames, Some(H264Preset::Ultrafast))),
        ) else {
            return;
        };

        let fallback = encoder
            .take_encoder_fallback()
            .expect("the failed VideoToolbox encoder is replaced");
        assert_eq!(fallback.failed_encoder, "h264_videotoolbox");
        assert_eq!(fallback.replacement, "libx264");
        assert_eq!(fallback.error, HARDWARE_FAILURE);
        let rejected = accepted.iter().filter(|accepted| !**accepted).count();
        assert_eq!(rejected, HARDWARE_FAILURES_BEFORE_FALLBACK as usize - 1);
        assert!(encoder.is_videotoolbox_hw_input());
        assert!(encoder.unrecovered_encoder_failure().is_none());
        encoder.finish().unwrap();

        let decoded = decode_every_packet(&recorded_track(temp.path()));
        let software_frames =
            total_frames as usize - healthy_frames - HARDWARE_FAILURES_BEFORE_FALLBACK as usize;
        assert!(
            decoded.frames > software_frames && decoded.frames <= total_frames as usize,
            "{} frames decoded, {software_frames} from libx264",
            decoded.frames
        );
        assert!(
            (decoded.last_pts_secs - (total_frames - 1) as f64 / 30.0).abs() < 0.01,
            "frames after the switch keep the capture timeline, last pts {:.3}s",
            decoded.last_pts_secs
        );
        assert_eq!(read_manifest(temp.path())["is_complete"], true);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn videotoolbox_input_without_a_replacement_reports_the_stopped_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let Some((mut encoder, accepted)) =
            record_videotoolbox_input(temp.path(), 60, Some((30, None)))
        else {
            return;
        };

        assert!(accepted[..30].iter().all(|accepted| *accepted));
        assert!(accepted[30..].iter().all(|accepted| !*accepted));
        assert!(encoder.take_encoder_fallback().is_none());
        assert_eq!(
            encoder.unrecovered_encoder_failure(),
            Some(("h264_videotoolbox", HARDWARE_FAILURE))
        );
        assert!(matches!(
            encoder.finish(),
            Err(FinishError::EncoderStopped { error, .. }) if error == HARDWARE_FAILURE
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn healthy_videotoolbox_input_keeps_the_hardware_encoder() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let total_frames = 90;
        let Some((mut encoder, accepted)) =
            record_videotoolbox_input(temp.path(), total_frames, None)
        else {
            return;
        };

        assert!(accepted.iter().all(|accepted| *accepted));
        assert!(encoder.take_encoder_fallback().is_none());
        assert_eq!(encoder.encoder.codec_name(), "h264_videotoolbox");
        encoder.finish().unwrap();
        assert!(encoder.take_flush_failure().is_none());
        let decoded = decode_every_packet(&recorded_track(temp.path()));
        assert_eq!(decoded.frames, total_frames as usize);
    }

    #[test]
    fn runtime_software_fallback_covers_windows_and_macos() {
        assert_eq!(
            RUNTIME_SOFTWARE_FALLBACK,
            cfg!(any(windows, target_os = "macos"))
        );
    }

    #[test]
    fn sink_probe_reports_only_write_failures() {
        struct RejectingSink;
        impl PacketSink for RejectingSink {
            fn stream_time_base(&self, _stream_index: usize) -> ffmpeg::Rational {
                ffmpeg::Rational(1, 90_000)
            }
            fn write_packet(&mut self, _packet: ffmpeg::Packet) -> Result<(), ffmpeg::Error> {
                Err(ffmpeg::Error::Other {
                    errno: ffmpeg::error::ENOSPC,
                })
            }
        }
        let mut accepting = crate::base::PacketQueue::new(ffmpeg::Rational(1, 90_000));
        let mut probe = SinkProbe::new(&mut accepting, None);
        probe.write_packet(ffmpeg::Packet::copy(b"ok")).unwrap();
        assert!(!probe.failed);

        let mut rejecting = RejectingSink;
        let mut probe = SinkProbe::new(&mut rejecting, None);
        assert!(probe.write_packet(ffmpeg::Packet::copy(b"no")).is_err());
        assert!(probe.failed);
    }

    #[test]
    fn storage_call_marker_is_raised_while_a_segment_write_has_not_returned() {
        struct ObservingSink {
            call: StorageCall,
            seen_in_progress: Vec<bool>,
        }
        impl PacketSink for ObservingSink {
            fn stream_time_base(&self, _stream_index: usize) -> ffmpeg::Rational {
                ffmpeg::Rational(1, 90_000)
            }
            fn write_packet(&mut self, _packet: ffmpeg::Packet) -> Result<(), ffmpeg::Error> {
                self.seen_in_progress.push(self.call.in_progress());
                Ok(())
            }
        }
        let call = StorageCall::default();
        let mut sink = ObservingSink {
            call: call.clone(),
            seen_in_progress: Vec::new(),
        };
        let mut probe = SinkProbe::new(&mut sink, Some(&call));
        probe.write_packet(ffmpeg::Packet::copy(b"one")).unwrap();
        probe.write_packet(ffmpeg::Packet::copy(b"two")).unwrap();
        assert!(!call.in_progress());
        assert_eq!(sink.seen_in_progress, [true, true]);
    }

    #[test]
    fn storage_call_marker_is_lowered_once_every_write_returned() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        for offloaded in [false, true] {
            let mut encoder = SegmentedVideoEncoder::init_with_options(
                temp.path().join(format!("offloaded-{offloaded}")),
                test_video_info(),
                SegmentedVideoEncoderConfig::default(),
                false,
                Some(&["libx264"]),
            )
            .unwrap();
            if offloaded {
                encoder.offload_segment_bookkeeping().unwrap();
            }
            let call = encoder.watch_storage_calls();
            assert!(!call.in_progress());
            for i in 0..120u64 {
                encoder
                    .queue_frame(create_test_frame(), Duration::from_micros(i * 33_333))
                    .unwrap();
                assert!(!call.in_progress());
            }
            assert!(encoder.packets_written() > 0);
            encoder
                .finish_with_timestamp(Duration::from_secs(4))
                .unwrap();
            assert!(!call.in_progress());
        }
    }
}

#[cfg(test)]
mod segment_bookkeeping_tests {
    use super::*;
    use std::sync::mpsc;

    const HARDWARE_FAILURE: ffmpeg::Error = ffmpeg::Error::Other {
        errno: ffmpeg::error::EIO,
    };

    const RECORDED_FRAMES: u64 = 600;

    type SegmentEventSummary = (String, u32, u64, u64, bool);

    struct RecordedOutput {
        files: std::collections::BTreeMap<String, Vec<u8>>,
        events: Vec<SegmentEventSummary>,
        completed: Vec<(u32, Duration, Option<u64>)>,
        current_index: u32,
    }

    fn test_video_info() -> VideoInfo {
        VideoInfo {
            pixel_format: frameever_media_info::Pixel::NV12,
            width: 320,
            height: 240,
            time_base: ffmpeg::Rational(1, 1_000_000),
            frame_rate: ffmpeg::Rational(30, 1),
        }
    }

    fn create_test_frame() -> ffmpeg::frame::Video {
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 320, 240);
        for plane_idx in 0..frame.planes() {
            frame.data_mut(plane_idx).fill(128);
        }
        frame
    }

    fn read_manifest(base_path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(base_path.join("manifest.json")).unwrap()).unwrap()
    }

    fn bookkeeping_test_config(camera: bool) -> SegmentedVideoEncoderConfig {
        if camera {
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_secs(3),
                ..Default::default()
            }
        } else {
            SegmentedVideoEncoderConfig::default()
        }
    }

    fn libx264_encoder(
        base_path: &Path,
        timed_fragments: bool,
        background: bool,
        camera: bool,
    ) -> (SegmentedVideoEncoder, mpsc::Receiver<SegmentCompletedEvent>) {
        let mut encoder = SegmentedVideoEncoder::init_with_options(
            base_path.to_path_buf(),
            test_video_info(),
            bookkeeping_test_config(camera),
            timed_fragments,
            Some(&["libx264"]),
        )
        .unwrap();
        if background {
            encoder.offload_segment_bookkeeping().unwrap();
        }
        assert_eq!(
            matches!(encoder.bookkeeping, Bookkeeping::Background(_)),
            background
        );
        let (tx, rx) = mpsc::channel();
        encoder.set_segment_callback(tx);
        (encoder, rx)
    }

    fn event_summary(event: &SegmentCompletedEvent) -> SegmentEventSummary {
        (
            event
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            event.index,
            event.duration.to_bits(),
            event.file_size,
            event.is_init,
        )
    }

    fn mask_wall_clock(text: &str) -> String {
        let mut masked = text.to_string();
        for attribute in ["availabilityStartTime=\"", "publishTime=\""] {
            let mut from = 0;
            while let Some(start) = masked[from..].find(attribute) {
                let value = from + start + attribute.len();
                let end = value + masked[value..].find('"').unwrap();
                masked.replace_range(value..end, "");
                from = value;
            }
        }
        masked
            .lines()
            .map(|line| {
                if line.starts_with("#EXT-X-PROGRAM-DATE-TIME:") {
                    "#EXT-X-PROGRAM-DATE-TIME:"
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn output_files(base_path: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(base_path)
            .unwrap()
            .flatten()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let bytes = std::fs::read(entry.path()).unwrap();
                let bytes = if name.ends_with(".mpd") || name.ends_with(".m3u8") {
                    mask_wall_clock(&String::from_utf8(bytes).unwrap()).into_bytes()
                } else {
                    bytes
                };
                (name, bytes)
            })
            .collect()
    }

    fn recorded_output(
        encoder: SegmentedVideoEncoder,
        rx: mpsc::Receiver<SegmentCompletedEvent>,
        base_path: &Path,
    ) -> RecordedOutput {
        let completed = encoder
            .completed_segments()
            .iter()
            .map(|segment| (segment.index, segment.duration, segment.file_size))
            .collect();
        let current_index = encoder.current_index();
        drop(encoder);
        RecordedOutput {
            files: output_files(base_path),
            events: rx.try_iter().map(|event| event_summary(&event)).collect(),
            completed,
            current_index,
        }
    }

    fn finish_recording(
        mut encoder: SegmentedVideoEncoder,
        rx: mpsc::Receiver<SegmentCompletedEvent>,
        base_path: &Path,
    ) -> RecordedOutput {
        encoder.finish().unwrap();
        recorded_output(encoder, rx, base_path)
    }

    fn queue_test_frames(encoder: &mut SegmentedVideoEncoder, frames: std::ops::Range<u64>) {
        for i in frames {
            let _ = encoder.queue_frame(create_test_frame(), Duration::from_micros(i * 33_333));
        }
    }

    fn record_libx264(
        base_path: &Path,
        timed_fragments: bool,
        background: bool,
        codec_failure_after: Option<usize>,
        camera: bool,
    ) -> RecordedOutput {
        let (mut encoder, rx) = libx264_encoder(base_path, timed_fragments, background, camera);
        if let Some(healthy_frames) = codec_failure_after {
            encoder.force_runtime_fallback(true);
            encoder.encoder.inject_codec_failure_after(
                healthy_frames,
                HARDWARE_FAILURE,
                Some(H264Preset::Ultrafast),
            );
        }
        queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
        finish_recording(encoder, rx, base_path)
    }

    fn assert_same_output(expected: &RecordedOutput, actual: &RecordedOutput) {
        assert_eq!(
            expected.files.keys().collect::<Vec<_>>(),
            actual.files.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in &expected.files {
            match (
                std::str::from_utf8(bytes),
                std::str::from_utf8(&actual.files[name]),
            ) {
                (Ok(expected_text), Ok(actual_text)) if !name.ends_with(".m4s") => {
                    assert_eq!(expected_text, actual_text, "{name} differs")
                }
                _ => assert!(actual.files[name] == *bytes, "{name} differs"),
            }
        }
        assert_eq!(expected.events, actual.events);
        assert_eq!(expected.completed, actual.completed);
        assert_eq!(expected.current_index, actual.current_index);
    }

    fn background_shared(encoder: &SegmentedVideoEncoder) -> Arc<BookkeepingShared> {
        match &encoder.bookkeeping {
            Bookkeeping::Background(background) => background.shared.clone(),
            Bookkeeping::Inline(_) => panic!("segment bookkeeping is inline"),
        }
    }

    fn while_stalled<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> R {
        let (done_tx, done_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done_tx.send(work());
        });
        done_rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the encoder waited for stalled segment bookkeeping")
    }

    fn wait_for_helper_exit(shared: &Arc<BookkeepingShared>) {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while Arc::strong_count(shared) > 1 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(Arc::strong_count(shared), 1);
    }

    fn m4s_names(base_path: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(base_path)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".m4s"))
            .collect();
        names.sort();
        names
    }

    fn background_bookkeeping_writes_the_same_bytes_and_events_as_inline_for(camera: bool) {
        ffmpeg::init().unwrap();
        for (timed_fragments, codec_failure_after) in
            [(false, None), (true, None), (true, Some(50))]
        {
            let temp = tempfile::tempdir().unwrap();
            let run = |name: &str, background: bool| {
                record_libx264(
                    &temp.path().join(name),
                    timed_fragments,
                    background,
                    codec_failure_after,
                    camera,
                )
            };
            let inline = run("inline", false);
            let inline_again = run("inline-again", false);
            let background = run("background", true);

            assert!(
                inline.events.iter().filter(|event| !event.4).count() >= 3,
                "timed {timed_fragments} failure {codec_failure_after:?}: {:?} {:?}",
                inline.events,
                inline.files.keys().collect::<Vec<_>>()
            );
            assert!(inline.files.contains_key(INIT_SEGMENT_NAME));
            assert!(inline.files.contains_key("media_0.m3u8"));
            assert_same_output(&inline, &inline_again);
            assert_same_output(&inline, &background);
        }
    }

    fn queue_frame_keeps_returning_while_bookkeeping_is_stalled_for(camera: bool) {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let expected = record_libx264(&temp.path().join("inline"), true, false, None, camera);

        let base_path = temp.path().join("stalled");
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, camera);
        let initial_manifest = std::fs::read(base_path.join("manifest.json")).unwrap();
        let shared = background_shared(&encoder);
        let stalled = lock(&shared.ledger);
        let encoder = while_stalled(move || {
            queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
            encoder
        });
        assert!(m4s_names(&base_path).len() >= 3);
        assert_eq!(
            std::fs::read(base_path.join("manifest.json")).unwrap(),
            initial_manifest
        );
        let early: Vec<_> = rx.try_iter().map(|event| event_summary(&event)).collect();
        assert!(early.iter().all(|event| event.4));
        drop(stalled);

        let mut actual = finish_recording(encoder, rx, &base_path);
        actual.events.splice(0..0, early);
        assert_same_output(&expected, &actual);
    }

    fn finish_waits_for_bookkeeping_in_flight_for(camera: bool) {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let expected = record_libx264(&temp.path().join("inline"), true, false, None, camera);

        let base_path = temp.path().join("stalled");
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, camera);
        queue_test_frames(&mut encoder, 0..RECORDED_FRAMES - 1);
        let shared = background_shared(&encoder);
        let stalled = lock(&shared.ledger);
        queue_test_frames(&mut encoder, RECORDED_FRAMES - 1..RECORDED_FRAMES);
        let (done_tx, done_rx) = mpsc::channel();
        let finishing = std::thread::spawn({
            let base_path = base_path.clone();
            move || {
                let actual = finish_recording(encoder, rx, &base_path);
                let _ = done_tx.send(());
                actual
            }
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(500)).is_err());
        assert_eq!(read_manifest(&base_path)["is_complete"], false);
        drop(stalled);
        done_rx
            .recv_timeout(Duration::from_secs(60))
            .expect("finish completes once the bookkeeping is released");
        let actual = finishing.join().unwrap();

        assert_eq!(read_manifest(&base_path)["is_complete"], true);
        assert_same_output(&expected, &actual);
    }

    fn bookkeeping_that_never_returns_leaves_a_recoverable_recording_for(camera: bool) {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, camera);
        let initial_manifest = std::fs::read(base_path.join("manifest.json")).unwrap();
        let shared = background_shared(&encoder);
        let stalled = lock(&shared.ledger);
        while_stalled(move || {
            queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
            drop(encoder);
        });
        drop(stalled);

        wait_for_helper_exit(&shared);
        assert!(rx.try_iter().all(|event| event.is_init));
        assert_eq!(
            std::fs::read(base_path.join("manifest.json")).unwrap(),
            initial_manifest
        );
        let segments = m4s_names(&base_path);
        assert!(segments.len() >= 3);
        for name in &segments {
            read_fragment_metadata(&base_path.join(name)).unwrap();
        }
        assert!(base_path.join(INIT_SEGMENT_NAME).is_file());
    }

    fn finish_within_gives_up_on_stalled_bookkeeping_and_leaves_a_recoverable_recording_for(
        camera: bool,
    ) {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, camera);
        let initial_manifest = std::fs::read(base_path.join("manifest.json")).unwrap();
        let shared = background_shared(&encoder);
        let stalled = lock(&shared.ledger);
        let result = while_stalled(move || {
            queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
            let result = encoder.finish_within(Duration::from_millis(200));
            drop(encoder);
            result
        });
        let error = result.expect_err("finishing gives up while bookkeeping is stalled");
        assert!(matches!(error, FinishError::BookkeepingStalled), "{error}");
        assert!(base_path.join("dash_manifest.mpd").is_file());
        drop(stalled);

        wait_for_helper_exit(&shared);
        assert!(rx.try_iter().all(|event| event.is_init));
        assert_eq!(
            std::fs::read(base_path.join("manifest.json")).unwrap(),
            initial_manifest
        );
        let segments = m4s_names(&base_path);
        assert!(segments.len() >= 4);
        for name in &segments {
            read_fragment_metadata(&base_path.join(name)).unwrap();
        }
    }

    fn finish_within_waits_for_bookkeeping_that_returns_in_time_for(camera: bool) {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let expected = record_libx264(&temp.path().join("inline"), true, false, None, camera);

        let base_path = temp.path().join("limited");
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, camera);
        queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
        encoder.finish_within(Duration::from_secs(30)).unwrap();
        let actual = recorded_output(encoder, rx, &base_path);
        assert_same_output(&expected, &actual);
    }

    #[test]
    fn background_bookkeeping_writes_the_same_bytes_and_events_as_inline() {
        background_bookkeeping_writes_the_same_bytes_and_events_as_inline_for(false);
    }

    #[test]
    fn camera_background_bookkeeping_writes_the_same_bytes_and_events_as_inline() {
        background_bookkeeping_writes_the_same_bytes_and_events_as_inline_for(true);
    }

    #[test]
    fn queue_frame_keeps_returning_while_bookkeeping_is_stalled() {
        queue_frame_keeps_returning_while_bookkeeping_is_stalled_for(false);
    }

    #[test]
    fn camera_queue_frame_keeps_returning_while_bookkeeping_is_stalled() {
        queue_frame_keeps_returning_while_bookkeeping_is_stalled_for(true);
    }

    #[test]
    fn finish_waits_for_bookkeeping_in_flight() {
        finish_waits_for_bookkeeping_in_flight_for(false);
    }

    #[test]
    fn camera_finish_waits_for_bookkeeping_in_flight() {
        finish_waits_for_bookkeeping_in_flight_for(true);
    }

    #[test]
    fn bookkeeping_that_never_returns_leaves_a_recoverable_recording() {
        bookkeeping_that_never_returns_leaves_a_recoverable_recording_for(false);
    }

    #[test]
    fn camera_bookkeeping_that_never_returns_leaves_a_recoverable_recording() {
        bookkeeping_that_never_returns_leaves_a_recoverable_recording_for(true);
    }

    #[test]
    fn finish_within_gives_up_on_stalled_bookkeeping_and_leaves_a_recoverable_recording() {
        finish_within_gives_up_on_stalled_bookkeeping_and_leaves_a_recoverable_recording_for(false);
    }

    #[test]
    fn camera_finish_within_gives_up_on_stalled_bookkeeping_and_leaves_a_recoverable_recording() {
        finish_within_gives_up_on_stalled_bookkeeping_and_leaves_a_recoverable_recording_for(true);
    }

    #[test]
    fn finish_within_waits_for_bookkeeping_that_returns_in_time() {
        finish_within_waits_for_bookkeeping_that_returns_in_time_for(false);
    }

    #[test]
    fn camera_finish_within_waits_for_bookkeeping_that_returns_in_time() {
        finish_within_waits_for_bookkeeping_that_returns_in_time_for(true);
    }

    #[test]
    fn cancelled_bookkeeping_publishes_none_of_the_segments_it_finds() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let base_path = temp.path().to_path_buf();
        let (mut encoder, rx) = libx264_encoder(&base_path, true, true, false);
        let initial_manifest = std::fs::read(base_path.join("manifest.json")).unwrap();
        let shared = background_shared(&encoder);
        let mut stalled = lock(&shared.ledger);
        let encoder = while_stalled(move || {
            queue_test_frames(&mut encoder, 0..RECORDED_FRAMES);
            encoder
        });
        assert!(m4s_names(&base_path).len() >= 3);

        shared.cancelled.store(true, Ordering::Release);
        let ledger = stalled.as_mut().unwrap();
        ledger.flush_pending_segments();
        ledger.write_in_progress_manifest();
        assert!(ledger.completed_segments.is_empty());
        drop(stalled);
        drop(encoder);

        wait_for_helper_exit(&shared);
        assert!(rx.try_iter().all(|event| event.is_init));
        assert_eq!(
            std::fs::read(base_path.join("manifest.json")).unwrap(),
            initial_manifest
        );
        assert!(!base_path.join("manifest.json.tmp").exists());
    }

    #[test]
    fn cancelled_manifest_write_publishes_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("manifest.json");
        std::fs::write(&path, b"previous").unwrap();

        atomic_write_json_unless(&path, &serde_json::json!({ "next": true }), || true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"previous");
        assert!(!temp.path().join("manifest.json.tmp").exists());

        atomic_write_json_unless(&path, &serde_json::json!({ "next": true }), || false).unwrap();
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["next"], true);
    }

    #[test]
    fn idle_background_bookkeeping_joins_on_drop() {
        ffmpeg::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let (encoder, _rx) = libx264_encoder(temp.path(), true, true, false);
        let shared = background_shared(&encoder);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while {
            let requests = lock(&shared.requests);
            requests.busy || requests.pending
        } && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(encoder);
        assert_eq!(Arc::strong_count(&shared), 1);
    }
}
