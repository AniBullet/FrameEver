use serde::{Deserialize, Serialize};
use specta::Type;

pub type Rect = [f32; 4];

pub const PANE_GAP_FRACTION: f32 = 0.02;

fn default_volume() -> f64 {
    1.0
}

fn is_unit_volume(volume: &f64) -> bool {
    (*volume - 1.0).abs() < f64::EPSILON
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonClip {
    #[serde(rename = "recordingSegment")]
    pub recording_clip: u32,
    pub start: f64,
    pub trim_start: f64,
    pub trim_end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default = "default_volume", skip_serializing_if = "is_unit_volume")]
    pub volume: f64,
}

impl ComparisonClip {
    pub fn duration(&self) -> f64 {
        (self.trim_end - self.trim_start).max(0.0)
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration()
    }

    pub fn volume(&self) -> f64 {
        if self.volume.is_finite() {
            self.volume.clamp(0.0, 2.0)
        } else {
            1.0
        }
    }

    pub fn source_time_at(&self, time: f64) -> Option<f64> {
        (time >= self.start && time < self.end()).then(|| self.trim_start + (time - self.start))
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ComparisonTrack {
    pub clips: Vec<ComparisonClip>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComparisonSource {
    pub clip_index: usize,
    pub recording_clip: u32,
    pub source_time: f64,
}

impl ComparisonTrack {
    pub fn is_engaged(&self) -> bool {
        !self.clips.is_empty()
    }

    pub fn source_at(&self, time: f64) -> Option<ComparisonSource> {
        self.clips
            .iter()
            .enumerate()
            .find_map(|(clip_index, clip)| {
                clip.source_time_at(time)
                    .map(|source_time| ComparisonSource {
                        clip_index,
                        recording_clip: clip.recording_clip,
                        source_time,
                    })
            })
    }

    pub fn end(&self) -> f64 {
        self.clips
            .iter()
            .map(ComparisonClip::end)
            .fold(0.0, f64::max)
    }

    pub fn free_start(&self, start: f64, duration: f64) -> f64 {
        let mut start = start.max(0.0);
        loop {
            let blocker = self
                .clips
                .iter()
                .filter(|clip| clip.start < start + duration && start < clip.end())
                .map(ComparisonClip::end)
                .fold(None, |latest: Option<f64>, end| {
                    Some(latest.map_or(end, |latest| latest.max(end)))
                });
            match blocker {
                Some(end) => start = end,
                None => return start,
            }
        }
    }

    pub fn add_clip(
        &mut self,
        recording_clip: u32,
        start: f64,
        trim_start: f64,
        trim_end: f64,
        name: Option<String>,
    ) -> ComparisonClip {
        let duration = (trim_end - trim_start).max(0.0);
        let clip = ComparisonClip {
            recording_clip,
            start: self.free_start(start, duration),
            trim_start,
            trim_end,
            name,
            muted: false,
            volume: 1.0,
        };
        self.clips.push(clip.clone());
        self.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        clip
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanGeometry {
    pub content: Rect,
    pub main_aspect: f32,
    pub comparison_aspect: f32,
    pub main_view: Rect,
}

pub const FULL_VIEW: Rect = [0.0, 0.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanePlan {
    pub bounds: Rect,
    pub crop: Rect,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComparisonPane {
    pub source: ComparisonSource,
    pub pane: PanePlan,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramePlan {
    pub main: PanePlan,
    pub comparison_bounds: Rect,
    pub comparison: Option<ComparisonPane>,
}

pub fn frame_plan(
    track: &ComparisonTrack,
    time: f64,
    geometry: &PlanGeometry,
) -> Option<FramePlan> {
    if !track.is_engaged() {
        return None;
    }
    let [left, top, right, bottom] = geometry.content;
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let first = (width - gap) / 2.0;
    let main_bounds = [left, top, left + first, bottom];
    let comparison_bounds = [left + first + gap, top, right, bottom];
    let main = PanePlan {
        bounds: main_bounds,
        crop: within(
            fill_crop(aspect_of(main_bounds), geometry.main_aspect),
            geometry.main_view,
        ),
        opacity: 1.0,
    };
    let comparison = track.source_at(time).map(|source| ComparisonPane {
        source,
        pane: PanePlan {
            bounds: comparison_bounds,
            crop: fill_crop(aspect_of(comparison_bounds), geometry.comparison_aspect),
            opacity: 1.0,
        },
    });
    Some(FramePlan {
        main,
        comparison_bounds,
        comparison,
    })
}

fn aspect_of(bounds: Rect) -> f32 {
    (bounds[2] - bounds[0]).max(f32::EPSILON) / (bounds[3] - bounds[1]).max(f32::EPSILON)
}

fn within(crop: Rect, view: Rect) -> Rect {
    let width = crop[2] - crop[0];
    let height = crop[3] - crop[1];
    [
        crop[0] + view[0] * width,
        crop[1] + view[1] * height,
        crop[0] + view[2] * width,
        crop[1] + view[3] * height,
    ]
}

pub fn fill_crop(pane_aspect: f32, source_aspect: f32) -> Rect {
    let pane_aspect = pane_aspect.max(f32::EPSILON);
    let source_aspect = source_aspect.max(f32::EPSILON);
    let (width, height) = if source_aspect > pane_aspect {
        (pane_aspect / source_aspect, 1.0)
    } else {
        (1.0, source_aspect / pane_aspect)
    };
    let left = (1.0 - width) / 2.0;
    let top = (1.0 - height) / 2.0;
    [left, top, left + width, top + height]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(recording_clip: u32, start: f64, trim_start: f64, trim_end: f64) -> ComparisonClip {
        ComparisonClip {
            recording_clip,
            start,
            trim_start,
            trim_end,
            name: None,
            muted: false,
            volume: 1.0,
        }
    }

    fn track(clips: Vec<ComparisonClip>) -> ComparisonTrack {
        ComparisonTrack { clips }
    }

    fn geometry() -> PlanGeometry {
        PlanGeometry {
            content: [0.0, 0.0, 1920.0, 1080.0],
            main_aspect: 16.0 / 9.0,
            comparison_aspect: 16.0 / 9.0,
            main_view: FULL_VIEW,
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    fn rect_close(a: Rect, b: Rect) -> bool {
        a.iter().zip(b).all(|(a, b)| close(*a, b))
    }

    #[test]
    fn a_new_clip_lands_where_asked_when_the_room_is_free() {
        let mut track = track(vec![clip(1, 0.0, 0.0, 2.0)]);
        let placed = track.add_clip(2, 5.0, 1.0, 4.0, None);
        assert_eq!(placed.start, 5.0);
        assert_eq!(placed.duration(), 3.0);
        assert_eq!(track.clips.len(), 2);
    }

    #[test]
    fn a_new_clip_moves_after_the_clip_it_would_overlap() {
        let mut track = track(vec![clip(1, 0.0, 0.0, 4.0), clip(2, 8.0, 0.0, 2.0)]);
        let placed = track.add_clip(3, 1.0, 0.0, 2.0, None);
        assert_eq!(placed.start, 4.0);
        let again = track.add_clip(4, 4.0, 0.0, 3.0, None);
        assert_eq!(again.start, 10.0);
    }

    #[test]
    fn clips_stay_in_start_order_after_adding() {
        let mut track = track(vec![clip(1, 6.0, 0.0, 2.0)]);
        track.add_clip(2, 0.0, 0.0, 2.0, None);
        let starts: Vec<f64> = track.clips.iter().map(|clip| clip.start).collect();
        assert_eq!(starts, vec![0.0, 6.0]);
    }

    #[test]
    fn a_clip_plays_the_source_between_its_trims_at_its_start() {
        let track = track(vec![clip(2, 3.0, 1.5, 4.5)]);
        assert_eq!(track.source_at(2.99), None);
        let at_start = track.source_at(3.0).unwrap();
        assert_eq!(at_start.recording_clip, 2);
        assert!((at_start.source_time - 1.5).abs() < 1e-9);
        let inside = track.source_at(4.25).unwrap();
        assert!((inside.source_time - 2.75).abs() < 1e-9);
        assert_eq!(track.source_at(6.0), None);
        assert_eq!(track.source_at(9.0), None);
        assert!((track.end() - 6.0).abs() < 1e-9);
    }

    #[test]
    fn the_second_of_two_clips_takes_over_where_the_first_ends() {
        let track = track(vec![clip(1, 0.0, 0.0, 2.0), clip(2, 2.0, 5.0, 8.0)]);
        assert_eq!(track.source_at(1.99).unwrap().recording_clip, 1);
        let second = track.source_at(2.0).unwrap();
        assert_eq!((second.clip_index, second.recording_clip), (1, 2));
        assert!((second.source_time - 5.0).abs() < 1e-9);
    }

    #[test]
    fn a_track_without_clips_leaves_the_frame_alone() {
        assert!(!ComparisonTrack::default().is_engaged());
        assert_eq!(
            frame_plan(&ComparisonTrack::default(), 1.0, &geometry()),
            None
        );
    }

    #[test]
    fn side_by_side_gives_each_video_half_of_the_content_and_fills_it_from_the_centre() {
        let track = track(vec![clip(1, 0.0, 0.0, 10.0)]);
        let plan = frame_plan(&track, 1.0, &geometry()).unwrap();
        let gap = 1080.0 * PANE_GAP_FRACTION;
        let half = (1920.0 - gap) / 2.0;
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, half, 1080.0]));
        assert!(rect_close(
            plan.comparison_bounds,
            [half + gap, 0.0, 1920.0, 1080.0]
        ));
        let comparison = plan.comparison.unwrap();
        assert!(rect_close(comparison.pane.bounds, plan.comparison_bounds));
        let pane_aspect = half / 1080.0;
        let width_fraction = pane_aspect / (16.0 / 9.0);
        let left = (1.0 - width_fraction) / 2.0;
        for crop in [plan.main.crop, comparison.pane.crop] {
            assert!(rect_close(crop, [left, 0.0, left + width_fraction, 1.0]));
        }
        assert!(close(plan.main.opacity, 1.0));
        assert!(close(comparison.pane.opacity, 1.0));
    }

    #[test]
    fn a_tall_source_is_cropped_top_and_bottom_in_its_half() {
        let track = track(vec![clip(1, 0.0, 0.0, 10.0)]);
        let geometry = PlanGeometry {
            comparison_aspect: 9.0 / 16.0,
            ..geometry()
        };
        let plan = frame_plan(&track, 1.0, &geometry).unwrap();
        let crop = plan.comparison.unwrap().pane.crop;
        assert!(close(crop[0], 0.0) && close(crop[2], 1.0));
        assert!(crop[1] > 0.1 && crop[3] < 0.9, "{crop:?}");
        assert!(close(crop[1] + crop[3], 1.0));
    }

    #[test]
    fn where_the_comparison_has_not_started_or_has_ended_only_its_bounds_remain() {
        let track = track(vec![clip(1, 2.0, 0.0, 3.0)]);
        for time in [0.5, 5.5, 20.0] {
            let plan = frame_plan(&track, time, &geometry()).unwrap();
            assert!(plan.comparison.is_none(), "t={time}");
            assert!(plan.comparison_bounds[2] - plan.comparison_bounds[0] > 900.0);
            assert!(plan.main.bounds[2] < 1000.0);
        }
        let during = frame_plan(&track, 3.0, &geometry()).unwrap();
        assert!(during.comparison.is_some());
    }

    #[test]
    fn a_zoomed_view_narrows_only_the_main_crop() {
        let track = track(vec![clip(1, 0.0, 0.0, 10.0)]);
        let plain = frame_plan(&track, 1.0, &geometry()).unwrap();
        let zoomed = frame_plan(
            &track,
            1.0,
            &PlanGeometry {
                main_view: [0.25, 0.25, 0.75, 0.75],
                ..geometry()
            },
        )
        .unwrap();
        let width = plain.main.crop[2] - plain.main.crop[0];
        let height = plain.main.crop[3] - plain.main.crop[1];
        assert!(close(
            zoomed.main.crop[2] - zoomed.main.crop[0],
            width * 0.5
        ));
        assert!(close(
            zoomed.main.crop[3] - zoomed.main.crop[1],
            height * 0.5
        ));
        assert!(close(
            zoomed.main.crop[0],
            plain.main.crop[0] + width * 0.25
        ));
        assert_eq!(
            zoomed.comparison.unwrap().pane.crop,
            plain.comparison.unwrap().pane.crop
        );
    }

    #[test]
    fn the_content_rect_decides_where_the_panes_sit() {
        let track = track(vec![clip(1, 0.0, 0.0, 10.0)]);
        let geometry = PlanGeometry {
            content: [100.0, 50.0, 1100.0, 650.0],
            ..geometry()
        };
        let plan = frame_plan(&track, 1.0, &geometry).unwrap();
        assert!(close(plan.main.bounds[0], 100.0));
        assert!(close(plan.main.bounds[1], 50.0));
        assert!(close(plan.main.bounds[3], 650.0));
        assert!(close(plan.comparison_bounds[2], 1100.0));
        assert!(plan.main.bounds[2] < plan.comparison_bounds[0]);
    }

    #[test]
    fn a_comparison_clip_that_runs_far_past_its_recording_is_pulled_back() {
        let mut project = crate::ProjectConfiguration {
            timeline: Some(crate::TimelineConfiguration {
                segments: Vec::new(),
                transitions: Vec::new(),
                zoom_segments: Vec::new(),
                scene_segments: Vec::new(),
                mask_segments: Vec::new(),
                text_segments: Vec::new(),
                caption_segments: Vec::new(),
                keyboard_segments: Vec::new(),
                audio_segments: Vec::new(),
                style_segments: Vec::new(),
                image_segments: Vec::new(),
                shape_segments: Vec::new(),
                camera3d_segments: Vec::new(),
                comparison: Some(track(vec![
                    clip(0, 0.0, 0.0, 100_000.0),
                    clip(1, 0.0, 0.0, 12.0),
                ])),
            }),
            ..Default::default()
        };
        crate::clamp_timeline_to_sources(&mut project, &[10.0, 10.0]);
        let clips = project.timeline.unwrap().comparison.unwrap().clips;
        assert!((clips[0].trim_end - 10.0).abs() < 1e-9);
        assert!((clips[1].trim_end - 12.0).abs() < 1e-9);
    }
}
