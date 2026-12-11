use std::collections::HashMap;
use std::path::{Path, PathBuf};

use frameever_automation::{
    AutomationExportCompression, AutomationHost, AutomationRecordingMode, AutomationsStore,
    Capability, ClipboardSource, ExportDestination, ExportFormat, ExportProfile, Trigger,
    TriggerContext,
};
use frameever_recording::screen_capture::ScreenCaptureTarget;
use serde_json::Value;

const DESKTOP_BUNDLE_IDS: [&str; 1] = [frameever_utils::brand::APP_ID];

fn load_desktop_store_value() -> Option<Value> {
    let data_dir = dirs::data_dir()?;
    DESKTOP_BUNDLE_IDS.into_iter().find_map(|id| {
        let bytes = std::fs::read(data_dir.join(id).join("store")).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    })
}

pub fn load_store() -> Option<AutomationsStore> {
    frameever_automation::load_store_from_json(&load_desktop_store_value()?)
}

pub fn rule_counts() -> (usize, usize) {
    let store = load_store().unwrap_or_default();
    let enabled = store.rules.iter().filter(|r| r.enabled).count();
    (store.rules.len(), enabled)
}

fn capture_target_kind(
    target: &ScreenCaptureTarget,
) -> Option<frameever_automation::CaptureTargetKind> {
    match target {
        ScreenCaptureTarget::Window { .. } => Some(frameever_automation::CaptureTargetKind::Window),
        ScreenCaptureTarget::Display { .. } => {
            Some(frameever_automation::CaptureTargetKind::Display)
        }
        ScreenCaptureTarget::Area { .. } => Some(frameever_automation::CaptureTargetKind::Area),
        ScreenCaptureTarget::CameraOnly | ScreenCaptureTarget::AudioOnly => None,
    }
}

struct CliAutomationHost;

impl AutomationHost for CliAutomationHost {
    fn capabilities(&self) -> &[Capability] {
        &[
            Capability::SaveToLocation,
            Capability::Export,
            Capability::RevealInFileManager,
            Capability::OpenFile,
            Capability::RunCommand,
            Capability::ApplyPreset,
            Capability::DeleteLocalFiles,
        ]
    }

    async fn copy_to_clipboard(
        &self,
        _ctx: &TriggerContext,
        _source: &ClipboardSource,
    ) -> Result<(), String> {
        Err("Clipboard is not available from the CLI".to_string())
    }

    async fn save_to_location(
        &self,
        ctx: &TriggerContext,
        dir: &str,
        filename_template: Option<&str>,
    ) -> Result<(), String> {
        let src = ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .ok_or("No file path available for save")?;

        let filename = match filename_template {
            Some(tmpl) => frameever_automation::apply_filename_template(tmpl, ctx),
            None => src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "capture".to_string()),
        };

        let dst = PathBuf::from(dir).join(filename);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create dir: {e}"))?;
        }
        if dst.exists()
            && crate::file_identity::is_same_file(src, &dst)
                .map_err(|e| format!("Failed to compare source and destination: {e}"))?
        {
            return Ok(());
        }
        std::fs::copy(src, &dst).map_err(|e| format!("Failed to copy file: {e}"))?;
        tracing::info!(dst = %dst.display(), "automation: saved file");
        Ok(())
    }

    async fn export(
        &self,
        ctx: &TriggerContext,
        profile: &ExportProfile,
        destination: &ExportDestination,
    ) -> Result<(), String> {
        let project_path = ctx
            .project_path
            .as_ref()
            .ok_or("No project path available for export")?;
        frameever_export::validate_output_path(project_path)?;
        if is_video_file(project_path) {
            return export_video_file(project_path, profile, destination);
        }

        let output_path = match destination {
            ExportDestination::ProjectFolder => None,
            ExportDestination::CustomPath { dir } => {
                frameever_export::validate_output_path(std::path::Path::new(dir))?;
                let ext = match profile.format {
                    ExportFormat::Mp4 => "mp4",
                    ExportFormat::Gif => "gif",
                    ExportFormat::Mov => "mov",
                };
                let name = project_path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "export".to_string());
                Some(PathBuf::from(dir).join(format!("{name}.{ext}")))
            }
        };

        let mut builder = frameever_export::ExporterBase::builder(project_path.clone());
        if let Some(ref out) = output_path {
            builder = builder.with_output_path(out.clone());
        }
        let base = builder.build().await.map_err(|e| format!("{e}"))?;

        let result = match profile.format {
            ExportFormat::Mp4 => {
                frameever_export::mp4::Mp4ExportSettings {
                    codec: Default::default(),
                    fps: profile.fps,
                    resolution_base: profile.resolution_base,
                    compression: map_compression(profile.compression),
                    custom_bpp: None,
                    force_ffmpeg_decoder: false,
                    optimize_filesize: false,
                }
                .export(base, |_| true)
                .await
            }
            ExportFormat::Gif => {
                frameever_export::gif::GifExportSettings {
                    fps: profile.fps,
                    resolution_base: profile.resolution_base,
                    quality: None,
                }
                .export(base, |_| true)
                .await
            }
            ExportFormat::Mov => {
                frameever_export::mov::MovExportSettings {
                    fps: profile.fps,
                    resolution_base: profile.resolution_base,
                    cursor_only: false,
                }
                .export(base, |_| true)
                .await
            }
        }
        .map_err(|e| format!("Export failed: {e}"))?;

        tracing::info!(output = %result.display(), "automation: export complete");
        Ok(())
    }

    async fn reveal_in_file_manager(&self, ctx: &TriggerContext) -> Result<(), String> {
        let path = ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .or(ctx.project_path.as_ref())
            .ok_or("No path available to reveal")?;
        reveal_path(path)
    }

    async fn open_file(&self, ctx: &TriggerContext) -> Result<(), String> {
        let path = ctx
            .image_path
            .as_ref()
            .or(ctx.output_path.as_ref())
            .ok_or("No file path available to open")?;
        open_path_or_url(&path.to_string_lossy())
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
        frameever_automation::run_command(ctx, program, args, cwd, env, use_shell).await
    }

    async fn recognize_text_to_clipboard(&self, _ctx: &TriggerContext) -> Result<(), String> {
        Err("OCR is not available from the CLI".to_string())
    }

    async fn notify(
        &self,
        _ctx: &TriggerContext,
        _title_template: &str,
        _body_template: &str,
    ) -> Result<(), String> {
        Err("Notifications are not available from the CLI".to_string())
    }

    async fn open_editor(&self, _ctx: &TriggerContext) -> Result<(), String> {
        Err("Opening the editor is not available from the CLI".to_string())
    }

    async fn apply_preset(&self, ctx: &TriggerContext, name: &str) -> Result<(), String> {
        let project_path = ctx
            .project_path
            .as_ref()
            .ok_or("No project path for preset")?;

        let store = load_desktop_store_value().ok_or("FrameEver store not found")?;
        let presets = store
            .get("presets")
            .and_then(|p| p.get("presets"))
            .and_then(Value::as_array)
            .ok_or("No presets found in FrameEver store")?;

        let preset = presets
            .iter()
            .find(|p| p.get("name").and_then(Value::as_str) == Some(name))
            .ok_or_else(|| format!("Preset '{name}' not found"))?;

        let config_value = preset.get("config").ok_or("Preset has no config")?;
        let config: frameever_project::ProjectConfiguration =
            serde_json::from_value(config_value.clone())
                .map_err(|e| format!("Failed to parse preset config: {e}"))?;
        if is_video_file(project_path) {
            return Ok(());
        }

        apply_project_preset(project_path, config)
    }

    async fn delete_local_files(&self, ctx: &TriggerContext) -> Result<(), String> {
        let path = ctx
            .project_path
            .as_ref()
            .ok_or("No project path for deletion")?;
        if is_video_file(path) {
            return delete_video_file(path);
        }
        std::fs::remove_dir_all(path).map_err(|e| format!("Failed to delete: {e}"))
    }
}

fn is_video_file(path: &Path) -> bool {
    frameever_utils::instant_file::has_video_extension(path)
}

fn export_video_file(
    video: &Path,
    profile: &ExportProfile,
    destination: &ExportDestination,
) -> Result<(), String> {
    if !video.is_file() {
        return Err("The recording no longer exists".to_string());
    }
    if !matches!(profile.format, ExportFormat::Mp4) {
        return Err("A plain video file can only be exported as MP4".to_string());
    }
    let ExportDestination::CustomPath { dir } = destination else {
        return Ok(());
    };
    frameever_export::validate_output_path(Path::new(dir))?;
    let folder = PathBuf::from(dir);
    std::fs::create_dir_all(&folder).map_err(|e| format!("Failed to create dir: {e}"))?;
    let wanted = video
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "export.mp4".to_string());
    let unused = frameever_utils::ensure_unique_filename(&wanted, &folder)
        .map_err(|e| format!("Failed to choose a file name: {e}"))?;
    let target = folder.join(unused);
    std::fs::copy(video, &target).map_err(|e| format!("Failed to copy file: {e}"))?;
    tracing::info!(output = %target.display(), "automation: export complete");
    Ok(())
}

fn delete_video_file(video: &Path) -> Result<(), String> {
    let compressed = frameever_utils::instant_file::compressed_sibling(video);
    std::fs::remove_file(video).map_err(|e| format!("Failed to delete: {e}"))?;
    if compressed.is_file() {
        std::fs::remove_file(&compressed).map_err(|e| format!("Failed to delete: {e}"))?;
    }
    Ok(())
}

fn map_compression(
    compression: Option<AutomationExportCompression>,
) -> frameever_export::mp4::ExportCompression {
    match compression {
        Some(AutomationExportCompression::Maximum) => {
            frameever_export::mp4::ExportCompression::Maximum
        }
        Some(AutomationExportCompression::Social) => {
            frameever_export::mp4::ExportCompression::Social
        }
        Some(AutomationExportCompression::Web) | None => {
            frameever_export::mp4::ExportCompression::Web
        }
        Some(AutomationExportCompression::Potato) => {
            frameever_export::mp4::ExportCompression::Potato
        }
    }
}

pub(crate) fn open_path_or_url(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut cmd = std::process::Command::new("explorer");

    cmd.arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open: {e}"))
}

fn reveal_command(path: &Path) -> Result<std::process::Command, String> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("Failed to resolve path: {error}"))?
            .join(path)
    };

    #[cfg(target_os = "macos")]
    let cmd = {
        let mut cmd = std::process::Command::new("open");
        cmd.arg("-R").arg(&path);
        cmd
    };
    #[cfg(target_os = "windows")]
    let cmd = {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg("/select,").arg(&path);
        cmd
    };

    Ok(cmd)
}

fn reveal_path(path: &Path) -> Result<(), String> {
    reveal_command(path)?
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to reveal: {error}"))
}

async fn run_trigger(trigger: Trigger, ctx: TriggerContext) {
    let Some(store) = load_store() else {
        return;
    };
    run_trigger_with_store(&store, trigger, ctx).await;
}

async fn run_trigger_with_store(store: &AutomationsStore, trigger: Trigger, ctx: TriggerContext) {
    if store.rules.is_empty() {
        return;
    }

    let host = CliAutomationHost;
    let results = frameever_automation::run(&host, store, &trigger, &ctx).await;
    for result in &results {
        for action in &result.action_results {
            if let Some(error) = &action.error {
                tracing::warn!(
                    rule_id = %result.rule_id,
                    error = %error,
                    "automation action skipped or failed"
                );
            }
        }
    }
}

pub async fn run_screenshot(path: &Path, target: &ScreenCaptureTarget) {
    if load_store().is_none() {
        return;
    }

    let mut ctx = TriggerContext::new().with_image_path(path.to_path_buf());
    if let Some(kind) = capture_target_kind(target) {
        ctx = ctx.with_capture_target(kind);
    }
    if let Some(title) = target.title() {
        ctx = ctx.with_window_title(title);
    }
    run_trigger(Trigger::ScreenshotTaken, ctx).await;
}

pub async fn run_recording_finished(project_path: &Path, mode: AutomationRecordingMode) {
    let Some(store) = load_store() else {
        return;
    };
    let trigger = match mode {
        AutomationRecordingMode::Studio => Trigger::StudioRecordingFinished,
        AutomationRecordingMode::Instant => Trigger::InstantRecordingFinished,
    };
    let ctx = recording_finished_context(project_path, mode, &store);
    run_trigger_with_store(&store, trigger, ctx).await;
}

fn recording_finished_context(
    project_path: &Path,
    mode: AutomationRecordingMode,
    store: &AutomationsStore,
) -> TriggerContext {
    let mut ctx = TriggerContext::new()
        .with_project_path(project_path.to_path_buf())
        .with_recording_mode(mode);
    if mode == AutomationRecordingMode::Instant && is_video_file(project_path) {
        ctx = ctx.with_output_path(project_path.to_path_buf());
    }

    let needs_duration = mode == AutomationRecordingMode::Studio
        && store.rules.iter().any(|rule| {
            rule.enabled
                && rule.trigger == Trigger::StudioRecordingFinished
                && rule.conditions.iter().any(|condition| {
                    matches!(
                        condition,
                        frameever_automation::Condition::DurationAtLeast { .. }
                            | frameever_automation::Condition::DurationAtMost { .. }
                    )
                })
        });

    if needs_duration
        && let Ok(meta) = frameever_project::RecordingMeta::load_for_project(project_path)
        && let Some(studio) = meta.studio_meta()
        && let Ok(recordings) =
            frameever_rendering::ProjectRecordingsMeta::new(&project_path.to_path_buf(), studio)
    {
        let duration = recordings.duration();
        if duration > 0.0 {
            ctx = ctx.with_duration(duration);
        }
    }
    ctx
}

pub fn list(format: crate::OutputFormat) -> Result<(), String> {
    let store = load_store().unwrap_or_default();

    match format {
        crate::OutputFormat::Json => crate::write_json(&store),
        crate::OutputFormat::Text => {
            if store.rules.is_empty() {
                println!(
                    "No automations configured. Add them in FrameEver under Settings > Automations."
                );
                return Ok(());
            }
            for rule in &store.rules {
                let status = if rule.enabled { "enabled" } else { "disabled" };
                println!("{} [{}]", rule.name, status);
                println!("  trigger: {:?}", rule.trigger);
                if !rule.conditions.is_empty() {
                    println!("  conditions ({:?}):", rule.match_mode);
                    for condition in &rule.conditions {
                        println!("    - {condition:?}");
                    }
                }
                println!("  actions:");
                for action in &rule.actions {
                    match action.required_capability() {
                        Some(cap) => println!("    - {cap:?}"),
                        None => println!("    - SkipEditor"),
                    }
                }
            }
            Ok(())
        }
    }
}

fn apply_project_preset(
    project_path: &Path,
    preset: frameever_project::ProjectConfiguration,
) -> Result<(), String> {
    let current = match frameever_project::ProjectConfiguration::load(project_path) {
        Ok(current) => current,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(format!("Failed to load project config: {error}")),
    };
    current
        .with_preset(preset)
        .write(project_path)
        .map_err(|error| format!("Failed to write project config: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_keeps_the_caption_source_of_the_project() {
        let project = tempfile::tempdir().unwrap();
        let current: frameever_project::ProjectConfiguration =
            serde_json::from_value(serde_json::json!({
                "timeline": {
                    "segments": [{ "start": 0.0, "end": 10.0, "timescale": 1.0 }],
                    "zoomSegments": [],
                    "captionSegments": [{ "id": "spoken", "start": 2.0, "end": 3.0, "text": "Current recording" }]
                },
                "captions": {
                    "segments": [{ "id": "spoken", "start": 2.0, "end": 3.0, "text": "Current recording" }],
                    "settings": { "enabled": true, "size": 24 }
                }
            }))
            .unwrap();
        current.write(project.path()).unwrap();
        let preset: frameever_project::ProjectConfiguration =
            serde_json::from_value(serde_json::json!({
                "captions": { "segments": [], "settings": { "enabled": true, "size": 40 } }
            }))
            .unwrap();

        apply_project_preset(project.path(), preset).unwrap();

        let saved = frameever_project::ProjectConfiguration::load(project.path()).unwrap();
        let captions = saved.captions.unwrap();
        assert_eq!(captions.segments[0].text, "Current recording");
        assert_eq!(captions.settings.size, 40);
    }

    #[tokio::test]
    async fn studio_recording_duration_conditions_use_recorded_media() {
        use frameever_automation::{Action, AutomationRule, Condition, MatchMode};

        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join("display.mp4"),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/video-decode/tests/fixtures/h264-no-reordering.mp4"
            )),
        )
        .unwrap();
        std::fs::write(
            temp.path().join("recording-meta.json"),
            serde_json::to_vec(&serde_json::json!({
                "pretty_name": "duration test",
                "segments": [{"display": {"path": "display.mp4", "fps": 30}}]
            }))
            .unwrap(),
        )
        .unwrap();
        let rule = |id: &str, condition| AutomationRule {
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            trigger: Trigger::StudioRecordingFinished,
            match_mode: MatchMode::All,
            conditions: vec![condition],
            actions: vec![Action::SkipEditor],
        };
        let store = AutomationsStore {
            version: 1,
            rules: vec![
                rule("long-enough", Condition::DurationAtLeast { secs: 2.0 }),
                rule("short-enough", Condition::DurationAtMost { secs: 4.0 }),
                rule("too-long", Condition::DurationAtLeast { secs: 4.0 }),
                rule("too-short", Condition::DurationAtMost { secs: 2.0 }),
            ],
        };

        let ctx = recording_finished_context(temp.path(), AutomationRecordingMode::Studio, &store);
        let matched =
            frameever_automation::evaluate(&store, &Trigger::StudioRecordingFinished, &ctx);
        let ids = matched
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["long-enough", "short-enough"]);

        let mut disabled = store.clone();
        for rule in &mut disabled.rules {
            rule.enabled = false;
        }
        let ctx =
            recording_finished_context(temp.path(), AutomationRecordingMode::Studio, &disabled);
        assert!(ctx.duration_secs.is_none());
        let ctx = recording_finished_context(temp.path(), AutomationRecordingMode::Instant, &store);
        assert!(ctx.duration_secs.is_none());
        std::fs::remove_file(temp.path().join("display.mp4")).unwrap();
        let ctx = recording_finished_context(temp.path(), AutomationRecordingMode::Studio, &store);
        assert!(ctx.duration_secs.is_none());
    }

    #[test]
    fn reveal_selects_the_file_in_the_file_manager() {
        let file = Path::new("relative folder").join("capture.png");
        let absolute = std::env::current_dir().unwrap().join(&file);
        let cmd = reveal_command(&file).unwrap();
        let args: Vec<_> = cmd.get_args().collect();

        #[cfg(target_os = "macos")]
        {
            assert_eq!(cmd.get_program(), "open");
            assert_eq!(args, [std::ffi::OsStr::new("-R"), absolute.as_os_str()]);
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(cmd.get_program(), "explorer");
            assert_eq!(
                args,
                [std::ffi::OsStr::new("/select,"), absolute.as_os_str()]
            );
        }
    }

    #[tokio::test]
    async fn save_to_location_keeps_a_screenshot_already_at_the_destination() {
        for filename_template in [None, Some("capture.png"), Some("capture-link.png")] {
            let temp = tempfile::tempdir().unwrap();
            let source = temp.path().join("capture.png");
            let contents = b"owned screenshot must survive";
            std::fs::write(&source, contents).unwrap();
            std::fs::hard_link(&source, temp.path().join("capture-link.png")).unwrap();
            let ctx = TriggerContext::new().with_image_path(source.clone());

            CliAutomationHost
                .save_to_location(&ctx, temp.path().to_str().unwrap(), filename_template)
                .await
                .unwrap();

            assert_eq!(std::fs::read(&source).unwrap(), contents);
            assert_eq!(
                std::fs::read(temp.path().join("capture-link.png")).unwrap(),
                contents
            );
        }
    }

    #[tokio::test]
    async fn save_to_location_copies_and_replaces_a_distinct_destination() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("capture.png");
        let destination = temp.path().join("saved");
        let ctx = TriggerContext::new()
            .with_image_path(source.clone())
            .with_window_title("Capture".to_string());

        for contents in [b"original screenshot", b"updated screenshot!"] {
            std::fs::write(&source, contents).unwrap();
            CliAutomationHost
                .save_to_location(&ctx, destination.to_str().unwrap(), Some("{window}.png"))
                .await
                .unwrap();

            assert_eq!(std::fs::read(&source).unwrap(), contents);
            assert_eq!(
                std::fs::read(destination.join("Capture.png")).unwrap(),
                contents
            );
        }
    }

    #[tokio::test]
    async fn legacy_upload_cleanup_retains_media_after_settings_roundtrip() {
        for old_trigger in ["uploadCompleted", "instantRecordingFinished"] {
            let temp = tempfile::tempdir().unwrap();
            let project_path = temp.path().join("owned.ever");
            std::fs::create_dir(&project_path).unwrap();
            let media = project_path.join("retained-media.mp4");
            std::fs::write(&media, b"owned recording must survive").unwrap();
            let mut actions = vec![serde_json::json!({"type":"deleteLocalFiles"})];
            if old_trigger == "instantRecordingFinished" {
                actions.insert(0, serde_json::json!({"type":"upload"}));
            }
            let legacy = serde_json::json!({"automations":{"version":1,"rules":[{
                "id":"owned-cleanup","name":"Upload cleanup","trigger":old_trigger,"actions":actions
            }]}});
            let store = frameever_automation::load_store_from_json(&legacy).unwrap();
            let reloaded: AutomationsStore =
                serde_json::from_value(serde_json::to_value(store).unwrap()).unwrap();
            let ctx = TriggerContext::new().with_project_path(project_path);
            let results = frameever_automation::run(
                &CliAutomationHost,
                &reloaded,
                &Trigger::InstantRecordingFinished,
                &ctx,
            )
            .await;
            assert!(
                results
                    .iter()
                    .all(|result| result.action_results.is_empty())
            );
            assert_eq!(
                std::fs::read(&media).unwrap(),
                b"owned recording must survive"
            );
        }
    }

    fn mp4_profile(format: ExportFormat) -> ExportProfile {
        ExportProfile {
            format,
            fps: 30,
            resolution_base: frameever_project::XY { x: 1920, y: 1080 },
            compression: None,
            preset_name: None,
        }
    }

    #[test]
    fn an_instant_rule_gets_the_published_video_as_its_output_and_a_bundle_gets_none() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        std::fs::write(&video, b"video").unwrap();
        let store = AutomationsStore::default();

        let loose = recording_finished_context(&video, AutomationRecordingMode::Instant, &store);
        let bundle = recording_finished_context(
            &dir.path().join("Old.ever"),
            AutomationRecordingMode::Instant,
            &store,
        );

        assert_eq!(loose.output_path.as_deref(), Some(video.as_path()));
        assert_eq!(bundle.output_path, None);
    }

    #[test]
    fn exporting_a_published_video_copies_it_and_keeps_every_earlier_copy() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        std::fs::write(&video, b"video").unwrap();
        let shared = dir.path().join("shared");
        let destination = ExportDestination::CustomPath {
            dir: shared.to_string_lossy().to_string(),
        };
        let mp4 = mp4_profile(ExportFormat::Mp4);

        export_video_file(&video, &mp4, &destination).unwrap();
        export_video_file(&video, &mp4, &destination).unwrap();
        export_video_file(&video, &mp4, &ExportDestination::ProjectFolder).unwrap();

        let mut copies: Vec<_> = std::fs::read_dir(&shared)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        copies.sort();
        assert_eq!(copies.len(), 2, "{copies:?}");
        assert_eq!(std::fs::read(&video).unwrap(), b"video");
        let error =
            export_video_file(&video, &mp4_profile(ExportFormat::Gif), &destination).unwrap_err();
        assert!(error.contains("MP4"), "{error}");
        std::fs::remove_file(&video).unwrap();
        assert!(export_video_file(&video, &mp4, &destination).is_err());
    }

    #[test]
    fn deleting_a_published_video_removes_it_with_its_compressed_copy() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        let copy = dir.path().join("Quick take_compressed.mp4");
        let other = dir.path().join("Other.mp4");
        for file in [&video, &copy, &other] {
            std::fs::write(file, b"video").unwrap();
        }

        delete_video_file(&video).unwrap();

        assert!(!video.exists() && !copy.exists());
        assert!(other.exists());
    }
}
