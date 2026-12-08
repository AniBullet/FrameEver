use serde::{Deserialize, Serialize};
use specta::Type;

mod layout;

pub use layout::*;

pub type Rect = [f32; 4];

pub const PANE_GAP_FRACTION: f32 = 0.02;
pub const PICTURE_IN_PICTURE_MARGIN: f32 = 0.03;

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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<ComparisonLayoutSegment>,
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
    pub corners: [f32; 4],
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
    let blend = layout_blend(&track.layouts, time);
    let (main, comparison) = if blend.progress >= 1.0 || blend.from == blend.to {
        panes_for(blend.to, geometry)
    } else {
        let (from_main, from_comparison) = panes_for(blend.from, geometry);
        let (to_main, to_comparison) = panes_for(blend.to, geometry);
        (
            from_main.mix(to_main, blend.progress),
            from_comparison.mix(to_comparison, blend.progress),
        )
    };
    let mut main = main.resolve();
    main.crop = within(main.crop, geometry.main_view);
    let comparison_pane = comparison.resolve();
    let comparison_bounds = comparison_pane.bounds;
    Some(FramePlan {
        main,
        comparison_bounds,
        comparison: track.source_at(time).map(|source| ComparisonPane {
            source,
            pane: comparison_pane,
        }),
    })
}

#[derive(Clone, Copy)]
struct PaneSpec {
    window: Rect,
    frame: Rect,
    opacity: f32,
    corners: [f32; 4],
}

impl PaneSpec {
    fn filling(window: Rect, basis: Rect, source_aspect: f32) -> Self {
        Self {
            window,
            frame: covering_frame(basis, source_aspect),
            opacity: 1.0,
            corners: [1.0; 4],
        }
    }

    fn hidden(mut self) -> Self {
        self.opacity = 0.0;
        self
    }

    fn mix(self, other: PaneSpec, progress: f32) -> Self {
        Self {
            window: mix_rect(self.window, other.window, progress),
            frame: mix_rect(self.frame, other.frame, progress),
            opacity: mix_f32(self.opacity, other.opacity, progress),
            corners: std::array::from_fn(|index| {
                mix_f32(self.corners[index], other.corners[index], progress)
            }),
        }
    }

    fn resolve(self) -> PanePlan {
        let visible = [
            self.window[0].max(self.frame[0]),
            self.window[1].max(self.frame[1]),
            self.window[2]
                .min(self.frame[2])
                .max(self.window[0].max(self.frame[0])),
            self.window[3]
                .min(self.frame[3])
                .max(self.window[1].max(self.frame[1])),
        ];
        let width = (self.frame[2] - self.frame[0]).max(f32::EPSILON);
        let height = (self.frame[3] - self.frame[1]).max(f32::EPSILON);
        PanePlan {
            bounds: visible,
            crop: [
                (visible[0] - self.frame[0]) / width,
                (visible[1] - self.frame[1]) / height,
                (visible[2] - self.frame[0]) / width,
                (visible[3] - self.frame[1]) / height,
            ],
            opacity: self.opacity,
            corners: self.corners,
        }
    }
}

fn panes_for(state: LayoutState, geometry: &PlanGeometry) -> (PaneSpec, PaneSpec) {
    let [left, top, right, bottom] = geometry.content;
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let full = geometry.content;
    let main_aspect = geometry.main_aspect;
    let comparison_aspect = geometry.comparison_aspect;
    match state.kind {
        ComparisonLayoutKind::SideBySide => {
            let first = left + (width - gap) * state.divider;
            let main = [left, top, first, bottom];
            let comparison = [first + gap, top, right, bottom];
            (
                PaneSpec::filling(main, main, main_aspect),
                PaneSpec::filling(comparison, comparison, comparison_aspect),
            )
        }
        ComparisonLayoutKind::TopBottom => {
            let first = top + (height - gap) * state.divider;
            let main = [left, top, right, first];
            let comparison = [left, first + gap, right, bottom];
            (
                PaneSpec::filling(main, main, main_aspect),
                PaneSpec::filling(comparison, comparison, comparison_aspect),
            )
        }
        ComparisonLayoutKind::PictureInPicture => {
            let inset_width = width * state.inset;
            let inset_height = height * state.inset;
            let margin = width * PICTURE_IN_PICTURE_MARGIN;
            let x = if state.corner.is_right() {
                right - margin - inset_width
            } else {
                left + margin
            };
            let y = if state.corner.is_bottom() {
                bottom - margin - inset_height
            } else {
                top + margin
            };
            let inset = [x, y, x + inset_width, y + inset_height];
            (
                PaneSpec::filling(full, full, main_aspect),
                PaneSpec::filling(inset, inset, comparison_aspect),
            )
        }
        ComparisonLayoutKind::Wipe => {
            let split = left + width * state.divider;
            let mut main = PaneSpec::filling([left, top, split, bottom], full, main_aspect);
            main.corners = [1.0, 0.0, 1.0, 0.0];
            let mut comparison =
                PaneSpec::filling([split, top, right, bottom], full, comparison_aspect);
            comparison.corners = [0.0, 1.0, 0.0, 1.0];
            (main, comparison)
        }
        ComparisonLayoutKind::MainOnly => (
            PaneSpec::filling(full, full, main_aspect),
            PaneSpec::filling(full, full, comparison_aspect).hidden(),
        ),
        ComparisonLayoutKind::ComparisonOnly => (
            PaneSpec::filling(full, full, main_aspect).hidden(),
            PaneSpec::filling(full, full, comparison_aspect),
        ),
    }
}

fn covering_frame(basis: Rect, source_aspect: f32) -> Rect {
    let width = (basis[2] - basis[0]).max(f32::EPSILON);
    let height = (basis[3] - basis[1]).max(f32::EPSILON);
    let source_aspect = source_aspect.max(f32::EPSILON);
    let (frame_width, frame_height) = if source_aspect > width / height {
        (height * source_aspect, height)
    } else {
        (width, width / source_aspect)
    };
    let x = basis[0] + (width - frame_width) / 2.0;
    let y = basis[1] + (height - frame_height) / 2.0;
    [x, y, x + frame_width, y + frame_height]
}

fn mix_f32(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

fn mix_rect(from: Rect, to: Rect, progress: f32) -> Rect {
    std::array::from_fn(|index| mix_f32(from[index], to[index], progress))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DividerLine {
    pub axis: DividerAxis,
    pub position: f32,
    pub from: f32,
    pub to: f32,
}

pub fn divider_line(
    kind: ComparisonLayoutKind,
    divider_percent: f64,
    content: Rect,
) -> Option<DividerLine> {
    let [left, top, right, bottom] = content;
    let (width, height) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let fraction = clamped_divider(divider_percent) / 100.0;
    let gap = width.min(height) * PANE_GAP_FRACTION;
    match kind {
        ComparisonLayoutKind::SideBySide => Some(DividerLine {
            axis: DividerAxis::Vertical,
            position: left + (width - gap) * fraction + gap / 2.0,
            from: top,
            to: bottom,
        }),
        ComparisonLayoutKind::TopBottom => Some(DividerLine {
            axis: DividerAxis::Horizontal,
            position: top + (height - gap) * fraction + gap / 2.0,
            from: left,
            to: right,
        }),
        ComparisonLayoutKind::Wipe => Some(DividerLine {
            axis: DividerAxis::Vertical,
            position: left + width * fraction,
            from: top,
            to: bottom,
        }),
        _ => None,
    }
}

pub fn divider_percent_at(
    kind: ComparisonLayoutKind,
    content: Rect,
    x: f32,
    y: f32,
) -> Option<f64> {
    let [left, top, right, bottom] = content;
    let (width, height) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let fraction = match kind {
        ComparisonLayoutKind::SideBySide => (x - left - gap / 2.0) / (width - gap).max(1.0),
        ComparisonLayoutKind::TopBottom => (y - top - gap / 2.0) / (height - gap).max(1.0),
        ComparisonLayoutKind::Wipe => (x - left) / width,
        _ => return None,
    };
    Some(f64::from(clamped_divider(f64::from(fraction) * 100.0)))
}

fn clamped_divider(percent: f64) -> f32 {
    let percent = if percent.is_finite() {
        percent
    } else {
        DEFAULT_DIVIDER
    };
    percent.clamp(DIVIDER_RANGE.0, DIVIDER_RANGE.1) as f32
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
        ComparisonTrack {
            clips,
            layouts: Vec::new(),
        }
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

    fn layout_track(layouts: Vec<ComparisonLayoutSegment>) -> ComparisonTrack {
        ComparisonTrack {
            clips: vec![clip(1, 0.0, 0.0, 20.0)],
            layouts,
        }
    }

    fn layout(start: f64, end: f64, kind: ComparisonLayoutKind) -> ComparisonLayoutSegment {
        ComparisonLayoutSegment::new(start, end, kind)
    }

    fn plan_of(layouts: Vec<ComparisonLayoutSegment>, time: f64) -> FramePlan {
        frame_plan(&layout_track(layouts), time, &geometry()).unwrap()
    }

    const GAP: f32 = 1080.0 * PANE_GAP_FRACTION;

    #[test]
    fn top_and_bottom_stack_the_panes_and_fill_each_from_the_centre() {
        let plan = plan_of(
            vec![layout(0.0, 10.0, ComparisonLayoutKind::TopBottom)],
            1.0,
        );
        let half = (1080.0 - GAP) / 2.0;
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, half]));
        assert!(rect_close(
            plan.comparison_bounds,
            [0.0, half + GAP, 1920.0, 1080.0]
        ));
        let pane_aspect = 1920.0 / half;
        let height_fraction = (16.0 / 9.0) / pane_aspect;
        let top = (1.0 - height_fraction) / 2.0;
        for crop in [plan.main.crop, plan.comparison.unwrap().pane.crop] {
            assert!(rect_close(crop, [0.0, top, 1.0, top + height_fraction]));
        }
    }

    #[test]
    fn the_divider_decides_how_much_room_each_side_gets() {
        let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::SideBySide);
        segment.divider = 30.0;
        let plan = plan_of(vec![segment.clone()], 1.0);
        let first = (1920.0 - GAP) * 0.3;
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, first, 1080.0]));
        assert!(rect_close(
            plan.comparison_bounds,
            [first + GAP, 0.0, 1920.0, 1080.0]
        ));
        segment.kind = ComparisonLayoutKind::TopBottom;
        segment.divider = 70.0;
        let plan = plan_of(vec![segment], 1.0);
        assert!(rect_close(
            plan.main.bounds,
            [0.0, 0.0, 1920.0, (1080.0 - GAP) * 0.7]
        ));
    }

    #[test]
    fn a_divider_outside_its_range_is_held_inside_it() {
        let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::SideBySide);
        segment.divider = 2.0;
        let plan = plan_of(vec![segment.clone()], 1.0);
        assert!(close(plan.main.bounds[2], (1920.0 - GAP) * 0.1));
        segment.divider = 150.0;
        let plan = plan_of(vec![segment.clone()], 1.0);
        assert!(close(plan.main.bounds[2], (1920.0 - GAP) * 0.9));
        segment.divider = f64::NAN;
        let plan = plan_of(vec![segment], 1.0);
        assert!(close(plan.main.bounds[2], (1920.0 - GAP) * 0.5));
    }

    #[test]
    fn picture_in_picture_keeps_main_full_and_puts_the_comparison_in_the_chosen_corner() {
        let margin = 1920.0 * 0.03;
        let (w, h) = (1920.0 * 0.3, 1080.0 * 0.3);
        let corners = [
            (ComparisonCorner::TopLeft, [margin, margin]),
            (ComparisonCorner::TopRight, [1920.0 - margin - w, margin]),
            (ComparisonCorner::BottomLeft, [margin, 1080.0 - margin - h]),
            (
                ComparisonCorner::BottomRight,
                [1920.0 - margin - w, 1080.0 - margin - h],
            ),
        ];
        for (corner, [x, y]) in corners {
            let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::PictureInPicture);
            segment.corner = corner;
            let plan = plan_of(vec![segment], 1.0);
            assert!(
                rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, 1080.0]),
                "{corner:?}"
            );
            assert!(rect_close(plan.main.crop, [0.0, 0.0, 1.0, 1.0]));
            let inset = plan.comparison.unwrap().pane;
            assert!(
                rect_close(inset.bounds, [x, y, x + w, y + h]),
                "{corner:?} {:?}",
                inset.bounds
            );
            assert!(rect_close(inset.crop, [0.0, 0.0, 1.0, 1.0]));
        }
    }

    #[test]
    fn the_inset_size_scales_the_picture_in_picture() {
        let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::PictureInPicture);
        segment.inset = 50.0;
        let inset = plan_of(vec![segment.clone()], 1.0).comparison.unwrap().pane;
        assert!(close(inset.bounds[2] - inset.bounds[0], 960.0));
        segment.inset = 5.0;
        let inset = plan_of(vec![segment], 1.0).comparison.unwrap().pane;
        assert!(close(inset.bounds[2] - inset.bounds[0], 1920.0 * 0.15));
    }

    #[test]
    fn wipe_shows_one_frame_split_at_the_divider() {
        let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::Wipe);
        segment.divider = 40.0;
        let plan = plan_of(vec![segment], 1.0);
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, 768.0, 1080.0]));
        assert!(rect_close(plan.main.crop, [0.0, 0.0, 0.4, 1.0]));
        let comparison = plan.comparison.unwrap().pane;
        assert!(rect_close(comparison.bounds, [768.0, 0.0, 1920.0, 1080.0]));
        assert!(rect_close(comparison.crop, [0.4, 0.0, 1.0, 1.0]));
        assert_eq!(plan.main.corners, [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(comparison.corners, [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn wipe_crops_a_wider_source_once_for_the_whole_frame() {
        let segment = layout(0.0, 10.0, ComparisonLayoutKind::Wipe);
        let geometry = PlanGeometry {
            comparison_aspect: 21.0 / 9.0,
            ..geometry()
        };
        let plan = frame_plan(&layout_track(vec![segment]), 1.0, &geometry).unwrap();
        let comparison = plan.comparison.unwrap().pane;
        let width = (16.0 / 9.0) / (21.0 / 9.0);
        let left = (1.0 - width) / 2.0;
        assert!(close(comparison.crop[0], left + width * 0.5));
        assert!(close(comparison.crop[2], left + width));
    }

    #[test]
    fn wipe_without_a_comparison_frame_keeps_only_the_main_side() {
        let mut track = layout_track(vec![layout(0.0, 30.0, ComparisonLayoutKind::Wipe)]);
        track.clips = vec![clip(1, 5.0, 0.0, 2.0)];
        let plan = frame_plan(&track, 1.0, &geometry()).unwrap();
        assert!(plan.comparison.is_none());
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, 960.0, 1080.0]));
        assert!(rect_close(plan.main.crop, [0.0, 0.0, 0.5, 1.0]));
    }

    #[test]
    fn main_only_hides_the_comparison_and_comparison_only_hides_main() {
        let plan = plan_of(vec![layout(0.0, 10.0, ComparisonLayoutKind::MainOnly)], 1.0);
        assert!(rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, 1080.0]));
        assert!(close(plan.main.opacity, 1.0));
        assert!(close(plan.comparison.unwrap().pane.opacity, 0.0));
        let plan = plan_of(
            vec![layout(0.0, 10.0, ComparisonLayoutKind::ComparisonOnly)],
            1.0,
        );
        assert!(close(plan.main.opacity, 0.0));
        let comparison = plan.comparison.unwrap().pane;
        assert!(rect_close(comparison.bounds, [0.0, 0.0, 1920.0, 1080.0]));
        assert!(close(comparison.opacity, 1.0));
    }

    #[test]
    fn outside_every_layout_segment_the_default_side_by_side_applies() {
        let layouts = vec![layout(5.0, 8.0, ComparisonLayoutKind::MainOnly)];
        let plan = plan_of(layouts, 1.0);
        assert!(close(plan.main.bounds[2], (1920.0 - GAP) / 2.0));
        assert!(close(plan.main.opacity, 1.0));
    }

    #[test]
    fn entering_a_layout_blends_from_the_default_before_its_start() {
        let mut segment = layout(2.0, 10.0, ComparisonLayoutKind::MainOnly);
        segment.transition_in = 1.0;
        let layouts = vec![segment];
        let before = plan_of(layouts.clone(), 0.9);
        assert!(close(before.main.bounds[2], (1920.0 - GAP) / 2.0));
        let middle = plan_of(layouts.clone(), 1.5);
        let half = (1920.0 - GAP) / 2.0;
        assert!(close(middle.main.bounds[2], (half + 1920.0) / 2.0));
        assert!(close(middle.comparison.unwrap().pane.opacity, 0.5));
        let arrived = plan_of(layouts, 2.0);
        assert!(close(arrived.main.bounds[2], 1920.0));
        assert!(close(arrived.comparison.unwrap().pane.opacity, 0.0));
    }

    #[test]
    fn leaving_a_layout_blends_back_to_the_default_inside_its_end() {
        let mut segment = layout(0.0, 10.0, ComparisonLayoutKind::MainOnly);
        segment.transition_out = 1.0;
        let layouts = vec![segment];
        let steady = plan_of(layouts.clone(), 8.9);
        assert!(close(steady.main.bounds[2], 1920.0));
        let middle = plan_of(layouts.clone(), 9.5);
        let half = (1920.0 - GAP) / 2.0;
        assert!(close(middle.main.bounds[2], (half + 1920.0) / 2.0));
        let after = plan_of(layouts, 10.5);
        assert!(close(after.main.bounds[2], half));
    }

    #[test]
    fn back_to_back_layouts_blend_directly_into_each_other() {
        let mut first = layout(0.0, 5.0, ComparisonLayoutKind::MainOnly);
        first.transition_out = 1.0;
        let second = layout(5.0, 10.0, ComparisonLayoutKind::ComparisonOnly);
        let layouts = vec![first, second];
        let middle = plan_of(layouts.clone(), 4.5);
        assert!(close(middle.main.opacity, 0.5));
        assert!(close(middle.comparison.unwrap().pane.opacity, 0.5));
        let after = plan_of(layouts, 5.0);
        assert!(close(after.main.opacity, 0.0));
        assert!(close(after.comparison.unwrap().pane.opacity, 1.0));
    }

    #[test]
    fn a_blend_keeps_the_picture_undistorted_between_different_pane_shapes() {
        let mut segment = layout(2.0, 10.0, ComparisonLayoutKind::TopBottom);
        segment.transition_in = 1.0;
        let plan = plan_of(vec![segment], 1.5);
        let main = plan.main;
        let pane_aspect = (main.bounds[2] - main.bounds[0]) / (main.bounds[3] - main.bounds[1]);
        let crop_aspect =
            (main.crop[2] - main.crop[0]) / (main.crop[3] - main.crop[1]) * (16.0 / 9.0);
        assert!(
            close(pane_aspect, crop_aspect),
            "{pane_aspect} {crop_aspect}"
        );
    }

    #[test]
    fn layout_segments_survive_serialisation_and_old_tracks_stay_unchanged() {
        let plain = ComparisonTrack::default();
        let value = serde_json::to_value(&plain).unwrap();
        assert!(value.get("layouts").is_none());
        let mut segment = layout(1.0, 3.0, ComparisonLayoutKind::PictureInPicture);
        segment.corner = ComparisonCorner::BottomLeft;
        let track = layout_track(vec![segment]);
        let value = serde_json::to_value(&track).unwrap();
        assert_eq!(value["layouts"][0]["kind"], "pictureInPicture");
        assert_eq!(value["layouts"][0]["corner"], "bottomLeft");
        assert_eq!(
            serde_json::from_value::<ComparisonTrack>(value).unwrap(),
            track
        );
    }

    #[test]
    fn a_layout_segment_with_only_its_span_takes_the_defaults() {
        let segment: ComparisonLayoutSegment =
            serde_json::from_value(serde_json::json!({ "start": 1.0, "end": 2.0 })).unwrap();
        assert_eq!(segment, layout(1.0, 2.0, ComparisonLayoutKind::SideBySide));
    }

    #[test]
    fn the_divider_line_sits_in_the_middle_of_the_gap_or_on_the_wipe_edge() {
        let content = [0.0, 0.0, 1920.0, 1080.0];
        let side = divider_line(ComparisonLayoutKind::SideBySide, 50.0, content).unwrap();
        assert_eq!(side.axis, DividerAxis::Vertical);
        assert!(close(side.position, 960.0));
        assert!(close(side.from, 0.0) && close(side.to, 1080.0));
        let moved = divider_line(ComparisonLayoutKind::SideBySide, 30.0, content).unwrap();
        assert!(close(moved.position, (1920.0 - GAP) * 0.3 + GAP / 2.0));
        let stacked = divider_line(ComparisonLayoutKind::TopBottom, 50.0, content).unwrap();
        assert_eq!(stacked.axis, DividerAxis::Horizontal);
        assert!(close(stacked.position, 540.0));
        assert!(close(stacked.from, 0.0) && close(stacked.to, 1920.0));
        let wipe = divider_line(ComparisonLayoutKind::Wipe, 40.0, content).unwrap();
        assert_eq!(wipe.axis, DividerAxis::Vertical);
        assert!(close(wipe.position, 768.0));
    }

    #[test]
    fn the_divider_line_follows_the_content_rect() {
        let content = [100.0, 50.0, 1100.0, 650.0];
        let wipe = divider_line(ComparisonLayoutKind::Wipe, 50.0, content).unwrap();
        assert!(close(wipe.position, 600.0));
        assert!(close(wipe.from, 50.0) && close(wipe.to, 650.0));
    }

    #[test]
    fn layouts_without_a_split_have_no_divider_line() {
        let content = [0.0, 0.0, 1920.0, 1080.0];
        for kind in [
            ComparisonLayoutKind::PictureInPicture,
            ComparisonLayoutKind::MainOnly,
            ComparisonLayoutKind::ComparisonOnly,
        ] {
            assert_eq!(divider_line(kind, 50.0, content), None);
            assert_eq!(divider_percent_at(kind, content, 700.0, 300.0), None);
        }
    }

    #[test]
    fn dragging_the_divider_handle_maps_the_pointer_back_to_a_percentage() {
        let content = [0.0, 0.0, 1920.0, 1080.0];
        for kind in [
            ComparisonLayoutKind::SideBySide,
            ComparisonLayoutKind::TopBottom,
            ComparisonLayoutKind::Wipe,
        ] {
            for percent in [10.0, 25.0, 50.0, 73.0, 90.0] {
                let line = divider_line(kind, percent, content).unwrap();
                let (x, y) = match line.axis {
                    DividerAxis::Vertical => (line.position, 300.0),
                    DividerAxis::Horizontal => (700.0, line.position),
                };
                let back = divider_percent_at(kind, content, x, y).unwrap();
                assert!((back - percent).abs() < 0.2, "{kind:?} {percent} -> {back}");
            }
        }
    }

    #[test]
    fn dragging_past_the_ends_holds_the_divider_inside_ten_to_ninety() {
        let content = [0.0, 0.0, 1920.0, 1080.0];
        assert_eq!(
            divider_percent_at(ComparisonLayoutKind::Wipe, content, -50.0, 0.0),
            Some(10.0)
        );
        assert_eq!(
            divider_percent_at(ComparisonLayoutKind::Wipe, content, 5000.0, 0.0),
            Some(90.0)
        );
        assert_eq!(
            divider_percent_at(ComparisonLayoutKind::TopBottom, content, 0.0, 5000.0),
            Some(90.0)
        );
    }
}
