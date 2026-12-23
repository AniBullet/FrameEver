use std::{sync::OnceLock, time::Duration};

use frameever_utils::update_request::{UpdateReport, UpdateRequest, UpdateState};
use gpui::App;

use super::{UpdateFailure, UpdateScheduler, UpdateStatus};

const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

type Request = (UpdateRequest, flume::Sender<Option<UpdateReport>>);

fn channel() -> &'static (flume::Sender<Request>, flume::Receiver<Request>) {
    static CHANNEL: OnceLock<(flume::Sender<Request>, flume::Receiver<Request>)> = OnceLock::new();
    CHANNEL.get_or_init(flume::unbounded)
}

pub(crate) fn answer(request: UpdateRequest) -> Option<UpdateReport> {
    let (reply, replied) = flume::bounded(1);
    channel().0.send((request, reply)).ok()?;
    replied.recv_timeout(ANSWER_TIMEOUT).ok().flatten()
}

pub(crate) fn init(cx: &mut App) {
    let requests = channel().1.clone();
    cx.spawn(async move |cx| {
        while let Ok((request, reply)) = requests.recv_async().await {
            cx.update(|cx| {
                if request != UpdateRequest::Status {
                    tracing::info!(?request, "the command line asked for an update step");
                }
                if reply.send(handle(request, cx)).is_err() {
                    tracing::debug!("the command line stopped waiting for an update answer");
                }
            });
        }
    })
    .detach();
}

fn handle(request: UpdateRequest, cx: &mut App) -> Option<UpdateReport> {
    if !cx.has_global::<UpdateScheduler>() {
        return None;
    }
    let mut unsaved = None;
    match request {
        UpdateRequest::Status => {}
        UpdateRequest::Check => super::request_check(cx),
        UpdateRequest::Download => super::download(cx),
        UpdateRequest::Install => {
            if !super::work_in_flight(cx) {
                match crate::app_windows::flush_pending_editor_saves(cx) {
                    Ok(()) => super::install_and_relaunch(cx),
                    Err(error) => unsaved = Some(error),
                }
            }
        }
    }
    let busy = super::work_in_flight(cx);
    let scheduler = cx.global::<UpdateScheduler>();
    let checking = scheduler.pending.manual || scheduler.manual_in_flight;
    Some(UpdateReport {
        error: unsaved.or_else(|| failure(&scheduler.status, checking)),
        ..report(&scheduler.status, checking, busy)
    })
}

fn failure(status: &UpdateStatus, checking: bool) -> Option<String> {
    match status {
        UpdateStatus::Failed(failure) if !checking => Some(failure.message().to_string()),
        _ => None,
    }
}

fn report(status: &UpdateStatus, checking: bool, busy: bool) -> UpdateReport {
    let mut percent = None;
    let (state, version) = match status {
        UpdateStatus::Idle => (UpdateState::Idle, None),
        UpdateStatus::Checking => (UpdateState::Checking, None),
        UpdateStatus::UpToDate => (UpdateState::UpToDate, None),
        UpdateStatus::Available { release } => (UpdateState::Available, Some(&release.version)),
        UpdateStatus::Downloading { release, fraction } => {
            percent = fraction.map(|fraction| (fraction * 100.) as u8);
            (UpdateState::Downloading, Some(&release.version))
        }
        UpdateStatus::Ready { release } => (UpdateState::Ready, Some(&release.version)),
        UpdateStatus::Installing { version } => (UpdateState::Installing, Some(version)),
        UpdateStatus::Installed { version, .. } => (UpdateState::Installed, Some(version)),
        UpdateStatus::Failed(UpdateFailure::Check(_)) => (UpdateState::Failed, None),
        UpdateStatus::Failed(UpdateFailure::Download { release, .. }) => {
            (UpdateState::Failed, Some(&release.version))
        }
    };
    let state = if checking && status.accepts_check() {
        UpdateState::Checking
    } else {
        state
    };
    UpdateReport {
        current_version: super::current_version_label().to_string(),
        state,
        version: version.map(ToString::to_string),
        percent,
        busy,
        error: failure(status, checking),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installer::Release;

    fn release() -> Release {
        Release {
            version: "9.8.7".parse().unwrap(),
            url: String::new(),
            signature: String::new(),
            notes: None,
        }
    }

    #[test]
    fn a_check_that_was_just_asked_for_hides_the_previous_result() {
        let failed = UpdateStatus::Failed(UpdateFailure::Check("offline".into()));
        for stale in [
            UpdateStatus::Idle,
            UpdateStatus::UpToDate,
            UpdateStatus::Available { release: release() },
            failed.clone(),
        ] {
            let report = report(&stale, true, false);
            assert_eq!(report.state, UpdateState::Checking);
            assert_eq!(report.error, None);
        }
        let report = report(&failed, false, false);
        assert_eq!(report.state, UpdateState::Failed);
        assert_eq!(report.error.as_deref(), Some("offline"));
    }

    #[test]
    fn a_report_names_the_version_and_the_progress() {
        let report = report(
            &UpdateStatus::Downloading {
                release: release(),
                fraction: Some(0.425),
            },
            false,
            true,
        );
        assert_eq!(report.state, UpdateState::Downloading);
        assert_eq!(report.version.as_deref(), Some("9.8.7"));
        assert_eq!(report.percent, Some(42));
        assert!(report.busy);
        assert_eq!(report.current_version, env!("CARGO_PKG_VERSION"));
    }
}
