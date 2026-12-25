use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use frameever_recording::project_lock::{ProjectLock, ProjectLockError};

use frameever_project::{
    InstantRecordingMeta, RecordingMeta, RecordingMetaInner, StudioRecordingMeta,
    StudioRecordingStatus,
};
use serde::Serialize;

use crate::{OutputFormat, write_json};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInspection {
    pub project_path: PathBuf,
    pub output_path: PathBuf,
    /// camelCase convenience fields so agents never reach into the snake_case `meta` passthrough.
    pub name: String,
    pub recording_type: &'static str,
    duration_secs: Option<f64>,
    clips: Vec<Clip>,
    chapter_marks: Vec<frameever_utils::storage::ChapterMarker>,
    pub meta: RecordingMeta,
    pub config: serde_json::Value,
}

struct Withheld {
    pointer: &'static str,
    fields: &'static [&'static str],
}

const WITHHELD: [Withheld; 3] = [
    Withheld {
        pointer: "/timeline/keyboardSegments",
        fields: &["displayText", "keys"],
    },
    Withheld {
        pointer: "/timeline/captionSegments",
        fields: &["text", "words"],
    },
    Withheld {
        pointer: "/captions/segments",
        fields: &["text", "words"],
    },
];

fn withhold_content(config: &mut serde_json::Value) {
    for Withheld { pointer, fields } in WITHHELD {
        let Some(segments) = config
            .pointer_mut(pointer)
            .and_then(serde_json::Value::as_array_mut)
        else {
            continue;
        };
        for segment in segments.iter_mut().filter_map(|s| s.as_object_mut()) {
            for field in fields {
                segment.remove(*field);
            }
        }
    }
}

fn config_to_show(
    config: &frameever_project::ProjectConfiguration,
) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(config)
        .map_err(|e| format!("Failed to serialize project config: {e}"))?;
    if crate::content_protection::is_on() {
        withhold_content(&mut value);
    }
    Ok(value)
}

fn keep_withheld_content(incoming: &mut serde_json::Value, existing: &serde_json::Value) {
    for Withheld { pointer, fields } in WITHHELD {
        let Some(kept) = existing
            .pointer(pointer)
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        let Some(segments) = incoming
            .pointer_mut(pointer)
            .and_then(serde_json::Value::as_array_mut)
        else {
            continue;
        };
        for (index, segment) in segments.iter_mut().enumerate() {
            let Some(segment) = segment.as_object_mut() else {
                continue;
            };
            if segment.contains_key(fields[0]) {
                continue;
            }
            let Some(id) = segment.get("id").cloned() else {
                continue;
            };
            let same = |kept: &&serde_json::Value| kept.get("id") == Some(&id);
            let Some(kept) = kept
                .get(index)
                .filter(same)
                .or_else(|| kept.iter().find(same))
            else {
                continue;
            };
            for field in fields {
                if let Some(value) = kept.get(field) {
                    segment.insert((*field).to_string(), value.clone());
                }
            }
        }
    }
}

fn default_config() -> Result<frameever_project::ProjectConfiguration, String> {
    serde_json::from_str("{}").map_err(|e| format!("Failed to build default project config: {e}"))
}

fn load_config(
    project_path: &Path,
) -> Result<Option<frameever_project::ProjectConfiguration>, String> {
    match frameever_project::ProjectConfiguration::load(project_path) {
        Ok(config) => Ok(Some(config)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Failed to load project config: {e}")),
    }
}

fn config_with_content(project_path: &Path) -> Option<frameever_project::ProjectConfiguration> {
    RecordingMeta::load_for_project(project_path)
        .map(|meta| meta.project_config())
        .ok()
        .or_else(|| frameever_project::ProjectConfiguration::load(project_path).ok())
}

pub(crate) fn merge_patch(target: &mut serde_json::Value, patch: serde_json::Value) {
    let serde_json::Value::Object(patch) = patch else {
        *target = patch;
        return;
    };
    if !target.is_object() {
        *target = serde_json::json!({});
    }
    let Some(target) = target.as_object_mut() else {
        return;
    };
    for (name, value) in patch {
        if value.is_null() {
            target.remove(&name);
        } else {
            merge_patch(target.entry(name).or_insert(serde_json::Value::Null), value);
        }
    }
}

const INTERRUPTED_CLEANUP: &str = "an unused clip media clean-up of this project was interrupted";

const PROJECT_IN_USE: &str = "the project is in use: FrameEver is cleaning up its clip media, it is still recording, or another frameever command is exporting it. Try again when that finishes";
const PROJECT_WAIT: Duration = Duration::from_secs(30);
const PROJECT_RETRY: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(crate) enum ProjectAccess {
    Read,
    Write,
}

pub(crate) fn open_project(
    project_path: &Path,
    access: ProjectAccess,
) -> Result<Option<ProjectLock>, String> {
    let deadline = Instant::now() + PROJECT_WAIT;
    let lock = loop {
        let attempt = match access {
            ProjectAccess::Read => ProjectLock::acquire_shared(project_path),
            ProjectAccess::Write => ProjectLock::acquire(project_path),
        };
        match attempt {
            Ok(lock) => break Some(lock),
            Err(ProjectLockError::Busy) if Instant::now() < deadline => {
                std::thread::sleep(PROJECT_RETRY)
            }
            Err(ProjectLockError::Busy) => return Err(PROJECT_IN_USE.to_string()),
            Err(ProjectLockError::Io(error)) => {
                tracing::debug!(%error, path = %project_path.display(), "Opening the project without its lock");
                break None;
            }
        }
    };
    refuse_interrupted_cleanup(project_path)?;
    Ok(lock)
}

fn refuse_interrupted_cleanup(project_path: &Path) -> Result<(), String> {
    if frameever_utils::storage::unused_media_cleanup_interrupted(project_path) {
        return Err(format!(
            "{INTERRUPTED_CLEANUP}. Open the project in FrameEver to finish it, then try again"
        ));
    }
    Ok(())
}

fn is_video_file(path: &Path) -> bool {
    frameever_utils::instant_file::has_video_extension(path)
}

pub fn config_get(project_path: PathBuf) -> Result<(), String> {
    if is_video_file(&project_path) {
        return crate::write_json(&config_to_show(&default_config()?)?);
    }
    refuse_interrupted_cleanup(&project_path)?;
    let config = match load_config(&project_path)? {
        Some(config) => config,
        None => default_config()?,
    };
    crate::write_json(&config_to_show(&config)?)
}

pub(crate) fn open_to_edit(project_path: &Path) -> Result<Option<ProjectLock>, String> {
    if is_video_file(project_path) {
        return Err(
            "An Instant recording saved as a video file has no project config to change. Run `frameever recordings import` on it to get a project to edit"
                .to_string(),
        );
    }
    crate::app::refuse_open_in_editor(project_path)?;
    open_project(project_path, ProjectAccess::Write)
}

pub fn config_set(
    project_path: PathBuf,
    settings_json: &str,
    format: OutputFormat,
) -> Result<(), String> {
    let _project = open_to_edit(&project_path)?;
    let incoming = parse_config(settings_json)?;
    write_config(&project_path, incoming, format)
}

pub fn config_patch(
    project_path: PathBuf,
    patch_json: &str,
    format: OutputFormat,
) -> Result<(), String> {
    let _project = open_to_edit(&project_path)?;
    let patch = parse_config(patch_json)?;
    if !patch.is_object() {
        return Err("The patch must be a JSON object".to_string());
    }
    let config = match load_config(&project_path)? {
        Some(config) => config,
        None => default_config()?,
    };
    let mut merged =
        serde_json::to_value(&config).map_err(|e| format!("Failed to read project config: {e}"))?;
    fill_missing_parts(&mut merged, &patch, || {
        RecordingMeta::load_for_project(&project_path)
            .map(|meta| recorded_clips(&project_path, &meta))
            .unwrap_or_default()
    });
    merge_patch(&mut merged, patch);
    write_config(&project_path, merged, format)
}

pub(crate) fn fill_missing_parts(
    config: &mut serde_json::Value,
    patch: &serde_json::Value,
    clips: impl FnOnce() -> Vec<Clip>,
) {
    let missing = |part: &str| {
        patch.get(part).is_some_and(serde_json::Value::is_object)
            && config.get(part).is_none_or(serde_json::Value::is_null)
    };
    let (timeline, captions, keyboard) = (
        missing("timeline"),
        missing("captions"),
        missing("keyboard"),
    );
    if timeline {
        config["timeline"] = uncut_timeline(&clips());
    }
    if captions {
        config["captions"] = serde_json::json!(frameever_project::CaptionsData::default());
    }
    if keyboard {
        config["keyboard"] = serde_json::json!(frameever_project::KeyboardData::default());
    }
}

fn uncut_timeline(clips: &[Clip]) -> serde_json::Value {
    let segments: Vec<_> = clips
        .iter()
        .map(|clip| {
            serde_json::json!({
                "recordingSegment": clip.index,
                "start": 0.0,
                "end": clip.duration_secs,
                "timescale": 1.0
            })
        })
        .collect();
    serde_json::json!({ "segments": segments, "zoomSegments": [] })
}

fn parse_config(json: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(json).map_err(|e| format!("Invalid project config JSON: {e}"))
}

fn write_config(
    project_path: &Path,
    mut incoming: serde_json::Value,
    format: OutputFormat,
) -> Result<(), String> {
    if let Some(existing) =
        config_with_content(project_path).and_then(|config| serde_json::to_value(config).ok())
    {
        keep_withheld_content(&mut incoming, &existing);
    }
    let config: frameever_project::ProjectConfiguration = serde_json::from_value(incoming)
        .map_err(|e| format!("Invalid project config JSON: {e}"))?;
    config
        .write(project_path)
        .map_err(|e| format!("Failed to write project config: {e}"))?;
    if let OutputFormat::Json = format {
        crate::write_json(&serde_json::json!({ "ok": true }))?;
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Clip {
    index: usize,
    duration_secs: f64,
}

fn recorded_clips(project_path: &Path, meta: &RecordingMeta) -> Vec<Clip> {
    let Some(studio) = meta.studio_meta() else {
        return Vec::new();
    };
    let project_path = project_path.to_path_buf();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        frameever_rendering::ProjectRecordingsMeta::new(&project_path, studio)
    }))
    .ok()
    .and_then(Result::ok)
    .map(|recordings| {
        recordings
            .segments
            .iter()
            .enumerate()
            .map(|(index, segment)| Clip {
                index,
                duration_secs: segment.display.duration,
            })
            .collect()
    })
    .unwrap_or_default()
}

fn video_seconds(path: &Path) -> Option<f64> {
    let input = ffmpeg::format::input(path).ok()?;
    let seconds = input.duration() as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE);
    (seconds > 0.0).then_some(seconds)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoInspection {
    project_path: PathBuf,
    output_path: PathBuf,
    name: String,
    recording_type: &'static str,
    compressed_path: Option<PathBuf>,
    duration_secs: Option<f64>,
}

fn inspect_video_file(path: PathBuf, format: OutputFormat) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("{} is not a video file", path.display()));
    }
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let compressed = frameever_utils::instant_file::compressed_sibling(&path);
    let inspection = VideoInspection {
        name,
        recording_type: "instant",
        compressed_path: compressed.is_file().then_some(compressed),
        duration_secs: video_seconds(&path),
        output_path: path.clone(),
        project_path: path,
    };
    match format {
        OutputFormat::Text => {
            println!("video: {}", inspection.project_path.display());
            println!("name: {}", inspection.name);
            println!("type: {}", inspection.recording_type);
            if let Some(compressed) = &inspection.compressed_path {
                println!("compressed: {}", compressed.display());
            }
            Ok(())
        }
        OutputFormat::Json => write_json(&inspection),
    }
}

fn video_file_report(path: &Path) -> ValidationReport {
    let check = FileCheck {
        role: "output",
        exists: std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0),
        path: path.to_path_buf(),
        required: true,
    };
    let missing: Vec<PathBuf> = (!check.exists)
        .then(|| path.to_path_buf())
        .into_iter()
        .collect();
    let valid = missing.is_empty();
    ValidationReport {
        project_path: path.to_path_buf(),
        valid,
        recording_type: Some("instant"),
        error: (!valid)
            .then(|| "video validation failed: the video file is missing or empty".to_string()),
        checks: vec![check],
        missing,
        problems: Vec::new(),
    }
}

pub fn inspect(project_path: PathBuf, format: OutputFormat) -> Result<(), String> {
    if is_video_file(&project_path) {
        return inspect_video_file(project_path, format);
    }
    refuse_interrupted_cleanup(&project_path)?;
    let meta = RecordingMeta::load_for_project(&project_path)
        .map_err(|e| format!("Failed to load recording meta: {e}"))?;
    let output_path = meta.output_path();
    let config = meta.project_config();
    let clips = recorded_clips(&project_path, &meta);
    let duration_secs = config
        .timeline
        .as_ref()
        .map(|timeline| timeline.duration())
        .or_else(|| (!clips.is_empty()).then(|| clips.iter().map(|clip| clip.duration_secs).sum()))
        .or_else(|| video_seconds(&output_path));
    let config = config_to_show(&config)?;
    let chapter_marks = frameever_utils::storage::chapter_markers(&project_path);

    match format {
        OutputFormat::Text => {
            println!("project: {}", project_path.display());
            println!("name: {}", meta.pretty_name);
            println!("type: {}", recording_type(&meta));
            println!("output: {}", output_path.display());
            if let Some(seconds) = duration_secs {
                println!("duration: {seconds:.1}s");
            }
            Ok(())
        }
        OutputFormat::Json => write_json(&ProjectInspection {
            project_path,
            output_path,
            name: meta.pretty_name.clone(),
            recording_type: recording_type(&meta),
            duration_secs,
            clips,
            chapter_marks,
            meta,
            config,
        }),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileCheck {
    role: &'static str,
    path: PathBuf,
    exists: bool,
    required: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidationReport {
    project_path: PathBuf,
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    recording_type: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    checks: Vec<FileCheck>,
    missing: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<String>,
}

fn recording_type(meta: &RecordingMeta) -> &'static str {
    match meta.inner {
        RecordingMetaInner::Studio(_) => "studio",
        RecordingMetaInner::Instant(_) => "instant",
    }
}

fn required_check(role: &'static str, path: PathBuf) -> FileCheck {
    FileCheck {
        exists: path.exists(),
        role,
        path,
        required: true,
    }
}

fn optional_check(role: &'static str, path: PathBuf) -> FileCheck {
    FileCheck {
        exists: path.exists(),
        role,
        path,
        required: false,
    }
}

fn studio_checks(meta: &RecordingMeta, studio: &StudioRecordingMeta) -> Vec<FileCheck> {
    let mut checks = Vec::new();

    match studio {
        StudioRecordingMeta::SingleSegment { segment } => {
            checks.push(required_check(
                "displayVideo",
                meta.path(&segment.display.path),
            ));
            if let Some(camera) = &segment.camera {
                checks.push(required_check("camera", meta.path(&camera.path)));
            }
            if let Some(audio) = &segment.audio {
                checks.push(required_check("audio", meta.path(&audio.path)));
            }
            if let Some(cursor) = &segment.cursor {
                checks.push(optional_check("cursor", meta.path(cursor)));
            }
        }
        StudioRecordingMeta::MultipleSegments { inner } => {
            for segment in &inner.segments {
                checks.push(required_check(
                    "displayVideo",
                    meta.path(&segment.display.path),
                ));
                if let Some(camera) = &segment.camera {
                    checks.push(required_check("camera", meta.path(&camera.path)));
                }
                if let Some(mic) = &segment.mic {
                    checks.push(required_check("mic", meta.path(&mic.path)));
                }
                if let Some(system_audio) = &segment.system_audio {
                    checks.push(required_check("systemAudio", meta.path(&system_audio.path)));
                }
                if let Some(cursor) = &segment.cursor {
                    checks.push(optional_check("cursor", meta.path(cursor)));
                }
            }
        }
    }

    checks
}

fn studio_problems(studio: &StudioRecordingMeta) -> Vec<String> {
    let mut problems = Vec::new();

    if let StudioRecordingMeta::MultipleSegments { inner } = studio
        && inner.segments.is_empty()
    {
        problems.push("studio recording has no segments".to_string());
    }

    match studio.status() {
        StudioRecordingStatus::Complete => {}
        StudioRecordingStatus::InProgress => {
            problems.push("studio recording is still in progress".to_string());
        }
        StudioRecordingStatus::NeedsRemux => {
            problems.push("studio recording still needs remux".to_string());
        }
        StudioRecordingStatus::Failed { error } => {
            problems.push(format!("studio recording failed: {error}"));
        }
    }

    problems
}

fn instant_problems(instant: &InstantRecordingMeta) -> Vec<String> {
    match instant {
        InstantRecordingMeta::Complete { .. } => Vec::new(),
        InstantRecordingMeta::InProgress { recording } => {
            let state = if *recording {
                "still recording"
            } else {
                "incomplete"
            };
            vec![format!("instant recording is {state}")]
        }
        InstantRecordingMeta::Failed { error } => {
            vec![format!("instant recording failed: {error}")]
        }
    }
}

fn build_report(project_path: &Path, meta: &RecordingMeta) -> ValidationReport {
    let mut checks = vec![required_check(
        "recordingMeta",
        project_path.join("recording-meta.json"),
    )];
    checks.push(optional_check(
        "projectConfig",
        project_path.join("project-config.json"),
    ));

    let mut problems = match &meta.inner {
        RecordingMetaInner::Studio(studio) => {
            checks.extend(studio_checks(meta, studio));
            checks.push(optional_check("output", meta.output_path()));
            studio_problems(studio)
        }
        RecordingMetaInner::Instant(instant) => {
            checks.push(required_check("output", meta.output_path()));
            instant_problems(instant)
        }
    };
    if frameever_utils::storage::unused_media_cleanup_interrupted(project_path) {
        problems.push(INTERRUPTED_CLEANUP.to_string());
    }

    let missing: Vec<PathBuf> = checks
        .iter()
        .filter(|c| c.required && !c.exists)
        .map(|c| c.path.clone())
        .collect();

    let valid = missing.is_empty() && problems.is_empty();
    let error = (!valid).then(|| {
        let mut reasons = Vec::new();
        if !missing.is_empty() {
            reasons.push(format!("missing {} required file(s)", missing.len()));
        }
        reasons.extend(problems.iter().cloned());
        format!("project validation failed: {}", reasons.join("; "))
    });

    ValidationReport {
        project_path: project_path.to_path_buf(),
        valid,
        recording_type: Some(recording_type(meta)),
        error,
        checks,
        missing,
        problems,
    }
}

pub(crate) fn validate_project(project_path: &Path) -> Result<(), String> {
    if is_video_file(project_path) {
        let report = video_file_report(project_path);
        return match report.error {
            Some(error) => Err(error),
            None => Ok(()),
        };
    }
    let meta = RecordingMeta::load_for_project(project_path)
        .map_err(|e| format!("Failed to load recording meta: {e}"))?;
    let report = build_report(project_path, &meta);

    if report.valid {
        Ok(())
    } else {
        Err(report
            .error
            .unwrap_or_else(|| "project validation failed".to_string()))
    }
}

pub fn validate(project_path: PathBuf, format: OutputFormat) -> Result<(), String> {
    let report = match RecordingMeta::load_for_project(&project_path) {
        _ if is_video_file(&project_path) => video_file_report(&project_path),
        Ok(meta) => build_report(&project_path, &meta),
        Err(e) => ValidationReport {
            checks: vec![required_check(
                "recordingMeta",
                project_path.join("recording-meta.json"),
            )],
            missing: vec![project_path.join("recording-meta.json")],
            project_path: project_path.clone(),
            valid: false,
            recording_type: None,
            error: Some(format!("Failed to load recording meta: {e}")),
            problems: Vec::new(),
        },
    };

    let valid = report.valid;

    match format {
        OutputFormat::Json => write_json(&report)?,
        OutputFormat::Text => {
            println!("project: {}", report.project_path.display());
            if let Some(error) = &report.error {
                println!("error: {error}");
            }
            for problem in &report.problems {
                println!("problem: {problem}");
            }
            for check in &report.checks {
                let status = if check.exists { "ok" } else { "missing" };
                let required = if check.required {
                    "required"
                } else {
                    "optional"
                };
                println!(
                    "  [{status}] {} ({required}): {}",
                    check.role,
                    check.path.display()
                );
            }
            println!("valid: {valid}");
        }
    }

    if valid {
        Ok(())
    } else {
        Err("project validation failed".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_file_validates_when_it_has_content_and_not_when_it_is_missing_or_empty() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        std::fs::write(&video, b"video").unwrap();
        let empty = dir.path().join("Empty.mp4");
        std::fs::write(&empty, b"").unwrap();

        assert!(validate_project(&video).is_ok());
        assert!(validate_project(&empty).is_err());
        assert!(validate_project(&dir.path().join("Gone.mp4")).is_err());
    }

    #[test]
    fn a_first_patch_without_cuts_keeps_every_recorded_clip() {
        let clips = [
            Clip {
                index: 0,
                duration_secs: 4.0,
            },
            Clip {
                index: 1,
                duration_secs: 2.5,
            },
        ];
        let mut config = serde_json::json!({ "timeline": null });
        let patch =
            serde_json::json!({ "timeline": { "textSegments": [{ "start": 0.0, "end": 1.0 }] } });
        fill_missing_parts(&mut config, &patch, || clips.into());
        merge_patch(&mut config, patch);
        let config: frameever_project::ProjectConfiguration =
            serde_json::from_value(config).unwrap();
        let timeline = config.timeline.unwrap();
        assert_eq!(timeline.duration(), 6.5);
        assert_eq!(timeline.text_segments.len(), 1);
    }

    #[test]
    fn a_video_file_reports_itself_as_the_output_of_an_instant_recording() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        std::fs::write(&video, b"video").unwrap();

        let report = video_file_report(&video);

        assert!(report.valid);
        assert_eq!(report.recording_type, Some("instant"));
        assert_eq!(report.checks[0].path, video);
    }
}
