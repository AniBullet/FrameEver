use frameever_project::{ClipTransitionType, TimelineConfiguration};
use serde_json::{Value, json};

use crate::editor_clips::set_clip_transition;
use crate::editor_edits::{
    ProjectHistory, cut_clip_range, delete_clip_segments, ripple_insert_output_tracks,
    set_clip_segment_timescale,
};

const TRACKS: [&str; 13] = [
    "zoomSegments",
    "sceneSegments",
    "maskSegments",
    "textSegments",
    "captionSegments",
    "keyboardSegments",
    "audioSegments",
    "styleSegments",
    "imageSegments",
    "shapeSegments",
    "camera3dSegments",
    "videoClips",
    "videoLayouts",
];

fn with_segments(spans: &[(f64, f64)]) -> TimelineConfiguration {
    let every = |extra: Value| -> Vec<Value> {
        spans
            .iter()
            .enumerate()
            .map(|(index, (start, end))| {
                let mut segment = json!({ "start": start, "end": end, "id": format!("s{index}") });
                segment
                    .as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                segment
            })
            .collect()
    };
    let clips: Vec<Value> = spans
        .iter()
        .map(|(start, end)| {
            json!({
                "recordingSegment": 1, "start": start, "trimStart": 1.0, "trimEnd": 1.0 + end - start
            })
        })
        .collect();
    let mut style = serde_json::to_value(frameever_project::StyleSegment::default()).unwrap();
    let mut shape = serde_json::to_value(frameever_project::ShapeSegment::default()).unwrap();
    for value in [&mut style, &mut shape] {
        let value = value.as_object_mut().unwrap();
        value.remove("start");
        value.remove("end");
    }
    serde_json::from_value(json!({
        "segments": [
            { "recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0 },
            { "recordingSegment": 1, "timescale": 1.0, "start": 0.0, "end": 10.0 },
            { "recordingSegment": 2, "timescale": 1.0, "start": 0.0, "end": 10.0 }
        ],
        "zoomSegments": every(json!({ "amount": 1.5, "mode": "auto" })),
        "sceneSegments": every(json!({ "mode": "cameraOnly" })),
        "maskSegments": every(json!({
            "maskType": "sensitive", "center": { "x": 0.5, "y": 0.5 }, "size": { "x": 0.2, "y": 0.2 }
        })),
        "textSegments": every(json!({ "content": "hi" })),
        "captionSegments": every(json!({ "text": "hi" })),
        "keyboardSegments": every(json!({ "displayText": "a" })),
        "audioSegments": every(json!({ "path": "voice.wav" })),
        "styleSegments": every(style),
        "imageSegments": every(json!({ "path": "logo.png" })),
        "shapeSegments": every(shape),
        "camera3dSegments": every(json!({})),
        "videoTracks": {
            "tracks": [{}],
            "clips": clips,
            "layouts": every(json!({})),
        }
    }))
    .unwrap()
}

fn spans(timeline: &TimelineConfiguration) -> Vec<(&'static str, Vec<(f64, f64)>)> {
    let value = serde_json::to_value(timeline).unwrap();
    TRACKS
        .into_iter()
        .map(|track| {
            let segments = match track {
                "videoClips" => &value["videoTracks"]["clips"],
                "videoLayouts" => &value["videoTracks"]["layouts"],
                track => &value[track],
            };
            let round = |time: f64| (time * 1e6).round() / 1e6;
            let spans = segments
                .as_array()
                .into_iter()
                .flatten()
                .map(|segment| {
                    let at = |key: &str| segment[key].as_f64().unwrap();
                    let start = at("start");
                    let end = if track == "videoClips" {
                        start + at("trimEnd") - at("trimStart")
                    } else {
                        at("end")
                    };
                    (round(start), round(end))
                })
                .collect();
            (track, spans)
        })
        .collect()
}

fn add_transition(timeline: &mut TimelineConfiguration, duration: f64) {
    assert!(set_clip_transition(
        timeline,
        1,
        Some((ClipTransitionType::CrossFade, duration))
    ));
}

#[test]
fn every_track_follows_every_edit_of_the_main_clips() {
    type Edit = fn(&mut TimelineConfiguration);
    let edits: [(&str, Edit, f64); 7] = [
        (
            "delete a clip",
            |timeline| assert!(delete_clip_segments(timeline, &[1])),
            -10.0,
        ),
        (
            "cut a range",
            |timeline| {
                cut_clip_range(timeline, 1, 4.0, 6.0);
            },
            -2.0,
        ),
        (
            "insert",
            |timeline| ripple_insert_output_tracks(timeline, 12.0, 3.0),
            3.0,
        ),
        (
            "speed up",
            |timeline| assert!(set_clip_segment_timescale(timeline, 1, 2.0)),
            -5.0,
        ),
        (
            "slow down",
            |timeline| assert!(set_clip_segment_timescale(timeline, 1, 0.5)),
            10.0,
        ),
        (
            "add a transition",
            |timeline| add_transition(timeline, 1.0),
            -1.0,
        ),
        (
            "remove a transition",
            |timeline| {
                add_transition(timeline, 1.0);
                assert!(set_clip_transition(timeline, 1, None));
            },
            0.0,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, edit, moved) in edits {
        let mut project = frameever_project::ProjectConfiguration {
            timeline: Some(with_segments(&[(2.0, 4.0), (21.0, 24.0)])),
            ..Default::default()
        };
        let original = serde_json::to_value(&project).unwrap();
        let mut history = ProjectHistory::new(project.clone());
        edit(project.timeline.as_mut().unwrap());
        let expected = vec![(2.0, 4.0), (21.0 + moved, 24.0 + moved)];
        for (track, spans) in spans(project.timeline.as_ref().unwrap()) {
            if spans != expected {
                wrong.push(format!("{name}: {track} is at {spans:?}, not {expected:?}"));
            }
        }
        if moved != 0.0 {
            history.record(&project);
            assert_eq!(
                serde_json::to_value(history.undo().unwrap()).unwrap(),
                original
            );
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_segment_on_the_first_frame_of_a_clip_stays_there_when_its_transition_changes() {
    let mut timeline = with_segments(&[(10.0, 14.0)]);
    for (duration, start) in [(1.0, 9.0), (2.0, 8.0), (0.5, 9.5)] {
        add_transition(&mut timeline, duration);
        for (track, spans) in spans(&timeline) {
            assert_eq!(spans, [(start, start + 4.0)], "{track} at {duration}");
        }
    }
}

#[test]
fn a_transition_moves_keyframes_with_the_picture_and_never_stretches_a_shot() {
    let mut timeline = with_segments(&[(8.0, 14.0), (20.0, 26.0)]);
    let key = |time: f64| json!({ "time": time, "value": time });
    for segment in &mut timeline.camera3d_segments {
        segment.tracks.rotate_x =
            serde_json::from_value(json!([key(0.0), key(1.0), key(4.0)])).unwrap();
    }
    for segment in &mut timeline.mask_segments {
        segment.keyframes.intensity =
            serde_json::from_value(json!([key(0.5), key(1.5), key(5.0)])).unwrap();
    }
    add_transition(&mut timeline, 1.0);

    let shot = |index: usize| -> Vec<f64> {
        timeline.camera3d_segments[index]
            .tracks
            .rotate_x
            .iter()
            .map(|key| key.time)
            .collect()
    };
    let mask = |index: usize| -> Vec<f64> {
        timeline.mask_segments[index]
            .keyframes
            .intensity
            .iter()
            .map(|key| key.time)
            .collect()
    };
    assert_eq!(shot(1), [0.0, 1.0, 4.0]);
    assert_eq!(mask(1), [0.5, 1.5, 5.0]);
    let scaled = [0.0, 5.0 / 6.0, 20.0 / 6.0];
    assert!(
        shot(0)
            .iter()
            .zip(scaled)
            .all(|(time, expected)| (time - expected).abs() < 1e-9),
        "{:?}",
        shot(0)
    );
    assert_eq!(mask(0), [0.5, 1.0, 1.0, 4.0]);
    let values: Vec<f64> = timeline.mask_segments[0]
        .keyframes
        .intensity
        .iter()
        .map(|key| key.value)
        .collect();
    assert_eq!(values, [0.5, 1.0, 2.0, 5.0]);
}

#[test]
fn a_video_clip_keeps_its_picture_in_step_across_a_cut_and_a_restore() {
    let mut timeline = with_segments(&[(11.0, 19.0)]);
    cut_clip_range(&mut timeline, 1, 4.0, 6.0);
    let pieces = |timeline: &TimelineConfiguration| -> Vec<(f64, f64, f64)> {
        timeline
            .video
            .clips
            .iter()
            .map(|clip| (clip.start, clip.trim_start, clip.trim_end))
            .collect()
    };
    assert_eq!(pieces(&timeline), [(11.0, 1.0, 4.0), (14.0, 6.0, 9.0)]);

    ripple_insert_output_tracks(&mut timeline, 12.0, 2.0);
    assert_eq!(
        pieces(&timeline),
        [(11.0, 1.0, 2.0), (14.0, 2.0, 4.0), (16.0, 6.0, 9.0)]
    );
}

#[test]
fn a_mask_stays_at_full_strength_on_both_sides_of_a_cut() {
    let mut timeline = with_segments(&[(8.0, 26.0)]);
    let key = |time: f64, value: f64| json!({ "time": time, "value": value });
    timeline.mask_segments[0].keyframes.intensity =
        serde_json::from_value(json!([key(0.0, 0.0), key(7.0, 1.0), key(17.0, 1.0)])).unwrap();
    cut_clip_range(&mut timeline, 1, 4.0, 6.0);
    let keys = &timeline.mask_segments[0].keyframes.intensity;
    let after_the_cut = keys.iter().rev().find(|key| key.time <= 6.0 + 1e-9);
    assert_eq!(after_the_cut.unwrap().value, 1.0);
}

#[test]
fn undoing_a_transition_or_a_speed_change_by_hand_gives_back_every_clip() {
    for spans in [
        vec![(6.0, 10.0), (10.0, 14.0)],
        vec![(8.0, 12.0), (12.0, 16.0)],
        vec![(5.0, 9.0), (12.0, 16.0), (16.0, 19.0)],
    ] {
        let original = with_segments(&spans);
        let media = |timeline: &TimelineConfiguration| {
            (
                serde_json::to_value(&timeline.video.clips).unwrap(),
                serde_json::to_value(&timeline.audio_segments).unwrap(),
            )
        };
        let mut timeline = original.clone();
        add_transition(&mut timeline, 1.0);
        assert!(set_clip_transition(&mut timeline, 1, None));
        assert_eq!(media(&timeline), media(&original), "{spans:?}");

        assert!(set_clip_segment_timescale(&mut timeline, 1, 2.0));
        assert!(set_clip_segment_timescale(&mut timeline, 1, 1.0));
        assert_eq!(media(&timeline), media(&original), "{spans:?}");
    }
}

#[test]
fn a_segment_shorter_than_the_overlap_is_never_emptied() {
    let mut timeline = with_segments(&[(9.5, 10.3)]);
    add_transition(&mut timeline, 1.0);
    for (track, spans) in spans(&timeline) {
        assert_eq!(spans, [(9.5, 10.3)], "{track}");
    }
}

#[test]
fn a_transition_leaves_the_length_of_audio_under_it_alone() {
    let mut timeline = with_segments(&[(2.0, 28.0)]);
    add_transition(&mut timeline, 1.0);
    let audio = &timeline.audio_segments[0];
    assert_eq!((audio.start, audio.end), (2.0, 28.0));
}
