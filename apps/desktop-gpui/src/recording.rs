//! Recording, through the same engine the Tauri app drives.
//!
//! The construction here mirrors Tauri `src-tauri/src/recording.rs`
//! (`start_recording`): spawn the feed actors, lock the selected devices,
//! acquire ScreenCaptureKit shareable content, then hand everything to the
//! studio/instant actor builder from `frameever-recording`. Everything in this module
//! runs on the tokio runtime (`gpui_tokio`), never on gpui's main thread --
//! kameo actors and the capture pipeline both assume tokio.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, anyhow};

use crate::i18n::t;
use frameever_recording::{
    feeds::{camera, camera::CameraFeed, microphone, microphone::MicrophoneFeed},
    instant_recording,
    recovery::{PreparingStudioJob, PreparingStudioObserver, RecoveryManager},
    sources::screen_capture::ScreenCaptureTarget,
    studio_recording,
};
use futures_util::FutureExt as _;
use kameo::{
    Actor,
    actor::{ActorRef, Spawn as _},
};

pub use frameever_recording::feeds::camera::DeviceOrModelID;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingMode {
    Studio,
    Instant,
}

/// Everything `start` needs, captured from UI state up front so the future is
/// `'static` and owns its inputs. `Clone` because the session keeps the last
/// config around for the bar's restart button.
#[derive(Clone)]
pub struct StartConfig {
    pub mode: RecordingMode,
    pub target: ScreenCaptureTarget,
    /// Microphone by name -- the identity `MicrophoneFeed` keys on.
    pub microphone: Option<String>,
    pub camera: Option<DeviceOrModelID>,
    pub camera_picture: Option<PathBuf>,
    pub device_settings: crate::store::RecordingDeviceSettings,
    pub input_readiness: crate::feeds::InputReadiness,
    pub system_audio: bool,
    /// Our own windows (the recording controls bar; the camera bubble in studio
    /// mode), excluded from capture the way the Tauri app excludes them.
    pub excluded_windows: Vec<scap_targets::WindowId>,
    /// The app-scoped feed actors (running previews/meters). When present a
    /// recording locks these instead of spawning its own -- the Tauri model.
    pub camera_feed: Option<ActorRef<CameraFeed>>,
    pub mic_feed: Option<ActorRef<MicrophoneFeed>>,
    /// The app's mic level meter. A recording that opens its own microphone
    /// feed (the app feed is released while the main window is hidden) feeds
    /// it too, or the recording bar's level would stay empty.
    pub mic_meter: Option<flume::Sender<microphone::MicrophoneSamples>>,
    /// When set, the pipeline is primed behind this gate and records nothing
    /// until the session arms it at the end of the start cue.
    pub start_gate: Option<frameever_recording::RecordingStartGate>,
}

enum Handle {
    // Studio's handle is `Clone`; instant's is not, so it rides in an `Arc`.
    // Both give the owned handles pause/resume need for `'static` futures.
    Studio(studio_recording::ActorHandle),
    Instant(Arc<instant_recording::ActorHandle>),
}

struct RecordingOwnedFeed<A: Actor>(ActorRef<A>);

impl<A: Actor> Drop for RecordingOwnedFeed<A> {
    fn drop(&mut self) {
        self.0.kill();
    }
}

/// A live recording. Stopping consumes it.
pub struct ActiveRecording {
    handle: Handle,
    pub project_dir: PathBuf,
    start_gate: Option<frameever_recording::RecordingStartGate>,
    instant_metadata_lock: Option<Arc<Mutex<()>>>,
    /// Recording-scoped mic mute (payload zeroing at the consumer seam; the
    /// stream cadence is unaffected). `None` when the recording has no mic.
    pub mic_mute: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    owned_microphone: Arc<Mutex<Option<OwnedMicrophone>>>,
    owned_camera: Option<Arc<RecordingOwnedFeed<CameraFeed>>>,
}

struct OwnedMicrophone {
    _feed: Arc<RecordingOwnedFeed<MicrophoneFeed>>,
    _errors: flume::Receiver<cpal::StreamError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScreenTrouble {
    StoppedUpdating(std::time::Duration),
    EncoderReplaced,
}

static SCREEN_TROUBLE: Mutex<Option<(PathBuf, ScreenTrouble)>> = Mutex::new(None);

fn remember_screen_trouble(project: &Path, trouble: Option<ScreenTrouble>) {
    if let Some(trouble) = trouble {
        *SCREEN_TROUBLE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((project.to_path_buf(), trouble));
    }
}

pub(crate) fn take_screen_trouble(project: &Path) -> Option<ScreenTrouble> {
    SCREEN_TROUBLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
        .and_then(|(recording, trouble)| (recording == project).then_some(trouble))
}

async fn finalize_studio(
    completed: studio_recording::CompletedRecording,
    capture_target: ScreenCaptureTarget,
    progress: Option<StudioFinalizationPublisher>,
    camera_snapshot: Option<StudioCameraSnapshot>,
) -> anyhow::Result<PathBuf> {
    let started = std::time::Instant::now();
    let project_path = completed.project_path.clone();
    remember_screen_trouble(
        &project_path,
        completed
            .screen_stopped_updating_at
            .map(ScreenTrouble::StoppedUpdating)
            .or_else(|| {
                completed
                    .screen_encoder_replaced
                    .then_some(ScreenTrouble::EncoderReplaced)
            }),
    );
    let needs_remux = matches!(
        completed.meta.status(),
        frameever_project::StudioRecordingStatus::NeedsRemux
    );
    let claim_progress = progress.clone();
    let completed = tokio::task::spawn_blocking(move || {
        if needs_remux {
            ensure_finalization_storage(
                &project_path,
                frameever_utils::disk_space::FinalizationKind::Studio,
            )?;
        }
        let preparing = claim_progress
            .as_ref()
            .and_then(|progress| progress.claim_preparing(&completed));
        let result = match preparing {
            Some(job) => RecoveryManager::remux_stopped_with_preparing(&completed, job),
            None => RecoveryManager::remux_if_needed(&project_path),
        };
        result.map_err(anyhow::Error::from)?;
        let camera_picture =
            studio_camera_picture(&project_path, completed.meta.camera_path().is_some());
        if let Some(picture) = &camera_picture
            && !set_project_camera_picture(&project_path, picture)
        {
            tracing::warn!("Could not record the camera picture in the project");
        }
        let camera_shown = completed.meta.camera_path().is_some() || camera_picture.is_some();
        let placement = camera_snapshot
            .and_then(|snapshot| snapshot.placement)
            .filter(|_| camera_shown);
        let preset_applied = apply_default_preset_to_project_config(
            &project_path,
            &crate::presets::PresetsStore::load(),
        );
        apply_camera_preview_to_project_config(
            &project_path,
            if camera_picture.is_some() {
                crate::store::BlurMode::Off
            } else {
                camera_snapshot.map_or_else(current_camera_blur, |snapshot| snapshot.blur)
            },
            placement,
            camera_snapshot.filter(|_| camera_shown),
        );
        if !preset_applied {
            let library = serde_json::from_value(serde_json::Value::Object(
                crate::store::store_section("animated_gradients"),
            ))
            .unwrap_or_default();
            apply_animated_gradient_to_project_config(&project_path, &capture_target, &library);
        }
        if crate::store::studio_sound_by_default()
            && let Err(error) = enable_studio_sound(&project_path)
        {
            tracing::warn!(%error, "Could not apply the Studio Sound default");
        }
        if let Err(error) = apply_input_display_setup(&project_path) {
            tracing::warn!(%error, "Could not apply the remembered input display setup");
        }
        Ok::<_, anyhow::Error>(completed)
    })
    .await
    .context("studio finalize task")?
    .context("studio finalize")?;
    tracing::info!(
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "Studio stop remux complete"
    );

    if let Some(progress) = &progress {
        progress.complete(&Ok(completed.project_path.clone()));
    }

    let project_path = completed.project_path.clone();
    tokio::task::spawn_blocking(move || write_studio_stop_thumbnail(&project_path))
        .await
        .context("studio post-finalize task")?;

    Ok(completed.project_path)
}

#[cfg(any(target_os = "macos", windows, test))]
async fn finish_after_capture_stop<T, F>(
    stop: impl Future<Output = (bool, anyhow::Result<T>)>,
    finalize: impl FnOnce(T) -> F,
) -> (bool, anyhow::Result<PathBuf>)
where
    F: Future<Output = anyhow::Result<PathBuf>>,
{
    let (capture_stopped, result) = stop.await;
    if !capture_stopped {
        return (
            false,
            Err(result.err().unwrap_or_else(|| {
                anyhow!(t!(
                    "Studio capture cleanup is unconfirmed; local files preserved"
                ))
            })),
        );
    }
    match result {
        Ok(completed) => {
            let result = std::panic::AssertUnwindSafe(finalize(completed))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| {
                    Err(anyhow!(
                        "Studio finalization task panicked after capture stopped"
                    ))
                });
            (true, result)
        }
        Err(error) => (true, Err(error)),
    }
}

#[cfg(windows)]
const STUDIO_FINISH_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct StudioStillSaving;

#[cfg(windows)]
impl std::fmt::Display for StudioStillSaving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t!("The recording is still saving in the background."))
    }
}

#[cfg(windows)]
impl std::error::Error for StudioStillSaving {}

#[cfg(windows)]
async fn finish_late_studio_stop(
    finishing: studio_recording::StudioFinishing,
    capture_target: ScreenCaptureTarget,
    camera_snapshot: Option<StudioCameraSnapshot>,
    rules_elapsed: Option<std::time::Duration>,
) -> (bool, anyhow::Result<PathBuf>) {
    let path = finishing.project_path().to_path_buf();
    let tracks = finishing.clone();
    let locked_until_finalized = finishing.clone();
    let save = tokio::spawn(async move {
        let _locked_until_finalized = locked_until_finalized;
        finish_after_capture_stop(
            async move {
                let outcome = finishing.wait().await;
                (
                    outcome.capture_stopped,
                    outcome.result.map_err(anyhow::Error::msg),
                )
            },
            move |completed| finalize_studio(completed, capture_target, None, camera_snapshot),
        )
        .await
    });
    wait_for_studio_save(
        save,
        path,
        rules_elapsed,
        async move { tracks.stalled().await },
    )
    .await
}

#[cfg(windows)]
async fn wait_for_studio_save(
    mut save: tokio::task::JoinHandle<(bool, anyhow::Result<PathBuf>)>,
    path: PathBuf,
    rules_elapsed: Option<std::time::Duration>,
    stalled: impl Future<Output = ()>,
) -> (bool, anyhow::Result<PathBuf>) {
    let saved = tokio::select! {
        biased;
        saved = tokio::time::timeout(STUDIO_FINISH_WAIT, &mut save) => saved.ok(),
        () = stalled => None,
    };
    match saved {
        Some(joined) => joined.unwrap_or_else(|error| {
            tracing::error!(path = %path.display(), "Studio save task failed: {error}");
            (
                true,
                Err(anyhow!(t!(
                    "Recording finalization ended without a result. Your files were retained."
                ))),
            )
        }),
        None => {
            tracing::warn!(path = %path.display(), "Studio recording is still saving; finishing it in the background");
            let saving = crate::library::saving::Saving::begin(&path);
            drop(tokio::spawn(async move {
                let saved = match save.await {
                    Ok((_, Ok(project_dir))) => {
                        tracing::info!(path = %project_dir.display(), "Studio recording finished saving in the background");
                        Some(project_dir)
                    }
                    Ok((_, Err(error))) => {
                        tracing::error!(path = %path.display(), "Studio recording could not be saved in the background: {error:#}");
                        None
                    }
                    Err(error) => {
                        tracing::error!(path = %path.display(), "Studio background save task failed: {error}");
                        None
                    }
                };
                drop(saving);
                crate::automation::background_save_ended().await;
                if let (Some(project_dir), Some(elapsed)) = (saved, rules_elapsed) {
                    crate::automation::studio_recording_finished(project_dir, elapsed);
                }
            }));
            (true, Err(anyhow::Error::new(StudioStillSaving)))
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn failed_studio_stop(
    outcome: studio_recording::StudioStopOutcome,
) -> (bool, anyhow::Result<PathBuf>) {
    (
        outcome.capture_stopped,
        outcome.result.map_err(anyhow::Error::msg).and_then(|_| {
            Err(anyhow!(t!(
                "Recording pipeline failed; local files preserved"
            )))
        }),
    )
}

pub(crate) type CaptureStopFuture =
    std::pin::Pin<Box<dyn Future<Output = (bool, anyhow::Result<PathBuf>)> + Send>>;

#[derive(Clone, Copy, Debug)]
pub(crate) struct StudioCameraSnapshot {
    pub blur: crate::store::BlurMode,
    pub placement: Option<frameever_recording::camera_placement::RecordingCameraPlacement>,
    pub preview: crate::store::CameraWindowState,
    pub size_percent: Option<f32>,
}

fn apply_camera_appearance(
    camera: &mut serde_json::Map<String, serde_json::Value>,
    preview: crate::store::CameraWindowState,
    size_percent: Option<f32>,
) {
    let (shape, rounding) = camera_preview_shape(preview);
    camera.insert("shape".into(), serde_json::to_value(shape).unwrap());
    camera.insert("rounding".into(), serde_json::Value::from(rounding));
    if let Some(corners) = camera_preview_corners(preview.shape) {
        camera.insert(
            "roundingType".into(),
            serde_json::to_value(corners).unwrap(),
        );
    }
    if preview.shape == crate::store::CameraShape::Full {
        camera.insert("aspectRatio".into(), serde_json::Value::from(16. / 9.));
    } else {
        camera.remove("aspectRatio");
    }
    if let Some(size) = size_percent.filter(|size| size.is_finite() && *size > 0.) {
        camera.insert("size".into(), serde_json::Value::from(size));
        camera.insert("sizeIncludesPadding".into(), true.into());
    }
}

fn camera_preview_shape(
    preview: crate::store::CameraWindowState,
) -> (frameever_project::CameraShape, f32) {
    use crate::store::CameraShape;
    match preview.shape {
        CameraShape::Round => (frameever_project::CameraShape::Square, 100.),
        CameraShape::Square => (
            frameever_project::CameraShape::Square,
            (4000. / preview.size.max(1.)).clamp(0., 100.),
        ),
        CameraShape::Full => (
            frameever_project::CameraShape::Source,
            (4000. / preview.size.max(1.)).clamp(0., 100.),
        ),
    }
}

fn camera_preview_corners(
    shape: crate::store::CameraShape,
) -> Option<frameever_project::CornerStyle> {
    (shape == crate::store::CameraShape::Round).then_some(frameever_project::CornerStyle::Rounded)
}

#[derive(Clone, Default)]
struct StudioFinalizationState {
    camera_snapshot: Option<StudioCameraSnapshot>,
    capture_stopped: bool,
    preparing_decided: bool,
    preparing: Option<PreparingStudioObserver>,
    result: Option<Result<(), String>>,
}

#[derive(Clone)]
pub(crate) struct StudioFinalization {
    state: tokio::sync::watch::Receiver<StudioFinalizationState>,
}

#[derive(Clone)]
pub(crate) struct StudioFinalizationPublisher {
    state: tokio::sync::watch::Sender<StudioFinalizationState>,
    target: Arc<StudioFinalizationTarget>,
}

struct StudioFinalizationTarget {
    project_path: PathBuf,
    generation: u64,
}

impl StudioFinalization {
    pub(crate) fn camera_snapshot(&self) -> Option<StudioCameraSnapshot> {
        self.state.borrow().camera_snapshot
    }

    pub(crate) fn channel(
        project_path: PathBuf,
        generation: u64,
    ) -> (StudioFinalizationPublisher, Self) {
        let (state, receiver) = tokio::sync::watch::channel(StudioFinalizationState::default());
        (
            StudioFinalizationPublisher {
                state,
                target: Arc::new(StudioFinalizationTarget {
                    project_path,
                    generation,
                }),
            },
            Self { state: receiver },
        )
    }

    pub(crate) fn same_job(&self, other: &Self) -> bool {
        self.state.same_channel(&other.state)
    }

    pub(crate) fn matches_preparing_identity(
        &self,
        identity: &frameever_recording::recovery::PreparingStudioIdentity,
    ) -> bool {
        let observer = self.state.borrow().preparing.clone();
        observer.is_some_and(|observer| {
            observer.identity().same_job(identity)
                && matches!(
                    observer.latest(),
                    frameever_recording::recovery::PreparingStudioState::Available(_)
                )
        })
    }

    pub(crate) fn is_finalizing(&self) -> bool {
        let state = self.state.borrow();
        state.capture_stopped && state.result.is_none()
    }

    pub(crate) fn allows_preparing_continuation(
        &self,
        identity: &frameever_recording::recovery::PreparingStudioIdentity,
    ) -> bool {
        let state = self.state.borrow();
        state.capture_stopped
            && state.result.as_ref().is_none_or(Result::is_ok)
            && identity.publication_succeeded()
            && state
                .preparing
                .as_ref()
                .is_some_and(|observer| observer.identity().same_job(identity))
    }

    pub(crate) async fn wait_for_capture(&self) -> bool {
        let mut state = self.state.clone();
        loop {
            {
                let current = state.borrow_and_update();
                if current.capture_stopped {
                    return true;
                }
                if current.result.is_some() {
                    return false;
                }
            }
            if state.changed().await.is_err() {
                return false;
            }
        }
    }

    pub(crate) async fn wait_for_preparing(&self) -> Option<PreparingStudioObserver> {
        let mut state = self.state.clone();
        loop {
            {
                let current = state.borrow_and_update();
                if current.preparing_decided || current.result.is_some() {
                    return current.preparing.clone();
                }
            }
            if state.changed().await.is_err() {
                return None;
            }
        }
    }

    pub(crate) async fn wait(&self) -> Result<(), String> {
        let mut state = self.state.clone();
        loop {
            if let Some(result) = state.borrow_and_update().result.clone() {
                return result;
            }
            state.changed().await.map_err(|_| {
                t!("Recording finalization ended without a result. Your files were retained.")
                    .to_string()
            })?;
        }
    }
}

impl StudioFinalizationPublisher {
    pub(crate) fn set_camera_snapshot(&self, snapshot: Option<StudioCameraSnapshot>) {
        self.state
            .send_modify(|state| state.camera_snapshot = snapshot);
    }

    fn claim_preparing(
        &self,
        completed: &studio_recording::CompletedRecording,
    ) -> Option<PreparingStudioJob> {
        self.claim_preparing_with(completed, PreparingStudioJob::claim)
    }

    fn claim_preparing_with(
        &self,
        completed: &studio_recording::CompletedRecording,
        claim: impl FnOnce(
            &studio_recording::CompletedRecording,
            u64,
        ) -> Option<(PreparingStudioJob, PreparingStudioObserver)>,
    ) -> Option<PreparingStudioJob> {
        let mut job = None;
        self.state.send_if_modified(|state| {
            if !state.capture_stopped || state.preparing_decided || state.result.is_some() {
                return false;
            }
            state.preparing_decided = true;
            if completed.project_path == self.target.project_path
                && let Some((claimed, observer)) = claim(completed, self.target.generation)
            {
                state.preparing = Some(observer);
                job = Some(claimed);
            }
            true
        });
        job
    }

    fn capture_stopped(&self) {
        tracing::info!("Studio capture shutdown acknowledged; finalization starting");
        self.state.send_modify(|state| state.capture_stopped = true);
    }

    fn complete(&self, result: &anyhow::Result<PathBuf>) {
        self.state.send_if_modified(|state| {
            if state.result.is_some() && result.is_ok() {
                return false;
            }
            state.result = Some(
                result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|error| format!("{error:#}")),
            );
            true
        });
    }
}

#[cfg(any(windows, test))]
async fn finish_windows_startup_setup<T>(
    setup: anyhow::Result<T>,
    cancel: impl std::future::Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<T> {
    match setup {
        Ok(output) => Ok(output),
        Err(error) => match cancel.await {
            Ok(()) => Err(error),
            Err(cleanup) => Err(error.context(t!(
                "Windows startup cleanup failed: {cleanup}; partial recording preserved",
                cleanup = format!("{cleanup:#}")
            ))),
        },
    }
}

#[cfg(any(target_os = "macos", windows, test))]
async fn finish_failed_capture(
    stop: impl Future<Output = anyhow::Result<()>>,
    persist_stopped: impl FnOnce() -> anyhow::Result<()>,
) -> (bool, anyhow::Result<PathBuf>) {
    if let Err(error) = stop.await
        && !frameever_recording::instant_recording::capture_stopped_after_failure(&error)
    {
        return (
            false,
            Err(error.context(t!(
                "Failed capture shutdown is unconfirmed; local files preserved"
            ))),
        );
    }
    if let Err(error) = persist_stopped() {
        return (
            true,
            Err(error.context(t!(
                "Capture stopped, but stopped metadata could not be saved; local files preserved"
            ))),
        );
    }
    (
        true,
        Err(anyhow!(t!(
            "Recording pipeline failed; local files preserved"
        ))),
    )
}

impl ActiveRecording {
    pub fn studio_handle(&self) -> Option<studio_recording::ActorHandle> {
        match &self.handle {
            Handle::Studio(handle) => Some(handle.clone()),
            Handle::Instant(_) => None,
        }
    }

    pub fn live_input_display(
        &self,
    ) -> Option<frameever_recording::live_input_display::LiveInputDisplay> {
        match &self.handle {
            Handle::Studio(_) => None,
            Handle::Instant(handle) => handle.input_display(),
        }
    }

    pub fn studio_input_gate(&self) -> Option<frameever_recording::input_reader::InputGate> {
        match &self.handle {
            Handle::Studio(handle) => Some(handle.input_gate()),
            Handle::Instant(_) => None,
        }
    }

    fn microphone_switch(&self) -> Option<frameever_recording::sources::MicrophoneSwitch> {
        match &self.handle {
            Handle::Studio(_) => None,
            Handle::Instant(handle) => handle.microphone_switch(),
        }
    }

    pub(crate) fn release_owned_microphone(&mut self) {
        *self.owned_microphone.lock().unwrap() = None;
    }

    pub(crate) fn release_owned_camera(&mut self) {
        self.owned_camera = None;
    }

    pub(crate) fn switch_instant_microphone(
        &self,
        label: String,
        settings: Option<microphone::MicrophoneDeviceSettings>,
        meter: Option<flume::Sender<microphone::MicrophoneSamples>>,
    ) -> Option<impl Future<Output = anyhow::Result<()>> + Send + 'static> {
        let switch = self.microphone_switch()?;
        let owned = self.owned_microphone.clone();
        Some(async move {
            let (feed, lock, errors) = setup_microphone(&label, settings, meter).await?;
            switch.switch(lock).await?;
            *owned.lock().unwrap() = Some(OwnedMicrophone {
                _feed: feed,
                _errors: errors,
            });
            Ok(())
        })
    }

    pub fn done_fut(&self) -> frameever_recording::DoneFut {
        match &self.handle {
            Handle::Studio(handle) => handle.done_fut(),
            Handle::Instant(handle) => handle.done_fut(),
        }
    }

    /// Stop and finalize. Returns the project directory.
    ///
    /// Finalization mirrors the CLI's `finalize_completed`: studio projects get
    /// `RecoveryManager::remux_if_needed` (fragmented segments -> playable
    /// mp4s), instant projects get their DASH segments muxed into
    /// `content/output.mp4` plus a `recording-meta.json`/`project-config.json`
    /// pair so the library and share flows recognize the project.
    /// An owned future pausing the recording; `'static` so the session can
    /// spawn it on tokio without borrowing itself.
    pub fn pause_handle(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>> {
        match &self.handle {
            Handle::Studio(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.pause().await })
            }
            Handle::Instant(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.pause().await })
            }
        }
    }

    /// Owned resume future; see [`Self::pause_handle`].
    pub fn resume_handle(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>> {
        match &self.handle {
            Handle::Studio(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.resume().await })
            }
            Handle::Instant(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.resume().await })
            }
        }
    }

    pub fn is_paused_handle(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<bool>> + Send>> {
        match &self.handle {
            Handle::Studio(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.is_paused().await })
            }
            Handle::Instant(handle) => {
                let handle = handle.clone();
                Box::pin(async move { handle.is_paused().await })
            }
        }
    }

    #[cfg(windows)]
    pub(crate) fn mark_stop_requested(&self) {
        if let Handle::Studio(handle) = &self.handle {
            handle.mark_stop_requested();
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn clean_studio_stop_handle(
        &self,
        progress: Option<StudioFinalizationPublisher>,
        camera_snapshot: Option<StudioCameraSnapshot>,
        #[cfg_attr(not(windows), allow(unused_variables))] rules_elapsed: Option<
            std::time::Duration,
        >,
    ) -> Option<CaptureStopFuture> {
        let Handle::Studio(handle) = &self.handle else {
            return None;
        };
        let handle = handle.clone();
        Some(Box::pin(async move {
            let capture_target = handle.capture_target.clone();
            let outcome = handle.stop_with_outcome().await;
            #[cfg(windows)]
            if let Some(finishing) = outcome.finishing.clone() {
                let result = finish_late_studio_stop(
                    finishing,
                    capture_target,
                    camera_snapshot,
                    rules_elapsed,
                )
                .await;
                if let Some(progress) = progress {
                    progress.complete(&result.1);
                }
                return result;
            }
            let result = finish_after_capture_stop(
                async move {
                    (
                        outcome.capture_stopped,
                        outcome.result.map_err(anyhow::Error::msg),
                    )
                },
                |completed| {
                    if let Some(progress) = &progress {
                        progress.capture_stopped();
                    }
                    finalize_studio(completed, capture_target, progress.clone(), camera_snapshot)
                },
            )
            .await;
            if let Some(progress) = progress {
                progress.complete(&result.1);
            }
            result
        }))
    }

    #[cfg(any(target_os = "macos", windows))]
    pub fn studio_delete_handle(&self) -> Option<CaptureStopFuture> {
        let Handle::Studio(handle) = &self.handle else {
            return None;
        };
        let handle = handle.clone();
        let directory = self.project_dir.clone();
        Some(Box::pin(async move {
            let report = handle
                .stop_with_intent(studio_recording::StudioStopIntent::Discard)
                .await;
            if !report.accepted_intent || !report.stop_acknowledged {
                return (
                    false,
                    Err(anyhow!(t!(
                        "Studio discard stop is unconfirmed; local files preserved"
                    ))),
                );
            }
            if let Err(error) = report.result {
                return (true, Err(anyhow!(error)));
            }
            let output = directory.clone();
            let result = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&directory))
                .await
                .context("Studio discard task failed")
                .and_then(|result| result.map_err(anyhow::Error::from));
            (true, result.map(|_| output))
        }))
    }

    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn failed_stop_handle(&self) -> CaptureStopFuture {
        let stop: futures_util::future::BoxFuture<'static, anyhow::Result<()>> = match &self.handle
        {
            Handle::Studio(handle) => {
                let handle = handle.clone();
                return Box::pin(async move {
                    let outcome = handle.stop_with_outcome().await;
                    #[cfg(windows)]
                    if let Some(finishing) = outcome.finishing.clone() {
                        let path = finishing.project_path().to_path_buf();
                        let tracks = finishing.clone();
                        let save =
                            tokio::spawn(async move { failed_studio_stop(finishing.wait().await) });
                        let (stopped, result) =
                            wait_for_studio_save(save, path, None, async move {
                                tracks.stalled().await
                            })
                            .await;
                        return (
                            stopped,
                            result.map_err(|error| {
                                if error.is::<StudioStillSaving>() {
                                    anyhow!(t!("Recording pipeline failed; local files preserved"))
                                } else {
                                    error
                                }
                            }),
                        );
                    }
                    failed_studio_stop(outcome)
                });
            }
            Handle::Instant(handle) => {
                let handle = handle.clone();
                #[cfg(windows)]
                {
                    Box::pin(async move { handle.cancel().await })
                }
                #[cfg(target_os = "macos")]
                {
                    Box::pin(async move { handle.stop().await.map(|_| ()) })
                }
            }
        };
        let metadata_lock = self.instant_metadata_lock.clone();
        let directory = self.project_dir.clone();
        Box::pin(async move {
            finish_failed_capture(stop, || {
                if let Some(lock) = metadata_lock.as_deref() {
                    mark_instant_recording_stopped(&directory, lock)?;
                }
                Ok(())
            })
            .await
        })
    }

    /// Cancel without finalizing and delete the project directory -- the
    /// delete and restart flows. Deleting a directory this app just created is
    /// app behavior, same as the Tauri delete button.
    pub async fn cancel_and_delete(self) -> anyhow::Result<()> {
        if let Some(gate) = &self.start_gate {
            gate.arm();
        }
        let result = match &self.handle {
            Handle::Studio(handle) => {
                #[cfg(any(target_os = "macos", windows))]
                {
                    let report = handle
                        .stop_with_intent(studio_recording::StudioStopIntent::Discard)
                        .await;
                    if !report.accepted_intent || !report.stop_acknowledged {
                        return Err(anyhow!(t!(
                            "Studio discard is unconfirmed; local files preserved"
                        )));
                    }
                    report.result.map(|_| ()).map_err(anyhow::Error::msg)
                }
            }
            Handle::Instant(handle) => handle.cancel().await,
        };
        result?;
        tokio::task::spawn_blocking({
            let dir = self.project_dir.clone();
            move || std::fs::remove_dir_all(&dir)
        })
        .await
        .context("delete task")?
        .with_context(|| format!("deleting {}", self.project_dir.display()))?;
        Ok(())
    }

    pub(crate) async fn stop(
        self,
        camera_snapshot: Option<StudioCameraSnapshot>,
    ) -> anyhow::Result<PathBuf> {
        match self.handle {
            Handle::Studio(handle) => {
                let capture_target = handle.capture_target.clone();
                let completed = handle.stop().await?;
                finalize_studio(completed, capture_target, None, camera_snapshot).await
            }
            Handle::Instant(handle) => {
                let result = async {
                    let stopped = handle.stop().await;
                    let metadata_lock = self
                        .instant_metadata_lock
                        .clone()
                        .ok_or_else(|| anyhow!("instant recording has no metadata lock"))?;
                    let metadata_result =
                        mark_instant_recording_stopped(&self.project_dir, &metadata_lock);
                    if let Err(error) = &metadata_result {
                        tracing::warn!(%error, "Could not mark the instant recording as stopped");
                    }
                    let mut completed = stopped?;
                    metadata_result?;
                    let project_path = completed.project_path.clone();

                    let display_dir = project_path.join("content/display");
                    let audio_dir = project_path.join("content/audio");
                    let output_path = project_path.join("content/output.mp4");
                    let completion = completed.clean_completion.take();
                    if display_dir.is_dir() {
                        let muxed = output_path.clone();
                        let project_path = project_path.clone();
                        tokio::task::spawn_blocking(move || {
                            ensure_finalization_storage(&project_path, frameever_utils::disk_space::FinalizationKind::Instant)?;
                            match completion {
                                Some(completion) => frameever_recording::recovery::RecoveryManager::finalize_completed_instant_output(
                                    &display_dir,
                                    &audio_dir,
                                    &muxed,
                                    completion,
                                ),
                                None => frameever_recording::recovery::RecoveryManager::finalize_instant_output(
                                    &display_dir,
                                    &audio_dir,
                                    &muxed,
                                ),
                            }
                            .map_err(anyhow::Error::from)
                        })
                        .await
                        .context("instant finalize task")?
                        .context("instant finalize")?;
                    } else if !output_path.is_file() {
                        return Err(anyhow!("instant recording has no finalized output"));
                    }

                    let published = tokio::task::spawn_blocking({
                        let workspace = completed.project_path.clone();
                        let output = output_path.clone();
                        move || publish_instant_workspace(&workspace, &output)
                    })
                    .await
                    .context("instant publish task")?;
                    let finished = match published {
                        Ok(file) => file,
                        Err(error) => {
                            tracing::warn!(%error, "could not publish the Instant recording as a video file; keeping it as a project");
                            persist_instant_meta(&completed, &metadata_lock)?;
                            let project_path = completed.project_path.clone();
                            tokio::task::spawn_blocking(move || {
                                write_bundle_thumbnail(&project_path, &output_path);
                            })
                            .await
                            .context("instant thumbnail task")?;
                            completed.project_path.clone()
                        }
                    };

                    remember_screen_trouble(
                        &finished,
                        completed
                            .screen_encoder_replaced
                            .then_some(ScreenTrouble::EncoderReplaced),
                    );
                    compress_after_instant_recording(completed.project_path.clone(), finished.clone());
                    Ok(finished)
                }
                .await;
                result
            }
        }
    }
}

pub(crate) fn publish_instant_workspace(
    workspace: &std::path::Path,
    muxed: &std::path::Path,
) -> std::io::Result<PathBuf> {
    frameever_utils::instant_file::publish(workspace, muxed, &project_pretty_name(workspace))
}

fn compress_after_instant_recording(workspace: PathBuf, project_path: PathBuf) {
    let settings = crate::store::GeneralSettings::load();
    if !settings.auto_compress_instant {
        return;
    }
    let keep_only_compressed = settings.auto_compress_delete_original;
    tokio::spawn(async move {
        crate::automation::instant_rules_finished(&workspace).await;
        crate::library::compress_queue::compress(
            [project_path],
            crate::library::compress_queue::Request {
                drop_original: keep_only_compressed,
                automatic: true,
            },
        );
    });
}

fn with_instant_metadata_lock<T>(
    metadata_lock: &Mutex<()>,
    update: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let _guard = metadata_lock
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    update()
}

fn save_instant_metadata(meta: &frameever_project::RecordingMeta) -> anyhow::Result<()> {
    let contents = serde_json::to_vec_pretty(meta)?;
    write_instant_metadata(&meta.project_path, |file| file.write_all(&contents))
}

fn write_instant_metadata(
    project_path: &std::path::Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> anyhow::Result<()> {
    let temporary = project_path.join(format!(
        ".recording-meta-{}.tmp",
        crate::store::new_uuid_v4()
    ));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, project_path.join("recording-meta.json"))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.context("saving instant recording metadata")
}

fn mark_instant_recording_stopped(
    project_path: &std::path::Path,
    metadata_lock: &Mutex<()>,
) -> anyhow::Result<()> {
    with_instant_metadata_lock(metadata_lock, || {
        let mut meta = frameever_project::RecordingMeta::load_for_project(project_path)
            .map_err(|error| anyhow!("loading recording metadata: {error}"))?;
        meta.inner = frameever_project::RecordingMetaInner::Instant(
            frameever_project::InstantRecordingMeta::InProgress { recording: false },
        );
        save_instant_metadata(&meta)?;
        Ok(())
    })
}

pub fn available_recording_storage()
-> std::io::Result<frameever_utils::disk_space::RecordingStorage> {
    Ok(frameever_utils::disk_space::RecordingStorage {
        available_bytes: frameever_utils::disk_space::free_bytes_for_path(&recordings_dir())?,
        recording_bytes: 0,
        finalization_copies: 3,
    })
}

pub(crate) fn ensure_finalization_storage(
    project_path: &std::path::Path,
    kind: frameever_utils::disk_space::FinalizationKind,
) -> anyhow::Result<()> {
    finalization_storage_verdict(
        project_path,
        frameever_utils::disk_space::recording_storage(project_path, kind),
    )
}

fn finalization_storage_verdict(
    project_path: &std::path::Path,
    storage: std::io::Result<frameever_utils::disk_space::RecordingStorage>,
) -> anyhow::Result<()> {
    let storage = match storage {
        Ok(storage) => storage,
        Err(error) => {
            tracing::warn!(
                path = %project_path.display(),
                %error,
                "Could not check storage before saving the recording; saving without the check"
            );
            return Ok(());
        }
    };
    if !storage.can_finalize() {
        return Err(anyhow!(t!(
            "Low storage. Your recording files are preserved at {path}. Free up space, then recover the recording in FrameEver.",
            path = project_path.display()
        )));
    }
    Ok(())
}

pub fn recover_instant_recording(project_path: &std::path::Path) -> anyhow::Result<PathBuf> {
    use frameever_project::{InstantRecordingMeta, RecordingMeta, RecordingMetaInner};

    let mut meta = RecordingMeta::load_for_project(project_path)
        .map_err(|error| anyhow!("loading recording metadata: {error}"))?;
    if !matches!(
        meta.inner,
        RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { .. })
    ) {
        return Err(anyhow!(t!(
            "This instant recording is not waiting to be saved."
        )));
    }
    ensure_finalization_storage(
        project_path,
        frameever_utils::disk_space::FinalizationKind::Instant,
    )?;
    let output = project_path.join("content/output.mp4");
    frameever_recording::recovery::RecoveryManager::finalize_instant_output(
        &project_path.join("content/display"),
        &project_path.join("content/audio"),
        &output,
    )?;
    if frameever_utils::instant_file::is_marked_for_publishing(project_path) {
        match publish_instant_workspace(project_path, &output) {
            Ok(file) => return Ok(file),
            Err(error) => {
                tracing::warn!(%error, "could not publish the recovered Instant recording as a video file; keeping it as a project");
            }
        }
    }
    let input = ffmpeg::format::input(&output)?;
    let video = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .ok_or_else(|| anyhow!(t!("The recovered recording has no video track.")))?;
    let fps = f64::from(video.avg_frame_rate());
    if !fps.is_finite() || fps <= 0.0 {
        return Err(anyhow!(t!(
            "The recovered recording has an invalid frame rate."
        )));
    }
    let sample_rate = input
        .streams()
        .best(ffmpeg::media::Type::Audio)
        .map(|audio| {
            ffmpeg::codec::context::Context::from_parameters(audio.parameters())
                .and_then(|context| context.decoder().audio())
                .map(|decoder| decoder.rate())
        })
        .transpose()?;
    meta.inner = RecordingMetaInner::Instant(InstantRecordingMeta::Complete {
        fps: fps.round() as u32,
        sample_rate,
    });
    save_instant_metadata(&meta)?;
    write_bundle_thumbnail(project_path, &output);
    Ok(project_path.to_path_buf())
}

/// The first segment's display track, which is what
/// `handle_recording_finish` hands `create_screenshot`
/// (Tauri `src-tauri/src/recording.rs:3415-3429`).
///
/// Read back off disk rather than from the handle's `CompletedRecording`,
/// because the remux is what decides where that track lives: until
/// `remux_if_needed` runs, the meta points at the fragmented
/// `.../segment-0/display` *directory*, and afterwards at the muxed
/// `display.mp4` beside it. The Tauri app has the same ordering, and uses its
/// `updated_studio_meta` for the same reason.
fn studio_display_path(project_path: &std::path::Path) -> Option<PathBuf> {
    use frameever_project::{RecordingMeta, StudioRecordingMeta};

    let meta = RecordingMeta::load_for_project(project_path).ok()?;
    let path = match meta.studio_meta()? {
        StudioRecordingMeta::SingleSegment { segment } => {
            segment.display.path.to_path(project_path)
        }
        StudioRecordingMeta::MultipleSegments { inner } => inner
            .segments
            .first()
            .map(|segment| segment.display.path.to_path(project_path))?,
    };
    path.is_file().then_some(path)
}

static STUDIO_THUMBNAIL_WRITES: Mutex<()> = Mutex::new(());

const STUDIO_THUMBNAIL_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub(crate) fn hold_studio_thumbnail_writes() -> Option<std::sync::MutexGuard<'static, ()>> {
    hold_studio_thumbnail_writes_for(STUDIO_THUMBNAIL_WAIT)
}

fn hold_studio_thumbnail_writes_for(
    wait: std::time::Duration,
) -> Option<std::sync::MutexGuard<'static, ()>> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match STUDIO_THUMBNAIL_WRITES.try_lock() {
            Ok(guard) => return Some(guard),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(std::sync::TryLockError::WouldBlock) => return None,
        }
    }
}

fn write_studio_stop_thumbnail(project_path: &std::path::Path) {
    let _writing = STUDIO_THUMBNAIL_WRITES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let started = std::time::Instant::now();
    if let Some(display_path) = studio_display_path(project_path) {
        write_bundle_thumbnail(project_path, &display_path);
    }
    tracing::info!(
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "Studio stop thumbnail complete"
    );
}

/// Write `<bundle>/screenshots/display.jpg` -- the file both apps' Recents
/// cards draw. `frameever-recording` does not produce it, so without this a project
/// recorded here would show the icon fallback forever, including in the
/// shipping app.
fn write_bundle_thumbnail(project_dir: &std::path::Path, source_video: &std::path::Path) {
    if crate::library::is_audio_only(project_dir) {
        return;
    }
    let output = crate::library::bundle_thumbnail_path(project_dir);
    match crate::library::create_screenshot(source_video, &output, None) {
        Ok(()) => tracing::info!(path = %output.display(), "wrote recording thumbnail"),
        Err(error) => tracing::warn!(
            source = %source_video.display(),
            "could not write the recording thumbnail: {error}"
        ),
    }
}

pub(crate) fn preparing_presentation(
    project: &frameever_project::ProjectConfiguration,
    camera_snapshot: Option<StudioCameraSnapshot>,
    camera_picture: Option<String>,
) -> Result<frameever_project::ProjectConfiguration, String> {
    let library = serde_json::from_value(serde_json::Value::Object(crate::store::store_section(
        "animated_gradients",
    )))
    .map_err(|error| format!("Preparing appearance preferences did not parse: {error}"))?;
    let mut config = preparing_presentation_for(
        project,
        if camera_picture.is_some() {
            crate::store::BlurMode::Off
        } else {
            camera_snapshot.map_or_else(current_camera_blur, |snapshot| snapshot.blur)
        },
        &library,
        &crate::presets::PresetsStore::load(),
    )?;
    if crate::store::studio_sound_by_default() {
        config.audio.improve = true;
        config.audio.isolation = crate::store::studio_sound_isolation();
    }
    if config.input_display.is_none() {
        config.input_display = crate::store::input_display_setup();
    }
    if let Some(placement) = camera_snapshot.and_then(|snapshot| snapshot.placement) {
        placement.apply(&mut config.camera);
    }
    if let Some(snapshot) = camera_snapshot {
        let (shape, rounding) = camera_preview_shape(snapshot.preview);
        config.camera.shape = shape;
        config.camera.rounding = rounding;
        if let Some(corners) = camera_preview_corners(snapshot.preview.shape) {
            config.camera.rounding_type = corners;
        }
        config.camera.aspect_ratio = (snapshot.preview.shape == crate::store::CameraShape::Full
            && camera_picture.is_none())
        .then_some(16. / 9.);
        if let Some(size) = snapshot
            .size_percent
            .filter(|size| size.is_finite() && *size > 0.)
        {
            config.camera.size = size;
            config.camera.size_includes_padding = true;
        }
    }
    if camera_picture.is_some() {
        config.camera_picture = camera_picture;
    }
    Ok(config)
}

pub(crate) const STUDIO_CAMERA_PICTURE: &str = "content/images/camera-picture.jpg";

pub(crate) fn studio_camera_picture(project: &Path, camera_recorded: bool) -> Option<String> {
    (!camera_recorded && project.join(STUDIO_CAMERA_PICTURE).is_file())
        .then(|| STUDIO_CAMERA_PICTURE.to_string())
}

fn set_project_camera_picture(project_dir: &Path, picture: &str) -> bool {
    let path = project_dir.join("project-config.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let Ok(serde_json::Value::Object(mut config)) = serde_json::from_slice(&bytes) else {
        return false;
    };
    config.insert(
        "cameraPicture".into(),
        serde_json::Value::String(picture.to_string()),
    );
    let Ok(serialized) = serde_json::to_vec_pretty(&serde_json::Value::Object(config)) else {
        return false;
    };
    let temp = path.with_extension("gpui-tmp");
    if std::fs::write(&temp, serialized).is_err() {
        return false;
    }
    if std::fs::rename(&temp, &path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}

fn preparing_presentation_for(
    project: &frameever_project::ProjectConfiguration,
    blur: crate::store::BlurMode,
    library: &frameever_project::AnimatedGradientLibrary,
    presets: &crate::presets::PresetsStore,
) -> Result<frameever_project::ProjectConfiguration, String> {
    if blur != crate::store::BlurMode::Off {
        return Err("Camera blur requires ordinary editor loading".into());
    }
    let preset = presets.apply_default(project);
    if preset.is_none() && library.selected && library.last_used.is_some() {
        return Err("Animated-gradient preferences require ordinary editor loading".into());
    }
    let mut project = preset.unwrap_or_else(|| project.clone());
    project.camera.background_blur = frameever_project::BackgroundBlurConfig::default();
    Ok(project)
}

fn apply_default_preset_to_project_config(
    project_dir: &std::path::Path,
    presets: &crate::presets::PresetsStore,
) -> bool {
    if presets.default.is_none() {
        return false;
    }
    let project = match frameever_project::ProjectConfiguration::load(project_dir) {
        Ok(project) => project,
        Err(error) => {
            tracing::warn!(path = %project_dir.display(), "could not read new project config: {error}");
            return false;
        }
    };
    let Some(project) = presets.apply_default(&project) else {
        return false;
    };
    if let Err(error) = project.write(project_dir) {
        tracing::warn!(path = %project_dir.display(), "could not apply the default preset: {error}");
        return false;
    }
    true
}

/// The camera preview bubble's current blur mode.
///
/// `handle_recording_finish` reads the *live* preview state
/// (`camera_preview_manager.get_state()`), not a value captured at start, so a
/// toggle made mid-recording is the one that lands in the project. The bubble
/// here persists every cycle to `gpui-state.json`, so reading it back is the
/// same "whatever the toggle says now" semantics.
fn current_camera_blur() -> crate::store::BlurMode {
    crate::store::load()
        .camera_window
        .map(|state| state.background_blur)
        .unwrap_or_default()
}

/// `BackgroundBlurMode`'s JSON spelling
/// (`crates/project/src/configuration.rs:423-430`, `rename_all = "camelCase"`
/// over `Off | Light | Heavy`).
fn blur_mode_json(blur: crate::store::BlurMode) -> &'static str {
    match blur {
        crate::store::BlurMode::Off => "off",
        crate::store::BlurMode::Light => "light",
        crate::store::BlurMode::Heavy => "heavy",
        crate::store::BlurMode::Remove => "remove",
    }
}

fn match_input_preset_to_recording(
    config: &mut serde_json::Map<String, serde_json::Value>,
    project_path: &std::path::Path,
) {
    let Some(block) = config
        .get_mut("inputDisplay")
        .filter(|block| block["enabled"] == true)
    else {
        return;
    };
    let (Some(preset), Ok(meta)) = (
        block["preset"].as_str(),
        frameever_project::RecordingMeta::load_for_project(project_path),
    ) else {
        return;
    };
    let matched = frameever_project::input_display::preset_for_recording(
        &meta,
        preset,
        crate::editor_input_display::made_for_a_gamepad(preset),
    )
    .to_string();
    block["preset"] = matched.into();
}

fn apply_input_display_setup(project_path: &std::path::Path) -> std::io::Result<()> {
    let setup = crate::store::input_display_setup();
    let path = project_path.join("project-config.json");
    let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    let object = config.as_object_mut().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Project configuration is not an object",
        )
    })?;
    if !crate::store::start_with_input_display_setup(object, setup.as_ref()) {
        return Ok(());
    }
    match_input_preset_to_recording(object, project_path);
    let temp = path.with_extension(format!("input-display-{}.tmp", crate::store::new_uuid_v4()));
    let result = std::fs::write(&temp, serde_json::to_vec_pretty(&config)?)
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        std::fs::remove_file(temp).ok();
    }
    result
}

fn enable_studio_sound(project_path: &std::path::Path) -> std::io::Result<()> {
    let path = project_path.join("project-config.json");
    let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    let object = config.as_object_mut().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Project configuration is not an object",
        )
    })?;
    let audio = object
        .entry("audio")
        .or_insert_with(|| serde_json::json!({}));
    let audio = audio.as_object_mut().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Audio configuration is not an object",
        )
    })?;
    audio.insert("improve".into(), serde_json::Value::Bool(true));
    audio.insert(
        "isolation".into(),
        serde_json::to_value(crate::store::studio_sound_isolation())?,
    );
    let temp = path.with_extension(format!("studio-sound-{}.tmp", crate::store::new_uuid_v4()));
    let result = std::fs::write(&temp, serde_json::to_vec_pretty(&config)?)
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

fn apply_animated_gradient_to_project_config(
    project_dir: &std::path::Path,
    capture_target: &ScreenCaptureTarget,
    library: &frameever_project::AnimatedGradientLibrary,
) -> bool {
    if matches!(capture_target, ScreenCaptureTarget::CameraOnly) || !library.selected {
        return false;
    }
    let Some(gradient) = library.last_used.as_ref() else {
        return false;
    };
    let path = project_dir.join("project-config.json");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(path = %path.display(), "could not read new project background: {error}");
            return false;
        }
    };
    let Ok(mut config) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        tracing::warn!(path = %path.display(), "project config did not parse; keeping its background");
        return false;
    };
    if !apply_initial_animated_gradient(&mut config, gradient) {
        return false;
    }
    let Ok(serialized) = serde_json::to_vec_pretty(&config) else {
        return false;
    };
    let temp = path.with_extension(format!(
        "animated-gradient-{}.tmp",
        crate::store::new_uuid_v4()
    ));
    if let Err(error) =
        std::fs::write(&temp, serialized).and_then(|()| std::fs::rename(&temp, &path))
    {
        tracing::warn!(path = %path.display(), "could not remember new project background: {error}");
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}

fn apply_initial_animated_gradient(
    project: &mut serde_json::Value,
    config: &frameever_project::AnimatedGradientConfig,
) -> bool {
    let Some(background) = project
        .get_mut("background")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    let padding = match background.get("padding") {
        Some(value) => match value.as_f64() {
            Some(value) if value >= 0. => value,
            _ => return false,
        },
        None => 0.,
    };
    let Some(source) = background
        .get_mut("source")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    if source.get("type").and_then(serde_json::Value::as_str) != Some("color")
        || source.get("value") != Some(&serde_json::json!([255, 255, 255]))
        || source.get("alpha").and_then(serde_json::Value::as_u64) != Some(255)
    {
        return false;
    }
    let Ok(config) = serde_json::to_value(config.normalized()) else {
        return false;
    };
    let _ = source.insert(
        "type".into(),
        serde_json::Value::String("animatedGradient".into()),
    );
    let _ = source.insert("config".into(), config);
    let _ = source.remove("value");
    let _ = source.remove("alpha");
    if padding == 0. {
        let _ = background.insert(
            "padding".into(),
            serde_json::json!(crate::editor_sidebar::DEFAULT_BACKGROUND_PADDING),
        );
        let even = background
            .get("paddingMode")
            .and_then(serde_json::Value::as_str)
            == Some("even");
        let square = background
            .get("rounding")
            .and_then(serde_json::Value::as_f64)
            .is_none_or(|rounding| rounding == 0.);
        if even && square {
            let _ = background.insert(
                "rounding".into(),
                serde_json::json!(frameever_project::NEW_PROJECT_ROUNDING),
            );
        }
    }
    true
}

/// Copy the camera preview's blur toggle into the finished project's
/// configuration -- the bridge at
/// Tauri `src-tauri/src/recording.rs:3889-3891`:
///
/// ```text
/// config.camera.background_blur = frameever_project::BackgroundBlurConfig {
///     mode: camera_preview_state.background_blur,
/// };
/// ```
///
/// Blur is never baked into the recorded camera track by either app; the
/// editor re-runs the same segmentation pipeline over the raw file, driven by
/// this field. Copying it is what makes a project recorded with the bubble
/// blurred *open* blurred.
///
/// `frameever-recording` writes `project-config.json` itself at the end of a studio
/// recording (`studio_recording.rs:1189-1207`) and its builder takes no config,
/// so the value is merged in afterwards -- a read-modify-write on the raw JSON
/// that replaces exactly `camera.backgroundBlur.mode` and leaves every other
/// key of a file this app models none of (`timeline`, `clips`, `background`,
/// the four `*Version` counters) untouched. This is `store::set_store_setting`'s
/// discipline applied to the other shared file, including its refusal: a config
/// that does not parse, or whose `camera` is not an object, is left alone
/// rather than replaced.
#[cfg(test)]
fn apply_camera_blur_to_project_config(
    project_dir: &std::path::Path,
    blur: crate::store::BlurMode,
) -> bool {
    apply_camera_preview_to_project_config(project_dir, blur, None, None)
}

fn apply_camera_preview_to_project_config(
    project_dir: &std::path::Path,
    blur: crate::store::BlurMode,
    placement: Option<frameever_recording::camera_placement::RecordingCameraPlacement>,
    snapshot: Option<StudioCameraSnapshot>,
) -> bool {
    use serde_json::{Map, Value};

    let path = project_dir.join("project-config.json");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(path = %path.display(), "no project config to bridge blur into: {error}");
            return false;
        }
    };
    let Ok(Value::Object(mut config)) = serde_json::from_slice::<Value>(&bytes) else {
        tracing::error!(
            path = %path.display(),
            "the project config did not parse as an object; refusing to write to it"
        );
        return false;
    };

    let has_picture = config.contains_key("cameraPicture");
    let camera = config
        .entry("camera")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(camera) = camera.as_object_mut() else {
        tracing::error!(path = %path.display(), "project config `camera` is not an object");
        return false;
    };
    let background_blur = camera
        .entry("backgroundBlur")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(background_blur) = background_blur.as_object_mut() else {
        tracing::error!(
            path = %path.display(),
            "project config `camera.backgroundBlur` is not an object"
        );
        return false;
    };
    background_blur.insert(
        "mode".to_string(),
        Value::String(blur_mode_json(blur).to_string()),
    );

    if let Some(placement) = placement {
        let mut positioned = frameever_project::Camera::default();
        placement.apply(&mut positioned);
        let Ok(Value::Object(position)) = serde_json::to_value(positioned.position) else {
            return false;
        };
        let Some(saved_position) = camera
            .entry("position")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
        else {
            return false;
        };
        saved_position.extend(position);
        camera.insert("manualPosition".into(), Value::Null);
    }

    if let Some(snapshot) = snapshot {
        apply_camera_appearance(camera, snapshot.preview, snapshot.size_percent);
        if has_picture {
            camera.remove("aspectRatio");
        }
    }

    // Same shape `ProjectConfiguration::write` produces (serde_json pretty),
    // via a temp file so a crash mid-write cannot leave a project whose config
    // neither app can parse.
    let Ok(serialized) = serde_json::to_vec_pretty(&Value::Object(config)) else {
        return false;
    };
    let temp = path.with_extension("gpui-tmp");
    if let Err(error) = std::fs::write(&temp, serialized) {
        tracing::warn!("writing the project config: {error}");
        return false;
    }
    if let Err(error) = std::fs::rename(&temp, &path) {
        tracing::warn!("replacing the project config: {error}");
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    tracing::info!(
        mode = blur_mode_json(blur),
        "bridged camera blur into the project config"
    );
    true
}

fn persist_instant_meta(
    completed: &instant_recording::CompletedRecording,
    metadata_lock: &Mutex<()>,
) -> anyhow::Result<()> {
    with_instant_metadata_lock(metadata_lock, || {
        use frameever_project::{
            InstantRecordingMeta, Platform, ProjectConfiguration, RecordingMeta, RecordingMetaInner,
        };

        let pretty_name = project_pretty_name(&completed.project_path);
        let meta = match &completed.meta {
            InstantRecordingMeta::InProgress { .. } => InstantRecordingMeta::Failed {
                error: "instant recording stopped before completion".to_string(),
            },
            other => other.clone(),
        };

        let meta = RecordingMeta {
            platform: Some(Platform::default()),
            project_path: completed.project_path.clone(),
            pretty_name,
            inner: RecordingMetaInner::Instant(meta),
        };
        save_instant_metadata(&meta)?;

        ProjectConfiguration::default()
            .write(&completed.project_path)
            .map_err(|e| anyhow!("saving instant project config: {e}"))?;
        Ok(())
    })
}

fn persist_in_progress_instant_meta(
    project_path: &std::path::Path,
    metadata_lock: &Mutex<()>,
) -> anyhow::Result<()> {
    with_instant_metadata_lock(metadata_lock, || {
        let pretty_name = project_pretty_name(project_path);

        let meta = frameever_project::RecordingMeta {
            platform: Some(frameever_project::Platform::default()),
            project_path: project_path.to_path_buf(),
            pretty_name,
            inner: frameever_project::RecordingMetaInner::Instant(
                frameever_project::InstantRecordingMeta::InProgress { recording: true },
            ),
        };
        save_instant_metadata(&meta)?;
        Ok(())
    })
}

async fn discard_failed_start(project_dir: &std::path::Path) {
    const ATTEMPTS: u32 = 5;
    for attempt in 1..=ATTEMPTS {
        match frameever_utils::storage::discard_if_unused(project_dir) {
            Ok(()) => return,
            Err(error) if attempt == ATTEMPTS => {
                tracing::warn!(dir = %project_dir.display(), "could not remove unused project: {error}");
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
        }
    }
}

pub async fn start(mut config: StartConfig) -> anyhow::Result<ActiveRecording> {
    if config.target.is_audio_only() {
        if config.microphone.is_none() && !config.system_audio {
            return Err(anyhow!(t!("Audio needs a microphone or system audio")));
        }
        config.mode = RecordingMode::Studio;
        config.camera = None;
        config.camera_picture = None;
    }
    if config.camera.is_some() {
        config.camera_picture = None;
    }
    if matches!(config.target, ScreenCaptureTarget::CameraOnly) && config.camera.is_none() {
        return Err(anyhow!(t!(
            "Camera-only recording requires a selected camera."
        )));
    }
    let project_dir = create_project_dir(&config.target, config.mode)?;
    let instant = config.mode == RecordingMode::Instant;

    let started = start_attempt(config, project_dir.clone()).await;
    if started.is_err() {
        discard_failed_start(&project_dir).await;
    }
    if started.is_ok()
        && instant
        && let Err(error) = frameever_utils::instant_file::mark_for_publishing(&project_dir)
    {
        tracing::warn!(dir = %project_dir.display(), "could not mark the workspace for publishing: {error}");
    }
    started
}

pub async fn attach_microphone(
    handle: studio_recording::ActorHandle,
    actor: ActorRef<MicrophoneFeed>,
    label: String,
    ready: Option<crate::feeds::InputReady>,
) -> anyhow::Result<Arc<std::sync::atomic::AtomicBool>> {
    if let Some(ready) = ready {
        ready.await.map_err(anyhow::Error::msg)?;
    }
    let lock = actor.ask(microphone::Lock).await?;
    anyhow::ensure!(
        lock.device_name() == label,
        t!(
            "Selected microphone '{label}' is not the connected microphone '{device}'. Select it again.",
            label = label,
            device = lock.device_name()
        )
    );
    let mute = lock.recording_muted_handle();
    handle.set_mic_feed(Some(Arc::new(lock))).await?;
    Ok(mute)
}

pub async fn attach_camera(
    handle: studio_recording::ActorHandle,
    actor: ActorRef<CameraFeed>,
    id: DeviceOrModelID,
    ready: Option<crate::feeds::InputReady>,
) -> anyhow::Result<()> {
    if let Some(ready) = ready {
        ready.await.map_err(anyhow::Error::msg)?;
    }
    let lock = actor.ask(camera::Lock).await?;
    let info = lock.camera_info();
    let matches_selection = match &id {
        DeviceOrModelID::DeviceID(device_id) => info.device_id() == device_id,
        DeviceOrModelID::ModelID(model_id) => info.model_id() == Some(model_id),
    };
    anyhow::ensure!(
        matches_selection,
        t!("The selected camera is not the connected camera. Select it again.")
    );
    handle.set_camera_feed(Some(Arc::new(lock))).await?;
    Ok(())
}

fn recording_defaults(
    settings: &crate::store::GeneralSettings,
    mode: RecordingMode,
) -> frameever_recording::RecordingDefaults {
    frameever_recording::RecordingDefaults {
        custom_cursor_capture: settings.custom_cursor_capture,
        capture_keyboard_events: settings.capture_keyboard_events,
        crash_recovery_recording: settings.crash_recovery_recording,
        max_fps: settings.max_fps(mode),
        studio_recording_quality: settings.studio_recording_quality.into(),
        studio_video_bitrate: settings.studio_video_bitrate(),
        out_of_process_muxer: settings.out_of_process_muxer,
        instant_mode_max_resolution: frameever_recording::DEFAULT_INSTANT_MODE_MAX_RESOLUTION,
        capture_engine: frameever_recording::capture_engine::CaptureEngine::from_classic_setting(
            settings.classic_capture,
        ),
    }
}

async fn start_attempt(
    config: StartConfig,
    project_dir: PathBuf,
) -> anyhow::Result<ActiveRecording> {
    tracing::info!(
        dir = %project_dir.display(),
        mode = ?config.mode,
        capture = config.target.kind_str(),
        "starting recording"
    );

    if config.camera.is_some()
        && let Some(ready) = &config.input_readiness.camera
    {
        ready.clone().await.map_err(anyhow::Error::msg)?;
    }
    if config.microphone.is_some()
        && let Some(ready) = &config.input_readiness.microphone
    {
        ready.clone().await.map_err(anyhow::Error::msg)?;
    }

    let (mic_feed, mic_lock, mic_errors) = match (&config.mic_feed, &config.microphone) {
        (Some(actor), Some(label)) => match actor.ask(microphone::Lock).await {
            Ok(lock) => {
                anyhow::ensure!(
                    lock.device_name() == label,
                    t!(
                        "Selected microphone '{label}' is not the connected microphone '{device}'. Select it again.",
                        label = label,
                        device = lock.device_name()
                    )
                );
                (None, Some(Arc::new(lock)), None)
            }
            Err(error) => {
                tracing::warn!("app mic feed lock failed ({error}), spawning one for '{label}'");
                let (feed, lock, error_rx) = setup_microphone(
                    label,
                    config.device_settings.microphone,
                    config.mic_meter.clone(),
                )
                .await
                .with_context(|| {
                    t!(
                        "Selected microphone '{label}' is unavailable",
                        label = label
                    )
                })?;
                (Some(feed), Some(lock), Some(error_rx))
            }
        },
        (None, Some(label)) => {
            let (feed, lock, error_rx) = setup_microphone(
                label,
                config.device_settings.microphone,
                config.mic_meter.clone(),
            )
            .await
            .with_context(|| {
                t!(
                    "Selected microphone '{label}' is unavailable",
                    label = label
                )
            })?;
            (Some(feed), Some(lock), Some(error_rx))
        }
        _ => (None, None, None),
    };

    let (camera_feed, camera_lock) = match &config.camera {
        Some(id) => {
            if let Some(actor) = &config.camera_feed {
                match actor.ask(camera::Lock).await {
                    Ok(lock) => {
                        let info = lock.camera_info();
                        let matches_selection = match id {
                            DeviceOrModelID::DeviceID(device_id) => info.device_id() == device_id,
                            DeviceOrModelID::ModelID(model_id) => info.model_id() == Some(model_id),
                        };
                        anyhow::ensure!(
                            matches_selection,
                            t!("The selected camera is not the connected camera. Select it again.")
                        );
                        (None, Some(Arc::new(lock)))
                    }
                    Err(error) => {
                        tracing::warn!("app camera feed lock failed ({error}), spawning one");
                        let (feed, lock) = setup_camera(id, config.device_settings.camera).await?;
                        (Some(feed), Some(Arc::new(lock)))
                    }
                }
            } else {
                let (feed, lock) = setup_camera(id, config.device_settings.camera).await?;
                (Some(feed), Some(Arc::new(lock)))
            }
        }
        None => {
            if matches!(config.target, ScreenCaptureTarget::CameraOnly) {
                return Err(anyhow!(t!(
                    "Camera-only recording requires a selected camera."
                )));
            }
            (None, None)
        }
    };

    let mic_mute = mic_lock.as_ref().map(|lock| lock.recording_muted_handle());

    // ScreenCaptureKit content, exactly as `read_recording_shareable_content`
    // does it: the current-process fallback covers the sandboxed case where the
    // full query returns no displays.
    #[cfg(target_os = "macos")]
    let shareable_content = match config.target {
        ScreenCaptureTarget::CameraOnly => None,
        ScreenCaptureTarget::AudioOnly if !config.system_audio => None,
        _ => Some(read_shareable_content().await?),
    };

    let settings = crate::store::GeneralSettings::load();
    let defaults = recording_defaults(&settings, config.mode);
    let instant_max_resolution = settings.instant_mode_max_resolution;

    #[cfg(target_os = "macos")]
    let excluded_windows = {
        let mut excluded = config.excluded_windows.clone();
        let mut rules = settings.excluded_windows.clone();
        if config.mode == RecordingMode::Instant {
            // `filter_for_instant_mode`: instant has no compositing step,
            // so the camera bubble stays in the picture there.
            rules.retain(|rule| rule.window_title.as_deref() != Some("FrameEver Camera"));
        }
        for id in resolve_excluded_window_ids(&rules) {
            if !excluded.contains(&id) {
                excluded.push(id);
            }
        }
        excluded
    };
    let mut instant_metadata_lock = None;
    let window_only = records_window_alone(&config, &settings);
    let handle = match config.mode {
        RecordingMode::Studio => {
            let mut builder = defaults.apply_to_studio_builder(
                studio_recording::Actor::builder(project_dir.clone(), config.target.clone())
                    .with_system_audio(config.system_audio)
                    .with_window_only(window_only)
                    .with_window_audio_only(settings.window_audio_only)
                    .with_pretty_name(project_pretty_name(&project_dir)),
                None,
            );
            if let Some(gate) = config.start_gate.clone() {
                builder = builder.with_start_gate(gate);
            }
            #[cfg(target_os = "macos")]
            {
                builder = builder.with_excluded_windows(excluded_windows.clone());
            }
            if let Some(lock) = camera_lock.clone() {
                builder = builder.with_camera_feed(lock);
            }
            if let Some(lock) = mic_lock.clone() {
                builder = builder.with_mic_feed(lock);
            }
            Handle::Studio(
                builder
                    .build(
                        #[cfg(target_os = "macos")]
                        shareable_content,
                    )
                    .await
                    .context("studio recording actor")?,
            )
        }
        RecordingMode::Instant => {
            let mut builder = defaults.apply_to_instant_builder(
                instant_recording::Actor::builder(project_dir.clone(), config.target.clone())
                    .with_system_audio(config.system_audio)
                    .with_window_only(window_only)
                    .with_window_audio_only(settings.window_audio_only)
                    .with_max_output_size(instant_max_resolution)
                    .with_click_highlight(settings.instant_click_highlight)
                    .with_input_display(Some(settings.instant_input_display())),
            );
            if let Some(gate) = config.start_gate.clone() {
                builder = builder.with_start_gate(gate);
            }
            #[cfg(target_os = "macos")]
            {
                builder = builder.with_excluded_windows(excluded_windows.clone());
            }
            if let Some(lock) = camera_lock.clone() {
                builder = builder.with_camera_feed(lock);
            }
            if let Some(lock) = mic_lock.clone() {
                builder = builder.with_mic_feed(lock);
            }
            let handle = Arc::new(
                builder
                    .build(
                        #[cfg(target_os = "macos")]
                        shareable_content,
                    )
                    .await
                    .context("instant recording actor")?,
            );
            let setup = (|| -> anyhow::Result<Arc<Mutex<()>>> {
                let metadata_lock = Arc::new(Mutex::new(()));
                persist_in_progress_instant_meta(&project_dir, &metadata_lock)?;
                Ok(metadata_lock)
            })();
            #[cfg(windows)]
            let setup = finish_windows_startup_setup(setup, handle.cancel()).await;
            instant_metadata_lock = Some(setup?);
            Handle::Instant(handle)
        }
    };

    if config.mode == RecordingMode::Studio
        && let Some(picture) = &config.camera_picture
    {
        let destination = project_dir.join(STUDIO_CAMERA_PICTURE);
        if let Err(error) = destination
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::copy(picture, &destination).map(|_| ()))
        {
            tracing::warn!(%error, "Could not keep the camera picture with the recording");
        }
    }

    Ok(ActiveRecording {
        handle,
        project_dir,
        start_gate: config.start_gate.clone(),
        instant_metadata_lock,
        mic_mute,
        owned_microphone: Arc::new(Mutex::new(mic_feed.zip(mic_errors).map(
            |(feed, errors)| OwnedMicrophone {
                _feed: feed,
                _errors: errors,
            },
        ))),
        owned_camera: camera_feed,
    })
}

pub fn records_app_sound() -> bool {
    #[cfg(windows)]
    {
        static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SUPPORTED.get_or_init(frameever_recording::sources::screen_capture::records_app_sound)
    }
    #[cfg(not(windows))]
    false
}

pub fn records_window_alone(
    config: &StartConfig,
    settings: &crate::store::GeneralSettings,
) -> bool {
    matches!(config.target, ScreenCaptureTarget::Window { .. })
        && !(config.mode == RecordingMode::Instant
            && (config.camera.is_some() || config.camera_picture.is_some()))
        && settings.window_capture_style == crate::store::WindowCaptureStyle::FocusedWindow
}

#[cfg(target_os = "macos")]
fn resolve_excluded_window_ids(
    exclusions: &[crate::store::WindowExclusion],
) -> Vec<scap_targets::WindowId> {
    if exclusions.is_empty() {
        return Vec::new();
    }

    scap_targets::Window::list()
        .into_iter()
        .filter_map(|window| {
            let owner_name = window.owner_name();
            let window_title = window.name();
            let bundle_identifier = window.raw_handle().bundle_identifier();
            let matches = exclusions.iter().any(|entry| {
                entry.matches(
                    bundle_identifier.as_deref(),
                    owner_name.as_deref(),
                    window_title.as_deref(),
                )
            });
            if !matches {
                return None;
            }
            let window_id = window.id();
            tracing::info!(
                %window_id,
                ?owner_name,
                ?window_title,
                ?bundle_identifier,
                "excluding window from capture"
            );
            Some(window_id)
        })
        .collect()
}

async fn setup_camera(
    id: &DeviceOrModelID,
    settings: Option<camera::CameraDeviceSettings>,
) -> anyhow::Result<(
    Arc<RecordingOwnedFeed<CameraFeed>>,
    frameever_recording::feeds::camera::CameraFeedLock,
)> {
    let feed = CameraFeed::spawn(CameraFeed::default());
    let owner = Arc::new(RecordingOwnedFeed(feed.clone()));
    let ready = feed
        .ask(camera::SetInput {
            id: id.clone(),
            settings,
        })
        .await
        .map_err(|e| anyhow!("camera setup: {e}"))?;
    ready.await.map_err(|e| anyhow!("camera init: {e}"))?;
    let lock = feed
        .ask(camera::Lock)
        .await
        .map_err(|e| anyhow!("camera lock: {e}"))?;
    Ok((owner, lock))
}

async fn setup_microphone(
    label: &str,
    settings: Option<microphone::MicrophoneDeviceSettings>,
    meter: Option<flume::Sender<microphone::MicrophoneSamples>>,
) -> anyhow::Result<(
    Arc<RecordingOwnedFeed<MicrophoneFeed>>,
    Arc<frameever_recording::feeds::microphone::MicrophoneFeedLock>,
    flume::Receiver<cpal::StreamError>,
)> {
    let (error_tx, error_rx) = flume::unbounded();
    let feed = MicrophoneFeed::spawn(MicrophoneFeed::new(error_tx));
    let owner = Arc::new(RecordingOwnedFeed(feed.clone()));
    if let Some(meter) = meter {
        feed.ask(microphone::AddSender(meter))
            .await
            .map_err(|e| anyhow!("meter: {e}"))?;
    }
    let ready = feed
        .ask(microphone::SetInput {
            label: label.to_string(),
            settings,
        })
        .await
        .map_err(|e| anyhow!("setup: {e}"))?;
    ready.await.map_err(|e| anyhow!("init: {e}"))?;
    let lock = feed
        .ask(microphone::Lock)
        .await
        .map_err(|e| anyhow!("lock: {e}"))?;
    Ok((owner, Arc::new(lock), error_rx))
}

#[cfg(target_os = "macos")]
async fn read_shareable_content() -> anyhow::Result<frameever_recording::SendableShareableContent> {
    let content = cidre::sc::ShareableContent::current()
        .await
        .map_err(|e| anyhow!("ReadShareableContent: {e}"))?;
    if !content.displays().is_empty() {
        return Ok(content.into());
    }
    let process_content = cidre::sc::ShareableContent::current_process()
        .await
        .map_err(|e| anyhow!("ReadCurrentProcessShareableContent: {e}"))?;
    if !process_content.displays().is_empty() {
        return Ok(process_content.into());
    }
    Ok(content.into())
}

pub fn recordings_dir() -> PathBuf {
    crate::library::storage().recordings_dir()
}

/// Deletes the clip the editor-append flow just copied from, using the same
/// guarded recursive delete as the library with the active recordings folder
/// as its only allowed root.
pub fn delete_recording_directory(path: &std::path::Path) -> Result<(), String> {
    crate::library::delete_recording_directory_in(&[recordings_dir()], path)
}

fn create_project_dir(
    target: &ScreenCaptureTarget,
    recording_mode: RecordingMode,
) -> anyhow::Result<PathBuf> {
    let base = recordings_dir();
    frameever_export::validate_output_path(&base)
        .map_err(|_| anyhow!(t!("Recording output must be a local file path")))?;
    std::fs::create_dir_all(&base)
        .with_context(|| format!("creating recordings dir {}", base.display()))?;

    match frameever_utils::disk_space::free_bytes_for_path(&base) {
        Ok(bytes) if bytes <= frameever_utils::disk_space::RECORDING_DISK_RESERVE_BYTES => {
            return Err(anyhow!(t!(
                "Low storage: only {available} GB is available. Free up at least {required} MB before recording.",
                available = format!("{:.2}", bytes as f64 / 1_073_741_824.0),
                required =
                    frameever_utils::disk_space::RECORDING_DISK_RESERVE_BYTES / (1024 * 1024)
            )));
        }
        Ok(bytes) if bytes <= frameever_utils::disk_space::RECORDING_DISK_WARN_BYTES => {
            tracing::warn!(
                bytes_remaining = bytes,
                "Starting recording with low disk space"
            );
        }
        Ok(_) => {}
        Err(error) => {
            return Err(anyhow!(t!(
                "Could not check recording storage: {error}",
                error = error
            )));
        }
    }

    create_named_project(&base, &capture_name(target, recording_mode.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NamedCapture {
    Studio,
    Instant,
    Screenshot,
}

impl From<RecordingMode> for NamedCapture {
    fn from(mode: RecordingMode) -> Self {
        match mode {
            RecordingMode::Studio => Self::Studio,
            RecordingMode::Instant => Self::Instant,
        }
    }
}

pub(crate) fn capture_name(target: &ScreenCaptureTarget, capture: NamedCapture) -> String {
    let target_name = target.title().unwrap_or_else(|| "Unknown".into());
    let settings = crate::store::GeneralSettings::load();
    format_capture_name(
        settings.default_project_name_template.as_deref(),
        &target_name,
        target.kind_str(),
        target.app_name().as_deref(),
        capture,
        chrono::Local::now(),
    )
}

pub(crate) fn create_named_project(base: &std::path::Path, name: &str) -> anyhow::Result<PathBuf> {
    let name = sanitize_filename::sanitize(name.replace([':', '/'], "."));
    frameever_utils::storage::create_project(base, &name)
        .with_context(|| format!("creating project in {}", base.display()))
}

const APP_NAME_MAX_CHARS: usize = 24;

fn filename_app_name(app_name: Option<&str>) -> String {
    let kept: String = app_name
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let trimmed = kept.trim_matches('-');
    trimmed.chars().take(APP_NAME_MAX_CHARS).collect()
}

pub(crate) fn format_capture_name(
    template: Option<&str>,
    target_name: &str,
    target_kind: &str,
    app_name: Option<&str>,
    capture: NamedCapture,
    datetime: chrono::DateTime<chrono::Local>,
) -> String {
    let target_name = if target_name.chars().count() > 180 {
        format!("{}...", target_name.chars().take(180).collect::<String>())
    } else {
        target_name.to_string()
    };
    let (recording_mode, mode) = match capture {
        NamedCapture::Studio => ("Studio", "studio"),
        NamedCapture::Instant => ("Instant", "instant"),
        NamedCapture::Screenshot => ("Screenshot", "screenshot"),
    };
    let formatted = template
        .unwrap_or(crate::store::DEFAULT_PROJECT_NAME_TEMPLATE)
        .replace("{recording_mode}", recording_mode)
        .replace("{mode}", mode)
        .replace("{target_kind}", target_kind);
    let formatted = replace_datetime_template_token(&formatted, "date", "%Y-%m-%d", datetime);
    let formatted = replace_datetime_template_token(&formatted, "time", "%I:%M %p", datetime);
    let formatted =
        replace_datetime_template_token(&formatted, "moment", "%Y-%m-%d %H:%M", datetime);
    replace_app_token(&replace_random_template_tokens(&formatted), app_name)
        .replace("{target_name}", &target_name)
}

fn replace_app_token(input: &str, app_name: Option<&str>) -> String {
    let app = filename_app_name(app_name);
    if !app.is_empty() {
        return input.replace("{app}", &app);
    }
    ["_{app}", "-{app}", " {app}", "{app}"]
        .iter()
        .fold(input.to_string(), |name, token| name.replace(token, ""))
}

fn project_pretty_name(project_path: &std::path::Path) -> String {
    project_path
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(frameever_utils::brand::DEFAULT_RECORDING_NAME)
        .to_string()
}

fn replace_random_template_tokens(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut remaining = input;

    while let Some(start) = remaining.find("{random") {
        output.push_str(&remaining[..start]);
        let candidate = &remaining[start..];
        let Some(end) = candidate.find('}') else {
            output.push_str(candidate);
            return output;
        };
        let token = &candidate[..=end];
        let length = if token == "{random}" {
            Some(10)
        } else {
            token
                .strip_prefix("{random:")
                .and_then(|value| value.strip_suffix('}'))
                .and_then(|value| value.parse::<usize>().ok())
        };
        if let Some(length @ 1..=32) = length {
            let random = crate::store::new_uuid_v4().replace('-', "");
            output.push_str(&random[..length]);
        } else {
            output.push_str(token);
        }
        remaining = &candidate[end + 1..];
    }
    output.push_str(remaining);
    output
}

fn replace_datetime_template_token(
    input: &str,
    name: &str,
    default_format: &str,
    datetime: chrono::DateTime<chrono::Local>,
) -> String {
    let mut output = String::with_capacity(input.len());
    let mut remaining = input;
    let prefix = format!("{{{name}");

    while let Some(start) = remaining.find(&prefix) {
        output.push_str(&remaining[..start]);
        let candidate = &remaining[start..];
        let Some(end) = candidate.find('}') else {
            output.push_str(candidate);
            return output;
        };
        let token = &candidate[1..end];
        if token == name {
            output.push_str(&datetime.format(default_format).to_string());
        } else if let Some(custom_format) = token.strip_prefix(&format!("{name}:")) {
            use std::fmt::Write as _;
            let format = frameever_utils::moment_format_to_chrono(custom_format);
            let mut rendered = String::new();
            if write!(rendered, "{}", datetime.format(&format)).is_ok() {
                output.push_str(&rendered);
            } else {
                output.push_str(&candidate[..=end]);
            }
        } else {
            output.push_str(&candidate[..=end]);
        }
        remaining = &candidate[end + 1..];
    }
    output.push_str(remaining);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::BlurMode;

    #[test]
    fn each_mode_records_at_its_own_frame_rate() {
        use crate::store::FrameRate;
        let mut settings = crate::store::GeneralSettings {
            studio_frame_rate: FrameRate::Fixed(24),
            instant_frame_rate: FrameRate::Fixed(120),
            ..Default::default()
        };
        assert_eq!(
            recording_defaults(&settings, RecordingMode::Studio).max_fps,
            24
        );
        assert_eq!(
            recording_defaults(&settings, RecordingMode::Instant).max_fps,
            120
        );
        settings.studio_frame_rate = FrameRate::MatchDisplay;
        settings.instant_frame_rate = FrameRate::MatchDisplay;
        assert_eq!(
            recording_defaults(&settings, RecordingMode::Studio).max_fps,
            frameever_recording::MAX_STUDIO_FPS
        );
        assert_eq!(
            recording_defaults(&settings, RecordingMode::Instant).max_fps,
            frameever_recording::MAX_INSTANT_FPS
        );
    }

    #[test]
    fn a_custom_bitrate_reaches_studio_recordings_on_top_of_balanced() {
        use crate::store::StudioQuality;
        let mut settings = crate::store::GeneralSettings {
            studio_recording_quality: StudioQuality::Custom,
            studio_video_bitrate_mbps: Some(45),
            ..Default::default()
        };
        let studio = recording_defaults(&settings, RecordingMode::Studio);
        assert_eq!(studio.studio_video_bitrate, Some(45_000_000));
        assert_eq!(
            studio.studio_recording_quality,
            frameever_recording::StudioQuality::Balanced
        );
        settings.studio_recording_quality = StudioQuality::Ultra;
        let studio = recording_defaults(&settings, RecordingMode::Studio);
        assert_eq!(studio.studio_video_bitrate, None);
        assert_eq!(
            studio.studio_recording_quality,
            frameever_recording::StudioQuality::Ultra
        );
    }

    #[test]
    fn a_full_bubble_picture_keeps_its_own_aspect_in_the_project() {
        let dir = temp_project("camera-picture-aspect");
        let path = dir.join("project-config.json");
        let snapshot = StudioCameraSnapshot {
            blur: BlurMode::Off,
            placement: None,
            preview: crate::store::CameraWindowState {
                shape: crate::store::CameraShape::Full,
                ..Default::default()
            },
            size_percent: None,
        };
        std::fs::write(
            &path,
            br#"{"cameraPicture":"content/images/camera-picture.jpg"}"#,
        )
        .unwrap();
        assert!(apply_camera_preview_to_project_config(
            &dir,
            BlurMode::Off,
            None,
            Some(snapshot)
        ));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(written["camera"].get("aspectRatio").is_none(), "{written}");

        std::fs::write(&path, b"{}").unwrap();
        assert!(apply_camera_preview_to_project_config(
            &dir,
            BlurMode::Off,
            None,
            Some(snapshot)
        ));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(written["camera"].get("aspectRatio").is_some(), "{written}");

        let preparing = preparing_presentation(
            &frameever_project::ProjectConfiguration::default(),
            Some(snapshot),
            Some(STUDIO_CAMERA_PICTURE.to_string()),
        )
        .unwrap();
        assert_eq!(preparing.camera.aspect_ratio, None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_studio_picture_counts_only_without_a_recorded_camera() {
        let dir = temp_project("camera-picture");
        assert_eq!(studio_camera_picture(&dir, false), None);
        std::fs::create_dir_all(dir.join("content/images")).unwrap();
        std::fs::write(dir.join(STUDIO_CAMERA_PICTURE), b"jpeg").unwrap();
        assert_eq!(
            studio_camera_picture(&dir, false).as_deref(),
            Some(STUDIO_CAMERA_PICTURE)
        );
        assert_eq!(studio_camera_picture(&dir, true), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_studio_picture_is_written_without_touching_other_keys() {
        let dir = temp_project("camera-picture-config");
        let path = dir.join("project-config.json");
        let original = serde_json::json!({
            "camera": { "hide": false, "futureCameraSetting": "retained" },
            "futureProjectSetting": [1, 2, 3]
        });
        std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        assert!(set_project_camera_picture(&dir, STUDIO_CAMERA_PICTURE));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut expected = original.clone();
        expected["cameraPicture"] = STUDIO_CAMERA_PICTURE.into();
        assert_eq!(written, expected);
        assert_eq!(
            frameever_project::ProjectConfiguration::load(&dir)
                .unwrap()
                .camera_picture
                .as_deref(),
            Some(STUDIO_CAMERA_PICTURE)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    use chrono::TimeZone as _;
    use serde_json::Value;

    #[test]
    fn recording_project_names_honor_mode_target_and_custom_datetime_formats() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 8, 25, 14, 7, 9)
            .single()
            .unwrap();

        assert_eq!(
            format_capture_name(
                Some(
                    "{recording_mode}-{mode}-{target_kind}-{target_name}-{date:DD/MM/YYYY}-{time:HH.mm}-{moment:YYYYMMDD_HHmmss}"
                ),
                "Example Window",
                "Window",
                None,
                NamedCapture::Instant,
                timestamp,
            ),
            "Instant-instant-Window-Example Window-25/08/2026-14.07-20260825_140709"
        );
    }

    #[test]
    fn recording_project_names_preserve_unknown_tokens_and_limit_target_length() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 8, 25, 9, 15, 0)
            .single()
            .unwrap();
        let target = "x".repeat(200);

        assert_eq!(
            format_capture_name(
                Some("{mode}-{target_name}-{unknown}"),
                &target,
                "Display",
                None,
                NamedCapture::Studio,
                timestamp,
            ),
            format!("studio-{}...-{{unknown}}", "x".repeat(180))
        );
    }

    #[test]
    fn recording_project_names_keep_a_custom_format_chrono_cannot_render() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 8, 25, 9, 15, 0)
            .single()
            .unwrap();

        assert_eq!(
            format_capture_name(
                Some("{date:YYYY 100%}-{moment:YYYY %Q}-{time:HH.mm}"),
                "Example Window",
                "Window",
                None,
                NamedCapture::Studio,
                timestamp,
            ),
            "{date:YYYY 100%}-{moment:YYYY %Q}-09.15"
        );
    }

    #[test]
    fn recording_project_names_keep_placeholders_in_the_window_title() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 8, 25, 9, 15, 0)
            .single()
            .unwrap();

        assert_eq!(
            format_capture_name(
                Some("{target_name} {date}"),
                "Notes {date} {time:100%} {random}",
                "Window",
                None,
                NamedCapture::Studio,
                timestamp,
            ),
            "Notes {date} {time:100%} {random} 2026-08-25"
        );
    }

    #[test]
    fn the_default_name_is_the_brand_and_a_sortable_timestamp() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 11, 28, 21, 41, 3)
            .single()
            .unwrap();
        let name = |app: Option<&str>, capture| {
            format_capture_name(None, "DELL U2720Q", "Display", app, capture, timestamp)
        };

        assert_eq!(
            name(None, NamedCapture::Studio),
            "FrameEver_2026-11-28_21-41-03"
        );
        assert_eq!(
            name(None, NamedCapture::Screenshot),
            "FrameEver_2026-11-28_21-41-03"
        );
        assert_eq!(
            name(Some("chrome"), NamedCapture::Instant),
            "FrameEver_2026-11-28_21-41-03_chrome"
        );
    }

    #[test]
    fn the_app_name_keeps_only_short_ascii_letters_digits_and_hyphens() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 11, 28, 9, 5, 0)
            .single()
            .unwrap();
        let name = |app: &str| {
            format_capture_name(
                None,
                "",
                "Window",
                Some(app),
                NamedCapture::Studio,
                timestamp,
            )
        };

        assert_eq!(
            name("Code - Insiders"),
            "FrameEver_2026-11-28_09-05-00_Code-Insiders"
        );
        assert_eq!(name("微信"), "FrameEver_2026-11-28_09-05-00");
        assert_eq!(
            format_capture_name(
                Some("_{date}_{app}_{target_name} -"),
                "Notes",
                "Display",
                None,
                NamedCapture::Studio,
                timestamp,
            ),
            "_2026-11-28_Notes -"
        );
        assert_eq!(
            name(&"a".repeat(40)),
            format!("FrameEver_2026-11-28_09-05-00_{}", "a".repeat(24))
        );
    }

    #[test]
    fn screenshots_fill_the_mode_placeholders_with_screenshot() {
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 11, 28, 9, 5, 0)
            .single()
            .unwrap();

        assert_eq!(
            format_capture_name(
                Some("{recording_mode}-{mode}-{app}"),
                "",
                "Area",
                None,
                NamedCapture::Screenshot,
                timestamp,
            ),
            "Screenshot-screenshot"
        );
    }

    #[test]
    fn a_default_named_project_has_no_spaces_and_counts_duplicates_with_underscores() {
        let base = temp_project("default-name");
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 11, 28, 21, 41, 3)
            .single()
            .unwrap();
        let name = format_capture_name(
            None,
            "Untitled",
            "Window",
            Some("chrome"),
            NamedCapture::Studio,
            timestamp,
        );
        let first = create_named_project(&base, &name).unwrap();
        let second = create_named_project(&base, &name).unwrap();

        assert_eq!(
            project_pretty_name(&first),
            "FrameEver_2026-11-28_21-41-03_chrome"
        );
        assert_eq!(
            project_pretty_name(&second),
            "FrameEver_2026-11-28_21-41-03_chrome_2"
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn studio_and_instant_projects_are_named_by_the_project_name_template() {
        let base = temp_project("pretty-name");
        let timestamp = chrono::Local
            .with_ymd_and_hms(2026, 11, 6, 15, 29, 14)
            .single()
            .unwrap();
        let name = format_capture_name(
            Some("{target_name} ({target_kind}) {date} {time:hh.mm A}"),
            "Untitled",
            "Window",
            None,
            NamedCapture::Studio,
            timestamp,
        );
        let project = create_named_project(&base, &name).unwrap();

        assert_eq!(
            project_pretty_name(&project),
            "Untitled (Window) 2026-11-06 03.29 PM"
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    fn default_preset_store(config: serde_json::Value) -> crate::presets::PresetsStore {
        crate::presets::PresetsStore {
            presets: vec![
                crate::presets::PresetEntry {
                    name: "Other".into(),
                    config: serde_json::json!({ "background": { "padding": 5.0 } }),
                },
                crate::presets::PresetEntry {
                    name: "Mine".into(),
                    config,
                },
            ],
            default: Some(1),
        }
    }

    #[test]
    fn a_new_recording_opens_with_the_default_preset_and_keeps_its_timeline() {
        let dir = temp_project("default-preset");
        let recorded: frameever_project::ProjectConfiguration =
            serde_json::from_value(serde_json::json!({
                "timeline": {
                    "segments": [{ "recordingSegment": 1, "start": 0.5, "end": 3.0, "timescale": 1.0 }],
                    "zoomSegments": []
                },
                "clips": [{ "index": 0, "offsets": { "mic": -0.125 } }]
            }))
            .unwrap();
        recorded.write(&dir).unwrap();
        let mut styled = frameever_project::ProjectConfiguration::default();
        styled.background.padding = 24.0;
        styled.camera.size = 45.0;
        let presets = default_preset_store(crate::presets::preset_config(&styled));

        assert!(apply_default_preset_to_project_config(&dir, &presets));

        let opened = frameever_project::ProjectConfiguration::load(&dir).unwrap();
        assert_eq!(opened.background.padding, 24.0);
        assert_eq!(opened.camera.size, 45.0);
        assert_eq!(
            serde_json::to_value(&opened.timeline).unwrap(),
            serde_json::to_value(&recorded.timeline).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&opened.clips).unwrap(),
            serde_json::to_value(&recorded.clips).unwrap()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_usable_default_preset_leaves_a_new_recording_untouched() {
        let dir = temp_project("no-default-preset");
        frameever_project::ProjectConfiguration::default()
            .write(&dir)
            .unwrap();
        let original = std::fs::read(dir.join("project-config.json")).unwrap();
        let mut presets = default_preset_store(serde_json::json!({ "background": 42 }));
        assert!(!apply_default_preset_to_project_config(&dir, &presets));
        presets.default = None;
        assert!(!apply_default_preset_to_project_config(&dir, &presets));
        assert_eq!(
            std::fs::read(dir.join("project-config.json")).unwrap(),
            original
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn window_title_with_windows_reserved_characters_creates_a_project_directory() {
        let base = temp_project("window-title");
        let project = create_named_project(
            &base,
            "NATO fighter jets | News World | Metro News : / * ? < > (Window)",
        )
        .unwrap();
        let filename = project.file_name().unwrap().to_string_lossy().into_owned();

        assert!(filename.ends_with(".ever"));
        assert!(!filename.chars().any(|c| "\\/:*?\"<>|".contains(c)));
        assert!(frameever_utils::storage::is_project(&project));
        assert_eq!(
            frameever_utils::storage::format_version(&project),
            Some(frameever_utils::storage::FORMAT_VERSION)
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    fn temp_project(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "frameever-gpui-config-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_display_target() -> ScreenCaptureTarget {
        ScreenCaptureTarget::Display {
            id: "1".parse().unwrap(),
        }
    }

    #[test]
    fn animated_gradient_preference_preserves_camera_only_presentation() {
        let dir = temp_project("animated-camera-only");
        let path = dir.join("project-config.json");
        let original =
            serde_json::to_vec(&frameever_project::ProjectConfiguration::default()).unwrap();
        std::fs::write(&path, &original).unwrap();
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(frameever_project::AnimatedGradientConfig::default()),
            ..Default::default()
        };
        assert!(!apply_animated_gradient_to_project_config(
            &dir,
            &ScreenCaptureTarget::CameraOnly,
            &library,
        ));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(apply_animated_gradient_to_project_config(
            &dir,
            &test_display_target(),
            &library,
        ));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["background"]["source"]["type"], "animatedGradient");
        assert_eq!(
            written["background"]["padding"],
            crate::editor_sidebar::DEFAULT_BACKGROUND_PADDING
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn animated_gradient_preference_is_inactive_without_selection_and_config() {
        let dir = temp_project("animated-inactive");
        let path = dir.join("project-config.json");
        let original =
            serde_json::to_vec(&frameever_project::ProjectConfiguration::default()).unwrap();
        std::fs::write(&path, &original).unwrap();
        for library in [
            frameever_project::AnimatedGradientLibrary {
                selected: false,
                last_used: Some(frameever_project::AnimatedGradientConfig::default()),
                ..Default::default()
            },
            frameever_project::AnimatedGradientLibrary {
                selected: true,
                ..Default::default()
            },
        ] {
            assert!(!apply_animated_gradient_to_project_config(
                &dir,
                &test_display_target(),
                &library
            ));
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn animated_gradient_preference_applies_normalized_config_and_visible_padding() {
        let dir = temp_project("animated-new-project");
        let path = dir.join("project-config.json");
        frameever_project::ProjectConfiguration::default()
            .write(&dir)
            .unwrap();
        let mut gradient = frameever_project::AnimatedGradientConfig::from_seed(73);
        gradient.motion_speed = 800.;
        gradient.flow_scale = 0.;
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(gradient.clone()),
            ..Default::default()
        };
        assert!(apply_animated_gradient_to_project_config(
            &dir,
            &test_display_target(),
            &library
        ));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["background"]["source"]["type"], "animatedGradient");
        assert_eq!(
            written["background"]["source"]["config"],
            serde_json::to_value(gradient.normalized()).unwrap()
        );
        assert_eq!(
            written["background"]["padding"],
            crate::editor_sidebar::DEFAULT_BACKGROUND_PADDING
        );
        assert!(!apply_animated_gradient_to_project_config(
            &dir,
            &test_display_target(),
            &library
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn animated_gradient_preference_preserves_unknown_fields_and_edits() {
        let dir = temp_project("animated-preserve");
        let path = dir.join("project-config.json");
        let original = serde_json::json!({
            "background": {
                "source": {"type": "color", "value": [255, 255, 255], "alpha": 255, "futureSourceField": 42},
                "padding": 18.0,
                "rounding": 27.0,
                "futureBackgroundField": {"preserved": true}
            },
            "timeline": {"segments": [{"recordingClip": 0, "start": 0.0, "end": 3.0}]},
            "clips": [{"aFutureClipField": [1, 2, 3]}],
            "camera": {"backgroundBlur": {"mode": "heavy"}},
            "aFieldFromANewerBuild": 42
        });
        std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let gradient = frameever_project::AnimatedGradientConfig::default();
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(gradient.clone()),
            ..Default::default()
        };
        assert!(apply_animated_gradient_to_project_config(
            &dir,
            &test_display_target(),
            &library
        ));
        let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut expected = original;
        expected["background"]["source"] = serde_json::json!({
            "type": "animatedGradient",
            "config": gradient.normalized(),
            "futureSourceField": 42
        });
        assert_eq!(written, expected);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn animated_gradient_preference_leaves_malformed_projects_untouched() {
        let dir = temp_project("animated-malformed");
        let path = dir.join("project-config.json");
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(frameever_project::AnimatedGradientConfig::default()),
            ..Default::default()
        };
        assert!(!apply_animated_gradient_to_project_config(
            &dir,
            &test_display_target(),
            &library
        ));
        assert!(!path.exists());
        for original in [
            "{ not valid JSON",
            "[]",
            "{}",
            "{\"background\":[]}",
            "{\"background\":{\"source\":null}}",
            "{\"background\":{\"source\":{\"type\":\"color\",\"value\":[255,255,255],\"alpha\":255},\"padding\":\"invalid\"}}",
        ] {
            std::fs::write(&path, original).unwrap();
            assert!(!apply_animated_gradient_to_project_config(
                &dir,
                &test_display_target(),
                &library
            ));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn animated_gradient_preference_does_not_replace_custom_sources() {
        let dir = temp_project("animated-custom");
        let path = dir.join("project-config.json");
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(frameever_project::AnimatedGradientConfig::default()),
            ..Default::default()
        };
        for source in [
            serde_json::json!({"type": "wallpaper", "path": "macOS/tahoe-dark"}),
            serde_json::json!({"type": "image", "path": "custom.png"}),
            serde_json::json!({"type": "color", "value": [254, 255, 255], "alpha": 255}),
            serde_json::json!({"type": "color", "value": [255, 255, 255], "alpha": 0}),
            serde_json::json!({"type": "gradient", "from": [255, 0, 0], "to": [0, 0, 255]}),
            serde_json::json!({"type": "animatedGradient", "config": frameever_project::AnimatedGradientConfig::from_seed(99)}),
        ] {
            let original = serde_json::to_vec(
                &serde_json::json!({"background": {"source": source, "padding": 0}}),
            )
            .unwrap();
            std::fs::write(&path, &original).unwrap();
            assert!(!apply_animated_gradient_to_project_config(
                &dir,
                &test_display_target(),
                &library
            ));
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stopped_instant_metadata_drops_fields_older_versions_wrote() {
        let dir = temp_project("instant-stopped");
        std::fs::write(
            dir.join("recording-meta.json"),
            r#"{"pretty_name":"Storage test","recording":true,"upload":{"state":"Failed","error":"offline"}}"#,
        )
        .unwrap();
        mark_instant_recording_stopped(&dir, &std::sync::Mutex::new(())).unwrap();
        let meta = frameever_project::RecordingMeta::load_for_project(&dir).unwrap();
        assert!(matches!(
            meta.inner,
            frameever_project::RecordingMetaInner::Instant(
                frameever_project::InstantRecordingMeta::InProgress { recording: false }
            )
        ));
        let written = std::fs::read_to_string(dir.join("recording-meta.json")).unwrap();
        assert!(!written.contains("upload"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_instant_metadata_write_preserves_the_previous_recording_state() {
        let dir = temp_project("instant-metadata-write-failure");
        let original = br#"{"pretty_name":"Storage test","recording":true}"#;
        let path = dir.join("recording-meta.json");
        std::fs::write(&path, original).unwrap();

        let result = write_instant_metadata(&dir, |file| {
            std::io::Write::write_all(file, b"{partial")?;
            Err(std::io::Error::other("simulated disk full"))
        });

        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The bridge writes exactly `camera.backgroundBlur.mode` and nothing else
    /// -- the whole reason it is a raw-JSON merge and not a typed round trip.
    /// `ProjectConfiguration` here models a dozen sections this app has no
    /// types for, and serializing our idea of the file back over it would drop
    /// the user's timeline.
    #[test]
    fn bridging_blur_preserves_every_other_key() {
        let dir = temp_project("preserve");
        let original = serde_json::json!({
            "aspectRatio": null,
            "background": { "source": { "type": "wallpaper", "path": "sequoia/1" } },
            "camera": {
                "hide": false,
                "size": 30.0,
                "shape": "square",
                "backgroundBlur": { "mode": "off" }
            },
            "timeline": { "segments": [{ "recordingClip": 0, "start": 0.0, "end": 3.0 }] },
            "aFieldFromANewerBuild": 42
        });
        std::fs::write(
            dir.join("project-config.json"),
            serde_json::to_vec_pretty(&original).unwrap(),
        )
        .unwrap();

        assert!(apply_camera_blur_to_project_config(&dir, BlurMode::Light));

        let written: Value =
            serde_json::from_slice(&std::fs::read(dir.join("project-config.json")).unwrap())
                .unwrap();
        assert_eq!(written["camera"]["backgroundBlur"]["mode"], "light");
        assert_eq!(written["camera"]["size"], 30.0);
        assert_eq!(written["camera"]["shape"], "square");
        assert_eq!(written["background"], original["background"]);
        assert_eq!(written["timeline"], original["timeline"]);
        assert_eq!(written["aFieldFromANewerBuild"], 42);
        assert_eq!(
            written.as_object().unwrap().len(),
            original.as_object().unwrap().len(),
            "no keys added or dropped"
        );

        // Heavy overwrites Light in place, and Off is written just as
        // explicitly -- `project_config_from_recording` always assigns the
        // field, it does not skip the default.
        assert!(apply_camera_blur_to_project_config(&dir, BlurMode::Heavy));
        let written: Value =
            serde_json::from_slice(&std::fs::read(dir.join("project-config.json")).unwrap())
                .unwrap();
        assert_eq!(written["camera"]["backgroundBlur"]["mode"], "heavy");

        assert!(apply_camera_blur_to_project_config(&dir, BlurMode::Off));
        let written: Value =
            serde_json::from_slice(&std::fs::read(dir.join("project-config.json")).unwrap())
                .unwrap();
        assert_eq!(written["camera"]["backgroundBlur"]["mode"], "off");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bridging_camera_placement_preserves_unknown_fields_and_saved_edits() {
        let dir = temp_project("camera-placement");
        let path = dir.join("project-config.json");
        let original = serde_json::json!({
            "camera": {
                "size": 41.0,
                "mirror": true,
                "manualPosition": { "x": 0.1, "y": 0.9 },
                "position": { "x": "right", "y": "bottom", "futureAxis": 1 },
                "backgroundBlur": { "mode": "light", "futureSetting": 123 },
                "futureCameraSetting": "retained"
            },
            "timeline": { "segments": [{ "start": 1.0, "end": 7200.0 }] },
            "futureProjectSetting": [1, 2, 3]
        });
        let placement =
            frameever_recording::camera_placement::RecordingCameraPlacement::from_bounds(
                [860.0, 20.0, 200.0, 200.0],
                [0.0, 0.0, 1920.0, 1080.0],
            )
            .unwrap();
        for blur in [BlurMode::Off, BlurMode::Remove] {
            std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
            assert!(apply_camera_preview_to_project_config(
                &dir,
                blur,
                Some(placement),
                None
            ));
            let written: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let mut expected = original.clone();
            expected["camera"]["backgroundBlur"]["mode"] = blur_mode_json(blur).into();
            expected["camera"]["manualPosition"] = Value::Null;
            expected["camera"]["position"]["x"] = "center".into();
            expected["camera"]["position"]["y"] = "top".into();
            assert_eq!(written, expected);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn camera_appearance_carries_the_preview_shape_and_recorded_size() {
        use crate::store::{CameraShape, CameraWindowState};
        for (shape, expected_shape, expected_rounding, expected_corners) in [
            (CameraShape::Round, "square", 100.0, "rounded"),
            (CameraShape::Square, "square", 20.0, "squircle"),
            (CameraShape::Full, "source", 20.0, "squircle"),
        ] {
            let mut camera =
                serde_json::json!({"size": 30.0, "futureField": 42, "roundingType": "squircle"})
                    .as_object()
                    .unwrap()
                    .clone();
            apply_camera_appearance(
                &mut camera,
                CameraWindowState {
                    size: 200.0,
                    shape,
                    ..CameraWindowState::default()
                },
                Some(25.0),
            );
            assert_eq!(camera["shape"], expected_shape);
            assert_eq!(camera["rounding"], expected_rounding);
            assert_eq!(camera["roundingType"], expected_corners);
            assert_eq!(camera["size"], 25.0);
            assert_eq!(camera["sizeIncludesPadding"], true);
            assert_eq!(camera["futureField"], 42);
        }
    }

    #[test]
    fn camera_wide_framing_survives_the_project_camera_round_trip() {
        let camera: frameever_project::Camera = serde_json::from_value(serde_json::json!({
            "shape": "source", "aspectRatio": 16.0 / 9.0
        }))
        .unwrap();
        let written = serde_json::to_value(camera).unwrap();
        assert_eq!(written["aspectRatio"], 16.0 / 9.0);
        let legacy: frameever_project::Camera = serde_json::from_str("{}").unwrap();
        assert!(!legacy.size_includes_padding);
        assert!(legacy.aspect_ratio.is_none());
        assert_eq!(
            frameever_rendering::camera_crop_bounds([640., 480.], 16. / 9.),
            [0., 60., 640., 420.]
        );
        assert_eq!(
            frameever_rendering::camera_crop_bounds([480., 640.], 16. / 9.),
            [0., 185., 480., 455.]
        );
    }

    /// A config written by a build that predates `backgroundBlur` (or one that
    /// never had a camera section at all) gets the key created rather than
    /// being skipped.
    #[test]
    fn bridging_blur_creates_the_missing_section() {
        let dir = temp_project("create");
        std::fs::write(dir.join("project-config.json"), br#"{"aspectRatio":null}"#).unwrap();

        assert!(apply_camera_blur_to_project_config(&dir, BlurMode::Heavy));

        let written: Value =
            serde_json::from_slice(&std::fs::read(dir.join("project-config.json")).unwrap())
                .unwrap();
        assert_eq!(written["camera"]["backgroundBlur"]["mode"], "heavy");
        assert!(written.get("aspectRatio").is_some());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The store rule, on the other shared file: a config that does not parse
    /// is never replaced. Overwriting it would delete the user's edit.
    #[test]
    fn a_corrupt_project_config_is_never_overwritten() {
        let dir = temp_project("corrupt");
        let path = dir.join("project-config.json");
        std::fs::write(&path, b"{ this is not json").unwrap();

        assert!(!apply_camera_blur_to_project_config(&dir, BlurMode::Light));
        assert_eq!(std::fs::read(&path).unwrap(), b"{ this is not json");

        // And a project with no config at all is a no-op, not a fresh file:
        // the config is frameever-recording's to write.
        let empty = temp_project("empty");
        assert!(!apply_camera_blur_to_project_config(
            &empty,
            BlurMode::Light
        ));
        assert!(!empty.join("project-config.json").exists());

        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&empty).ok();
    }

    /// The delete guard refuses anything that could reach outside the
    /// recordings library -- `..` components before any IO at all, and a path
    /// that is not under the library root. (The happy path is exercised by
    /// the editor-append flow; it depends on the user's configured library
    /// location, which a unit test must not touch.)
    #[test]
    fn recording_delete_guards_the_library_root() {
        assert!(delete_recording_directory(std::path::Path::new("/tmp/../etc")).is_err());
        assert!(
            delete_recording_directory(std::path::Path::new(
                "/System/definitely-not-the-frameever-library.ever"
            ))
            .is_err()
        );
    }

    /// The spelling has to match `BackgroundBlurMode`'s serde exactly or the
    /// editor's `#[serde(default)]` would quietly swallow the value.
    #[test]
    fn blur_modes_use_the_project_crates_spelling() {
        for (mode, json) in [
            (BlurMode::Off, "off"),
            (BlurMode::Light, "light"),
            (BlurMode::Heavy, "heavy"),
            (BlurMode::Remove, "remove"),
        ] {
            assert_eq!(blur_mode_json(mode), json);
            let parsed: frameever_project::BackgroundBlurMode =
                serde_json::from_value(Value::String(json.to_string()))
                    .expect("the project crate parses what we write");
            assert_eq!(
                serde_json::to_value(parsed).unwrap(),
                Value::String(json.to_string())
            );
        }
    }

    #[test]
    fn a_storage_check_that_cannot_run_does_not_block_the_save() {
        let directory = tempfile::tempdir().unwrap();
        for kind in [
            frameever_utils::disk_space::FinalizationKind::Studio,
            frameever_utils::disk_space::FinalizationKind::Instant,
        ] {
            ensure_finalization_storage(&directory.path().join("missing.ever"), kind).unwrap();
        }
        finalization_storage_verdict(
            directory.path(),
            Err(std::io::Error::other(
                "The system cannot find the path specified. (0x80070003)",
            )),
        )
        .unwrap();
    }

    #[test]
    fn a_measured_storage_shortage_still_refuses_the_save() {
        use frameever_utils::disk_space::{RECORDING_DISK_RESERVE_BYTES, RecordingStorage};
        let directory = tempfile::tempdir().unwrap();
        let recording_bytes = 1024 * 1024 * 1024;
        for finalization_copies in [2, 3] {
            let needed = recording_bytes * finalization_copies + RECORDING_DISK_RESERVE_BYTES / 2;
            let error = finalization_storage_verdict(
                directory.path(),
                Ok(RecordingStorage {
                    available_bytes: needed,
                    recording_bytes,
                    finalization_copies,
                }),
            )
            .unwrap_err();
            assert!(error.to_string().starts_with("Low storage."), "{error}");
            finalization_storage_verdict(
                directory.path(),
                Ok(RecordingStorage {
                    available_bytes: needed + 1,
                    recording_bytes,
                    finalization_copies,
                }),
            )
            .unwrap();
        }
    }
}

#[cfg(test)]
mod capture_stop_contract_tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn late_studio_save_that_finishes_within_the_wait_is_the_stop_result() {
        let save = tokio::spawn(async {
            tokio::time::sleep(
                STUDIO_FINISH_WAIT.saturating_sub(std::time::Duration::from_secs(1)),
            )
            .await;
            (true, Ok(PathBuf::from("saved-project")))
        });
        let (stopped, result) = wait_for_studio_save(
            save,
            PathBuf::from("saved-project"),
            None,
            std::future::pending(),
        )
        .await;
        assert!(stopped);
        assert_eq!(result.unwrap(), PathBuf::from("saved-project"));
    }

    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn late_studio_save_past_the_wait_hands_the_app_back_and_keeps_saving() {
        let (saved_tx, saved_rx) = tokio::sync::oneshot::channel();
        let save = tokio::spawn(async move {
            tokio::time::sleep(STUDIO_FINISH_WAIT + std::time::Duration::from_secs(30)).await;
            saved_tx.send(()).unwrap();
            (true, Ok(PathBuf::from("saved-project")))
        });
        let started = tokio::time::Instant::now();
        let (stopped, result) = wait_for_studio_save(
            save,
            PathBuf::from("saved-project"),
            None,
            std::future::pending(),
        )
        .await;
        assert!(stopped);
        assert!(started.elapsed() < STUDIO_FINISH_WAIT + std::time::Duration::from_secs(1));
        let error = result.unwrap_err();
        assert!(error.chain().any(|cause| cause.is::<StudioStillSaving>()));
        saved_rx
            .await
            .expect("the save keeps running after the app is handed back");
    }

    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn a_stalled_late_studio_stop_hands_the_app_back_before_the_finish_wait() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Stalled.ever");
        let (saved_tx, saved_rx) = tokio::sync::oneshot::channel();
        let saved = project.clone();
        let save = tokio::spawn(async move {
            tokio::time::sleep(STUDIO_FINISH_WAIT + std::time::Duration::from_secs(30)).await;
            saved_tx.send(()).unwrap();
            (true, Ok(saved))
        });
        let started = tokio::time::Instant::now();

        let (stopped, result) = wait_for_studio_save(
            save,
            project.clone(),
            None,
            tokio::time::sleep(studio_recording::STUDIO_FINISH_STALL),
        )
        .await;

        assert!(stopped);
        assert!(started.elapsed() < STUDIO_FINISH_WAIT);
        assert!(result.unwrap_err().is::<StudioStillSaving>());
        assert!(crate::library::saving::is_saving(&project));
        saved_rx
            .await
            .expect("the save keeps running after a stalled stop hands the app back");
    }

    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn a_project_handed_back_still_saving_stays_saving_until_its_save_lands() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Late.ever");
        let (land, landed) = tokio::sync::oneshot::channel::<()>();
        let saved = project.clone();
        let save = tokio::spawn(async move {
            landed.await.unwrap();
            (true, Ok(saved))
        });
        assert!(!crate::library::saving::is_saving(&project));

        let (_, result) =
            wait_for_studio_save(save, project.clone(), None, std::future::pending()).await;

        assert!(result.unwrap_err().is::<StudioStillSaving>());
        assert!(crate::library::saving::is_saving(&project));
        land.send(()).unwrap();
        for _ in 0..100 {
            if !crate::library::saving::is_saving(&project) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!crate::library::saving::is_saving(&project));
    }

    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn a_background_save_that_gives_up_stops_saving() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Given up.ever");
        let save = tokio::spawn(async {
            tokio::time::sleep(studio_recording::STUDIO_SAVE_CEILING).await;
            (false, Err(anyhow!("still saving at its save deadline")))
        });

        let (_, result) =
            wait_for_studio_save(save, project.clone(), None, std::future::pending()).await;

        assert!(result.unwrap_err().is::<StudioStillSaving>());
        assert!(crate::library::saving::is_saving(&project));
        tokio::time::sleep(studio_recording::STUDIO_SAVE_CEILING).await;
        for _ in 0..100 {
            if !crate::library::saving::is_saving(&project) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!crate::library::saving::is_saving(&project));
    }

    #[tokio::test]
    async fn failed_capture_stop_retains_retry_and_never_runs_finalization() {
        let (stopped, result) = finish_after_capture_stop(
            async { (false, Err(anyhow!("cleanup unconfirmed"))) },
            |(): ()| async { panic!("Failed capture must not finalize") },
        )
        .await;
        assert!(!stopped);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("cleanup unconfirmed")
        );
    }

    #[tokio::test]
    async fn failed_finalization_after_confirmed_capture_stop_is_safe_to_release() {
        let (stopped, result) = finish_after_capture_stop(async { (true, Ok(())) }, |()| async {
            anyhow::bail!("remux failed")
        })
        .await;
        assert!(stopped);
        assert!(result.unwrap_err().to_string().contains("remux failed"));
    }

    #[tokio::test]
    async fn pending_capture_stop_cannot_finalize_or_acknowledge_success() {
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let future = finish_after_capture_stop(async { stop_rx.await.unwrap() }, |()| async {
            Ok(PathBuf::from("saved-project"))
        });
        tokio::pin!(future);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), &mut future)
                .await
                .is_err()
        );
        stop_tx.send((true, Ok(()))).unwrap();
        let (stopped, result) = future.await;
        assert!(stopped);
        assert_eq!(result.unwrap(), PathBuf::from("saved-project"));
    }
    #[tokio::test]
    async fn finalization_panic_preserves_the_successful_capture_stop_acknowledgement() {
        let (stopped, result) = finish_after_capture_stop(async { (true, Ok(())) }, |()| async {
            panic!("post-stop failure")
        })
        .await;
        assert!(stopped);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("after capture stopped")
        );
    }

    #[tokio::test]
    async fn confirmed_media_failure_releases_capture_without_finalizing() {
        let (stopped, result) = finish_after_capture_stop(
            async { (true, Err(anyhow!("encoder exited after truncated media"))) },
            |(): ()| async { panic!("Failed media must not finalize") },
        )
        .await;
        assert!(stopped);
        assert!(result.unwrap_err().to_string().contains("truncated media"));
    }

    #[tokio::test]
    async fn successful_media_without_capture_acknowledgement_cannot_finalize() {
        let (stopped, result) = finish_after_capture_stop(async { (false, Ok(())) }, |()| async {
            panic!("Unconfirmed capture must not finalize")
        })
        .await;
        assert!(!stopped);
        assert!(result.unwrap_err().to_string().contains("unconfirmed"));
    }
}

#[cfg(test)]
mod studio_finalization_tests {
    use super::*;

    #[test]
    fn project_names_expand_filename_safe_random_tokens() {
        let name = replace_random_template_tokens("{random}-{random:16}-{random:0}-{random");
        let parts: Vec<_> = name.split('-').collect();
        assert_eq!(parts[0].len(), 10);
        assert_eq!(parts[1].len(), 16);
        assert!(
            parts[..2]
                .iter()
                .all(|part| { part.chars().all(|character| character.is_ascii_hexdigit()) })
        );
        assert_eq!(parts[2], "{random:0}");
        assert_eq!(parts[3], "{random");
        assert_eq!(replace_random_template_tokens("{random:33}"), "{random:33}");
    }

    #[test]
    fn deleting_a_recording_waits_for_its_thumbnail_write() {
        let library = tempfile::tempdir().unwrap();
        let bundle = library.path().join("Recording.ever");
        std::fs::create_dir_all(bundle.join("screenshots")).unwrap();

        let writing = hold_studio_thumbnail_writes().unwrap();
        let delete = std::thread::spawn({
            let library = library.path().to_path_buf();
            let bundle = bundle.clone();
            move || crate::library::delete_recording_directory_in(&[library], &bundle)
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!delete.is_finished());
        assert!(bundle.exists());
        drop(writing);

        assert_eq!(delete.join().unwrap(), Ok(()));
        assert!(!bundle.exists());
    }

    #[test]
    fn a_held_thumbnail_write_turns_a_delete_away_after_the_wait() {
        let _writing = hold_studio_thumbnail_writes().unwrap();
        assert!(hold_studio_thumbnail_writes_for(std::time::Duration::from_millis(20)).is_none());
    }

    #[test]
    fn a_thumbnail_write_after_a_delete_does_not_recreate_the_bundle() {
        let library = tempfile::tempdir().unwrap();
        let bundle = library.path().join("Recording.ever");
        std::fs::create_dir_all(&bundle).unwrap();

        let deleting = hold_studio_thumbnail_writes().unwrap();
        let writing = std::thread::spawn({
            let bundle = bundle.clone();
            move || write_studio_stop_thumbnail(&bundle)
        });
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!writing.is_finished());
        std::fs::remove_dir_all(&bundle).unwrap();
        drop(deleting);

        writing.join().unwrap();
        assert!(!bundle.exists());
    }

    #[test]
    fn screen_trouble_is_handed_once_to_its_own_recording() {
        let project = PathBuf::from("picture-stopped.ever");
        let at = ScreenTrouble::StoppedUpdating(std::time::Duration::from_millis(20_900));

        remember_screen_trouble(&project, Some(at));
        assert_eq!(take_screen_trouble(&project), Some(at));
        assert_eq!(take_screen_trouble(&project), None);

        remember_screen_trouble(&project, Some(at));
        assert_eq!(take_screen_trouble(Path::new("another.ever")), None);
        assert_eq!(take_screen_trouble(&project), None);
    }

    fn channel() -> (StudioFinalizationPublisher, StudioFinalization) {
        StudioFinalization::channel(PathBuf::from("project.ever"), 42)
    }

    fn completed_without_receipt(path: &str) -> studio_recording::CompletedRecording {
        studio_recording::CompletedRecording {
            project_path: PathBuf::from(path),
            meta: serde_json::from_value(serde_json::json!({
                "segments": [{
                    "display": { "path": "content/segments/segment-0/display", "fps": 30, "start_time": 0.0 }
                }],
                "status": { "status": "NeedsRemux" }
            }))
            .unwrap(),
            cursor_data: Default::default(),
            clean_stopped: None,
            screen_frames: None,
            screen_stopped_updating_at: None,
            screen_encoder_replaced: false,
        }
    }

    #[tokio::test]
    async fn editor_waits_for_complete_finalization_after_capture_acknowledgement() {
        let (publisher, finalization) = channel();
        assert!(!finalization.is_finalizing());
        assert!(finalization.wait_for_capture().now_or_never().is_none());
        assert!(finalization.wait().now_or_never().is_none());
        publisher.capture_stopped();
        assert!(finalization.wait_for_capture().await);
        assert!(finalization.is_finalizing());
        assert!(finalization.wait().now_or_never().is_none());
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        finalization.wait().await.unwrap();
        assert!(!finalization.is_finalizing());
    }

    #[tokio::test]
    async fn completion_before_subscription_is_retained_for_close_and_reopen() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        drop(publisher);
        assert!(finalization.wait_for_capture().await);
        finalization.wait().await.unwrap();
        finalization.clone().wait().await.unwrap();
    }

    #[tokio::test]
    async fn stop_failure_never_opens_a_preparing_editor() {
        let (publisher, finalization) = channel();
        publisher.complete(&Err(anyhow!("capture stop unconfirmed")));
        assert!(!finalization.wait_for_capture().await);
        assert!(!finalization.is_finalizing());
        assert!(
            finalization
                .wait()
                .await
                .unwrap_err()
                .contains("unconfirmed")
        );
    }

    #[tokio::test]
    async fn finalization_failure_remains_an_error_after_capture_stops() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        publisher.complete(&Err(anyhow!("media validation failed")));
        assert!(finalization.wait_for_capture().await);
        assert!(!finalization.is_finalizing());
        assert_eq!(
            finalization.wait().await.unwrap_err(),
            "media validation failed"
        );
    }

    #[tokio::test]
    async fn lost_finalizer_cannot_leave_the_loading_shell_waiting_forever() {
        for capture_stopped in [false, true] {
            let (publisher, finalization) = channel();
            if capture_stopped {
                publisher.capture_stopped();
            }
            drop(publisher);
            assert_eq!(finalization.wait_for_capture().await, capture_stopped);
            assert!(
                finalization
                    .wait()
                    .await
                    .unwrap_err()
                    .contains("files were retained")
            );
        }
    }

    #[tokio::test]
    async fn closing_every_editor_waiter_does_not_cancel_retained_finalization() {
        let (publisher, finalization) = channel();
        let (release, released) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let result = finish_after_capture_stop(async { (true, Ok(())) }, |()| async {
                publisher.capture_stopped();
                released.await.unwrap();
                Ok(PathBuf::from("project.ever"))
            })
            .await;
            publisher.complete(&result.1);
            result
        });
        assert!(finalization.wait_for_capture().await);
        drop(finalization);
        release.send(()).unwrap();
        let (stopped, result) = task.await.unwrap();
        assert!(stopped);
        assert_eq!(result.unwrap(), PathBuf::from("project.ever"));
    }

    #[tokio::test]
    async fn finalizer_panic_publishes_failure_without_losing_capture_acknowledgement() {
        let (publisher, finalization) = channel();
        let result = finish_after_capture_stop(async { (true, Ok(())) }, |()| async {
            publisher.capture_stopped();
            panic!("finalizer failed");
        })
        .await;
        publisher.complete(&result.1);
        assert!(result.0);
        assert!(finalization.wait_for_capture().await);
        assert!(
            finalization
                .wait()
                .await
                .unwrap_err()
                .contains("after capture stopped")
        );
    }

    #[tokio::test]
    async fn capture_acknowledgement_does_not_imply_preparing_sources() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        assert!(finalization.wait_for_capture().await);
        assert!(finalization.wait_for_preparing().now_or_never().is_none());
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        assert!(finalization.wait_for_preparing().await.is_none());
        finalization.wait().await.unwrap();
    }

    #[tokio::test]
    async fn declined_receipt_does_not_finish_post_finalize_work() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        assert!(
            publisher
                .claim_preparing(&completed_without_receipt("project.ever"))
                .is_none()
        );
        assert!(finalization.wait_for_preparing().await.is_none());
        assert!(finalization.is_finalizing());
        assert!(finalization.wait().now_or_never().is_none());
        publisher.complete(&Err(anyhow!("post-finalize task failed")));
        assert_eq!(
            finalization.wait().await.unwrap_err(),
            "post-finalize task failed"
        );
    }

    #[tokio::test]
    async fn preparing_admission_requires_capture_acknowledgement() {
        let (publisher, finalization) = channel();
        assert!(
            publisher
                .claim_preparing_with(&completed_without_receipt("project.ever"), |_, _| panic!(
                    "Capture must be acknowledged before the receipt is claimed"
                ),)
                .is_none()
        );
        assert!(!publisher.state.borrow().preparing_decided);
        assert!(finalization.wait_for_preparing().now_or_never().is_none());
        publisher.complete(&Err(anyhow!("capture stop failed")));
        assert!(finalization.wait_for_preparing().await.is_none());
        assert!(!finalization.wait_for_capture().await);
    }

    #[tokio::test]
    async fn wrong_project_declines_preview_without_changing_finalization_result() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        assert!(
            publisher
                .claim_preparing_with(&completed_without_receipt("other.ever"), |_, _| panic!(
                    "A different project cannot claim this publisher's receipt"
                ),)
                .is_none()
        );
        assert!(publisher.state.borrow().preparing_decided);
        assert!(finalization.wait_for_preparing().await.is_none());
        assert!(finalization.is_finalizing());
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        finalization.wait().await.unwrap();
    }

    #[test]
    fn completed_and_duplicate_attempts_cannot_reopen_preparing_admission() {
        let (publisher, _) = channel();
        publisher.capture_stopped();
        let observed_generation = std::cell::Cell::new(None);
        assert!(
            publisher
                .claim_preparing_with(
                    &completed_without_receipt("project.ever"),
                    |_, generation| {
                        observed_generation.set(Some(generation));
                        None
                    },
                )
                .is_none()
        );
        assert_eq!(observed_generation.get(), Some(42));
        assert!(publisher.state.borrow().preparing_decided);
        let cloned = publisher.clone();
        assert!(
            cloned
                .claim_preparing_with(&completed_without_receipt("project.ever"), |_, _| panic!(
                    "A duplicate finalizer cannot claim a second receipt"
                ),)
                .is_none()
        );
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        assert!(
            cloned
                .claim_preparing_with(&completed_without_receipt("project.ever"), |_, _| panic!(
                    "A completed finalizer cannot reopen preview admission"
                ),)
                .is_none()
        );
        assert_eq!(publisher.target.generation, 42);
        assert_eq!(publisher.target.project_path, PathBuf::from("project.ever"));
        assert!(Arc::ptr_eq(&publisher.target, &cloned.target));
    }

    #[test]
    fn completed_finalization_cannot_mint_a_late_preparing_job() {
        let (publisher, _) = channel();
        publisher.capture_stopped();
        publisher.complete(&Ok(PathBuf::from("project.ever")));
        assert!(!publisher.state.borrow().preparing_decided);
        assert!(
            publisher
                .claim_preparing_with(&completed_without_receipt("project.ever"), |_, _| panic!(
                    "Completed finalization cannot claim a first late receipt"
                ),)
                .is_none()
        );
        assert!(!publisher.state.borrow().preparing_decided);
    }

    #[tokio::test]
    async fn lost_publisher_releases_preparing_waiters_without_success() {
        let (publisher, finalization) = channel();
        publisher.capture_stopped();
        drop(publisher);
        assert!(finalization.wait_for_preparing().await.is_none());
        assert!(finalization.wait().await.is_err());
    }

    #[test]
    fn readiness_identity_does_not_confuse_retries_or_later_recordings() {
        let (_, first) = channel();
        let (_, second) = channel();
        assert!(first.same_job(&first.clone()));
        assert!(!first.same_job(&second));
    }
}

#[cfg(test)]
mod failed_capture_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn startup_metadata_error_waits_for_actual_cleanup_future() {
        let (release, wait) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(finish_windows_startup_setup(
            Err::<(), _>(anyhow!("metadata denied")),
            async { wait.await.map_err(anyhow::Error::from) },
        ));
        tokio::task::yield_now().await;
        assert!(!task.is_finished());
        release.send(()).unwrap();
        assert_eq!(
            task.await.unwrap().unwrap_err().to_string(),
            "metadata denied"
        );
    }

    #[tokio::test]
    async fn startup_cleanup_error_retains_original_failure() {
        let error = finish_windows_startup_setup(Err::<(), _>(anyhow!("setup failed")), async {
            Err(anyhow!("stop failed"))
        })
        .await
        .unwrap_err();
        let chain = format!("{error:#}");
        assert!(chain.contains("setup failed"));
        assert!(chain.contains("stop failed"));
    }

    #[tokio::test]
    async fn successful_startup_setup_does_not_cancel_capture() {
        let output = finish_windows_startup_setup(Ok(7), async {
            panic!("successful capture must not be cancelled")
        })
        .await
        .unwrap();
        assert_eq!(output, 7);
    }

    #[tokio::test]
    async fn cancellation_error_never_persists_stopped_or_reports_success() {
        let written = AtomicBool::new(false);
        let (stopped, result) =
            finish_failed_capture(async { Err(anyhow!("cancel failed")) }, || {
                written.store(true, Ordering::SeqCst);
                Ok(())
            })
            .await;
        assert!(!stopped);
        assert!(!written.load(Ordering::SeqCst));
        assert!(format!("{:#}", result.unwrap_err()).contains("cancel failed"));
    }

    #[tokio::test]
    async fn stop_after_a_joined_pipeline_failure_confirms_capture_stopped() {
        let written = AtomicBool::new(false);
        let (stopped, result) = finish_failed_capture(
            async {
                Err(anyhow::Error::new(
                    frameever_recording::instant_recording::CaptureStoppedAfterFailure::from(
                        anyhow!("Task mux-video failed: encoder rejected a frame"),
                    ),
                ))
            },
            || {
                written.store(true, Ordering::SeqCst);
                Ok(())
            },
        )
        .await;
        assert!(stopped);
        assert!(written.load(Ordering::SeqCst));
        assert!(format!("{:#}", result.unwrap_err()).contains("local files preserved"));
    }

    #[tokio::test]
    async fn acknowledged_cancel_only_persists_stopped_and_keeps_failure() {
        let written = AtomicBool::new(false);
        let (stopped, result) = finish_failed_capture(async { Ok(()) }, || {
            written.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await;
        assert!(stopped);
        assert!(written.load(Ordering::SeqCst));
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn metadata_failure_preserves_error_after_acknowledged_cancel() {
        let (stopped, result) =
            finish_failed_capture(async { Ok(()) }, || Err(anyhow!("metadata denied"))).await;
        assert!(stopped);
        assert!(format!("{:#}", result.unwrap_err()).contains("metadata denied"));
    }

    #[tokio::test]
    async fn held_cancel_cannot_persist_metadata_early() {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let written = Arc::new(AtomicBool::new(false));
        let observed = written.clone();
        let task = tokio::spawn(async move {
            finish_failed_capture(
                async { receiver.await.map_err(anyhow::Error::from) },
                || {
                    observed.store(true, Ordering::SeqCst);
                    Ok(())
                },
            )
            .await
        });
        tokio::task::yield_now().await;
        assert!(!written.load(Ordering::SeqCst));
        sender.send(()).unwrap();
        let (stopped, result) = task.await.unwrap();
        assert!(stopped);
        assert!(result.is_err());
    }
}

#[cfg(all(test, windows))]
mod windows_studio_stop_tests {
    use super::*;

    #[tokio::test]
    async fn studio_stop_error_never_finalizes_or_acknowledges_cleanup() {
        let called = std::sync::atomic::AtomicBool::new(false);
        let (acknowledged, result) = finish_after_capture_stop(
            async { (false, Err::<(), _>(anyhow!("encoder join timed out"))) },
            |_| async {
                called.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(PathBuf::new())
            },
        )
        .await;
        assert!(!acknowledged);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("encoder join timed out")
        );
        assert!(!called.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn healthy_studio_stop_retains_existing_finalization() {
        let (acknowledged, result) =
            finish_after_capture_stop(async { (true, Ok(())) }, |_| async {
                Ok(PathBuf::from("preserved.ever"))
            })
            .await;
        assert!(acknowledged);
        assert_eq!(result.unwrap(), PathBuf::from("preserved.ever"));
    }
}

#[cfg(test)]
mod recording_owned_feed_tests {
    use super::*;
    use kameo::{
        actor::{Recipient, WeakActorRef},
        message::{Context, Message},
    };
    use std::{sync::mpsc, time::Duration};

    #[derive(Actor)]
    struct TestFeed {
        _native_stop: mpsc::Sender<()>,
    }

    struct NativeFrame;

    impl Message<NativeFrame> for TestFeed {
        type Reply = ();

        async fn handle(&mut self, _: NativeFrame, _: &mut Context<Self, Self::Reply>) {}
    }

    struct NativeFeedFixture {
        actor: WeakActorRef<TestFeed>,
        stopped: flume::Receiver<()>,
        worker: std::thread::JoinHandle<()>,
    }

    fn spawn_native_feed() -> (ActorRef<TestFeed>, NativeFeedFixture) {
        let (stop_tx, stop_rx) = mpsc::channel();
        let actor = TestFeed::spawn(TestFeed {
            _native_stop: stop_tx,
        });
        let native_callback: Recipient<NativeFrame> = actor.clone().recipient();
        let weak = actor.downgrade();
        let (stopped_tx, stopped_rx) = flume::bounded(1);
        let worker = std::thread::spawn(move || {
            let _ = stop_rx.recv();
            drop(native_callback);
            stopped_tx.send(()).unwrap();
        });
        (
            actor,
            NativeFeedFixture {
                actor: weak,
                stopped: stopped_rx,
                worker,
            },
        )
    }

    fn native_feed_fixture() -> (Arc<RecordingOwnedFeed<TestFeed>>, NativeFeedFixture) {
        let (actor, native) = spawn_native_feed();
        (Arc::new(RecordingOwnedFeed(actor)), native)
    }

    impl NativeFeedFixture {
        async fn cleaned_up(self) -> bool {
            let stopped =
                tokio::time::timeout(Duration::from_millis(250), self.stopped.recv_async())
                    .await
                    .is_ok();
            if !stopped && let Some(actor) = self.actor.upgrade() {
                actor.kill();
            }
            if !stopped {
                tokio::time::timeout(Duration::from_secs(1), self.stopped.recv_async())
                    .await
                    .unwrap()
                    .unwrap();
            }
            self.worker.join().unwrap();
            stopped
        }
    }

    #[tokio::test]
    async fn fallback_feed_stops_after_startup_failure() {
        let (owner, native) = native_feed_fixture();
        let result: Result<(), ()> = async move {
            let _owner = owner;
            Err(())
        }
        .await;
        assert!(result.is_err());
        assert!(native.cleaned_up().await);
    }

    #[tokio::test]
    async fn cancelling_recording_startup_stops_fallback_feed() {
        let (owner, native) = native_feed_fixture();
        let startup = tokio::spawn(async move {
            let _owner = owner;
            std::future::pending::<()>().await;
        });
        tokio::task::yield_now().await;
        startup.abort();
        assert!(startup.await.unwrap_err().is_cancelled());
        assert!(native.cleaned_up().await);
    }

    #[tokio::test]
    async fn fallback_feed_stops_after_final_recording_clone() {
        let (owner, native) = native_feed_fixture();
        let recording_clone = owner.clone();
        drop(owner);
        assert!(
            tokio::time::timeout(Duration::from_millis(25), native.stopped.recv_async())
                .await
                .is_err()
        );
        drop(recording_clone);
        assert!(native.cleaned_up().await);
    }

    #[tokio::test]
    async fn releasing_fallback_preserves_app_scoped_feed() {
        let (app_feed, app_native) = spawn_native_feed();
        let (fallback, fallback_native) = native_feed_fixture();
        drop(fallback);
        let fallback_stopped = fallback_native.cleaned_up().await;
        let app_still_running =
            tokio::time::timeout(Duration::from_millis(25), app_native.stopped.recv_async())
                .await
                .is_err();
        app_feed.kill();
        drop(app_feed);
        let app_stopped = app_native.cleaned_up().await;
        assert!(fallback_stopped);
        assert!(app_still_running);
        assert!(app_stopped);
    }
}

#[cfg(test)]
mod preparing_presentation_tests {
    use super::*;

    #[test]
    fn supported_preparing_presentation_preserves_every_config_value() {
        let project = frameever_project::ProjectConfiguration::default();
        let shown = preparing_presentation_for(
            &project,
            crate::store::BlurMode::Off,
            &frameever_project::AnimatedGradientLibrary::default(),
            &crate::presets::PresetsStore::default(),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(shown).unwrap(),
            serde_json::to_value(project).unwrap()
        );
    }

    #[test]
    fn live_blur_and_selected_gradient_decline_without_mutating_stopped_config() {
        let project = frameever_project::ProjectConfiguration::default();
        let original = serde_json::to_value(&project).unwrap();
        for blur in [crate::store::BlurMode::Light, crate::store::BlurMode::Heavy] {
            assert!(
                preparing_presentation_for(
                    &project,
                    blur,
                    &frameever_project::AnimatedGradientLibrary::default(),
                    &crate::presets::PresetsStore::default(),
                )
                .is_err()
            );
        }
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(frameever_project::AnimatedGradientConfig::default()),
            ..Default::default()
        };
        assert!(
            preparing_presentation_for(
                &project,
                crate::store::BlurMode::Off,
                &library,
                &crate::presets::PresetsStore::default(),
            )
            .is_err()
        );
        assert_eq!(serde_json::to_value(project).unwrap(), original);
    }

    #[test]
    fn a_default_preset_saved_with_blur_follows_the_live_blur_toggle() {
        let mut blurred = frameever_project::ProjectConfiguration::default();
        blurred.camera.background_blur.mode = frameever_project::BackgroundBlurMode::Heavy;
        let presets = crate::presets::PresetsStore {
            presets: vec![crate::presets::PresetEntry {
                name: "Blurred".into(),
                config: crate::presets::preset_config(&blurred),
            }],
            default: Some(0),
        };
        let shown = preparing_presentation_for(
            &frameever_project::ProjectConfiguration::default(),
            crate::store::BlurMode::Off,
            &frameever_project::AnimatedGradientLibrary::default(),
            &presets,
        )
        .unwrap();
        assert!(!shown.camera.background_blur.is_active());
    }

    #[test]
    fn the_preparing_preview_shows_the_default_preset_instead_of_the_gradient() {
        let project: frameever_project::ProjectConfiguration =
            serde_json::from_value(serde_json::json!({
                "timeline": {
                    "segments": [{ "recordingSegment": 1, "start": 0.5, "end": 3.0, "timescale": 1.0 }],
                    "zoomSegments": []
                }
            }))
            .unwrap();
        let mut styled = frameever_project::ProjectConfiguration::default();
        styled.background.padding = 24.0;
        let presets = crate::presets::PresetsStore {
            presets: vec![crate::presets::PresetEntry {
                name: "Mine".into(),
                config: crate::presets::preset_config(&styled),
            }],
            default: Some(0),
        };
        let library = frameever_project::AnimatedGradientLibrary {
            selected: true,
            last_used: Some(frameever_project::AnimatedGradientConfig::default()),
            ..Default::default()
        };
        let shown =
            preparing_presentation_for(&project, crate::store::BlurMode::Off, &library, &presets)
                .unwrap();
        assert_eq!(shown.background.padding, 24.0);
        assert_eq!(
            serde_json::to_value(&shown.timeline).unwrap(),
            serde_json::to_value(&project.timeline).unwrap()
        );
    }
}
