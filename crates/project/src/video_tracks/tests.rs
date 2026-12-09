use super::*;

fn clip(recording_clip: u32, start: f64, trim_start: f64, trim_end: f64) -> VideoClip {
    VideoClip {
        track: 0,
        recording_clip,
        start,
        trim_start,
        trim_end,
        name: None,
        muted: false,
        volume: 1.0,
    }
}

fn track(clips: Vec<VideoClip>) -> VideoTracks {
    let mut video = VideoTracks {
        layout: VideoLayout::preset(VideoLayoutKind::SideBySide),
        ..Default::default()
    };
    video.push_track(clips);
    video
}

fn geometry() -> PlanGeometry {
    PlanGeometry {
        content: [0.0, 0.0, 1920.0, 1080.0],
        main_aspect: 16.0 / 9.0,
        track_aspects: vec![16.0 / 9.0],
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
    let placed = track.add_clip(0, 2, 5.0, 1.0, 4.0, None);
    assert_eq!(placed.start, 5.0);
    assert_eq!(placed.duration(), 3.0);
    assert_eq!(track.clips.len(), 2);
}

#[test]
fn a_new_clip_moves_after_the_clip_it_would_overlap() {
    let mut track = track(vec![clip(1, 0.0, 0.0, 4.0), clip(2, 8.0, 0.0, 2.0)]);
    let placed = track.add_clip(0, 3, 1.0, 0.0, 2.0, None);
    assert_eq!(placed.start, 4.0);
    let again = track.add_clip(0, 4, 4.0, 0.0, 3.0, None);
    assert_eq!(again.start, 10.0);
}

#[test]
fn clips_stay_in_start_order_after_adding() {
    let mut track = track(vec![clip(1, 6.0, 0.0, 2.0)]);
    track.add_clip(0, 2, 0.0, 0.0, 2.0, None);
    let starts: Vec<f64> = track.clips.iter().map(|clip| clip.start).collect();
    assert_eq!(starts, vec![0.0, 6.0]);
}

#[test]
fn a_clip_plays_the_source_between_its_trims_at_its_start() {
    let track = track(vec![clip(2, 3.0, 1.5, 4.5)]);
    assert_eq!(track.source_at(0, 2.99), None);
    let at_start = track.source_at(0, 3.0).unwrap();
    assert_eq!(at_start.recording_clip, 2);
    assert!((at_start.source_time - 1.5).abs() < 1e-9);
    let inside = track.source_at(0, 4.25).unwrap();
    assert!((inside.source_time - 2.75).abs() < 1e-9);
    assert_eq!(track.source_at(0, 6.0), None);
    assert_eq!(track.source_at(0, 9.0), None);
    assert!((track.end() - 6.0).abs() < 1e-9);
}

#[test]
fn the_second_of_two_clips_takes_over_where_the_first_ends() {
    let track = track(vec![clip(1, 0.0, 0.0, 2.0), clip(2, 2.0, 5.0, 8.0)]);
    assert_eq!(track.source_at(0, 1.99).unwrap().recording_clip, 1);
    let second = track.source_at(0, 2.0).unwrap();
    assert_eq!((second.clip_index, second.recording_clip), (1, 2));
    assert!((second.source_time - 5.0).abs() < 1e-9);
}

#[test]
fn a_track_without_clips_leaves_the_frame_alone() {
    assert!(!VideoTracks::default().is_engaged());
    assert_eq!(frame_plan(&VideoTracks::default(), 1.0, &geometry()), None);
}

#[test]
fn side_by_side_gives_each_video_half_of_the_content_and_fills_it_from_the_centre() {
    let track = track(vec![clip(1, 0.0, 0.0, 10.0)]);
    let plan = frame_plan(&track, 1.0, &geometry()).unwrap();
    let gap = 1080.0 * PANE_GAP_FRACTION;
    let half = (1920.0 - gap) / 2.0;
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, half, 1080.0]));
    assert!(rect_close(
        plan.track_bounds[0],
        [half + gap, 0.0, 1920.0, 1080.0]
    ));
    let comparison = plan.track(0).unwrap();
    assert!(rect_close(comparison.pane.bounds, plan.track_bounds[0]));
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
        track_aspects: vec![9.0 / 16.0],
        ..geometry()
    };
    let plan = frame_plan(&track, 1.0, &geometry).unwrap();
    let crop = plan.track(0).unwrap().pane.crop;
    assert!(close(crop[0], 0.0) && close(crop[2], 1.0));
    assert!(crop[1] > 0.1 && crop[3] < 0.9, "{crop:?}");
    assert!(close(crop[1] + crop[3], 1.0));
}

#[test]
fn where_the_comparison_has_not_started_or_has_ended_only_its_bounds_remain() {
    let track = track(vec![clip(1, 2.0, 0.0, 3.0)]);
    for time in [0.5, 5.5, 20.0] {
        let plan = frame_plan(&track, time, &geometry()).unwrap();
        assert!(plan.track(0).is_none(), "t={time}");
        assert!(plan.track_bounds[0][2] - plan.track_bounds[0][0] > 900.0);
        assert!(plan.main.bounds[2] < 1000.0);
    }
    let during = frame_plan(&track, 3.0, &geometry()).unwrap();
    assert!(during.track(0).is_some());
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
        zoomed.track(0).unwrap().pane.crop,
        plain.track(0).unwrap().pane.crop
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
    assert!(close(plan.track_bounds[0][2], 1100.0));
    assert!(plan.main.bounds[2] < plan.track_bounds[0][0]);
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
            video: track(vec![clip(0, 0.0, 0.0, 100_000.0), clip(1, 0.0, 0.0, 12.0)]),
        }),
        ..Default::default()
    };
    crate::clamp_timeline_to_sources(&mut project, &[10.0, 10.0]);
    let clips = project.timeline.unwrap().video.clips.clone();
    assert!((clips[0].trim_end - 10.0).abs() < 1e-9);
    assert!((clips[1].trim_end - 12.0).abs() < 1e-9);
}

fn layout_track(layouts: Vec<VideoLayoutSegment>) -> VideoTracks {
    VideoTracks {
        layouts,
        ..track(vec![clip(1, 0.0, 0.0, 20.0)])
    }
}

fn layout(start: f64, end: f64, kind: VideoLayoutKind) -> VideoLayoutSegment {
    VideoLayoutSegment::new(start, end, kind)
}

fn plan_of(layouts: Vec<VideoLayoutSegment>, time: f64) -> FramePlan {
    frame_plan(&layout_track(layouts), time, &geometry()).unwrap()
}

const GAP: f32 = 1080.0 * PANE_GAP_FRACTION;

#[test]
fn top_and_bottom_stack_the_panes_and_fill_each_from_the_centre() {
    let plan = plan_of(vec![layout(0.0, 10.0, VideoLayoutKind::TopBottom)], 1.0);
    let half = (1080.0 - GAP) / 2.0;
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, half]));
    assert!(rect_close(
        plan.track_bounds[0],
        [0.0, half + GAP, 1920.0, 1080.0]
    ));
    let pane_aspect = 1920.0 / half;
    let height_fraction = (16.0 / 9.0) / pane_aspect;
    let top = (1.0 - height_fraction) / 2.0;
    for crop in [plan.main.crop, plan.track(0).unwrap().pane.crop] {
        assert!(rect_close(crop, [0.0, top, 1.0, top + height_fraction]));
    }
}

#[test]
fn the_divider_decides_how_much_room_each_side_gets() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::SideBySide);
    segment.divider = 30.0;
    let plan = plan_of(vec![segment.clone()], 1.0);
    let first = (1920.0 - GAP) * 0.3;
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, first, 1080.0]));
    assert!(rect_close(
        plan.track_bounds[0],
        [first + GAP, 0.0, 1920.0, 1080.0]
    ));
    segment.kind = VideoLayoutKind::TopBottom;
    segment.divider = 70.0;
    let plan = plan_of(vec![segment], 1.0);
    assert!(rect_close(
        plan.main.bounds,
        [0.0, 0.0, 1920.0, (1080.0 - GAP) * 0.7]
    ));
}

#[test]
fn a_divider_outside_its_range_is_held_inside_it() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::SideBySide);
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
        (LayoutCorner::TopLeft, [margin, margin]),
        (LayoutCorner::TopRight, [1920.0 - margin - w, margin]),
        (LayoutCorner::BottomLeft, [margin, 1080.0 - margin - h]),
        (
            LayoutCorner::BottomRight,
            [1920.0 - margin - w, 1080.0 - margin - h],
        ),
    ];
    for (corner, [x, y]) in corners {
        let mut segment = layout(0.0, 10.0, VideoLayoutKind::PictureInPicture);
        segment.corner = corner;
        let plan = plan_of(vec![segment], 1.0);
        assert!(
            rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, 1080.0]),
            "{corner:?}"
        );
        assert!(rect_close(plan.main.crop, [0.0, 0.0, 1.0, 1.0]));
        let inset = plan.track(0).unwrap().pane;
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
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::PictureInPicture);
    segment.inset = 50.0;
    let inset = plan_of(vec![segment.clone()], 1.0).track(0).unwrap().pane;
    assert!(close(inset.bounds[2] - inset.bounds[0], 960.0));
    segment.inset = 5.0;
    let inset = plan_of(vec![segment], 1.0).track(0).unwrap().pane;
    assert!(close(inset.bounds[2] - inset.bounds[0], 1920.0 * 0.15));
}

#[test]
fn wipe_shows_one_frame_split_at_the_divider() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::Wipe);
    segment.divider = 40.0;
    let plan = plan_of(vec![segment], 1.0);
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, 768.0, 1080.0]));
    assert!(rect_close(plan.main.crop, [0.0, 0.0, 0.4, 1.0]));
    let comparison = plan.track(0).unwrap().pane;
    assert!(rect_close(comparison.bounds, [768.0, 0.0, 1920.0, 1080.0]));
    assert!(rect_close(comparison.crop, [0.4, 0.0, 1.0, 1.0]));
    assert_eq!(plan.main.corners, [1.0, 0.0, 1.0, 0.0]);
    assert_eq!(comparison.corners, [0.0, 1.0, 0.0, 1.0]);
}

#[test]
fn wipe_crops_a_wider_source_once_for_the_whole_frame() {
    let segment = layout(0.0, 10.0, VideoLayoutKind::Wipe);
    let geometry = PlanGeometry {
        track_aspects: vec![21.0 / 9.0],
        ..geometry()
    };
    let plan = frame_plan(&layout_track(vec![segment]), 1.0, &geometry).unwrap();
    let comparison = plan.track(0).unwrap().pane;
    let width = (16.0 / 9.0) / (21.0 / 9.0);
    let left = (1.0 - width) / 2.0;
    assert!(close(comparison.crop[0], left + width * 0.5));
    assert!(close(comparison.crop[2], left + width));
}

#[test]
fn wipe_without_a_comparison_frame_keeps_only_the_main_side() {
    let mut track = layout_track(vec![layout(0.0, 30.0, VideoLayoutKind::Wipe)]);
    track.clips = vec![clip(1, 5.0, 0.0, 2.0)];
    let plan = frame_plan(&track, 1.0, &geometry()).unwrap();
    assert!(plan.track(0).is_none());
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, 960.0, 1080.0]));
    assert!(rect_close(plan.main.crop, [0.0, 0.0, 0.5, 1.0]));
}

#[test]
fn main_only_hides_the_comparison_and_comparison_only_hides_main() {
    let plan = plan_of(vec![layout(0.0, 10.0, VideoLayoutKind::MainOnly)], 1.0);
    assert!(rect_close(plan.main.bounds, [0.0, 0.0, 1920.0, 1080.0]));
    assert!(close(plan.main.opacity, 1.0));
    assert!(close(plan.track(0).unwrap().pane.opacity, 0.0));
    let plan = plan_of(vec![layout(0.0, 10.0, VideoLayoutKind::TrackOnly)], 1.0);
    assert!(close(plan.main.opacity, 0.0));
    let comparison = plan.track(0).unwrap().pane;
    assert!(rect_close(comparison.bounds, [0.0, 0.0, 1920.0, 1080.0]));
    assert!(close(comparison.opacity, 1.0));
}

#[test]
fn outside_every_layout_segment_the_default_side_by_side_applies() {
    let layouts = vec![layout(5.0, 8.0, VideoLayoutKind::MainOnly)];
    let plan = plan_of(layouts, 1.0);
    assert!(close(plan.main.bounds[2], (1920.0 - GAP) / 2.0));
    assert!(close(plan.main.opacity, 1.0));
}

#[test]
fn entering_a_layout_blends_from_the_default_before_its_start() {
    let mut segment = layout(2.0, 10.0, VideoLayoutKind::MainOnly);
    segment.transition_in = 1.0;
    let layouts = vec![segment];
    let before = plan_of(layouts.clone(), 0.9);
    assert!(close(before.main.bounds[2], (1920.0 - GAP) / 2.0));
    let middle = plan_of(layouts.clone(), 1.5);
    let half = (1920.0 - GAP) / 2.0;
    assert!(close(middle.main.bounds[2], (half + 1920.0) / 2.0));
    assert!(close(middle.track(0).unwrap().pane.opacity, 0.5));
    let arrived = plan_of(layouts, 2.0);
    assert!(close(arrived.main.bounds[2], 1920.0));
    assert!(close(arrived.track(0).unwrap().pane.opacity, 0.0));
}

#[test]
fn leaving_a_layout_blends_back_to_the_default_inside_its_end() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::MainOnly);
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
    let mut first = layout(0.0, 5.0, VideoLayoutKind::MainOnly);
    first.transition_out = 1.0;
    let second = layout(5.0, 10.0, VideoLayoutKind::TrackOnly);
    let layouts = vec![first, second];
    let middle = plan_of(layouts.clone(), 4.5);
    assert!(close(middle.main.opacity, 0.5));
    assert!(close(middle.track(0).unwrap().pane.opacity, 0.5));
    let after = plan_of(layouts, 5.0);
    assert!(close(after.main.opacity, 0.0));
    assert!(close(after.track(0).unwrap().pane.opacity, 1.0));
}

#[test]
fn a_blend_keeps_the_picture_undistorted_between_different_pane_shapes() {
    let mut segment = layout(2.0, 10.0, VideoLayoutKind::TopBottom);
    segment.transition_in = 1.0;
    let plan = plan_of(vec![segment], 1.5);
    let main = plan.main;
    let pane_aspect = (main.bounds[2] - main.bounds[0]) / (main.bounds[3] - main.bounds[1]);
    let crop_aspect = (main.crop[2] - main.crop[0]) / (main.crop[3] - main.crop[1]) * (16.0 / 9.0);
    assert!(
        close(pane_aspect, crop_aspect),
        "{pane_aspect} {crop_aspect}"
    );
}

#[test]
fn layout_segments_survive_serialisation_and_old_tracks_stay_unchanged() {
    let plain = VideoTracks::default();
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("layouts").is_none());
    let mut segment = layout(1.0, 3.0, VideoLayoutKind::PictureInPicture);
    segment.corner = LayoutCorner::BottomLeft;
    let track = layout_track(vec![segment]);
    let value = serde_json::to_value(&track).unwrap();
    assert_eq!(value["layouts"][0]["kind"], "pictureInPicture");
    assert_eq!(value["layouts"][0]["corner"], "bottomLeft");
    assert_eq!(serde_json::from_value::<VideoTracks>(value).unwrap(), track);
}

#[test]
fn a_layout_segment_with_only_its_span_takes_the_defaults() {
    let segment: VideoLayoutSegment =
        serde_json::from_value(serde_json::json!({ "start": 1.0, "end": 2.0 })).unwrap();
    assert_eq!(segment, layout(1.0, 2.0, VideoLayoutKind::SideBySide));
}

#[test]
fn the_divider_line_sits_in_the_middle_of_the_gap_or_on_the_wipe_edge() {
    let content = [0.0, 0.0, 1920.0, 1080.0];
    let side = divider_line(VideoLayoutKind::SideBySide, 50.0, content).unwrap();
    assert_eq!(side.axis, DividerAxis::Vertical);
    assert!(close(side.position, 960.0));
    assert!(close(side.from, 0.0) && close(side.to, 1080.0));
    let moved = divider_line(VideoLayoutKind::SideBySide, 30.0, content).unwrap();
    assert!(close(moved.position, (1920.0 - GAP) * 0.3 + GAP / 2.0));
    let stacked = divider_line(VideoLayoutKind::TopBottom, 50.0, content).unwrap();
    assert_eq!(stacked.axis, DividerAxis::Horizontal);
    assert!(close(stacked.position, 540.0));
    assert!(close(stacked.from, 0.0) && close(stacked.to, 1920.0));
    let wipe = divider_line(VideoLayoutKind::Wipe, 40.0, content).unwrap();
    assert_eq!(wipe.axis, DividerAxis::Vertical);
    assert!(close(wipe.position, 768.0));
}

#[test]
fn the_divider_line_follows_the_content_rect() {
    let content = [100.0, 50.0, 1100.0, 650.0];
    let wipe = divider_line(VideoLayoutKind::Wipe, 50.0, content).unwrap();
    assert!(close(wipe.position, 600.0));
    assert!(close(wipe.from, 50.0) && close(wipe.to, 650.0));
}

#[test]
fn layouts_without_a_split_have_no_divider_line() {
    let content = [0.0, 0.0, 1920.0, 1080.0];
    for kind in [
        VideoLayoutKind::PictureInPicture,
        VideoLayoutKind::MainOnly,
        VideoLayoutKind::TrackOnly,
    ] {
        assert_eq!(divider_line(kind, 50.0, content), None);
        assert_eq!(divider_percent_at(kind, content, 700.0, 300.0), None);
    }
}

#[test]
fn dragging_the_divider_handle_maps_the_pointer_back_to_a_percentage() {
    let content = [0.0, 0.0, 1920.0, 1080.0];
    for kind in [
        VideoLayoutKind::SideBySide,
        VideoLayoutKind::TopBottom,
        VideoLayoutKind::Wipe,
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
        divider_percent_at(VideoLayoutKind::Wipe, content, -50.0, 0.0),
        Some(10.0)
    );
    assert_eq!(
        divider_percent_at(VideoLayoutKind::Wipe, content, 5000.0, 0.0),
        Some(90.0)
    );
    assert_eq!(
        divider_percent_at(VideoLayoutKind::TopBottom, content, 0.0, 5000.0),
        Some(90.0)
    );
}

fn framed(main: Framing, comparison: Framing) -> VideoTracks {
    let mut video = track(vec![clip(1, 0.0, 0.0, 20.0)]);
    video.main_framing = main;
    video.tracks[0].framing = comparison;
    video
}

fn zoomed(zoom: f64, pan_x: f64, pan_y: f64) -> Framing {
    Framing {
        zoom,
        pan_x,
        pan_y,
        ..Framing::default()
    }
}

fn fitted(zoom: f64) -> Framing {
    Framing {
        fit: FramingFit::Fit,
        zoom,
        ..Framing::default()
    }
}

fn plan_with(track: &VideoTracks, geometry: &PlanGeometry) -> FramePlan {
    frame_plan(track, 1.0, geometry).unwrap()
}

#[test]
fn zooming_a_half_crops_it_towards_its_centre() {
    let track = framed(Framing::default(), zoomed(2.0, 0.0, 0.0));
    let plain = plan_with(&framed(Framing::default(), Framing::default()), &geometry());
    let plan = plan_with(&track, &geometry());
    let before = plain.track(0).unwrap().pane.crop;
    let after = plan.track(0).unwrap().pane.crop;
    assert!(close(after[2] - after[0], (before[2] - before[0]) / 2.0));
    assert!(close(after[3] - after[1], (before[3] - before[1]) / 2.0));
    assert!(close(
        (after[0] + after[2]) / 2.0,
        (before[0] + before[2]) / 2.0
    ));
    assert_eq!(plan.main.crop, plain.main.crop);
}

#[test]
fn panning_moves_the_picture_with_the_pointer_and_stops_at_the_edge() {
    let right = plan_with(
        &framed(zoomed(2.0, 1.0, 0.0), Framing::default()),
        &geometry(),
    );
    let left = plan_with(
        &framed(zoomed(2.0, -1.0, 0.0), Framing::default()),
        &geometry(),
    );
    let plain = plan_with(
        &framed(zoomed(2.0, 0.0, 0.0), Framing::default()),
        &geometry(),
    );
    assert!(right.main.crop[0] < plain.main.crop[0]);
    assert!(left.main.crop[2] > plain.main.crop[2]);
    assert!(left.main.crop[2] <= 1.001);
    assert!(right.main.crop[0] >= -0.001);
}

#[test]
fn a_pan_at_full_stretch_shows_exactly_the_far_edge_of_the_source() {
    let source = PlanGeometry {
        main_aspect: 16.0 / 9.0,
        track_aspects: vec![((1920.0 - GAP) / 2.0) / 1080.0],
        ..geometry()
    };
    let right = plan_with(&framed(Framing::default(), zoomed(2.0, 1.0, 1.0)), &source);
    let crop = right.track(0).unwrap().pane.crop;
    assert!(close(crop[0], 0.0) && close(crop[1], 0.0), "{crop:?}");
    assert!(close(crop[2], 0.5) && close(crop[3], 0.5), "{crop:?}");
    let left = plan_with(
        &framed(Framing::default(), zoomed(2.0, -1.0, -1.0)),
        &source,
    );
    let crop = left.track(0).unwrap().pane.crop;
    assert!(close(crop[2], 1.0) && close(crop[3], 1.0), "{crop:?}");
}

#[test]
fn a_pan_without_slack_does_nothing() {
    let exact = PlanGeometry {
        main_aspect: ((1920.0 - GAP) / 2.0) / 1080.0,
        ..geometry()
    };
    let still = plan_with(&framed(zoomed(1.0, 0.0, 0.0), Framing::default()), &exact);
    let pushed = plan_with(&framed(zoomed(1.0, 1.0, -1.0), Framing::default()), &exact);
    assert_eq!(still.main.crop, pushed.main.crop);
}

#[test]
fn zoom_and_pan_outside_their_range_are_held_inside_it() {
    let wild = plan_with(
        &framed(zoomed(9.0, 5.0, -7.0), Framing::default()),
        &geometry(),
    );
    let held = plan_with(
        &framed(zoomed(3.0, 1.0, -1.0), Framing::default()),
        &geometry(),
    );
    assert_eq!(wild.main.crop, held.main.crop);
    let under = plan_with(
        &framed(zoomed(0.2, 0.0, 0.0), Framing::default()),
        &geometry(),
    );
    let one = plan_with(
        &framed(zoomed(1.0, 0.0, 0.0), Framing::default()),
        &geometry(),
    );
    assert_eq!(under.main.crop, one.main.crop);
    let broken = plan_with(
        &framed(
            zoomed(f64::NAN, f64::INFINITY, f64::NAN),
            Framing::default(),
        ),
        &geometry(),
    );
    assert_eq!(broken.main.crop, one.main.crop);
}

#[test]
fn fit_keeps_the_whole_wide_picture_and_leaves_borders_above_and_below() {
    let wide = PlanGeometry {
        track_aspects: vec![21.0 / 9.0],
        ..geometry()
    };
    let track = framed(Framing::default(), fitted(1.0));
    let plan = plan_with(&track, &wide);
    let pane = plan.track(0).unwrap().pane;
    assert!(
        rect_close(pane.crop, [0.0, 0.0, 1.0, 1.0]),
        "{:?}",
        pane.crop
    );
    let window = plan.track_bounds[0];
    let half = (1920.0 - GAP) / 2.0;
    assert!(close(window[0], half + GAP) && close(window[2], 1920.0));
    let height = half / (21.0 / 9.0);
    assert!(close(window[3] - window[1], height), "{window:?}");
    assert!(close((window[1] + window[3]) / 2.0, 540.0));
}

#[test]
fn fit_keeps_the_whole_tall_picture_and_leaves_borders_at_the_sides() {
    let tall = PlanGeometry {
        track_aspects: vec![9.0 / 16.0],
        ..geometry()
    };
    let plan = plan_with(&framed(Framing::default(), fitted(1.0)), &tall);
    let pane = plan.track(0).unwrap().pane;
    assert!(rect_close(pane.crop, [0.0, 0.0, 1.0, 1.0]));
    assert!(close(pane.bounds[3] - pane.bounds[1], 1080.0));
    assert!(close(pane.bounds[2] - pane.bounds[0], 1080.0 * 9.0 / 16.0));
}

#[test]
fn zooming_a_fitted_picture_grows_it_until_it_fills_the_half_again() {
    let wide = PlanGeometry {
        track_aspects: vec![21.0 / 9.0],
        ..geometry()
    };
    let one = plan_with(&framed(Framing::default(), fitted(1.0)), &wide);
    let two = plan_with(&framed(Framing::default(), fitted(2.0)), &wide);
    let rows = |plan: &FramePlan| plan.track_bounds[0][3] - plan.track_bounds[0][1];
    assert!(rows(&two) > rows(&one) * 1.9);
    let three = plan_with(&framed(Framing::default(), fitted(3.0)), &wide);
    assert!(close(rows(&three), 1080.0));
    let crop = three.track(0).unwrap().pane.crop;
    assert!(crop[0] > 0.0 && crop[1] > 0.0, "{crop:?}");
}

#[test]
fn each_half_keeps_its_own_framing() {
    let track = framed(zoomed(2.0, 0.0, 0.0), fitted(1.0));
    let plain = plan_with(&framed(Framing::default(), Framing::default()), &geometry());
    let plan = plan_with(&track, &geometry());
    assert!(plan.main.crop[2] - plan.main.crop[0] < plain.main.crop[2] - plain.main.crop[0]);
    assert!(rect_close(plan.track(0).unwrap().pane.crop, FULL_VIEW));
    assert!(rect_close(plain.main.bounds, plan.main.bounds));
    assert!(plan.track_bounds[0][3] - plan.track_bounds[0][1] < 1080.0);
}

#[test]
fn a_zoom_in_a_wipe_continues_across_the_whole_frame() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::Wipe);
    segment.divider = 50.0;
    let mut track = framed(zoomed(2.0, 0.0, 0.0), zoomed(2.0, 0.0, 0.0));
    track.layouts = vec![segment];
    let plan = plan_with(&track, &geometry());
    assert!(
        rect_close(plan.main.crop, [0.25, 0.25, 0.5, 0.75]),
        "{:?}",
        plan.main.crop
    );
    assert!(rect_close(
        plan.track(0).unwrap().pane.crop,
        [0.5, 0.25, 0.75, 0.75]
    ));
}

#[test]
fn the_main_zoom_view_still_applies_on_top_of_the_framing() {
    let track = framed(zoomed(2.0, 0.0, 0.0), Framing::default());
    let with_view = frame_plan(
        &track,
        1.0,
        &PlanGeometry {
            main_view: [0.0, 0.0, 0.5, 0.5],
            ..geometry()
        },
    )
    .unwrap();
    let without = plan_with(&track, &geometry());
    let width = without.main.crop[2] - without.main.crop[0];
    assert!(close(
        with_view.main.crop[2] - with_view.main.crop[0],
        width / 2.0
    ));
}

#[test]
fn framing_is_only_written_once_it_differs_from_the_default() {
    let plain = track(Vec::new());
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("mainFraming").is_none());
    assert!(value["tracks"][0].get("framing").is_none());
    let track = framed(Framing::default(), zoomed(1.5, 0.25, -0.5));
    let value = serde_json::to_value(&track).unwrap();
    assert_eq!(value["tracks"][0]["framing"]["zoom"], 1.5);
    assert!(value.get("mainFraming").is_none());
    assert_eq!(serde_json::from_value::<VideoTracks>(value).unwrap(), track);
    let fit: VideoTracks = serde_json::from_value(serde_json::json!({
        "tracks": [],
        "mainFraming": { "fit": "fit" }
    }))
    .unwrap();
    assert_eq!(fit.main_framing.fit, FramingFit::Fit);
    assert_eq!(fit.main_framing.zoom, 1.0);
}

const RATE: u32 = 48_000;

fn sounding(clips: Vec<VideoClip>) -> VideoTracks {
    let mut track = track(clips);
    track.tracks[0].muted = false;
    track
}

#[test]
fn the_comparison_track_is_silent_until_it_is_unmuted() {
    let silent = track(vec![clip(1, 0.0, 0.0, 4.0)]);
    assert!(silent.tracks[0].muted && !silent.main_audio.muted);
    assert_eq!(silent.audio_slices(RATE, 0, 48_000), Vec::new());
    assert_eq!(silent.main_gain(), 1.0);
    let loud = sounding(vec![clip(1, 0.0, 0.0, 4.0)]);
    assert_eq!(loud.audio_slices(RATE, 0, 48_000).len(), 1);
}

#[test]
fn a_slice_maps_output_time_onto_the_trimmed_source() {
    let track = sounding(vec![clip(3, 1.0, 2.0, 5.0)]);
    let slices = track.audio_slices(RATE, 24_000, 48_000);
    assert_eq!(
        slices,
        vec![AudioSlice {
            track: 0,
            recording_clip: 3,
            out_offset: 24_000,
            count: 24_000,
            source_sample: 96_000,
            gain: 1.0,
        }]
    );
    let inside = track.audio_slices(RATE, 72_000, 1000);
    assert_eq!(inside[0].out_offset, 0);
    assert_eq!(inside[0].source_sample, 96_000 + 24_000);
    assert_eq!(track.audio_slices(RATE, 0, 48_000), Vec::new());
    assert_eq!(track.audio_slices(RATE, 4 * 48_000, 1000), Vec::new());
    let tail = track.audio_slices(RATE, 4 * 48_000 - 500, 1000);
    assert_eq!(tail[0].count, 500);
}

#[test]
fn a_muted_or_silent_clip_and_the_track_volume_decide_the_gain() {
    let mut quiet = clip(1, 0.0, 0.0, 4.0);
    quiet.volume = 0.5;
    let mut muted = clip(2, 0.0, 0.0, 4.0);
    muted.muted = true;
    let mut silent = clip(3, 0.0, 0.0, 4.0);
    silent.volume = 0.0;
    let mut loud = clip(4, 0.0, 0.0, 4.0);
    loud.volume = 9.0;
    let mut track = sounding(vec![quiet, muted, silent, loud]);
    track.tracks[0].volume = 0.5;
    let slices = track.audio_slices(RATE, 0, 1000);
    let gains: Vec<_> = slices
        .iter()
        .map(|slice| (slice.recording_clip, slice.gain))
        .collect();
    assert_eq!(gains, vec![(1, 0.25), (4, 1.0)]);
}

#[test]
fn the_clip_track_can_be_muted_or_turned_down_on_its_own() {
    let mut track = sounding(vec![clip(1, 0.0, 0.0, 4.0)]);
    track.main_audio.volume = 0.5;
    assert_eq!(track.main_gain(), 0.5);
    track.main_audio.muted = true;
    assert_eq!(track.main_gain(), 0.0);
    assert_eq!(track.audio_slices(RATE, 0, 1000).len(), 1);
    track.main_audio.volume = 7.0;
    track.main_audio.muted = false;
    assert_eq!(track.main_gain(), 2.0);
}

#[test]
fn audio_settings_are_only_written_once_they_differ_from_the_default() {
    let plain = track(Vec::new());
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("mainAudio").is_none());
    assert!(value["tracks"][0].get("muted").is_none());
    let mut track = sounding(vec![]);
    track.main_audio.muted = true;
    let value = serde_json::to_value(&track).unwrap();
    assert_eq!(value["tracks"][0]["muted"], false);
    assert_eq!(value["mainAudio"]["muted"], true);
    assert_eq!(serde_json::from_value::<VideoTracks>(value).unwrap(), track);
}

#[test]
fn a_point_belongs_to_the_half_whose_window_holds_it() {
    let plan = plan_with(&framed(Framing::default(), Framing::default()), &geometry());
    assert_eq!(plan.pictures.hit(100.0, 500.0), Some(Picture::Main));
    assert_eq!(plan.pictures.hit(1800.0, 500.0), Some(Picture::Track(0)));
    assert_eq!(plan.pictures.hit(960.0, 500.0), None);
    assert_eq!(plan.pictures.hit(-5.0, 500.0), None);
}

#[test]
fn the_comparison_wins_where_the_inset_sits_over_the_main_picture() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::PictureInPicture);
    segment.inset = 0.3;
    let track = layout_track(vec![segment]);
    let plan = plan_with(&track, &geometry());
    let inset = plan.track_bounds[0];
    let inside = ((inset[0] + inset[2]) / 2.0, (inset[1] + inset[3]) / 2.0);
    assert_eq!(
        plan.pictures.hit(inside.0, inside.1),
        Some(Picture::Track(0))
    );
    assert_eq!(plan.pictures.hit(10.0, 540.0), Some(Picture::Main));
}

#[test]
fn a_half_that_is_not_showing_cannot_be_hit() {
    let mut segment = layout(0.0, 10.0, VideoLayoutKind::MainOnly);
    segment.transition_in = 0.0;
    let track = layout_track(vec![segment]);
    let plan = plan_with(&track, &geometry());
    assert_eq!(plan.pictures.hit(960.0, 540.0), Some(Picture::Main));
}

#[test]
fn the_slack_is_how_far_the_picture_can_slide_before_its_edge_shows() {
    let exact = PlanGeometry {
        track_aspects: vec![((1920.0 - GAP) / 2.0) / 1080.0],
        ..geometry()
    };
    let plain = plan_with(&framed(Framing::default(), Framing::default()), &exact);
    assert!(close(plain.pictures.areas[1].slack[0], 0.0));
    let zoomed = plan_with(&framed(Framing::default(), zoomed(2.0, 0.0, 0.0)), &exact);
    let half = (1920.0 - GAP) / 2.0;
    assert!(close(zoomed.pictures.areas[1].slack[0], half / 2.0));
    assert!(close(zoomed.pictures.areas[1].slack[1], 540.0));
}

#[test]
fn dragging_moves_the_picture_with_the_pointer_and_stops_at_the_edges() {
    let start = zoomed(2.0, 0.0, 0.0);
    let moved = start.dragged([100.0, -50.0], [400.0, 200.0]);
    assert!(close(moved.pan_x as f32, 0.25) && close(moved.pan_y as f32, -0.25));
    let past = start.dragged([5000.0, 5000.0], [400.0, 200.0]);
    assert_eq!((past.pan_x, past.pan_y), (1.0, 1.0));
    assert_eq!(start.dragged([100.0, 100.0], [0.0, 0.0]), start);
    assert_eq!(start.dragged([f32::NAN, 1.0], [400.0, 200.0]).pan_x, 0.0);
}

#[test]
fn zooming_by_a_factor_stays_inside_the_range() {
    let framing = zoomed(1.0, 0.5, 0.0);
    assert!(close(framing.zoomed_by(1.5).zoom as f32, 1.5));
    assert_eq!(framing.zoomed_by(100.0).zoom, 3.0);
    assert_eq!(framing.zoomed_by(0.01).zoom, 1.0);
    assert_eq!(framing.zoomed_by(f64::NAN), framing);
    assert_eq!(framing.zoomed_by(2.0).pan_x, 0.5);
}

#[test]
fn each_picture_is_reached_by_name() {
    let mut video = track(Vec::new());
    video.framing_mut(Picture::Track(0)).unwrap().zoom = 2.0;
    assert_eq!(video.framing(Picture::Track(0)).unwrap().zoom, 2.0);
    assert_eq!(video.framing(Picture::Main).unwrap().zoom, 1.0);
    assert!(video.framing(Picture::Track(1)).is_none());
    assert_eq!(
        Picture::from_index(Picture::Track(3).index()),
        Picture::Track(3)
    );
}

fn tracks_of(count: usize) -> VideoTracks {
    let mut video = VideoTracks::default();
    for recording_clip in 0..count {
        video.push_track(vec![clip(recording_clip as u32 + 1, 0.0, 0.0, 20.0)]);
    }
    video
}

fn tracks_geometry(count: usize) -> PlanGeometry {
    PlanGeometry {
        track_aspects: vec![16.0 / 9.0; count],
        ..geometry()
    }
}

fn windows(video: &VideoTracks) -> Vec<Rect> {
    let count = video.tracks.len();
    frame_plan(video, 1.0, &tracks_geometry(count))
        .unwrap()
        .pictures
        .areas
        .iter()
        .map(|area| area.window)
        .collect()
}

#[test]
fn new_tracks_sit_in_the_bottom_right_corner_side_by_side_without_covering_each_other() {
    let video = tracks_of(3);
    let windows = windows(&video);
    assert!(rect_close(windows[0], [0.0, 0.0, 1920.0, 1080.0]));
    let margin = 1920.0 * PICTURE_IN_PICTURE_MARGIN;
    let (width, height) = (1920.0 * 0.3, 1080.0 * 0.3);
    assert!(rect_close(
        windows[1],
        [
            1920.0 - margin - width,
            1080.0 - margin - height,
            1920.0 - margin,
            1080.0 - margin
        ]
    ));
    assert!(close(windows[2][2], windows[1][0] - margin));
    assert!(close(windows[2][1], windows[1][1]));
    assert!(close(windows[3][3], windows[1][1] - margin));
    for (index, a) in windows.iter().enumerate().skip(1) {
        for b in windows.iter().skip(index + 1) {
            let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn a_higher_track_is_drawn_over_a_lower_one_and_main_is_drawn_first() {
    let mut video = tracks_of(2);
    for track in 0..2 {
        video
            .layout
            .set_placement(track + 1, Placement::shown([0.25, 0.25, 0.75, 0.75]));
    }
    let plan = frame_plan(&video, 1.0, &tracks_geometry(2)).unwrap();
    assert_eq!(plan.pictures.hit(960.0, 540.0), Some(Picture::Track(0)));
    assert_eq!(plan.pictures.hit(100.0, 100.0), Some(Picture::Main));
    let order: Vec<usize> = plan.drawing_order().map(|pane| pane.source.track).collect();
    assert_eq!(order, vec![1, 0]);
}

#[test]
fn two_picture_presets_place_main_and_the_chosen_track_and_leave_the_others_where_they_are() {
    let mut video = tracks_of(3);
    let corner = windows(&video)[1];
    video.layout = VideoLayout {
        track: 1,
        ..VideoLayout::preset(VideoLayoutKind::SideBySide)
    };
    let placed = windows(&video);
    let half = (1920.0 - GAP) / 2.0;
    assert!(rect_close(placed[0], [0.0, 0.0, half, 1080.0]));
    assert!(rect_close(placed[2], [half + GAP, 0.0, 1920.0, 1080.0]));
    assert!(rect_close(placed[1], corner));

    video.layout.kind = VideoLayoutKind::MainOnly;
    let plan = frame_plan(&video, 1.0, &tracks_geometry(3)).unwrap();
    assert!(
        plan.pictures.areas[1..]
            .iter()
            .all(|area| !area.is_showing())
    );
}

#[test]
fn grid_gives_every_picture_an_equal_cell_by_how_many_there_are() {
    let mut four = tracks_of(3);
    four.layout = VideoLayout::preset(VideoLayoutKind::Grid);
    let cell_width = (1920.0 - GAP) / 2.0;
    let cell_height = (1080.0 - GAP) / 2.0;
    let placed = windows(&four);
    assert!(rect_close(placed[0], [0.0, 0.0, cell_width, cell_height]));
    assert!(rect_close(
        placed[1],
        [cell_width + GAP, 0.0, 1920.0, cell_height]
    ));
    assert!(rect_close(
        placed[2],
        [0.0, cell_height + GAP, cell_width, 1080.0]
    ));
    assert!(rect_close(
        placed[3],
        [cell_width + GAP, cell_height + GAP, 1920.0, 1080.0]
    ));

    let mut five = tracks_of(4);
    five.layout = VideoLayout::preset(VideoLayoutKind::Grid);
    let placed = windows(&five);
    let third = (1920.0 - 2.0 * GAP) / 3.0;
    assert!(close(placed[0][2] - placed[0][0], third));
    assert!(close(placed[4][0], third + GAP));
    assert!(close(placed[4][1], cell_height + GAP));
}

#[test]
fn one_large_two_small_puts_main_on_the_left_and_stacks_the_tracks_on_the_right() {
    let mut video = tracks_of(2);
    video.layout = VideoLayout::preset(VideoLayoutKind::Feature);
    let placed = windows(&video);
    let split = (1920.0 - GAP) * 2.0 / 3.0;
    let cell = (1080.0 - GAP) / 2.0;
    assert!(rect_close(placed[0], [0.0, 0.0, split, 1080.0]));
    assert!(rect_close(placed[1], [split + GAP, 0.0, 1920.0, cell]));
    assert!(rect_close(
        placed[2],
        [split + GAP, cell + GAP, 1920.0, 1080.0]
    ));
}

#[test]
fn group_presets_are_offered_from_three_pictures() {
    assert_eq!(
        VideoLayoutKind::offered_for(2),
        VideoLayoutKind::PAIRS.to_vec()
    );
    let three = VideoLayoutKind::offered_for(3);
    assert!(three.contains(&VideoLayoutKind::Grid) && three.contains(&VideoLayoutKind::Feature));
}

#[test]
fn moving_a_picture_frees_the_layout_and_keeps_every_other_picture_where_it_was() {
    let mut video = tracks_of(2);
    video.layout = VideoLayout::preset(VideoLayoutKind::SideBySide);
    let before = frame_plan(&video, 1.0, &tracks_geometry(2)).unwrap();
    let content = geometry().content;
    let moved = video.layout.with_window(
        &before.pictures,
        content,
        Picture::Track(0),
        [100.0, 100.0, 580.0, 370.0],
    );
    assert_eq!(moved.kind, VideoLayoutKind::Free);
    video.layout = moved;
    let after = windows(&video);
    assert!(rect_close(after[1], [100.0, 100.0, 580.0, 370.0]));
    assert!(rect_close(after[0], before.pictures.areas[0].window));
    assert!(rect_close(after[2], before.pictures.areas[2].window));
}

#[test]
fn a_hidden_picture_stays_hidden_once_the_layout_is_freed() {
    let mut video = tracks_of(2);
    video.layout = VideoLayout::preset(VideoLayoutKind::MainOnly);
    let before = frame_plan(&video, 1.0, &tracks_geometry(2)).unwrap();
    video.layout = video.layout.freed(&before.pictures, geometry().content);
    let after = frame_plan(&video, 1.0, &tracks_geometry(2)).unwrap();
    assert!(after.pictures.areas[0].is_showing());
    assert!(!after.pictures.areas[1].is_showing());
    assert!(!after.pictures.areas[2].is_showing());
}

#[test]
fn removing_a_track_drops_its_place_and_keeps_the_rest_pointing_at_their_tracks() {
    let mut video = tracks_of(3);
    video
        .layout
        .set_placement(1, Placement::shown([0.0, 0.0, 0.2, 0.2]));
    video
        .layout
        .set_placement(3, Placement::shown([0.5, 0.5, 0.9, 0.9]));
    video.layouts = vec![VideoLayoutSegment {
        track: 2,
        ..layout(0.0, 5.0, VideoLayoutKind::Wipe)
    }];
    video.remove_track(0);
    assert_eq!(video.tracks.len(), 2);
    assert_eq!(video.clips[0].recording_clip, 2);
    assert_eq!(video.clips[0].track, 0);
    assert_eq!(video.clips[1].track, 1);
    assert_eq!(video.layout.placement(1), None);
    assert_eq!(
        video.layout.placement(2),
        Some(&Placement::shown([0.5, 0.5, 0.9, 0.9]))
    );
    assert_eq!(video.layouts[0].track, 1);
    video.remove_track(1);
    video.remove_track(0);
    assert_eq!(video, VideoTracks::default());
}

#[test]
fn a_layout_change_blends_every_picture_together() {
    let mut video = tracks_of(2);
    let mut segment = layout(2.0, 10.0, VideoLayoutKind::Grid);
    segment.transition_in = 1.0;
    video.layouts = vec![segment];
    let start = windows(&video);
    let at = |time| {
        frame_plan(&video, time, &tracks_geometry(2))
            .unwrap()
            .pictures
            .areas
            .iter()
            .map(|area| area.window)
            .collect::<Vec<_>>()
    };
    let middle = at(1.5);
    let end = at(2.5);
    for picture in 0..3 {
        for side in 0..4 {
            let low = start[picture][side].min(end[picture][side]) - 0.01;
            let high = start[picture][side].max(end[picture][side]) + 0.01;
            assert!((low..=high).contains(&middle[picture][side]));
        }
    }
    assert!(!rect_close(start[1], end[1]));
}

#[test]
fn moving_a_picture_keeps_it_inside_the_frame() {
    let content = [0.0, 0.0, 1000.0, 500.0];
    let window = [600.0, 300.0, 900.0, 450.0];
    assert_eq!(
        moved_window(window, [50.0, -100.0], content),
        [650.0, 200.0, 950.0, 350.0]
    );
    assert_eq!(
        moved_window(window, [400.0, 200.0], content),
        [700.0, 350.0, 1000.0, 500.0]
    );
    assert_eq!(
        moved_window(window, [-900.0, -900.0], content),
        [0.0, 0.0, 300.0, 150.0]
    );
}

#[test]
fn resizing_a_picture_holds_the_opposite_corner_and_its_shape_from_a_tenth_to_the_edge() {
    let content = [0.0, 0.0, 1000.0, 500.0];
    let window = [600.0, 300.0, 900.0, 450.0];
    let near = |got: [f32; 4], want: [f32; 4]| {
        assert!(
            got.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < 1e-3),
            "{got:?} != {want:?}"
        );
    };
    near(
        resized_window(window, LayoutCorner::TopLeft, [300.0, 200.0], content),
        [300.0, 150.0, 900.0, 450.0],
    );
    near(
        resized_window(window, LayoutCorner::BottomRight, [5000.0, 5000.0], content),
        [600.0, 300.0, 1000.0, 500.0],
    );
    near(
        resized_window(window, LayoutCorner::BottomRight, [600.0, 300.0], content),
        [600.0, 300.0, 700.0, 350.0],
    );
}
