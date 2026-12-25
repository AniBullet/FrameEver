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
use frameever_utils::app_request::{AppRequest, JobCode, JobReport, JobState, Media};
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
    zooms: Option<usize>,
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
            zooms: finished.zooms,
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
            ready_to_change(&project, cx)?;
            blocking(cx, move || rename(&project, &name)).await
        }
        AppRequest::Delete { project } => {
            tracing::info!("the command line asked to delete a recording");
            ready_to_change(&project, cx)?;
            refuse_open_in_editor(&project, cx)?;
            let executor = cx.background_executor().clone();
            let deleting = executor.clone();
            executor
                .spawn(async move {
                    library::Item::at(&project)
                        .recycle_from_anywhere(&deleting)
                        .await
                })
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
                    ..Default::default()
                })
                .map_err(failed)
            })
            .await
        }
        AppRequest::Captions {
            project,
            language,
            model,
        } => {
            tracing::info!("the command line asked for captions");
            ready_to_change(&project, cx)?;
            refuse_open_in_editor(&project, cx)?;
            if library::is_video_file(&project) {
                return Err(failed(
                    "This is a video file. Run `frameever recordings import` on it, then create captions for the project",
                ));
            }
            create_captions(id, project, language, model, cx).await
        }
        AppRequest::AutoZoom { project } => {
            tracing::info!("the command line asked for auto zoom");
            ready_to_change(&project, cx)?;
            refuse_open_in_editor(&project, cx)?;
            blocking(cx, move || write_auto_zoom(&project)).await
        }
        AppRequest::AddMedia {
            project,
            media,
            start_ms,
            end_ms,
        } => {
            tracing::info!("the command line asked to add media to a project");
            ready_to_change(&project, cx)?;
            refuse_open_in_editor(&project, cx)?;
            let seconds = |ms: Option<u64>| ms.map(|ms| ms as f64 / 1000.0);
            let span = (seconds(start_ms), seconds(end_ms));
            blocking(cx, move || add_media(&project, media, span)).await
        }
        AppRequest::ExportScreenshot { project, output } => {
            tracing::info!("the command line asked to export a screenshot");
            ready_to_change(&project, cx)?;
            let written = output.clone();
            gpui_tokio::Tokio::spawn(cx, crate::screenshot_editor::export_saved(project, output))
                .await
                .map_err(failed)?
                .map_err(failed)?;
            Ok(Finished {
                path: Some(written),
                ..Default::default()
            })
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

fn ready_to_change(project: &Path, cx: &mut AsyncApp) -> Result<(), Refusal> {
    if !project.exists() {
        return Err(refuse(
            JobCode::NotFound,
            format!("{} does not exist", project.display()),
        ));
    }
    if !is_recording(project) {
        return Err(refuse(
            JobCode::NotFound,
            "This is not a FrameEver recording or a video file",
        ));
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

fn is_recording(path: &Path) -> bool {
    const META: &str = "recording-meta.json";
    let path = resolved(path);
    let inside_a_project = path
        .ancestors()
        .skip(1)
        .any(|parent| parent.join(META).is_file());
    !inside_a_project
        && if path.is_dir() {
            path.join(META).is_file()
        } else {
            library::is_video_file(&path)
        }
}

fn rename(project: &Path, name: &str) -> Outcome {
    let path = library::Item::at(project)
        .rename(name)
        .map_err(|error| refuse(JobCode::InUse, error))?;
    Ok(Finished {
        path: Some(path),
        ..Default::default()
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

fn edit_project(
    project: &Path,
    edit: impl FnOnce(&mut ProjectConfiguration, &crate::editor_window::ProjectSummary),
) -> Result<ProjectConfiguration, Refusal> {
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
    edit(&mut config, &summary);
    config.write(project).map_err(failed)?;
    Ok(config)
}

fn write_captions(project: &Path, segments: Vec<frameever_project::CaptionSegment>) -> Outcome {
    let config = edit_project(project, |config, summary| {
        apply(
            config,
            segments,
            &summary.clip_display_durations,
            summary.recording_duration,
        );
    })?;
    Ok(Finished {
        path: Some(project.to_path_buf()),
        captions: Some(
            config
                .timeline
                .as_ref()
                .map_or(0, |timeline| timeline.caption_segments.len()),
        ),
        ..Default::default()
    })
}

fn write_auto_zoom(project: &Path) -> Outcome {
    let clicks = crate::editor_window::load_recording_clicks(project);
    let settings = store::GeneralSettings::load();
    let mut zooms = 0;
    edit_project(project, |config, summary| {
        let amount = f64::from(settings.zoom_amount_for(config.auto_zoom_version));
        zooms = apply_auto_zoom(config, &clicks, &summary.clip_display_durations, amount);
    })?;
    Ok(Finished {
        path: Some(project.to_path_buf()),
        zooms: Some(zooms),
        ..Default::default()
    })
}

enum Added {
    Music(crate::editor_window::ImportedAudio),
    Image(import::ImportedEditorImage),
    Background(PathBuf),
    CameraPicture(String),
}

fn library_track(name: &str) -> Result<(&'static str, &'static str), Refusal> {
    let tracks = crate::editor_audio::AUDIO_LIBRARY;
    tracks
        .iter()
        .find(|(_, title)| title.eq_ignore_ascii_case(name))
        .copied()
        .ok_or_else(|| {
            let titles: Vec<_> = tracks.iter().map(|(_, title)| *title).collect();
            refuse(
                JobCode::NotFound,
                format!(
                    "There is no library track {name}. Use one of: {}",
                    titles.join(", ")
                ),
            )
        })
}

fn add_media(project: &Path, media: Media, span: (Option<f64>, Option<f64>)) -> Outcome {
    if span.1.is_some_and(|end| end <= span.0.unwrap_or(0.0)) {
        return Err(failed("The end must be after the start"));
    }
    crate::editor_window::preflight(project).map_err(failed)?;
    let added = match media {
        Media::Music(file) => {
            Added::Music(crate::editor_window::import_audio_file(project, &file).map_err(failed)?)
        }
        Media::LibraryMusic(name) => {
            let (id, title) = library_track(&name)?;
            let (path, name, duration) =
                crate::editor_audio::copy_library_track(project, id, title).map_err(failed)?;
            Added::Music(crate::editor_window::ImportedAudio {
                path,
                name,
                duration,
            })
        }
        Media::Image(file) => {
            Added::Image(import::import_editor_image(project, &file).map_err(failed)?)
        }
        Media::Background(file) => {
            Added::Background(crate::editor_sidebar::store_background_image(&file).map_err(failed)?)
        }
        Media::CameraPicture(file) => Added::CameraPicture(
            crate::camera_picture::import_into_project(project, &file).map_err(failed)?,
        ),
    };
    let mut placed = true;
    edit_project(project, |config, summary| {
        let screen = summary
            .recordings
            .segments
            .first()
            .map_or((1920, 1080), |clip| {
                (clip.display.width, clip.display.height)
            });
        placed = place_media(config, added, span, &summary.clip_display_durations, screen);
    })?;
    if !placed {
        return Err(failed("The start is past the end of the project"));
    }
    Ok(Finished {
        path: Some(project.to_path_buf()),
        ..Default::default()
    })
}

fn output_ratio(config: &ProjectConfiguration, screen: (u32, u32)) -> f64 {
    let (width, height) = frameever_rendering::ProjectUniforms::get_output_size(
        &frameever_rendering::RenderOptions {
            camera_size: None,
            screen_size: frameever_project::XY::new(screen.0.max(1), screen.1.max(1)),
            preserve_screen_alpha: false,
        },
        config,
        frameever_project::XY::new(1920, 1080),
    );
    f64::from(width) / f64::from(height)
}

fn place_media(
    config: &mut ProjectConfiguration,
    added: Added,
    (start, end): (Option<f64>, Option<f64>),
    durations: &[f64],
    screen: (u32, u32),
) -> bool {
    use crate::editor_edits as edits;
    const IMAGE_SECONDS: f64 = 3.0;
    const IMAGE_SHARE: f64 = 0.3;
    let ratio = output_ratio(config, screen);
    match added {
        Added::Background(path) => {
            config.background.source = frameever_project::BackgroundSource::Image {
                path: Some(path.to_string_lossy().into_owned()),
            };
            return true;
        }
        Added::CameraPicture(path) => {
            config.camera_picture = Some(path);
            config.camera.hide = false;
            return true;
        }
        Added::Music(_) | Added::Image(_) => {}
    }
    edits::ensure_timeline(config, durations);
    let Some(timeline) = config.timeline.as_mut() else {
        return false;
    };
    let total = timeline.duration();
    let start = start.unwrap_or(0.0);
    if start >= total {
        return false;
    }
    match added {
        Added::Music(audio) => {
            let length = if audio.duration > 0.0 {
                audio.duration
            } else {
                total
            };
            let end = end.unwrap_or(total).min(total).min(start + length);
            let track = edits::used_lane_count(&timeline.audio_segments);
            edits::insert_audio_segment(
                timeline,
                edits::default_audio_segment(
                    start,
                    end,
                    track,
                    audio.path,
                    audio.name,
                    (audio.duration > 0.0).then_some(audio.duration),
                ),
            );
        }
        Added::Image(image) => {
            let shape = f64::from(image.width) / f64::from(image.height.max(1)) / ratio;
            let size = if shape >= 1.0 {
                frameever_project::XY::new(IMAGE_SHARE, IMAGE_SHARE / shape)
            } else {
                frameever_project::XY::new(IMAGE_SHARE * shape, IMAGE_SHARE)
            };
            let track = edits::used_lane_count(&timeline.image_segments);
            edits::insert_image_segment(
                timeline,
                frameever_project::ImageSegment {
                    start,
                    end: end.unwrap_or(start + IMAGE_SECONDS).min(total),
                    track,
                    path: image.path,
                    name: image.name,
                    size,
                    ..Default::default()
                },
            );
        }
        Added::Background(_) | Added::CameraPicture(_) => {}
    }
    true
}

fn apply_auto_zoom(
    config: &mut ProjectConfiguration,
    clicks: &[Vec<frameever_project::CursorClickEvent>],
    durations: &[f64],
    amount: f64,
) -> usize {
    crate::editor_edits::ensure_timeline(config, durations);
    let version = config.auto_zoom_version;
    let Some(timeline) = config.timeline.as_mut() else {
        return 0;
    };
    let segments =
        crate::editor_edits::generate_zoom_segments_for_timeline(clicks, timeline, amount, version);
    let zooms = segments.len();
    if zooms > 0 {
        timeline.zoom_segments = segments;
        config.auto_zoom_pending = false;
    }
    zooms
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
    fn a_whole_recording_can_be_changed_wherever_it_is_saved() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Take.ever");
        let content = project.join("content");
        std::fs::create_dir_all(&content).unwrap();
        std::fs::write(project.join("recording-meta.json"), b"{}").unwrap();
        std::fs::write(content.join("display.mp4"), b"v").unwrap();
        let video = root.path().join("Quick.mp4");
        std::fs::write(&video, b"v").unwrap();
        let notes = root.path().join("notes.txt");
        std::fs::write(&notes, b"v").unwrap();

        assert!(is_recording(&project));
        assert!(is_recording(&video));
        for other in [
            root.path().to_path_buf(),
            notes,
            content.clone(),
            content.join("display.mp4"),
        ] {
            assert!(!is_recording(&other), "{}", other.display());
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
    fn auto_zoom_replaces_the_zooms_only_when_there_were_clicks() {
        let mut config: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "start": 0.0, "end": 20.0, "timescale": 1.0 }],
                "zoomSegments": [{ "start": 1.0, "end": 2.0, "amount": 3.0, "mode": "auto" }]
            }
        }))
        .unwrap();
        config.auto_zoom_pending = true;
        assert_eq!(apply_auto_zoom(&mut config, &[Vec::new()], &[20.0], 2.0), 0);
        let kept = &config.timeline.as_ref().unwrap().zoom_segments;
        assert_eq!((kept.len(), kept[0].amount), (1, 3.0));
        assert!(config.auto_zoom_pending);

        let click = |down: bool, time_ms: f64| -> frameever_project::CursorClickEvent {
            serde_json::from_value(serde_json::json!({
                "active_modifiers": [], "cursor_num": 0, "cursor_id": "0",
                "time_ms": time_ms, "down": down
            }))
            .unwrap()
        };
        let clicks = vec![vec![
            click(true, 8000.0),
            click(false, 8080.0),
            click(true, 8900.0),
            click(false, 8980.0),
        ]];
        let zooms = apply_auto_zoom(&mut config, &clicks, &[20.0], 2.0);
        assert!(zooms > 0);
        let made = &config.timeline.as_ref().unwrap().zoom_segments;
        assert_eq!(made.len(), zooms);
        assert!(made.iter().all(|zoom| zoom.amount == 2.0));
        assert!(!config.auto_zoom_pending);
    }

    #[test]
    fn added_media_lands_on_a_free_track_inside_the_edit() {
        let mut config: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "start": 0.0, "end": 10.0, "timescale": 1.0 }],
                "zoomSegments": []
            }
        }))
        .unwrap();
        config.background.padding = 0.0;
        let music = |duration| {
            Added::Music(crate::editor_window::ImportedAudio {
                path: "assets/audio/a.mp3".into(),
                name: "a".into(),
                duration,
            })
        };
        let image = || {
            Added::Image(import::ImportedEditorImage {
                path: "content/images/a.png".into(),
                name: "a".into(),
                width: 1600,
                height: 900,
            })
        };
        assert!(place_media(
            &mut config,
            music(60.0),
            (None, None),
            &[10.0],
            (1920, 1080)
        ));
        assert!(place_media(
            &mut config,
            music(3.0),
            (Some(4.0), None),
            &[10.0],
            (1920, 1080)
        ));
        assert!(place_media(
            &mut config,
            image(),
            (Some(9.0), None),
            &[10.0],
            (1920, 1080)
        ));
        assert!(!place_media(
            &mut config,
            image(),
            (Some(10.0), None),
            &[10.0],
            (1920, 1080)
        ));
        let timeline = config.timeline.as_ref().unwrap();
        let spans: Vec<_> = timeline
            .audio_segments
            .iter()
            .map(|segment| (segment.track, segment.start, segment.end))
            .collect();
        assert_eq!(spans, [(0, 0.0, 10.0), (1, 4.0, 7.0)]);
        assert_eq!(timeline.image_segments.len(), 1);
        let shown = &timeline.image_segments[0];
        assert_eq!((shown.start, shown.end), (9.0, 10.0));
        assert!((shown.size.x - shown.size.y).abs() < 0.01);
        let mut square = config.clone();
        square.aspect_ratio = None;
        square.background.padding = 0.0;
        assert!(place_media(
            &mut square,
            image(),
            (None, None),
            &[10.0],
            (1000, 1000)
        ));
        let placed = square
            .timeline
            .as_ref()
            .unwrap()
            .image_segments
            .iter()
            .find(|image| image.track == 1);
        let size = placed.unwrap().size;
        assert!((size.x / size.y - 16.0 / 9.0).abs() < 0.01);

        assert!(place_media(
            &mut config,
            Added::Background("C:/bg.png".into()),
            (None, None),
            &[10.0],
            (1920, 1080)
        ));
        assert!(matches!(
            config.background.source,
            frameever_project::BackgroundSource::Image { path: Some(ref path) } if path == "C:/bg.png"
        ));
        assert_eq!(library_track("lofi beats").unwrap().1, "Lofi Beats");
        assert!(library_track("nothing").is_err());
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
