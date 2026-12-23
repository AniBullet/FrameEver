use crate::TimelineConfiguration;

const CLIP_END_TOLERANCE: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldEdge {
    BeforeHold,
    AfterHold,
}

pub fn output_time(holds: &[(f64, f64)], effective: f64, edge: HoldEdge) -> f64 {
    let mut output = effective;
    for (start, end) in holds {
        if output > *start || (edge == HoldEdge::AfterHold && output == *start) {
            output += end - start;
        } else {
            break;
        }
    }
    output
}

pub fn effective_time(holds: &[(f64, f64)], output: f64) -> f64 {
    let mut held = 0.0;
    for (start, end) in holds {
        if output <= *start {
            break;
        }
        if output <= *end {
            return start - held;
        }
        held += end - start;
    }
    output - held
}

pub fn recording_starts(recording_durations: &[f64]) -> Vec<f64> {
    recording_durations
        .iter()
        .scan(0.0, |total, duration| {
            let start = *total;
            *total += duration;
            Some(start)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipSpan {
    pub segment: usize,
    pub recording_clip: u32,
    pub source_start: f64,
    pub source_end: f64,
    pub effective_start: f64,
    pub timescale: f64,
}

impl ClipSpan {
    pub fn effective_duration(&self) -> f64 {
        (self.source_end - self.source_start) / self.timescale
    }

    pub fn effective_end(&self) -> f64 {
        self.effective_start + self.effective_duration()
    }

    pub fn effective_at(&self, source: f64) -> f64 {
        self.effective_start + (source - self.source_start) / self.timescale
    }

    pub fn source_at(&self, effective: f64) -> f64 {
        self.source_start + (effective - self.effective_start) * self.timescale
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeMap {
    pub clips: Vec<ClipSpan>,
    pub holds: Vec<(f64, f64)>,
}

impl TimeMap {
    pub fn new(timeline: &TimelineConfiguration) -> Self {
        Self::build(timeline, |_| 0.0)
    }

    pub fn of_joined_recordings(
        timeline: &TimelineConfiguration,
        recording_durations: &[f64],
    ) -> Self {
        let starts = recording_starts(recording_durations);
        Self::build(timeline, |clip| {
            starts.get(clip as usize).copied().unwrap_or(0.0)
        })
    }

    fn build(timeline: &TimelineConfiguration, recording_start: impl Fn(u32) -> f64) -> Self {
        let mut effective = 0.0;
        let clips = timeline
            .segments
            .iter()
            .enumerate()
            .map(|(index, segment)| {
                effective -= timeline
                    .effective_transition(index)
                    .map_or(0.0, |transition| transition.duration);
                let offset = recording_start(segment.recording_clip);
                let span = ClipSpan {
                    segment: index,
                    recording_clip: segment.recording_clip,
                    source_start: offset + segment.start,
                    source_end: offset + segment.end,
                    effective_start: effective,
                    timescale: segment.timescale,
                };
                let duration = segment.duration();
                if duration.is_finite() {
                    effective += duration;
                }
                span
            })
            .collect();
        Self {
            clips,
            holds: timeline.hold_windows(),
        }
    }

    pub fn output_at(&self, effective: f64, edge: HoldEdge) -> f64 {
        output_time(&self.holds, effective, edge)
    }

    pub fn effective_at(&self, output: f64) -> f64 {
        effective_time(&self.holds, output)
    }

    pub fn clip_at(&self, effective: f64) -> Option<&ClipSpan> {
        self.clips.iter().rfind(|clip| {
            clip.effective_start <= effective
                && effective <= clip.effective_end() + CLIP_END_TOLERANCE
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClipTransition, ClipTransitionType, TextLayout, TextSegment, TimelineFrameMapping,
        TimelineSegment,
    };

    struct Dice(u64);

    impl Dice {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % limit
        }

        fn between(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * self.below(10_000) as f64 / 10_000.0
        }
    }

    fn random_timeline(dice: &mut Dice) -> TimelineConfiguration {
        let mut timeline: TimelineConfiguration =
            serde_json::from_value(serde_json::json!({ "segments": [], "zoomSegments": [] }))
                .unwrap();
        for _ in 0..=dice.below(5) {
            let start = dice.between(0.0, 20.0);
            timeline.segments.push(TimelineSegment {
                recording_clip: dice.below(3) as u32,
                timescale: [0.25, 0.5, 1.0, 1.5, 2.0, 8.0][dice.below(6) as usize],
                start,
                end: start + dice.between(1.0, 12.0),
                name: None,
                speed_audio_mode: None,
                hide_cursor: None,
                voice_eq: None,
                volume: None,
            });
        }
        for index in 1..timeline.segments.len() {
            if dice.below(2) == 0 {
                timeline.transitions.push(ClipTransition {
                    segment_index: index as u32,
                    kind: ClipTransitionType::CrossFade,
                    duration: dice.between(0.1, 2.0),
                });
            }
        }
        let mut at = 0.0;
        for _ in 0..dice.below(4) {
            at += dice.between(0.0, 3.0);
            let end = at + dice.between(0.5, 2.0);
            let mut card: TextSegment =
                serde_json::from_value(serde_json::json!({ "start": at, "end": end })).unwrap();
            card.layout = TextLayout::Fullscreen;
            timeline.text_segments.push(card);
            at = end;
        }
        timeline
    }

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-6
    }

    #[test]
    fn times_survive_the_round_trip_through_cuts_speeds_transitions_and_holds() {
        let mut dice = Dice(0x5eed_f00d_cafe);
        let (mut transitions, mut holds, mut singles) = (0, 0, 0);
        for round in 0..2_000 {
            let timeline = random_timeline(&mut dice);
            let map = TimeMap::new(&timeline);
            for clip in &map.clips {
                let source = dice.between(clip.source_start, clip.source_end);
                let effective = clip.effective_at(source);
                assert!(close(clip.source_at(effective), source), "round {round}");
                for edge in [HoldEdge::BeforeHold, HoldEdge::AfterHold] {
                    let output = map.output_at(effective, edge);
                    assert!(close(map.effective_at(output), effective), "round {round}");
                }
            }
            let end = map.clips.last().unwrap().effective_end();
            assert!(close(map.output_at(end, HoldEdge::BeforeHold), {
                let held: f64 = map
                    .holds
                    .iter()
                    .filter(|hold| hold.0 < map.output_at(end, HoldEdge::BeforeHold))
                    .map(|hold| hold.1 - hold.0)
                    .sum();
                end + held
            }));
            for _ in 0..20 {
                let output = dice.between(0.0, timeline.duration());
                let effective = map.effective_at(output);
                let spans = |segment: usize, source: f64| {
                    close(map.clips[segment].source_at(effective), source)
                };
                match timeline.get_frame_mapping(output) {
                    Some(TimelineFrameMapping::Single { source, .. }) => {
                        singles += 1;
                        assert!(spans(source.segment_index, source.source_time));
                        assert!(close(map.output_at(effective, HoldEdge::AfterHold), output));
                    }
                    Some(TimelineFrameMapping::Transition {
                        outgoing, incoming, ..
                    }) => {
                        transitions += 1;
                        assert!(spans(outgoing.segment_index, outgoing.source_time));
                        assert!(spans(incoming.segment_index, incoming.source_time));
                        assert_eq!(
                            map.clip_at(effective).unwrap().segment,
                            incoming.segment_index
                        );
                    }
                    Some(TimelineFrameMapping::Hold { source, .. }) => {
                        holds += 1;
                        assert!(spans(source.segment_index, source.source_time));
                    }
                    None => {}
                }
            }
        }
        assert!(singles > 1_000 && transitions > 1_000 && holds > 1_000);
    }

    #[test]
    fn a_time_exactly_on_a_hold_lands_on_the_side_the_caller_names() {
        let holds = [(2.0, 5.0), (8.0, 9.0)];
        assert_eq!(output_time(&holds, 2.0, HoldEdge::BeforeHold), 2.0);
        assert_eq!(output_time(&holds, 2.0, HoldEdge::AfterHold), 5.0);
        assert_eq!(output_time(&holds, 5.0, HoldEdge::BeforeHold), 8.0);
        assert_eq!(output_time(&holds, 5.0, HoldEdge::AfterHold), 9.0);
        assert_eq!(output_time(&holds, 8.5, HoldEdge::AfterHold), 12.5);
        assert_eq!(output_time(&[], 4.0, HoldEdge::AfterHold), 4.0);
        for inside in [2.0, 3.5, 5.0] {
            assert_eq!(effective_time(&holds, inside), 2.0);
        }
        for inside in [2.1, 6.15, 6.83] {
            assert_eq!(effective_time(&[(2.1, 6.83)], inside), 2.1);
        }
    }

    #[test]
    fn joined_recordings_count_source_time_from_the_first_recording() {
        let mut dice = Dice(7);
        let mut timeline = random_timeline(&mut dice);
        timeline.segments.truncate(1);
        timeline.segments[0].recording_clip = 2;
        let joined = TimeMap::of_joined_recordings(&timeline, &[10.0, 20.0, 30.0]);
        let alone = TimeMap::new(&timeline);
        assert_eq!(
            joined.clips[0].source_start,
            alone.clips[0].source_start + 30.0
        );
        let unknown = TimeMap::of_joined_recordings(&timeline, &[10.0, 20.0]);
        assert_eq!(unknown, alone);
    }
}
