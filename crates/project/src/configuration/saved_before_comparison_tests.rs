use crate::{ComparisonClip, ComparisonTrack, ProjectConfiguration};

fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "fixtures/saved-before-comparison.project-config.json"
    ))
    .unwrap()
}

fn on_disk(saved: &serde_json::Value) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("project-config.json"),
        serde_json::to_vec_pretty(saved).unwrap(),
    )
    .unwrap();
    project
}

fn differences(path: &str, saved: &serde_json::Value, loaded: &serde_json::Value) -> Vec<String> {
    use serde_json::Value::{Array, Number, Object};
    match (saved, loaded) {
        (Object(saved), Object(loaded)) => {
            let mut found = Vec::new();
            for key in saved
                .keys()
                .chain(loaded.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                match (saved.get(key), loaded.get(key)) {
                    (Some(saved), Some(loaded)) => {
                        found.extend(differences(&format!("{path}.{key}"), saved, loaded))
                    }
                    _ => found.push(format!("{path}.{key}")),
                }
            }
            found
        }
        (Array(saved), Array(loaded)) if saved.len() == loaded.len() => saved
            .iter()
            .zip(loaded)
            .enumerate()
            .flat_map(|(index, (saved, loaded))| {
                differences(&format!("{path}[{index}]"), saved, loaded)
            })
            .collect(),
        (Number(saved), Number(loaded)) => {
            let (saved, loaded) = (saved.as_f64().unwrap(), loaded.as_f64().unwrap());
            if (saved - loaded).abs() <= saved.abs().max(1.0) * 1e-6 {
                Vec::new()
            } else {
                vec![path.to_string()]
            }
        }
        _ if saved == loaded => Vec::new(),
        _ => vec![path.to_string()],
    }
}

#[test]
fn a_project_saved_before_the_comparison_track_loads_and_saves_unchanged() {
    let saved = fixture();
    assert!(saved["timeline"]["segments"].as_array().unwrap().len() > 0);
    let project = on_disk(&saved);

    let loaded = ProjectConfiguration::load(project.path()).unwrap();
    assert!(loaded.timeline.as_ref().unwrap().comparison.is_none());
    assert_eq!(
        differences("", &serde_json::to_value(&loaded).unwrap(), &saved),
        Vec::<String>::new()
    );

    loaded.write(project.path()).unwrap();
    let rewritten: serde_json::Value =
        serde_json::from_slice(&std::fs::read(project.path().join("project-config.json")).unwrap())
            .unwrap();
    assert_eq!(differences("", &rewritten, &saved), Vec::<String>::new());
    assert!(rewritten["timeline"].get("comparison").is_none());
}

#[test]
fn a_comparison_track_survives_saving_and_loading() {
    let saved = fixture();
    let project = on_disk(&saved);
    let mut config = ProjectConfiguration::load(project.path()).unwrap();
    let track = ComparisonTrack {
        clips: vec![ComparisonClip {
            recording_clip: 3,
            start: 1.5,
            trim_start: 0.25,
            trim_end: 4.0,
            name: Some("After".into()),
            muted: true,
            volume: 0.5,
        }],
        ..Default::default()
    };
    config.timeline.as_mut().unwrap().comparison = Some(track.clone());
    config.write(project.path()).unwrap();

    let reloaded = ProjectConfiguration::load(project.path()).unwrap();
    assert_eq!(reloaded.timeline.unwrap().comparison, Some(track));
}

#[test]
fn a_comparison_clip_with_only_its_placement_is_audible_at_full_volume() {
    let clip: ComparisonClip = serde_json::from_value(serde_json::json!({
        "recordingSegment": 1,
        "start": 0.0,
        "trimStart": 0.0,
        "trimEnd": 2.0
    }))
    .unwrap();
    assert!(!clip.muted);
    assert_eq!(clip.volume(), 1.0);
    let value = serde_json::to_value(&clip).unwrap();
    assert!(value.get("muted").is_none() && value.get("volume").is_none());
}
