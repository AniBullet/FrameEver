use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use frameever_automation::{
    Action, AutomationHost, AutomationRecordingMode, AutomationsStore, Capability,
    CaptureTargetKind, ClipboardSource, Condition, Trigger, TriggerContext, action_name,
    can_delete, existing_recording, notification_text,
};
use frameever_recording::sources::screen_capture::ScreenCaptureTarget;
use gpui::App;

const EDITOR_LOAD_WAIT: Duration = Duration::from_secs(60);
pub(crate) const EDITOR_LOADING: &str = "The editor is still opening this recording";

enum UiRequest {
    CopyImage(PathBuf),
    Reveal(PathBuf),
    Open(PathBuf),
    OpenEditor(PathBuf),
    EditVideoCopy(PathBuf),
    OpenScreenshotEditor(PathBuf),
    DeleteScreenshot(PathBuf),
    DeleteRecording(PathBuf),
    ApplyPreset {
        project: PathBuf,
        config: serde_json::Value,
    },
    #[cfg(windows)]
    BackgroundSaveEnded,
}

struct UiMessage {
    request: UiRequest,
    reply: flume::Sender<Result<(), String>>,
}

enum UiOutcome {
    Done(Result<(), String>),
    Pending(gpui::Task<Result<(), String>>),
}

struct Runtime {
    handle: tokio::runtime::Handle,
    ui: flume::Sender<UiMessage>,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub fn init(cx: &mut App) {
    let (ui, requests) = flume::unbounded::<UiMessage>();
    let runtime = Runtime {
        handle: gpui_tokio::Tokio::handle(cx),
        ui,
    };
    if RUNTIME.set(runtime).is_err() {
        return;
    }
    cx.spawn(async move |cx| {
        while let Ok(message) = requests.recv_async().await {
            let outcome = cx.update(|cx| handle_ui_request(message.request, cx));
            let result = match outcome {
                UiOutcome::Done(result) => result,
                UiOutcome::Pending(task) => task.await,
            };
            if message.reply.send(result).is_err() {
                tracing::debug!("an automation action stopped waiting for its answer");
            }
        }
    })
    .detach();
}

fn handle_ui_request(request: UiRequest, cx: &mut App) -> UiOutcome {
    match request {
        UiRequest::CopyImage(path) => {
            UiOutcome::Pending(crate::platform::read_image_into_clipboard(path, cx))
        }
        UiRequest::Reveal(path) => {
            crate::library::reveal_path(&path, cx);
            UiOutcome::Done(Ok(()))
        }
        UiRequest::Open(path) => {
            crate::library::open_with_system(&path, cx);
            UiOutcome::Done(Ok(()))
        }
        UiRequest::OpenEditor(path) => {
            crate::app_windows::open_editor(path, cx);
            UiOutcome::Done(Ok(()))
        }
        UiRequest::EditVideoCopy(path) => {
            let name = crate::library::instant_file::name(&path);
            crate::import::edit_video_copy(path, name, cx);
            UiOutcome::Done(Ok(()))
        }
        UiRequest::OpenScreenshotEditor(path) => {
            crate::app_windows::open_screenshot_editor(path, cx);
            UiOutcome::Done(Ok(()))
        }
        UiRequest::DeleteScreenshot(bundle) => UiOutcome::Done(
            crate::app_windows::delete_screenshot_for_automation(&bundle, cx),
        ),
        UiRequest::DeleteRecording(project) => UiOutcome::Pending(
            crate::app_windows::delete_recording_for_automation(&project, cx),
        ),
        UiRequest::ApplyPreset { project, config } => UiOutcome::Done(
            crate::app_windows::apply_preset_for_automation(&project, &config, cx),
        ),
        #[cfg(windows)]
        UiRequest::BackgroundSaveEnded => {
            crate::app_windows::refresh_after_background_save(cx);
            UiOutcome::Done(Ok(()))
        }
    }
}

#[cfg(windows)]
pub(crate) async fn background_save_ended() {
    if let Err(error) = ui(UiRequest::BackgroundSaveEnded).await {
        tracing::warn!("Could not refresh the library: {error}");
    }
}

async fn ui(request: UiRequest) -> Result<(), String> {
    let runtime = RUNTIME
        .get()
        .ok_or_else(|| "FrameEver is not ready to run this action".to_string())?;
    let (reply, response) = flume::bounded(1);
    runtime
        .ui
        .send(UiMessage { request, reply })
        .map_err(|_| "FrameEver is closing".to_string())?;
    response
        .recv_async()
        .await
        .map_err(|_| "FrameEver is closing".to_string())?
}

#[cfg(not(test))]
fn load_store() -> Option<AutomationsStore> {
    parse_store(crate::store::automations_value()?)
}

fn parse_store(value: serde_json::Value) -> Option<AutomationsStore> {
    match serde_json::from_value(value) {
        Ok(store) => Some(store),
        Err(error) => {
            tracing::error!("deserializing the automations store: {error}");
            None
        }
    }
}

#[cfg(test)]
fn load_store() -> Option<AutomationsStore> {
    None
}

fn store_for(trigger: Trigger) -> Option<AutomationsStore> {
    load_store().filter(|store| has_enabled_rule(store, trigger))
}

fn has_enabled_rule(store: &AutomationsStore, trigger: Trigger) -> bool {
    store
        .rules
        .iter()
        .any(|rule| rule.enabled && rule.trigger == trigger)
}

struct RunningEvents {
    events: Mutex<HashSet<(Trigger, String)>>,
}

impl RunningEvents {
    fn new() -> Self {
        Self {
            events: Mutex::new(HashSet::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<(Trigger, String)>> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn claim(&'static self, trigger: Trigger, key: String) -> Option<RunningEvent> {
        let claimed = self.lock().insert((trigger, key.clone()));
        claimed.then(|| RunningEvent {
            events: self,
            trigger,
            key,
        })
    }
}

struct RunningEvent {
    events: &'static RunningEvents,
    trigger: Trigger,
    key: String,
}

impl Drop for RunningEvent {
    fn drop(&mut self) {
        self.events
            .lock()
            .remove(&(self.trigger, std::mem::take(&mut self.key)));
    }
}

fn running_events() -> &'static RunningEvents {
    static RUNNING: OnceLock<RunningEvents> = OnceLock::new();
    RUNNING.get_or_init(RunningEvents::new)
}

fn event_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn spawn_run(
    trigger: Trigger,
    key: String,
    build: impl FnOnce(&AutomationsStore) -> TriggerContext + Send + 'static,
) -> Option<tokio::task::JoinHandle<()>> {
    let store = store_for(trigger)?;
    let Some(running) = running_events().claim(trigger, key) else {
        tracing::warn!(?trigger, "automations are already running for this event");
        return None;
    };
    let Some(runtime) = RUNTIME.get() else {
        tracing::warn!(?trigger, "automations are not ready; skipping");
        return None;
    };
    Some(runtime.handle.spawn(async move {
        let _running = running;
        let store = Arc::new(store);
        let context_store = store.clone();
        let ctx = match tokio::task::spawn_blocking(move || build(&context_store)).await {
            Ok(ctx) => ctx,
            Err(error) => {
                tracing::error!(?trigger, %error, "building the automation context failed");
                return;
            }
        };
        run_trigger(&store, trigger, ctx).await;
    }))
}

async fn run_trigger(store: &AutomationsStore, trigger: Trigger, ctx: TriggerContext) {
    let host = GpuiAutomationHost::for_trigger(trigger);
    let results = frameever_automation::run(&host, store, &trigger, &ctx).await;
    for result in &results {
        for action in &result.action_results {
            match &action.error {
                Some(error) => tracing::warn!(
                    rule_id = %result.rule_id,
                    action = action_name(&action.action),
                    %error,
                    "automation action did not complete"
                ),
                None => tracing::info!(
                    rule_id = %result.rule_id,
                    action = action_name(&action.action),
                    "automation action completed"
                ),
            }
        }
    }
}

pub fn recording_started(project_dir: &Path) {
    spawn_run(Trigger::RecordingStarted, event_key(project_dir), |_| {
        TriggerContext::new()
    });
}

pub fn studio_recording_finished(project_dir: PathBuf, elapsed: Duration) {
    spawn_run(
        Trigger::StudioRecordingFinished,
        event_key(&project_dir),
        move |_| studio_context(&project_dir, elapsed),
    );
}

fn studio_context(project_dir: &Path, elapsed: Duration) -> TriggerContext {
    let ctx = TriggerContext::for_recording(project_dir, AutomationRecordingMode::Studio);
    if elapsed.is_zero() {
        ctx
    } else {
        ctx.with_duration(elapsed.as_secs_f64())
    }
}

fn instant_context(project_dir: &Path) -> TriggerContext {
    TriggerContext::for_recording(project_dir, AutomationRecordingMode::Instant)
}

pub fn instant_behaviour(
    project_dir: &Path,
    default: crate::store::PostInstantBehaviour,
) -> crate::store::PostInstantBehaviour {
    match store_for(Trigger::InstantRecordingFinished) {
        Some(store) => instant_behaviour_for(&store, project_dir, default),
        None => default,
    }
}

fn instant_behaviour_for(
    store: &AutomationsStore,
    project_dir: &Path,
    default: crate::store::PostInstantBehaviour,
) -> crate::store::PostInstantBehaviour {
    let matched = frameever_automation::evaluate(
        store,
        &Trigger::InstantRecordingFinished,
        &instant_context(project_dir),
    );
    if matched.iter().any(|(_, actions)| can_delete(actions)) {
        crate::store::PostInstantBehaviour::DoNothing
    } else {
        default
    }
}

pub fn instant_recording_finished(project_dir: PathBuf, hold: Option<InstantRulesHold>) {
    let hold = hold.map(|hold| hold.also_holding(&project_dir));
    let run = spawn_run(
        Trigger::InstantRecordingFinished,
        event_key(&project_dir),
        move |_| instant_context(&project_dir),
    );
    if let (Some(run), Some(runtime)) = (run, RUNTIME.get()) {
        runtime.handle.spawn(async move {
            let _hold = hold;
            if let Err(error) = run.await {
                tracing::warn!(%error, "the Instant recording's automations did not finish");
            }
        });
    }
}

struct InstantRuleHolds {
    held: Mutex<HashMap<String, usize>>,
    released: tokio::sync::Notify,
}

impl InstantRuleHolds {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn is_held(&self, key: &str) -> bool {
        self.lock().contains_key(key)
    }
}

fn instant_rule_holds() -> &'static InstantRuleHolds {
    static HOLDS: OnceLock<InstantRuleHolds> = OnceLock::new();
    HOLDS.get_or_init(|| InstantRuleHolds {
        held: Mutex::new(HashMap::new()),
        released: tokio::sync::Notify::new(),
    })
}

pub struct InstantRulesHold {
    keys: Vec<String>,
}

fn hold_key(project_dir: &Path) -> String {
    let folder = match (project_dir.parent(), project_dir.file_name()) {
        (Some(parent), Some(name)) => parent
            .canonicalize()
            .map(|parent| parent.join(name))
            .unwrap_or_else(|_| project_dir.to_path_buf()),
        _ => project_dir.to_path_buf(),
    };
    event_key(&folder)
}

impl InstantRulesHold {
    fn take(project_dir: &Path) -> Self {
        let key = hold_key(project_dir);
        *instant_rule_holds().lock().entry(key.clone()).or_default() += 1;
        Self { keys: vec![key] }
    }

    fn also_holding(mut self, published: &Path) -> Self {
        let key = hold_key(published);
        if !self.keys.contains(&key) {
            *instant_rule_holds().lock().entry(key.clone()).or_default() += 1;
            self.keys.push(key);
        }
        self
    }
}

impl Drop for InstantRulesHold {
    fn drop(&mut self) {
        let holds = instant_rule_holds();
        {
            let mut held = holds.lock();
            for key in &self.keys {
                if let Some(count) = held.get_mut(key) {
                    *count -= 1;
                    if *count == 0 {
                        held.remove(key);
                    }
                }
            }
        }
        holds.released.notify_waiters();
    }
}

pub fn hold_instant_rules(project_dir: &Path) -> Option<InstantRulesHold> {
    store_for(Trigger::InstantRecordingFinished)?;
    Some(InstantRulesHold::take(project_dir))
}

pub async fn instant_rules_finished(project_dir: &Path) {
    let key = hold_key(project_dir);
    let holds = instant_rule_holds();
    loop {
        let mut released = std::pin::pin!(holds.released.notified());
        released.as_mut().enable();
        if !holds.is_held(&key) {
            return;
        }
        released.await;
    }
}

pub fn video_imported(project_dir: PathBuf) {
    spawn_run(Trigger::VideoImported, event_key(&project_dir), move |_| {
        TriggerContext::new().with_project_path(project_dir)
    });
}

pub fn recording_deleted(project_dir: PathBuf) {
    spawn_run(
        Trigger::RecordingDeleted,
        event_key(&project_dir),
        move |_| TriggerContext::new().with_project_path(project_dir),
    );
}

#[derive(Debug, Clone)]
pub struct ScreenshotTarget {
    kind: Option<CaptureTargetKind>,
    title: Option<String>,
}

fn capture_target_kind(target: &ScreenCaptureTarget) -> Option<CaptureTargetKind> {
    match target {
        ScreenCaptureTarget::Window { .. } => Some(CaptureTargetKind::Window),
        ScreenCaptureTarget::Display { .. } => Some(CaptureTargetKind::Display),
        ScreenCaptureTarget::Area { .. } => Some(CaptureTargetKind::Area),
        ScreenCaptureTarget::CameraOnly | ScreenCaptureTarget::AudioOnly => None,
    }
}

pub fn screenshot_target(target: &ScreenCaptureTarget) -> Option<ScreenshotTarget> {
    store_for(Trigger::ScreenshotTaken)?;
    Some(ScreenshotTarget {
        kind: capture_target_kind(target),
        title: target.title(),
    })
}

fn screenshot_context(image_path: PathBuf, target: &ScreenshotTarget) -> TriggerContext {
    let mut ctx = TriggerContext::new();
    if let Some(project) = image_path.parent() {
        ctx = ctx.with_project_path(project.to_path_buf());
    }
    ctx = ctx.with_image_path(image_path);
    if let Some(kind) = target.kind {
        ctx = ctx.with_capture_target(kind);
    }
    if let Some(title) = target.title.clone() {
        ctx = ctx.with_window_title(title);
    }
    ctx
}

#[derive(Default)]
pub struct ScreenshotRules {
    pub editor_choice: Option<bool>,
    pub deletes: bool,
}

pub fn screenshot_rules(target: Option<&ScreenshotTarget>, image_path: &Path) -> ScreenshotRules {
    let none = ScreenshotRules {
        editor_choice: None,
        deletes: false,
    };
    let (Some(target), Some(store)) = (target, store_for(Trigger::ScreenshotTaken)) else {
        return none;
    };
    let ctx = screenshot_context(image_path.to_path_buf(), target);
    ScreenshotRules {
        editor_choice: editor_choice(&store, Trigger::ScreenshotTaken, &ctx),
        deletes: rules_delete(&store, Trigger::ScreenshotTaken, &ctx),
    }
}

fn rules_delete(store: &AutomationsStore, trigger: Trigger, ctx: &TriggerContext) -> bool {
    frameever_automation::evaluate(store, &trigger, ctx)
        .iter()
        .any(|(_, actions)| can_delete(actions))
}

fn editor_choice(store: &AutomationsStore, trigger: Trigger, ctx: &TriggerContext) -> Option<bool> {
    let matched = frameever_automation::evaluate(store, &trigger, ctx);
    let any = |wanted: fn(&[Action]) -> bool| matched.iter().any(|(_, actions)| wanted(actions));
    if any(|actions| {
        actions
            .iter()
            .any(|action| matches!(action, Action::SkipEditor))
            || can_delete(actions)
    }) {
        Some(false)
    } else if any(|actions| {
        actions
            .iter()
            .any(|action| matches!(action, Action::OpenEditor))
    }) {
        Some(true)
    } else {
        None
    }
}

pub fn screenshot_taken(image_path: PathBuf, target: ScreenshotTarget) {
    spawn_run(
        Trigger::ScreenshotTaken,
        event_key(&image_path),
        move |_| screenshot_context(image_path, &target),
    );
}

pub fn studio_editor_behaviour(
    project_dir: &Path,
    elapsed: Duration,
    default: crate::store::PostStudioBehaviour,
) -> crate::store::PostStudioBehaviour {
    match store_for(Trigger::StudioRecordingFinished) {
        Some(store) => studio_editor_behaviour_for(&store, project_dir, elapsed, default),
        None => default,
    }
}

fn studio_editor_behaviour_for(
    store: &AutomationsStore,
    project_dir: &Path,
    elapsed: Duration,
    default: crate::store::PostStudioBehaviour,
) -> crate::store::PostStudioBehaviour {
    let ctx = studio_context(project_dir, elapsed);
    match editor_choice(store, Trigger::StudioRecordingFinished, &ctx) {
        Some(false) => crate::store::PostStudioBehaviour::DoNothing,
        Some(true) => crate::store::PostStudioBehaviour::OpenEditor,
        None => default,
    }
}

#[derive(Default)]
struct GpuiAutomationHost {
    trigger: Option<Trigger>,
}

impl GpuiAutomationHost {
    fn for_trigger(trigger: Trigger) -> Self {
        Self {
            trigger: Some(trigger),
        }
    }

    fn editor_already_decided(&self) -> bool {
        matches!(
            self.trigger,
            Some(Trigger::StudioRecordingFinished | Trigger::ScreenshotTaken)
        )
    }
}

impl AutomationHost for GpuiAutomationHost {
    fn capabilities(&self) -> &[Capability] {
        &[
            Capability::CopyToClipboard,
            Capability::SaveToLocation,
            Capability::Export,
            Capability::RevealInFileManager,
            Capability::OpenFile,
            Capability::RunCommand,
            Capability::Notify,
            Capability::OpenEditor,
            Capability::ApplyPreset,
            Capability::DeleteLocalFiles,
        ]
    }

    fn exports_dir(&self) -> PathBuf {
        crate::library::storage().exports_dir()
    }

    async fn copy_to_clipboard(
        &self,
        ctx: &TriggerContext,
        source: &ClipboardSource,
    ) -> Result<(), String> {
        ui(UiRequest::CopyImage(clipboard_image(ctx, *source)?)).await
    }

    async fn reveal_in_file_manager(&self, ctx: &TriggerContext) -> Result<(), String> {
        let path = ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .or(ctx.project_path.as_ref())
            .ok_or("No path available to reveal")?;
        ui(UiRequest::Reveal(path.clone())).await
    }

    async fn open_file(&self, ctx: &TriggerContext) -> Result<(), String> {
        let path = ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .ok_or("No file path available to open")?;
        ui(UiRequest::Open(path.clone())).await
    }

    async fn run_command(
        &self,
        ctx: &TriggerContext,
        program: &str,
        args: &[String],
        cwd: Option<&str>,
        env: &HashMap<String, String>,
        use_shell: bool,
    ) -> Result<(), String> {
        tracing::info!(program, "automation: running command");
        frameever_automation::run_command(ctx, program, args, cwd, env, use_shell).await
    }

    async fn recognize_text_to_clipboard(&self, _ctx: &TriggerContext) -> Result<(), String> {
        Err("Recognizing text is not available in FrameEver yet".to_string())
    }

    async fn notify(
        &self,
        ctx: &TriggerContext,
        title_template: &str,
        body_template: &str,
    ) -> Result<(), String> {
        if !crate::notifications::enabled() {
            tracing::info!("automation: notifications are turned off in settings");
            return Ok(());
        }
        let (title, body) = notification_text(ctx, title_template, body_template);
        tokio::task::spawn_blocking(move || crate::notifications::show(&title, &body))
            .await
            .map_err(|error| format!("Failed to send notification: {error}"))?
    }

    async fn open_editor(&self, ctx: &TriggerContext) -> Result<(), String> {
        if self.editor_already_decided() {
            return Ok(());
        }
        ui(editor_request(ctx)?).await
    }

    async fn apply_preset(&self, ctx: &TriggerContext, name: &str) -> Result<(), String> {
        let project_path = existing_recording(ctx, "No project path for preset")?;
        let config = preset_config(name)?;
        if crate::library::instant_file::is_loose(project_path) {
            tracing::info!(
                preset = name,
                "automation: a plain video file has no project to apply a preset to"
            );
            return Ok(());
        }
        tracing::info!(preset = name, project = %project_path.display(), "automation: applying preset");
        let deadline = std::time::Instant::now() + EDITOR_LOAD_WAIT;
        loop {
            let request = UiRequest::ApplyPreset {
                project: project_path.clone(),
                config: config.clone(),
            };
            match ui(request).await {
                Err(error) if error == EDITOR_LOADING && std::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                result => return result,
            }
        }
    }

    async fn delete_local_files(&self, ctx: &TriggerContext) -> Result<(), String> {
        let project = ctx
            .project_path
            .clone()
            .ok_or("No project path for deletion")?;
        if ctx.image_path.is_some() {
            tracing::info!(path = %project.display(), "automation: deleting screenshot");
            return ui(UiRequest::DeleteScreenshot(project)).await;
        }
        tracing::info!(path = %project.display(), "automation: deleting local recording");
        ui(UiRequest::DeleteRecording(project)).await
    }
}

fn editor_request(ctx: &TriggerContext) -> Result<UiRequest, String> {
    if let Some(image_path) = ctx.image_path.as_ref() {
        return Ok(UiRequest::OpenScreenshotEditor(image_path.clone()));
    }
    let path = existing_recording(ctx, "No project path for editor")?;
    if crate::library::instant_file::is_loose(path) {
        return Ok(UiRequest::EditVideoCopy(path.clone()));
    }
    Ok(UiRequest::OpenEditor(path.clone()))
}

fn preset_config(name: &str) -> Result<serde_json::Value, String> {
    crate::presets::PresetsStore::load()
        .presets
        .into_iter()
        .find(|preset| preset.name == name)
        .map(|preset| preset.config)
        .ok_or_else(|| format!("Preset '{name}' not found"))
}

fn clipboard_image(ctx: &TriggerContext, source: ClipboardSource) -> Result<PathBuf, String> {
    match source {
        ClipboardSource::Raw => ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .cloned()
            .ok_or_else(|| "No image or output path available for clipboard copy".to_string()),
        ClipboardSource::Rendered => {
            if let Some(path) = ctx.output_path.clone() {
                return Ok(path);
            }
            if ctx.image_path.is_some() && ctx.project_path.is_some() {
                return Err(
                    "Copying the edited screenshot is not available in FrameEver yet; choose the original capture"
                        .to_string(),
                );
            }
            ctx.image_path
                .clone()
                .ok_or_else(|| "No rendered output available for clipboard copy".to_string())
        }
    }
}

#[cfg(test)]
mod tests;
