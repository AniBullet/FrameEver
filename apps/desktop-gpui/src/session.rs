//! The app-wide recording session.
//!
//! Unit 1 kept the recording lifecycle on `MainWindow`; the controls bar makes
//! that untenable -- two windows now read and drive the same state. The session
//! is a plain gpui entity installed as a global, observed by both windows; all
//! engine work runs on tokio via `gpui_tokio` and lands back here with
//! `cx.notify()`.

use std::{
    sync::{Arc, Once},
    time::{Duration, Instant},
};

use frameever_utils::disk_space::{
    DiskSpaceStatus, FinalizationKind, RecordingStorage, RecordingStorageMonitor,
};
use futures_util::FutureExt as _;
use gpui::{App, AppContext as _, Context, Entity, Global, Task};

use crate::i18n::t;
use crate::recorded_time::{
    RecordedClock, auto_stop_countdown, auto_stop_limit, auto_stop_time_left,
};
use crate::recording::{self, ActiveRecording, StartConfig};

mod input_switch;

pub(crate) use input_switch::{InputFailure, InputFailures};
use input_switch::{SwitchSteps, Switched, switch_or_restore};

#[derive(Debug)]
struct CameraCapturePreparationFailed;

impl std::fmt::Display for CameraCapturePreparationFailed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(t!(
            "Couldn't prepare the camera preview. Start recording again."
        ))
    }
}

impl std::error::Error for CameraCapturePreparationFailed {}

/// `Idle -> Starting -> Recording -> Stopping -> Idle`; pause is a flag on
/// `Recording`, matching the `recording`/`paused` variants of the Tauri bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Starting,
    Recording { paused: bool },
    Stopping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StudioEditorPresentation<I = gpui::WindowId> {
    Pending,
    Attempted,
    Opened(I),
    Dismissed,
}

impl<I: PartialEq> StudioEditorPresentation<I> {
    pub(crate) fn suppresses_completion_open(&self) -> bool {
        matches!(self, Self::Opened(_) | Self::Dismissed)
    }

    pub(crate) fn closed(&mut self, window: I) {
        if matches!(self, Self::Opened(current) if *current == window) {
            *self = Self::Dismissed;
        }
    }
}

#[derive(Clone)]
pub(crate) struct PreparingStudioEditor {
    generation: u64,
    pub(crate) project_path: std::path::PathBuf,
    pub(crate) finalization: recording::StudioFinalization,
    pub(crate) capture_stopped: bool,
    pub(crate) presentation: StudioEditorPresentation,
}

fn prepares_studio_editor(
    mode: Option<recording::RecordingMode>,
    low_storage: bool,
    recording_failed: bool,
    editor_target: bool,
    open_editor: bool,
) -> bool {
    mode == Some(recording::RecordingMode::Studio)
        && !low_storage
        && !recording_failed
        && !editor_target
        && open_editor
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LowStorageStop {
    Saved,
    #[cfg(windows)]
    StillSaving,
    FilesKept,
}

fn low_storage_stop_notice(stop: LowStorageStop) -> String {
    match stop {
        LowStorageStop::Saved => {
            t!("Recording stopped because storage is low. Your recording was saved.").into()
        }
        #[cfg(windows)]
        LowStorageStop::StillSaving => t!("Low storage. Stopping and saving your recording…").into(),
        LowStorageStop::FilesKept => t!("Recording stopped because storage is low. Your recording files were kept. Free up space, then recover the recording below.").into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CountdownAdvance {
    Ignore,
    Tick(u32),
    PlaySound,
    Start,
}

async fn play_cue_when_primed<F, Fut>(
    primed: Option<tokio::sync::watch::Receiver<bool>>,
    gate: frameever_recording::RecordingStartGate,
    play: F,
) where
    F: FnOnce(frameever_recording::RecordingStartGate) -> Fut,
    Fut: Future<Output = ()>,
{
    if let Some(mut primed) = primed
        && primed.wait_for(|primed| *primed).await.is_err()
    {
        return;
    }
    play(gate).await;
}

fn countdown_advance(
    phase: Phase,
    current_generation: u64,
    countdown_generation: u64,
    remaining: Option<u32>,
) -> CountdownAdvance {
    if phase != Phase::Starting || current_generation != countdown_generation {
        return CountdownAdvance::Ignore;
    }
    match remaining {
        Some(remaining) if remaining > 1 => CountdownAdvance::Tick(remaining - 1),
        Some(1) => CountdownAdvance::PlaySound,
        Some(0) => CountdownAdvance::Start,
        _ => CountdownAdvance::Ignore,
    }
}

fn countdown_advance_on_skip(
    phase: Phase,
    current: u64,
    generation: u64,
    remaining: Option<u32>,
    skipped: bool,
) -> CountdownAdvance {
    match countdown_advance(phase, current, generation, remaining) {
        CountdownAdvance::Tick(_) if skipped => CountdownAdvance::PlaySound,
        advance => advance,
    }
}

fn countdown_cue_is_current(
    phase: Phase,
    current: u64,
    generation: u64,
    remaining: Option<u32>,
) -> bool {
    phase == Phase::Starting && current == generation && remaining == Some(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PauseControlTicket {
    generation: u64,
    sequence: u64,
    paused: bool,
}

struct PendingPauseControl {
    ticket: PauseControlTicket,
    abort: futures_util::future::AbortHandle,
}

#[derive(Default)]
struct PauseControlState {
    pending: Option<PendingPauseControl>,
    sequence: u64,
    uncertain: bool,
}

impl PauseControlState {
    fn begin(
        &mut self,
        generation: u64,
        paused: bool,
    ) -> Option<(PauseControlTicket, futures_util::future::AbortRegistration)> {
        if self.pending.is_some() || self.uncertain {
            return None;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let ticket = PauseControlTicket {
            generation,
            sequence: self.sequence,
            paused,
        };
        let (abort, registration) = futures_util::future::AbortHandle::new_pair();
        self.pending = Some(PendingPauseControl {
            ticket: ticket.clone(),
            abort,
        });
        Some((ticket, registration))
    }

    fn invalidate(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.abort.abort();
        }
    }

    fn cancel_for_stop(&mut self) {
        self.uncertain |= self.pending.is_some();
        self.invalidate();
    }

    fn complete(
        &mut self,
        ticket: &PauseControlTicket,
        generation: u64,
        phase: Phase,
        paused: Option<bool>,
    ) -> bool {
        if generation != ticket.generation
            || !matches!(phase, Phase::Recording { .. })
            || self
                .pending
                .as_ref()
                .is_none_or(|pending| pending.ticket != *ticket)
        {
            return false;
        }
        self.pending = None;
        self.uncertain = paused.is_none();
        true
    }
}

struct PauseControlOutcome {
    paused: Option<bool>,
    error: Option<String>,
}

async fn run_pause_control(
    expected_paused: bool,
    control: impl Future<Output = anyhow::Result<()>>,
    query_paused: impl Future<Output = anyhow::Result<bool>>,
) -> PauseControlOutcome {
    let result = control.await;
    let state = tokio::time::timeout(Duration::from_secs(2), query_paused).await;
    let (paused, state_error) = match state {
        Ok(Ok(true)) => (Some(true), None),
        Ok(Ok(false)) if result.is_ok() => (Some(false), None),
        Ok(Ok(false)) => (None, None),
        Ok(Err(error)) => (
            None,
            Some(t!(
                "Could not confirm capture state: {error}",
                error = format!("{error:#}")
            )),
        ),
        Err(_) => (None, Some(t!("Timed out confirming capture state").into())),
    };
    let error = result
        .err()
        .map(|error| format!("{error:#}"))
        .or(state_error)
        .or_else(|| {
            (paused != Some(expected_paused))
                .then(|| t!("Capture did not acknowledge the requested pause state").into())
        });
    PauseControlOutcome { paused, error }
}

fn log_storage(storage: RecordingStorage, event: &'static str) {
    tracing::warn!(
        available_bytes = storage.available_bytes,
        recording_bytes = storage.recording_bytes,
        finalization_bytes = storage.finalization_bytes(),
        "{event}"
    );
}

pub struct RecordingSession {
    pub phase: Phase,
    active: Option<ActiveRecording>,
    /// Why the last start attempt failed, for the main window to surface.
    pub error: Option<String>,
    pub storage_warning: bool,
    pub window_minimized: bool,
    pub storage_notice: Option<String>,
    pub capture_source_lost: bool,
    pub screen_trouble: Option<crate::recording::ScreenTrouble>,
    stopped_for_low_storage: bool,
    stopped_elapsed: Option<Duration>,
    /// The config of the live (or last) recording, kept for restart.
    last_config: Option<StartConfig>,
    /// True while the controls bar window is open, so the main window knows to
    /// fall back to its in-window overlay when the bar failed to open.
    pub controls_open: bool,
    /// Mirror of the recording-scoped mic mute flag (the engine zeroes the
    /// payloads; the flag itself lives on the live recording's mic lock and
    /// resets with every new session).
    pub mic_muted: bool,
    input_display: Option<frameever_recording::live_input_display::LiveInputDisplay>,
    input_gate: Option<frameever_recording::input_reader::InputGate>,
    input_shown: bool,
    pub mic_disconnected: bool,
    pub changing_input: bool,
    input_change: u64,
    pub(crate) input_failures: InputFailures,
    /// The project dir of the studio recording that just stopped cleanly.
    /// Taken by the phase observer to honour `postStudioRecordingBehaviour`
    /// (`openEditor` by default) the way the Tauri app does.
    pub finished_studio: Option<std::path::PathBuf>,
    pub studio_behaviour: Option<crate::store::PostStudioBehaviour>,
    pub instant_behaviour: Option<crate::store::PostInstantBehaviour>,
    pub finished_instant: Option<std::path::PathBuf>,
    pub deleted_recording: bool,
    preparing_studio_editor: Option<PreparingStudioEditor>,
    /// `EditorRecordingTarget` (`src-tauri/src/windows.rs:3679-3697`): the
    /// open editor project a "Record a new clip" capture must land back in.
    /// Set by the editor's record modal (`setEditorRecordingTarget`,
    /// `ClipsSidebar.tsx:444`), cleared when its picker is cancelled, and
    /// *taken* -- never merely read -- by the phase observer when the session
    /// comes back to rest, exactly the way `apply_post_studio_editor_behaviour`
    /// and the stop-cleanup fallback both `take()` it
    /// (`src-tauri/src/recording.rs:3231-3287`) so a stale target can never
    /// leak into the next recording.
    editor_recording_target: Option<std::path::PathBuf>,
    clock: Option<RecordedClock>,
    chapter_markers: Option<ChapterMarkerLog>,
    chapter_mark_added_at: Option<Instant>,
    auto_stop_limit: Option<Duration>,
    auto_stop_monitor: Option<Task<()>>,
    storage_monitor: Option<Task<()>>,
    camera_monitor: Option<Task<()>>,
    microphone_monitor: Option<Task<()>>,
    failure_monitor: Option<Task<()>>,
    recording_generation: u64,
    countdown_remaining: Option<u32>,
    countdown_skip: Option<flume::Sender<()>>,
    countdown_cue_started: bool,
    pub countdown_overlay_unavailable: bool,
    countdown_cue_abort: Option<futures_util::future::AbortHandle>,
    start_gate: Option<frameever_recording::RecordingStartGate>,
    start_cue: Option<crate::app_sounds::StartCue>,
    /// A capture pipeline that finished warming up while the countdown or the
    /// start cue was still running; activated the moment the cue ends.
    primed: Option<ActiveRecording>,
    primed_ready: Option<tokio::sync::watch::Sender<bool>>,
    /// Teardown of a cancelled primed start still releasing its devices; the
    /// next start waits for it before locking the mic and camera again.
    discarding: Option<Task<Result<(), tokio::task::JoinError>>>,
    pause_control: PauseControlState,
    pause_control_error: Option<String>,
    pipeline_failed: bool,
}

pub(crate) struct SessionGlobal(pub(crate) Entity<RecordingSession>);
impl Global for SessionGlobal {}

pub fn input_switch_label(mode: recording::RecordingMode, shown: bool) -> gpui::SharedString {
    let name = match mode {
        recording::RecordingMode::Instant => t!("Show input"),
        recording::RecordingMode::Studio => t!("Record input"),
    };
    let state = if shown { t!("On") } else { t!("Off") };
    format!("{name}: {state}").into()
}

impl RecordingSession {
    pub fn last_display(&self) -> Option<scap_targets::Display> {
        self.last_config.as_ref()?.target.display()
    }

    pub fn init(cx: &mut App) -> Entity<Self> {
        let session = cx.new(|_| Self {
            phase: Phase::Idle,
            active: None,
            error: None,
            storage_warning: false,
            window_minimized: false,
            storage_notice: None,
            capture_source_lost: false,
            screen_trouble: None,
            stopped_for_low_storage: false,
            stopped_elapsed: None,
            last_config: None,
            controls_open: false,
            mic_muted: false,
            input_display: None,
            input_gate: None,
            input_shown: false,
            mic_disconnected: false,
            changing_input: false,
            input_change: 0,
            input_failures: InputFailures::default(),
            finished_studio: None,
            studio_behaviour: None,
            instant_behaviour: None,
            finished_instant: None,
            deleted_recording: false,
            preparing_studio_editor: None,
            editor_recording_target: None,
            clock: None,
            chapter_markers: None,
            chapter_mark_added_at: None,
            auto_stop_limit: None,
            auto_stop_monitor: None,
            storage_monitor: None,
            camera_monitor: None,
            microphone_monitor: None,
            failure_monitor: None,
            recording_generation: 0,
            countdown_remaining: None,
            countdown_skip: None,
            countdown_cue_started: false,
            countdown_overlay_unavailable: false,
            countdown_cue_abort: None,
            start_gate: None,
            start_cue: None,
            primed: None,
            primed_ready: None,
            discarding: None,
            pause_control: PauseControlState::default(),
            pause_control_error: None,
            pipeline_failed: false,
        });
        cx.set_global(SessionGlobal(session.clone()));
        session
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<SessionGlobal>().0.clone()
    }

    pub fn active_project_dir(&self) -> Option<&std::path::Path> {
        self.active
            .as_ref()
            .map(|active| active.project_dir.as_path())
    }

    pub fn active_project_dir_in(cx: &App) -> Option<std::path::PathBuf> {
        cx.try_global::<SessionGlobal>().and_then(|session| {
            session
                .0
                .read(cx)
                .active_project_dir()
                .map(std::path::Path::to_path_buf)
        })
    }

    /// True while a recording is in flight. Tolerates the global not being
    /// installed yet (reporting idle) so callers can gate on it from windows
    /// that may open before the session exists.
    pub fn recording_in_flight(cx: &App) -> bool {
        cx.has_global::<SessionGlobal>()
            && cx.global::<SessionGlobal>().0.read(cx).phase != Phase::Idle
    }

    pub(crate) fn work_in_flight(cx: &mut App) -> bool {
        Self::recording_in_flight(cx)
            || crate::app_windows::export_in_flight(cx)
            || crate::import::imports_in_flight(cx)
            || crate::transcription::work_in_flight()
    }

    /// Elapsed recording time, excluding paused stretches -- what the bar's
    /// timer shows.
    pub fn elapsed(&self) -> Duration {
        if let Some(elapsed) = self.stopped_elapsed {
            return elapsed;
        }
        self.clock
            .map(|clock| clock.recorded_at(Instant::now()))
            .unwrap_or_default()
    }

    pub fn add_chapter_marker(&mut self, cx: &mut Context<Self>) {
        let Some(log) = self.chapter_markers.clone() else {
            return;
        };
        let Some(at) = chapter_marker_at(
            self.mode(),
            self.phase,
            self.editor_recording_target.is_some(),
            self.clock,
            Instant::now(),
        ) else {
            return;
        };
        let count = log.add(at);
        tracing::info!(
            recorded_at = at.as_secs_f64(),
            count,
            "chapter marker added"
        );
        self.chapter_mark_added_at = Some(Instant::now());
        crate::app_sounds::play_chapter_mark();
        gpui_tokio::Tokio::spawn(cx, async move { log.save_or_log() }).detach();
        cx.notify();
    }

    pub fn chapter_marks_available(&self) -> bool {
        self.chapter_markers.is_some()
            && chapter_marker_at(
                self.mode(),
                self.phase,
                self.editor_recording_target.is_some(),
                self.clock,
                Instant::now(),
            )
            .is_some()
    }

    pub fn chapter_mark_count(&self) -> usize {
        self.chapter_markers
            .as_ref()
            .map_or(0, ChapterMarkerLog::count)
    }

    pub fn chapter_mark_added_at(&self) -> Option<Instant> {
        self.chapter_mark_added_at
    }

    pub fn auto_stop_countdown(&self) -> Option<Duration> {
        matches!(self.phase, Phase::Recording { .. })
            .then(|| auto_stop_countdown(self.auto_stop_limit, self.elapsed()))
            .flatten()
    }

    pub fn is_paused(&self) -> bool {
        matches!(self.phase, Phase::Recording { paused: true })
    }

    pub fn pause_pending(&self) -> bool {
        self.pause_control.pending.is_some()
    }

    pub fn pause_uncertain(&self) -> bool {
        self.pause_control.uncertain
    }

    pub fn pause_unavailable(&self) -> bool {
        self.pause_pending() || self.pause_uncertain() || self.pipeline_failed
    }

    pub(crate) fn take_controls_unavailable(&self) -> bool {
        self.changing_input || self.pause_unavailable()
    }

    fn can_toggle_pause(&self) -> bool {
        !self.pipeline_failed && !self.changing_input
    }

    pub(crate) fn confirmed_pause(&self) -> Option<bool> {
        match self.phase {
            Phase::Recording { paused } if !self.take_controls_unavailable() => Some(paused),
            _ => None,
        }
    }

    /// The live (or last) recording's mode -- the bar exposes mic mute for
    /// instant recordings only (studio records the mic as an editable track,
    /// where muted spans would silently bake zeros in).
    pub fn microphone_label(&self) -> Option<String> {
        self.last_config
            .as_ref()
            .and_then(|config| config.microphone.clone())
    }

    pub fn camera_id(&self) -> Option<recording::DeviceOrModelID> {
        self.last_config
            .as_ref()
            .and_then(|config| config.camera.clone())
    }

    #[cfg(test)]
    pub(crate) fn record_for_test(&mut self, microphone: Option<&str>) {
        self.last_config = Some(StartConfig {
            mode: recording::RecordingMode::Studio,
            target: frameever_recording::sources::screen_capture::ScreenCaptureTarget::CameraOnly,
            microphone: microphone.map(str::to_owned),
            camera: None,
            camera_picture: None,
            device_settings: Default::default(),
            input_readiness: Default::default(),
            system_audio: false,
            excluded_windows: Vec::new(),
            camera_feed: None,
            mic_feed: None,
            mic_meter: None,
            start_gate: None,
        });
    }

    #[cfg(test)]
    pub(crate) fn record_instant_for_test(
        &mut self,
        display: Option<frameever_recording::live_input_display::LiveInputDisplay>,
    ) {
        self.record_target_for_test(
            frameever_recording::sources::screen_capture::ScreenCaptureTarget::Display {
                id: "1".parse().unwrap(),
            },
        );
        if let Some(config) = self.last_config.as_mut() {
            config.mode = recording::RecordingMode::Instant;
        }
        self.input_display = display;
        self.sync_input_shown();
        self.phase = Phase::Recording { paused: false };
    }

    #[cfg(test)]
    pub(crate) fn record_studio_for_test(
        &mut self,
        gate: Option<frameever_recording::input_reader::InputGate>,
    ) {
        self.record_target_for_test(
            frameever_recording::sources::screen_capture::ScreenCaptureTarget::Display {
                id: "1".parse().unwrap(),
            },
        );
        self.input_gate = gate;
        self.sync_input_shown();
        self.phase = Phase::Recording { paused: false };
    }

    #[cfg(test)]
    pub(crate) fn hold_elapsed_for_test(&mut self, elapsed: Duration) {
        self.stopped_elapsed = Some(elapsed);
    }

    #[cfg(test)]
    pub(crate) fn record_target_for_test(
        &mut self,
        target: frameever_recording::sources::screen_capture::ScreenCaptureTarget,
    ) {
        self.record_for_test(None);
        if let Some(config) = self.last_config.as_mut() {
            config.target = target;
        }
    }

    pub(crate) fn records_microphone(&self, label: &str) -> bool {
        !self.input_failures.is_off(InputKind::Microphone)
            && self.microphone_label().as_deref() == Some(label)
    }

    pub(crate) fn recorded_camera_device(&self, cx: &App) -> Option<String> {
        if self.input_failures.is_off(InputKind::Camera) {
            return None;
        }
        let id = self.camera_id()?;
        crate::feeds::Feeds::global(cx)
            .read(cx)
            .camera
            .as_ref()
            .filter(|selection| selection.id == id)
            .map(|selection| selection.device_id.clone())
            .or(match id {
                recording::DeviceOrModelID::DeviceID(device_id) => Some(device_id),
                recording::DeviceOrModelID::ModelID(_) => None,
            })
    }

    pub fn can_change_input(&self, kind: InputKind) -> bool {
        self.input_change_gate().allows(kind)
    }

    fn input_change_gate(&self) -> InputChangeGate {
        InputChangeGate {
            mode: self.mode(),
            phase: self.phase,
            changing_input: self.changing_input,
            pause_unavailable: self.pause_unavailable(),
            started_with_microphone: self.microphone_label().is_some(),
            started_with_camera: self.camera_id().is_some(),
            camera_only: matches!(
                self.capture_target(),
                Some(frameever_recording::sources::screen_capture::ScreenCaptureTarget::CameraOnly)
            ),
        }
    }

    pub fn capture_target(
        &self,
    ) -> Option<frameever_recording::sources::screen_capture::ScreenCaptureTarget> {
        self.last_config
            .as_ref()
            .map(|config| config.target.clone())
    }

    pub fn mode(&self) -> Option<crate::recording::RecordingMode> {
        self.last_config.as_ref().map(|config| config.mode)
    }

    /// Whether the live recording actually has a microphone attached.
    pub fn has_microphone(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.mic_mute.is_some())
    }

    /// Flip the recording-scoped mic mute. No-op without a live mic.
    pub fn toggle_mic_mute(&mut self, cx: &mut Context<Self>) {
        self.set_mic_muted(!self.mic_muted, cx);
    }

    pub(crate) fn sync_input_shown(&mut self) {
        self.input_shown = match (&self.input_display, &self.input_gate, self.mode()) {
            (Some(display), _, _) => display.is_visible(),
            (None, Some(gate), _) => gate.is_on(),
            (None, None, Some(mode)) => crate::store::GeneralSettings::load().input_shown(mode),
            (None, None, None) => false,
        };
    }

    pub fn input_shown(&self) -> bool {
        self.input_shown
    }

    pub fn input_switch_available(&self) -> bool {
        use frameever_recording::sources::screen_capture::ScreenCaptureTarget;
        let screen_recorded = !matches!(
            self.capture_target(),
            None | Some(ScreenCaptureTarget::CameraOnly | ScreenCaptureTarget::AudioOnly)
        );
        match self.mode() {
            Some(recording::RecordingMode::Instant) => self.input_display.is_some(),
            Some(recording::RecordingMode::Studio) => screen_recorded,
            None => false,
        }
    }

    pub fn toggle_input_shown(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.mode().filter(|_| self.input_switch_available()) else {
            return;
        };
        let shown = !self.input_shown;
        if let Some(display) = &self.input_display {
            display.set_visible(shown);
        }
        if let Some(gate) = &self.input_gate {
            gate.set(shown);
        }
        if !crate::store::set_input_shown(mode, shown) {
            tracing::warn!("Could not save the input display setting");
        }
        self.input_shown = shown;
        cx.notify();
    }

    pub fn set_mic_muted(&mut self, muted: bool, cx: &mut Context<Self>) {
        let Some(mute) = self
            .active
            .as_ref()
            .and_then(|active| active.mic_mute.clone())
        else {
            return;
        };
        if self.mic_muted == muted {
            return;
        }
        self.mic_muted = muted;
        mute.store(muted, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn mute_for_push_to_talk(&self, active: &ActiveRecording) -> bool {
        let muted = mic_starts_muted(self.mode(), crate::hotkeys::push_to_talk_set());
        if let Some(mute) = &active.mic_mute {
            mute.store(muted, std::sync::atomic::Ordering::Relaxed);
        }
        muted
    }

    /// `set_editor_recording_target` (`src-tauri/src/lib.rs:3166-3172`):
    /// arm (or disarm) the editor project the next studio recording appends
    /// into. No phase guard here -- the guard lives at the call sites, the way
    /// the Tauri command is a bare state write.
    pub fn set_editor_recording_target(&mut self, target: Option<std::path::PathBuf>) {
        self.editor_recording_target = target;
    }

    /// `EditorRecordingTarget::current`.
    pub fn editor_recording_target(&self) -> Option<std::path::PathBuf> {
        self.editor_recording_target.clone()
    }

    /// `EditorRecordingTarget::take` -- the consuming read both finish paths
    /// use, so the target clears no matter how the recording ended.
    pub fn take_editor_recording_target(&mut self) -> Option<std::path::PathBuf> {
        self.editor_recording_target.take()
    }

    pub fn set_controls_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.controls_open != open {
            self.controls_open = open;
            cx.notify();
        }
    }

    pub fn countdown_remaining(&self) -> Option<u32> {
        self.countdown_remaining
    }

    pub fn countdown_cue_started(&self) -> bool {
        self.countdown_cue_started
    }

    #[cfg(test)]
    pub(crate) fn count_down_from(&mut self, remaining: u32, cx: &mut Context<Self>) {
        self.phase = Phase::Starting;
        self.countdown_remaining = Some(remaining);
        cx.notify();
    }

    pub fn skip_countdown(&mut self, _cx: &mut Context<Self>) {
        if self.phase == Phase::Starting
            && self
                .countdown_remaining
                .is_some_and(|remaining| remaining > 0)
            && let Some(skip) = &self.countdown_skip
            && let Err(error) = skip.try_send(())
        {
            tracing::warn!(%error, "could not skip the recording countdown");
        }
    }

    pub(crate) fn preparing_studio_editor(&self) -> Option<&PreparingStudioEditor> {
        self.preparing_studio_editor
            .as_ref()
            .filter(|pending| pending.generation == self.recording_generation)
    }

    pub(crate) fn preparing_studio_editor_mut(&mut self) -> Option<&mut PreparingStudioEditor> {
        self.preparing_studio_editor
            .as_mut()
            .filter(|pending| pending.generation == self.recording_generation)
    }

    pub(crate) fn take_preparing_studio_editor(&mut self) -> Option<PreparingStudioEditor> {
        self.preparing_studio_editor.take()
    }

    pub(crate) fn capture_stopped_for_editor(&self) -> bool {
        self.phase == Phase::Stopping
            && self
                .preparing_studio_editor()
                .is_some_and(|pending| pending.capture_stopped)
    }

    pub fn start(&mut self, config: StartConfig, cx: &mut Context<Self>) {
        if self.phase != Phase::Idle {
            return;
        }
        if !crate::menus::recording_start_allowed(cx) {
            cx.notify();
            return;
        }
        self.stop_recording_monitors(cx);
        self.failure_monitor = None;
        self.recording_generation = self.recording_generation.wrapping_add(1);
        self.preparing_studio_editor = None;
        let generation = self.recording_generation;
        let countdown = crate::store::GeneralSettings::load()
            .recording_countdown
            .unwrap_or(0);
        let mut config = config;
        let restart_excluded = config.excluded_windows.clone();
        let countdown_window =
            crate::app_windows::open_countdown(&config, cx.entity(), countdown, cx);
        self.countdown_overlay_unavailable = countdown > 0 && countdown_window.is_none();
        config.excluded_windows.extend(countdown_window);
        self.countdown_cue_started = false;
        let (skip_sender, skip_receiver) = flume::unbounded();
        self.countdown_skip = Some(skip_sender);
        let start_gate = frameever_recording::RecordingStartGate::new();
        let config = StartConfig {
            start_gate: Some(start_gate.clone()),
            ..config
        };
        self.start_gate = Some(start_gate);
        self.start_cue = crate::app_sounds::prime_recording_start_sound();
        self.discard_primed(cx);
        self.primed_ready = Some(tokio::sync::watch::channel(false).0);
        self.pause_control.invalidate();
        self.pause_control.uncertain = false;
        self.pause_control_error = None;
        self.pipeline_failed = false;
        self.phase = Phase::Starting;
        self.error = None;
        self.input_failures = InputFailures::default();
        self.storage_warning = false;
        self.window_minimized = false;
        self.storage_notice = None;
        self.capture_source_lost = false;
        self.screen_trouble = None;
        self.stopped_for_low_storage = false;
        self.stopped_elapsed = None;
        self.last_config = Some(StartConfig {
            excluded_windows: restart_excluded,
            ..config.clone()
        });
        // `Some(0)` keeps the controls in their pre-start state while the cue plays.
        self.countdown_remaining = Some(countdown);
        cx.notify();

        if countdown <= 1 {
            self.prime_engine(config.clone(), generation, cx);
        }
        let initial_cue = (countdown == 0).then(|| self.play_start_cue(cx));

        cx.spawn(async move |this, cx| {
            let mut pending_cue = initial_cue;
            loop {
                let skipped = if let Some(cue) = pending_cue.take() {
                    cue.await;
                    false
                } else {
                    let timer = cx.background_executor().timer(Duration::from_secs(1));
                    matches!(
                        futures_util::future::select(
                            std::pin::pin!(timer),
                            std::pin::pin!(skip_receiver.recv_async())
                        )
                        .await,
                        futures_util::future::Either::Right((Ok(()), _))
                    )
                };
                let keep_waiting = this
                    .update(cx, |this, cx| {
                        match countdown_advance_on_skip(
                            this.phase,
                            this.recording_generation,
                            generation,
                            this.countdown_remaining,
                            skipped,
                        ) {
                            CountdownAdvance::Ignore => false,
                            CountdownAdvance::Tick(remaining) => {
                                this.countdown_remaining = Some(remaining);
                                if remaining == 1 {
                                    this.prime_engine(config.clone(), generation, cx);
                                }
                                cx.notify();
                                true
                            }
                            CountdownAdvance::PlaySound => {
                                if this
                                    .countdown_remaining
                                    .is_some_and(|remaining| remaining > 1)
                                {
                                    this.prime_engine(config.clone(), generation, cx);
                                }
                                this.countdown_remaining = Some(0);
                                pending_cue = Some(this.play_start_cue(cx));
                                cx.notify();
                                true
                            }
                            CountdownAdvance::Start => {
                                this.countdown_remaining = None;
                                this.countdown_cue_abort = None;
                                this.activate_primed(cx);
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep_waiting {
                    return;
                }
            }
        })
        .detach();
    }

    /// Plays the start cue; the returned future completes once the recording's
    /// start gate is armed, whether the cue played, failed or was aborted.
    fn play_start_cue(
        &mut self,
        cx: &mut Context<Self>,
    ) -> std::pin::Pin<Box<dyn Future<Output = ()>>> {
        let gate = self.start_gate.clone().unwrap_or_default();
        let cue = self.start_cue.take();
        let primed = self.primed_ready.as_ref().map(|ready| ready.subscribe());
        let (cue_started, cue_events) = flume::bounded(1);
        let generation = self.recording_generation;
        cx.spawn(async move |this, cx| {
            if cue_events.recv_async().await.is_ok() {
                this.update(cx, |this, cx| {
                    if countdown_cue_is_current(
                        this.phase,
                        this.recording_generation,
                        generation,
                        this.countdown_remaining,
                    ) {
                        this.countdown_cue_started = true;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
        let (abort, registration) = futures_util::future::AbortHandle::new_pair();
        self.countdown_cue_abort = Some(abort);
        let task = gpui_tokio::Tokio::spawn(
            cx,
            futures_util::future::Abortable::new(
                play_cue_when_primed(primed, gate, move |gate| async move {
                    if let Err(error) = cue_started.send(()) {
                        tracing::debug!(%error, "countdown cue observer closed");
                    }
                    match cue {
                        Some(cue) => crate::app_sounds::play_recording_start_sound(cue, gate).await,
                        None => {
                            gate.arm();
                        }
                    }
                }),
                registration,
            ),
        );
        Box::pin(async move {
            let _ = task.await;
        })
    }

    fn abort_start_cue(&mut self) {
        if let Some(abort) = self.countdown_cue_abort.take() {
            abort.abort();
        }
        self.start_cue = None;
    }

    fn prime_engine(&mut self, config: StartConfig, generation: u64, cx: &mut Context<Self>) {
        if self.phase != Phase::Starting || self.recording_generation != generation {
            return;
        }
        if !crate::menus::recording_start_allowed(cx) {
            self.finish(cx);
            return;
        }

        let camera_ready = crate::app_windows::camera_capture_ready(config.mode, cx);
        let start = recording::start(config);
        let discarding = self.discarding.take();
        let preparation = gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(ready) = camera_ready.map_err(anyhow::Error::msg)? {
                tokio::time::timeout(Duration::from_millis(1500), ready.recv_async())
                    .await
                    .map_err(|_| {
                        anyhow::Error::msg(t!("Camera controls did not hide before recording"))
                    })?
                    .map_err(|error| {
                        anyhow::Error::msg(t!(
                            "Camera capture preparation failed: {error}",
                            error = error
                        ))
                    })?;
                #[cfg(windows)]
                tokio::time::timeout(
                    Duration::from_millis(1500),
                    tokio::task::spawn_blocking(crate::platform::flush_camera_capture_frame),
                )
                .await
                .map_err(|_| anyhow::Error::msg(t!("Camera capture compositor timed out")))?
                .map_err(|error| {
                    anyhow::Error::msg(t!(
                        "Camera capture compositor task failed: {error}",
                        error = error
                    ))
                })?
                .map_err(anyhow::Error::msg)?;
            }
            if let Some(discarding) = discarding
                && tokio::time::timeout(Duration::from_secs(5), discarding)
                    .await
                    .is_err()
            {
                tracing::warn!("previous recording start is still tearing down; starting anyway");
            }
            Ok::<(), anyhow::Error>(())
        });
        cx.spawn(async move |this, cx| {
            let prepared = preparation.await;
            let task = this
                .update(cx, |this, cx| {
                    if this.recording_generation != generation || this.phase != Phase::Starting {
                        return None;
                    }
                    Some(gpui_tokio::Tokio::spawn(cx, async move {
                        prepared
                            .map_err(anyhow::Error::from)
                            .and_then(std::convert::identity)
                            .map_err(|error| error.context(CameraCapturePreparationFailed))?;
                        start.await
                    }))
                })
                .ok()
                .flatten();
            let Some(task) = task else { return };
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.recording_generation != generation || this.phase != Phase::Starting {
                    if let Ok(Ok(active)) = result {
                        this.discard_stale_start(active, cx);
                    }
                    return;
                }
                match result {
                    Ok(Ok(active)) => {
                        if this.countdown_remaining.is_some() {
                            this.mute_for_push_to_talk(&active);
                            this.primed = Some(active);
                            if let Some(ready) = &this.primed_ready {
                                ready.send_replace(true);
                            }
                        } else {
                            this.activate(active, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        tracing::error!("recording failed to start: {error:#}");
                        this.error = Some(
                            error
                                .downcast_ref::<CameraCapturePreparationFailed>()
                                .map_or_else(|| format!("{error:#}"), ToString::to_string),
                        );
                        this.abort_start_cue();
                        this.countdown_remaining = None;
                        {
                            this.phase = Phase::Idle;
                        }
                    }
                    Err(join_error) => {
                        tracing::error!("recording start task died: {join_error}");
                        this.error = Some(t!("Recording task failed.").into());
                        this.abort_start_cue();
                        this.countdown_remaining = None;
                        {
                            this.phase = Phase::Idle;
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn activate_primed(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.primed.take() {
            self.activate(active, cx);
        }
    }

    fn activate(&mut self, active: ActiveRecording, cx: &mut Context<Self>) {
        tracing::info!(dir = %active.project_dir.display(), "recording started");
        let project_dir = active.project_dir.clone();
        let done = active.done_fut();
        self.mic_muted = self.mute_for_push_to_talk(&active) && active.mic_mute.is_some();
        self.input_display = active.live_input_display();
        self.input_gate = active.studio_input_gate();
        self.sync_input_shown();
        self.active = Some(active);
        self.phase = Phase::Recording { paused: false };
        crate::automation::recording_started(&project_dir);
        self.countdown_overlay_unavailable = false;
        self.clock = Some(RecordedClock::start(Instant::now()));
        self.chapter_markers = Some(ChapterMarkerLog::new(project_dir.clone()));
        self.auto_stop_limit =
            auto_stop_limit(crate::store::GeneralSettings::load().recording_auto_stop_minutes);
        self.start_cue = None;
        if self.mode() == Some(recording::RecordingMode::Studio) {
            crate::app_windows::prewarm_shared_wgpu_device(cx);
        }
        self.monitor_storage(project_dir, cx);
        self.monitor_auto_stop(cx);
        self.monitor_input(InputKind::Camera, cx);
        self.monitor_input(InputKind::Microphone, cx);
        self.monitor_recording_failure(done, cx);
        cx.notify();
    }

    fn discard_primed(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.primed.take() {
            self.discard_stale_start(active, cx);
        }
    }

    fn discard_stale_start(&mut self, active: ActiveRecording, cx: &mut Context<Self>) {
        let previous = self.discarding.take();
        self.discarding = Some(gpui_tokio::Tokio::spawn(cx, async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let discarded = active.cancel_and_delete().await;
            if let Err(error) = discarded {
                tracing::warn!(%error, "discarding a cancelled recording start failed");
            }
        }));
    }

    fn monitor_recording_failure(
        &mut self,
        done: frameever_recording::DoneFut,
        cx: &mut Context<Self>,
    ) {
        let generation = self.recording_generation;
        let task = gpui_tokio::Tokio::spawn(cx, done);
        self.failure_monitor = Some(cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let source_lost = capture_ended_cleanly(&outcome);
            let error = match outcome {
                Ok(Ok(())) => t!("Recording ended unexpectedly.").to_string(),
                Ok(Err(error)) => error.to_string(),
                Err(error) => t!("Recording completion task failed: {error}", error = error),
            };
            this.update(cx, |this, cx| {
                if !recording_failure_is_current(this.phase, this.recording_generation, generation)
                    || this.active.is_none()
                {
                    return;
                }
                if source_lost {
                    tracing::warn!("capture source went away; stopping and saving the recording");
                    this.capture_source_lost = true;
                    this.stop(cx);
                    cx.notify();
                    return;
                }
                tracing::error!(%error, "recording pipeline failed");
                this.pipeline_failed = true;
                this.error = Some(error);
                this.stop(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn monitor_input(&mut self, kind: InputKind, cx: &mut Context<Self>) {
        *self.input_monitor(kind) = None;
        let Some(input) = self.last_config.as_ref().and_then(|config| match kind {
            InputKind::Microphone => config.microphone.clone().map(WatchedInput::Microphone),
            InputKind::Camera => config.camera.clone().map(WatchedInput::Camera),
        }) else {
            return;
        };
        let generation = self.recording_generation;
        let task = cx.spawn(async move |this, cx| {
            let mut marked_lost = false;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let is_current = this
                    .update(cx, |this, _| {
                        matches!(this.phase, Phase::Recording { .. })
                            && this.recording_generation == generation
                    })
                    .unwrap_or(false);
                if !is_current {
                    if marked_lost && kind == InputKind::Camera {
                        cx.update(|cx| set_camera_disconnected(false, cx));
                    }
                    return;
                }
                let probe = input.clone();
                let connected = cx
                    .background_executor()
                    .spawn(async move { probe.connected() })
                    .await;
                let Some(lost) = input_link_change(marked_lost, connected) else {
                    continue;
                };
                marked_lost = lost;
                if lost {
                    tracing::warn!(
                        ?kind,
                        "input disconnected during the recording; recording continues"
                    );
                } else {
                    tracing::info!(?kind, "input reconnected during the recording");
                }
                if this
                    .update(cx, |this, cx| this.set_input_lost(kind, lost, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        *self.input_monitor(kind) = Some(task);
    }

    fn input_monitor(&mut self, kind: InputKind) -> &mut Option<Task<()>> {
        match kind {
            InputKind::Microphone => &mut self.microphone_monitor,
            InputKind::Camera => &mut self.camera_monitor,
        }
    }

    fn set_input_lost(&mut self, kind: InputKind, lost: bool, cx: &mut Context<Self>) {
        match kind {
            InputKind::Microphone => {
                self.mic_disconnected = lost;
                cx.notify();
            }
            InputKind::Camera => set_camera_disconnected(lost, cx),
        }
    }

    pub fn change_input(&mut self, choice: InputChoice, cx: &mut Context<Self>) {
        let kind = choice.kind();
        let Some(ticket) = self
            .input_change_gate()
            .begin(kind, self.input_change.wrapping_add(1))
        else {
            return;
        };
        let Some(previous) = self.current_input(kind, cx) else {
            return;
        };
        if self.mode() == Some(crate::recording::RecordingMode::Instant) {
            self.change_instant_input(choice, previous, ticket, cx);
            return;
        }
        let in_place = kind == InputKind::Camera && !self.is_paused() && !self.pause_pending();
        let Some(handle) = self.begin_input_change(ticket, !in_place, cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let mut switched = None;
            if in_place {
                let mut steps = StudioSwitch {
                    session: &this,
                    cx: &mut *cx,
                    handle: handle.clone(),
                    kind,
                    ticket,
                    in_place: true,
                };
                match switch_or_restore(&mut steps, &choice, &previous).await {
                    Switched::Unchanged { cause } => {
                        tracing::info!("switching the camera at a segment boundary: {cause:#}");
                        this.update(cx, |this, cx| this.pause_for_input_change(cx))
                            .ok();
                    }
                    other => switched = Some(other),
                }
            }
            let switched = match switched {
                Some(switched) => switched,
                None if wait_until_paused(&this, cx).await => {
                    let mut steps = StudioSwitch {
                        session: &this,
                        cx: &mut *cx,
                        handle,
                        kind,
                        ticket,
                        in_place: false,
                    };
                    switch_or_restore(&mut steps, &choice, &previous).await
                }
                None => Switched::Abandoned,
            };
            this.update(cx, |this, cx| {
                let end = ticket.finish(this.input_change, this.phase);
                if end == InputChangeEnd::Stale {
                    keep_app_on(switched.ended_with(&choice, &previous), &choice, cx);
                    return;
                }
                let resumable = this
                    .capture_target()
                    .is_none_or(|target| can_resume_after(&target, kind, &switched));
                this.changing_input = false;
                this.settle_input_change(&choice, &previous, switched, ticket, cx);
                if end == InputChangeEnd::Resume && resumable {
                    this.toggle_pause(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn change_instant_input(
        &mut self,
        choice: InputChoice,
        previous: InputChoice,
        ticket: InputChangeTicket,
        cx: &mut Context<Self>,
    ) {
        if self.changing_input || !matches!(self.phase, Phase::Recording { .. }) {
            return;
        }
        let switching = match &choice {
            InputChoice::Microphone(label) => {
                let settings = crate::store::RecordingDeviceSettings::for_microphone(label);
                let meter = crate::feeds::Feeds::global(cx).read(cx).mic_meter();
                let Some(switch) = self.active.as_ref().and_then(|active| {
                    active.switch_instant_microphone(label.clone(), settings, meter)
                }) else {
                    return;
                };
                switch.boxed()
            }
            InputChoice::Camera(selection) => {
                let ready = crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
                    feeds.set_camera(Some(selection.clone()), cx);
                    feeds.input_readiness().camera
                });
                async move {
                    let ready =
                        ready.ok_or_else(|| anyhow::anyhow!(t!("The camera is unavailable")))?;
                    ready.await.map_err(anyhow::Error::msg)?;
                    Ok(())
                }
                .boxed()
            }
        };
        self.changing_input = true;
        self.input_change = ticket.change;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let attached = tokio_spawn(cx, switching).await;
            this.update(cx, |this, cx| {
                let switched = match attached {
                    Ok(()) => Switched::Attached(None),
                    Err(cause) => Switched::Unchanged { cause },
                };
                if ticket.finish(this.input_change, this.phase) == InputChangeEnd::Stale {
                    keep_app_on(switched.ended_with(&choice, &previous), &choice, cx);
                    return;
                }
                this.changing_input = false;
                match (&choice, &switched, &previous) {
                    (InputChoice::Microphone(label), Switched::Attached(_), _) => {
                        crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
                            feeds.adopt_recording_microphone(label.clone(), cx)
                        });
                    }
                    (
                        InputChoice::Camera(selection),
                        Switched::Unchanged { .. },
                        InputChoice::Camera(previous),
                    ) => {
                        crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
                            if feeds.camera.as_ref() == Some(selection) {
                                feeds.set_camera(Some(previous.clone()), cx);
                            }
                        });
                    }
                    _ => {}
                }
                this.settle_input_change(&choice, &previous, switched, ticket, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn current_input(&self, kind: InputKind, cx: &App) -> Option<InputChoice> {
        match kind {
            InputKind::Microphone => self.microphone_label().map(InputChoice::Microphone),
            InputKind::Camera => {
                let id = self.camera_id()?;
                let selection = crate::feeds::Feeds::global(cx)
                    .read(cx)
                    .camera
                    .clone()
                    .filter(|selection| selection.id == id)
                    .unwrap_or_else(|| crate::deeplink::camera_selection(id));
                Some(InputChoice::Camera(selection))
            }
        }
    }

    fn begin_input_change(
        &mut self,
        ticket: InputChangeTicket,
        pause: bool,
        cx: &mut Context<Self>,
    ) -> Option<frameever_recording::studio_recording::ActorHandle> {
        if self.changing_input || !matches!(self.phase, Phase::Recording { .. }) {
            return None;
        }
        let handle = self.active.as_ref()?.studio_handle()?;
        if pause {
            self.pause_for_input_change(cx);
        }
        self.changing_input = true;
        self.input_change = ticket.change;
        cx.notify();
        Some(handle)
    }

    fn pause_for_input_change(&mut self, cx: &mut Context<Self>) {
        let changing_input = std::mem::replace(&mut self.changing_input, false);
        if !self.is_paused() {
            self.toggle_pause(cx);
        }
        self.changing_input = changing_input;
    }

    fn settle_input_change(
        &mut self,
        choice: &InputChoice,
        previous: &InputChoice,
        switched: Switched<Option<Arc<std::sync::atomic::AtomicBool>>>,
        ticket: InputChangeTicket,
        cx: &mut Context<Self>,
    ) {
        let kind = choice.kind();
        let (cause, off) = match switched {
            Switched::Abandoned => return,
            Switched::Attached(mute) => {
                self.input_failures.set(kind, None);
                self.input_changed(choice, mute, cx);
                return;
            }
            Switched::Restored { attached, cause } => {
                self.input_changed(previous, attached, cx);
                (cause, false)
            }
            Switched::Unchanged { cause } => (cause, self.input_failures.is_off(kind)),
            Switched::LeftOff { cause } => {
                *self.input_monitor(kind) = None;
                self.set_input_lost(kind, false, cx);
                (cause, true)
            }
        };
        tracing::error!("changing the recording input failed: {cause:#}");
        self.input_failures.set(
            kind,
            Some(InputFailure {
                device: choice.device_name().to_owned(),
                cause: format!("{cause:#}"),
                off,
                attempt: ticket.change,
            }),
        );
    }

    fn input_changed(
        &mut self,
        input: &InputChoice,
        mute: Option<Arc<std::sync::atomic::AtomicBool>>,
        cx: &mut Context<Self>,
    ) {
        match input {
            InputChoice::Microphone(label) => {
                if let Some(mute) = mute {
                    mute.store(self.mic_muted, std::sync::atomic::Ordering::Relaxed);
                    if let Some(active) = self.active.as_mut() {
                        active.mic_mute = Some(mute);
                    }
                }
                if let Some(config) = self.last_config.as_mut() {
                    config.microphone = Some(label.clone());
                    config.device_settings.microphone =
                        crate::store::RecordingDeviceSettings::for_microphone(label);
                }
                if !crate::store::set_recording_microphone_name(Some(label)) {
                    tracing::warn!("Could not save the selected microphone");
                }
                self.mic_disconnected = false;
            }
            InputChoice::Camera(selection) => {
                if let Some(config) = self.last_config.as_mut() {
                    config.camera = Some(selection.id.clone());
                    config.device_settings.camera =
                        crate::store::RecordingDeviceSettings::for_camera(
                            &selection.device_id,
                            selection.model_id.as_ref(),
                        );
                }
                if !crate::store::set_recording_camera_id(Some(&selection.id)) {
                    tracing::warn!("Could not save the selected camera");
                }
                set_camera_disconnected(false, cx);
            }
        }
        self.monitor_input(input.kind(), cx);
    }

    fn stop_recording_monitors(&mut self, cx: &mut Context<Self>) {
        self.storage_monitor = None;
        self.auto_stop_monitor = None;
        self.camera_monitor = None;
        self.microphone_monitor = None;
        self.mic_disconnected = false;
        self.changing_input = false;
        self.input_change = self.input_change.wrapping_add(1);
        set_camera_disconnected(false, cx);
    }

    fn monitor_auto_stop(&mut self, cx: &mut Context<Self>) {
        self.auto_stop_monitor = None;
        if self.auto_stop_limit.is_none() {
            return;
        }
        let generation = self.recording_generation;
        self.auto_stop_monitor = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |this, cx| {
                        if !matches!(this.phase, Phase::Recording { .. })
                            || this.recording_generation != generation
                        {
                            return None;
                        }
                        let left = auto_stop_time_left(this.auto_stop_limit, this.elapsed())?;
                        if left.is_zero() {
                            tracing::info!("auto-stop limit reached; stopping the recording");
                            this.stop(cx);
                            return None;
                        }
                        Some(left.max(Duration::from_millis(20)))
                    })
                    .ok()
                    .flatten();
                let Some(wait) = wait else {
                    return;
                };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    fn monitor_storage(&mut self, project_dir: std::path::PathBuf, cx: &mut Context<Self>) {
        self.storage_monitor = None;
        let kind = if self.mode() == Some(recording::RecordingMode::Studio) {
            FinalizationKind::Studio
        } else {
            FinalizationKind::Instant
        };
        let recorded_window = self
            .last_config
            .as_ref()
            .filter(|config| {
                recording::records_window_alone(config, &crate::store::GeneralSettings::load())
            })
            .and_then(|config| config.target.window());
        let task = cx.spawn(async move |this, cx| {
            let mut check_failed = false;
            let mut storage_monitor = RecordingStorageMonitor::new(kind);
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let is_current = |session: &Self| {
                    matches!(session.phase, Phase::Recording { .. })
                        && session
                            .active
                            .as_ref()
                            .is_some_and(|active| active.project_dir == project_dir)
                };
                let watching = this.update(cx, |this, cx| {
                    let minimized = recorded_window
                        .as_ref()
                        .is_some_and(crate::foreign_window::is_minimized);
                    if is_current(this) && this.window_minimized != minimized {
                        this.window_minimized = minimized;
                        cx.notify();
                    }
                    is_current(this)
                });
                if !watching.unwrap_or(false) {
                    return;
                }
                let path = project_dir.clone();
                let (next_monitor, result) = cx
                    .background_executor()
                    .spawn(async move {
                        let result = storage_monitor.sample(&path);
                        (storage_monitor, result)
                    })
                    .await;
                storage_monitor = next_monitor;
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
                if !this
                    .update(cx, |this, cx| {
                        if !is_current(this) {
                            return false;
                        }
                        match storage.status() {
                            DiskSpaceStatus::Exhausted => {
                                log_storage(
                                    storage,
                                    "Recording storage is low; stopping to save the recording",
                                );
                                this.storage_warning = true;
                                this.stopped_for_low_storage = true;
                                this.storage_notice = Some(
                                    t!("Low storage. Stopping and saving your recording…").into(),
                                );
                                this.stop(cx);
                                false
                            }
                            status => {
                                let warning = status == DiskSpaceStatus::Low;
                                if warning != this.storage_warning {
                                    log_storage(
                                        storage,
                                        if warning {
                                            "Recording storage is low; stopping soon to save the recording"
                                        } else {
                                            "Recording storage warning cleared"
                                        },
                                    );
                                    this.storage_warning = warning;
                                    cx.notify();
                                }
                                true
                            }
                        }
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
        });
        self.storage_monitor = Some(task);
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Starting && self.countdown_remaining.is_some() {
            self.countdown_remaining = None;
            self.finish(cx);
            return;
        }
        if !matches!(self.phase, Phase::Recording { .. }) {
            return;
        }
        self.stop_recording_monitors(cx);
        #[cfg(not(windows))]
        {
            self.failure_monitor = None;
        }
        let Some(active) = self.active.as_ref() else {
            return;
        };
        #[cfg(windows)]
        active.mark_stop_requested();
        let chapter_markers = self.chapter_markers.clone();
        let stop_generation = self.recording_generation;
        let phase_before_stop = self.phase;
        let low_storage = self.stopped_for_low_storage;
        let recording_failed = self.pipeline_failed;
        #[cfg(any(target_os = "macos", windows))]
        let original_failure = recording_failed.then(|| self.error.clone()).flatten();
        let studio_project_path = active.project_dir.clone();
        let instant_rules_hold = (self.mode() == Some(recording::RecordingMode::Instant))
            .then(|| crate::automation::hold_instant_rules(&active.project_dir))
            .flatten();
        let stop_elapsed = self.elapsed();
        let studio_behaviour = (self.mode() == Some(recording::RecordingMode::Studio)).then(|| {
            crate::automation::studio_editor_behaviour(
                &active.project_dir,
                stop_elapsed,
                crate::store::GeneralSettings::load().post_studio_recording_behaviour,
            )
        });
        self.studio_behaviour = studio_behaviour;
        self.instant_behaviour =
            (self.mode() == Some(recording::RecordingMode::Instant)).then(|| {
                crate::automation::instant_behaviour(
                    &active.project_dir,
                    crate::store::GeneralSettings::load().post_instant_recording_behaviour,
                )
            });
        let camera_snapshot = self.last_config.as_ref().and_then(|config| {
            (config.mode == recording::RecordingMode::Studio
                && (config.camera.is_some() || config.camera_picture.is_some()))
            .then(|| crate::app_windows::studio_camera_snapshot(&config.target, cx))
            .flatten()
        });
        let (studio_progress, studio_finalization) = if prepares_studio_editor(
            self.mode(),
            low_storage,
            recording_failed,
            self.editor_recording_target.is_some(),
            studio_behaviour == Some(crate::store::PostStudioBehaviour::OpenEditor),
        ) {
            let (publisher, finalization) = recording::StudioFinalization::channel(
                studio_project_path.clone(),
                self.recording_generation,
            );
            publisher.set_camera_snapshot(camera_snapshot);
            (Some(publisher), Some(finalization))
        } else {
            (None, None)
        };
        let rules_elapsed = (!low_storage).then_some(stop_elapsed);
        #[cfg(windows)]
        let retained_stop = recording_failed
            .then(|| active.failed_stop_handle())
            .or_else(|| {
                active.clean_studio_stop_handle(studio_progress, camera_snapshot, rules_elapsed)
            });
        #[cfg(target_os = "macos")]
        let retained_stop = recording_failed
            .then(|| active.failed_stop_handle())
            .or_else(|| {
                active.clean_studio_stop_handle(studio_progress, camera_snapshot, rules_elapsed)
            });
        let retains_active = retained_stop.is_some();
        let stop_future: recording::CaptureStopFuture = match retained_stop {
            Some(future) => future,
            None => {
                let active = self.active.take().unwrap();
                Box::pin(async move { (true, active.stop(camera_snapshot).await) })
            }
        };
        let stop_future: recording::CaptureStopFuture = Box::pin(async move {
            if let Some(log) = chapter_markers {
                log.save_or_log();
            }
            stop_future.await
        });
        self.stopped_elapsed = Some(self.elapsed());
        self.pause_control.cancel_for_stop();
        self.phase = Phase::Stopping;
        self.preparing_studio_editor =
            studio_finalization.map(|finalization| PreparingStudioEditor {
                generation: self.recording_generation,
                project_path: studio_project_path,
                finalization,
                capture_stopped: false,
                presentation: StudioEditorPresentation::Pending,
            });
        cx.notify();

        let stop_sound = Arc::new(Once::new());
        let task = gpui_tokio::Tokio::spawn(cx, stop_future);
        if let Some(pending) = self.preparing_studio_editor.clone() {
            let stop_sound = stop_sound.clone();
            let finalization = pending.finalization.clone();
            let captured =
                gpui_tokio::Tokio::spawn(cx, async move { finalization.wait_for_capture().await });
            cx.spawn(async move |this, cx| {
                if !matches!(captured.await, Ok(true)) {
                    return;
                }
                this.update(cx, |this, cx| {
                    if this.recording_generation != pending.generation || this.phase != Phase::Stopping { return; }
                    if let Some(current) = this.preparing_studio_editor_mut()
                        && current.finalization.same_job(&pending.finalization)
                    {
                        current.capture_stopped = true;
                        stop_sound.call_once(crate::app_sounds::play_recording_stop);
                        tracing::info!(path = %current.project_path.display(), "Studio capture stopped; editor preparation can begin");
                        cx.notify();
                    }
                }).ok();
            }).detach();
        }
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.recording_generation != stop_generation || this.phase != Phase::Stopping { return; }
                let capture_stopped = match &result {
                    Ok((stopped, _)) => *stopped,
                    Err(_) => !retains_active,
                };
                if !capture_stopped {
                    this.preparing_studio_editor = None;
                    let error = match result {
                        Ok((_, Err(error))) => format!("{error:#}"),
                        Err(error) => t!("Stop task failed: {error}", error = error),
                        Ok((_, Ok(_))) => t!("Capture stop was not acknowledged").into(),
                    };
                    #[cfg(any(target_os = "macos", windows))]
                    let error = match &original_failure {
                        Some(first) => t!("{first}; cleanup: {error}", first = first, error = error),
                        None => error,
                    };
                    tracing::error!(%error, "Capture cleanup is unconfirmed; retaining Stop control");
                    this.phase = phase_before_stop;
                    this.stopped_elapsed = None;
                    if matches!(this.phase, Phase::Recording { .. })
                        && let Some(active) = &this.active
                    {
                        this.monitor_storage(active.project_dir.clone(), cx);
                    }
                    #[cfg(windows)]
                    let message = if this.mode() == Some(recording::RecordingMode::Studio) {
                        t!("{error}. Studio shutdown remains unconfirmed; recording and files retained.", error = error)
                    } else {
                        t!("{error}. Capture cleanup is unconfirmed. Use Ctrl+Shift+F9 to retry Stop.", error = error)
                    };
                    #[cfg(target_os = "macos")]
                    let message = t!("{error}. Capture cleanup is unconfirmed. Use your recording Stop control to retry.", error = error);
                    this.error = Some(message);
                    cx.notify();
                    return;
                }
                let result = result.map(|(_, result)| result);
                #[cfg(any(target_os = "macos", windows))]
                let result = result.map(|result| result.map_err(|error| match &original_failure {
                    Some(first) => error.context(first.clone()),
                    None => error,
                }));
                if retains_active { this.active = None; }
                match result {
                    Ok(Ok(project_dir)) if recording_failed => {
                        tracing::warn!(dir = %project_dir.display(), "failed recording files preserved");
                    }
                    Ok(Ok(project_dir)) => {
                        // The completion affordance is Recents now: the main
                        // window comes back with this recording at the head of
                        // the carousel, thumbnail and all. Stop used to reveal
                        // the bundle in Finder as a stand-in; the Tauri app
                        // never does that, so it goes with the placeholder it
                        // was standing in for.
                        tracing::info!(dir = %project_dir.display(), "recording finished");
                        this.screen_trouble =
                            crate::recording::take_screen_trouble(&project_dir);
                        if let Some(trouble) = this.screen_trouble {
                            tracing::warn!(
                                ?trouble,
                                "the screen recording had trouble; telling the user"
                            );
                        }
                        stop_sound.call_once(crate::app_sounds::play_recording_stop);
                        this.storage_notice = low_storage.then(|| low_storage_stop_notice(LowStorageStop::Saved));
                        if !low_storage {
                            match this.mode() {
                                Some(crate::recording::RecordingMode::Studio) => {
                                    this.finished_studio = Some(project_dir.clone());
                                    crate::automation::studio_recording_finished(
                                        project_dir,
                                        stop_elapsed,
                                    );
                                }
                                Some(crate::recording::RecordingMode::Instant) => {
                                    this.finished_instant = Some(project_dir.clone());
                                    crate::automation::instant_recording_finished(
                                        project_dir,
                                        instant_rules_hold,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    #[cfg(windows)]
                    Ok(Err(error)) if error.is::<recording::StudioStillSaving>() => {
                        tracing::warn!("Studio recording is still saving; the app is free for a new recording");
                        stop_sound.call_once(crate::app_sounds::play_recording_stop);
                        this.capture_source_lost = false;
                        this.storage_notice = low_storage.then(|| low_storage_stop_notice(LowStorageStop::StillSaving));
                        cx.defer(crate::app_windows::refresh_library_everywhere);
                    }
                    Ok(Err(error)) => {
                        tracing::error!("recording failed to stop cleanly: {error:#}");
                        this.capture_source_lost = false;
                        this.storage_notice = low_storage.then(|| low_storage_stop_notice(LowStorageStop::FilesKept));
                        this.error = Some(format!("{error:#}"));
                    }
                    Err(join_error) => {
                        tracing::error!("recording stop task died: {join_error}");
                        this.capture_source_lost = false;
                        this.storage_notice = low_storage.then(|| low_storage_stop_notice(LowStorageStop::FilesKept));
                        this.error = Some(t!("Stop task failed.").into());
                    }
                }
                this.finish(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        let Phase::Recording { paused } = self.phase else {
            return;
        };
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if !self.can_toggle_pause() {
            return;
        }
        let Some((ticket, registration)) =
            self.pause_control.begin(self.recording_generation, !paused)
        else {
            return;
        };
        let control = if paused {
            active.resume_handle()
        } else {
            active.pause_handle()
        };
        let query_paused = active.is_paused_handle();
        let requested_at = Instant::now();
        cx.notify();
        let task = gpui_tokio::Tokio::spawn(
            cx,
            futures_util::future::Abortable::new(
                run_pause_control(ticket.paused, control, query_paused),
                registration,
            ),
        );
        cx.spawn(async move |this, cx| {
            let outcome = match task.await {
                Ok(Ok(outcome)) => outcome,
                Ok(Err(_)) => return,
                Err(error) => PauseControlOutcome {
                    paused: None,
                    error: Some(t!("Capture control task failed: {error}", error = error)),
                },
            };
            this.update(cx, |this, cx| {
                if !this.pause_control.complete(
                    &ticket,
                    this.recording_generation,
                    this.phase,
                    outcome.paused,
                ) {
                    return;
                }
                if let Some(paused) = outcome.paused {
                    this.phase = Phase::Recording { paused };
                    if let Some(clock) = this.clock.as_mut() {
                        clock.settle(paused, requested_at, Instant::now());
                    }
                }
                if this.pause_control_error.is_some() && this.error == this.pause_control_error {
                    this.error = None;
                }
                this.pause_control_error = outcome.error.map(|error| {
                    t!(
                        "{error}. Use Stop if recording cannot continue safely.",
                        error = error
                    )
                });
                if let Some(error) = &this.pause_control_error {
                    tracing::error!(%error, "pause/resume failed");
                    this.error = Some(error.clone());
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Cancel the live recording and delete its project directory (the bar's
    /// trash button).
    pub fn delete(&mut self, cx: &mut Context<Self>) {
        if self.take_controls_unavailable() {
            return;
        }
        if !matches!(self.phase, Phase::Recording { .. }) {
            return;
        }
        #[cfg(any(target_os = "macos", windows))]
        if self.mode() == Some(recording::RecordingMode::Studio) {
            self.discard_studio_after_stop(None, cx);
            return;
        }
        self.stop_recording_monitors(cx);
        let Some(active) = self.active.take() else {
            return;
        };
        self.phase = Phase::Stopping;
        cx.notify();

        let task = gpui_tokio::Tokio::spawn(cx, active.cancel_and_delete());
        cx.spawn(async move |this, cx| {
            let deleted = match task.await {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    tracing::error!("delete recording: {error:#}");
                    false
                }
                Err(_) => false,
            };
            this.update(cx, |this, cx| {
                this.deleted_recording = deleted;
                this.finish(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The bar's restart button: throw away the live recording and immediately
    /// start a new one with the same config.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if !crate::menus::recording_start_allowed(cx) || self.take_controls_unavailable() {
            return;
        }
        if !matches!(self.phase, Phase::Recording { .. }) {
            return;
        }
        let Some(config) = self
            .last_config
            .clone()
            .and_then(|config| restart_config(config, &self.input_failures))
        else {
            return;
        };
        #[cfg(any(target_os = "macos", windows))]
        if self.mode() == Some(recording::RecordingMode::Studio) {
            self.discard_studio_after_stop(Some(config), cx);
            return;
        }
        self.stop_recording_monitors(cx);
        let Some(active) = self.active.take() else {
            return;
        };
        #[cfg(not(windows))]
        {
            self.failure_monitor = None;
        }
        self.phase = Phase::Starting;
        self.clock = None;
        self.chapter_markers = None;
        cx.notify();

        let task = gpui_tokio::Tokio::spawn(cx, active.cancel_and_delete());
        cx.spawn(async move |this, cx| {
            if let Ok(Err(error)) = task.await {
                tracing::error!("restart: discarding old recording: {error:#}");
            }
            this.update(cx, |this, cx| {
                // Restart bypasses the Idle guard in `start` by construction:
                // we are in `Starting` and `start` would bail, so inline the
                // same transition.
                this.phase = Phase::Idle;
                this.start(config, cx);
            })
            .ok();
        })
        .detach();
    }

    #[cfg(any(target_os = "macos", windows))]
    fn discard_studio_after_stop(&mut self, restart: Option<StartConfig>, cx: &mut Context<Self>) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        let Some(future) = active.studio_delete_handle() else {
            return;
        };
        let directory = active.project_dir.clone();
        let generation = self.recording_generation;
        let phase = self.phase;
        let closed_markers = self.chapter_markers.take().map(|log| log.close());
        self.stop_recording_monitors(cx);
        self.phase = Phase::Stopping;
        cx.notify();
        let task = gpui_tokio::Tokio::spawn(cx, future);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                if this.recording_generation != generation
                    || this.phase != Phase::Stopping
                    || this
                        .active
                        .as_ref()
                        .is_none_or(|active| active.project_dir != directory)
                {
                    return;
                }
                match result {
                    Ok((true, Ok(_))) => {
                        this.active = None;
                        this.deleted_recording = restart.is_none();
                        this.finish(cx);
                        if let Some(config) = restart {
                            this.start(config, cx);
                        }
                    }
                    Ok((true, Err(error))) => {
                        this.active = None;
                        this.finish(cx);
                        this.error = Some(t!(
                            "{error}; discard/restart stopped, local recording retained",
                            error = format!("{error:#}")
                        ));
                        cx.notify();
                    }
                    result => {
                        this.phase = phase;
                        if let Some(markers) = closed_markers {
                            this.chapter_markers =
                                Some(ChapterMarkerLog::resume(directory.clone(), markers));
                        }
                        if matches!(this.phase, Phase::Recording { .. }) {
                            this.monitor_storage(directory.clone(), cx);
                        }
                        this.error = Some(match result {
                            Ok((_, Err(error))) => t!(
                                "{error}; discard/restart stopped, local recording retained",
                                error = format!("{error:#}")
                            ),
                            Err(error) => t!(
                                "Studio discard task failed: {error}; cleanup is unconfirmed",
                                error = error
                            ),
                            _ => t!(
                                "Studio discard stop was not acknowledged; local recording retained"
                            )
                            .into(),
                        });
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.abort_start_cue();
        self.discard_primed(cx);
        self.primed_ready = None;
        self.start_gate = None;
        self.failure_monitor = None;
        self.pause_control.invalidate();
        self.pause_control.uncertain = false;
        self.pause_control_error = None;
        self.pipeline_failed = false;
        self.input_failures = InputFailures::default();
        self.stop_recording_monitors(cx);
        self.countdown_remaining = None;
        self.countdown_skip = None;
        self.countdown_cue_started = false;
        self.countdown_overlay_unavailable = false;
        self.phase = Phase::Idle;
        self.mic_muted = false;
        self.input_display = None;
        self.input_gate = None;
        self.input_shown = false;
        self.storage_warning = false;
        self.window_minimized = false;
        self.stopped_elapsed = None;
        self.clock = None;
        self.chapter_markers = None;
        self.auto_stop_limit = None;
        cx.notify();
    }
}

fn capture_ended_cleanly<E>(
    outcome: &Result<Result<(), frameever_recording::PipelineDoneError>, E>,
) -> bool {
    cfg!(target_os = "macos") && matches!(outcome, Ok(Ok(())))
}

fn recording_failure_is_current(phase: Phase, current: u64, completed: u64) -> bool {
    current == completed && matches!(phase, Phase::Recording { .. })
}

async fn tokio_spawn<T: Send + 'static>(
    cx: &mut gpui::AsyncApp,
    future: impl std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
) -> anyhow::Result<T> {
    let task = cx.update(|cx| gpui_tokio::Tokio::spawn(cx, future));
    task.await.map_err(anyhow::Error::from)?
}

async fn wait_until_paused(
    this: &gpui::WeakEntity<RecordingSession>,
    cx: &mut gpui::AsyncApp,
) -> bool {
    loop {
        let Ok((pending, paused)) =
            this.update(cx, |this, _| (this.pause_pending(), this.is_paused()))
        else {
            return false;
        };
        if !pending {
            return paused;
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

struct StudioSwitch<'a> {
    session: &'a gpui::WeakEntity<RecordingSession>,
    cx: &'a mut gpui::AsyncApp,
    handle: frameever_recording::studio_recording::ActorHandle,
    kind: InputKind,
    ticket: InputChangeTicket,
    in_place: bool,
}

impl SwitchSteps for StudioSwitch<'_> {
    type Device = InputChoice;
    type Attached = Option<Arc<std::sync::atomic::AtomicBool>>;

    async fn detach(&mut self) -> anyhow::Result<()> {
        let handle = self.handle.clone();
        let kind = self.kind;
        let in_place = self.in_place;
        tokio_spawn(self.cx, async move {
            match kind {
                InputKind::Microphone => handle.set_mic_feed(None).await,
                InputKind::Camera if in_place => handle.release_camera_for_switch().await,
                InputKind::Camera => handle.set_camera_feed(None).await,
            }
        })
        .await?;
        self.session
            .update(self.cx, |session, _| {
                if let Some(active) = session.active.as_mut() {
                    match kind {
                        InputKind::Microphone => active.release_owned_microphone(),
                        InputKind::Camera => active.release_owned_camera(),
                    }
                }
            })
            .ok();
        Ok(())
    }

    async fn attach(&mut self, device: &InputChoice) -> anyhow::Result<Self::Attached> {
        let handle = self.handle.clone();
        match device.clone() {
            InputChoice::Microphone(label) => {
                let (actor, ready) = self.session.update(self.cx, |_, cx| {
                    crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
                        feeds.set_microphone(Some(label.clone()), cx);
                        (feeds.mic_actor(), feeds.input_readiness().microphone)
                    })
                })?;
                let actor =
                    actor.ok_or_else(|| anyhow::anyhow!(t!("The microphone is unavailable")))?;
                tokio_spawn(
                    self.cx,
                    recording::attach_microphone(handle, actor, label, ready),
                )
                .await
                .map(Some)
            }
            InputChoice::Camera(selection) => {
                let id = selection.id.clone();
                let (actor, ready) = self.session.update(self.cx, |_, cx| {
                    crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
                        feeds.set_camera(Some(selection), cx);
                        (feeds.camera_actor(), feeds.input_readiness().camera)
                    })
                })?;
                let actor =
                    actor.ok_or_else(|| anyhow::anyhow!(t!("The camera is unavailable")))?;
                tokio_spawn(self.cx, recording::attach_camera(handle, actor, id, ready))
                    .await
                    .map(|()| None)
            }
        }
    }

    fn is_current(&mut self) -> bool {
        self.session
            .update(self.cx, |session, _| {
                self.ticket.finish(session.input_change, session.phase) != InputChangeEnd::Stale
            })
            .unwrap_or(false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    Microphone,
    Camera,
}

struct InputChangeGate {
    mode: Option<crate::recording::RecordingMode>,
    phase: Phase,
    changing_input: bool,
    pause_unavailable: bool,
    started_with_microphone: bool,
    started_with_camera: bool,
    camera_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InputChangeTicket {
    change: u64,
    resume_after: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputChangeEnd {
    Resume,
    StayPaused,
    Stale,
}

impl InputChangeTicket {
    fn finish(&self, change: u64, phase: Phase) -> InputChangeEnd {
        let Phase::Recording { paused } = phase else {
            return InputChangeEnd::Stale;
        };
        if change != self.change {
            InputChangeEnd::Stale
        } else if self.resume_after && paused {
            InputChangeEnd::Resume
        } else {
            InputChangeEnd::StayPaused
        }
    }
}

impl InputChangeGate {
    fn allows(&self, kind: InputKind) -> bool {
        let started_with = match kind {
            InputKind::Microphone => self.started_with_microphone,
            InputKind::Camera => self.started_with_camera,
        };
        let mode_allows = match self.mode {
            Some(crate::recording::RecordingMode::Studio) => true,
            Some(crate::recording::RecordingMode::Instant) => {
                kind == InputKind::Microphone || !self.camera_only
            }
            None => false,
        };
        started_with
            && mode_allows
            && matches!(self.phase, Phase::Recording { .. })
            && !self.changing_input
            && !self.pause_unavailable
    }

    fn begin(&self, kind: InputKind, change: u64) -> Option<InputChangeTicket> {
        self.allows(kind).then_some(InputChangeTicket {
            change,
            resume_after: self.mode == Some(crate::recording::RecordingMode::Studio)
                && self.phase == Phase::Recording { paused: false },
        })
    }
}

fn keep_app_on(ended: &InputChoice, requested: &InputChoice, cx: &mut App) {
    let feeds = crate::feeds::Feeds::global(cx);
    let left_by_switch = match (ended, requested) {
        (InputChoice::Microphone(ended), InputChoice::Microphone(requested)) => feeds
            .read(cx)
            .microphone
            .as_ref()
            .is_some_and(|label| label == ended || label == requested),
        (InputChoice::Camera(ended), InputChoice::Camera(requested)) => feeds
            .read(cx)
            .camera
            .as_ref()
            .is_some_and(|camera| camera == ended || camera == requested),
        _ => false,
    };
    if !left_by_switch {
        return;
    }
    let saved = match ended {
        InputChoice::Microphone(label) => crate::store::set_recording_microphone_name(Some(label)),
        InputChoice::Camera(selection) => {
            crate::store::set_recording_camera_id(Some(&selection.id))
        }
    };
    if !saved {
        tracing::warn!("Could not save the recording input");
    }
    feeds.update(cx, |feeds, cx| match ended {
        InputChoice::Microphone(ended) if feeds.microphone.as_ref() != Some(ended) => {
            feeds.set_microphone(Some(ended.clone()), cx);
        }
        InputChoice::Camera(ended) if feeds.camera.as_ref() != Some(ended) => {
            feeds.set_camera(Some(ended.clone()), cx);
        }
        _ => {}
    });
}

fn restart_config(mut config: StartConfig, failures: &InputFailures) -> Option<StartConfig> {
    if failures.is_off(InputKind::Microphone) {
        config.microphone = None;
        config.mic_feed = None;
        config.device_settings.microphone = None;
    }
    if failures.is_off(InputKind::Camera) {
        if matches!(
            config.target,
            frameever_recording::sources::screen_capture::ScreenCaptureTarget::CameraOnly
        ) {
            return None;
        }
        config.camera = None;
        config.camera_feed = None;
        config.device_settings.camera = None;
    }
    Some(config)
}

fn can_resume_after<T>(
    target: &frameever_recording::sources::screen_capture::ScreenCaptureTarget,
    kind: InputKind,
    switched: &Switched<T>,
) -> bool {
    use frameever_recording::sources::screen_capture::ScreenCaptureTarget;

    !matches!(
        (target, kind, switched),
        (
            ScreenCaptureTarget::CameraOnly,
            InputKind::Camera,
            Switched::LeftOff { .. }
        )
    )
}

#[derive(Clone)]
enum WatchedInput {
    Microphone(String),
    Camera(recording::DeviceOrModelID),
}

impl WatchedInput {
    fn connected(&self) -> bool {
        match self {
            Self::Microphone(label) => {
                frameever_recording::feeds::microphone::MicrophoneFeed::list_names().contains(label)
            }
            Self::Camera(id) => crate::devices::camera_connected(id),
        }
    }
}

#[derive(Clone)]
pub enum InputChoice {
    Microphone(String),
    Camera(crate::feeds::SelectedCamera),
}

impl InputChoice {
    fn kind(&self) -> InputKind {
        match self {
            Self::Microphone(_) => InputKind::Microphone,
            Self::Camera(_) => InputKind::Camera,
        }
    }

    fn device_name(&self) -> &str {
        match self {
            Self::Microphone(label) => label,
            Self::Camera(selection) => &selection.label,
        }
    }
}

fn set_camera_disconnected(disconnected: bool, cx: &mut App) {
    crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| {
        feeds.set_camera_disconnected(disconnected, cx)
    });
}

fn input_link_change(marked_lost: bool, connected: bool) -> Option<bool> {
    (marked_lost == connected).then_some(!connected)
}

#[cfg(test)]
mod camera_watch_tests {
    use super::*;

    #[test]
    fn an_unplugged_camera_is_marked_once_and_cleared_when_it_returns() {
        assert_eq!(input_link_change(false, false), Some(true));
        assert_eq!(input_link_change(true, false), None);
        assert_eq!(input_link_change(true, true), Some(false));
        assert_eq!(input_link_change(false, true), None);
    }
}

#[cfg(test)]
mod low_storage_stop_tests {
    use super::*;

    #[test]
    fn a_low_storage_stop_says_the_recording_was_saved_only_once_it_was() {
        assert!(low_storage_stop_notice(LowStorageStop::Saved).contains("was saved"));
        assert!(!low_storage_stop_notice(LowStorageStop::FilesKept).contains("was saved"));
        #[cfg(windows)]
        {
            let still_saving = low_storage_stop_notice(LowStorageStop::StillSaving);
            assert!(!still_saving.contains("was saved"), "{still_saving}");
            assert!(still_saving.contains("Low storage"), "{still_saving}");
        }
    }
}

#[cfg(test)]
mod countdown_tests {
    use super::*;

    #[tokio::test]
    async fn start_cue_waits_for_the_primed_pipeline() {
        let (ready, primed) = tokio::sync::watch::channel(false);
        let played = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = frameever_recording::RecordingStartGate::new();
        let cue = tokio::spawn({
            let played = played.clone();
            play_cue_when_primed(Some(primed), gate.clone(), move |gate| async move {
                played.store(true, std::sync::atomic::Ordering::SeqCst);
                gate.arm();
            })
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!played.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!gate.is_armed());
        ready.send_replace(true);
        cue.await.unwrap();
        assert!(played.load(std::sync::atomic::Ordering::SeqCst));
        assert!(gate.is_armed());
    }

    #[tokio::test]
    async fn start_cue_stays_silent_when_the_start_is_dropped_before_it_primes() {
        let (ready, primed) = tokio::sync::watch::channel(false);
        let gate = frameever_recording::RecordingStartGate::new();
        let cue = tokio::spawn(play_cue_when_primed(
            Some(primed),
            gate.clone(),
            |_| async {
                panic!("the cue played for a start that never primed");
            },
        ));
        drop(ready);
        cue.await.unwrap();
        assert!(!gate.is_armed());
    }

    #[test]
    fn countdown_ticks_until_the_final_step_before_start() {
        assert_eq!(
            countdown_advance(Phase::Starting, 7, 7, Some(3)),
            CountdownAdvance::Tick(2)
        );
        assert_eq!(
            countdown_advance(Phase::Starting, 7, 7, Some(2)),
            CountdownAdvance::Tick(1)
        );
        assert_eq!(
            countdown_advance(Phase::Starting, 7, 7, Some(1)),
            CountdownAdvance::PlaySound
        );
        assert_eq!(
            countdown_advance(Phase::Starting, 7, 7, None),
            CountdownAdvance::Ignore
        );
    }

    #[test]
    fn cancelled_or_superseded_countdown_cannot_start_capture() {
        assert_eq!(
            countdown_advance(Phase::Idle, 7, 7, Some(1)),
            CountdownAdvance::Ignore
        );
        assert_eq!(
            countdown_advance(Phase::Starting, 8, 7, Some(1)),
            CountdownAdvance::Ignore
        );
        assert_eq!(
            countdown_advance(Phase::Recording { paused: false }, 7, 7, Some(1)),
            CountdownAdvance::Ignore
        );
    }

    #[test]
    fn completed_cue_can_only_start_its_own_pending_recording() {
        assert_eq!(
            countdown_advance(Phase::Starting, 7, 7, Some(0)),
            CountdownAdvance::Start
        );
        for (phase, current) in [(Phase::Idle, 7), (Phase::Starting, 8)] {
            assert_eq!(
                countdown_advance(phase, current, 7, Some(0)),
                CountdownAdvance::Ignore
            );
        }
    }

    #[test]
    fn sound_follows_every_countdown_step_and_precedes_capture() {
        for (remaining, expected) in [
            (3, CountdownAdvance::Tick(2)),
            (2, CountdownAdvance::Tick(1)),
            (1, CountdownAdvance::PlaySound),
            (0, CountdownAdvance::Start),
        ] {
            assert_eq!(
                countdown_advance(Phase::Starting, 7, 7, Some(remaining)),
                expected
            );
        }
    }
}

#[cfg(test)]
mod recording_failure_tests {
    use super::*;

    #[test]
    fn a_capture_that_ends_cleanly_before_stop_is_saved_not_failed() {
        let ended: Result<Result<(), frameever_recording::PipelineDoneError>, ()> = Ok(Ok(()));
        assert_eq!(capture_ended_cleanly(&ended), cfg!(target_os = "macos"));
        let task_died: Result<Result<(), frameever_recording::PipelineDoneError>, ()> = Err(());
        assert!(!capture_ended_cleanly(&task_died));
    }

    #[test]
    fn only_current_recording_failure_can_request_stop() {
        for paused in [false, true] {
            assert!(recording_failure_is_current(
                Phase::Recording { paused },
                4,
                4
            ));
            assert!(!recording_failure_is_current(
                Phase::Recording { paused },
                5,
                4
            ));
        }
    }

    #[test]
    fn late_failure_does_not_interrupt_start_stop_or_idle() {
        for phase in [Phase::Idle, Phase::Starting, Phase::Stopping] {
            assert!(!recording_failure_is_current(phase, 4, 4));
        }
    }
}

#[cfg(test)]
mod pause_control_tests {
    use super::*;

    #[test]
    fn rapid_toggle_does_not_dispatch_a_second_control() {
        let mut state = PauseControlState::default();
        let (ticket, _) = state.begin(1, true).unwrap();
        assert!(state.begin(1, false).is_none());
        assert!(state.complete(&ticket, 1, Phase::Recording { paused: false }, Some(true)));
        assert!(state.begin(1, false).is_some());
    }

    #[test]
    fn late_pause_acknowledgments_cannot_change_a_stopped_or_new_recording() {
        for phase in [Phase::Idle, Phase::Starting, Phase::Stopping] {
            let mut state = PauseControlState::default();
            let (ticket, _) = state.begin(1, true).unwrap();
            assert!(!state.complete(&ticket, 1, phase, Some(true)));
        }
        let mut state = PauseControlState::default();
        let (old, _) = state.begin(1, true).unwrap();
        state.invalidate();
        let (new, _) = state.begin(2, true).unwrap();
        assert!(!state.complete(&old, 2, Phase::Recording { paused: false }, Some(true)));
        assert!(state.complete(&new, 2, Phase::Recording { paused: false }, Some(true)));
    }

    #[test]
    fn a_stop_retry_does_not_accept_a_late_pause_or_resume_unconfirmed_capture() {
        let mut state = PauseControlState::default();
        let (old, _) = state.begin(1, true).unwrap();
        state.cancel_for_stop();
        assert!(state.uncertain);
        assert!(state.begin(1, false).is_none());
        assert!(!state.complete(&old, 1, Phase::Recording { paused: false }, Some(true)));
    }

    #[tokio::test]
    async fn pause_is_not_confirmed_before_the_actor_acknowledges_and_reports_it() {
        let (send, receive) = tokio::sync::oneshot::channel();
        let queried = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = queried.clone();
        let mut control = Box::pin(run_pause_control(
            true,
            async {
                receive.await?;
                Ok(())
            },
            async move {
                observed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(true)
            },
        ));
        assert!(futures_util::poll!(&mut control).is_pending());
        assert!(!queried.load(std::sync::atomic::Ordering::SeqCst));
        send.send(()).unwrap();
        let outcome = control.await;
        assert_eq!(outcome.paused, Some(true));
        assert!(outcome.error.is_none());
    }

    #[tokio::test]
    async fn failed_pause_does_not_claim_capture_is_paused_or_allow_an_unsafe_retry() {
        let outcome = run_pause_control(
            true,
            async { anyhow::bail!("pipeline shutdown failed") },
            async { Ok(false) },
        )
        .await;
        assert_eq!(outcome.paused, None);
        assert!(outcome.error.unwrap().contains("pipeline shutdown failed"));
        let mut state = PauseControlState::default();
        let (ticket, _) = state.begin(1, true).unwrap();
        assert!(state.complete(
            &ticket,
            1,
            Phase::Recording { paused: false },
            outcome.paused
        ));
        assert!(state.uncertain);
        assert!(state.begin(1, true).is_none());
    }

    #[tokio::test]
    async fn failed_resume_preserves_a_confirmed_pause_and_reports_the_failure() {
        let outcome =
            run_pause_control(false, async { anyhow::bail!("input unavailable") }, async {
                Ok(true)
            })
            .await;
        assert_eq!(outcome.paused, Some(true));
        assert!(outcome.error.unwrap().contains("input unavailable"));
    }

    #[tokio::test]
    async fn stop_cancels_an_unstarted_pause_request() {
        let mut state = PauseControlState::default();
        let (_, registration) = state.begin(1, true).unwrap();
        let polled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = polled.clone();
        let control = futures_util::future::Abortable::new(
            async move { observed.store(true, std::sync::atomic::Ordering::SeqCst) },
            registration,
        );
        state.invalidate();
        assert!(control.await.is_err());
        assert!(!polled.load(std::sync::atomic::Ordering::SeqCst));
    }
}

#[cfg(test)]
mod studio_editor_presentation_tests {
    use super::*;

    #[test]
    fn early_editor_only_applies_to_normal_studio_stops_with_open_editor_preference() {
        for mode in [
            None,
            Some(recording::RecordingMode::Instant),
            Some(recording::RecordingMode::Studio),
        ] {
            for flags in 0..16 {
                let low_storage = flags & 1 != 0;
                let failed = flags & 2 != 0;
                let editor_target = flags & 4 != 0;
                let open_editor = flags & 8 != 0;
                let expected = mode == Some(recording::RecordingMode::Studio) && flags == 8;
                assert_eq!(
                    prepares_studio_editor(mode, low_storage, failed, editor_target, open_editor),
                    expected
                );
            }
        }
    }

    #[test]
    fn unsuccessful_or_raced_early_window_creation_keeps_normal_completion_open() {
        assert!(!StudioEditorPresentation::<u32>::Pending.suppresses_completion_open());
        assert!(!StudioEditorPresentation::<u32>::Attempted.suppresses_completion_open());
    }

    #[test]
    fn closing_a_preparing_editor_suppresses_completion_reopening() {
        let mut state = StudioEditorPresentation::Opened(1);
        assert!(state.suppresses_completion_open());
        state.closed(1);
        assert_eq!(state, StudioEditorPresentation::Dismissed);
        assert!(state.suppresses_completion_open());
    }

    #[test]
    fn explicit_reopening_retains_the_new_window_when_the_old_close_arrives() {
        let mut state = StudioEditorPresentation::Opened(1);
        state.closed(1);
        state = StudioEditorPresentation::Opened(2);
        state.closed(1);
        assert_eq!(state, StudioEditorPresentation::Opened(2));
        state.closed(2);
        assert_eq!(state, StudioEditorPresentation::Dismissed);
    }
}

#[cfg(test)]
mod countdown_event_tests {
    use super::*;

    #[test]
    fn skip_countdown_keeps_the_cue_and_rejects_a_cancelled_generation() {
        assert_eq!(
            countdown_advance_on_skip(Phase::Starting, 7, 7, Some(3), true),
            CountdownAdvance::PlaySound
        );
        assert_eq!(
            countdown_advance_on_skip(Phase::Starting, 7, 7, Some(3), false),
            CountdownAdvance::Tick(2)
        );
        assert_eq!(
            countdown_advance_on_skip(Phase::Idle, 7, 7, Some(3), true),
            CountdownAdvance::Ignore
        );
        assert_eq!(
            countdown_advance_on_skip(Phase::Starting, 8, 7, Some(3), true),
            CountdownAdvance::Ignore
        );
    }

    #[test]
    fn only_the_current_countdown_cue_can_switch_the_mark() {
        assert!(countdown_cue_is_current(Phase::Starting, 7, 7, Some(0)));
        assert!(!countdown_cue_is_current(Phase::Starting, 8, 7, Some(0)));
        assert!(!countdown_cue_is_current(Phase::Idle, 7, 7, Some(0)));
        assert!(!countdown_cue_is_current(Phase::Starting, 7, 7, Some(2)));
    }
}

#[cfg(test)]
mod input_change_tests {
    use super::*;
    use crate::recording::RecordingMode;

    fn started_with(
        target: frameever_recording::sources::screen_capture::ScreenCaptureTarget,
    ) -> StartConfig {
        StartConfig {
            mode: RecordingMode::Studio,
            target,
            microphone: Some("USB Microphone".into()),
            camera: Some(recording::DeviceOrModelID::DeviceID("webcam".into())),
            camera_picture: None,
            device_settings: Default::default(),
            input_readiness: Default::default(),
            system_audio: false,
            excluded_windows: Vec::new(),
            camera_feed: None,
            mic_feed: None,
            mic_meter: None,
            start_gate: None,
        }
    }

    fn off(kind: InputKind) -> InputFailures {
        let mut failures = InputFailures::default();
        failures.set(
            kind,
            Some(InputFailure {
                device: "Other".into(),
                cause: "busy".into(),
                off: true,
                attempt: 1,
            }),
        );
        failures
    }

    #[test]
    fn an_instant_window_recording_with_a_camera_records_its_place_on_the_screen() {
        let mut config = started_with(
            frameever_recording::sources::screen_capture::ScreenCaptureTarget::Window {
                id: "7".parse().unwrap(),
            },
        );
        let settings = crate::store::GeneralSettings {
            window_capture_style: crate::store::WindowCaptureStyle::FocusedWindow,
            ..Default::default()
        };
        assert!(recording::records_window_alone(&config, &settings));
        config.mode = RecordingMode::Instant;
        assert!(!recording::records_window_alone(&config, &settings));
        config.camera = None;
        assert!(recording::records_window_alone(&config, &settings));
    }

    #[test]
    fn restart_leaves_out_an_input_that_is_off() {
        use frameever_recording::sources::screen_capture::ScreenCaptureTarget;

        let display = || ScreenCaptureTarget::Display {
            id: "1".parse().unwrap(),
        };
        let config = restart_config(started_with(display()), &off(InputKind::Microphone)).unwrap();
        assert_eq!(config.microphone, None);
        assert!(config.camera.is_some());

        let config = restart_config(started_with(display()), &off(InputKind::Camera)).unwrap();
        assert_eq!(config.camera, None);
        assert!(config.microphone.is_some());

        let config = restart_config(started_with(display()), &InputFailures::default()).unwrap();
        assert!(config.microphone.is_some() && config.camera.is_some());
    }

    #[test]
    fn restart_keeps_a_camera_only_take_whose_camera_is_off() {
        use frameever_recording::sources::screen_capture::ScreenCaptureTarget;

        assert!(
            restart_config(
                started_with(ScreenCaptureTarget::CameraOnly),
                &off(InputKind::Camera)
            )
            .is_none()
        );
    }

    fn studio_recording() -> InputChangeGate {
        InputChangeGate {
            mode: Some(RecordingMode::Studio),
            phase: Phase::Recording { paused: false },
            changing_input: false,
            pause_unavailable: false,
            started_with_microphone: true,
            started_with_camera: false,
            camera_only: false,
        }
    }

    fn instant_recording() -> InputChangeGate {
        InputChangeGate {
            mode: Some(RecordingMode::Instant),
            started_with_camera: true,
            ..studio_recording()
        }
    }

    #[test]
    fn an_instant_take_switches_while_it_keeps_recording() {
        let mut gate = instant_recording();
        for kind in [InputKind::Microphone, InputKind::Camera] {
            let ticket = gate.begin(kind, 1).unwrap();
            assert!(!ticket.resume_after);
            assert_eq!(
                ticket.finish(1, Phase::Recording { paused: false }),
                InputChangeEnd::StayPaused
            );
        }
        gate.changing_input = true;
        assert!(!gate.allows(InputKind::Microphone));
        gate.changing_input = false;
        gate.pause_unavailable = true;
        assert!(!gate.allows(InputKind::Microphone));
    }

    #[test]
    fn an_instant_camera_only_take_keeps_the_camera_it_records() {
        let gate = InputChangeGate {
            camera_only: true,
            ..instant_recording()
        };
        assert!(gate.allows(InputKind::Microphone));
        assert!(!gate.allows(InputKind::Camera));
    }

    #[test]
    fn a_device_not_used_at_the_start_stays_off_for_this_take() {
        let gate = studio_recording();
        assert!(gate.begin(InputKind::Microphone, 1).is_some());
        assert!(gate.begin(InputKind::Camera, 1).is_none());
        assert!(!gate.allows(InputKind::Camera));
    }

    #[test]
    fn a_change_that_paused_the_take_resumes_it_whether_or_not_it_worked() {
        let ticket = studio_recording().begin(InputKind::Microphone, 1).unwrap();
        assert_eq!(
            ticket.finish(1, Phase::Recording { paused: true }),
            InputChangeEnd::Resume
        );
    }

    #[test]
    fn a_camera_only_take_waits_paused_when_no_camera_opens() {
        use frameever_recording::sources::screen_capture::ScreenCaptureTarget;

        let left_off = || Switched::<()>::LeftOff {
            cause: anyhow::anyhow!("no camera"),
        };
        let target = ScreenCaptureTarget::CameraOnly;
        assert!(!can_resume_after(&target, InputKind::Camera, &left_off()));
        assert!(can_resume_after(
            &target,
            InputKind::Microphone,
            &left_off()
        ));
        assert!(can_resume_after(
            &target,
            InputKind::Camera,
            &Switched::Attached(())
        ));
    }

    #[gpui::test]
    fn no_entry_point_can_pause_during_a_switch_and_stop_ends_the_switch(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            crate::feeds::Feeds::init(cx);
            RecordingSession::init(cx);
            RecordingSession::global(cx).update(cx, |session, cx| {
                session.phase = Phase::Recording { paused: true };
                assert!(session.can_toggle_pause());
                session.changing_input = true;
                assert!(!session.can_toggle_pause());
                assert!(session.take_controls_unavailable());
                assert_eq!(session.confirmed_pause(), None);

                let ticket = InputChangeTicket {
                    change: session.input_change,
                    resume_after: true,
                };
                session.stop_recording_monitors(cx);
                assert_eq!(
                    ticket.finish(session.input_change, session.phase),
                    InputChangeEnd::Stale
                );
                assert_eq!(session.confirmed_pause(), Some(true));
            });
        });
    }

    #[test]
    fn a_take_paused_by_the_user_stays_paused_after_the_change() {
        let mut gate = studio_recording();
        gate.phase = Phase::Recording { paused: true };
        let ticket = gate.begin(InputKind::Microphone, 1).unwrap();
        assert_eq!(
            ticket.finish(1, Phase::Recording { paused: true }),
            InputChangeEnd::StayPaused
        );
    }

    #[test]
    fn a_change_finishing_after_stop_or_restart_touches_nothing() {
        let ticket = studio_recording().begin(InputKind::Microphone, 1).unwrap();
        assert_eq!(
            ticket.finish(2, Phase::Recording { paused: true }),
            InputChangeEnd::Stale
        );
        for phase in [Phase::Idle, Phase::Starting, Phase::Stopping] {
            assert_eq!(ticket.finish(1, phase), InputChangeEnd::Stale);
        }
    }
}

#[derive(Clone)]
struct ChapterMarkerLog {
    project: std::path::PathBuf,
    markers: Arc<std::sync::Mutex<Option<Vec<Duration>>>>,
}

impl ChapterMarkerLog {
    fn new(project: std::path::PathBuf) -> Self {
        Self::resume(project, Vec::new())
    }

    fn resume(project: std::path::PathBuf, markers: Vec<Duration>) -> Self {
        Self {
            project,
            markers: Arc::new(std::sync::Mutex::new(Some(markers))),
        }
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Option<Vec<Duration>>> {
        self.markers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn add(&self, at: Duration) -> usize {
        let mut markers = self.locked();
        let Some(markers) = markers.as_mut() else {
            return 0;
        };
        markers.push(at);
        markers.len()
    }

    fn save(&self) -> std::io::Result<()> {
        let markers = self.locked();
        let Some(markers) = markers.as_ref() else {
            return Ok(());
        };
        frameever_utils::storage::save_chapter_markers(&self.project, markers)
    }

    fn count(&self) -> usize {
        self.locked().as_ref().map_or(0, Vec::len)
    }

    fn close(&self) -> Vec<Duration> {
        self.locked().take().unwrap_or_default()
    }

    fn save_or_log(&self) {
        if let Err(error) = self.save() {
            tracing::error!(dir = %self.project.display(), "could not save chapter markers: {error}");
        }
    }
}

fn chapter_marker_at(
    mode: Option<recording::RecordingMode>,
    phase: Phase,
    records_into_editor: bool,
    clock: Option<RecordedClock>,
    now: Instant,
) -> Option<Duration> {
    if mode != Some(recording::RecordingMode::Studio)
        || records_into_editor
        || !matches!(phase, Phase::Recording { .. })
    {
        return None;
    }
    clock.map(|clock| clock.recorded_at(now))
}

#[cfg(test)]
mod chapter_marker_tests {
    use super::*;
    use crate::recording::RecordingMode;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn a_marker_lands_at_the_recorded_time_leaving_pauses_out() {
        let start = Instant::now();
        let mut clock = RecordedClock::start(start);
        clock.pause(start + secs(10));
        clock.resume(start + secs(70));
        let recording = Phase::Recording { paused: false };

        assert_eq!(
            chapter_marker_at(
                Some(RecordingMode::Studio),
                recording,
                false,
                Some(clock),
                start + secs(75)
            ),
            Some(secs(15))
        );
    }

    #[test]
    fn a_marker_pressed_while_paused_lands_at_the_pause_point() {
        let start = Instant::now();
        let mut clock = RecordedClock::start(start);
        clock.pause(start + secs(20));

        assert_eq!(
            chapter_marker_at(
                Some(RecordingMode::Studio),
                Phase::Recording { paused: true },
                false,
                Some(clock),
                start + secs(90)
            ),
            Some(secs(20))
        );
    }

    #[test]
    fn markers_saved_as_each_press_lands_survive_a_take_that_never_stops() {
        use frameever_utils::storage::{ChapterMarker, chapter_markers, create_project};
        let storage = tempfile::tempdir().unwrap();
        let project = create_project(storage.path(), "Take").unwrap();
        let log = ChapterMarkerLog::new(project.clone());

        log.add(secs(3));
        let stale_save = log.clone();
        log.add(secs(9));
        log.save().unwrap();
        stale_save.save().unwrap();
        drop(log);
        drop(stale_save);

        assert_eq!(
            chapter_markers(&project),
            vec![
                ChapterMarker {
                    recorded_at: 3.0,
                    name: None
                },
                ChapterMarker {
                    recorded_at: 9.0,
                    name: None
                },
            ]
        );
    }

    #[test]
    fn stop_saving_again_after_each_press_keeps_one_ordered_list() {
        use frameever_utils::storage::{ChapterMarker, chapter_markers, create_project};
        let storage = tempfile::tempdir().unwrap();
        let project = create_project(storage.path(), "Take").unwrap();
        let log = ChapterMarkerLog::new(project.clone());
        for at in [2, 5, 11] {
            log.add(secs(at));
            log.save().unwrap();
        }

        log.save().unwrap();

        assert_eq!(
            chapter_markers(&project),
            vec![
                ChapterMarker {
                    recorded_at: 2.0,
                    name: None
                },
                ChapterMarker {
                    recorded_at: 5.0,
                    name: None
                },
                ChapterMarker {
                    recorded_at: 11.0,
                    name: None
                },
            ]
        );
    }

    #[test]
    fn a_save_landing_after_the_take_is_discarded_writes_nothing() {
        use frameever_utils::storage::create_project;
        let storage = tempfile::tempdir().unwrap();
        let project = create_project(storage.path(), "Take").unwrap();
        let log = ChapterMarkerLog::new(project.clone());
        log.add(secs(4));
        let late_save = log.clone();

        assert_eq!(log.close(), vec![secs(4)]);
        std::fs::remove_dir_all(&project).unwrap();
        std::fs::create_dir(&project).unwrap();
        late_save.save().unwrap();

        assert!(!project.join("frameever.json").exists());
    }

    #[test]
    fn the_bar_counts_the_marks_of_the_take_until_it_ends() {
        let log = ChapterMarkerLog::new(std::path::PathBuf::from("unused.ever"));
        assert_eq!(log.count(), 0);
        log.add(secs(2));
        log.add(secs(7));
        assert_eq!(log.count(), 2);

        assert_eq!(log.close().len(), 2);
        assert_eq!(log.count(), 0);
        assert_eq!(log.add(secs(9)), 0);
    }

    #[test]
    fn only_a_running_studio_take_of_its_own_project_takes_markers() {
        let start = Instant::now();
        let clock = Some(RecordedClock::start(start));
        let now = start + secs(5);
        let recording = Phase::Recording { paused: false };

        assert_eq!(
            chapter_marker_at(Some(RecordingMode::Instant), recording, false, clock, now),
            None
        );
        assert_eq!(
            chapter_marker_at(Some(RecordingMode::Studio), recording, true, clock, now),
            None
        );
        for phase in [Phase::Idle, Phase::Starting, Phase::Stopping] {
            assert_eq!(
                chapter_marker_at(Some(RecordingMode::Studio), phase, false, clock, now),
                None
            );
        }
        assert_eq!(
            chapter_marker_at(Some(RecordingMode::Studio), recording, false, None, now),
            None
        );
    }
}

fn mic_starts_muted(mode: Option<crate::recording::RecordingMode>, push_to_talk_set: bool) -> bool {
    push_to_talk_set && mode == Some(crate::recording::RecordingMode::Instant)
}

#[cfg(test)]
mod push_to_talk_start_tests {
    use super::*;
    use crate::recording::RecordingMode;

    #[test]
    fn an_instant_take_starts_muted_only_when_push_to_talk_is_set() {
        assert!(mic_starts_muted(Some(RecordingMode::Instant), true));
        assert!(!mic_starts_muted(Some(RecordingMode::Instant), false));
        assert!(!mic_starts_muted(Some(RecordingMode::Studio), true));
        assert!(!mic_starts_muted(None, true));
    }
}
