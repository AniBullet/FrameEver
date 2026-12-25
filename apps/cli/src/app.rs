use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use clap::Args;
use frameever_utils::{
    app_request::{AppRequest, JobCode, JobReport, JobState, Media, ask},
    update_request::AskError,
};
use serde::Serialize;

use crate::{OutputFormat, resolve_format, write_json_line};

const POLL: Duration = Duration::from_millis(400);
const ANSWER: Duration = Duration::from_secs(45);
const PERCENT_STEP: u8 = 10;
const QUIET_LAUNCH: &str = "--launched-at-login";
#[cfg(windows)]
const APP_BINARY: &str = concat!(frameever_utils::app_name!(), ".exe");
#[cfg(not(windows))]
const APP_BINARY: &str = frameever_utils::app_name!();

#[derive(Args)]
pub struct Rename {
    #[arg(help = "A '.ever' recording, a screenshot project or a video file")]
    path: PathBuf,
    #[arg(help = "The new name")]
    name: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
pub struct Delete {
    #[arg(help = "A '.ever' recording, a screenshot project or a video file")]
    path: PathBuf,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
pub struct Import {
    #[arg(help = "A video, audio or image file. It is copied; the file itself stays as it is")]
    file: PathBuf,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
pub struct AutoZoom {
    #[arg(help = "The '.ever' project")]
    project_path: PathBuf,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
#[command(group = clap::ArgGroup::new("media").required(true).args(["music", "library_music", "image", "background", "camera_picture"]))]
pub struct AddMedia {
    #[arg(help = "The '.ever' project")]
    project_path: PathBuf,
    #[arg(long, value_name = "FILE", help = "Add an audio file under the edit")]
    music: Option<PathBuf>,
    #[arg(
        long,
        value_name = "NAME",
        help = "Add a track of FrameEver's music library, such as 'Lofi Beats'. An unknown name lists them all"
    )]
    library_music: Option<String>,
    #[arg(long, value_name = "FILE", help = "Lay a picture over the video")]
    image: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        help = "Use a picture as the background around the recording"
    )]
    background: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        help = "Show a still picture where the camera would be"
    )]
    camera_picture: Option<PathBuf>,
    #[arg(
        long,
        value_name = "SECONDS",
        value_parser = timeline_seconds,
        conflicts_with_all = ["background", "camera_picture"],
        help = "Where --music, --library-music or --image begins in the edited video; default 0"
    )]
    start: Option<u64>,
    #[arg(
        long,
        value_name = "SECONDS",
        value_parser = timeline_seconds,
        conflicts_with_all = ["background", "camera_picture"],
        help = "Where it ends; by default music plays as long as it lasts and a picture shows for 3 seconds"
    )]
    end: Option<u64>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

fn timeline_seconds(text: &str) -> Result<u64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|seconds| (0.0..=1_000_000.0).contains(seconds))
        .map(|seconds| (seconds * 1000.0).round() as u64)
        .ok_or_else(|| "use seconds, such as 12.5".to_string())
}

impl AddMedia {
    fn media(&self) -> Result<Media, String> {
        if let Some(name) = &self.library_music {
            return Ok(Media::LibraryMusic(name.clone()));
        }
        [
            (&self.music, Media::Music as fn(PathBuf) -> Media),
            (&self.image, Media::Image),
            (&self.background, Media::Background),
            (&self.camera_picture, Media::CameraPicture),
        ]
        .into_iter()
        .find_map(|(file, media)| file.as_deref().map(|file| existing(file).map(media)))
        .unwrap_or_else(|| Err("Give one file to add".to_string()))
    }

    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let request = existing(&self.project_path).and_then(|project| {
            Ok(AppRequest::AddMedia {
                project,
                media: self.media()?,
                start_ms: self.start,
                end_ms: self.end,
            })
        });
        run_job(request, "Added", format)
    }
}

pub(crate) fn export_screenshot(project: &Path, output: &Path) -> Result<PathBuf, String> {
    let request = AppRequest::ExportScreenshot {
        project: existing(project)?,
        output: std::path::absolute(output).map_err(|error| error.to_string())?,
    };
    let report = ask_app(request, &mut |_| Ok(()))?;
    match report.path {
        Some(path) if report.state == JobState::Done => Ok(path),
        _ => Err(report
            .error
            .unwrap_or_else(|| "FrameEver could not export the screenshot".to_string())),
    }
}

fn ask_app(
    request: AppRequest,
    progress: &mut dyn FnMut(&JobReport) -> Result<(), String>,
) -> Result<JobReport, String> {
    let app_data = frameever_utils::storage::app_data_dir();
    drive(
        request,
        &mut |request| ask(&app_data, request),
        &mut start,
        POLL,
        ANSWER,
        progress,
    )
}

impl AutoZoom {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let request = existing(&self.project_path).map(|project| AppRequest::AutoZoom { project });
        run_job(request, "Zooms created", format)
    }
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Event<'a> {
    Progress {
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        percent: Option<u8>,
    },
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<&'a Path>,
        #[serde(skip_serializing_if = "Option::is_none")]
        captions: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        zooms: Option<usize>,
    },
    Error {
        code: JobCode,
        error: &'a str,
    },
}

impl Rename {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let request = existing(&self.path).map(|project| AppRequest::Rename {
            project,
            name: self.name,
        });
        run_job(request, "Renamed", format)
    }
}

impl Delete {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let request = existing(&self.path).map(|project| AppRequest::Delete { project });
        run_job(request, "Moved to the Recycle Bin", format)
    }
}

impl Import {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let request = existing(&self.file).map(|file| AppRequest::Import { file });
        run_job(request, "Imported", format)
    }
}

pub(crate) fn existing(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    std::path::absolute(path).map_err(|error| error.to_string())
}

pub(crate) fn start() -> Result<(), String> {
    let app = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .ok()
        .and_then(|exe| app_beside(&exe))
        .ok_or("FrameEver is not running and was not found next to this command. Open FrameEver, then try again")?;
    crate::detached::spawn(
        Command::new(&app)
            .arg(QUIET_LAUNCH)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )
    .map(|_| ())
    .map_err(|error| format!("Could not start FrameEver: {error}"))
}

fn app_beside(exe: &Path) -> Option<PathBuf> {
    let app = std::fs::canonicalize(exe.with_file_name(APP_BINARY)).ok()?;
    (app.is_file() && app != exe).then_some(app)
}

pub(crate) fn refuse_open_in_editor(project: &Path) -> Result<(), String> {
    let project = std::path::absolute(project).map_err(|error| error.to_string())?;
    let request = AppRequest::EditorOpen { project };
    match ask(&frameever_utils::storage::app_data_dir(), &request) {
        Ok(report) if report.open => Err(
            "The project is open in the FrameEver editor, which would overwrite this change. Close it there, then try again"
                .to_string(),
        ),
        _ => Ok(()),
    }
}

pub(crate) fn run_job(
    request: Result<AppRequest, String>,
    done: &str,
    format: OutputFormat,
) -> Result<(), String> {
    let report = match request {
        Ok(request) => ask_app(request, &mut |report| {
            emit(
                format,
                &Event::Progress {
                    step: report.step.as_deref(),
                    percent: report.percent,
                },
                done,
            )
        })?,
        Err(error) => JobReport::failed(0, JobCode::NotFound, error),
    };
    if report.state == JobState::Failed {
        let error = report
            .error
            .unwrap_or_else(|| "FrameEver could not do it".to_string());
        emit(
            format,
            &Event::Error {
                code: report.code.unwrap_or(JobCode::Failed),
                error: &error,
            },
            done,
        )?;
        return Err(error);
    }
    emit(
        format,
        &Event::Done {
            path: report.path.as_deref(),
            captions: report.captions,
            zooms: report.zooms,
        },
        done,
    )
}

fn drive(
    request: AppRequest,
    ask: &mut dyn FnMut(&AppRequest) -> Result<JobReport, AskError>,
    start: &mut dyn FnMut() -> Result<(), String>,
    poll: Duration,
    patience: Duration,
    progress: &mut dyn FnMut(&JobReport) -> Result<(), String>,
) -> Result<JobReport, String> {
    let mut request = request;
    let mut began = false;
    let mut started = false;
    let mut shown = None;
    let mut answered = Instant::now();
    loop {
        match ask(&request) {
            Ok(report) if report.state != JobState::Running => return Ok(report),
            Ok(report) => {
                answered = Instant::now();
                if !began {
                    began = true;
                    request = AppRequest::Job { id: report.id };
                }
                let step = (
                    report.step.clone(),
                    report.percent.map(|percent| percent / PERCENT_STEP),
                );
                if step != (None, None) && shown.as_ref() != Some(&step) {
                    progress(&report)?;
                    shown = Some(step);
                }
            }
            Err(AskError::NotRunning) if began => {
                return Ok(JobReport::failed(
                    0,
                    JobCode::Unreachable,
                    "FrameEver closed before it finished",
                ));
            }
            Err(AskError::NotRunning) if !started => {
                if let Err(error) = start() {
                    return Ok(JobReport::failed(0, JobCode::Unreachable, error));
                }
                started = true;
                answered = Instant::now();
            }
            Err(AskError::NoAnswer) if !began => {
                return Ok(JobReport::failed(
                    0,
                    JobCode::Unreachable,
                    "FrameEver did not answer. It may be an older version: run `frameever update`, then try again",
                ));
            }
            Err(_) if answered.elapsed() > patience => {
                return Ok(JobReport::failed(
                    0,
                    JobCode::Unreachable,
                    "FrameEver did not answer. Open FrameEver, then try again",
                ));
            }
            Err(_) => {}
        }
        std::thread::sleep(poll);
    }
}

fn emit(format: OutputFormat, event: &Event<'_>, done: &str) -> Result<(), String> {
    if format == OutputFormat::Json {
        return write_json_line(event);
    }
    match event {
        Event::Progress { step, percent } => {
            let step = step.unwrap_or("working");
            match percent {
                Some(percent) => eprintln!("{step}: {percent}%"),
                None => eprintln!("{step}"),
            }
        }
        Event::Done {
            path,
            captions,
            zooms,
        } => {
            let count = captions
                .map(|captions| format!(" ({captions} captions)"))
                .or_else(|| zooms.map(|zooms| format!(" ({zooms} zooms)")))
                .unwrap_or_default();
            match path {
                Some(path) => println!("{done}{count}: {}", path.display()),
                None => println!("{done}{count}"),
            }
        }
        Event::Error { .. } => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive_with(
        replies: Vec<Result<JobReport, AskError>>,
    ) -> (JobReport, Vec<AppRequest>, usize, Vec<Option<u8>>) {
        let mut replies = replies.into_iter();
        let mut asked = Vec::new();
        let mut starts = 0;
        let mut shown = Vec::new();
        let report = drive(
            AppRequest::Delete {
                project: "a.ever".into(),
            },
            &mut |request| {
                asked.push(request.clone());
                replies.next().unwrap()
            },
            &mut || {
                starts += 1;
                Ok(())
            },
            Duration::ZERO,
            Duration::from_secs(5),
            &mut |report| {
                shown.push(report.percent);
                Ok(())
            },
        )
        .unwrap();
        (report, asked, starts, shown)
    }

    fn at(percent: u8) -> Result<JobReport, AskError> {
        Ok(JobReport {
            percent: Some(percent),
            ..JobReport::running(7)
        })
    }

    #[test]
    fn a_job_is_asked_for_once_and_then_followed_by_its_id() {
        let (report, asked, starts, shown) = drive_with(vec![
            Err(AskError::NotRunning),
            Err(AskError::NotRunning),
            at(1),
            Err(AskError::NoAnswer),
            at(4),
            at(55),
            Ok(JobReport::done(7, Some("b.ever".into()))),
        ]);
        assert_eq!(report.path.as_deref(), Some(Path::new("b.ever")));
        assert_eq!(starts, 1);
        assert_eq!(shown, vec![Some(1), Some(55)]);
        assert!(
            asked[3..]
                .iter()
                .all(|request| *request == AppRequest::Job { id: 7 })
        );
    }

    #[test]
    fn an_unanswered_first_request_is_never_sent_twice() {
        let (report, asked, ..) = drive_with(vec![Err(AskError::NoAnswer)]);
        assert_eq!(report.code, Some(JobCode::Unreachable));
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn an_app_that_closes_during_the_job_is_not_started_again() {
        let (report, _, starts, _) = drive_with(vec![at(1), Err(AskError::NotRunning)]);
        assert_eq!(report.code, Some(JobCode::Unreachable));
        assert_eq!(starts, 0);
    }

    #[test]
    fn the_command_never_mistakes_itself_for_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(dir.path()).unwrap();
        let same_name = dir.join(APP_BINARY);
        std::fs::write(&same_name, b"").unwrap();
        assert_eq!(app_beside(&same_name), None);
        assert_eq!(app_beside(&dir.join("frameever-cli")), Some(same_name));
    }
}
