use super::*;
use crate::editor_clips::ImportDestination;
use crate::editor_panels::VideoHeader;

impl EditorWindow {
    pub(super) fn video_tracks_enabled(&self) -> bool {
        !self.is_audio_only()
            && self
                .project
                .timeline
                .as_ref()
                .is_some_and(|timeline| !timeline.video.tracks.is_empty())
    }

    pub(crate) fn set_video_header(&mut self, header: Option<VideoHeader>, cx: &mut Context<Self>) {
        if header.is_some() {
            self.set_selection(None, cx);
        }
        if self.video_header != header {
            self.video_header = header;
            self.sidebar.scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub(crate) fn add_video_track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_audio_only() {
            return;
        }
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            return;
        }
        let mut track = None;
        let added = self.edit(
            |timeline| {
                track = Some(timeline.video.add_track());
                true
            },
            window,
            cx,
        );
        if added {
            if let Some(track) = track {
                self.set_video_header(Some(VideoHeader::Track(track)), cx);
            }
            self.note_edit("add-video-track", Some(TrackKind::VideoTrack));
        }
    }

    pub(crate) fn remove_video_track(
        &mut self,
        track: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed = self.edit(
            |timeline| timeline.video.remove_track(track).is_some(),
            window,
            cx,
        );
        if removed {
            self.hovered_gutter = None;
            self.note_edit("remove-video-track", Some(TrackKind::VideoTrack));
        }
    }

    pub(crate) fn add_video_layout_at(
        &mut self,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((start, end)) = timeline::new_layout_segment(&self.timeline, time) else {
            return false;
        };
        let mut index = None;
        let added = self.edit(
            |timeline| {
                let pictures = timeline.video.pictures();
                let kind = if pictures >= frameever_project::VideoLayoutKind::MIN_GROUP_PICTURES {
                    frameever_project::VideoLayoutKind::Grid
                } else {
                    frameever_project::VideoLayoutKind::SideBySide
                };
                index = edits::insert_layout_segment(
                    timeline,
                    frameever_project::VideoLayoutSegment::new(start, end, kind),
                );
                index.is_some()
            },
            window,
            cx,
        );
        let Some(index) = index.filter(|_| added) else {
            return false;
        };
        self.set_selection(Some(Selection::single(TrackKind::VideoLayout, index)), cx);
        self.seek_to_time(time.clamp(start, end), cx);
        self.view.preview_time = None;
        self.note_edit("add-video-layout", Some(TrackKind::VideoLayout));
        true
    }

    pub(crate) fn open_video_menu(
        &mut self,
        origin: Point<Pixels>,
        track: usize,
        start: f64,
        removes_track: bool,
        cx: &mut Context<Self>,
    ) {
        if self.clips.is_importing() || !self.video_tracks_enabled() {
            return;
        }
        self.clips.import_destination = ImportDestination::VideoTrack {
            track,
            start: start.max(0.0),
        };
        self.clips.import_menu_removes_track = removes_track;
        self.clips.import_menu = Some(origin);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::editor_edits::Gesture;
    use gpui::{AppContext, Context, Entity, IntoElement, Render, Window, div};

    use crate::editor_edits as edits;
    use crate::editor_timeline::TrackKind;
    use crate::editor_window::EditorWindow;
    use frameever_project::{
        LayoutTarget, TimelineConfiguration, VideoClip, VideoLayoutKind, VideoLayoutSegment,
        VideoTracks,
    };

    struct View {
        editor: Entity<EditorWindow>,
        _project: tempfile::TempDir,
    }

    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn fixture(
        cx: &mut gpui::TestAppContext,
    ) -> (Entity<EditorWindow>, &mut gpui::VisualTestContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let editor = cx.new(|cx| EditorWindow::new(path, window, cx));
            editor.update(cx, |editor, _| {
                editor.project = serde_json::from_value(serde_json::json!({
                    "timeline": {
                        "segments": [{ "start": 0.0, "end": 20.0, "timescale": 1.0 }],
                        "zoomSegments": []
                    }
                }))
                .unwrap();
                editor.clip_display_durations = vec![20.0];
                editor.total = 20.0;
                editor.ready_without_engine = true;
                editor.history = edits::ProjectHistory::new(editor.project.clone());
            });
            View {
                editor,
                _project: directory,
            }
        });
        (view.read_with(cx, |view, _| view.editor.clone()), cx)
    }

    fn track_count(editor: &EditorWindow) -> usize {
        editor
            .project
            .timeline
            .as_ref()
            .map_or(0, |timeline| timeline.video.tracks.len())
    }

    fn video_rows(editor: &EditorWindow) -> Vec<(TrackKind, u32)> {
        editor
            .timeline
            .rows
            .iter()
            .map(|row| (row.kind, row.lane))
            .collect()
    }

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

    fn timeline(clips: Vec<VideoClip>) -> TimelineConfiguration {
        let mut timeline: TimelineConfiguration = serde_json::from_value(serde_json::json!({
            "segments": [{ "start": 0.0, "end": 20.0, "timescale": 1.0 }],
            "zoomSegments": []
        }))
        .unwrap();
        timeline.video.push_track(clips);
        timeline
    }

    #[gpui::test]
    fn every_add_makes_another_track_and_adding_or_removing_one_is_one_undo_step(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            assert_eq!(editor.tracks.video, 0);
            editor.add_video_track(window, cx);
            editor.add_video_track(window, cx);
            editor.add_video_track(window, cx);
            assert_eq!(track_count(editor), 3);
            assert_eq!(editor.tracks.video, 3);

            editor.undo(window, cx);
            assert_eq!(track_count(editor), 2);
            assert_eq!(editor.tracks.video, 2);
            editor.redo(window, cx);
            assert_eq!(track_count(editor), 3);

            editor.remove_video_track(1, window, cx);
            assert_eq!(track_count(editor), 2);
            editor.undo(window, cx);
            assert_eq!(track_count(editor), 3);

            for _ in 0..3 {
                editor.remove_video_track(0, window, cx);
            }
            assert_eq!(track_count(editor), 0);
            assert!(
                !editor
                    .timeline
                    .rows
                    .iter()
                    .any(|row| matches!(row.kind, TrackKind::VideoTrack | TrackKind::VideoLayout))
            );
        });
    }

    #[gpui::test]
    fn the_video_rows_sit_in_order_under_the_clip_row_with_the_layout_row_last(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            editor.add_video_track(window, cx);
            let rows = video_rows(editor);
            assert_eq!(
                rows[..4],
                [
                    (TrackKind::Clip, 0),
                    (TrackKind::VideoTrack, 0),
                    (TrackKind::VideoTrack, 1),
                    (TrackKind::VideoLayout, 0),
                ]
            );
        });
    }

    #[gpui::test]
    fn removing_a_middle_track_takes_its_clips_and_moves_the_higher_ones_down(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            let timeline = editor.project.timeline.as_mut().unwrap();
            timeline.video.add_clip(0, 1, 0.0, 0.0, 2.0, None);
            timeline.video.add_clip(1, 2, 0.0, 0.0, 2.0, None);
            timeline.video.add_clip(2, 3, 0.0, 0.0, 2.0, None);
            editor.history = crate::editor_edits::ProjectHistory::new(editor.project.clone());
            editor.remove_video_track(1, window, cx);
            let clips: Vec<_> = editor
                .project
                .timeline
                .as_ref()
                .unwrap()
                .video
                .clips
                .iter()
                .map(|clip| (clip.track, clip.recording_clip))
                .collect();
            assert_eq!(clips, vec![(0, 1), (1, 3)]);
            let segments = editor.timeline.segments(TrackKind::VideoTrack);
            assert_eq!(
                segments
                    .iter()
                    .map(|segment| segment.lane)
                    .collect::<Vec<_>>(),
                vec![0, 1]
            );
        });
    }

    #[test]
    fn dragging_the_left_edge_trims_the_source_and_keeps_the_end() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 6.0)]);
        assert!(edits::set_segment_start(
            &mut timeline,
            TrackKind::VideoTrack,
            0,
            6.0
        ));
        let clip = &timeline.video.clips[0];
        assert_eq!(clip.start, 6.0);
        assert_eq!(clip.trim_start, 3.0);
        assert_eq!(clip.trim_end, 6.0);
        assert_eq!(clip.end(), 9.0);
    }

    #[test]
    fn dragging_the_right_edge_changes_where_the_source_stops() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 6.0)]);
        assert!(edits::set_segment_end(
            &mut timeline,
            TrackKind::VideoTrack,
            0,
            7.0
        ));
        let clip = &timeline.video.clips[0];
        assert_eq!(clip.start, 4.0);
        assert_eq!(clip.trim_start, 1.0);
        assert_eq!(clip.trim_end, 4.0);
    }

    #[test]
    fn moving_a_clip_keeps_its_trims() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 6.0)]);
        assert!(edits::move_segment(
            &mut timeline,
            TrackKind::VideoTrack,
            0,
            10.0,
            15.0
        ));
        let clip = &timeline.video.clips[0];
        assert_eq!(
            (clip.start, clip.trim_start, clip.trim_end, clip.end()),
            (10.0, 1.0, 6.0, 15.0)
        );
    }

    #[test]
    fn a_split_clip_continues_the_source_where_the_cut_fell() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 7.0)]);
        assert!(edits::split_segment(
            &mut timeline,
            TrackKind::VideoTrack,
            0,
            2.5
        ));
        let clips = &timeline.video.clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            (clips[0].start, clips[0].trim_start, clips[0].trim_end),
            (4.0, 1.0, 3.5)
        );
        assert_eq!(
            (clips[1].start, clips[1].trim_start, clips[1].trim_end),
            (6.5, 3.5, 7.0)
        );
    }

    #[test]
    fn deleting_a_clip_leaves_the_track() {
        let mut timeline = timeline(vec![clip(1, 0.0, 0.0, 3.0), clip(2, 5.0, 0.0, 3.0)]);
        assert!(edits::delete_segments(
            &mut timeline,
            TrackKind::VideoTrack,
            &[0]
        ));
        let clips = &timeline.video.clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].recording_clip, 2);
    }

    #[test]
    fn a_copied_clip_pastes_after_the_original_with_its_trims() {
        let mut timeline = timeline(vec![clip(1, 0.0, 2.0, 5.0)]);
        let selection = edits::Selection::single(TrackKind::VideoTrack, 0);
        let pasted = edits::duplicate_segments(&mut timeline, &selection, 20.0).unwrap();
        assert_eq!(pasted.track, TrackKind::VideoTrack);
        let clips = &timeline.video.clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            (clips[1].start, clips[1].trim_start, clips[1].trim_end),
            (3.0, 2.0, 5.0)
        );
    }

    fn layouts(editor: &EditorWindow) -> Vec<(VideoLayoutKind, f64, f64)> {
        editor
            .project
            .timeline
            .as_ref()
            .map(|timeline| {
                timeline
                    .video
                    .layouts
                    .iter()
                    .map(|layout| (layout.kind, layout.start, layout.end))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn layout_timeline(layouts: Vec<VideoLayoutSegment>) -> TimelineConfiguration {
        let mut timeline = timeline(Vec::new());
        timeline.video.layouts = layouts;
        timeline
    }

    fn layout(start: f64, end: f64, kind: VideoLayoutKind) -> VideoLayoutSegment {
        VideoLayoutSegment::new(start, end, kind)
    }

    #[gpui::test]
    fn the_layout_lane_sits_under_the_video_row_and_only_with_a_track(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            let before: Vec<_> = editor.timeline.rows.iter().map(|row| row.kind).collect();
            assert!(!before.contains(&TrackKind::VideoLayout));
            editor.add_video_track(window, cx);
            let kinds: Vec<_> = editor.timeline.rows.iter().map(|row| row.kind).collect();
            assert_eq!(
                kinds[..3],
                [
                    TrackKind::Clip,
                    TrackKind::VideoTrack,
                    TrackKind::VideoLayout
                ]
            );
        });
    }

    #[gpui::test]
    fn a_layout_segment_is_added_where_the_lane_is_pressed_and_undone_and_redone(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            assert!(editor.add_video_layout_at(4.0, window, cx));
            assert_eq!(
                layouts(editor),
                vec![(VideoLayoutKind::SideBySide, 4.0, 14.0)]
            );
            let selection = editor.selection.clone().unwrap();
            assert_eq!(selection.track, TrackKind::VideoLayout);
            assert_eq!(selection.indices, vec![0]);
            assert!(!editor.add_video_layout_at(6.0, window, cx));
            editor.undo(window, cx);
            assert!(layouts(editor).is_empty());
            editor.redo(window, cx);
            assert_eq!(layouts(editor).len(), 1);
        });
    }

    #[gpui::test]
    fn a_new_layout_segment_stops_where_the_next_one_starts(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            assert!(editor.add_video_layout_at(12.0, window, cx));
            assert!(editor.add_video_layout_at(2.0, window, cx));
            assert_eq!(
                layouts(editor),
                vec![
                    (VideoLayoutKind::SideBySide, 2.0, 12.0),
                    (VideoLayoutKind::SideBySide, 12.0, 20.0),
                ]
            );
        });
    }

    #[gpui::test]
    fn changing_a_layout_segment_from_the_inspector_is_one_undo_step(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            editor.add_video_layout_at(0.0, window, cx);
            editor.apply_panel_slider(
                crate::editor_panels::PanelSlider::VideoDivider(LayoutTarget::Segment(0)),
                0,
                70.0,
                window,
                cx,
            );
            editor.edit_layout_segment("test", 0, window, cx, |segment| {
                segment.kind = VideoLayoutKind::Wipe;
                true
            });
            fn segment(editor: &EditorWindow) -> VideoLayoutSegment {
                editor.project.timeline.as_ref().unwrap().video.layouts[0].clone()
            }
            assert_eq!(segment(editor).divider, 70.0);
            assert_eq!(segment(editor).kind, VideoLayoutKind::Wipe);
            editor.undo(window, cx);
            assert_eq!(segment(editor).kind, VideoLayoutKind::SideBySide);
            assert_eq!(segment(editor).divider, 70.0);
            editor.undo(window, cx);
            assert_eq!(segment(editor).divider, 50.0);
            editor.redo(window, cx);
            assert_eq!(segment(editor).divider, 70.0);
        });
    }

    #[gpui::test]
    fn dragging_the_divider_on_the_preview_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            editor.add_video_layout_at(0.0, window, cx);
            editor.frame_layout = Some(frameever_rendering::FrameLayout {
                display: [0., 0., 1000., 500.],
                camera: None,
                output_size: [1000, 500],
                caption: None,
                video_content: Some([0., 0., 1000., 500.]),
                video_pictures: None,
            });
            editor.begin_gesture(Gesture::VideoDivider, cx);
            editor.video_divider_drag = Some(LayoutTarget::Segment(0));
            for percent in [60.0, 70.0, 80.0] {
                editor.edit_layout_segment("video-divider", 0, window, cx, move |segment| {
                    segment.divider = percent;
                    true
                });
            }
            editor.video_divider_up(cx);
            assert!(editor.video_divider_drag.is_none());
            let divider = |editor: &EditorWindow| {
                editor.project.timeline.as_ref().unwrap().video.layouts[0].divider
            };
            assert_eq!(divider(editor), 80.0);
            editor.undo(window, cx);
            assert_eq!(divider(editor), 50.0);
            editor.redo(window, cx);
            assert_eq!(divider(editor), 80.0);
        });
    }

    #[test]
    fn dragging_a_layout_edge_or_body_keeps_the_segments_from_overlapping() {
        let mut timeline = layout_timeline(vec![
            layout(0.0, 5.0, VideoLayoutKind::SideBySide),
            layout(8.0, 12.0, VideoLayoutKind::Wipe),
        ]);
        assert!(edits::set_segment_end(
            &mut timeline,
            TrackKind::VideoLayout,
            0,
            6.5
        ));
        assert!(edits::set_segment_start(
            &mut timeline,
            TrackKind::VideoLayout,
            1,
            7.0
        ));
        assert!(edits::move_segment(
            &mut timeline,
            TrackKind::VideoLayout,
            1,
            9.0,
            13.0
        ));
        let layouts = &timeline.video.layouts;
        assert_eq!((layouts[0].start, layouts[0].end), (0.0, 6.5));
        assert_eq!((layouts[1].start, layouts[1].end), (9.0, 13.0));
        let bounds = edits::trim_start_bounds(
            &crate::editor_timeline::TimelineModel::build(
                &frameever_project::ProjectConfiguration {
                    timeline: Some(timeline.clone()),
                    ..Default::default()
                },
                false,
                false,
            )
            .video_layouts,
            0,
            1,
            1.0,
            20.0,
        );
        assert!(bounds.min >= 6.5);
    }

    #[test]
    fn a_layout_segment_can_be_split_deleted_and_duplicated() {
        let mut timeline = layout_timeline(vec![layout(0.0, 8.0, VideoLayoutKind::Wipe)]);
        assert!(edits::split_segment(
            &mut timeline,
            TrackKind::VideoLayout,
            0,
            3.0
        ));
        let layouts = &timeline.video.layouts;
        assert_eq!(layouts.len(), 2);
        assert_eq!((layouts[0].end, layouts[1].start), (3.0, 3.0));
        assert_eq!(layouts[1].kind, VideoLayoutKind::Wipe);
        assert!(edits::delete_segments(
            &mut timeline,
            TrackKind::VideoLayout,
            &[0]
        ));
        assert_eq!(timeline.video.layouts.len(), 1);
        let selection = edits::Selection::single(TrackKind::VideoLayout, 0);
        let pasted = edits::duplicate_segments(&mut timeline, &selection, 20.0).unwrap();
        assert_eq!(pasted.track, TrackKind::VideoLayout);
        let layouts = &timeline.video.layouts;
        assert_eq!(layouts.len(), 2);
        assert_eq!((layouts[1].start, layouts[1].end), (8.0, 13.0));
    }

    #[test]
    fn layout_placement_requires_a_free_second_inside_the_timeline() {
        let model = crate::editor_timeline::TimelineModel {
            total_duration: 20.0,
            video_layouts: vec![crate::editor_timeline::Segment {
                start: 5.0,
                end: 8.0,
                lane: 0,
                detail: crate::editor_timeline::SegmentDetail::VideoLayout {
                    kind: VideoLayoutKind::Wipe,
                    transition_in: 0.3,
                    transition_out: 0.3,
                },
            }],
            ..Default::default()
        };
        let place = |time| crate::editor_timeline::new_layout_segment(&model, time);
        assert_eq!(place(0.0), Some((0.0, 5.0)));
        assert_eq!(place(8.0), Some((8.0, 18.0)));
        assert_eq!(place(12.0), Some((12.0, 20.0)));
        assert_eq!(place(19.5), None);
        assert_eq!(place(6.0), None);
        assert_eq!(place(4.5), None);
        assert_eq!(place(-1.0), None);
        assert_eq!(place(25.0), None);
    }

    fn video(editor: &EditorWindow) -> VideoTracks {
        editor.project.timeline.as_ref().unwrap().video.clone()
    }

    #[gpui::test]
    fn the_framing_controls_edit_each_picture_and_undo_one_step_each(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::editor_panels::PanelSlider;
        use frameever_project::{FramingFit, Picture};

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            editor.add_video_track(window, cx);
            editor.apply_panel_slider(
                PanelSlider::VideoZoom(Picture::Track(1)),
                0,
                200.0,
                window,
                cx,
            );
            assert_eq!(video(editor).tracks[1].framing.zoom, 2.0);
            assert_eq!(video(editor).tracks[0].framing.zoom, 1.0);
            assert_eq!(video(editor).main_framing.zoom, 1.0);
            editor.set_video_fit(Picture::Main, FramingFit::Fit, window, cx);
            assert_eq!(video(editor).main_framing.fit, FramingFit::Fit);

            editor.undo(window, cx);
            assert_eq!(video(editor).main_framing.fit, FramingFit::Fill);
            assert_eq!(video(editor).tracks[1].framing.zoom, 2.0);
            editor.undo(window, cx);
            assert!(video(editor).tracks[1].framing.is_default());
            editor.redo(window, cx);
            editor.redo(window, cx);
            assert_eq!(video(editor).main_framing.fit, FramingFit::Fit);

            editor.reset_video_framing(Picture::Main, window, cx);
            assert_eq!(video(editor).main_framing, Default::default());
            assert_eq!(video(editor).tracks[1].framing.zoom, 2.0);
            editor.undo(window, cx);
            assert_eq!(video(editor).main_framing.fit, FramingFit::Fit);
        });
    }

    #[gpui::test]
    fn the_audio_controls_edit_each_track_and_the_clips_and_undo(cx: &mut gpui::TestAppContext) {
        use crate::editor_panels::PanelSlider;
        use crate::editor_sidebar::SliderKey;
        use frameever_project::Picture;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            let timeline = editor.project.timeline.as_mut().unwrap();
            timeline.video.push_track(vec![clip(1, 0.0, 0.0, 5.0)]);
            timeline.video.add_track();
            editor.history = crate::editor_edits::ProjectHistory::new(editor.project.clone());
            assert!(video(editor).tracks[0].muted);
            assert!(video(editor).tracks[1].muted);
            editor.toggle_video_track_mute(Picture::Track(1), window, cx);
            assert!(!video(editor).tracks[1].muted);
            assert!(video(editor).tracks[0].muted);
            editor.toggle_video_track_mute(Picture::Main, window, cx);
            assert!(video(editor).main_audio.muted);
            editor.apply_panel_slider(
                PanelSlider::VideoVolume(Picture::Track(1)),
                0,
                50.0,
                window,
                cx,
            );
            assert_eq!(video(editor).tracks[1].volume, 0.5);
            assert_eq!(video(editor).tracks[0].volume, 1.0);
            assert_eq!(
                editor.slider_value(SliderKey::Panel(
                    PanelSlider::VideoVolume(Picture::Track(1)),
                    0
                )),
                50.0
            );
            editor.toggle_video_clip_mute(0, window, cx);
            editor.apply_panel_slider(PanelSlider::VideoClipVolume, 0, 150.0, window, cx);
            let clip = video(editor).clips[0].clone();
            assert!(clip.muted);
            assert_eq!(clip.volume, 1.5);

            editor.undo(window, cx);
            assert_eq!(video(editor).clips[0].volume, 1.0);
            editor.undo(window, cx);
            assert!(!video(editor).clips[0].muted);
            editor.undo(window, cx);
            assert_eq!(video(editor).tracks[1].volume, 1.0);
            editor.undo(window, cx);
            assert!(!video(editor).main_audio.muted);
            editor.redo(window, cx);
            assert!(video(editor).main_audio.muted);
        });
    }

    fn reframe_fixture(editor: &mut EditorWindow) {
        use frameever_project::{PaneArea, Pictures};

        let area = |window: [f32; 4]| PaneArea {
            window,
            slack: [200.0, 100.0],
            opacity: 1.0,
        };
        editor.frame_layout = Some(frameever_rendering::FrameLayout {
            display: [0., 0., 1000., 500.],
            camera: None,
            output_size: [1000, 500],
            caption: None,
            video_content: Some([0., 0., 1000., 500.]),
            video_pictures: Some(Pictures {
                areas: vec![area([0., 0., 490., 500.]), area([510., 0., 1000., 500.])],
            }),
        });
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(100.), gpui::px(50.)),
            gpui::size(gpui::px(500.), gpui::px(250.)),
        );
        editor
            .player_frame_rect
            .set(Some(crate::editor_canvas::PlayerFrame {
                container: bounds,
                frame: bounds,
            }));
    }

    fn move_at(x: f32, y: f32) -> gpui::MouseMoveEvent {
        gpui::MouseMoveEvent {
            position: gpui::point(gpui::px(x), gpui::px(y)),
            pressed_button: Some(gpui::MouseButton::Left),
            modifiers: Default::default(),
        }
    }

    #[gpui::test]
    fn dragging_inside_a_picture_pans_it_and_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        use frameever_project::Picture;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            reframe_fixture(editor);
            editor.video_reframe.begin_for_test(
                Picture::Track(0),
                gpui::point(gpui::px(400.), gpui::px(150.)),
            );
            editor.begin_gesture(Gesture::VideoReframe, cx);
            editor.video_reframe_move(&move_at(410., 150.), window, cx);
            editor.video_reframe_move(&move_at(420., 160.), window, cx);
            editor.video_reframe_up(cx);
            assert!(!editor.video_reframe.dragging());
            let video = video(editor);
            assert_eq!(video.main_framing.pan_x, 0.0);
            let framing = video.tracks[0].framing;
            assert!((framing.pan_x - 0.2).abs() < 1e-6, "{framing:?}");
            assert!((framing.pan_y - 0.2).abs() < 1e-6, "{framing:?}");

            editor.undo(window, cx);
            assert!(self::video(editor).tracks[0].framing.is_default());
            editor.redo(window, cx);
            assert!((self::video(editor).tracks[0].framing.pan_x - 0.2).abs() < 1e-6);
        });
    }

    #[gpui::test]
    fn scrolling_over_a_picture_zooms_it_in_one_undo_step(cx: &mut gpui::TestAppContext) {
        use frameever_project::Picture;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            reframe_fixture(editor);
            for _ in 0..5 {
                editor.zoom_video_picture_by(Picture::Main, 1.2, window, cx);
            }
            let zoom = video(editor).main_framing.zoom;
            assert!((zoom - 1.2_f64.powi(5)).abs() < 1e-9, "{zoom}");
            assert_eq!(video(editor).tracks[0].framing.zoom, 1.0);
            editor.finish_video_wheel(cx);
            editor.undo(window, cx);
            assert!(video(editor).main_framing.is_default());
        });
    }

    #[gpui::test]
    fn moving_or_resizing_a_picture_frees_the_layout_in_one_undo_step(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::editor_canvas::reframe::{Grip, Placing};
        use frameever_project::{LayoutCorner, Picture, Pictures, VideoLayout};

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_video_track(window, cx);
            editor.edit_video_layout("test", LayoutTarget::Project, window, cx, |layout| {
                *layout = VideoLayout::preset(VideoLayoutKind::SideBySide);
                true
            });
            reframe_fixture(editor);
            let pictures: Pictures = editor
                .frame_layout
                .as_ref()
                .unwrap()
                .video_pictures
                .clone()
                .unwrap();
            let content = [0., 0., 1000., 500.];
            editor.begin_gesture(Gesture::VideoReframe, cx);
            let placing = Placing::for_test(
                Picture::Track(0),
                Grip::Move,
                LayoutTarget::Project,
                pictures.clone(),
                content,
                (600., 100.),
            );
            editor.place_video_picture(&placing, (500., 100.), window, cx);
            editor.place_video_picture(&placing, (400., 100.), window, cx);
            editor.end_gesture(Gesture::VideoReframe, cx);
            let layout = video(editor).layout;
            assert_eq!(layout.kind, VideoLayoutKind::Free);
            let near = |got: [f64; 4], want: [f64; 4]| {
                assert!(
                    got.iter()
                        .zip(want)
                        .all(|(got, want)| (got - want).abs() < 1e-4),
                    "{got:?} != {want:?}"
                );
            };
            near(layout.placement(1).unwrap().rect, [0.31, 0.0, 0.8, 1.0]);
            near(layout.placement(0).unwrap().rect, [0.0, 0.0, 0.49, 1.0]);

            editor.undo(window, cx);
            assert_eq!(video(editor).layout.kind, VideoLayoutKind::SideBySide);

            let resize = Placing::for_test(
                Picture::Main,
                Grip::Resize(LayoutCorner::BottomRight),
                LayoutTarget::Project,
                pictures,
                content,
                (490., 500.),
            );
            editor.place_video_picture(&resize, (245., 250.), window, cx);
            let main = video(editor).layout.placement(0).unwrap().rect;
            assert!((main[2] - 0.245).abs() < 1e-3, "{main:?}");
            assert!((main[3] - 0.5).abs() < 1e-3, "{main:?}");
        });
    }
}
