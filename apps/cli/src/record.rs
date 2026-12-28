use clap::{Args, ValueEnum};
use frameever_enc_ffmpeg::h264::VideoEncoderChoice;
use frameever_project::{
    InstantRecordingMeta, Platform, ProjectConfiguration, RecordingMeta, RecordingMetaInner,
    StudioRecordingStatus,
};
use frameever_recording::{
    CameraFeed, DoneFut, MicrophoneFeed, PipelineStoppedByUser,
    feeds::{camera, microphone},
    instant_recording,
    project_lock::ProjectLock,
    recovery::RecoveryManager,
    screen_capture::{
        AppAudioMonitor, AppAudioStatus, ScreenCaptureTarget, frame_accounting::ScreenFrameTotals,
    },
    studio_recording::{self, ActorHandle as StudioActorHandle},
};
use frameever_utils::disk_space::{
    self, DiskSpaceStatus, FinalizationKind, RecordingStorage, RecordingStorageMonitor,
};
use futures::FutureExt;
use kameo::actor::Spawn as _;
use scap_targets::{DisplayId, WindowId};
use serde::Serialize;
use std::{
    env::current_dir,
    io::IsTerminal,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::AsyncBufReadExt;
use tracing::debug;
use uuid::Uuid;

use crate::{
    OutputFormat, resolve_format,
    session::{self, ErrorCode, Session, SessionStatus, StopReason},
    write_json, write_json_line,
};

/// Recording inputs shared between the foreground recorder, the `--detach` parent, and the
/// re-exec'd background worker. Kept in one struct so the worker can be invoked with exactly the
/// flags the parent received (see [`RecordParams::to_cli_args`]).
#[derive(Args, Clone)]
pub struct RecordParams {
    #[command(flatten)]
    target: RecordTargets,
    /// Recording mode to use
    #[arg(long, value_enum, default_value_t = RecordMode::Studio)]
    mode: RecordMode,
    /// Capture from the camera with this device id (see `frameever targets cameras`)
    #[arg(long, conflicts_with = "audio")]
    camera: Option<String>,
    /// Capture from the microphone with this device name (see `frameever targets mics`)
    #[arg(long)]
    mic: Option<String>,
    /// Whether to capture system audio
    #[arg(long)]
    system_audio: bool,
    #[arg(
        long,
        help = "New '.ever' project path (defaults to <recordingId>.ever in the working directory). The path must not already exist, including an empty directory."
    )]
    path: Option<PathBuf>,
    #[arg(long, help = fps_help())]
    fps: Option<u32>,
    #[arg(long, value_name = "MBPS", help = video_bitrate_help())]
    video_bitrate: Option<f64>,
    #[arg(
        long,
        value_enum,
        default_value_t = VideoEncoderArg::Auto,
        help = "Video encoder for macOS Studio recordings: hardware keeps the hardware encoder at sizes and frame rates where auto switches to the software encoder. On Windows, hardware behaves like auto"
    )]
    video_encoder: VideoEncoderArg,
    #[arg(
        long,
        value_enum,
        requires = "window",
        conflicts_with_all = ["screen", "audio"],
        default_value_t = WindowStyle::Window,
        help = "What a --window recording shows: window is that window alone, also while other windows cover it; client excludes the system title bar and borders (Windows only, unavailable with Instant plus camera); screen is its place on the screen with whatever covers it, as is always so for --mode instant with --camera"
    )]
    window_style: WindowStyle,
    #[arg(
        long,
        value_enum,
        requires_all = ["window", "system_audio"],
        help = "Whose sound --system-audio records with --window: app is the window's program alone, all is everything playing. Follows the setting in FrameEver when left out. Windows only"
    )]
    window_audio: Option<WindowAudio>,
    #[arg(
        long,
        value_enum,
        help = "Studio quality. Without it, balanced, or compatibility on a computer with little memory"
    )]
    quality: Option<QualityArg>,
    #[arg(
        long,
        value_name = "PIXELS",
        help = "Longest side of an Instant recording's picture (640-7680, default 1920)"
    )]
    max_resolution: Option<u32>,
    #[arg(long, help = "Show clicks in an Instant recording")]
    click_highlight: bool,
    #[arg(
        long,
        help = "Draw the keys, mouse or gamepad being used into an Instant recording"
    )]
    show_input: bool,
    /// Stop automatically after N seconds
    #[arg(long)]
    duration: Option<f64>,
}

impl RecordParams {
    fn validate(&self) -> Result<(), String> {
        if let Some(path) = &self.path {
            frameever_export::validate_output_path(path)
                .map_err(|_| "Recording output must be a local file path".to_string())?;
        }
        if self.duration.is_some_and(|duration| {
            // `> u64::MAX` would panic in `Duration::from_secs_f64` (used by `wait_for_stop`).
            !duration.is_finite() || duration <= 0.0 || duration > u64::MAX as f64
        }) {
            return Err("Duration must be a positive, finite number of seconds".to_string());
        }
        if !cfg!(windows) && self.window_audio == Some(WindowAudio::App) {
            return Err("--window-audio app requires Windows".into());
        }
        if self.window_style == WindowStyle::Client {
            if !cfg!(windows) {
                return Err("--window-style client is only available on Windows".into());
            }
            if self.recording_mode() == RecordMode::Instant && self.camera.is_some() {
                return Err("--window-style client cannot capture a camera in Instant mode. Use --mode studio or omit --camera".into());
            }
        }
        if self.fps == Some(0) {
            return Err("--fps must be greater than 0".to_string());
        }
        if let Some(mbps) = self.video_bitrate {
            if self.recording_mode() != RecordMode::Studio {
                return Err("--video-bitrate only applies to Studio recordings".to_string());
            }
            if self.target.screen.is_none() && self.target.window.is_none() {
                return Err(
                    "--video-bitrate sets the screen video's bitrate; pass --screen or --window"
                        .to_string(),
                );
            }
            let (min, max) = video_bitrate_range_mbps();
            if !mbps.is_finite() || !(min..=max).contains(&mbps) {
                return Err(format!(
                    "--video-bitrate must be between {min} and {max} Mbps"
                ));
            }
        }
        if self.quality.is_some() && self.recording_mode() != RecordMode::Studio {
            return Err("--quality only applies to Studio recordings".to_string());
        }
        for (used, flag) in [
            (self.max_resolution.is_some(), "--max-resolution"),
            (self.click_highlight, "--click-highlight"),
            (self.show_input, "--show-input"),
        ] {
            if used && self.recording_mode() != RecordMode::Instant {
                return Err(format!(
                    "{flag} only applies to Instant recordings; add --mode instant"
                ));
            }
        }
        if self
            .max_resolution
            .is_some_and(|pixels| !(640..=7680).contains(&pixels))
        {
            return Err("--max-resolution must be between 640 and 7680".to_string());
        }
        if self.target.audio && self.mic.is_none() && !self.system_audio {
            return Err(format!(
                "{}; pass --mic <name> or --system-audio",
                studio_recording::AUDIO_ONLY_NEEDS_A_SOURCE
            ));
        }
        Ok(())
    }

    fn records_app_sound(&self, settings_file: &Path) -> bool {
        match self.window_audio {
            Some(audio) => audio == WindowAudio::App,
            None => frameever_utils::storage::window_audio_only(settings_file),
        }
    }

    fn window_recorded_alone(&self) -> Option<String> {
        let drops_window = self.camera.is_some() && self.recording_mode() == RecordMode::Instant;
        let window = self.target.window.as_ref()?;
        (self.window_style != WindowStyle::Screen && !drops_window).then(|| window.to_string())
    }

    fn recording_mode(&self) -> RecordMode {
        if self.target.audio {
            RecordMode::Studio
        } else {
            self.mode
        }
    }

    fn to_cli_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(id) = &self.target.screen {
            args.push("--screen".to_string());
            args.push(id.to_string());
        }
        if let Some(area) = &self.target.area {
            args.push("--area".to_string());
            args.push(area.to_string());
        }
        if let Some(id) = &self.target.window {
            args.push("--window".to_string());
            args.push(id.to_string());
            args.push("--window-style".to_string());
            args.push(value_name(self.window_style));
        }
        if let Some(audio) = self.window_audio {
            args.push("--window-audio".to_string());
            args.push(value_name(audio));
        }
        if let Some(quality) = self.quality {
            args.push("--quality".to_string());
            args.push(value_name(quality));
        }
        if let Some(pixels) = self.max_resolution {
            args.push("--max-resolution".to_string());
            args.push(pixels.to_string());
        }
        if self.click_highlight {
            args.push("--click-highlight".to_string());
        }
        if self.show_input {
            args.push("--show-input".to_string());
        }
        if self.target.audio {
            args.push("--audio".to_string());
        }
        args.push("--mode".to_string());
        args.push(self.mode.to_string());
        if let Some(camera) = &self.camera {
            args.push("--camera".to_string());
            args.push(camera.clone());
        }
        if let Some(mic) = &self.mic {
            args.push("--mic".to_string());
            args.push(mic.clone());
        }
        if self.system_audio {
            args.push("--system-audio".to_string());
        }
        if let Some(path) = &self.path {
            args.push("--path".to_string());
            args.push(path.display().to_string());
        }
        if let Some(fps) = self.fps {
            args.push("--fps".to_string());
            args.push(fps.to_string());
        }
        if let Some(mbps) = self.video_bitrate {
            args.push("--video-bitrate".to_string());
            args.push(mbps.to_string());
        }
        if self.video_encoder == VideoEncoderArg::Hardware {
            args.push("--video-encoder".to_string());
            args.push("hardware".to_string());
        }
        if let Some(duration) = self.duration {
            args.push("--duration".to_string());
            args.push(duration.to_string());
        }
        args
    }
}

fn fps_help() -> String {
    format!(
        "Maximum fps to record at, never above the display's refresh rate (Studio 1-{}, Instant 1-{})",
        frameever_recording::MAX_STUDIO_FPS,
        frameever_recording::MAX_INSTANT_FPS,
    )
}

fn video_bitrate_range_mbps() -> (f64, f64) {
    (
        f64::from(frameever_recording::MIN_STUDIO_VIDEO_BITRATE) / 1_000_000.0,
        f64::from(frameever_recording::MAX_STUDIO_VIDEO_BITRATE) / 1_000_000.0,
    )
}

fn video_bitrate_help() -> String {
    let (min, max) = video_bitrate_range_mbps();
    format!(
        "Studio screen video bitrate in Mbps ({min}-{max}), replacing the quality preset's target; the camera keeps its own"
    )
}

fn video_bitrate_bps(mbps: f64) -> u32 {
    (mbps * 1_000_000.0).round() as u32
}

pub(crate) const LOW_STORAGE_EXIT_CODE: i32 = 3;
pub(crate) const CAPTURE_FAILED_EXIT_CODE: i32 = 4;
const LOW_STORAGE_CODE: &str = "lowStorage";
const CAPTURE_FAILED_CODE: &str = "captureFailed";
const STORAGE_POLL_INTERVAL: Duration = Duration::from_secs(2);

static EARLY_STOP: AtomicU8 = AtomicU8::new(0);
static STUDIO_CAPTURE_UNCONFIRMED: AtomicBool = AtomicBool::new(false);

fn note_studio_stop(outcome: &studio_recording::StudioStopOutcome) {
    if outcome.result.is_err() && !outcome.capture_stopped {
        STUDIO_CAPTURE_UNCONFIRMED.store(true, Ordering::SeqCst);
    }
}

fn note_early_stop(reason: StopReason) {
    EARLY_STOP.store(
        match reason {
            StopReason::LowStorage => 1,
            StopReason::CaptureFailed => 2,
        },
        Ordering::SeqCst,
    );
}

fn early_stop() -> Option<StopReason> {
    match EARLY_STOP.load(Ordering::SeqCst) {
        1 => Some(StopReason::LowStorage),
        2 => Some(StopReason::CaptureFailed),
        _ => None,
    }
}

pub(crate) fn failure_exit_code() -> i32 {
    match early_stop() {
        Some(StopReason::LowStorage) => LOW_STORAGE_EXIT_CODE,
        Some(StopReason::CaptureFailed) => CAPTURE_FAILED_EXIT_CODE,
        None => 1,
    }
}

fn failure_code() -> Option<&'static str> {
    if session_error_code().is_some() || STILL_FINISHING_REPORTED.load(Ordering::SeqCst) {
        return Some(STILL_FINISHING_CODE);
    }
    early_stop_code()
}

fn early_stop_code() -> Option<&'static str> {
    early_stop().map(|reason| match reason {
        StopReason::LowStorage => LOW_STORAGE_CODE,
        StopReason::CaptureFailed => CAPTURE_FAILED_CODE,
    })
}

pub(crate) fn salvage_failed_studio(project_path: &Path) -> Result<bool, String> {
    let Ok(meta) = RecordingMeta::load_for_project(project_path) else {
        return Ok(false);
    };
    if !meta
        .studio_meta()
        .is_some_and(|studio| matches!(studio.status(), StudioRecordingStatus::Failed { .. }))
    {
        return Ok(false);
    }
    let Some(incomplete) = RecoveryManager::inspect_recording(project_path) else {
        return Ok(false);
    };
    if incomplete.recoverable_segments.is_empty() {
        return Ok(false);
    }
    if let Ok(storage) = disk_space::recording_storage(project_path, FinalizationKind::Studio)
        && !storage.can_finalize()
    {
        return Err(format!(
            "Not enough free space to recover the recording: {} MB free, about {} MB needed. Its files are kept at {}",
            mib(storage.available_bytes),
            mib(storage
                .finalization_bytes()
                .saturating_add(disk_space::RECORDING_DISK_RESERVE_BYTES / 2)),
            project_path.display()
        ));
    }
    RecoveryManager::salvage(&incomplete)
        .map(|_| true)
        .map_err(|error| {
            format!(
                "Could not recover the recording: {error}. Its files are kept at {}",
                project_path.display()
            )
        })
}

fn session_error_code() -> Option<ErrorCode> {
    #[cfg(windows)]
    if STUDIO_STILL_FINISHING.load(Ordering::SeqCst) {
        return Some(ErrorCode::StillFinishing);
    }
    None
}

const STILL_FINISHING_CODE: &str = "stillFinishing";

static STILL_FINISHING_REPORTED: AtomicBool = AtomicBool::new(false);

const STUDIO_FINISH_WAIT: Duration = Duration::from_secs(120);

const RECORD_STOP_WAIT: Duration = STUDIO_FINISH_WAIT.saturating_add(Duration::from_secs(60));

const PAUSE_POLL: Duration = Duration::from_millis(150);
const PAUSE_WAIT: Duration = Duration::from_secs(20);

const RECORD_STOP_SAVING_WAIT: Duration = studio_recording::STUDIO_SAVE_CEILING;

#[cfg(windows)]
static STUDIO_STILL_FINISHING: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
async fn wait_for_studio_finish(
    project_path: &Path,
    finished: impl Future<Output = studio_recording::StudioStopOutcome>,
    wait: Duration,
    stalled: impl Future<Output = ()>,
) -> studio_recording::StudioStopOutcome {
    let path = project_path.display();
    eprintln!(
        "Recording is still finishing; waiting up to {}s for it to save: {path}",
        wait.as_secs()
    );
    let waiting = Instant::now();
    let finished = tokio::select! {
        biased;
        finished = tokio::time::timeout(wait, finished) => finished.ok(),
        () = stalled => None,
    };
    match finished {
        Some(outcome) => {
            if outcome.result.is_ok() {
                eprintln!("Recording finished saving: {path}");
            }
            outcome
        }
        None => {
            STUDIO_STILL_FINISHING.store(true, Ordering::SeqCst);
            studio_recording::StudioStopOutcome {
                capture_stopped: false,
                result: Err(format!(
                    "Recording is still finishing after {}s. Nothing was discarded; it is recovered when it is next exported (frameever export \"{path}\") or opened in FrameEver",
                    waiting.elapsed().as_secs()
                )),
                finishing: None,
            }
        }
    }
}

#[cfg(windows)]
pub(crate) fn terminate_if_studio_still_finishing(report: impl FnOnce()) {
    use std::io::Write as _;
    if !STUDIO_STILL_FINISHING.load(Ordering::SeqCst) {
        return;
    }
    report();
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let code = failure_exit_code();
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(
            windows::Win32::System::Threading::GetCurrentProcess(),
            code as u32,
        );
    }
    std::process::exit(code);
}

fn mib(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

fn ensure_storage_to_start(path: &Path) -> Result<(), String> {
    let probe = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let available_bytes = match disk_space::free_bytes_for_path(&probe) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "Could not check free space before recording");
            return Ok(());
        }
    };
    let storage = RecordingStorage {
        available_bytes,
        recording_bytes: 0,
        finalization_copies: 3,
    };
    if storage.status() != DiskSpaceStatus::Exhausted {
        return Ok(());
    }
    note_early_stop(StopReason::LowStorage);
    Err(format!(
        "Not enough free space to record: {} MB free on the drive for {}. FrameEver keeps {} MB free so a recording can always be saved. Free up space or pass a --path on another drive",
        mib(available_bytes),
        path.display(),
        mib(disk_space::RECORDING_DISK_RESERVE_BYTES)
    ))
}

fn early_stop_message(reason: StopReason, path: &Path) -> String {
    match reason {
        StopReason::LowStorage => format!(
            "Recording stopped early because the drive is almost full. Everything captured so far was saved to {}",
            path.display()
        ),
        StopReason::CaptureFailed => format!(
            "Recording stopped early because capture failed. Everything captured before the failure was saved to {}",
            path.display()
        ),
    }
}

async fn watch_storage(
    project_path: PathBuf,
    mode: RecordMode,
    mut on_warning: impl FnMut(bool, RecordingStorage),
) {
    let kind = match mode {
        RecordMode::Studio => FinalizationKind::Studio,
        RecordMode::Instant => FinalizationKind::Instant,
    };
    let mut monitor = RecordingStorageMonitor::new(kind);
    let mut warning = false;
    let mut check_failed = false;
    loop {
        tokio::time::sleep(STORAGE_POLL_INTERVAL).await;
        let path = project_path.clone();
        let (next_monitor, result) = match tokio::task::spawn_blocking(move || {
            let result = monitor.sample(&path);
            (monitor, result)
        })
        .await
        {
            Ok(sampled) => sampled,
            Err(error) => {
                tracing::warn!(%error, "Recording storage check stopped");
                return std::future::pending().await;
            }
        };
        monitor = next_monitor;
        let storage = match result {
            Ok(storage) => {
                check_failed = false;
                storage
            }
            Err(error) => {
                if !check_failed {
                    tracing::warn!(%error, "Could not check recording storage");
                    check_failed = true;
                }
                continue;
            }
        };
        let status = storage.status();
        if let Some(low) = storage_warning_change(warning, status) {
            warning = low;
            log_storage(
                storage,
                if low {
                    "Recording storage is low; stopping soon to save the recording"
                } else {
                    "Recording storage warning cleared"
                },
            );
            on_warning(low, storage);
        }
        if status == DiskSpaceStatus::Exhausted {
            log_storage(
                storage,
                "Recording storage is low; stopping to save the recording",
            );
            return;
        }
    }
}

fn storage_warning_change(warning: bool, status: DiskSpaceStatus) -> Option<bool> {
    let low = status != DiskSpaceStatus::Ok;
    (low != warning).then_some(low)
}

fn log_storage(storage: RecordingStorage, event: &'static str) {
    tracing::warn!(
        available_bytes = storage.available_bytes,
        recording_bytes = storage.recording_bytes,
        finalization_bytes = storage.finalization_bytes(),
        "{event}"
    );
}

fn storage_event(low: bool, storage: RecordingStorage) -> RecordEvent<'static> {
    RecordEvent::Storage {
        status: if low { "low" } else { "ok" },
        available_bytes: storage.available_bytes,
        recording_bytes: storage.recording_bytes,
        reserved_bytes: storage
            .finalization_bytes()
            .saturating_add(disk_space::RECORDING_DISK_RESERVE_BYTES),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum VideoEncoderArg {
    Auto,
    Hardware,
}

impl From<VideoEncoderArg> for VideoEncoderChoice {
    fn from(value: VideoEncoderArg) -> Self {
        match value {
            VideoEncoderArg::Auto => Self::Automatic,
            VideoEncoderArg::Hardware => Self::Hardware,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum WindowStyle {
    Window,
    Client,
    Screen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum WindowAudio {
    App,
    All,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum QualityArg {
    Compatibility,
    Balanced,
    Ultra,
}

impl From<QualityArg> for frameever_recording::StudioQuality {
    fn from(value: QualityArg) -> Self {
        match value {
            QualityArg::Compatibility => Self::Compatibility,
            QualityArg::Balanced => Self::Balanced,
            QualityArg::Ultra => Self::Ultra,
        }
    }
}

fn value_name(value: impl ValueEnum) -> String {
    value
        .to_possible_value()
        .map(|value| value.get_name().to_string())
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum RecordMode {
    Studio,
    Instant,
}

impl std::fmt::Display for RecordMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Studio => f.write_str("studio"),
            Self::Instant => f.write_str("instant"),
        }
    }
}

#[derive(Args)]
pub struct RecordStart {
    #[command(flatten)]
    params: RecordParams,
    /// Record in the background and return immediately; stop later with `frameever record stop`
    #[arg(long)]
    detach: bool,
    /// Output format for status events
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

/// Hidden worker entrypoint. `frameever record start --detach` re-execs the binary as
/// `frameever record __session-run` so the recording outlives the parent process.
#[derive(Args)]
pub struct SessionRunArgs {
    #[command(flatten)]
    params: RecordParams,
    #[arg(long)]
    session_id: String,
}

#[derive(Args)]
pub struct RecordStopArgs {
    /// recordingId returned by `frameever record start --detach`
    #[arg(long)]
    id: Option<String>,
    /// The '.ever' project path of the recording to stop (alternative to --id)
    #[arg(long)]
    path: Option<PathBuf>,
    /// Seconds to wait for the recording to finalize before giving up [default: 180, or up to 600 while it is saving]
    #[arg(long)]
    timeout: Option<f64>,
    /// Output format for status events
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

impl RecordStart {
    pub async fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        match self.run_inner(format).await {
            Ok(()) => Ok(()),
            Err(error) => {
                if format == OutputFormat::Json {
                    let _ = write_json_line(&RecordEvent::Error {
                        error: &error,
                        code: failure_code(),
                    });
                }
                Err(error)
            }
        }
    }

    async fn run_inner(self, format: OutputFormat) -> Result<(), String> {
        self.params.validate()?;
        if self.detach {
            run_detached(self.params, format).await
        } else {
            run_foreground(self.params, format).await
        }
    }
}

async fn run_foreground(params: RecordParams, format: OutputFormat) -> Result<(), String> {
    let interactive = std::io::stdin().is_terminal();

    // Without --duration the recorder blocks for a stop signal. A non-interactive caller (agent, CI,
    // /dev/null stdin) hits EOF immediately and would otherwise produce a ~0s recording that exits
    // successfully. Require an explicit duration, or point them at the detached lifecycle.
    if params.duration.is_none() && !interactive {
        return Err(
            "Recording without --duration requires an interactive terminal; pass --duration <seconds>, \
             or use `frameever record start --detach` and stop it later with `frameever record stop`"
                .to_string(),
        );
    }

    let recording_id = new_recording_id();
    let target = resolve_target(&params)?;
    let path = resolve_path(&params, &recording_id)?;
    ensure_storage_to_start(&path)?;
    let (actor, app_audio) = start_recording(&params, target, path.clone()).await?;
    let path_display = path.display().to_string();

    // The recording is now writing to disk, so every path from here must finalize the actor.
    if let Err(error) = emit_record_event(
        format,
        &RecordEvent::Started {
            recording_id: &recording_id,
            pid: std::process::id(),
            path: &path_display,
        },
    ) {
        if let Ok(completed) = actor.stop().await {
            let _ = finalize_completed(completed).await;
        }
        return Err(error);
    }

    if params.duration.is_none() && interactive && format == OutputFormat::Text {
        println!("Press Enter to stop (or send SIGINT/SIGTERM)");
    }

    let storage = watch_storage(path.clone(), params.recording_mode(), |low, storage| {
        let _ = emit_record_event(format, &storage_event(low, storage));
    });
    let (completed, stop_reason) = match finalize(
        actor,
        params.duration,
        interactive,
        None,
        None,
        storage,
        |_| {},
    )
    .await
    {
        Ok(finalized) => finalized,
        Err(error) => {
            let path = salvage_after_capture_failure(params.recording_mode(), path, error).await?;
            emit_record_event(
                format,
                &RecordEvent::Stopped {
                    path: &path.display().to_string(),
                    recording_meta_exists: path.join("recording-meta.json").exists(),
                    screen_frames: None,
                    app_audio: app_audio.as_ref().map(AppAudioMonitor::status),
                    reason: Some(StopReason::CaptureFailed),
                },
            )?;
            return Err(early_stop_message(StopReason::CaptureFailed, &path));
        }
    };
    crate::automation::run_recording_finished(
        completed.project_path(),
        automation_mode(params.recording_mode()),
    )
    .await;
    emit_stopped(
        format,
        &completed,
        stop_reason,
        app_audio.as_ref().map(AppAudioMonitor::status),
    )?;
    match stop_reason {
        Some(reason) => Err(early_stop_message(reason, completed.project_path())),
        None => Ok(()),
    }
}

fn automation_mode(mode: RecordMode) -> frameever_automation::AutomationRecordingMode {
    match mode {
        RecordMode::Studio => frameever_automation::AutomationRecordingMode::Studio,
        RecordMode::Instant => frameever_automation::AutomationRecordingMode::Instant,
    }
}

async fn run_detached(params: RecordParams, format: OutputFormat) -> Result<(), String> {
    let recording_id = new_recording_id();
    let path = resolve_path(&params, &recording_id)?;
    let path = if path.is_absolute() {
        path
    } else {
        current_dir()
            .map_err(|e| format!("Could not determine current directory: {e}"))?
            .join(path)
    };

    if path.to_str().is_none() {
        return Err(
            "Detached recording paths must be valid UTF-8; choose a different path or working directory"
                .to_string(),
        );
    }

    resolve_target(&params)?;
    ensure_storage_to_start(&path)?;

    let exe = std::env::current_exe()
        .map_err(|e| format!("Could not locate the frameever executable: {e}"))?;

    let sessions_dir = session::sessions_dir()?;
    std::fs::create_dir_all(&sessions_dir)
        .map_err(|e| format!("Could not create sessions dir: {e}"))?;
    let log_path = session::log_file(&recording_id)?;
    let log = std::fs::File::create(&log_path)
        .map_err(|e| format!("Could not create session log {}: {e}", log_path.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|e| format!("Could not prepare session log: {e}"))?;

    let mut worker_params = params.clone();
    worker_params.path = Some(path.clone());

    let mut command = std::process::Command::new(&exe);
    command
        .arg("record")
        .arg("__session-run")
        .arg("--session-id")
        .arg(&recording_id)
        .args(worker_params.to_cli_args())
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));

    let child = crate::detached::spawn(&mut command)
        .map_err(|e| format!("Could not start the recording worker: {e}"))?;
    let pid = child.id();

    let session = wait_for_session_ready(&recording_id, child).await?;

    if let Err(error) = emit_record_event(
        format,
        &RecordEvent::Started {
            recording_id: &recording_id,
            pid,
            path: &session.path.display().to_string(),
        },
    ) {
        // The worker is already recording in its own process group. If we cannot hand the caller the
        // recordingId it could never stop it, so tear the recording down rather than leak an orphan.
        let _ = session::request_stop(&recording_id);
        session::terminate(&session);
        return Err(format!(
            "{error}; background recording {recording_id} was stopped because its start event could not be delivered"
        ));
    }

    Ok(())
}

async fn wait_for_session_ready(
    recording_id: &str,
    mut child: std::process::Child,
) -> Result<Session, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            // The worker has provably exited. A clean `Stopped` is success (a short `--duration` run can
            // finish before the parent's first poll); a leftover `Recording` means it died mid-recording
            // without finalizing, so fall through to the error rather than report a healthy start.
            if let Ok(session) = session::read_session(recording_id) {
                match session.status {
                    SessionStatus::Stopped => return Ok(session),
                    SessionStatus::Error => {
                        return Err(session
                            .error
                            .unwrap_or_else(|| "recording worker failed to start".to_string()));
                    }
                    SessionStatus::Recording | SessionStatus::Paused | SessionStatus::Saving
                        if session.worker_running() =>
                    {
                        return Ok(session);
                    }
                    SessionStatus::Recording | SessionStatus::Paused | SessionStatus::Saving => {}
                }
            }
            let log = session::log_file(recording_id)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            return Err(format!(
                "recording worker exited before finalizing the recording ({status}); see {log}"
            ));
        }

        if let Ok(session) = session::read_session(recording_id) {
            match session.status {
                SessionStatus::Recording
                | SessionStatus::Paused
                | SessionStatus::Saving
                | SessionStatus::Stopped => {
                    return Ok(session);
                }
                SessionStatus::Error => {
                    let _ = child.kill();
                    return Err(session
                        .error
                        .unwrap_or_else(|| "recording failed to start".to_string()));
                }
            }
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err("timed out waiting for the recording to start".to_string());
        }

        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

impl SessionRunArgs {
    pub async fn run(self) -> Result<(), String> {
        let recording_id = self.session_id;
        match session_worker(self.params, &recording_id).await {
            Ok(()) => Ok(()),
            Err(error) => {
                // Record the failure so the parent (`record start`) and `record stop` can surface it
                // instead of an opaque exit. Reuse the startedAt/path the worker may already have
                // written for the Recording session so the Error row keeps the real start time, which
                // `record status` sorts by.
                let prior = session::read_session(&recording_id).ok();
                let _ = session::write_session(&Session {
                    pid: std::process::id(),
                    pid_started_at: session::process_started_at(std::process::id()),
                    path: prior.as_ref().map(|s| s.path.clone()).unwrap_or_default(),
                    status: SessionStatus::Error,
                    started_at: prior
                        .as_ref()
                        .and_then(|s| s.started_at)
                        .or_else(session::now_unix),
                    recording_meta_exists: None,
                    error: Some(error.clone()),
                    error_code: session_error_code(),
                    stop_reason: None,
                    storage_low: prior.as_ref().is_some_and(|s| s.storage_low),
                    screen_frames: None,
                    app_audio: None,
                    window: None,
                    mode: prior.as_ref().and_then(|s| s.mode.clone()),
                    recording_id,
                });
                Err(error)
            }
        }
    }
}

async fn watch_session(
    storage: impl Future<Output = ()>,
    audio: Option<tokio::sync::watch::Receiver<AppAudioStatus>>,
    publish: impl Fn(),
) {
    let Some(mut updates) = audio else {
        return storage.await;
    };
    tokio::pin!(storage);
    loop {
        tokio::select! {
            _ = &mut storage => return,
            result = updates.changed() => {
                if result.is_err() {
                    return storage.await;
                }
                publish();
            }
        }
    }
}

async fn session_worker(params: RecordParams, recording_id: &str) -> Result<(), String> {
    let target = resolve_target(&params)?;
    let path = params
        .path
        .clone()
        .ok_or_else(|| "internal: detached worker started without --path".to_string())?;
    let (actor, app_audio) = start_recording(&params, target, path.clone()).await?;

    // Stamp the start time once; reusing it for the Stopped write keeps `startedAt` meaning the start
    // (not the stop), which `list_sessions` relies on to sort recordings newest-first.
    let started_at = session::now_unix();
    let started_ms = session::now_unix_ms();
    let audio_updates = app_audio.as_ref().map(AppAudioMonitor::subscribe);
    let recording_session = |storage_low| Session {
        recording_id: recording_id.to_string(),
        pid: std::process::id(),
        pid_started_at: session::process_started_at(std::process::id()),
        path: path.clone(),
        status: SessionStatus::Recording,
        started_at,
        recording_meta_exists: None,
        error: None,
        error_code: None,
        stop_reason: None,
        storage_low,
        screen_frames: None,
        app_audio: app_audio.as_ref().map(AppAudioMonitor::status),
        window: params.window_recorded_alone(),
        mode: Some(params.recording_mode().to_string()),
    };
    session::write_session(&recording_session(false))?;

    let stop_path = session::stop_file(recording_id)?;
    let pause_path = session::pause_file(recording_id)?;
    let storage_low = AtomicBool::new(false);
    let paused = AtomicBool::new(false);
    let clock = std::sync::Mutex::new(RecordedClock::started(started_ms));
    let publish = || {
        let current = Session {
            status: if paused.load(Ordering::SeqCst) {
                SessionStatus::Paused
            } else {
                SessionStatus::Recording
            },
            ..recording_session(storage_low.load(Ordering::SeqCst))
        };
        if let Err(error) = session::write_session(&current) {
            tracing::warn!(%error, "Could not record the state of the recording in the session");
        }
    };
    let on_pause = |now_paused: bool| {
        paused.store(now_paused, Ordering::SeqCst);
        clock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .switch(now_paused, session::now_unix_ms());
        publish();
    };
    let storage = watch_storage(path.clone(), params.recording_mode(), |low, _| {
        storage_low.store(low, Ordering::SeqCst);
        publish();
    });
    let finalized = finalize(
        actor,
        params.duration,
        false,
        Some(&stop_path),
        Some(PauseSwitch {
            file: &pause_path,
            changed: &on_pause,
        }),
        watch_session(storage, audio_updates, publish),
        |stop_reason: Option<StopReason>| {
            let saving = Session {
                status: SessionStatus::Saving,
                ..recording_session(stop_reason.is_some())
            };
            if let Err(error) = session::write_session(&saving) {
                tracing::warn!(%error, "Could not record in the session that the recording is saving");
            }
        },
    )
    .await;
    let (completed, stop_reason) = match finalized {
        Ok(finalized) => finalized,
        Err(error) => {
            let path =
                salvage_after_capture_failure(params.recording_mode(), path.clone(), error).await?;
            save_marks(recording_id, &path, &clock);
            return session::write_session(&Session {
                recording_meta_exists: Some(path.join("recording-meta.json").exists()),
                status: SessionStatus::Stopped,
                stop_reason: Some(StopReason::CaptureFailed),
                ..recording_session(false)
            });
        }
    };
    save_marks(recording_id, completed.project_path(), &clock);
    if !session::discard_requested(recording_id) {
        crate::automation::run_recording_finished(
            completed.project_path(),
            automation_mode(params.recording_mode()),
        )
        .await;
    }
    let recording_meta_exists = completed
        .project_path()
        .join("recording-meta.json")
        .exists();

    session::write_session(&Session {
        recording_id: recording_id.to_string(),
        pid: std::process::id(),
        pid_started_at: session::process_started_at(std::process::id()),
        path: completed.project_path().to_path_buf(),
        status: SessionStatus::Stopped,
        started_at,
        recording_meta_exists: Some(recording_meta_exists),
        error: None,
        error_code: None,
        stop_reason,
        storage_low: stop_reason.is_some(),
        screen_frames: completed_screen_frames(&completed).map(Into::into),
        app_audio: app_audio.as_ref().map(AppAudioMonitor::status),
        window: None,
        mode: Some(params.recording_mode().to_string()),
    })
}

struct RecordedClock {
    recorded_ms: u64,
    running_since: Option<u64>,
    spans: Vec<(u64, u64, u64)>,
}

impl RecordedClock {
    fn started(at_ms: u64) -> Self {
        Self {
            recorded_ms: 0,
            running_since: Some(at_ms),
            spans: Vec::new(),
        }
    }

    fn switch(&mut self, paused: bool, at_ms: u64) {
        match (self.running_since, paused) {
            (Some(since), true) => {
                self.spans.push((since, at_ms, self.recorded_ms));
                self.recorded_ms += at_ms.saturating_sub(since);
                self.running_since = None;
            }
            (None, false) => self.running_since = Some(at_ms),
            _ => {}
        }
    }

    fn recorded_at(&self, at_ms: u64) -> Duration {
        let open = self
            .running_since
            .map(|since| (since, u64::MAX, self.recorded_ms));
        let recorded = self
            .spans
            .iter()
            .copied()
            .chain(open)
            .take_while(|(since, ..)| *since <= at_ms)
            .last()
            .map_or(0, |(since, until, before)| {
                before + at_ms.min(until).saturating_sub(since)
            });
        Duration::from_millis(recorded)
    }
}

fn save_marks(id: &str, project: &Path, clock: &std::sync::Mutex<RecordedClock>) {
    let clock = clock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let markers: Vec<_> = session::marks(id)
        .into_iter()
        .map(|mark| frameever_utils::storage::ChapterMarker {
            recorded_at: clock.recorded_at(mark.at_ms).as_secs_f64(),
            name: mark.name,
        })
        .collect();
    if !markers.is_empty()
        && let Err(error) = frameever_utils::storage::write_chapter_markers(project, &markers)
    {
        tracing::error!(%error, "Could not save the chapter marks");
    }
}

#[derive(Args)]
pub struct RecordMarkArgs {
    #[arg(
        long,
        help = "recordingId returned by `frameever record start --detach`; may be left out while only one recording runs"
    )]
    id: Option<String>,
    #[arg(
        long,
        help = "The '.ever' project path of the recording (alternative to --id)"
    )]
    path: Option<PathBuf>,
    #[arg(long, help = "Name of the chapter")]
    name: Option<String>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

impl RecordMarkArgs {
    pub fn run(self, json: bool) -> Result<(), String> {
        let at_ms = session::now_unix_ms();
        let format = resolve_format(json, self.format);
        let result = self.mark(at_ms, format);
        if let Err(error) = &result
            && format == OutputFormat::Json
        {
            let _ = write_json_line(&RecordEvent::Error { error, code: None });
        }
        result
    }

    fn mark(self, at_ms: u64, format: OutputFormat) -> Result<(), String> {
        let session = resolve_session(self.id.as_deref(), self.path.as_deref())?;
        let id = &session.recording_id;
        if !matches!(
            session.status,
            SessionStatus::Recording | SessionStatus::Paused
        ) || !session.worker_running()
        {
            return Err(format!("recording '{id}' has already ended"));
        }
        if session.mode.as_deref() != Some("studio") {
            return Err("chapter marks need a Studio recording".to_string());
        }
        let name = self
            .name
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty());
        session::add_mark(id, &session::Mark { at_ms, name })?;
        emit_record_event(
            format,
            &RecordEvent::Marked {
                recording_id: id,
                path: &session.path.display().to_string(),
            },
        )
    }
}

#[derive(Args)]
pub struct RecordPauseArgs {
    #[arg(
        long,
        help = "recordingId returned by `frameever record start --detach`; may be left out while only one recording runs"
    )]
    id: Option<String>,
    #[arg(
        long,
        help = "The '.ever' project path of the recording (alternative to --id)"
    )]
    path: Option<PathBuf>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

impl RecordPauseArgs {
    pub async fn run(self, pause: bool, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let result = self.switch(pause, format).await;
        if let Err(error) = &result
            && format == OutputFormat::Json
        {
            let _ = write_json_line(&RecordEvent::Error { error, code: None });
        }
        result
    }

    async fn switch(self, pause: bool, format: OutputFormat) -> Result<(), String> {
        let session = resolve_session(self.id.as_deref(), self.path.as_deref())?;
        let id = session.recording_id;
        session::request_pause(&id, pause)?;
        let deadline = Instant::now() + PAUSE_WAIT;
        loop {
            let current = session::read_session(&id)?;
            match current.status {
                SessionStatus::Recording | SessionStatus::Paused if !current.worker_running() => {
                    return Err("the recording process is not running".to_string());
                }
                SessionStatus::Paused | SessionStatus::Recording => {
                    if (current.status == SessionStatus::Paused) == pause {
                        let path = current.path.display().to_string();
                        return emit_record_event(
                            format,
                            &if pause {
                                RecordEvent::Paused {
                                    recording_id: &id,
                                    path: &path,
                                }
                            } else {
                                RecordEvent::Resumed {
                                    recording_id: &id,
                                    path: &path,
                                }
                            },
                        );
                    }
                }
                SessionStatus::Saving | SessionStatus::Stopped | SessionStatus::Error => {
                    return Err(format!("recording '{id}' has already ended"));
                }
            }
            let action = if pause { "pause" } else { "resume" };
            if session::pause_requested(&id)? != pause {
                return Err(format!(
                    "the recorder could not {action}; the recording is unchanged"
                ));
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "timed out waiting for recording '{id}' to {action}"
                ));
            }
            tokio::time::sleep(PAUSE_POLL).await;
        }
    }
}

impl RecordStopArgs {
    pub async fn run(self, discard: bool, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        match self.run_inner(discard, format).await {
            Ok(()) => Ok(()),
            Err(error) => {
                if format == OutputFormat::Json {
                    let _ = write_json_line(&RecordEvent::Error {
                        error: &error,
                        code: failure_code(),
                    });
                }
                Err(error)
            }
        }
    }

    async fn run_inner(self, discard: bool, format: OutputFormat) -> Result<(), String> {
        let timeout = self.timeout.map(stop_timeout).transpose()?;
        let session = resolve_session(self.id.as_deref(), self.path.as_deref())?;
        let id = session.recording_id.clone();

        let finish = |session: &Session| {
            if discard {
                discard_stopped_session(format, session)
            } else {
                finish_stopped_session(format, session)
            }
        };
        if session.status == SessionStatus::Stopped {
            return finish(&session);
        }
        if discard {
            session::request_discard(&id)?;
        }

        let requested = Instant::now();
        let deadlines = StopDeadlines::new(requested, timeout)?;
        session::request_stop(&id)?;

        loop {
            let current = session::read_session(&id).unwrap_or_else(|_| session.clone());
            match current.status {
                SessionStatus::Stopped => {
                    return finish(&current);
                }
                SessionStatus::Error => {
                    cleanup_session(&id, &current.path);
                    let (error, code) = errored_session_failure(&current);
                    if code.is_some() {
                        STILL_FINISHING_REPORTED.store(true, Ordering::SeqCst);
                    }
                    return Err(error);
                }
                SessionStatus::Recording | SessionStatus::Paused | SessionStatus::Saving => {}
            }

            if !current.worker_running() {
                if session::read_session(&id).is_ok_and(|latest| latest.status.is_final()) {
                    continue;
                }
                let recording_meta_exists = current.path.join("recording-meta.json").exists();
                if !recording_meta_exists {
                    return fail_dead_session(
                        current,
                        "recording process exited without finalizing the recording".to_string(),
                    );
                }

                if let Err(error) = crate::project::validate_project(&current.path) {
                    return fail_dead_session(current, error);
                }

                return finish(&current);
            }

            let now = Instant::now();
            if deadlines.passed(current.status, now) {
                session::terminate(&current);
                return Err(format!(
                    "timed out after {}s waiting for recording '{id}' to stop",
                    now.saturating_duration_since(requested).as_secs()
                ));
            }

            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }
}

async fn salvage_after_capture_failure(
    mode: RecordMode,
    path: PathBuf,
    error: String,
) -> Result<PathBuf, String> {
    if mode != RecordMode::Studio || STUDIO_CAPTURE_UNCONFIRMED.load(Ordering::SeqCst) {
        return Err(error);
    }
    let project = path.clone();
    match tokio::task::spawn_blocking(move || salvage_failed_studio(&project)).await {
        Ok(Ok(true)) => {
            tracing::warn!(%error, path = %path.display(), "Recording capture failed; recovered what was captured");
            note_early_stop(StopReason::CaptureFailed);
            Ok(path)
        }
        Ok(Ok(false)) => Err(error),
        Ok(Err(salvage)) => Err(format!("{error}. {salvage}")),
        Err(join) => Err(format!("{error}. Recovery task failed: {join}")),
    }
}

fn discard_stopped_session(format: OutputFormat, session: &Session) -> Result<(), String> {
    let path = &session.path;
    let recording = path.join("recording-meta.json").is_file()
        || (path.is_file() && frameever_utils::instant_file::has_video_extension(path));
    if !recording {
        return Err(format!("There is no recording at {}", path.display()));
    }
    trash::delete(path).map_err(|error| {
        format!(
            "The recording ended but could not be moved to the Recycle Bin: {error}. It is at {}",
            path.display()
        )
    })?;
    session::cleanup(&session.recording_id);
    emit_record_event(
        format,
        &RecordEvent::Discarded {
            recording_id: &session.recording_id,
            path: &path.display().to_string(),
        },
    )
}

fn finish_stopped_session(format: OutputFormat, session: &Session) -> Result<(), String> {
    emit_record_event(
        format,
        &RecordEvent::Stopped {
            path: &session.path.display().to_string(),
            recording_meta_exists: session.recording_meta_exists.unwrap_or(true),
            screen_frames: session.screen_frames.map(Into::into),
            app_audio: session.app_audio,
            reason: session.stop_reason,
        },
    )?;
    cleanup_session(&session.recording_id, &session.path);
    match session.stop_reason {
        Some(reason) => {
            note_early_stop(reason);
            Err(early_stop_message(reason, &session.path))
        }
        None => Ok(()),
    }
}

fn errored_session_failure(session: &Session) -> (String, Option<&'static str>) {
    let error = session
        .error
        .clone()
        .unwrap_or_else(|| "recording failed".to_string());
    let code = session.error_code.map(|code| match code {
        ErrorCode::StillFinishing => STILL_FINISHING_CODE,
    });
    (error, code)
}

#[derive(Clone, Copy, Debug)]
struct StopDeadlines {
    recording: Instant,
    saving: Instant,
}

impl StopDeadlines {
    fn new(requested: Instant, timeout: Option<Duration>) -> Result<Self, String> {
        let after = |wait: Duration| {
            requested
                .checked_add(wait)
                .ok_or_else(|| "--timeout is too large".to_string())
        };
        Ok(match timeout {
            Some(timeout) => {
                let at = after(timeout)?;
                Self {
                    recording: at,
                    saving: at,
                }
            }
            None => Self {
                recording: after(RECORD_STOP_WAIT)?,
                saving: after(RECORD_STOP_SAVING_WAIT)?,
            },
        })
    }

    fn passed(&self, status: SessionStatus, now: Instant) -> bool {
        now >= match status {
            SessionStatus::Saving => self.saving,
            _ => self.recording,
        }
    }
}

fn stop_timeout(timeout: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(timeout)
        .map_err(|_| "--timeout must be finite, non-negative, and representable".to_string())
}

fn cleanup_session(id: &str, project_path: &Path) {
    if let Err(error) = session::archive_log(id, project_path) {
        debug!("{error}");
    }
    session::cleanup(id);
}

fn fail_dead_session(session: Session, error: String) -> Result<(), String> {
    let _ = session::write_session(&Session {
        status: SessionStatus::Error,
        error: Some(error.clone()),
        error_code: None,
        ..session
    });
    Err(error)
}

fn resolve_session(id: Option<&str>, path: Option<&Path>) -> Result<Session, String> {
    if let Some(id) = id {
        return session::read_session(id);
    }

    let sessions = session::list_sessions()?;

    if let Some(path) = path {
        let wanted = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        return sessions
            .into_iter()
            .find(|s| {
                s.path == path
                    || std::fs::canonicalize(&s.path).is_ok_and(|resolved| resolved == wanted)
            })
            .ok_or_else(|| format!("No recording session found for path {}", path.display()));
    }

    select_active_session(sessions)
}

fn select_active_session(sessions: Vec<Session>) -> Result<Session, String> {
    let (mut active, inactive): (Vec<Session>, Vec<Session>) = sessions
        .into_iter()
        .filter(|s| !s.status.is_final())
        .partition(Session::worker_running);
    if active.is_empty() {
        active = inactive;
    }
    match active.len() {
        0 => Err(
            "No active recording sessions. Start one with `frameever record start --detach`"
                .to_string(),
        ),
        1 => Ok(active.remove(0)),
        _ => {
            let ids: Vec<&str> = active.iter().map(|s| s.recording_id.as_str()).collect();
            Err(format!(
                "Multiple active recordings; pass --id <recordingId>. Active: {ids:?}"
            ))
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionStatusRow {
    recording_id: String,
    pid: u32,
    path: PathBuf,
    status: SessionStatus,
    alive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_reason: Option<StopReason>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    storage_low: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    window_minimized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    screen_frames: Option<ScreenFrameTotals>,
    #[serde(skip_serializing_if = "Option::is_none")]
    app_audio: Option<AppAudioStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
}

fn print_capture_status(frames: Option<ScreenFrameTotals>, audio: Option<AppAudioStatus>) {
    if let Some(frames) = frames {
        println!(
            "Screen frames: {} written, {} lost of {} on screen ({:.2}%)",
            frames.written,
            frames.lost(),
            frames.displayed,
            frames.lost_pct()
        );
    }
    match audio {
        Some(AppAudioStatus::NoSamples) => println!("App audio: no samples received"),
        Some(AppAudioStatus::Silent) => println!("App audio: all samples received were silent"),
        Some(AppAudioStatus::Signal) => println!("App audio: nonzero samples received"),
        None => {}
    }
}

pub fn status(format: OutputFormat) -> Result<(), String> {
    let rows: Vec<SessionStatusRow> = session::list_sessions()?
        .into_iter()
        .map(session_status_row)
        .collect();

    match format {
        OutputFormat::Json => write_json(&rows),
        OutputFormat::Text => {
            if rows.is_empty() {
                println!("No recording sessions");
                return Ok(());
            }
            for row in &rows {
                let status = match row.status {
                    SessionStatus::Recording => "recording",
                    SessionStatus::Paused => "paused",
                    SessionStatus::Saving => "saving",
                    SessionStatus::Stopped => "stopped",
                    SessionStatus::Error => "error",
                };
                println!(
                    "{}  [{status}]  pid {}  {}",
                    row.recording_id,
                    row.pid,
                    row.path.display()
                );
                print_capture_status(row.screen_frames, row.app_audio);
                if row.window_minimized {
                    println!("  the recorded window is minimized; its picture is not updating");
                }
            }
            Ok(())
        }
    }
}

fn session_status_row(session: Session) -> SessionStatusRow {
    let alive = !session.status.is_final() && session.worker_running();
    session_status_row_with_alive(session, alive)
}

fn session_status_row_with_alive(session: Session, alive: bool) -> SessionStatusRow {
    let process_gone = !session.status.is_final() && !alive;
    let status = if process_gone {
        SessionStatus::Error
    } else {
        session.status
    };
    let error = if process_gone {
        Some("recording process is not running".to_string())
    } else {
        session.error
    };

    let window_minimized = alive
        && session
            .window
            .as_deref()
            .is_some_and(crate::targets::is_minimized);

    SessionStatusRow {
        window: session.window,
        mode: session.mode,
        window_minimized,
        screen_frames: session.screen_frames.map(Into::into),
        app_audio: session.app_audio,
        recording_id: session.recording_id,
        pid: session.pid,
        path: session.path,
        status,
        alive,
        started_at: session.started_at,
        error,
        stop_reason: session.stop_reason,
        storage_low: session.storage_low,
    }
}

enum ActorHandle {
    Studio(StudioActorHandle),
    Instant {
        actor: instant_recording::ActorHandle,
        _project_lock: ProjectLock,
    },
}

impl ActorHandle {
    fn done_fut(&self) -> DoneFut {
        match self {
            Self::Studio(actor) => actor.done_fut(),
            Self::Instant { actor, .. } => actor.done_fut(),
        }
    }

    async fn set_paused(&self, paused: bool) -> Result<(), String> {
        match (self, paused) {
            (Self::Studio(actor), true) => actor.pause().await,
            (Self::Studio(actor), false) => actor.resume().await,
            (Self::Instant { actor, .. }, true) => actor.pause().await,
            (Self::Instant { actor, .. }, false) => actor.resume().await,
        }
        .map_err(|error| format!("{error:#}"))
    }

    async fn stop(&self) -> Result<CompletedRecording, String> {
        match self {
            #[cfg(windows)]
            Self::Studio(actor) => {
                let outcome = actor.stop_with_outcome().await;
                let outcome = match outcome.finishing.clone() {
                    Some(finishing) => {
                        wait_for_studio_finish(
                            finishing.project_path(),
                            finishing.wait(),
                            STUDIO_FINISH_WAIT,
                            finishing.stalled(),
                        )
                        .await
                    }
                    None => outcome,
                };
                note_studio_stop(&outcome);
                outcome.result.map(Box::new).map(CompletedRecording::Studio)
            }
            #[cfg(not(windows))]
            Self::Studio(actor) => {
                let outcome = actor.stop_with_outcome().await;
                note_studio_stop(&outcome);
                outcome.result.map(Box::new).map(CompletedRecording::Studio)
            }
            Self::Instant { actor, .. } => actor
                .stop()
                .await
                .map(CompletedRecording::Instant)
                .map_err(|e| format!("{e:#}")),
        }
    }
}

enum CompletedRecording {
    Studio(Box<studio_recording::CompletedRecording>),
    Instant(instant_recording::CompletedRecording),
    InstantFile(PathBuf),
}

impl CompletedRecording {
    fn project_path(&self) -> &Path {
        match self {
            Self::Studio(recording) => &recording.project_path,
            Self::Instant(recording) => &recording.project_path,
            Self::InstantFile(file) => file,
        }
    }
}

fn publish_if_marked(completed: CompletedRecording) -> CompletedRecording {
    let CompletedRecording::Instant(recording) = &completed else {
        return completed;
    };
    match publish_workspace(&recording.project_path) {
        Some(file) => CompletedRecording::InstantFile(file),
        None => completed,
    }
}

fn publish_workspace(workspace: &Path) -> Option<PathBuf> {
    if !frameever_utils::instant_file::is_marked_for_publishing(workspace) {
        return None;
    }
    let name = workspace
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    match frameever_utils::instant_file::publish(
        workspace,
        &workspace.join("content/output.mp4"),
        name,
    ) {
        Ok(file) => Some(file),
        Err(error) => {
            tracing::warn!(%error, "Could not publish the Instant recording as a video file; keeping it as a project");
            None
        }
    }
}

async fn start_recording(
    params: &RecordParams,
    target: ScreenCaptureTarget,
    path: PathBuf,
) -> Result<(ActorHandle, Option<AppAudioMonitor>), String> {
    #[cfg(target_os = "macos")]
    let target_for_shareable_content = target.clone();
    let camera_only_target = matches!(target, ScreenCaptureTarget::CameraOnly);
    let settings_file = frameever_utils::storage::settings_file();
    let capture = match params.window_style {
        WindowStyle::Screen => frameever_recording::WindowCapture::Screen,
        WindowStyle::Window => frameever_recording::WindowCapture::Window,
        WindowStyle::Client => frameever_recording::WindowCapture::Client,
    };
    let app_audio = (cfg!(windows)
        && params.system_audio
        && target.window().is_some()
        && params.records_app_sound(&settings_file))
    .then(AppAudioMonitor::default);
    let mut studio_builder = studio_recording::Actor::builder(path.clone(), target.clone())
        .with_window_capture(capture)
        .with_app_audio(app_audio.clone())
        .with_system_audio(params.system_audio);
    let mut instant_builder = instant_recording::Actor::builder(path.clone(), target)
        .with_window_capture(capture)
        .with_app_audio(app_audio.clone())
        .with_click_highlight(params.click_highlight)
        .with_input_display(params.show_input.then(Default::default))
        .with_system_audio(params.system_audio);
    let mode = params.recording_mode();
    let camera_recorded =
        !(cfg!(target_os = "macos") && mode == RecordMode::Instant && !camera_only_target);

    // Feeds must be locked and attached before build(); the lock keeps the device open for the whole
    // recording, so the feed actor handle itself does not need to be retained.
    // macOS Instant recordings capture only the screen (the desktop app's camera bubble is part of
    // the screen), so a camera opened here would run for the whole recording without being recorded.
    if params.camera.is_some() && !camera_recorded {
        eprintln!(
            "warning: --camera is ignored for Instant recordings on macOS; the camera is only recorded in Studio mode"
        );
    }

    if let Some(device_id) = params.camera.as_deref().filter(|_| camera_recorded) {
        let info = frameever_camera::list_cameras()
            .find(|c| c.device_id() == device_id)
            .ok_or_else(|| {
                let available: Vec<String> = frameever_camera::list_cameras()
                    .map(|c| c.device_id().to_string())
                    .collect();
                format!(
                    "Camera with id '{device_id}' not found. Available device ids: {available:?} \
                     (see `frameever targets cameras`)"
                )
            })?;
        let id = camera::DeviceOrModelID::from_info(&info);

        let camera_feed = CameraFeed::spawn(CameraFeed::default());
        camera_feed
            .ask(camera::SetInput { id, settings: None })
            .await
            .map_err(|e| format!("Failed to set camera input: {e}"))?
            .await
            .map_err(|e| format!("Camera failed to connect: {e}"))?;
        let lock = camera_feed
            .ask(camera::Lock)
            .await
            .map_err(|e| format!("Failed to lock camera feed: {e}"))?;
        let lock = Arc::new(lock);
        studio_builder = studio_builder.with_camera_feed(lock.clone());
        instant_builder = instant_builder.with_camera_feed(lock);
    }

    if let Some(mic_name) = params.mic.as_deref() {
        let available = MicrophoneFeed::list();
        if !available.contains_key(mic_name) {
            let names: Vec<&str> = available.keys().map(String::as_str).collect();
            return Err(format!(
                "Microphone '{mic_name}' not found. Available: {names:?} (see `frameever targets mics`)"
            ));
        }

        let (error_tx, _error_rx) = flume::bounded(16);
        let mic_feed = MicrophoneFeed::spawn(MicrophoneFeed::new(error_tx));
        mic_feed
            .ask(microphone::SetInput {
                label: mic_name.to_string(),
                settings: None,
            })
            .await
            .map_err(|e| format!("Failed to set mic input: {e}"))?
            .await
            .map_err(|e| format!("Mic failed to connect: {e}"))?;
        // The stream needs a moment to warm up before locking on slower devices.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let lock = mic_feed
            .ask(microphone::Lock)
            .await
            .map_err(|e| format!("Failed to lock mic feed: {e}"))?;
        let lock = Arc::new(lock);
        studio_builder = studio_builder.with_mic_feed(lock.clone());
        instant_builder = instant_builder.with_mic_feed(lock);
    }

    let project_lock =
        prepare_recording_project(&path, mode, params.mic.is_some() || params.system_audio)?;
    if mode == RecordMode::Instant
        && let Err(error) = frameever_utils::instant_file::mark_for_publishing(&path)
    {
        tracing::warn!(%error, "Could not mark the Instant recording for publishing");
    }

    let defaults = app_defaults(&settings_file);
    let actor = match mode {
        RecordMode::Studio => {
            let mut builder = defaults.apply_to_studio_builder(studio_builder, params.fps);
            if let Some(quality) = params.quality {
                builder = builder.with_quality(quality.into());
            }
            let builder = builder
                .with_video_bitrate(params.video_bitrate.map(video_bitrate_bps))
                .with_video_encoder(params.video_encoder.into());

            builder
                .build(
                    #[cfg(target_os = "macos")]
                    Some(
                        acquire_shareable_content_for_target(&target_for_shareable_content).await?,
                    ),
                )
                .await
                .map(ActorHandle::Studio)
                .map_err(|e| e.to_string())
        }
        RecordMode::Instant => {
            let project_lock = project_lock
                .ok_or_else(|| "Instant recording project ownership is unavailable".to_string())?;
            let mut builder = instant_builder;
            builder = builder.with_max_output_size(
                params
                    .max_resolution
                    .unwrap_or(defaults.instant_mode_max_resolution),
            );
            builder = builder.with_capture_engine(defaults.capture_engine);
            if let Some(fps) = params.fps {
                builder = builder.with_max_fps(fps);
            }
            // As in the desktop app: the screen and audio tracks both start at
            // the gate's arm time, so a microphone that is ready late does not
            // move all audio early. The CLI has no start cue to wait for.
            let start_gate = frameever_recording::RecordingStartGate::new();
            builder = builder.with_start_gate(start_gate.clone());

            let actor = builder
                .build(
                    #[cfg(target_os = "macos")]
                    Some(
                        acquire_shareable_content_for_target(&target_for_shareable_content).await?,
                    ),
                )
                .await
                .map_err(|e| e.to_string())?;
            start_gate.arm();
            Ok(ActorHandle::Instant {
                actor,
                _project_lock: project_lock,
            })
        }
    }?;
    Ok((actor, app_audio))
}

#[cfg(target_os = "macos")]
async fn acquire_shareable_content_for_target(
    target: &ScreenCaptureTarget,
) -> Result<frameever_recording::SendableShareableContent, String> {
    let mut available_display_ids = Vec::new();

    for attempt in 0..3 {
        let shareable_content = read_shareable_content().await?;
        available_display_ids = shareable_content_display_ids(&shareable_content);

        if !shareable_content_missing_target_display(target, &shareable_content) {
            return Ok(shareable_content);
        }

        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    let requested_display = target
        .display()
        .map(|display| display.id().to_string())
        .unwrap_or_else(|| "none".to_string());
    Err(format!(
        "ScreenCaptureKit shareable content missing target display {requested_display}. Available display ids: {available_display_ids:?}"
    ))
}

#[cfg(target_os = "macos")]
async fn read_shareable_content() -> Result<frameever_recording::SendableShareableContent, String> {
    let content = cidre::sc::ShareableContent::current()
        .await
        .map_err(|e| format!("Failed to read shareable content: {e}"))?;
    if !content.displays().is_empty() {
        return Ok(frameever_recording::SendableShareableContent::from(content));
    }

    let process_content = cidre::sc::ShareableContent::current_process()
        .await
        .map_err(|e| format!("Failed to read current-process shareable content: {e}"))?;
    if !process_content.displays().is_empty() {
        return Ok(frameever_recording::SendableShareableContent::from(
            process_content,
        ));
    }

    Ok(frameever_recording::SendableShareableContent::from(content))
}

#[cfg(target_os = "macos")]
fn shareable_content_missing_target_display(
    target: &ScreenCaptureTarget,
    shareable_content: &frameever_recording::SendableShareableContent,
) -> bool {
    match target.display() {
        Some(display) => display
            .raw_handle()
            .as_sc(shareable_content.retained())
            .is_none(),
        None => false,
    }
}

#[cfg(target_os = "macos")]
fn shareable_content_display_ids(
    shareable_content: &frameever_recording::SendableShareableContent,
) -> Vec<String> {
    shareable_content
        .retained()
        .displays()
        .iter()
        .map(|display| display.display_id().0.to_string())
        .collect()
}

/// Wait for the stop trigger, then finalize the recording. A panic between start and stop would
/// otherwise drop the actor without writing recording-meta.json (`ActorHandle` has no `Drop`),
/// leaving an unrecoverable .ever; catch it and best-effort finalize so the recording is recoverable.
///
/// Studio recordings are fragmented while recording, so a graceful stop finalizes those fragments
/// before the `.ever` is returned.
async fn finalize(
    actor: ActorHandle,
    duration: Option<f64>,
    interactive: bool,
    stop_file: Option<&Path>,
    pause: Option<PauseSwitch<'_>>,
    storage: impl Future<Output = ()>,
    saving: impl FnOnce(Option<StopReason>),
) -> Result<(CompletedRecording, Option<StopReason>), String> {
    let (paused, pause_state) = tokio::sync::watch::channel(false);
    let outcome = std::panic::AssertUnwindSafe(async {
        finalize_after_stop_trigger(
            actor.done_fut().map(|result| match result {
                Err(error) if error.is_caused_by::<PipelineStoppedByUser>() => Ok(()),
                result => result.map_err(|error| error.to_string()),
            }),
            async {
                tokio::select! {
                    biased;
                    _ = wait_for_stop(duration, interactive, stop_file, pause_state) => None,
                    _ = storage => {
                        note_early_stop(StopReason::LowStorage);
                        Some(StopReason::LowStorage)
                    }
                    _ = follow_pauses(pause, &paused, async |pause| actor.set_paused(pause).await) => None,
                }
            },
            saving,
            async { finalize_completed(actor.stop().await?).await },
        )
        .await
    })
    .catch_unwind()
    .await;

    match outcome {
        Ok(result) => result,
        Err(_) => {
            let completed = actor
                .stop()
                .await
                .map_err(|e| format!("recording panicked; finalize failed: {e}"))?;
            let stop_reason = early_stop();
            Ok((finalize_completed(completed).await?, stop_reason))
        }
    }
}

async fn finalize_after_stop_trigger<T>(
    capture_done: impl Future<Output = Result<(), String>>,
    stop_requested: impl Future<Output = Option<StopReason>>,
    saving: impl FnOnce(Option<StopReason>),
    finalize: impl Future<Output = Result<T, String>>,
) -> Result<(T, Option<StopReason>), String> {
    let capture_result = tokio::select! {
        biased;
        result = capture_done => result.map(|()| None),
        stop_reason = stop_requested => Ok(stop_reason),
    };
    saving(capture_result.as_ref().ok().copied().flatten());
    let finalized = finalize.await;
    let stop_reason = capture_result?;
    Ok((finalized?, stop_reason))
}

async fn finalize_completed(
    mut completed: CompletedRecording,
) -> Result<CompletedRecording, String> {
    match &mut completed {
        CompletedRecording::Studio(recording) => {
            let project_path = recording.project_path.clone();
            tokio::task::spawn_blocking(move || {
                frameever_recording::recovery::RecoveryManager::remux_if_needed(&project_path)
            })
            .await
            .map_err(|e| format!("recording finalize task failed: {e}"))?
            .map_err(|e| format!("Failed to finalize recording: {e}"))?;
        }
        CompletedRecording::Instant(recording) => {
            finalize_instant_output(recording).await?;
            persist_instant_recording_meta(recording)?;
        }
        CompletedRecording::InstantFile(_) => {}
    }

    let encoder_replaced = match &completed {
        CompletedRecording::Studio(recording) => recording.screen_encoder_replaced,
        CompletedRecording::Instant(recording) => recording.screen_encoder_replaced,
        CompletedRecording::InstantFile(_) => false,
    };
    if encoder_replaced {
        eprintln!(
            "warning: the graphics card stopped encoding video during this recording; the processor encoded the rest"
        );
    }

    Ok(publish_if_marked(completed))
}

async fn finalize_instant_output(
    recording: &mut instant_recording::CompletedRecording,
) -> Result<(), String> {
    let completion = recording.clean_completion.take();
    let project_path = recording.project_path.clone();
    let output_path = project_path.join("content/output.mp4");
    let audio_dir = project_path.join("content/audio");
    if std::fs::metadata(&output_path)
        .map(|metadata| metadata.len() > 0)
        .unwrap_or(false)
        && !audio_dir.exists()
    {
        return Ok(());
    }

    let display_dir = project_path.join("content/display");
    tokio::task::spawn_blocking(move || match completion {
        Some(completion) => {
            frameever_recording::recovery::RecoveryManager::finalize_completed_instant_output(
                &display_dir,
                &audio_dir,
                &output_path,
                completion,
            )
        }
        None => frameever_recording::recovery::RecoveryManager::finalize_instant_output(
            &display_dir,
            &audio_dir,
            &output_path,
        ),
    })
    .await
    .map_err(|e| format!("instant recording finalize task failed: {e}"))?
    .map_err(|e| format!("Failed to finalize instant recording: {e}"))?;

    Ok(())
}

fn prepare_recording_project(
    path: &Path,
    mode: RecordMode,
    required_audio: bool,
) -> Result<Option<ProjectLock>, String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Failed to create recording parent directory: {error}"))?;
    }
    std::fs::create_dir(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            "Recording project already exists; choose a fresh --path".to_string()
        } else {
            format!("Failed to reserve recording project directory: {error}")
        }
    })?;
    frameever_utils::storage::stamp_format_version(path)
        .map_err(|error| format!("Failed to stamp the project format version: {error}"))?;
    if mode == RecordMode::Studio {
        return Ok(None);
    }
    let project_lock = ProjectLock::acquire(path)
        .map_err(|error| format!("Failed to reserve Instant recording ownership: {error}"))?;
    let content = path.join("content");
    std::fs::create_dir(&content)
        .map_err(|error| format!("Failed to create recording content directory: {error}"))?;
    if required_audio {
        // Recovery treats this directory as required-audio intent, even before audio setup succeeds.
        std::fs::create_dir(content.join("audio"))
            .map_err(|error| format!("Failed to preserve recording audio requirement: {error}"))?;
    }

    RecordingMeta {
        platform: Some(Platform::default()),
        project_path: path.to_path_buf(),
        pretty_name: path
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(frameever_utils::brand::DEFAULT_RECORDING_NAME)
            .to_string(),
        inner: RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true }),
    }
    .save_for_project()
    .map_err(|error| format!("Failed to save initial instant recording meta: {error}"))?;
    Ok(Some(project_lock))
}

fn persist_instant_recording_meta(
    recording: &instant_recording::CompletedRecording,
) -> Result<(), String> {
    let pretty_name = recording
        .project_path
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(frameever_utils::brand::DEFAULT_RECORDING_NAME)
        .to_string();
    let meta = match &recording.meta {
        InstantRecordingMeta::Complete { .. } => recording.meta.clone(),
        InstantRecordingMeta::InProgress { .. } => InstantRecordingMeta::Failed {
            error: "instant recording stopped before completion".to_string(),
        },
        InstantRecordingMeta::Failed { .. } => recording.meta.clone(),
    };

    RecordingMeta {
        platform: Some(Platform::default()),
        project_path: recording.project_path.clone(),
        pretty_name,
        inner: RecordingMetaInner::Instant(meta),
    }
    .save_for_project()
    .map_err(|e| format!("Failed to save instant recording meta: {e}"))?;

    ProjectConfiguration::default()
        .write(&recording.project_path)
        .map_err(|e| format!("Failed to save instant project config: {e}"))
}

fn screen_stopped_updating_warning(at: Duration) -> String {
    let seconds = at.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let time = if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };
    format!(
        "warning: the graphics driver stopped or restarted during this recording; the picture stops changing at {time}, sound is complete"
    )
}

fn emit_stopped(
    format: OutputFormat,
    completed: &CompletedRecording,
    reason: Option<StopReason>,
    app_audio: Option<AppAudioStatus>,
) -> Result<(), String> {
    if let CompletedRecording::Studio(recording) = completed
        && let Some(at) = recording.screen_stopped_updating_at
    {
        eprintln!("{}", screen_stopped_updating_warning(at));
    }
    let recording_meta_exists = completed
        .project_path()
        .join("recording-meta.json")
        .exists();
    emit_record_event(
        format,
        &RecordEvent::Stopped {
            path: &completed.project_path().display().to_string(),
            recording_meta_exists,
            screen_frames: completed_screen_frames(completed),
            app_audio,
            reason,
        },
    )
}

fn completed_screen_frames(completed: &CompletedRecording) -> Option<ScreenFrameTotals> {
    match completed {
        CompletedRecording::Studio(recording) => recording.screen_frames,
        CompletedRecording::Instant(_) | CompletedRecording::InstantFile(_) => None,
    }
}

fn new_recording_id() -> String {
    Uuid::new_v4().simple().to_string()[..12].to_string()
}

fn resolve_path(params: &RecordParams, recording_id: &str) -> Result<PathBuf, String> {
    match &params.path {
        Some(path) => Ok(path.clone()),
        None => current_dir()
            .map_err(|e| format!("Could not determine current directory: {e}"))
            .map(|dir| dir.join(frameever_utils::storage::project_dir_name(recording_id))),
    }
}

fn resolve_target(params: &RecordParams) -> Result<ScreenCaptureTarget, String> {
    if params.target.audio {
        return Ok(ScreenCaptureTarget::AudioOnly);
    }
    match (&params.target.screen, &params.target.window) {
        (Some(id), _) => frameever_recording::screen_capture::list_displays()
            .into_iter()
            .find(|s| &s.0.id == id)
            .map(|(s, _)| crate::area::on_screen(s.id, params.target.area))
            .ok_or_else(|| {
                let available: Vec<String> = frameever_recording::screen_capture::list_displays()
                    .into_iter()
                    .map(|(s, _)| s.id.to_string())
                    .collect();
                format!(
                    "Screen with id '{id}' not found. Available screen ids: {available:?} \
                     (see `frameever targets screens`)"
                )
            })?,
        (_, Some(id)) => crate::targets::window_to_capture(id),
        _ => Err(
            "No target specified; pass --screen <id>, --window <id> or --audio (see `frameever targets`)"
                .to_string(),
        ),
    }
}

/// Block until the recording should stop: the duration elapses, the user presses Enter (interactive
/// only), the process receives SIGINT/SIGTERM, or a detached worker's stop file appears. Every branch
/// resolves so the caller can finalize the recording gracefully instead of being killed mid-write.
async fn wait_for_stop(
    duration: Option<f64>,
    interactive: bool,
    stop_file: Option<&Path>,
    paused: tokio::sync::watch::Receiver<bool>,
) {
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();

    tokio::select! {
        _ = async {
            match duration {
                Some(d) => recorded_for(Duration::from_secs_f64(d), paused).await,
                None => std::future::pending::<()>().await,
            }
        } => {}
        _ = async {
            if duration.is_none() && interactive {
                let _ = tokio::io::BufReader::new(tokio::io::stdin())
                    .read_line(&mut String::new())
                    .await;
            } else {
                std::future::pending::<()>().await;
            }
        } => {}
        _ = tokio::signal::ctrl_c() => {}
        _ = async {
            #[cfg(unix)]
            if let Some(term) = term.as_mut() {
                term.recv().await;
                return;
            }
            std::future::pending::<()>().await;
        } => {}
        _ = async {
            match stop_file {
                Some(path) => loop {
                    if session::stop_requested(path) {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(150)).await;
                },
                None => std::future::pending::<()>().await,
            }
        } => {}
    }
}

async fn recorded_for(total: Duration, mut paused: tokio::sync::watch::Receiver<bool>) {
    let mut left = total;
    while paused.wait_for(|paused| !paused).await.is_ok() {
        let running = tokio::time::Instant::now();
        tokio::select! {
            _ = tokio::time::sleep(left) => return,
            changed = paused.wait_for(|paused| *paused) => {
                if changed.is_err() {
                    break;
                }
            }
        }
        left = left.saturating_sub(running.elapsed());
    }
    tokio::time::sleep(left).await;
}

struct PauseSwitch<'a> {
    file: &'a Path,
    changed: &'a (dyn Fn(bool) + Sync),
}

async fn follow_pauses(
    switch: Option<PauseSwitch<'_>>,
    paused: &tokio::sync::watch::Sender<bool>,
    set_paused: impl AsyncFn(bool) -> Result<(), String>,
) {
    let Some(switch) = switch else {
        return std::future::pending().await;
    };
    loop {
        tokio::time::sleep(PAUSE_POLL).await;
        let wanted = switch.file.exists();
        if wanted == *paused.borrow() {
            continue;
        }
        match set_paused(wanted).await {
            Ok(()) => {
                paused.send_replace(wanted);
                (switch.changed)(wanted);
            }
            Err(error) => {
                tracing::warn!(%error, wanted, "Could not pause or resume the recording");
                let _ = if wanted {
                    std::fs::remove_file(switch.file)
                } else {
                    std::fs::write(switch.file, b"")
                };
            }
        }
    }
}

#[derive(Args, Clone)]
struct RecordTargets {
    /// ID of the screen to capture
    #[arg(long, group = "target")]
    screen: Option<DisplayId>,
    #[arg(long, requires = "screen", conflicts_with_all = ["window", "audio"], allow_hyphen_values = true, value_name = "X,Y,WIDTH,HEIGHT", help = crate::area::HELP)]
    area: Option<crate::area::Area>,
    /// ID of the window to capture
    #[arg(long, group = "target")]
    window: Option<WindowId>,
    #[arg(
        long,
        group = "target",
        help = "Record only the microphone and system audio, with no screen or camera, as a Studio project"
    )]
    audio: bool,
}

// `rename_all` only renames the variant tags (started/stopped/error); `rename_all_fields` is what
// camelCases the fields inside each variant (recordingId, recordingMetaExists) — without it they leak
// as snake_case and break the camelCase contract the rest of the CLI and the docs promise.
#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum RecordEvent<'a> {
    Started {
        recording_id: &'a str,
        pid: u32,
        path: &'a str,
    },
    Paused {
        recording_id: &'a str,
        path: &'a str,
    },
    Resumed {
        recording_id: &'a str,
        path: &'a str,
    },
    Marked {
        recording_id: &'a str,
        path: &'a str,
    },
    Discarded {
        recording_id: &'a str,
        path: &'a str,
    },
    Stopped {
        path: &'a str,
        recording_meta_exists: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        screen_frames: Option<ScreenFrameTotals>,
        #[serde(skip_serializing_if = "Option::is_none")]
        app_audio: Option<AppAudioStatus>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<StopReason>,
    },
    Storage {
        status: &'static str,
        available_bytes: u64,
        recording_bytes: u64,
        reserved_bytes: u64,
    },
    Error {
        error: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<&'static str>,
    },
}

fn emit_record_event(format: OutputFormat, event: &RecordEvent<'_>) -> Result<(), String> {
    match format {
        OutputFormat::Text => {
            match event {
                RecordEvent::Started {
                    recording_id,
                    pid,
                    path,
                } => println!("Recording started: {path} (id {recording_id}, pid {pid})"),
                RecordEvent::Paused { recording_id, path } => {
                    println!("Recording paused: {path} (id {recording_id})");
                }
                RecordEvent::Resumed { recording_id, path } => {
                    println!("Recording resumed: {path} (id {recording_id})");
                }
                RecordEvent::Marked { recording_id, path } => {
                    println!("Chapter mark added: {path} (id {recording_id})");
                }
                RecordEvent::Discarded { recording_id, path } => {
                    println!("Recording moved to the Recycle Bin: {path} (id {recording_id})");
                }
                RecordEvent::Stopped {
                    path,
                    recording_meta_exists,
                    screen_frames,
                    app_audio,
                    ..
                } => {
                    println!("Recording stopped: {path}");
                    if !recording_meta_exists {
                        println!("warning: recording-meta.json was not written");
                    }
                    print_capture_status(*screen_frames, *app_audio);
                }
                RecordEvent::Storage {
                    status,
                    available_bytes,
                    ..
                } => {
                    if *status == "low" {
                        println!(
                            "warning: the drive is almost full ({} MB free); the recording will stop by itself before it runs out",
                            mib(*available_bytes)
                        );
                    } else {
                        println!("Drive space recovered ({} MB free)", mib(*available_bytes));
                    }
                }
                RecordEvent::Error { error, .. } => println!("Recording error: {error}"),
            }
            Ok(())
        }
        OutputFormat::Json => write_json_line(event),
    }
}

fn app_defaults(settings_file: &Path) -> frameever_recording::RecordingDefaults {
    frameever_recording::RecordingDefaults {
        capture_keyboard_events: frameever_utils::storage::records_input(settings_file),
        capture_engine: frameever_recording::capture_engine::CaptureEngine::from_classic_setting(
            frameever_utils::storage::classic_capture(settings_file),
        ),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_worker_receives_the_video_encoder_choice() {
        #[derive(clap::Parser)]
        struct Record {
            #[command(flatten)]
            params: RecordParams,
        }
        for (flag, choice) in [
            (None, VideoEncoderArg::Auto),
            (Some("auto"), VideoEncoderArg::Auto),
            (Some("hardware"), VideoEncoderArg::Hardware),
        ] {
            let args = flag.map(|flag| vec!["--video-encoder".to_string(), flag.to_string()]);
            let parsed = <Record as clap::Parser>::try_parse_from(
                std::iter::once("record".to_string()).chain(args.unwrap_or_default()),
            )
            .unwrap()
            .params;
            assert_eq!(parsed.video_encoder, choice);
            let forwarded = <Record as clap::Parser>::try_parse_from(
                std::iter::once("record".to_string()).chain(parsed.to_cli_args()),
            )
            .unwrap()
            .params;
            assert_eq!(forwarded.video_encoder, choice, "{flag:?}");
        }
    }

    fn parsed(args: &[&str]) -> Result<RecordParams, clap::Error> {
        #[derive(clap::Parser)]
        struct Record {
            #[command(flatten)]
            params: RecordParams,
        }
        <Record as clap::Parser>::try_parse_from(
            std::iter::once("record").chain(args.iter().copied()),
        )
        .map(|record| record.params)
    }

    fn forwarded(params: &RecordParams) -> RecordParams {
        let args = params.to_cli_args();
        parsed(&args.iter().map(String::as_str).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn a_window_recording_shows_the_window_alone_and_follows_the_apps_sound_setting() {
        let folder = tempfile::tempdir().unwrap();
        let settings = folder.path().join("settings.json");
        let params = parsed(&["--window", "7", "--system-audio"]).unwrap();
        assert_eq!(params.window_style, WindowStyle::Window);
        assert!(!params.records_app_sound(&settings));
        std::fs::write(
            &settings,
            r#"{"general_settings":{"windowAudioOnly":true}}"#,
        )
        .unwrap();
        assert!(params.records_app_sound(&settings));
        let all = parsed(&["--window", "7", "--system-audio", "--window-audio", "all"]).unwrap();
        assert!(!all.records_app_sound(&settings));
        std::fs::write(
            &settings,
            r#"{"general_settings":{"windowAudioOnly":false}}"#,
        )
        .unwrap();
        assert!(!params.records_app_sound(&settings));
        let app = parsed(&["--window", "7", "--system-audio", "--window-audio", "app"]).unwrap();
        assert!(app.records_app_sound(&settings));
    }

    #[test]
    fn window_game_example_in_the_record_guide_preserves_scope_and_fps() {
        let example = include_str!("../guide/record.md")
            .lines()
            .find_map(|line| line.strip_prefix("frameever record start --window <id> "))
            .expect("a game recording example");
        let args = example.strip_suffix(" --detach --json").unwrap();
        let mut flags = vec!["--window", "7"];
        flags.extend(args.split_whitespace());
        let params = forwarded(&parsed(&flags).unwrap());
        assert_eq!(params.window_style, WindowStyle::Client);
        assert_eq!(params.window_audio, None);
        assert!(params.system_audio);
        assert!(params.mic.is_none() && params.camera.is_none());
        assert_eq!(params.fps, Some(60));
        assert_eq!(params.recording_mode(), RecordMode::Studio);
        assert_eq!(params.validate().is_ok(), cfg!(windows));
    }

    #[test]
    fn window_client_area_survives_detach_without_switching_to_display_capture() {
        let args = ["--window", "7", "--window-style", "client"];
        let params = forwarded(&parsed(&args).unwrap());
        assert_eq!(params.window_style, WindowStyle::Client);
        assert_eq!(params.window_recorded_alone().as_deref(), Some("7"));
        assert_eq!(params.validate().is_ok(), cfg!(windows));
        let instant = forwarded(&parsed(&[&args[..], &["--mode", "instant"]].concat()).unwrap());
        assert_eq!(instant.validate().is_ok(), cfg!(windows));
        assert_eq!(instant.window_recorded_alone().as_deref(), Some("7"));
        let camera =
            parsed(&[&args[..], &["--mode", "instant", "--camera", "c"]].concat()).unwrap();
        assert!(
            camera
                .validate()
                .unwrap_err()
                .contains("--window-style client")
        );
        assert!(parsed(&["--screen", "1", "--window-style", "client"]).is_err());
    }

    #[test]
    fn only_a_window_recorded_alone_can_freeze_when_minimized() {
        let alone = |args: &[&str]| forwarded(&parsed(args).unwrap()).window_recorded_alone();
        assert_eq!(alone(&["--window", "7"]), Some("7".to_string()));
        assert_eq!(alone(&["--window", "7", "--window-style", "screen"]), None);
        assert_eq!(
            alone(&["--window", "7", "--camera", "c", "--mode", "instant"]),
            None
        );
        assert_eq!(
            alone(&["--window", "7", "--camera", "c"]),
            Some("7".to_string())
        );
        assert_eq!(alone(&["--screen", "1"]), None);
    }

    #[test]
    fn the_background_recorder_receives_every_window_and_picture_choice() {
        let params = forwarded(
            &parsed(&[
                "--window",
                "7",
                "--window-style",
                "screen",
                "--system-audio",
                "--window-audio",
                "all",
                "--mode",
                "instant",
                "--max-resolution",
                "2560",
                "--click-highlight",
                "--show-input",
            ])
            .unwrap(),
        );
        assert!(params.validate().is_ok());
        assert_eq!(params.window_style, WindowStyle::Screen);
        assert_eq!(params.window_audio, Some(WindowAudio::All));
        assert_eq!(params.max_resolution, Some(2560));
        assert!(params.click_highlight && params.show_input);
        let ultra = forwarded(&parsed(&["--screen", "1", "--quality", "ultra"]).unwrap());
        assert_eq!(ultra.quality, Some(QualityArg::Ultra));
        assert!(ultra.validate().is_ok());
    }

    #[test]
    fn a_chapter_mark_lands_at_the_recorded_time_with_pauses_left_out() {
        let mut clock = RecordedClock::started(1_000);
        clock.switch(true, 5_000);
        clock.switch(false, 65_000);
        let at = |ms| clock.recorded_at(ms).as_millis();
        assert_eq!(at(3_000), 2_000);
        assert_eq!(at(30_000), 4_000);
        assert_eq!(at(66_000), 5_000);
        assert_eq!(at(500), 0);
    }

    #[test]
    fn choices_that_would_do_nothing_are_refused() {
        assert!(parsed(&["--screen", "1", "--window-style", "window"]).is_err());
        assert!(parsed(&["--window", "7", "--window-audio", "app"]).is_err());
        for args in [
            &["--screen", "1", "--show-input"][..],
            &["--screen", "1", "--click-highlight"],
            &["--screen", "1", "--max-resolution", "1280"],
            &["--screen", "1", "--mode", "instant", "--quality", "ultra"],
            &[
                "--screen",
                "1",
                "--mode",
                "instant",
                "--max-resolution",
                "10",
            ],
        ] {
            assert!(parsed(args).unwrap().validate().is_err(), "{args:?}");
        }
    }

    #[test]
    fn screen_stop_warning_names_the_time_on_the_recording() {
        assert_eq!(
            screen_stopped_updating_warning(Duration::from_millis(20_900)),
            "warning: the graphics driver stopped or restarted during this recording; the picture stops changing at 0:20, sound is complete"
        );
        assert!(
            screen_stopped_updating_warning(Duration::from_secs(3_725)).contains(" at 1:02:05,")
        );
    }

    fn camera_only_params(mode: RecordMode, path: PathBuf, mic: Option<String>) -> RecordParams {
        RecordParams {
            target: RecordTargets {
                area: None,
                screen: None,
                window: None,
                audio: false,
            },
            mode,
            camera: None,
            mic,
            system_audio: false,
            path: Some(path),
            fps: None,
            video_bitrate: None,
            video_encoder: VideoEncoderArg::Auto,
            window_style: WindowStyle::Window,
            window_audio: None,
            quality: None,
            max_resolution: None,
            click_highlight: false,
            show_input: false,
            duration: Some(1.0),
        }
    }

    fn screen_params(mode: RecordMode, video_bitrate: Option<f64>) -> RecordParams {
        RecordParams {
            target: RecordTargets {
                area: None,
                screen: Some("1".parse().unwrap()),
                window: None,
                audio: false,
            },
            video_bitrate,
            path: None,
            ..camera_only_params(mode, PathBuf::new(), None)
        }
    }

    #[test]
    fn video_bitrate_is_rejected_when_there_is_no_screen_video() {
        let camera_only = RecordParams {
            video_bitrate: Some(30.0),
            path: None,
            ..camera_only_params(RecordMode::Studio, PathBuf::new(), None)
        };
        let audio_only = RecordParams {
            target: RecordTargets {
                area: None,
                screen: None,
                window: None,
                audio: true,
            },
            system_audio: true,
            ..camera_only.clone()
        };
        for params in [camera_only, audio_only] {
            let error = params.validate().unwrap_err();
            assert!(error.contains("--video-bitrate"), "{error}");
            assert!(error.contains("--screen or --window"), "{error}");
        }
    }

    #[test]
    fn video_bitrate_is_validated_and_forwarded_for_studio_only() {
        assert!(screen_params(RecordMode::Studio, None).validate().is_ok());
        for mbps in [2.0, 12.5, 30.0, 400.0] {
            let params = screen_params(RecordMode::Studio, Some(mbps));
            assert!(params.validate().is_ok(), "{mbps}");
            let args = params.to_cli_args();
            let flag = args
                .iter()
                .position(|arg| arg == "--video-bitrate")
                .unwrap();
            assert_eq!(args[flag + 1].parse::<f64>().unwrap(), mbps);
        }
        for mbps in [0.0, 1.9, 400.5, f64::NAN, f64::INFINITY] {
            let error = screen_params(RecordMode::Studio, Some(mbps))
                .validate()
                .unwrap_err();
            assert!(error.contains("between 2 and 400 Mbps"), "{mbps}: {error}");
        }
        let instant = screen_params(RecordMode::Instant, Some(30.0)).validate();
        assert!(instant.unwrap_err().contains("Studio"));
        assert!(
            !screen_params(RecordMode::Studio, None)
                .to_cli_args()
                .contains(&"--video-bitrate".to_string())
        );
        assert_eq!(video_bitrate_bps(12.5), 12_500_000);
        assert_eq!(video_bitrate_bps(400.0), 400_000_000);
    }

    #[test]
    fn fps_help_names_the_platform_ceilings() {
        let ceiling = if cfg!(target_os = "macos") { 240 } else { 120 };
        let help = fps_help();
        assert!(help.contains(&format!("Studio 1-{ceiling}")), "{help}");
        assert!(help.contains("Instant 1-120"), "{help}");
    }

    #[test]
    fn stop_timeout_accepts_zero_and_rejects_invalid_timeouts() {
        assert_eq!(stop_timeout(0.0).unwrap(), Duration::ZERO);
        assert_eq!(stop_timeout(1.5).unwrap(), Duration::from_millis(1500));
        for timeout in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
            assert!(stop_timeout(timeout).is_err(), "timeout: {timeout}");
        }
    }

    #[test]
    fn record_stop_waits_past_the_detached_recordings_own_finish_wait_by_default() {
        #[derive(clap::Parser)]
        struct Stop {
            #[command(flatten)]
            args: RecordStopArgs,
        }
        let args = <Stop as clap::Parser>::try_parse_from(["stop"])
            .unwrap()
            .args;
        let requested = Instant::now();
        let timeout = args.timeout.map(stop_timeout).transpose().unwrap();
        let deadlines = StopDeadlines::new(requested, timeout).unwrap();
        assert!(!deadlines.passed(
            SessionStatus::Recording,
            requested + STUDIO_FINISH_WAIT + Duration::from_secs(30)
        ));
    }

    #[test]
    fn record_stop_keeps_waiting_for_a_recording_that_is_saving_up_to_its_save_ceiling() {
        let requested = Instant::now();
        let deadlines = StopDeadlines::new(requested, None).unwrap();
        let past_the_default = requested + RECORD_STOP_WAIT;
        assert!(deadlines.passed(SessionStatus::Recording, past_the_default));
        assert!(!deadlines.passed(SessionStatus::Saving, past_the_default));
        assert!(!deadlines.passed(
            SessionStatus::Saving,
            requested
                + studio_recording::STUDIO_SAVE_CEILING.saturating_sub(Duration::from_secs(1))
        ));
        assert!(deadlines.passed(
            SessionStatus::Saving,
            requested + studio_recording::STUDIO_SAVE_CEILING
        ));
    }

    #[test]
    fn an_explicit_record_stop_timeout_also_ends_a_recording_that_is_saving() {
        let requested = Instant::now();
        let deadlines = StopDeadlines::new(requested, Some(Duration::from_secs(30))).unwrap();
        assert!(!deadlines.passed(SessionStatus::Saving, requested + Duration::from_secs(29)));
        assert!(deadlines.passed(SessionStatus::Saving, requested + Duration::from_secs(30)));
    }

    #[tokio::test]
    async fn invalid_stop_timeout_is_rejected_before_session_lookup() {
        let args = RecordStopArgs {
            id: Some(format!("missing-{}", Uuid::new_v4())),
            path: None,
            timeout: Some(-1.0),
            format: OutputFormat::Text,
        };
        let error = args.run_inner(false, OutputFormat::Text).await.unwrap_err();
        assert!(error.contains("--timeout"), "{error}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn detached_recording_rejects_non_utf8_path_before_starting() {
        use std::os::windows::ffi::OsStringExt;

        let root = tempfile::tempdir().unwrap();
        let mut name: Vec<u16> = "capture-".encode_utf16().collect();
        name.push(0xD800);
        name.extend(".ever".encode_utf16());
        let path = root.path().join(std::ffi::OsString::from_wide(&name));
        let mut params = camera_only_params(RecordMode::Studio, path.clone(), None);
        params.duration = None;

        let error = run_detached(params.clone(), OutputFormat::Text)
            .await
            .unwrap_err();
        assert!(error.contains("valid UTF-8"), "{error}");
        assert!(!path.exists());

        params.path = Some(root.path().join("capture-记录.ever"));
        let error = run_detached(params, OutputFormat::Text).await.unwrap_err();
        assert!(error.contains("No target specified"), "{error}");
    }

    #[tokio::test]
    async fn invalid_microphone_does_not_reserve_recording_path() {
        let root = tempfile::tempdir().unwrap();
        for mode in [RecordMode::Studio, RecordMode::Instant] {
            let path = root.path().join(format!("{mode}.ever"));
            let params = camera_only_params(
                mode,
                path.clone(),
                Some(format!("missing-microphone-{}", Uuid::new_v4())),
            );

            for _ in 0..2 {
                let error = start_recording(&params, ScreenCaptureTarget::CameraOnly, path.clone())
                    .await
                    .err()
                    .unwrap();
                assert!(error.contains("Microphone 'missing-microphone-"), "{error}");
                assert!(
                    !path.exists(),
                    "failed {mode} startup reserved {}",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn storage_warning_is_reported_once_and_before_a_stop() {
        assert_eq!(storage_warning_change(false, DiskSpaceStatus::Ok), None);
        assert_eq!(
            storage_warning_change(false, DiskSpaceStatus::Low),
            Some(true)
        );
        assert_eq!(storage_warning_change(true, DiskSpaceStatus::Low), None);
        assert_eq!(
            storage_warning_change(false, DiskSpaceStatus::Exhausted),
            Some(true)
        );
        assert_eq!(
            storage_warning_change(true, DiskSpaceStatus::Exhausted),
            None
        );
        assert_eq!(
            storage_warning_change(true, DiskSpaceStatus::Ok),
            Some(false)
        );
    }

    #[test]
    fn a_detached_recording_still_finishing_reaches_record_stop_with_its_code() {
        let errored = Session {
            mode: None,
            window: None,
            recording_id: "abc".to_string(),
            pid: 123,
            pid_started_at: None,
            path: PathBuf::from("late.ever"),
            status: SessionStatus::Error,
            started_at: Some(1),
            recording_meta_exists: None,
            error: Some("Recording is still finishing after 120s.".to_string()),
            error_code: Some(ErrorCode::StillFinishing),
            stop_reason: None,
            storage_low: false,
            screen_frames: None,
            app_audio: None,
        };
        let json = serde_json::to_value(&errored).unwrap();
        assert_eq!(json["errorCode"], "stillFinishing");
        let loaded: Session = serde_json::from_value(json).unwrap();
        assert_eq!(
            errored_session_failure(&loaded),
            (
                "Recording is still finishing after 120s.".to_string(),
                Some(STILL_FINISHING_CODE)
            )
        );

        let failed = Session {
            error: None,
            error_code: None,
            ..loaded
        };
        assert_eq!(
            errored_session_failure(&failed),
            ("recording failed".to_string(), None)
        );
    }

    #[tokio::test]
    async fn app_audio_changes_publish_status_without_triggering_a_storage_stop() {
        let (tx, rx) = tokio::sync::watch::channel(AppAudioStatus::NoSamples);
        let (send_stop, stop) = tokio::sync::oneshot::channel();
        let statuses = std::cell::RefCell::new(Vec::new());
        let observer = rx.clone();
        let monitor = watch_session(async { stop.await.unwrap() }, Some(rx), || {
            statuses.borrow_mut().push(*observer.borrow());
        });
        tokio::pin!(monitor);
        for state in [AppAudioStatus::Silent, AppAudioStatus::Signal] {
            tx.send_replace(state);
            assert!(futures::poll!(&mut monitor).is_pending());
        }
        drop(tx);
        assert!(futures::poll!(&mut monitor).is_pending());
        send_stop.send(()).unwrap();
        assert!(futures::poll!(&mut monitor).is_ready());
        assert_eq!(
            statuses.borrow().as_slice(),
            &[AppAudioStatus::Silent, AppAudioStatus::Signal]
        );
    }

    #[test]
    fn a_detached_recording_carries_its_screen_frames_to_record_stop() {
        let totals = ScreenFrameTotals {
            displayed: 2400,
            written: 2390,
            lost_in_capture: 10,
            ..Default::default()
        };
        let stopped = Session {
            mode: None,
            window: None,
            recording_id: "abc".to_string(),
            pid: 123,
            pid_started_at: None,
            path: PathBuf::from("frames.ever"),
            status: SessionStatus::Stopped,
            started_at: Some(1),
            recording_meta_exists: Some(true),
            error: None,
            error_code: None,
            stop_reason: None,
            storage_low: false,
            screen_frames: Some(totals.into()),
            app_audio: Some(AppAudioStatus::Silent),
        };
        let json = serde_json::to_value(&stopped).unwrap();
        assert_eq!(json["screenFrames"]["displayed"], 2400);
        assert_eq!(json["screenFrames"]["lostInCapture"], 10);
        let loaded: Session = serde_json::from_value(json).unwrap();
        let status = serde_json::to_value(session_status_row(loaded.clone())).unwrap();
        assert_eq!(status["screenFrames"]["lostInCapture"], 10);
        assert_eq!(status["appAudio"], "silent");
        assert_eq!(
            loaded.screen_frames.map(ScreenFrameTotals::from),
            Some(totals)
        );

        let older: Session = serde_json::from_value(serde_json::json!({
            "recordingId": "abc",
            "pid": 1,
            "path": "p",
            "status": "stopped",
        }))
        .unwrap();
        assert!(older.screen_frames.is_none());
        assert!(
            serde_json::to_value(session_status_row(older))
                .unwrap()
                .get("screenFrames")
                .is_none()
        );
    }

    #[test]
    fn low_storage_session_round_trips_and_older_sessions_still_load() {
        let stopped = Session {
            mode: None,
            window: None,
            recording_id: "abc".to_string(),
            pid: 123,
            pid_started_at: None,
            path: PathBuf::from("recording.ever"),
            status: SessionStatus::Stopped,
            started_at: Some(1),
            recording_meta_exists: Some(true),
            error: None,
            error_code: None,
            stop_reason: Some(StopReason::LowStorage),
            storage_low: true,
            screen_frames: None,
            app_audio: None,
        };
        let json = serde_json::to_value(&stopped).unwrap();
        assert_eq!(json["stopReason"], "lowStorage");
        assert_eq!(json["storageLow"], true);
        let loaded: Session = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.stop_reason, Some(StopReason::LowStorage));
        assert!(loaded.storage_low);
        let row = serde_json::to_value(session_status_row_with_alive(loaded, false)).unwrap();
        assert_eq!(row["stopReason"], "lowStorage");
        assert_eq!(row["storageLow"], true);

        let older: Session = serde_json::from_value(serde_json::json!({
            "recordingId": "abc",
            "pid": 123,
            "path": "recording.ever",
            "status": "stopped",
            "recordingMetaExists": true,
        }))
        .unwrap();
        assert_eq!(older.stop_reason, None);
        assert!(!older.storage_low);
        let row = serde_json::to_value(session_status_row_with_alive(older, false)).unwrap();
        assert!(row.get("stopReason").is_none());
        assert!(row.get("storageLow").is_none());
    }

    #[test]
    fn start_is_refused_only_when_free_space_is_at_the_save_reserve() {
        let directory = tempfile::tempdir().unwrap();
        let free = disk_space::free_bytes_for_path(directory.path()).unwrap();
        let path = directory.path().join("recording.ever");
        let result = ensure_storage_to_start(&path);
        if free > disk_space::RECORDING_DISK_RESERVE_BYTES {
            assert!(result.is_ok());
            assert!(!path.exists());
        } else {
            assert!(
                result
                    .unwrap_err()
                    .contains("Not enough free space to record")
            );
        }
    }

    #[test]
    fn stale_sessions_do_not_hide_the_only_running_recording() {
        let mut worker = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let dead_pid = worker.id();
        worker.wait().unwrap();
        assert_eq!(session::process_started_at(dead_pid), None);
        let interrupted = Session {
            mode: None,
            window: None,
            recording_id: "interrupted".to_string(),
            pid: dead_pid,
            pid_started_at: Some(1),
            path: PathBuf::from("interrupted.ever"),
            status: SessionStatus::Recording,
            started_at: Some(1),
            recording_meta_exists: None,
            error: None,
            error_code: None,
            stop_reason: None,
            storage_low: false,
            screen_frames: None,
            app_audio: None,
        };
        let current = Session {
            mode: None,
            window: None,
            recording_id: "current".to_string(),
            pid: std::process::id(),
            pid_started_at: session::process_started_at(std::process::id()),
            path: PathBuf::from("current.ever"),
            ..interrupted.clone()
        };
        let selected = select_active_session(vec![interrupted.clone(), current.clone()]).unwrap();
        assert_eq!(selected.recording_id, "current");
        let selected = select_active_session(vec![interrupted]).unwrap();
        assert_eq!(selected.recording_id, "interrupted");
        let other = Session {
            mode: None,
            window: None,
            recording_id: "other".to_string(),
            ..current.clone()
        };
        assert!(
            select_active_session(vec![current, other])
                .err()
                .unwrap()
                .contains("Multiple active recordings")
        );
    }

    #[test]
    fn a_studio_recording_follows_the_apps_record_input_switch() {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join("store");
        assert!(app_defaults(&settings).capture_keyboard_events);

        std::fs::write(
            &settings,
            r#"{"general_settings":{"captureKeyboardEvents":false}}"#,
        )
        .unwrap();

        let defaults = app_defaults(&settings);
        assert!(!defaults.capture_keyboard_events);
        assert_eq!(
            frameever_recording::RecordingDefaults {
                capture_keyboard_events: true,
                ..defaults
            },
            frameever_recording::RecordingDefaults::default()
        );
    }

    #[test]
    fn a_recording_uses_the_capture_engine_chosen_in_the_app() {
        use frameever_recording::capture_engine::CaptureEngine;
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("store");
        assert_eq!(
            app_defaults(&settings).capture_engine,
            CaptureEngine::Smooth
        );
        for (classic, engine) in [
            (true, CaptureEngine::Classic),
            (false, CaptureEngine::Smooth),
        ] {
            std::fs::write(
                &settings,
                format!(r#"{{"general_settings":{{"classicCapture":{classic}}}}}"#),
            )
            .unwrap();
            assert_eq!(app_defaults(&settings).capture_engine, engine);
        }
    }

    #[test]
    fn instant_project_is_discoverable_before_capture_with_required_audio_intent() {
        let root = tempfile::tempdir().unwrap();
        for required_audio in [false, true] {
            let project = root
                .path()
                .join("nested")
                .join(format!("{required_audio}.ever"));
            let _ownership =
                prepare_recording_project(&project, RecordMode::Instant, required_audio).unwrap();

            let meta = RecordingMeta::load_for_project(&project).unwrap();
            assert!(matches!(
                meta.inner,
                RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true })
            ));
            assert_eq!(meta.project_path, project);
            assert_eq!(meta.pretty_name, required_audio.to_string());
            assert!(meta.platform.is_some());
            assert!(project.join("content").is_dir());
            assert_eq!(project.join("content/audio").is_dir(), required_audio);
            assert!(!project.join("content/output.mp4").exists());
            assert!(!project.join("project-config.json").exists());
        }
    }

    #[test]
    fn recording_project_reservation_preserves_existing_recording_bytes_in_both_modes() {
        let root = tempfile::tempdir().unwrap();
        for mode in [RecordMode::Studio, RecordMode::Instant] {
            let project = root.path().join(format!("{mode}.ever"));
            let _ownership =
                prepare_recording_project(&project, RecordMode::Instant, false).unwrap();
            let mut meta = RecordingMeta::load_for_project(&project).unwrap();
            meta.inner = RecordingMetaInner::Instant(InstantRecordingMeta::Complete {
                fps: 30,
                sample_rate: None,
            });
            meta.save_for_project().unwrap();
            let original_meta = std::fs::read(project.join("recording-meta.json")).unwrap();
            let output = project.join("content/output.mp4");
            std::fs::write(&output, b"existing recording media").unwrap();

            let error = prepare_recording_project(&project, mode, true)
                .err()
                .unwrap();
            assert!(error.contains("choose a fresh --path"));
            assert_eq!(
                std::fs::read(project.join("recording-meta.json")).unwrap(),
                original_meta
            );
            assert_eq!(std::fs::read(output).unwrap(), b"existing recording media");
            assert!(!project.join("content/audio").exists());
        }
    }

    #[test]
    fn studio_project_is_reserved_before_engine_initialization() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("nested/recording.ever");
        assert!(
            prepare_recording_project(&project, RecordMode::Studio, true)
                .unwrap()
                .is_none()
        );
        assert!(frameever_utils::storage::is_project(&project));
        assert_eq!(
            frameever_utils::storage::format_version(&project),
            Some(frameever_utils::storage::FORMAT_VERSION)
        );
        assert!(!project.join("content").exists());
    }

    #[test]
    fn default_record_path_is_an_ever_project_named_after_the_recording_id() {
        #[derive(clap::Parser)]
        struct Record {
            #[command(flatten)]
            params: RecordParams,
        }
        let record = <Record as clap::Parser>::try_parse_from(["record"]).unwrap();
        let path = resolve_path(&record.params, "abc123").unwrap();
        assert_eq!(path.file_name().unwrap(), "abc123.ever");
    }

    fn parse_record(args: &[&str]) -> Result<RecordParams, clap::Error> {
        #[derive(clap::Parser)]
        struct Record {
            #[command(flatten)]
            params: RecordParams,
        }
        let mut argv = vec!["record"];
        argv.extend_from_slice(args);
        <Record as clap::Parser>::try_parse_from(argv).map(|record| record.params)
    }

    #[test]
    fn an_area_needs_its_screen_and_reaches_the_detached_worker() {
        assert!(parse_record(&["--area", "0,0,640,480"]).is_err());
        assert!(parse_record(&["--window", "1", "--area", "0,0,640,480"]).is_err());
        let params = parse_record(&["--screen", "1", "--area", "8,0,640,480"]).unwrap();
        let worker = params.to_cli_args();
        let worker = parse_record(&worker.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
        assert_eq!(worker.target.area, params.target.area);
        assert!(worker.target.area.is_some());
    }

    #[test]
    fn audio_records_a_studio_project_from_the_audio_sources_alone() {
        for mode in ["studio", "instant"] {
            let params = parse_record(&["--audio", "--system-audio", "--mode", mode]).unwrap();
            params.validate().unwrap();
            assert_eq!(params.recording_mode(), RecordMode::Studio);
            assert!(matches!(
                resolve_target(&params).unwrap(),
                ScreenCaptureTarget::AudioOnly
            ));
            let worker = parse_record(
                &params
                    .to_cli_args()
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            assert!(worker.target.audio);
            assert!(worker.system_audio);
        }
    }

    #[test]
    fn audio_without_a_microphone_or_system_audio_is_refused() {
        let error = parse_record(&["--audio"]).unwrap().validate().unwrap_err();
        assert!(
            error.starts_with(studio_recording::AUDIO_ONLY_NEEDS_A_SOURCE),
            "{error}"
        );
        assert!(
            parse_record(&["--audio", "--mic", "Desk"])
                .unwrap()
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn audio_takes_no_screen_window_or_camera() {
        assert!(parse_record(&["--audio", "--screen", "1"]).is_err());
        assert!(parse_record(&["--audio", "--camera", "cam", "--system-audio"]).is_err());
    }

    #[test]
    fn recording_project_reservation_rejects_existing_empty_directory_and_file() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("empty.ever");
        std::fs::create_dir(&directory).unwrap();
        for mode in [RecordMode::Studio, RecordMode::Instant] {
            assert!(prepare_recording_project(&directory, mode, false).is_err());
            assert!(prepare_recording_project(&directory.join("."), mode, false).is_err());
        }
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);

        let file = root.path().join("file.ever");
        std::fs::write(&file, b"preserve this file").unwrap();
        for mode in [RecordMode::Studio, RecordMode::Instant] {
            assert!(prepare_recording_project(&file, mode, false).is_err());
        }
        assert_eq!(std::fs::read(file).unwrap(), b"preserve this file");
    }

    #[cfg(unix)]
    #[test]
    fn recording_project_reservation_rejects_live_and_dangling_symlinks() {
        let root = tempfile::tempdir().unwrap();
        for dangling in [false, true] {
            let target = root.path().join(format!("target-{dangling}"));
            if !dangling {
                std::fs::create_dir(&target).unwrap();
                std::fs::write(target.join("original"), b"original media").unwrap();
            }
            let project = root.path().join(format!("link-{dangling}.ever"));
            std::os::unix::fs::symlink(&target, &project).unwrap();

            for mode in [RecordMode::Studio, RecordMode::Instant] {
                assert!(prepare_recording_project(&project, mode, true).is_err());
            }
            assert_eq!(std::fs::read_link(&project).unwrap(), target);
            if dangling {
                assert!(!target.exists());
            } else {
                assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
                assert_eq!(
                    std::fs::read(target.join("original")).unwrap(),
                    b"original media"
                );
            }
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_studio_stop_still_finishing_past_the_wait_reports_it_with_its_code() {
        let outcome = wait_for_studio_finish(
            Path::new("late.ever"),
            std::future::pending(),
            Duration::from_millis(10),
            std::future::pending(),
        )
        .await;

        assert!(!outcome.capture_stopped);
        let error = outcome.result.err().unwrap();
        assert!(error.starts_with("Recording is still finishing after"));
        assert!(error.contains("frameever export \"late.ever\""));
        assert_eq!(failure_code(), Some(STILL_FINISHING_CODE));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_studio_stop_that_finishes_within_the_wait_is_its_own_outcome() {
        let finished = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            studio_recording::StudioStopOutcome {
                capture_stopped: true,
                result: Err("tracks failed".to_string()),
                finishing: None,
            }
        };

        let outcome = wait_for_studio_finish(
            Path::new("late.ever"),
            finished,
            Duration::from_secs(30),
            std::future::pending(),
        )
        .await;

        assert!(outcome.capture_stopped);
        assert_eq!(outcome.result.err().as_deref(), Some("tracks failed"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_studio_stop_that_stalls_is_reported_still_finishing_before_the_wait() {
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_studio_finish(
                Path::new("stalled.ever"),
                std::future::pending(),
                Duration::from_secs(120),
                tokio::time::sleep(Duration::from_millis(10)),
            ),
        )
        .await
        .expect("a stalled stop must stop the wait before its limit");

        assert!(!outcome.capture_stopped);
        let error = outcome.result.err().unwrap();
        assert!(error.starts_with("Recording is still finishing after 0s"));
        assert!(error.contains("frameever export \"stalled.ever\""));
        assert_eq!(failure_code(), Some(STILL_FINISHING_CODE));
    }

    #[test]
    fn concurrent_instant_project_reservations_have_one_owner() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("recording.ever");
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let project = project.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    prepare_recording_project(&project, RecordMode::Instant, true)
                })
            })
            .collect();
        let successful = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(Result::is_ok)
            .count();

        assert_eq!(successful, 1);
        assert!(project.join("content/audio").is_dir());
        let meta = RecordingMeta::load_for_project(&project).unwrap();
        assert!(matches!(
            meta.inner,
            RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true })
        ));
    }

    #[test]
    fn incomplete_instant_project_never_validates_as_stopped_with_existing_output() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("recording.ever");
        let _ownership = prepare_recording_project(&project, RecordMode::Instant, false).unwrap();
        std::fs::write(project.join("content/output.mp4"), b"unvalidated media").unwrap();
        let mut meta = RecordingMeta::load_for_project(&project).unwrap();
        for state in [
            InstantRecordingMeta::InProgress { recording: true },
            InstantRecordingMeta::InProgress { recording: false },
            InstantRecordingMeta::Failed {
                error: "capture failed".to_string(),
            },
        ] {
            meta.inner = RecordingMetaInner::Instant(state);
            meta.save_for_project().unwrap();
            assert!(crate::project::validate_project(&project).is_err());
        }
    }

    #[test]
    fn live_instant_project_excludes_repair_until_ownership_is_released() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("recording.ever");
        let ownership = prepare_recording_project(&project, RecordMode::Instant, false)
            .unwrap()
            .unwrap();
        assert!(RecordingMeta::load_for_project(&project).is_ok());
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(frameever_recording::project_lock::ProjectLockError::Busy)
        ));

        drop(ownership);
        let recovered = ProjectLock::acquire(&project).unwrap();
        assert_eq!(recovered.project_path(), project.canonicalize().unwrap());
    }

    #[tokio::test]
    async fn capture_failure_finalizes_without_waiting_for_stop_request() {
        let finalized = std::cell::Cell::new(false);
        let result = finalize_after_stop_trigger(
            std::future::ready(Err("capture window disappeared".to_string())),
            std::future::pending(),
            |_| {},
            async {
                finalized.set(true);
                Err::<(), _>("display".to_string())
            },
        )
        .await;

        assert!(finalized.get());
        assert_eq!(result.unwrap_err(), "capture window disappeared");
    }

    #[tokio::test]
    async fn stop_request_finalizes_while_capture_is_running() {
        let result = finalize_after_stop_trigger(
            std::future::pending(),
            std::future::ready(None),
            |_| {},
            std::future::ready(Ok(42)),
        )
        .await;

        assert_eq!(result.unwrap(), (42, None));
    }

    #[tokio::test]
    async fn low_storage_stop_finalizes_and_reports_its_reason() {
        let result = finalize_after_stop_trigger(
            std::future::pending(),
            std::future::ready(Some(StopReason::LowStorage)),
            |_| {},
            std::future::ready(Ok(42)),
        )
        .await;

        assert_eq!(result.unwrap(), (42, Some(StopReason::LowStorage)));
    }

    #[tokio::test]
    async fn a_triggered_stop_reports_saving_before_it_finalizes() {
        let events = std::cell::RefCell::new(Vec::new());
        let result = finalize_after_stop_trigger(
            std::future::pending(),
            std::future::ready(Some(StopReason::LowStorage)),
            |reason| events.borrow_mut().push(format!("saving {reason:?}")),
            async {
                events.borrow_mut().push("finalized".to_string());
                Ok(42)
            },
        )
        .await;

        assert_eq!(result.unwrap(), (42, Some(StopReason::LowStorage)));
        assert_eq!(*events.borrow(), ["saving Some(LowStorage)", "finalized"]);
    }

    #[tokio::test]
    async fn completed_capture_finalizes_without_stop_request() {
        let result = finalize_after_stop_trigger(
            std::future::ready(Ok(())),
            std::future::pending(),
            |_| {},
            std::future::ready(Ok(42)),
        )
        .await;

        assert_eq!(result.unwrap(), (42, None));
    }

    #[tokio::test]
    async fn finalization_error_is_returned_after_stop_request() {
        let result = finalize_after_stop_trigger(
            std::future::pending(),
            std::future::ready(None),
            |_| {},
            std::future::ready(Err::<(), _>("failed to finalize recording".to_string())),
        )
        .await;

        assert_eq!(result.unwrap_err(), "failed to finalize recording");
    }

    #[test]
    fn record_event_fields_are_camel_case() {
        let started = serde_json::to_value(RecordEvent::Started {
            recording_id: "abc",
            pid: 1,
            path: "p",
        })
        .unwrap();
        assert_eq!(started["type"], "started");
        assert_eq!(started["recordingId"], "abc");
        assert!(started.get("recording_id").is_none());

        let stopped = serde_json::to_value(RecordEvent::Stopped {
            path: "p",
            recording_meta_exists: true,
            screen_frames: None,
            app_audio: None,
            reason: None,
        })
        .unwrap();
        assert_eq!(stopped["type"], "stopped");
        assert_eq!(stopped["recordingMetaExists"], true);
        assert!(stopped.get("recording_meta_exists").is_none());
        assert!(stopped.get("screenFrames").is_none());
        assert!(stopped.get("appAudio").is_none());
        assert!(stopped.get("reason").is_none());

        let low_storage = serde_json::to_value(RecordEvent::Stopped {
            path: "p",
            recording_meta_exists: true,
            screen_frames: None,
            app_audio: None,
            reason: Some(StopReason::LowStorage),
        })
        .unwrap();
        assert_eq!(low_storage["reason"], "lowStorage");

        let capture_failed = serde_json::to_value(RecordEvent::Stopped {
            path: "p",
            recording_meta_exists: true,
            screen_frames: None,
            app_audio: None,
            reason: Some(StopReason::CaptureFailed),
        })
        .unwrap();
        assert_eq!(capture_failed["reason"], "captureFailed");

        let storage = serde_json::to_value(storage_event(
            true,
            RecordingStorage {
                available_bytes: 3_000,
                recording_bytes: 100,
                finalization_copies: 3,
            },
        ))
        .unwrap();
        assert_eq!(storage["type"], "storage");
        assert_eq!(storage["status"], "low");
        assert_eq!(storage["availableBytes"], 3_000);
        assert_eq!(storage["recordingBytes"], 100);
        assert_eq!(
            storage["reservedBytes"],
            300 + disk_space::RECORDING_DISK_RESERVE_BYTES
        );

        let error = serde_json::to_value(RecordEvent::Error {
            error: "e",
            code: None,
        })
        .unwrap();
        assert_eq!(error, serde_json::json!({"type": "error", "error": "e"}));
        let coded = serde_json::to_value(RecordEvent::Error {
            error: "e",
            code: Some(LOW_STORAGE_CODE),
        })
        .unwrap();
        assert_eq!(coded["code"], "lowStorage");

        let counted = serde_json::to_value(RecordEvent::Stopped {
            path: "p",
            recording_meta_exists: true,
            app_audio: Some(AppAudioStatus::Signal),
            screen_frames: Some(ScreenFrameTotals {
                displayed: 2400,
                written: 2390,
                lost_in_capture: 10,
                ..Default::default()
            }),
            reason: None,
        })
        .unwrap();
        assert_eq!(counted["appAudio"], "signal");
        assert_eq!(counted["screenFrames"]["displayed"], 2400);
        assert_eq!(counted["screenFrames"]["lostInCapture"], 10);
        assert_eq!(counted["screenFrames"]["lostInEncoder"], 0);
    }

    #[test]
    fn a_session_whose_pid_belongs_to_another_live_process_is_not_running() {
        let mut other = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" })
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let other_pid = other.id();
        let recorded = |pid_started_at| Session {
            mode: None,
            window: None,
            recording_id: "reused".to_string(),
            pid: other_pid,
            pid_started_at,
            path: PathBuf::from("reused.ever"),
            status: SessionStatus::Recording,
            started_at: Some(1),
            recording_meta_exists: None,
            error: None,
            error_code: None,
            stop_reason: None,
            storage_low: false,
            screen_frames: None,
            app_audio: None,
        };
        let real_start = session::process_started_at(other_pid).unwrap();

        for stranger in [recorded(None), recorded(Some(real_start.wrapping_sub(60)))] {
            assert!(!stranger.worker_running());
            assert!(!session_status_row(stranger.clone()).alive);
            let live = Session {
                mode: None,
                window: None,
                recording_id: "live".to_string(),
                pid: std::process::id(),
                pid_started_at: session::process_started_at(std::process::id()),
                ..stranger.clone()
            };
            let selected = select_active_session(vec![stranger.clone(), live]).unwrap();
            assert_eq!(selected.recording_id, "live");
            session::terminate(&stranger);
            assert!(other.try_wait().unwrap().is_none());
        }

        let worker = recorded(Some(real_start));
        assert!(worker.worker_running());
        assert!(session_status_row(worker).alive);

        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn terminate_ends_a_running_worker() {
        let mut worker = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" })
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let session = Session {
            mode: None,
            window: None,
            recording_id: "hung".to_string(),
            pid: worker.id(),
            pid_started_at: session::process_started_at(worker.id()),
            path: PathBuf::from("hung.ever"),
            status: SessionStatus::Saving,
            started_at: Some(1),
            recording_meta_exists: None,
            error: None,
            error_code: None,
            stop_reason: None,
            storage_low: false,
            screen_frames: None,
            app_audio: None,
        };

        session::terminate(&session);

        let deadline = Instant::now() + Duration::from_secs(5);
        while worker.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ended = worker.try_wait().unwrap().is_some();
        if !ended {
            worker.kill().unwrap();
        }
        worker.wait().unwrap();
        assert!(ended, "terminate left the worker running");
        assert!(!session.worker_running());
    }

    #[test]
    fn dead_recording_session_reports_error_status() {
        let row = session_status_row_with_alive(
            Session {
                mode: None,
                window: None,
                recording_id: "abc".to_string(),
                pid: 123,
                pid_started_at: None,
                path: PathBuf::from("recording.ever"),
                status: SessionStatus::Recording,
                started_at: Some(1),
                recording_meta_exists: None,
                error: None,
                error_code: None,
                stop_reason: None,
                storage_low: false,
                screen_frames: None,
                app_audio: None,
            },
            false,
        );

        assert!(matches!(row.status, SessionStatus::Error));
        assert!(!row.alive);
        assert_eq!(
            row.error.as_deref(),
            Some("recording process is not running")
        );
    }

    fn studio_fixture(dir: &Path, status: StudioRecordingStatus) -> PathBuf {
        studio_fixture_with(dir, status, true)
    }

    fn studio_fixture_with(dir: &Path, status: StudioRecordingStatus, listed: bool) -> PathBuf {
        use frameever_enc_ffmpeg::segmented_stream::{
            SegmentedVideoEncoder, SegmentedVideoEncoderConfig,
        };
        use frameever_project::{
            Cursors, MultipleSegment, MultipleSegments, StudioRecordingMeta, VideoMeta,
        };

        ffmpeg::init().unwrap();
        let project = dir.join("failed.ever");
        let display = project.join("content/segments/segment-0/display");
        std::fs::create_dir_all(&display).unwrap();
        let mut encoder = SegmentedVideoEncoder::init(
            display,
            frameever_media_info::VideoInfo {
                pixel_format: frameever_media_info::Pixel::NV12,
                width: 320,
                height: 240,
                time_base: ffmpeg::Rational(1, 1_000_000),
                frame_rate: ffmpeg::Rational(30, 1),
            },
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_secs(2),
                ..Default::default()
            },
        )
        .unwrap();
        for index in 0..180u64 {
            let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 320, 240);
            for plane in 0..frame.planes() {
                frame.data_mut(plane).fill(128);
            }
            encoder
                .queue_frame(frame, Duration::from_nanos(index * 1_000_000_000 / 30))
                .unwrap();
        }
        drop(encoder);
        let meta = RecordingMeta {
            platform: None,
            project_path: project.clone(),
            pretty_name: "Failed".to_string(),
            inner: RecordingMetaInner::Studio(Box::new(StudioRecordingMeta::MultipleSegments {
                inner: MultipleSegments {
                    segments: listed
                        .then(|| MultipleSegment {
                            display: VideoMeta {
                                path: relative_path::RelativePathBuf::from(
                                    "content/segments/segment-0/display.mp4",
                                ),
                                fps: 30,
                                start_time: None,
                                device_id: None,
                            },
                            camera: None,
                            mic: None,
                            system_audio: None,
                            cursor: None,
                            keyboard: None,
                            display_notch: None,
                            cursor_shape_version: None,
                        })
                        .into_iter()
                        .collect(),
                    cursors: Cursors::default(),
                    status: Some(status),
                    cursor_shape_version: 0,
                    audio_only: false,
                    blank: false,
                },
            })),
        };
        std::fs::write(
            project.join("recording-meta.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        project
    }

    fn studio_status(project: &Path) -> StudioRecordingStatus {
        RecordingMeta::load_for_project(project)
            .unwrap()
            .studio_meta()
            .unwrap()
            .status()
    }

    fn fragments(project: &Path) -> Vec<PathBuf> {
        let mut found: Vec<_> =
            std::fs::read_dir(project.join("content/segments/segment-0/display"))
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|extension| extension == "m4s"))
                .collect();
        found.sort();
        found
    }

    fn failed() -> StudioRecordingStatus {
        StudioRecordingStatus::Failed {
            error: "display: Task mux-video failed: Windows M4S encoder channel disconnected"
                .to_string(),
        }
    }

    #[test]
    fn a_failed_studio_project_is_recovered_before_export() {
        for listed in [true, false] {
            let directory = tempfile::tempdir().unwrap();
            let project = studio_fixture_with(directory.path(), failed(), listed);

            assert_eq!(salvage_failed_studio(&project), Ok(true), "listed {listed}");
            assert!(matches!(
                studio_status(&project),
                StudioRecordingStatus::Complete
            ));
            assert!(
                project
                    .join("content/segments/segment-0/display.mp4")
                    .is_file()
            );
            assert_eq!(salvage_failed_studio(&project), Ok(false));
        }
    }

    #[test]
    fn damaged_media_is_refused_and_the_original_files_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        let project = studio_fixture(directory.path(), failed());
        let fragments = fragments(&project);
        assert!(fragments.len() >= 2);
        for fragment in &fragments {
            let mut bytes = std::fs::read(fragment).unwrap();
            let start = bytes.len() / 4;
            let end = bytes.len() - 64;
            bytes[start..end].fill(0);
            std::fs::write(fragment, bytes).unwrap();
        }
        let before: Vec<_> = fragments
            .iter()
            .map(|fragment| std::fs::read(fragment).unwrap())
            .collect();

        let error = salvage_failed_studio(&project).unwrap_err();
        assert!(error.contains("Its files are kept"), "{error}");
        assert!(matches!(
            studio_status(&project),
            StudioRecordingStatus::Failed { .. }
        ));
        let after: Vec<_> = fragments
            .iter()
            .map(|fragment| std::fs::read(fragment).unwrap())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn only_failed_studio_projects_are_recovered() {
        for status in [
            StudioRecordingStatus::InProgress,
            StudioRecordingStatus::NeedsRemux,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let project = studio_fixture(directory.path(), status.clone());
            let before = std::fs::read(project.join("recording-meta.json")).unwrap();
            assert_eq!(salvage_failed_studio(&project), Ok(false));
            assert_eq!(
                std::fs::read(project.join("recording-meta.json")).unwrap(),
                before
            );
            assert!(
                !project
                    .join("content/segments/segment-0/display.mp4")
                    .exists()
            );
        }
    }

    #[tokio::test]
    async fn an_unconfirmed_capture_stop_is_left_for_recovery() {
        let directory = tempfile::tempdir().unwrap();
        let project = studio_fixture(directory.path(), failed());
        STUDIO_CAPTURE_UNCONFIRMED.store(true, Ordering::SeqCst);
        let result =
            salvage_after_capture_failure(RecordMode::Studio, project.clone(), "boom".into()).await;
        STUDIO_CAPTURE_UNCONFIRMED.store(false, Ordering::SeqCst);

        assert_eq!(result, Err("boom".to_string()));
        assert!(matches!(
            studio_status(&project),
            StudioRecordingStatus::Failed { .. }
        ));
        assert_eq!(
            salvage_after_capture_failure(RecordMode::Instant, project.clone(), "boom".into())
                .await,
            Err("boom".to_string())
        );
    }

    #[test]
    fn a_detached_recording_that_recovered_a_failed_capture_reports_it() {
        let directory = tempfile::tempdir().unwrap();
        let session = Session {
            mode: None,
            window: None,
            recording_id: "detached-capture-failed".to_string(),
            pid: 1,
            pid_started_at: None,
            path: directory.path().join("recording.ever"),
            status: SessionStatus::Stopped,
            started_at: Some(1),
            recording_meta_exists: Some(true),
            error: None,
            error_code: None,
            stop_reason: Some(StopReason::CaptureFailed),
            storage_low: false,
            screen_frames: None,
            app_audio: None,
        };
        let error = finish_stopped_session(OutputFormat::Json, &session).unwrap_err();
        assert!(error.contains("capture failed"), "{error}");
        assert_eq!(failure_exit_code(), CAPTURE_FAILED_EXIT_CODE);
        assert_eq!(early_stop_code(), Some(CAPTURE_FAILED_CODE));
    }

    #[test]
    fn a_marked_workspace_is_published_as_a_video_beside_it_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("Quick take.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        std::fs::write(workspace.join("content/output.mp4"), b"video").unwrap();
        frameever_utils::instant_file::mark_for_publishing(&workspace).unwrap();

        let published = publish_workspace(&workspace).unwrap();

        assert_eq!(published, root.path().join("Quick take.mp4"));
        assert_eq!(std::fs::read(&published).unwrap(), b"video");
        assert!(!workspace.exists());
    }

    #[test]
    fn an_unmarked_workspace_stays_a_project() {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("Old.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        std::fs::write(workspace.join("content/output.mp4"), b"video").unwrap();

        assert_eq!(publish_workspace(&workspace), None);
        assert!(workspace.join("content/output.mp4").exists());
    }

    #[test]
    fn a_marked_workspace_without_a_video_is_kept() {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("Empty.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        frameever_utils::instant_file::mark_for_publishing(&workspace).unwrap();

        assert_eq!(publish_workspace(&workspace), None);
        assert!(workspace.exists());
    }

    #[tokio::test(start_paused = true)]
    async fn time_spent_paused_does_not_count_towards_the_duration() {
        let (paused, state) = tokio::sync::watch::channel(false);
        let began = tokio::time::Instant::now();
        let wait = tokio::spawn(super::recorded_for(Duration::from_secs(10), state));
        tokio::time::sleep(Duration::from_secs(4)).await;
        paused.send_replace(true);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(!wait.is_finished());
        paused.send_replace(false);
        wait.await.unwrap();
        assert_eq!(began.elapsed().as_secs(), 70);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_file_pauses_and_a_refused_switch_is_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("take.pause");
        let (paused, state) = tokio::sync::watch::channel(false);
        let seen = std::sync::Mutex::new(Vec::new());
        let refuse = std::sync::atomic::AtomicBool::new(false);
        let changed = |now: bool| seen.lock().unwrap().push(now);
        let follow = super::follow_pauses(
            Some(super::PauseSwitch {
                file: &file,
                changed: &changed,
            }),
            &paused,
            async |_| {
                if refuse.load(std::sync::atomic::Ordering::SeqCst) {
                    Err("no".to_string())
                } else {
                    Ok(())
                }
            },
        );
        let steps = async {
            std::fs::write(&file, b"").unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(*state.borrow());
            refuse.store(true, std::sync::atomic::Ordering::SeqCst);
            std::fs::remove_file(&file).unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(*state.borrow());
            assert!(file.exists());
            refuse.store(false, std::sync::atomic::Ordering::SeqCst);
            std::fs::remove_file(&file).unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(!*state.borrow());
        };
        tokio::select! {
            _ = follow => unreachable!(),
            _ = steps => {}
        }
        assert_eq!(*seen.lock().unwrap(), vec![true, false]);
    }
}
