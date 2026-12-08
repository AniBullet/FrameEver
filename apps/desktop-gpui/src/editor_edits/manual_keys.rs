use frameever_project::{
    KeyPressDisplay, KeyboardData, KeyboardTrackSegment, MANUAL_KEYBOARD_PREFIX, ManualKeyRun,
    ProjectConfiguration, is_manual_keyboard_segment, manual_key_length, manual_key_presses,
    manual_key_text,
};

fn manual_run_spans(runs: &[ManualKeyRun], start: f64, end: f64) -> Vec<(f64, f64)> {
    let requested = runs
        .last()
        .map_or(0.0, |run| run.offset + run.length)
        .max(1e-9);
    let scale = ((end - start) / requested).min(1.0);
    runs.iter()
        .map(|run| {
            let run_start = start + run.offset * scale;
            (run_start, (run_start + run.length * scale).min(end))
        })
        .collect()
}

fn manual_run_keys(run: &ManualKeyRun, span: f64) -> Vec<KeyPressDisplay> {
    let scale = if run.length > 0.0 {
        (span / run.length).clamp(0.0, 1.0)
    } else {
        1.0
    };
    manual_key_presses(&run.text)
        .into_iter()
        .map(|mut key| {
            key.time_offset *= scale;
            key
        })
        .collect()
}

pub fn fit_manual_keys(mut keys: Vec<KeyPressDisplay>, span: f64) -> Vec<KeyPressDisplay> {
    let needed = manual_key_length(&keys);
    let last = keys
        .iter()
        .map(|key| key.time_offset / 1000.0)
        .fold(0.0_f64, f64::max);
    if needed <= span || last <= 0.0 {
        return keys;
    }
    let read = needed - last;
    let scale = if span > read {
        (span - read) / last
    } else {
        span / needed
    }
    .clamp(0.0, 1.0);
    for key in &mut keys {
        key.time_offset *= scale;
    }
    keys
}

pub fn regenerated_track(
    current: &[KeyboardTrackSegment],
    generated: Vec<KeyboardTrackSegment>,
) -> Vec<KeyboardTrackSegment> {
    let mut track = generated;
    track.extend(
        current
            .iter()
            .filter(|segment| is_manual_keyboard_segment(segment))
            .cloned(),
    );
    track.sort_by(|a, b| a.start.total_cmp(&b.start));
    track
}

pub fn next_manual_key_number(project: &ProjectConfiguration) -> u64 {
    project.timeline.as_ref().map_or(0, |timeline| {
        timeline
            .keyboard_segments
            .iter()
            .filter_map(|segment| {
                segment
                    .id
                    .strip_prefix(MANUAL_KEYBOARD_PREFIX)?
                    .parse::<u64>()
                    .ok()
            })
            .max()
            .map_or(0, |last| last + 1)
    })
}

pub fn add_manual_key_runs(
    project: &mut ProjectConfiguration,
    start: f64,
    end: f64,
    runs: &[ManualKeyRun],
) -> Option<String> {
    if runs.is_empty() {
        return None;
    }
    let next = next_manual_key_number(project);
    let spans = manual_run_spans(runs, start, end);
    let keyboard = project.keyboard.get_or_insert_with(KeyboardData::default);
    keyboard.settings.enabled = true;
    let timeline = project.timeline.as_mut()?;
    for (index, (run, &(run_start, run_end))) in runs.iter().zip(&spans).enumerate() {
        let segment = KeyboardTrackSegment {
            id: format!("{MANUAL_KEYBOARD_PREFIX}{}", next + index as u64),
            start: run_start,
            end: run_end,
            display_text: run.text.clone(),
            keys: manual_run_keys(run, run_end - run_start),
            fade_duration_override: None,
            position_override: None,
            color_override: None,
            background_color_override: None,
            font_size_override: None,
            uppercase_override: None,
        };
        let at = timeline
            .keyboard_segments
            .partition_point(|other| other.start <= run_start);
        timeline.keyboard_segments.insert(at, segment);
    }
    Some(format!("{MANUAL_KEYBOARD_PREFIX}{next}"))
}

pub fn edit_manual_key_text(segment: &mut KeyboardTrackSegment, text: &str, room_end: f64) -> bool {
    let manual = is_manual_keyboard_segment(segment);
    let text = if manual {
        manual_key_text(text)
    } else {
        text.to_string()
    };
    if segment.display_text == text {
        return false;
    }
    if manual {
        let keys = manual_key_presses(&text);
        let needed = manual_key_length(&keys);
        if segment.end - segment.start < needed {
            segment.end = (segment.start + needed).min(room_end).max(segment.end);
        }
        segment.keys = fit_manual_keys(keys, segment.end - segment.start);
    }
    segment.display_text = text;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameever_project::{KeyboardTrackSegment, ProjectConfiguration, manual_key_runs};

    fn project_with_manual_ids(ids: &[&str]) -> ProjectConfiguration {
        let segments: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                serde_json::json!({
                    "id": id,
                    "start": index as f64 * 10.0,
                    "end": index as f64 * 10.0 + 1.0,
                    "displayText": "x",
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "start": 0.0, "end": 100.0, "timescale": 1.0 }],
                "zoomSegments": [],
                "keyboardSegments": segments,
            }
        }))
        .unwrap()
    }

    fn keyboard_segments(project: &ProjectConfiguration) -> &[KeyboardTrackSegment] {
        &project.timeline.as_ref().unwrap().keyboard_segments
    }

    #[test]
    fn typed_words_land_as_manual_segments_back_to_back() {
        let mut project = project_with_manual_ids(&[]);
        let runs = manual_key_runs("hello big world", "words");
        let length = runs.last().map(|run| run.offset + run.length).unwrap();

        let first = add_manual_key_runs(&mut project, 2.0, 2.0 + length, &runs).unwrap();

        assert_eq!(first, "kb-manual-0");
        let added = keyboard_segments(&project);
        let ids: Vec<_> = added.iter().map(|segment| segment.id.as_str()).collect();
        assert_eq!(ids, ["kb-manual-0", "kb-manual-1", "kb-manual-2"]);
        let texts: Vec<_> = added
            .iter()
            .map(|segment| segment.display_text.as_str())
            .collect();
        assert_eq!(texts, ["hello", "big", "world"]);
        for (segment, run) in added.iter().zip(&runs) {
            assert!((segment.start - (2.0 + run.offset)).abs() < 1e-9);
            assert!(!segment.keys.is_empty());
        }
        assert!(project.keyboard.as_ref().unwrap().settings.enabled);
    }

    #[test]
    fn new_ids_continue_after_the_highest_manual_one() {
        let mut project = project_with_manual_ids(&["kb-manual-4", "kb-3"]);
        let runs = manual_key_runs("hi", "sentence");
        let length = runs.last().map(|run| run.offset + run.length).unwrap();

        let first = add_manual_key_runs(&mut project, 50.0, 50.0 + length, &runs).unwrap();

        assert_eq!(first, "kb-manual-5");
        let starts: Vec<_> = keyboard_segments(&project)
            .iter()
            .map(|s| s.start)
            .collect();
        assert!(starts.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn runs_given_less_room_press_inside_their_segment() {
        let mut project = project_with_manual_ids(&[]);
        let runs = manual_key_runs("one two three four", "words");
        let length = runs.last().map(|run| run.offset + run.length).unwrap();

        add_manual_key_runs(&mut project, 1.0, 1.0 + length / 2.0, &runs).unwrap();

        for segment in keyboard_segments(&project) {
            let span = segment.end - segment.start;
            assert!(segment.end <= 1.0 + length / 2.0 + 1e-9);
            for key in &segment.keys {
                assert!(
                    key.time_offset / 1000.0 <= span + 1e-9,
                    "{} presses at {} in {span}",
                    segment.display_text,
                    key.time_offset
                );
            }
        }
    }

    #[test]
    fn regenerating_keeps_the_hand_made_keys_in_time_order() {
        let project = project_with_manual_ids(&["kb-manual-0", "kb-3", "kb-manual-1"]);
        let current = keyboard_segments(&project);
        let generated = vec![
            current[1].clone(),
            KeyboardTrackSegment {
                id: "kb-fresh".into(),
                start: 5.0,
                ..current[1].clone()
            },
        ];

        let merged = regenerated_track(current, generated);

        let ids: Vec<_> = merged.iter().map(|segment| segment.id.as_str()).collect();
        assert_eq!(ids, ["kb-manual-0", "kb-fresh", "kb-3", "kb-manual-1"]);
    }

    #[test]
    fn regenerating_with_no_hand_made_keys_is_just_the_generated_ones() {
        let project = project_with_manual_ids(&["kb-3"]);
        let current = keyboard_segments(&project);
        let merged = regenerated_track(current, Vec::new());
        assert!(merged.is_empty());
    }

    #[test]
    fn fitting_squeezes_presses_only_when_the_span_is_short() {
        let keys = frameever_project::manual_key_presses("hello world and a longer line");
        let needed = frameever_project::manual_key_length(&keys);
        assert_eq!(
            format!("{:?}", fit_manual_keys(keys.clone(), needed + 1.0)),
            format!("{keys:?}")
        );

        let squeezed = fit_manual_keys(keys.clone(), needed * 0.75);
        let last = |keys: &[frameever_project::KeyPressDisplay]| {
            keys.iter().map(|key| key.time_offset).fold(0.0, f64::max)
        };
        assert!(last(&squeezed) < last(&keys));
        assert!(frameever_project::manual_key_length(&squeezed) <= needed * 0.75 + 1e-6);
    }

    #[test]
    fn text_edited_on_a_manual_key_regrows_its_presses_and_end() {
        let mut project = project_with_manual_ids(&["kb-manual-0"]);
        let segment = &mut project.timeline.as_mut().unwrap().keyboard_segments[0];

        let changed = edit_manual_key_text(segment, "a much longer line of typing", 60.0);

        assert!(changed);
        assert_eq!(segment.display_text, "a much longer line of typing");
        let needed = frameever_project::manual_key_length(&frameever_project::manual_key_presses(
            "a much longer line of typing",
        ));
        assert!(segment.end - segment.start >= needed - 1e-9);
        assert_eq!(
            segment.keys.len(),
            "a much longer line of typing".chars().count()
        );
    }

    #[test]
    fn a_manual_shortcut_written_in_words_shows_as_its_keys() {
        let mut project = project_with_manual_ids(&["kb-manual-0"]);
        let segment = &mut project.timeline.as_mut().unwrap().keyboard_segments[0];

        assert!(edit_manual_key_text(segment, "cmd+shift+p", 60.0));

        assert_eq!(segment.display_text, "⌘⇧P");
    }

    #[test]
    fn text_edited_on_a_recorded_key_only_changes_its_label() {
        let mut project = project_with_manual_ids(&["kb-3"]);
        let segment = &mut project.timeline.as_mut().unwrap().keyboard_segments[0];
        let before = (segment.end, format!("{:?}", segment.keys));

        assert!(edit_manual_key_text(segment, "Cmd K", 60.0));
        assert!(!edit_manual_key_text(segment, "Cmd K", 60.0));

        assert_eq!(segment.display_text, "Cmd K");
        assert_eq!((segment.end, format!("{:?}", segment.keys)), before);
    }
}
