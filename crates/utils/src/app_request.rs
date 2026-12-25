use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::update_request::{AskError, send};

pub const CODE: u32 = u32::MAX - 32;
pub const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "request",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AppRequest {
    EditorOpen {
        project: PathBuf,
    },
    Rename {
        project: PathBuf,
        name: String,
    },
    Delete {
        project: PathBuf,
    },
    Import {
        file: PathBuf,
    },
    Captions {
        project: PathBuf,
        language: Option<String>,
        model: Option<String>,
    },
    AutoZoom {
        project: PathBuf,
    },
    AddMedia {
        project: PathBuf,
        media: Media,
        start_ms: Option<u64>,
        end_ms: Option<u64>,
    },
    ExportScreenshot {
        project: PathBuf,
        output: PathBuf,
    },
    Job {
        id: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Media {
    Music(PathBuf),
    LibraryMusic(String),
    Image(PathBuf),
    Background(PathBuf),
    CameraPicture(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobCode {
    NotFound,
    InUse,
    OpenInEditor,
    NoSpeech,
    Unreachable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobReport {
    pub id: u64,
    pub state: JobState,
    pub step: Option<String>,
    pub percent: Option<u8>,
    pub path: Option<PathBuf>,
    pub captions: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zooms: Option<usize>,
    pub open: bool,
    pub code: Option<JobCode>,
    pub error: Option<String>,
}

impl JobReport {
    pub fn running(id: u64) -> Self {
        Self {
            id,
            state: JobState::Running,
            step: None,
            percent: None,
            path: None,
            captions: None,
            zooms: None,
            open: false,
            code: None,
            error: None,
        }
    }

    pub fn done(id: u64, path: Option<PathBuf>) -> Self {
        Self {
            state: JobState::Done,
            path,
            ..Self::running(id)
        }
    }

    pub fn failed(id: u64, code: JobCode, error: impl Into<String>) -> Self {
        Self {
            state: JobState::Failed,
            code: Some(code),
            error: Some(error.into()),
            ..Self::running(id)
        }
    }
}

pub fn ask(app_data: &Path, request: &AppRequest) -> Result<JobReport, AskError> {
    let body = serde_json::to_vec(request).map_err(|_| AskError::NoAnswer)?;
    let mut framed = (body.len() as u32).to_be_bytes().to_vec();
    framed.extend_from_slice(&body);
    serde_json::from_slice(&send(app_data, CODE, &framed)?).map_err(|_| AskError::NoAnswer)
}

pub fn read(reader: &mut impl std::io::Read) -> std::io::Result<AppRequest> {
    let invalid =
        |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_string());
    let mut size = [0_u8; 4];
    reader.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > MAX_BYTES {
        return Err(invalid("invalid app request size"));
    }
    let mut body = vec![0_u8; size];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|_| invalid("invalid app request"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_request::UpdateRequest;

    #[test]
    fn requests_keep_clear_of_the_update_codes_and_survive_the_wire() {
        assert_eq!(UpdateRequest::from_code(CODE), None);
        let request = AppRequest::Captions {
            project: PathBuf::from("C:\\录制\\a b.ever"),
            language: Some("zh".into()),
            model: None,
        };
        let body = serde_json::to_vec(&request).unwrap();
        let mut framed = (body.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(&body);
        assert_eq!(read(&mut framed.as_slice()).unwrap(), request);
    }

    #[test]
    fn oversized_empty_and_unknown_requests_are_refused() {
        for size in [0, MAX_BYTES as u32 + 1] {
            assert!(read(&mut size.to_be_bytes().as_slice()).is_err());
        }
        let body = br#"{"request":"readTranscript"}"#;
        let mut framed = (body.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(body);
        assert!(read(&mut framed.as_slice()).is_err());
    }
}
