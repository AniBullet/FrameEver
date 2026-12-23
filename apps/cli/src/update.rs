use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use clap::Args;
use frameever_utils::update_request::{AskError, UpdateReport, UpdateRequest, UpdateState, ask};
use serde::Serialize;

use crate::{OutputFormat, resolve_format, write_json_line};

const POLL: Duration = Duration::from_millis(400);
const PERCENT_STEP: u8 = 10;
const QUIET_LAUNCH: &str = "--launched-at-login";
#[cfg(windows)]
const APP_BINARY: &str = concat!(frameever_utils::app_name!(), ".exe");
#[cfg(not(windows))]
const APP_BINARY: &str = frameever_utils::app_name!();

#[derive(Args)]
pub struct Update {
    #[arg(
        long,
        help = "Only report whether a newer version exists; install nothing"
    )]
    check: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Event {
    Downloading {
        version: Option<String>,
        percent: Option<u8>,
    },
    UpToDate {
        current_version: String,
    },
    Available {
        current_version: String,
        version: Option<String>,
    },
    Installing {
        current_version: String,
        version: Option<String>,
    },
    Error {
        code: Code,
        error: String,
    },
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Code {
    Unreachable,
    Busy,
    Unsaved,
    Failed,
}

#[derive(Debug, PartialEq, Eq)]
struct Failure {
    code: Code,
    message: String,
}

fn failure(code: Code, message: impl Into<String>) -> Failure {
    Failure {
        code,
        message: message.into(),
    }
}

struct Limits {
    poll: Duration,
    answer: Duration,
    check: Duration,
    handover: Duration,
    settle: Duration,
}

const LIMITS: Limits = Limits {
    poll: POLL,
    answer: Duration::from_secs(45),
    check: Duration::from_secs(120),
    handover: Duration::from_secs(8),
    settle: Duration::from_secs(3),
};

trait App {
    fn ask(&mut self, request: UpdateRequest) -> Result<UpdateReport, AskError>;
    fn start(&mut self) -> Result<(), String>;
    fn command_line_work(&mut self) -> bool;
}

struct Desktop {
    app_data: PathBuf,
}

impl App for Desktop {
    fn ask(&mut self, request: UpdateRequest) -> Result<UpdateReport, AskError> {
        ask(&self.app_data, request)
    }

    fn start(&mut self) -> Result<(), String> {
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

    fn command_line_work(&mut self) -> bool {
        std::env::current_exe().is_ok_and(|exe| another_process_runs(&exe))
    }
}

fn app_beside(exe: &Path) -> Option<PathBuf> {
    let app = std::fs::canonicalize(exe.with_file_name(APP_BINARY)).ok()?;
    (app.is_file() && app != exe).then_some(app)
}

fn another_process_runs(exe: &Path) -> bool {
    let own = sysinfo::get_current_pid().ok();
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always),
    );
    system.processes().iter().any(|(pid, process)| {
        Some(*pid) != own
            && process.thread_kind().is_none()
            && process
                .exe()
                .is_some_and(|path| std::fs::canonicalize(path).is_ok_and(|path| path == exe))
    })
}

impl Update {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let mut app = Desktop {
            app_data: frameever_utils::storage::app_data_dir(),
        };
        let mut show = |event: &Event| emit(format, event);
        match drive(&mut app, self.check, &LIMITS, &mut show) {
            Ok(event) => show(&event),
            Err(Failure { code, message }) => {
                if format == OutputFormat::Json {
                    show(&Event::Error {
                        code,
                        error: message.clone(),
                    })?;
                }
                Err(message)
            }
        }
    }
}

fn drive(
    app: &mut dyn App,
    check_only: bool,
    limits: &Limits,
    show: &mut dyn FnMut(&Event) -> Result<(), String>,
) -> Result<Event, Failure> {
    let mut checked = false;
    let mut started = false;
    let mut handover: Option<(Instant, Event)> = None;
    let mut shown = None;
    let began = Instant::now();
    let mut answered = Instant::now();

    loop {
        let request = if checked {
            UpdateRequest::Status
        } else {
            UpdateRequest::Check
        };
        let report = match app.ask(request) {
            Ok(report) => report,
            Err(error) => {
                if let Some((_, event)) = handover {
                    return Ok(event);
                }
                if error == AskError::NotRunning && !started {
                    app.start()
                        .map_err(|error| failure(Code::Unreachable, error))?;
                    started = true;
                    checked = false;
                    answered = Instant::now();
                } else if answered.elapsed() > limits.answer {
                    return Err(failure(
                        Code::Unreachable,
                        "FrameEver did not answer. Open FrameEver, then try again",
                    ));
                }
                std::thread::sleep(limits.poll);
                continue;
            }
        };
        answered = Instant::now();
        checked = true;

        if let Some((since, event)) = &handover
            && matches!(
                report.state,
                UpdateState::Installing | UpdateState::Installed
            )
        {
            if since.elapsed() > limits.handover {
                return Ok(event.clone());
            }
            std::thread::sleep(limits.poll);
            continue;
        }

        match report.state {
            UpdateState::Idle | UpdateState::Checking => {
                if began.elapsed() > limits.check {
                    return Err(failure(
                        Code::Failed,
                        "Checking for updates took too long. Try again later",
                    ));
                }
                checked = report.state == UpdateState::Checking;
            }
            UpdateState::UpToDate => {
                return Ok(Event::UpToDate {
                    current_version: report.current_version,
                });
            }
            UpdateState::Failed => {
                return Err(failure(
                    Code::Failed,
                    report
                        .error
                        .unwrap_or_else(|| "The update failed".to_string()),
                ));
            }
            _ if check_only => {
                return Ok(Event::Available {
                    current_version: report.current_version,
                    version: report.version,
                });
            }
            UpdateState::Available => {
                let _ = app.ask(UpdateRequest::Download);
            }
            UpdateState::Downloading => {
                let step = report.percent.map(|percent| percent / PERCENT_STEP);
                if shown != Some(step) {
                    shown = Some(step);
                    show(&Event::Downloading {
                        version: report.version,
                        percent: report.percent,
                    })
                    .map_err(|error| failure(Code::Failed, error))?;
                }
            }
            UpdateState::Ready | UpdateState::Installed => {
                if report.busy || command_line_stays_busy(app, limits.settle) {
                    return Err(failure(
                        Code::Busy,
                        "The update is downloaded, but a recording, export, import or transcription is still running. Run `frameever update` again when it ends",
                    ));
                }
                let event = Event::Installing {
                    current_version: report.current_version,
                    version: report.version,
                };
                let reply = app.ask(UpdateRequest::Install);
                if let Ok(UpdateReport {
                    state: UpdateState::Ready | UpdateState::Installed,
                    error: Some(error),
                    ..
                }) = reply
                {
                    return Err(failure(Code::Unsaved, error));
                }
                if !matches!(&reply, Ok(report) if report.state == UpdateState::Ready) {
                    handover = Some((Instant::now(), event));
                }
            }
            UpdateState::Installing => {
                handover = Some((
                    Instant::now(),
                    Event::Installing {
                        current_version: report.current_version,
                        version: report.version,
                    },
                ));
            }
        }
        std::thread::sleep(limits.poll);
    }
}

fn command_line_stays_busy(app: &mut dyn App, settle: Duration) -> bool {
    app.command_line_work() && {
        std::thread::sleep(settle);
        app.command_line_work()
    }
}

fn emit(format: OutputFormat, event: &Event) -> Result<(), String> {
    if format == OutputFormat::Json {
        return write_json_line(event);
    }
    let named = |version: &Option<String>| version.clone().unwrap_or_else(|| "?".to_string());
    match event {
        Event::Downloading { version, percent } => match percent {
            Some(percent) => println!("Downloading {}: {percent}%", named(version)),
            None => println!("Downloading {}", named(version)),
        },
        Event::UpToDate { current_version } => {
            println!("FrameEver {current_version} is the latest version");
        }
        Event::Available {
            current_version,
            version,
        } => println!(
            "FrameEver {} is available (installed: {current_version}). Run `frameever update` to install it",
            named(version)
        ),
        Event::Installing { version, .. } => println!(
            "Installing FrameEver {}. FrameEver restarts by itself; `frameever version` then shows the new version",
            named(version)
        ),
        Event::Error { .. } => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const QUICK: Limits = Limits {
        poll: Duration::ZERO,
        answer: Duration::from_millis(50),
        check: Duration::from_millis(50),
        handover: Duration::from_millis(50),
        settle: Duration::ZERO,
    };

    struct Script {
        states: VecDeque<Result<UpdateReport, AskError>>,
        asked: Vec<UpdateRequest>,
        starts: usize,
        command_line_work: usize,
        install: Result<UpdateReport, AskError>,
    }

    fn at(state: UpdateState) -> UpdateReport {
        UpdateReport {
            current_version: "1.0.0".into(),
            state,
            version: matches!(
                state,
                UpdateState::Available
                    | UpdateState::Downloading
                    | UpdateState::Ready
                    | UpdateState::Installing
            )
            .then(|| "1.1.0".into()),
            percent: None,
            busy: false,
            error: None,
        }
    }

    impl Script {
        fn new(states: impl IntoIterator<Item = Result<UpdateReport, AskError>>) -> Self {
            Self {
                states: states.into_iter().collect(),
                asked: Vec::new(),
                starts: 0,
                command_line_work: 0,
                install: Ok(at(UpdateState::Installing)),
            }
        }

        fn run(&mut self, check_only: bool) -> (Result<Event, Failure>, Vec<Event>) {
            let mut events = Vec::new();
            let result = drive(self, check_only, &QUICK, &mut |event| {
                events.push(event.clone());
                Ok(())
            });
            (result, events)
        }
    }

    impl App for Script {
        fn ask(&mut self, request: UpdateRequest) -> Result<UpdateReport, AskError> {
            self.asked.push(request);
            match request {
                UpdateRequest::Download => Ok(at(UpdateState::Downloading)),
                UpdateRequest::Install => self.install.clone(),
                _ => self.states.pop_front().unwrap_or(Err(AskError::NotRunning)),
            }
        }

        fn start(&mut self) -> Result<(), String> {
            self.starts += 1;
            Ok(())
        }

        fn command_line_work(&mut self) -> bool {
            let busy = self.command_line_work > 0;
            self.command_line_work = self.command_line_work.saturating_sub(1);
            busy
        }
    }

    fn installing() -> Event {
        Event::Installing {
            current_version: "1.0.0".into(),
            version: Some("1.1.0".into()),
        }
    }

    #[test]
    fn an_update_downloads_and_installs_without_anyone_clicking() {
        let mut app = Script::new([
            Ok(at(UpdateState::Checking)),
            Ok(at(UpdateState::Available)),
            Ok(UpdateReport {
                percent: Some(4),
                ..at(UpdateState::Downloading)
            }),
            Ok(UpdateReport {
                percent: Some(9),
                ..at(UpdateState::Downloading)
            }),
            Ok(UpdateReport {
                percent: Some(60),
                ..at(UpdateState::Downloading)
            }),
            Ok(at(UpdateState::Ready)),
            Ok(at(UpdateState::Installing)),
        ]);
        let (result, events) = app.run(false);
        assert_eq!(result, Ok(installing()));
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(app.asked[0], UpdateRequest::Check);
        assert!(app.asked.contains(&UpdateRequest::Download));
        assert!(app.asked.contains(&UpdateRequest::Install));
        assert_eq!(app.starts, 0);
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

    #[test]
    fn checking_never_downloads_or_installs() {
        for state in [UpdateState::Available, UpdateState::Ready] {
            let mut app = Script::new([Ok(at(UpdateState::Checking)), Ok(at(state))]);
            assert_eq!(
                app.run(true).0,
                Ok(Event::Available {
                    current_version: "1.0.0".into(),
                    version: Some("1.1.0".into()),
                })
            );
            assert!(
                app.asked
                    .iter()
                    .all(|request| matches!(request, UpdateRequest::Check | UpdateRequest::Status))
            );
        }
    }

    #[test]
    fn a_closed_app_is_started_once_and_then_asked_to_check() {
        let mut app = Script::new([
            Err(AskError::NotRunning),
            Err(AskError::NotRunning),
            Err(AskError::NoAnswer),
            Ok(at(UpdateState::UpToDate)),
        ]);
        assert_eq!(
            app.run(false).0,
            Ok(Event::UpToDate {
                current_version: "1.0.0".into(),
            })
        );
        assert_eq!(app.starts, 1);
        assert_eq!(app.asked, [UpdateRequest::Check; 4]);
    }

    #[test]
    fn running_work_in_the_app_or_the_command_line_is_never_interrupted() {
        for command_line_work in [false, true] {
            let mut app = Script::new([Ok(UpdateReport {
                busy: !command_line_work,
                ..at(UpdateState::Ready)
            })]);
            app.command_line_work = if command_line_work { usize::MAX } else { 0 };
            assert_eq!(app.run(false).0.unwrap_err().code, Code::Busy);
            assert!(!app.asked.contains(&UpdateRequest::Install));
        }
    }

    #[test]
    fn a_command_that_ends_in_a_moment_does_not_block_the_update() {
        let mut app = Script::new([Ok(at(UpdateState::Ready))]);
        app.command_line_work = 1;
        assert_eq!(app.run(false).0, Ok(installing()));
    }

    #[test]
    fn unsaved_edits_and_failures_are_reported() {
        let mut app = Script::new([Ok(at(UpdateState::Ready))]);
        app.install = Ok(UpdateReport {
            error: Some("disk full".into()),
            ..at(UpdateState::Ready)
        });
        assert_eq!(app.run(false).0, Err(failure(Code::Unsaved, "disk full")));

        let mut app = Script::new([Ok(UpdateReport {
            error: Some("offline".into()),
            ..at(UpdateState::Failed)
        })]);
        assert_eq!(app.run(false).0, Err(failure(Code::Failed, "offline")));
    }

    #[test]
    fn an_install_that_fails_to_start_is_not_reported_as_installing() {
        let mut app = Script::new([
            Ok(at(UpdateState::Ready)),
            Ok(at(UpdateState::Installing)),
            Ok(UpdateReport {
                error: Some("blocked".into()),
                ..at(UpdateState::Failed)
            }),
        ]);
        assert_eq!(app.run(false).0, Err(failure(Code::Failed, "blocked")));
    }

    #[test]
    fn an_app_that_never_answers_ends_the_command() {
        let mut app = Script::new([]);
        assert_eq!(app.run(false).0.unwrap_err().code, Code::Unreachable);
        assert_eq!(app.starts, 1);
    }
}
