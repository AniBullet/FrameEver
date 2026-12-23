use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use frameever_project::ProjectConfiguration;
use frameever_utils::{
    app_request::{AppRequest, JobCode, JobReport, JobState},
    storage::ProjectKind,
};
use gpui::{App, AsyncApp};
use serde_json::Value;

use crate::{app_windows, editor_tabs, i18n::t, import, library, store, transcription};

const EDITOR_ANSWER: Duration = Duration::from_secs(2);
const DOWNLOAD_POLL: Duration = Duration::from_millis(300);

type Outcome = Result<Finished, Refusal>;

#[derive(Default)]
struct Finished {
    path: Option<PathBuf>,
    captions: Option<usize>,
}

#[derive(Debug, PartialEq, Eq)]
struct Refusal {
    code: JobCode,
    message: String,
}

fn refuse(code: JobCode, message: impl Into<String>) -> Refusal {
    Refusal {
        code,
        message: message.into(),
    }
}

fn failed(message: impl ToString) -> Refusal {
    refuse(JobCode::Failed, message.to_string())
}

enum Ask {
    Job(u64, AppRequest),
    EditorOpen(PathBuf, flume::Sender<bool>),
}

fn channel() -> &'static (flume::Sender<Ask>, flume::Receiver<Ask>) {
    static CHANNEL: OnceLock<(flume::Sender<Ask>, flume::Receiver<Ask>)> = OnceLock::new();
    CHANNEL.get_or_init(flume::unbounded)
}

fn jobs() -> MutexGuard<'static, HashMap<u64, JobReport>> {
    static JOBS: LazyLock<Mutex<HashMap<u64, JobReport>>> = LazyLock::new(Default::default);
    JOBS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn answer(request: AppRequest) -> JobReport {
    match request {
        AppRequest::Job { id } => jobs()
            .get(&id)
            .cloned()
            .unwrap_or_else(|| JobReport::failed(id, JobCode::NotFound, "There is no such job")),
        AppRequest::EditorOpen { project } => {
            let (reply, replied) = flume::bounded(1);
            let open = channel().0.send(Ask::EditorOpen(project, reply)).is_ok()
                && replied.recv_timeout(EDITOR_ANSWER).unwrap_or(false);
            JobReport {
                open,
                ..JobReport::done(0, None)
            }
        }
        request => {
            let id = next_id();
            let report = JobReport::running(id);
            jobs().insert(id, report.clone());
            if channel().0.send(Ask::Job(id, request)).is_err() {
                return JobReport::failed(id, JobCode::Unreachable, "FrameEver is closing");
            }
            report
        }
    }
}

fn show_progress(id: u64, step: &str, percent: Option<u8>) {
    if let Some(report) = jobs().get_mut(&id)
        && report.state == JobState::Running
    {
        report.step = Some(step.to_string());
        report.percent = percent;
    }
}

fn settle(id: u64, outcome: Outcome) {
    let report = match outcome {
        Ok(finished) => JobReport {
            captions: finished.captions,
            ..JobReport::done(id, finished.path)
        },
        Err(refusal) => {
            tracing::warn!(code = ?refusal.code, "a command line request was not carried out");
            JobReport::failed(id, refusal.code, refusal.message)
        }
    };
    jobs().insert(id, report);
}

pub(crate) fn init(cx: &mut App) {
    let asks = channel().1.clone();
    cx.spawn(async move |cx| {
        while let Ok(ask) = asks.recv_async().await {
            match ask {
                Ask::EditorOpen(project, reply) => {
                    let open = cx.update(|cx| app_windows::has_editor(&project, cx));
                    if reply.send(open).is_err() {
                        tracing::debug!("the command line stopped waiting for an answer");
                    }
                }
                Ask::Job(id, request) => {
                    cx.spawn(async move |cx| {
                        let outcome = run(id, request, cx).await;
                        settle(id, outcome);
                        cx.update(app_windows::refresh_library_everywhere);
                    })
                    .detach();
                }
            }
        }
    })
    .detach();
}

async fn run(id: u64, request: AppRequest, cx: &mut AsyncApp) -> Outcome {
    match request {
        AppRequest::Rename { project, name } => {
            tracing::info!("the command line asked to rename a recording");
            ready_to_change(&project, true, cx)?;
            blocking(cx, move || rename(&project, &name)).await
        }
        AppRequest::Delete { project } => {
            tracing::info!("the command line asked to delete a recording");
            ready_to_change(&project, true, cx)?;
            refuse_open_in_editor(&project, cx)?;
            let executor = cx.background_executor().clone();
            let deleting = executor.clone();
            executor
                .spawn(async move { library::recycle_project_retrying(&project, &deleting).await })
                .await
                .map(|_| Finished::default())
                .map_err(|error| refuse(JobCode::InUse, error))
        }
        AppRequest::Import { file } => {
            tracing::info!("the command line asked to import a file");
            blocking(cx, move || {
                import::import_and_wait(&file, |percent| {
                    show_progress(id, "importing", Some(percent));
                })
                .map(|project| Finished {
                    path: Some(project),
                    captions: None,
                })
                .map_err(failed)
            })
            .await
        }
        AppRequest::Captions {
            project,
            language,
            model,
            download_model,
        } => {
            tracing::info!("the command line asked for captions");
            ready_to_change(&project, false, cx)?;
            refuse_open_in_editor(&project, cx)?;
            if library::instant_file::is_loose(&project) {
                return Err(failed(
                    "This is a video file. Run `frameever recordings import` on it, then create captions for the project",
                ));
            }
            create_captions(id, project, language, model, download_model, cx).await
        }
        AppRequest::Job { .. } | AppRequest::EditorOpen { .. } => {
            Err(failed("This request is answered at once"))
        }
    }
}

async fn blocking(cx: &mut AsyncApp, work: impl FnOnce() -> Outcome + Send + 'static) -> Outcome {
    gpui_tokio::Tokio::spawn(cx, async move { tokio::task::spawn_blocking(work).await })
        .await
        .map_err(failed)?
        .map_err(failed)?
}

fn ready_to_change(project: &Path, in_library: bool, cx: &mut AsyncApp) -> Result<(), Refusal> {
    if !project.exists() {
        return Err(refuse(
            JobCode::NotFound,
            format!("{} does not exist", project.display()),
        ));
    }
    if in_library {
        let mut dirs = library::known_recordings_dirs();
        dirs.extend(library::storage().known_dirs(ProjectKind::Screenshot));
        if !is_library_item(project, &dirs) {
            return Err(refuse(
                JobCode::NotFound,
                "This is not a recording in the FrameEver library",
            ));
        }
    }
    let recording = cx.update(|cx| {
        crate::session::RecordingSession::active_project_dir_in(cx)
            .is_some_and(|active| same_place(&active, project))
    });
    if recording
        || library::saving::is_saving(project)
        || frameever_recording::recovery::is_recording_elsewhere(project)
    {
        return Err(refuse(
            JobCode::InUse,
            "This recording is still recording or saving. Try again when it ends",
        ));
    }
    Ok(())
}

fn refuse_open_in_editor(project: &Path, cx: &mut AsyncApp) -> Result<(), Refusal> {
    if cx.update(|cx| app_windows::has_editor(project, cx)) {
        return Err(refuse(
            JobCode::OpenInEditor,
            "The project is open in the FrameEver editor. Close it there, then try again",
        ));
    }
    Ok(())
}

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn same_place(a: &Path, b: &Path) -> bool {
    resolved(a) == resolved(b)
}

fn is_library_item(path: &Path, dirs: &[PathBuf]) -> bool {
    const META: &str = "recording-meta.json";
    let path = resolved(path);
    let Some(root) = dirs
        .iter()
        .map(|dir| resolved(dir))
        .find(|dir| path != *dir && path.starts_with(dir))
    else {
        return false;
    };
    let whole = if path.is_dir() {
        path.join(META).is_file()
    } else {
        library::instant_file::is_loose(&path)
    };
    whole
        && path
            .ancestors()
            .skip(1)
            .take_while(|parent| *parent != root)
            .all(|parent| !parent.join(META).exists())
}

fn rename(project: &Path, name: &str) -> Outcome {
    let path = if library::instant_file::is_loose(project) {
        library::instant_file::rename(project, name, &library::storage().library_file())
    } else {
        library::rename_project(project, name).map(|_| project.to_path_buf())
    }
    .map_err(|error| refuse(JobCode::InUse, error))?;
    Ok(Finished {
        path: Some(path),
        captions: None,
    })
}

fn stored(key: &str) -> Option<String> {
    store::store_section(transcription::GPUI_STORE_SECTION)
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn pick_model(
    asked: Option<String>,
    language: &str,
    preferred: &str,
    available: &[&str],
    downloaded: impl Fn(&str) -> bool,
) -> Result<String, Refusal> {
    if let Some(model) = asked {
        return if available.contains(&model.as_str()) {
            Ok(model)
        } else {
            Err(failed(format!(
                "The {model} model is not available on this computer"
            )))
        };
    }
    let suits = |model: &str| {
        !transcription::is_parakeet_model(model)
            || language == "auto"
            || transcription::parakeet_hears(language)
    };
    if available.contains(&preferred) && suits(preferred) && downloaded(preferred) {
        return Ok(preferred.to_string());
    }
    let suitable = || available.iter().copied().filter(|model| suits(model));
    suitable()
        .find(|model| downloaded(model))
        .or_else(|| suitable().find(|model| *model == preferred))
        .or_else(|| suitable().next())
        .map(str::to_string)
        .ok_or_else(|| failed("No caption model runs on this computer"))
}

async fn create_captions(
    id: u64,
    project: PathBuf,
    language: Option<String>,
    model: Option<String>,
    download_model: bool,
    cx: &mut AsyncApp,
) -> Outcome {
    let language = language
        .or_else(|| stored(transcription::SELECTED_LANGUAGE_KEY))
        .unwrap_or_else(|| "auto".to_string());
    if !editor_tabs::CAPTION_LANGUAGES
        .iter()
        .any(|(code, _)| *code == language)
    {
        let codes: Vec<_> = editor_tabs::CAPTION_LANGUAGES
            .iter()
            .map(|(code, _)| *code)
            .collect();
        return Err(failed(format!(
            "Unknown language {language}. Use one of: {}",
            codes.join(", ")
        )));
    }
    let available: Vec<&str> = editor_tabs::available_caption_models()
        .iter()
        .map(|model| model.name)
        .collect();
    let preferred = stored(transcription::SELECTED_MODEL_KEY).unwrap_or_default();
    let preferred = if preferred.is_empty() {
        available.first().copied().unwrap_or_default().to_string()
    } else {
        preferred
    };
    let model = pick_model(
        model,
        &language,
        &preferred,
        &available,
        transcription::model_files_present,
    )?;
    if !transcription::model_files_present(&model) {
        if !download_model {
            return Err(refuse(
                JobCode::ModelMissing,
                format!(
                    "The {model} caption model is not downloaded. Add --download-model to download it"
                ),
            ));
        }
        download(id, &model, cx).await?;
    }

    show_progress(id, "transcribing", None);
    if !transcription::begin_generation(&project) {
        return Err(refuse(
            JobCode::InUse,
            "Captions for this project are already being created",
        ));
    }
    let heard = {
        let project = project.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                transcription::transcribe_blocking(&project, &model, &language)
            })
            .await
        })
        .await
    };
    transcription::finish_generation(&project, None);
    let segments = match heard.map_err(failed)?.map_err(failed)? {
        Ok(segments) => segments,
        Err(transcription::TranscriptionError::NoSpeech) => {
            return Err(refuse(JobCode::NoSpeech, "No speech was found"));
        }
        Err(transcription::TranscriptionError::Failed(error)) => {
            return Err(failed(transcription::caption_generation_error_message(
                &error,
            )));
        }
    };
    refuse_open_in_editor(&project, cx)?;
    blocking(cx, move || write_captions(&project, segments)).await
}

async fn download(id: u64, model: &str, cx: &mut AsyncApp) -> Result<(), Refusal> {
    if !transcription::begin_download(model) {
        return Err(refuse(
            JobCode::InUse,
            "Another caption model is downloading. Try again when it ends",
        ));
    }
    let running =
        gpui_tokio::Tokio::spawn(cx, transcription::run_model_download(model.to_string()));
    running.detach();
    let mut last = String::new();
    while let Some((percent, message)) = transcription::download_progress() {
        show_progress(id, "downloadingModel", Some(percent));
        last = message;
        cx.background_executor().timer(DOWNLOAD_POLL).await;
    }
    if transcription::model_files_present(model) {
        Ok(())
    } else {
        Err(failed(transcription::download_failure().unwrap_or(last)))
    }
}

fn write_captions(project: &Path, segments: Vec<frameever_project::CaptionSegment>) -> Outcome {
    let summary = crate::editor_window::preflight(project).map_err(failed)?;
    let _lock = frameever_recording::project_lock::ProjectLock::acquire(project).map_err(|_| {
        refuse(
            JobCode::InUse,
            t!("This recording is still in use. Try again in a moment."),
        )
    })?;
    let mut config = frameever_project::RecordingMeta::load_for_project(project)
        .map_err(failed)?
        .project_config();
    apply(
        &mut config,
        segments,
        &summary.clip_display_durations,
        summary.recording_duration,
    );
    config.write(project).map_err(failed)?;
    let captions = config
        .timeline
        .as_ref()
        .map_or(0, |timeline| timeline.caption_segments.len());
    Ok(Finished {
        path: Some(project.to_path_buf()),
        captions: Some(captions),
    })
}

fn apply(
    config: &mut ProjectConfiguration,
    segments: Vec<frameever_project::CaptionSegment>,
    durations: &[f64],
    recording_duration: f64,
) {
    crate::editor_edits::ensure_timeline(config, durations);
    crate::style_presets::seed_default_captions(
        &crate::style_presets::PresetLibrary::load(),
        config,
    );
    transcription::apply_caption_result(config, segments, durations, recording_duration);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 4] = ["best", "best-max", "small", "medium"];

    fn picked(asked: Option<&str>, language: &str, have: &[&str]) -> String {
        pick_model(asked.map(str::to_string), language, "best", &ALL, |model| {
            have.contains(&model)
        })
        .unwrap()
    }

    #[test]
    fn the_model_suits_the_language_and_prefers_what_is_downloaded() {
        assert_eq!(picked(None, "en", &["best", "small"]), "best");
        assert_eq!(picked(None, "zh", &["best", "medium"]), "medium");
        assert_eq!(picked(None, "zh", &["best"]), "small");
        assert_eq!(picked(None, "auto", &["small"]), "small");
        assert_eq!(picked(None, "auto", &[]), "best");
        assert_eq!(picked(Some("medium"), "en", &["best"]), "medium");
        assert!(pick_model(Some("best".into()), "en", "small", &["small"], |_| true).is_err());
    }

    #[test]
    fn only_whole_recordings_inside_the_library_can_be_changed() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("Recordings");
        let project = library.join("Folder").join("Take.ever");
        std::fs::create_dir_all(project.join("content")).unwrap();
        std::fs::write(project.join("recording-meta.json"), b"{}").unwrap();
        std::fs::write(project.join("content").join("display.mp4"), b"v").unwrap();
        std::fs::write(library.join("Quick.mp4"), b"v").unwrap();
        std::fs::write(library.join("notes.txt"), b"v").unwrap();
        std::fs::write(root.path().join("outside.mp4"), b"v").unwrap();
        let dirs = [library.clone()];

        assert!(is_library_item(&project, &dirs));
        assert!(is_library_item(&library.join("Quick.mp4"), &dirs));
        for refused in [
            library.clone(),
            library.join("Folder"),
            library.join("notes.txt"),
            project.join("content"),
            project.join("content").join("display.mp4"),
            root.path().join("outside.mp4"),
        ] {
            assert!(!is_library_item(&refused, &dirs), "{}", refused.display());
        }
    }

    #[test]
    fn a_job_reports_progress_until_it_settles() {
        let id = next_id();
        jobs().insert(id, JobReport::running(id));
        show_progress(id, "importing", Some(40));
        let report = answer(AppRequest::Job { id });
        assert_eq!(
            (report.state, report.percent),
            (JobState::Running, Some(40))
        );
        settle(id, Err(refuse(JobCode::InUse, "busy")));
        show_progress(id, "importing", Some(50));
        let report = answer(AppRequest::Job { id });
        assert_eq!(report.state, JobState::Failed);
        assert_eq!(report.code, Some(JobCode::InUse));
        assert_eq!(
            answer(AppRequest::Job { id: u64::MAX }).code,
            Some(JobCode::NotFound)
        );
    }

    #[test]
    fn captions_follow_a_cut_that_was_made_before_them() {
        let mut config: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "start": 4.0, "end": 8.0, "timescale": 1.0 }],
                "zoomSegments": []
            }
        }))
        .unwrap();
        let heard = |id: &str, start: f32, text: &str| {
            serde_json::from_value(serde_json::json!({
                "id": id, "start": start, "end": start + 1.0, "text": text,
                "words": [{ "text": text, "start": start, "end": start + 1.0 }]
            }))
            .unwrap()
        };
        apply(
            &mut config,
            vec![heard("a", 1.0, "cut"), heard("b", 5.0, "kept")],
            &[10.0],
            10.0,
        );
        let captions = config.captions.unwrap();
        assert!(captions.settings.enabled && captions.source_timed);
        assert_eq!(captions.segments.len(), 2);
        let shown = config.timeline.unwrap().caption_segments;
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].text, "kept");
        assert!((shown[0].start - 1.0).abs() < 0.01);
    }
}
