//! On-disk bookkeeping for detached recordings started with `frameever record start --detach`.
//!
//! A detached recording runs in a re-exec'd worker process. The worker writes a `<id>.json` session
//! file describing the live recording; `frameever record stop` requests a stop by creating a `<id>.stop`
//! file (which the worker polls for, so it works on Windows where there is no SIGTERM) and waits for
//! the worker to flip the session status. `frameever record status` lists these files.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use frameever_recording::screen_capture::frame_accounting::ScreenFrameTotals;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Recording,
    Paused,
    Saving,
    Stopped,
    Error,
}

impl SessionStatus {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Stopped | Self::Error)
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub recording_id: String,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid_started_at: Option<u64>,
    pub path: PathBuf,
    pub status: SessionStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_meta_exists: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<StopReason>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub storage_low: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_frames: Option<SessionFrames>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_audio: Option<frameever_recording::screen_capture::AppAudioStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionFrames {
    displayed: u64,
    delivered: u64,
    handed_to_encoder: u64,
    written: u64,
    lost_in_capture: u64,
    lost_before_encoder: u64,
    lost_in_encoder: u64,
}

impl From<ScreenFrameTotals> for SessionFrames {
    fn from(totals: ScreenFrameTotals) -> Self {
        Self {
            displayed: totals.displayed,
            delivered: totals.delivered,
            handed_to_encoder: totals.handed_to_encoder,
            written: totals.written,
            lost_in_capture: totals.lost_in_capture,
            lost_before_encoder: totals.lost_before_encoder,
            lost_in_encoder: totals.lost_in_encoder,
        }
    }
}

impl From<SessionFrames> for ScreenFrameTotals {
    fn from(frames: SessionFrames) -> Self {
        Self {
            displayed: frames.displayed,
            delivered: frames.delivered,
            handed_to_encoder: frames.handed_to_encoder,
            written: frames.written,
            lost_in_capture: frames.lost_in_capture,
            lost_before_encoder: frames.lost_before_encoder,
            lost_in_encoder: frames.lost_in_encoder,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    LowStorage,
    CaptureFailed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    StillFinishing,
}

pub fn now_unix() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

pub fn sessions_dir() -> Result<PathBuf, String> {
    dirs::home_dir()
        .ok_or_else(|| "Could not determine home directory".to_string())
        .map(|home| home.join(".frameever").join("sessions"))
}

pub fn session_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.json")))
}

pub fn stop_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.stop")))
}

pub fn pause_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.pause")))
}

pub fn marks_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.marks")))
}

pub fn discard_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.discard")))
}

pub fn log_file(id: &str) -> Result<PathBuf, String> {
    Ok(sessions_dir()?.join(format!("{id}.log")))
}

pub fn write_session(session: &Session) -> Result<(), String> {
    let dir = sessions_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create sessions dir: {e}"))?;
    let path = session_file(&session.recording_id)?;
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_vec_pretty(session).map_err(|e| e.to_string())?;
    // Write to a temp file then rename so a concurrent `stop`/`status` never reads a half-written file.
    std::fs::write(&tmp, body).map_err(|e| format!("Could not write session file: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("Could not finalize session file: {e}"))
}

pub fn read_session(id: &str) -> Result<Session, String> {
    let path = session_file(id)?;
    let body = std::fs::read(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("No recording session found with id '{id}'"),
        _ => format!("Could not read session file: {e}"),
    })?;
    serde_json::from_slice(&body).map_err(|e| format!("Corrupt session file for '{id}': {e}"))
}

pub fn list_sessions() -> Result<Vec<Session>, String> {
    let dir = sessions_dir()?;
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut sessions: Vec<Session> = std::fs::read_dir(&dir)
        .map_err(|e| format!("Could not read sessions dir: {e}"))?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()?.to_str()? != "json" {
                return None;
            }
            serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
        })
        .collect();
    sessions.sort_by(|a, b| b.started_at.cmp(&a.started_at));
    Ok(sessions)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mark {
    pub at_ms: u64,
    pub name: Option<String>,
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

pub fn add_mark(id: &str, mark: &Mark) -> Result<(), String> {
    use std::io::Write as _;

    let mut line = serde_json::to_vec(mark).map_err(|e| e.to_string())?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(marks_file(id)?)
        .and_then(|mut file| file.write_all(&line))
        .map_err(|e| format!("Could not add the chapter mark: {e}"))
}

pub fn marks(id: &str) -> Vec<Mark> {
    marks_file(id)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

pub fn request_discard(id: &str) -> Result<(), String> {
    std::fs::write(discard_file(id)?, b"").map_err(|e| format!("Could not request discard: {e}"))
}

pub fn discard_requested(id: &str) -> bool {
    discard_file(id).is_ok_and(|path| path.exists())
}

pub fn request_stop(id: &str) -> Result<(), String> {
    let dir = sessions_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create sessions dir: {e}"))?;
    std::fs::write(stop_file(id)?, b"").map_err(|e| format!("Could not request stop: {e}"))
}

pub fn request_pause(id: &str, pause: bool) -> Result<(), String> {
    let file = pause_file(id)?;
    let result = if pause {
        std::fs::write(&file, b"")
    } else {
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    };
    result.map_err(|e| format!("Could not ask the recording to pause or resume: {e}"))
}

pub fn pause_requested(id: &str) -> Result<bool, String> {
    Ok(pause_file(id)?.exists())
}

pub fn stop_requested(path: &Path) -> bool {
    path.exists()
}

pub fn cleanup(id: &str) {
    for path in [
        session_file(id),
        stop_file(id),
        pause_file(id),
        marks_file(id),
        discard_file(id),
        log_file(id),
    ]
    .into_iter()
    .flatten()
    {
        let _ = std::fs::remove_file(path);
    }
}

pub fn archive_log(id: &str, project_path: &Path) -> Result<Option<PathBuf>, String> {
    let source = log_file(id)?;
    if !source.exists() {
        return Ok(None);
    }
    if project_path.as_os_str().is_empty() || !project_path.is_dir() {
        return Ok(None);
    }

    let destination = project_path.join("detached-session.log");
    std::fs::copy(&source, &destination).map_err(|e| {
        format!(
            "Could not archive session log {} to {}: {e}",
            source.display(),
            destination.display()
        )
    })?;

    Ok(Some(destination))
}

impl Session {
    pub fn worker_running(&self) -> bool {
        self.pid_started_at
            .is_some_and(|started_at| process_started_at(self.pid) == Some(started_at))
    }
}

pub fn process_started_at(pid: u32) -> Option<u64> {
    let pid = sysinfo::Pid::from_u32(pid);
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[pid]),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    system.process(pid).map(sysinfo::Process::start_time)
}

#[cfg(unix)]
pub fn terminate(session: &Session) {
    if session.worker_running() {
        unsafe {
            libc::kill(session.pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

#[cfg(not(unix))]
pub fn terminate(session: &Session) {
    use windows::Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            TerminateProcess,
        },
    };

    const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;

    let Some(started_at) = session.pid_started_at else {
        return;
    };
    unsafe {
        let Ok(handle) = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            session.pid,
        ) else {
            return;
        };
        let mut created = FILETIME::default();
        let mut unused = [FILETIME::default(); 3];
        let [exited, kernel, user] = &mut unused;
        let same_worker = GetProcessTimes(handle, &mut created, exited, kernel, user).is_ok()
            && ((u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
                / 10_000_000)
                .checked_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
                == Some(started_at);
        if same_worker && let Err(error) = TerminateProcess(handle, 1) {
            tracing::warn!("Could not end recording worker {}: {error}", session.pid);
        }
        if let Err(error) = CloseHandle(handle) {
            tracing::warn!("Could not close recording worker handle: {error}");
        }
    }
}
