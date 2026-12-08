use crate::ProjectConfiguration;

fn kept_keys(saved: &serde_json::Value, loaded: &serde_json::Value, path: &str) -> Vec<String> {
    match (saved, loaded) {
        (serde_json::Value::Object(saved), serde_json::Value::Object(loaded)) => {
            let mut added = Vec::new();
            for (key, value) in saved {
                let child = format!("{path}.{key}");
                let next = loaded
                    .get(key)
                    .unwrap_or_else(|| panic!("{child} was dropped"));
                added.extend(kept_keys(value, next, &child));
            }
            added.extend(
                loaded
                    .keys()
                    .filter(|key| !saved.contains_key(*key))
                    .map(|key| format!("{path}.{key}")),
            );
            added
        }
        (serde_json::Value::Array(saved), serde_json::Value::Array(loaded)) => {
            assert_eq!(saved.len(), loaded.len(), "{path} changed length");
            saved
                .iter()
                .zip(loaded)
                .enumerate()
                .flat_map(|(index, (saved, loaded))| {
                    kept_keys(saved, loaded, &format!("{path}[{index}]"))
                })
                .collect()
        }
        (serde_json::Value::Number(saved), serde_json::Value::Number(loaded)) => {
            let (saved, loaded) = (saved.as_f64().unwrap(), loaded.as_f64().unwrap());
            assert!(
                (saved - loaded).abs() <= saved.abs() * 1e-12,
                "{path} changed: {saved} -> {loaded}"
            );
            Vec::new()
        }
        _ => {
            assert_eq!(saved, loaded, "{path} changed");
            Vec::new()
        }
    }
}

#[test]
fn a_project_saved_before_keycaps_and_input_sounds_loads_and_saves_unchanged() {
    let saved: serde_json::Value = serde_json::from_str(include_str!(
        "fixtures/saved-before-input-display.project-config.json"
    ))
    .unwrap();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("project-config.json"),
        serde_json::to_vec_pretty(&saved).unwrap(),
    )
    .unwrap();

    let loaded = ProjectConfiguration::load(project.path()).unwrap();
    let value = serde_json::to_value(&loaded).unwrap();
    let added = kept_keys(&saved, &value, "");
    for expected in [
        ".cursor.clickSoundType",
        ".cursor.clickSoundVolume",
        ".cursor.clickSounds",
        ".keyboard.settings.keySoundType",
        ".keyboard.settings.keySoundVolume",
        ".keyboard.settings.keySounds",
        ".keyboard.settings.showTyping",
        ".keyboard.settings.style",
        ".keyboard.settings.theme",
        ".keyboard.settings.typingSplit",
    ] {
        assert!(added.iter().any(|key| key == expected), "{expected}");
    }
    assert_eq!(value["keyboard"]["settings"]["style"], "classic");
    assert_eq!(value["keyboard"]["settings"]["showTyping"], true);
    assert_eq!(value["keyboard"]["settings"]["keySounds"], false);
    assert_eq!(value["keyboard"]["settings"]["size"], 50);
    assert_eq!(
        loaded.keyboard.as_ref().unwrap().settings.linger_duration,
        0.8
    );
    assert_eq!(value["keyboard"]["settings"]["showSpecialKeys"], true);
    assert_eq!(value["cursor"]["clickSounds"], false);

    loaded.write(project.path()).unwrap();
    let reloaded = ProjectConfiguration::load(project.path()).unwrap();
    assert_eq!(serde_json::to_value(&reloaded).unwrap(), value);
}
