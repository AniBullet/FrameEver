//! Project-configuration presets -- the store-backed catalogue behind the
//! editor header's Presets dropdown (`PresetsDropdown.tsx`,
//! `utils/createPresets.ts`).
//!
//! The catalogue lives under the shared Tauri store file's `presets` key --
//! `{ presets: [{ name, config }], default: number | null }` -- so presets
//! created in either app appear in both. Configs are held as raw JSON here:
//! deserializing through `ProjectConfiguration` only happens when a preset is
//! *applied*, so a preset written by a newer Tauri build with fields this
//! build has never heard of survives every rename/reorder untouched.

use frameever_project::ProjectConfiguration;
use serde_json::{Map, Value, json};

use crate::store::{set_store_setting, store_section};

#[derive(Debug, Clone, PartialEq)]
pub struct PresetEntry {
    pub name: String,
    pub config: Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PresetsStore {
    pub presets: Vec<PresetEntry>,
    pub default: Option<usize>,
}

impl PresetsStore {
    pub fn load() -> Self {
        Self::from_section(store_section("presets"))
    }

    fn from_section(section: Map<String, Value>) -> Self {
        let presets = section
            .get("presets")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        let name = entry.get("name")?.as_str()?.to_string();
                        let config = entry.get("config")?.clone();
                        Some(PresetEntry { name, config })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let default = section
            .get("default")
            .and_then(Value::as_u64)
            .map(|index| index as usize)
            .filter(|index| *index < presets.len());
        Self { presets, default }
    }

    pub fn save(&self) -> bool {
        let presets: Vec<Value> = self
            .presets
            .iter()
            .map(|entry| json!({ "name": entry.name, "config": entry.config }))
            .collect();
        let default = match self.default {
            Some(index) => json!(index),
            None => Value::Null,
        };
        set_store_setting("presets", "presets", Value::Array(presets))
            && set_store_setting("presets", "default", default)
    }

    /// `createPreset` (`createPresets.ts:30-43`).
    pub fn create(&mut self, name: String, config: Value, default: bool) {
        self.presets.push(PresetEntry { name, config });
        if default {
            self.default = Some(self.presets.len() - 1);
        }
    }

    /// `deletePreset` (`createPresets.ts:44-53`), with its exact default
    /// re-seating: deleting the default falls back to the first remaining
    /// preset, and deleting an earlier row shifts the default down by one.
    pub fn delete(&mut self, index: usize) {
        if index >= self.presets.len() {
            return;
        }
        self.presets.remove(index);
        let Some(default) = self.default else {
            return;
        };
        if index == default {
            self.default = (!self.presets.is_empty()).then_some(0);
        } else if index < default {
            self.default = Some(default - 1);
        }
    }

    pub fn set_default(&mut self, index: usize) {
        if index < self.presets.len() {
            self.default = Some(index);
        }
    }

    /// New recordings go back to Cap's own defaults.
    pub fn clear_default(&mut self) {
        self.default = None;
    }

    pub fn rename(&mut self, index: usize, name: String) {
        if let Some(entry) = self.presets.get_mut(index) {
            entry.name = name;
        }
    }

    /// `saveToPreset` (`createPresets.ts:62-72`).
    pub fn save_to(&mut self, index: usize, config: Value) {
        if let Some(entry) = self.presets.get_mut(index) {
            entry.config = config;
        }
    }

    pub fn apply_default(&self, project: &ProjectConfiguration) -> Option<ProjectConfiguration> {
        let entry = self.presets.get(self.default?)?;
        let applied = apply_preset(&entry.config, project);
        if applied.is_none() {
            tracing::warn!(preset = %entry.name, "the default preset no longer deserializes; not applied");
        }
        applied
    }
}

pub fn default_project_config(current: &ProjectConfiguration) -> ProjectConfiguration {
    let mut config = ProjectConfiguration::for_new_project();
    if config.background.padding <= f64::EPSILON {
        config.background.padding = crate::editor_sidebar::DEFAULT_BACKGROUND_PADDING;
    }
    if config.background.rounding <= f64::EPSILON {
        config.background.rounding =
            crate::editor_sidebar::default_background_rounding(config.background.padding_mode);
    }
    current.with_preset(config)
}

pub fn preset_config(project: &ProjectConfiguration) -> Value {
    let mut value = serde_json::to_value(project).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        map.insert("timeline".into(), Value::Null);
        map.insert("clips".into(), Value::Array(Vec::new()));
        map.remove("overlayOrder");
        map.remove("enhanceQuality");
        map.remove("autoZoomVersion");
        map.remove("autoZoomPending");
        map.remove("screenMotionVersion");
        map.remove("cameraPicture");
        if let Some(captions) = map.get_mut("captions").and_then(Value::as_object_mut) {
            captions.insert("segments".into(), Value::Array(Vec::new()));
            captions.remove("sourceTimed");
            if let Some(settings) = captions.get_mut("settings").and_then(Value::as_object_mut) {
                settings.remove("fillerLanguage");
            }
        }
    }
    value
}

pub fn apply_preset(
    config: &Value,
    current: &ProjectConfiguration,
) -> Option<ProjectConfiguration> {
    let mut next: ProjectConfiguration = serde_json::from_value(config.clone()).ok()?;
    if config.get("cursor").is_none() {
        next.cursor = current.cursor.clone();
    }
    Some(current.with_preset(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_never_carry_or_drop_a_camera_picture() {
        let source = ProjectConfiguration {
            camera_picture: Some("content/images/other.jpg".into()),
            ..Default::default()
        };
        let preset = preset_config(&source);
        assert!(preset.get("cameraPicture").is_none());
        let current = ProjectConfiguration {
            camera_picture: Some("content/images/mine.jpg".into()),
            ..Default::default()
        };
        let legacy = serde_json::to_value(&source).unwrap();
        for preset in [preset, legacy] {
            assert_eq!(
                apply_preset(&preset, &current)
                    .unwrap()
                    .camera_picture
                    .as_deref(),
                Some("content/images/mine.jpg")
            );
        }
        assert_eq!(
            apply_preset(&preset_config(&current), &ProjectConfiguration::default())
                .unwrap()
                .camera_picture,
            None
        );
    }

    #[test]
    fn presets_neither_save_nor_replace_the_transcript_language() {
        let mut chinese = ProjectConfiguration::default();
        chinese.captions = Some(frameever_project::CaptionsData {
            settings: frameever_project::CaptionSettings {
                filler_language: Some("zh".into()),
                size: 40,
                ..Default::default()
            },
            ..Default::default()
        });
        let preset = preset_config(&chinese);
        assert!(
            preset["captions"]["settings"]
                .get("fillerLanguage")
                .is_none()
        );

        let mut german = chinese.clone();
        german.captions.as_mut().unwrap().settings.filler_language = None;
        let mut stale = preset.clone();
        stale["captions"]["settings"]["fillerLanguage"] = json!("en");
        let applied = apply_preset(&stale, &german).unwrap();
        assert_eq!(applied.captions.unwrap().settings.filler_language, None);

        let applied = apply_preset(&preset, &chinese).unwrap();
        let settings = applied.captions.unwrap().settings;
        assert_eq!(settings.filler_language.as_deref(), Some("zh"));
        assert_eq!(settings.size, 40);
    }

    #[test]
    fn presets_neither_save_nor_replace_enhance_quality() {
        let mut on = ProjectConfiguration::default();
        on.enhance_quality = true;
        let preset = preset_config(&on);
        assert!(preset.get("enhanceQuality").is_none());
        assert!(apply_preset(&preset, &on).unwrap().enhance_quality);
        assert!(default_project_config(&on).enhance_quality);
    }

    fn store_with(names: &[&str], default: Option<usize>) -> PresetsStore {
        PresetsStore {
            presets: names
                .iter()
                .map(|name| PresetEntry {
                    name: (*name).to_string(),
                    config: json!({}),
                })
                .collect(),
            default,
        }
    }

    #[test]
    fn deleting_the_default_falls_back_to_the_first_preset() {
        let mut store = store_with(&["a", "b", "c"], Some(1));
        store.delete(1);
        assert_eq!(store.default, Some(0));
        let mut last = store_with(&["a"], Some(0));
        last.delete(0);
        assert_eq!(last.default, None);
    }

    #[test]
    fn deleting_before_the_default_shifts_it_down() {
        let mut store = store_with(&["a", "b", "c"], Some(2));
        store.delete(0);
        assert_eq!(store.default, Some(1));
        assert_eq!(store.presets[1].name, "c");
    }

    #[test]
    fn deleting_after_the_default_leaves_it_alone() {
        let mut store = store_with(&["a", "b", "c"], Some(0));
        store.delete(2);
        assert_eq!(store.default, Some(0));
    }

    #[test]
    fn creating_as_default_points_at_the_new_row() {
        let mut store = store_with(&["a"], Some(0));
        store.create("b".into(), json!({}), true);
        assert_eq!(store.default, Some(1));
        store.create("c".into(), json!({}), false);
        assert_eq!(store.default, Some(1));
    }

    #[test]
    fn a_stored_default_out_of_range_is_dropped_on_load() {
        let mut section = Map::new();
        section.insert("presets".into(), json!([{ "name": "a", "config": {} }]));
        section.insert("default".into(), json!(4));
        let store = PresetsStore::from_section(section);
        assert_eq!(store.default, None);
        assert_eq!(store.presets.len(), 1);
    }

    #[test]
    fn a_preset_config_strips_timeline_and_clips() {
        let config = preset_config(&ProjectConfiguration::default());
        assert_eq!(config["timeline"], Value::Null);
        assert_eq!(config["clips"], json!([]));
    }

    fn captioned_project(text: &str) -> ProjectConfiguration {
        serde_json::from_value(json!({
            "textSizeVersion": 1,
            "textAnimVersion": 1,
            "timeline": {
                "segments": [{ "start": 0.0, "end": 10.0, "timescale": 1.0 }],
                "zoomSegments": [],
                "captionSegments": [{ "id": "spoken", "start": 2.0, "end": 3.0, "text": text }]
            },
            "captions": {
                "segments": [{ "id": "spoken", "start": 2.0, "end": 3.0, "text": text }],
                "settings": { "enabled": true, "size": 32 }
            }
        }))
        .unwrap()
    }

    #[test]
    fn a_preset_without_cursor_settings_leaves_the_new_project_cursor_alone() {
        let fresh = default_project_config(&ProjectConfiguration::default());
        assert_eq!(
            fresh.cursor.follow,
            frameever_project::CursorFollow::Trailing
        );
        let mut config = preset_config(&ProjectConfiguration::default());
        config.as_object_mut().unwrap().remove("cursor");
        let applied = apply_preset(&config, &fresh).expect("preset deserializes");
        assert_eq!(
            serde_json::to_value(&applied.cursor).unwrap(),
            serde_json::to_value(&fresh.cursor).unwrap()
        );

        let saved = preset_config(&ProjectConfiguration::default());
        let applied = apply_preset(&saved, &fresh).expect("preset deserializes");
        assert_eq!(
            applied.cursor.follow,
            frameever_project::CursorFollow::OnPointer
        );
        assert_eq!(applied.cursor.size, 100);
    }

    #[test]
    fn a_preset_never_carries_the_screen_motion_version() {
        let fresh = ProjectConfiguration::for_new_project();
        assert_eq!(fresh.screen_motion_version, 1);
        assert!(preset_config(&fresh).get("screenMotionVersion").is_none());
        let saved = ProjectConfiguration::default();
        let applied = apply_preset(&preset_config(&fresh), &saved).unwrap();
        assert_eq!(applied.screen_motion_version, 0);
    }

    #[test]
    fn a_preset_carries_caption_styling_and_never_caption_text() {
        let saved = preset_config(&captioned_project("From another recording"));
        assert_eq!(saved["captions"]["segments"], json!([]));
        assert_eq!(saved["captions"]["settings"]["size"], json!(32));
    }

    #[test]
    fn applying_a_preset_keeps_the_captions_and_text_versions_of_the_project() {
        let saved = preset_config(&captioned_project("From another recording"));
        let current = captioned_project("Current recording");

        let applied = apply_preset(&saved, &current).expect("preset deserializes");
        let captions = applied.captions.as_ref().expect("captions stay");
        assert_eq!(captions.segments[0].text, "Current recording");
        assert_eq!(applied.text_size_version, current.text_size_version);
        assert_eq!(applied.text_anim_version, current.text_anim_version);

        let reset = default_project_config(&current);
        let captions = reset.captions.as_ref().expect("captions stay");
        assert_eq!(captions.segments[0].text, "Current recording");
    }

    #[test]
    fn applying_keeps_the_current_timeline_clips_and_layer_order() {
        let current = ProjectConfiguration {
            timeline: Some(frameever_project::TimelineConfiguration {
                segments: Vec::new(),
                transitions: Vec::new(),
                zoom_segments: Vec::new(),
                scene_segments: Vec::new(),
                mask_segments: Vec::new(),
                text_segments: Vec::new(),
                caption_segments: Vec::new(),
                keyboard_segments: Vec::new(),
                audio_segments: Vec::new(),
                camera3d_segments: Vec::new(),
                comparison: None,
                style_segments: Vec::new(),
                image_segments: Vec::new(),
                shape_segments: Vec::new(),
            }),
            overlay_order: vec![frameever_project::OverlayTrack {
                kind: frameever_project::OverlayTrackKind::Image,
                track: 2,
            }],
            ..Default::default()
        };
        let mut preset_source = ProjectConfiguration::default();
        preset_source.background.blur = 42.;
        let preset = preset_config(&preset_source);

        let applied = apply_preset(&preset, &current).expect("preset deserializes");
        assert_eq!(applied.background.blur, 42.);
        assert_eq!(applied.overlay_order, current.overlay_order);
        assert!(applied.timeline.is_some(), "current timeline is kept");
    }

    #[test]
    fn malformed_entries_are_skipped_on_load() {
        let mut section = Map::new();
        section.insert(
            "presets".into(),
            json!([{ "name": "ok", "config": {} }, { "config": {} }, 42]),
        );
        section.insert("default".into(), Value::Null);
        let store = PresetsStore::from_section(section);
        assert_eq!(store.presets.len(), 1);
        assert_eq!(store.presets[0].name, "ok");
    }
}
