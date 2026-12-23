use std::path::PathBuf;

use clap::{Args, ValueEnum};
use serde::Serialize;

use crate::{OutputFormat, finish_json, resolve_format, write_json};

#[derive(Args)]
pub struct Open {
    #[arg(
        help = "A '.ever' recording, a screenshot project or a video file",
        required_unless_present = "settings"
    )]
    path: Option<PathBuf>,
    #[arg(
        long,
        value_enum,
        value_name = "PAGE",
        conflicts_with = "path",
        help = "Open this page of FrameEver's settings instead"
    )]
    settings: Option<SettingsPage>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Clone, Copy, Debug, ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
enum SettingsPage {
    General,
    Recording,
    Studio,
    Instant,
    Editing,
    Storage,
    Hotkeys,
    Automations,
    Advanced,
    About,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Opened {
    requested: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<SettingsPage>,
}

impl Open {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        finish_json(format, open(self.path, self.settings, format))
    }
}

fn open(
    path: Option<PathBuf>,
    settings: Option<SettingsPage>,
    format: OutputFormat,
) -> Result<(), String> {
    let path = path
        .map(|path| {
            if !path.exists() {
                return Err(format!("{} does not exist", path.display()));
            }
            std::path::absolute(&path).map_err(|error| error.to_string())
        })
        .transpose()?;
    let (url, shown) = match (&path, settings) {
        (Some(path), _) => (open_url(path)?, path.display().to_string()),
        (None, Some(page)) => (
            action_url(&serde_json::json!({ "open_settings": { "page": page } })),
            "its settings".to_string(),
        ),
        (None, None) => return Err("Nothing to open".to_string()),
    };
    crate::automation::open_path_or_url(&url)?;
    match format {
        OutputFormat::Json => write_json(&Opened {
            requested: true,
            path,
            settings,
        }),
        OutputFormat::Text => {
            println!("Asked FrameEver to open {shown}");
            Ok(())
        }
    }
}

fn open_url(path: &std::path::Path) -> Result<String, String> {
    let path = path
        .to_str()
        .ok_or_else(|| "The path must be valid UTF-8".to_string())?;
    Ok(action_url(
        &serde_json::json!({ "open_editor": { "project_path": path } }),
    ))
}

fn action_url(action: &serde_json::Value) -> String {
    let encoded: String = action
        .to_string()
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    frameever_utils::brand::action_url(&encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_spaces_and_chinese_reaches_the_app_as_one_encoded_value() {
        let url = open_url(std::path::Path::new("C:\\录制 1\\a&b.ever")).unwrap();
        let value = url.split_once("value=").unwrap().1;
        assert!(
            value.chars().all(|c| c.is_ascii_alphanumeric() || c == '%'),
            "{value}"
        );
        let mut bytes = Vec::new();
        let mut rest = value.as_bytes();
        while let Some((first, tail)) = rest.split_first() {
            if *first == b'%' {
                let hex = std::str::from_utf8(&tail[..2]).unwrap();
                bytes.push(u8::from_str_radix(hex, 16).unwrap());
                rest = &tail[2..];
            } else {
                bytes.push(*first);
                rest = tail;
            }
        }
        let action: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            action["open_editor"]["project_path"],
            "C:\\录制 1\\a&b.ever"
        );
    }
}
