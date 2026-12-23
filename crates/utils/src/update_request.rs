use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};

pub const ENDPOINT_FILE_NAME: &str = "frameever-gpui.ipc";

const TIMEOUT: Duration = Duration::from_secs(4);
const FIRST_CODE: u32 = u32::MAX - 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateRequest {
    Status,
    Check,
    Download,
    Install,
}

impl UpdateRequest {
    pub const ALL: [Self; 4] = [Self::Status, Self::Check, Self::Download, Self::Install];

    pub fn code(self) -> u32 {
        FIRST_CODE + self as u32
    }

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|request| request.code() == code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Installing,
    Installed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateReport {
    pub current_version: String,
    pub state: UpdateState,
    pub version: Option<String>,
    pub percent: Option<u8>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskError {
    NotRunning,
    NoAnswer,
}

struct Endpoint {
    port: u16,
    secret: u64,
}

fn endpoint(app_data: &Path) -> Option<Endpoint> {
    let contents = std::fs::read_to_string(app_data.join(ENDPOINT_FILE_NAME)).ok()?;
    let mut parts = contents.trim().split(':');
    let _pid: u32 = parts.next()?.parse().ok()?;
    let port = parts.next()?.parse().ok()?;
    let secret = u64::from_str_radix(parts.next()?, 16).ok()?;
    (port != 0 && parts.next().is_none()).then_some(Endpoint { port, secret })
}

pub fn ask(app_data: &Path, request: UpdateRequest) -> Result<UpdateReport, AskError> {
    serde_json::from_slice(&send(app_data, request.code(), &[])?).map_err(|_| AskError::NoAnswer)
}

pub(crate) fn send(app_data: &Path, code: u32, body: &[u8]) -> Result<Vec<u8>, AskError> {
    let endpoint = endpoint(app_data).ok_or(AskError::NotRunning)?;
    let stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, endpoint.port).into(), TIMEOUT)
        .map_err(|_| AskError::NotRunning)?;
    exchange(stream, endpoint.secret, code, body).map_err(|_| AskError::NoAnswer)
}

fn exchange(
    mut stream: TcpStream,
    secret: u64,
    code: u32,
    body: &[u8],
) -> std::io::Result<Vec<u8>> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut message = secret.to_be_bytes().to_vec();
    message.extend_from_slice(&code.to_be_bytes());
    message.extend_from_slice(body);
    stream.write_all(&message)?;
    let mut reply = Vec::new();
    stream.take(64 * 1024).read_to_end(&mut reply)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_codes_round_trip_and_stay_clear_of_the_installer_codes() {
        for request in UpdateRequest::ALL {
            assert_eq!(UpdateRequest::from_code(request.code()), Some(request));
            assert!(request.code() < u32::MAX - 1);
        }
        assert_eq!(UpdateRequest::from_code(0), None);
        assert_eq!(UpdateRequest::from_code(u32::MAX), None);
    }

    #[test]
    fn a_missing_or_dead_endpoint_means_the_app_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            ask(dir.path(), UpdateRequest::Status),
            Err(AskError::NotRunning)
        );
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        std::fs::write(
            dir.path().join(ENDPOINT_FILE_NAME),
            format!("1:{port}:{:016x}", 7),
        )
        .unwrap();
        assert_eq!(
            ask(dir.path(), UpdateRequest::Status),
            Err(AskError::NotRunning)
        );
    }
}
