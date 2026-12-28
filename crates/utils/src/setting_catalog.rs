use serde_json::{Map, Value, json};

const GENERAL: &str = "general_settings";
const SAFETY: &str = "recording_start_safety";
const VOICE: &str = "audio_enhancement";
const FOLLOW_SYSTEM: &str = "system";
const MATCH_DISPLAY: &str = "display";
const MATCH_DISPLAY_STORED_FPS: u64 = 240;
const DEFAULT_FPS: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Switch(bool),
    Choice(&'static [&'static str], &'static str),
    Whole(&'static [u64], u64),
    Range(f64, f64, f64),
    Count(u64, u64),
    FrameRate { most: u64, matches: &'static str },
    Text,
}

#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub name: &'static str,
    pub section: &'static str,
    pub key: &'static str,
    pub kind: Kind,
    pub does: &'static str,
}

const fn general(name: &'static str, kind: Kind, does: &'static str) -> Setting {
    Setting {
        name,
        section: GENERAL,
        key: name,
        kind,
        does,
    }
}

pub const NOT_FOR_COMMANDS: &[&str] = &[
    "agentContentProtection",
    "agentSkillOffer",
    "editorPreviewQuality",
    "editorPreviewQualityChosen",
    "editorPreviewSpeed",
    "editorSidebarWidth",
    "enableNativeCameraPreview",
    "excludedWindows",
    "hideDockIcon",
    "instantInputCorner",
    "instantInputGamepadPreset",
    "instantInputPosition",
    "instantInputPreset",
    "macbookNotchOverlay",
    "storage",
];

const MOST_STUDIO_FPS: u64 = if cfg!(target_os = "macos") { 240 } else { 120 };

pub const SETTINGS: &[Setting] = &[
    general(
        "studioRecordingQuality",
        Kind::Choice(
            &["compatibility", "balanced", "ultra", "custom"],
            "balanced",
        ),
        "Studio picture quality. custom uses studioVideoBitrateMbps",
    ),
    general(
        "studioVideoBitrateMbps",
        Kind::Count(2, 400),
        "Studio bit rate in Mbit/s, used when studioRecordingQuality is custom",
    ),
    general(
        "maxFps",
        Kind::FrameRate {
            most: MOST_STUDIO_FPS,
            matches: "maxFpsMatchDisplay",
        },
        "Studio frame rate, or display to follow the screen",
    ),
    general(
        "instantModeMaxResolution",
        Kind::Whole(&[1280, 1920, 2560, 3840], 1920),
        "Longest side of an Instant recording",
    ),
    general(
        "instantMaxFps",
        Kind::FrameRate {
            most: 120,
            matches: "instantMaxFpsMatchDisplay",
        },
        "Instant frame rate, or display to follow the screen",
    ),
    general(
        "windowCaptureStyle",
        Kind::Choice(&["screenRegion", "focusedWindow"], "screenRegion"),
        "What the app records for a window: its place on the screen, or focusedWindow for the window alone",
    ),
    general(
        crate::storage::WINDOW_AUDIO_ONLY_KEY,
        Kind::Switch(crate::storage::DEFAULT_WINDOW_AUDIO_ONLY),
        "When a window is recorded, take only the sound of its program",
    ),
    general(
        "focusCenter",
        Kind::Switch(false),
        "Center a window on the screen before recording it",
    ),
    general(
        "captureKeyboardEvents",
        Kind::Switch(true),
        "Keep key presses in Studio recordings, for the keyboard display",
    ),
    Setting {
        key: "custom_cursor_capture2",
        ..general(
            "separateCursor",
            Kind::Switch(true),
            "Record the pointer apart from the Studio picture, so it can be restyled",
        )
    },
    general(
        "instantClickHighlight",
        Kind::Switch(false),
        "Draw a ring at each click in Instant recordings",
    ),
    general(
        "instantShowInput",
        Kind::Switch(false),
        "Draw keys and buttons in Instant recordings",
    ),
    general(
        "instantInputDevice",
        Kind::Choice(&["auto", "keyboardAndMouse", "gamepad"], "auto"),
        "Which device instantShowInput draws",
    ),
    general(
        "instantInputSize",
        Kind::Range(30.0, 120.0, 60.0),
        "Size of the drawn keys, in percent",
    ),
    general(
        "instantInputOpacity",
        Kind::Range(20.0, 100.0, 80.0),
        "Opacity of the drawn keys, in percent",
    ),
    general(
        "recordingCountdown",
        Kind::Whole(&[0, 3, 5, 10], 0),
        "Seconds the app counts down before recording",
    ),
    general(
        "recordingAutoStopMinutes",
        Kind::Whole(&[0, 5, 15, 30], 0),
        "Minutes after which a recording in the app stops, 0 for never",
    ),
    general(
        "crashRecoveryRecording",
        Kind::Switch(true),
        "Write recordings so that they survive a crash",
    ),
    general(
        "classicCapture",
        Kind::Switch(false),
        "Use the older capture method, for screens the normal one shows black",
    ),
    general(
        "outOfProcessMuxer",
        Kind::Switch(false),
        "Write recordings in a separate process",
    ),
    Setting {
        section: SAFETY,
        ..general(
            "confirmBeforeRecordingWithoutMicrophone",
            Kind::Switch(true),
            "Ask in the app before recording without a microphone",
        )
    },
    general(
        "mainWindowRecordingStartBehaviour",
        Kind::Choice(&["close", "minimise"], "close"),
        "What the main window does when recording starts",
    ),
    general(
        "postStudioRecordingBehaviour",
        Kind::Choice(
            &["openEditor", "showCard", "showOverlay", "doNothing"],
            "openEditor",
        ),
        "What the app does after a Studio recording",
    ),
    general(
        "postInstantRecordingBehaviour",
        Kind::Choice(
            &["showLibrary", "showCard", "copyFile", "doNothing"],
            "showLibrary",
        ),
        "What the app does after an Instant recording",
    ),
    general(
        "postScreenshotBehaviour",
        Kind::Choice(
            &[
                "openEditor",
                "showCard",
                "copy",
                "copyAndOpenEditor",
                "save",
            ],
            "openEditor",
        ),
        "What the app does after a screenshot",
    ),
    general(
        "postDeletionBehaviour",
        Kind::Choice(&["doNothing", "reopenRecordingWindow"], "doNothing"),
        "What the app does after a recording is deleted from its controls",
    ),
    general(
        "keepMainHiddenAfterEditor",
        Kind::Switch(false),
        "Keep the main window hidden when an editor closes",
    ),
    general(
        "keepMainHiddenOnCancel",
        Kind::Switch(false),
        "Keep the main window hidden when a recording is cancelled",
    ),
    general(
        "autoZoomOnClicks",
        Kind::Switch(true),
        "Create zooms from clicks when a new recording first opens in the editor",
    ),
    general(
        "defaultZoomAmount",
        Kind::Range(1.0, 4.5, 2.0),
        "How far new zooms go in",
    ),
    Setting {
        section: VOICE,
        key: "enabledByDefault",
        ..general(
            "studioSoundByDefault",
            Kind::Switch(true),
            "Clean up the voice in new Studio recordings",
        )
    },
    Setting {
        section: VOICE,
        key: "isolation",
        ..general(
            "studioSoundIsolation",
            Kind::Choice(&["light", "balanced", "strong"], "balanced"),
            "How strongly studioSoundByDefault removes noise",
        )
    },
    general(
        "autoCompressInstant",
        Kind::Switch(false),
        "Compress each Instant recording when it ends",
    ),
    general(
        "autoCompressDeleteOriginal",
        Kind::Switch(false),
        "Delete the original after autoCompressInstant made the smaller copy",
    ),
    general(
        "defaultProjectNameTemplate",
        Kind::Text,
        "Name of new recordings, with {recording_mode}, {app}, {target_name}, {date}, {time} and {random} filled in",
    ),
    general(
        "theme",
        Kind::Choice(&[FOLLOW_SYSTEM, "light", "dark"], FOLLOW_SYSTEM),
        "Look of the app, after its next start",
    ),
    general(
        "language",
        Kind::Choice(&[FOLLOW_SYSTEM, "en", "zh-CN"], FOLLOW_SYSTEM),
        "Language of the app, after its next start",
    ),
    general(
        "enableNotifications",
        Kind::Switch(true),
        "Show system notifications",
    ),
    general(
        "recordingSounds",
        Kind::Switch(true),
        "Play a sound when recording starts and stops",
    ),
    general(
        "chapterMarkSound",
        Kind::Switch(false),
        "Play a sound when a chapter mark is added",
    ),
    general(
        "keepDrawingsOnScreen",
        Kind::Switch(true),
        "Keep drawings on the screen until they are cleared",
    ),
    general(
        "updateDownloadPolicy",
        Kind::Choice(&["auto", "manual", "never"], "manual"),
        "Whether the app downloads updates by itself",
    ),
    general(
        "updateChannel",
        Kind::Choice(&["stable", "nightly"], "stable"),
        "Which releases updates come from",
    ),
];

pub fn setting(name: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|setting| setting.name == name)
}

fn section<'a>(store: &'a Map<String, Value>, name: &str) -> Option<&'a Map<String, Value>> {
    store.get(name).and_then(Value::as_object)
}

fn number(value: f64) -> Value {
    if value.fract() == 0.0 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

impl Setting {
    pub fn default(&self) -> Value {
        match self.kind {
            Kind::Switch(on) => on.into(),
            Kind::Choice(_, default) => default.into(),
            Kind::Whole(_, default) => default.into(),
            Kind::Range(_, _, default) => number(default),
            Kind::FrameRate { .. } => DEFAULT_FPS.into(),
            Kind::Text | Kind::Count(..) => Value::Null,
        }
    }

    pub fn value(&self, store: &Map<String, Value>) -> Value {
        let Some(section) = section(store, self.section) else {
            return self.default();
        };
        let stored = |key: &str| section.get(key).filter(|value| !value.is_null());
        if let Kind::FrameRate { matches, .. } = self.kind {
            let own = stored(self.key).is_some();
            let (key, matches) = if !own && self.key == "instantMaxFps" {
                ("maxFps", "maxFpsMatchDisplay")
            } else {
                (self.key, matches)
            };
            let fps = stored(key).cloned().unwrap_or_else(|| self.default());
            let follows = stored(matches).and_then(Value::as_bool) == Some(true)
                && fps.as_u64() == Some(MATCH_DISPLAY_STORED_FPS);
            return if follows { MATCH_DISPLAY.into() } else { fps };
        }
        stored(self.key).cloned().unwrap_or_else(|| self.default())
    }

    pub fn accepts(&self) -> String {
        match self.kind {
            Kind::Switch(_) => "true or false".to_string(),
            Kind::Choice(choices, _) => choices.join(", "),
            Kind::Whole(choices, _) => choices
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            Kind::Range(least, most, _) => format!("{least} to {most}"),
            Kind::Count(least, most) => format!("a whole number from {least} to {most}"),
            Kind::FrameRate { most, .. } => format!("1 to {most}, or {MATCH_DISPLAY}"),
            Kind::Text => "text".to_string(),
        }
    }

    fn parse(&self, text: &str) -> Option<Value> {
        match self.kind {
            Kind::Switch(_) => text.parse::<bool>().ok().map(Value::from),
            Kind::Choice(choices, _) => choices.contains(&text).then(|| text.into()),
            Kind::Whole(choices, _) => text
                .parse::<u64>()
                .ok()
                .filter(|value| choices.contains(value))
                .map(Value::from),
            Kind::Range(least, most, _) => text
                .parse::<f64>()
                .ok()
                .filter(|value| (least..=most).contains(value))
                .map(number),
            Kind::Count(least, most) => text
                .parse::<u64>()
                .ok()
                .filter(|value| (least..=most).contains(value))
                .map(Value::from),
            Kind::FrameRate { most, .. } => {
                if text == MATCH_DISPLAY {
                    return Some(MATCH_DISPLAY.into());
                }
                text.parse::<u64>()
                    .ok()
                    .filter(|fps| (1..=most).contains(fps))
                    .map(Value::from)
            }
            Kind::Text => (!text.trim().is_empty()).then(|| text.into()),
        }
    }

    pub fn change(&self, store: &mut Map<String, Value>, text: &str) -> Result<(), String> {
        let value = self
            .parse(text)
            .ok_or_else(|| format!("{} must be {}", self.name, self.accepts()))?;
        if self.key == "language" && value == FOLLOW_SYSTEM {
            self.reset(store);
            return Ok(());
        }
        self.keep_instant_frame_rate(store);
        let section = self.section_mut(store);
        if let Kind::FrameRate { matches, .. } = self.kind {
            if value == MATCH_DISPLAY {
                section.insert(self.key.into(), MATCH_DISPLAY_STORED_FPS.into());
                section.insert(matches.into(), true.into());
                return Ok(());
            }
            section.remove(matches);
        }
        section.insert(self.key.into(), value);
        Ok(())
    }

    pub fn reset(&self, store: &mut Map<String, Value>) {
        self.keep_instant_frame_rate(store);
        let section = self.section_mut(store);
        if let Kind::FrameRate { matches, .. } = self.kind {
            section.remove(matches);
            section.insert(self.key.into(), self.default());
            return;
        }
        section.remove(self.key);
    }

    fn section_mut<'a>(&self, store: &'a mut Map<String, Value>) -> &'a mut Map<String, Value> {
        let entry = store
            .entry(self.section)
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        match entry {
            Value::Object(section) => section,
            _ => unreachable!("the section was just made an object"),
        }
    }

    fn keep_instant_frame_rate(&self, store: &mut Map<String, Value>) {
        if self.key != "maxFps" {
            return;
        }
        let section = self.section_mut(store);
        if section.contains_key("instantMaxFps") {
            return;
        }
        let fps = section
            .get("maxFps")
            .cloned()
            .unwrap_or_else(|| DEFAULT_FPS.into());
        section.insert("instantMaxFps".into(), fps);
        if let Some(follows) = section.get("maxFpsMatchDisplay").cloned() {
            section.insert("instantMaxFpsMatchDisplay".into(), follows);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> &'static Setting {
        setting(name).unwrap()
    }

    #[test]
    fn names_are_unique_and_protected_settings_have_none() {
        for (index, setting) in SETTINGS.iter().enumerate() {
            assert!(
                SETTINGS[index + 1..]
                    .iter()
                    .all(|other| other.name != setting.name)
            );
            assert!(!NOT_FOR_COMMANDS.contains(&setting.name));
            assert!(!NOT_FOR_COMMANDS.contains(&setting.key));
        }
    }

    #[test]
    fn a_change_keeps_everything_else_and_refuses_what_the_app_cannot_read() {
        let mut store = json!({
            "presets": { "presets": [] },
            "general_settings": { "theme": "dark", "agentContentProtection": true }
        })
        .as_object()
        .unwrap()
        .clone();
        let before = store.clone();
        for (name, text) in [
            ("theme", "blue"),
            ("windowAudioOnly", "yes"),
            ("maxFps", "9000"),
            ("recordingCountdown", "4"),
            ("defaultZoomAmount", "NaN"),
            ("studioVideoBitrateMbps", "40.5"),
        ] {
            assert!(named(name).change(&mut store, text).is_err(), "{name}");
        }
        assert_eq!(store, before);

        assert_eq!(named("windowAudioOnly").value(&store), false);
        named("windowAudioOnly").change(&mut store, "true").unwrap();
        assert_eq!(store["general_settings"]["windowAudioOnly"], true);
        assert_eq!(store["general_settings"]["theme"], "dark");
        assert_eq!(store["general_settings"]["agentContentProtection"], true);
        assert_eq!(store["presets"], before["presets"]);
        named("windowAudioOnly").reset(&mut store);
        assert_eq!(named("windowAudioOnly").value(&store), false);
        assert_eq!(store, before);
    }

    #[test]
    fn a_studio_frame_rate_leaves_the_instant_one_as_it_was() {
        let mut store = Map::new();
        named("maxFps").change(&mut store, "30").unwrap();
        assert_eq!(named("maxFps").value(&store), 30);
        assert_eq!(named("instantMaxFps").value(&store), 60);
        named("maxFps").change(&mut store, "display").unwrap();
        assert_eq!(named("maxFps").value(&store), "display");
        named("maxFps").change(&mut store, "24").unwrap();
        assert_eq!(named("maxFps").value(&store), 24);
    }

    #[test]
    fn every_default_is_a_value_the_setting_accepts() {
        for setting in SETTINGS {
            let default = setting.default();
            if default.is_null() {
                continue;
            }
            let text = default
                .as_str()
                .map_or_else(|| default.to_string(), str::to_string);
            assert_eq!(setting.parse(&text), Some(default), "{}", setting.name);
        }
    }
}
