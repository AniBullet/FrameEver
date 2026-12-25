use std::path::{Path, PathBuf};

use clap::Args;
use frameever_utils::storage::{change_settings, settings_file};
use serde::Serialize;
use serde_json::{Map, Value, json};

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

#[derive(Args)]
pub struct SavePreset {
    #[arg(help = "The '.ever' project whose look becomes the preset")]
    pub project_path: PathBuf,
    #[arg(long, help = "Name of the preset")]
    pub name: String,
    #[arg(long, help = "Replace the preset that already has this name")]
    pub replace: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Args)]
pub struct NamedPreset {
    #[arg(help = "Name of the preset, as `frameever presets list` shows it")]
    pub name: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Args)]
pub struct RenamePreset {
    #[arg(help = "Name of the preset, as `frameever presets list` shows it")]
    pub name: String,
    #[arg(help = "The new name")]
    pub new_name: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Args)]
pub struct DefaultPreset {
    #[arg(
        required_unless_present = "none",
        conflicts_with = "none",
        help = "Name of the preset new recordings start with"
    )]
    pub name: Option<String>,
    #[arg(long, help = "Start new recordings without a preset")]
    pub none: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

struct Catalogue {
    presets: Vec<Value>,
    default: Option<usize>,
}

impl Catalogue {
    fn read(store: &Map<String, Value>) -> Result<Self, String> {
        let section = store.get("presets");
        let presets = match section.and_then(|section| section.get("presets")) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(presets)) => presets.clone(),
            Some(_) => return Err("The saved presets could not be read".to_string()),
        };
        let default = section
            .and_then(|section| section.get("default"))
            .and_then(Value::as_u64)
            .map(|index| index as usize)
            .filter(|index| *index < presets.len());
        Ok(Self { presets, default })
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.presets
            .iter()
            .position(|preset| preset.get("name").and_then(Value::as_str) == Some(name))
    }

    fn find(&self, name: &str) -> Result<usize, String> {
        self.position(name).ok_or_else(|| missing(name))
    }

    fn save(&mut self, name: &str, config: Value, replace: bool) -> Result<(), String> {
        let name = free_text(name)?;
        let preset = json!({ "name": name, "config": config });
        match self.position(name) {
            Some(index) if replace => self.presets[index] = preset,
            Some(_) => {
                return Err(format!(
                    "There is already a preset '{name}'. Add --replace to replace it"
                ));
            }
            None => self.presets.push(preset),
        }
        Ok(())
    }

    fn rename(&mut self, name: &str, new_name: &str) -> Result<(), String> {
        let index = self.find(name)?;
        let new_name = free_text(new_name)?;
        if self.position(new_name).is_some_and(|other| other != index) {
            return Err(format!("There is already a preset '{new_name}'"));
        }
        self.presets[index]["name"] = new_name.into();
        Ok(())
    }

    fn delete(&mut self, name: &str) -> Result<(), String> {
        let index = self.find(name)?;
        self.presets.remove(index);
        self.default = match self.default {
            Some(default) if default == index => (!self.presets.is_empty()).then_some(0),
            Some(default) if default > index => Some(default - 1),
            default => default,
        };
        Ok(())
    }

    fn write(self, store: &mut Map<String, Value>) {
        let entry = store.entry("presets").or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        entry["presets"] = Value::Array(self.presets);
        entry["default"] = json!(self.default);
    }
}

fn free_text(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("The preset needs a name".to_string());
    }
    Ok(name)
}

fn missing(name: &str) -> String {
    format!("Preset '{name}' not found. See `frameever presets list`")
}

fn change(
    done: &str,
    format: OutputFormat,
    edit: impl FnOnce(&mut Catalogue) -> Result<(), String>,
) -> Result<(), String> {
    change_settings(&settings_file(), |store| {
        let mut catalogue = Catalogue::read(store)?;
        edit(&mut catalogue)?;
        catalogue.write(store);
        Ok(())
    })?;
    match format {
        OutputFormat::Json => write_json(&json!({ "ok": true })),
        OutputFormat::Text => {
            println!("{done}");
            Ok(())
        }
    }
}

impl SavePreset {
    pub fn run(self, format: OutputFormat) -> Result<(), String> {
        let look = frameever_project::RecordingMeta::load_for_project(&self.project_path)
            .map_err(|error| format!("Failed to load recording meta: {error}"))?
            .project_config()
            .to_saved_preset();
        change("Preset saved", format, |presets| {
            presets.save(&self.name, look, self.replace)
        })
    }
}

impl RenamePreset {
    pub fn run(self, format: OutputFormat) -> Result<(), String> {
        change("Preset renamed", format, |presets| {
            presets.rename(&self.name, &self.new_name)
        })
    }
}

impl NamedPreset {
    pub fn delete(self, format: OutputFormat) -> Result<(), String> {
        change("Preset deleted", format, |presets| {
            presets.delete(&self.name)
        })
    }
}

impl DefaultPreset {
    pub fn run(self, format: OutputFormat) -> Result<(), String> {
        change("Default preset changed", format, |presets| {
            presets.default = match &self.name {
                Some(name) => Some(presets.find(name)?),
                None => None,
            };
            Ok(())
        })
    }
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

pub(crate) fn config(name: &str) -> Result<Value, String> {
    let store = crate::automation::load_desktop_store_value().unwrap_or_default();
    entries(&store)
        .iter()
        .find(|preset| preset.get("name").and_then(Value::as_str) == Some(name))
        .ok_or_else(|| missing(name))?
        .get("config")
        .cloned()
        .ok_or_else(|| "Preset has no config".to_string())
}

pub fn list(format: OutputFormat) -> Result<(), String> {
    let store = crate::automation::load_desktop_store_value().unwrap_or_default();
    let rows = rows(&store);
    match format {
        OutputFormat::Json => write_json(&rows),
        OutputFormat::Text => {
            if rows.is_empty() {
                println!(
                    "No presets. Save one with `frameever presets save` or from the Presets menu in the FrameEver editor."
                );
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
    frameever_project::ProjectConfiguration::apply_saved_preset(project_path, &preset)?;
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
    fn preset_changes_keep_the_default_on_its_preset() {
        let mut store = json!({
            "general_settings": { "theme": "dark" },
            "presets": { "default": 1, "presets": [
                { "name": "A", "config": {}, "later": 1 },
                { "name": "B", "config": {} }
            ]}
        })
        .as_object()
        .unwrap()
        .clone();
        let mut presets = Catalogue::read(&store).unwrap();
        assert!(presets.save("A", json!({}), false).is_err());
        assert!(presets.save(" ", json!({}), false).is_err());
        assert!(presets.save(" A ", json!({}), false).is_err());
        assert!(presets.rename("A", " B ").is_err());
        assert!(presets.rename("A", "B").is_err());
        presets.save("C", json!({ "x": 1 }), false).unwrap();
        presets.rename("B", "B2").unwrap();
        presets.save("C", json!({ "x": 2 }), true).unwrap();
        assert_eq!(presets.presets[0]["later"], 1);
        presets.delete("A").unwrap();
        presets.write(&mut store);
        assert_eq!(store["general_settings"]["theme"], "dark");
        assert_eq!(
            store["presets"],
            json!({ "default": 0, "presets": [
                { "name": "B2", "config": {} },
                { "name": "C", "config": { "x": 2 } }
            ]})
        );
        let mut presets = Catalogue::read(&store).unwrap();
        presets.delete("B2").unwrap();
        presets.delete("C").unwrap();
        assert_eq!(presets.default, None);
        assert!(presets.delete("C").is_err());
    }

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
