use std::path::{Path, PathBuf};

use clap::Args;
use serde::Serialize;
use serde_json::Value;

use crate::{OutputFormat, write_json};

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct PresetRow {
    name: String,
    default: bool,
}

#[derive(Args)]
pub struct ApplyPreset {
    pub project_path: PathBuf,
    #[arg(
        long,
        help = "Name of the preset, as `frameever presets list` shows it"
    )]
    pub name: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

fn rows(store: &Value) -> Vec<PresetRow> {
    let default = store
        .pointer("/presets/default")
        .and_then(Value::as_u64)
        .map(|index| index as usize);
    entries(store)
        .iter()
        .enumerate()
        .filter_map(|(index, preset)| {
            Some(PresetRow {
                name: preset.get("name")?.as_str()?.to_string(),
                default: default == Some(index),
            })
        })
        .collect()
}

fn entries(store: &Value) -> &[Value] {
    store
        .pointer("/presets/presets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub(crate) fn config(name: &str) -> Result<frameever_project::ProjectConfiguration, String> {
    let store = crate::automation::load_desktop_store_value().unwrap_or_default();
    let config = entries(&store)
        .iter()
        .find(|preset| preset.get("name").and_then(Value::as_str) == Some(name))
        .ok_or_else(|| format!("Preset '{name}' not found. See `frameever presets list`"))?
        .get("config")
        .ok_or("Preset has no config")?;
    serde_json::from_value(config.clone())
        .map_err(|error| format!("Failed to parse preset config: {error}"))
}

pub fn list(format: OutputFormat) -> Result<(), String> {
    let store = crate::automation::load_desktop_store_value().unwrap_or_default();
    let rows = rows(&store);
    match format {
        OutputFormat::Json => write_json(&rows),
        OutputFormat::Text => {
            if rows.is_empty() {
                println!("No presets. Save one from the Presets menu in the FrameEver editor.");
            }
            for row in rows {
                let default = if row.default { "  (default)" } else { "" };
                println!("{}{default}", row.name);
            }
            Ok(())
        }
    }
}

pub fn apply(project_path: &Path, name: &str, format: OutputFormat) -> Result<(), String> {
    let preset = config(name)?;
    let _project = crate::project::open_to_edit(project_path)?;
    crate::automation::apply_project_preset(project_path, preset)?;
    match format {
        OutputFormat::Json => write_json(&serde_json::json!({ "ok": true })),
        OutputFormat::Text => {
            println!("Applied {name} to {}", project_path.display());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_listed_by_name_with_the_default_marked() {
        let store = serde_json::json!({
            "presets": { "presets": [
                { "name": "Square", "config": {} },
                { "name": "演示", "config": {} }
            ], "default": 1 }
        });
        assert_eq!(
            rows(&store),
            vec![
                PresetRow {
                    name: "Square".into(),
                    default: false
                },
                PresetRow {
                    name: "演示".into(),
                    default: true
                }
            ]
        );
        assert!(rows(&serde_json::json!({})).is_empty());
    }
}
