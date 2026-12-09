use crate::{
    Framing, FramingFit, LayoutCorner, ProjectConfiguration, VideoClip, VideoLayout,
    VideoLayoutKind, VideoTrack, VideoTracks,
};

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
    assert!(loaded.timeline.as_ref().unwrap().video.is_empty());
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
    assert!(rewritten["timeline"].get("videoTracks").is_none());
}

fn clip(recording_clip: u32, start: f64) -> VideoClip {
    VideoClip {
        track: 0,
        recording_clip,
        start,
        trim_start: 0.25,
        trim_end: 4.0,
        name: Some("After".into()),
        muted: true,
        volume: 0.5,
    }
}

#[test]
fn several_video_tracks_survive_saving_and_loading() {
    let saved = fixture();
    let project = on_disk(&saved);
    let mut config = ProjectConfiguration::load(project.path()).unwrap();
    let mut video = VideoTracks::default();
    for recording_clip in [3, 4, 5] {
        video.push_track(vec![clip(recording_clip, 1.5)]);
    }
    video.tracks[1].muted = false;
    video.tracks[2].framing.zoom = 2.0;
    video
        .layout
        .set_placement(2, crate::Placement::shown([0.1, 0.1, 0.4, 0.4]));
    config.timeline.as_mut().unwrap().video = video.clone();
    config.write(project.path()).unwrap();

    let reloaded = ProjectConfiguration::load(project.path()).unwrap();
    assert_eq!(reloaded.timeline.unwrap().video, video);
}

#[test]
fn a_saved_comparison_track_opens_as_one_video_track_laid_out_side_by_side() {
    let mut saved = fixture();
    saved["timeline"]["comparison"] = serde_json::json!({
        "clips": [{
            "recordingSegment": 3, "start": 1.5, "trimStart": 0.25, "trimEnd": 4.0,
            "name": "After", "muted": true, "volume": 0.5
        }],
        "layouts": [
            { "start": 2.0, "end": 4.0, "kind": "comparisonOnly" },
            { "start": 5.0, "end": 7.0, "kind": "pictureInPicture", "inset": 40.0, "corner": "bottomLeft" }
        ],
        "framing": { "main": { "fit": "fit" }, "comparison": { "zoom": 2.0, "panX": 0.5 } },
        "audio": { "mainMuted": true, "comparisonMuted": false, "comparisonVolume": 1.5 }
    });
    let project = on_disk(&saved);
    let loaded = ProjectConfiguration::load(project.path()).unwrap();
    let video = loaded.timeline.as_ref().unwrap().video.clone();

    assert_eq!(video.tracks.len(), 1);
    let track = &video.tracks[0];
    assert_eq!(video.clips, vec![clip(3, 1.5)]);
    assert_eq!(track.framing.zoom, 2.0);
    assert_eq!(track.framing.pan_x, 0.5);
    assert!(!track.muted);
    assert_eq!(track.volume, 1.5);
    assert_eq!(video.main_framing.fit, FramingFit::Fit);
    assert!(video.main_audio.muted);
    assert_eq!(
        video.layout,
        VideoLayout::preset(VideoLayoutKind::SideBySide)
    );
    assert_eq!(video.layouts[0].kind, VideoLayoutKind::TrackOnly);
    assert_eq!(video.layouts[1].kind, VideoLayoutKind::PictureInPicture);
    assert_eq!(video.layouts[1].corner, LayoutCorner::BottomLeft);
    assert_eq!(video.layouts[1].inset, 40.0);

    loaded.write(project.path()).unwrap();
    let rewritten: serde_json::Value =
        serde_json::from_slice(&std::fs::read(project.path().join("project-config.json")).unwrap())
            .unwrap();
    assert!(rewritten["timeline"].get("comparison").is_none());
    let reloaded = ProjectConfiguration::load(project.path()).unwrap();
    assert_eq!(reloaded.timeline.unwrap().video, video);
}

#[test]
fn a_new_video_track_starts_muted_with_default_framing() {
    let track = VideoTrack::default();
    assert!(track.muted);
    assert_eq!(track.framing, Framing::default());
    let value = serde_json::to_value(&track).unwrap();
    assert!(value.get("muted").is_none() && value.get("framing").is_none());
}

#[test]
fn a_video_clip_with_only_its_placement_is_audible_at_full_volume() {
    let clip: VideoClip = serde_json::from_value(serde_json::json!({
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
