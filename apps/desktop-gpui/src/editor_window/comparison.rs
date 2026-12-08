use super::*;
use crate::editor_clips::ImportDestination;

impl EditorWindow {
    pub(super) fn comparison_enabled(&self) -> bool {
        !self.is_audio_only()
            && self
                .project
                .timeline
                .as_ref()
                .is_some_and(|timeline| timeline.comparison.is_some())
    }

    pub(crate) fn add_comparison_track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_audio_only() || self.comparison_enabled() {
            return;
        }
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            return;
        }
        let added = self.edit(
            |timeline| {
                if timeline.comparison.is_some() {
                    return false;
                }
                timeline.comparison = Some(Default::default());
                true
            },
            window,
            cx,
        );
        if added {
            self.note_edit("add-comparison-track", Some(TrackKind::Comparison));
        }
    }

    pub(crate) fn remove_comparison_track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let removed = self.edit(|timeline| timeline.comparison.take().is_some(), window, cx);
        if removed {
            self.hovered_gutter = None;
            self.note_edit("remove-comparison-track", Some(TrackKind::Comparison));
        }
    }

    pub(crate) fn add_comparison_layout_at(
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
                index = edits::insert_layout_segment(
                    timeline,
                    frameever_project::ComparisonLayoutSegment::new(
                        start,
                        end,
                        frameever_project::ComparisonLayoutKind::SideBySide,
                    ),
                );
                index.is_some()
            },
            window,
            cx,
        );
        let Some(index) = index.filter(|_| added) else {
            return false;
        };
        self.set_selection(
            Some(Selection::single(TrackKind::ComparisonLayout, index)),
            cx,
        );
        self.seek_to_time(time.clamp(start, end), cx);
        self.view.preview_time = None;
        self.note_edit("add-comparison-layout", Some(TrackKind::ComparisonLayout));
        true
    }

    pub(crate) fn open_comparison_menu(
        &mut self,
        origin: Point<Pixels>,
        start: f64,
        removes_track: bool,
        cx: &mut Context<Self>,
    ) {
        if self.clips.is_importing() || !self.comparison_enabled() {
            return;
        }
        self.clips.import_destination = ImportDestination::Comparison {
            start: start.max(0.0),
        };
        self.clips.import_menu_removes_track = removes_track;
        self.clips.import_menu = Some(origin);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, Context, Entity, IntoElement, Render, Window, div};

    use crate::editor_edits as edits;
    use crate::editor_timeline::TrackKind;
    use crate::editor_window::EditorWindow;
    use frameever_project::{
        ComparisonClip, ComparisonLayoutKind, ComparisonLayoutSegment, ComparisonTrack,
        TimelineConfiguration,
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

    fn clips(editor: &EditorWindow) -> Option<Vec<(u32, f64, f64)>> {
        editor
            .project
            .timeline
            .as_ref()?
            .comparison
            .as_ref()
            .map(|track| {
                track
                    .clips
                    .iter()
                    .map(|clip| (clip.recording_clip, clip.start, clip.end()))
                    .collect()
            })
    }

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

    fn timeline(clips: Vec<ComparisonClip>) -> TimelineConfiguration {
        let mut timeline: TimelineConfiguration = serde_json::from_value(serde_json::json!({
            "segments": [{ "start": 0.0, "end": 20.0, "timescale": 1.0 }],
            "zoomSegments": []
        }))
        .unwrap();
        timeline.comparison = Some(ComparisonTrack {
            clips,
            ..Default::default()
        });
        timeline
    }

    #[gpui::test]
    fn adding_and_removing_the_track_can_be_undone_and_redone(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            assert!(!editor.tracks.comparison);
            editor.add_comparison_track(window, cx);
            assert_eq!(clips(editor), Some(vec![]));
            assert!(editor.tracks.comparison);
            assert!(
                editor
                    .timeline
                    .rows
                    .iter()
                    .any(|row| row.kind == TrackKind::Comparison)
            );

            editor.undo(window, cx);
            assert_eq!(clips(editor), None);
            assert!(!editor.tracks.comparison);
            assert!(
                !editor
                    .timeline
                    .rows
                    .iter()
                    .any(|row| row.kind == TrackKind::Comparison)
            );

            editor.redo(window, cx);
            assert_eq!(clips(editor), Some(vec![]));
            assert!(editor.tracks.comparison);

            editor.remove_comparison_track(window, cx);
            assert_eq!(clips(editor), None);
            editor.undo(window, cx);
            assert_eq!(clips(editor), Some(vec![]));
        });
    }

    #[gpui::test]
    fn the_comparison_row_sits_right_under_the_clip_row(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_comparison_track(window, cx);
            let kinds: Vec<_> = editor.timeline.rows.iter().map(|row| row.kind).collect();
            assert_eq!(kinds[0], TrackKind::Clip);
            assert_eq!(kinds[1], TrackKind::Comparison);
        });
    }

    #[test]
    fn dragging_the_left_edge_trims_the_source_and_keeps_the_end() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 6.0)]);
        assert!(edits::set_segment_start(
            &mut timeline,
            TrackKind::Comparison,
            0,
            6.0
        ));
        let clip = &timeline.comparison.as_ref().unwrap().clips[0];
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
            TrackKind::Comparison,
            0,
            7.0
        ));
        let clip = &timeline.comparison.as_ref().unwrap().clips[0];
        assert_eq!(clip.start, 4.0);
        assert_eq!(clip.trim_start, 1.0);
        assert_eq!(clip.trim_end, 4.0);
    }

    #[test]
    fn moving_a_clip_keeps_its_trims() {
        let mut timeline = timeline(vec![clip(1, 4.0, 1.0, 6.0)]);
        assert!(edits::move_segment(
            &mut timeline,
            TrackKind::Comparison,
            0,
            10.0,
            15.0
        ));
        let clip = &timeline.comparison.as_ref().unwrap().clips[0];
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
            TrackKind::Comparison,
            0,
            2.5
        ));
        let clips = &timeline.comparison.as_ref().unwrap().clips;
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
            TrackKind::Comparison,
            &[0]
        ));
        let clips = &timeline.comparison.as_ref().unwrap().clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].recording_clip, 2);
    }

    #[test]
    fn a_copied_clip_pastes_after_the_original_with_its_trims() {
        let mut timeline = timeline(vec![clip(1, 0.0, 2.0, 5.0)]);
        let selection = edits::Selection::single(TrackKind::Comparison, 0);
        let pasted = edits::duplicate_segments(&mut timeline, &selection, 20.0).unwrap();
        assert_eq!(pasted.track, TrackKind::Comparison);
        let clips = &timeline.comparison.as_ref().unwrap().clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(
            (clips[1].start, clips[1].trim_start, clips[1].trim_end),
            (3.0, 2.0, 5.0)
        );
    }

    fn layouts(editor: &EditorWindow) -> Vec<(ComparisonLayoutKind, f64, f64)> {
        editor
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.comparison.as_ref())
            .map(|track| {
                track
                    .layouts
                    .iter()
                    .map(|layout| (layout.kind, layout.start, layout.end))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn layout_timeline(layouts: Vec<ComparisonLayoutSegment>) -> TimelineConfiguration {
        let mut timeline = timeline(Vec::new());
        timeline.comparison.as_mut().unwrap().layouts = layouts;
        timeline
    }

    fn layout(start: f64, end: f64, kind: ComparisonLayoutKind) -> ComparisonLayoutSegment {
        ComparisonLayoutSegment::new(start, end, kind)
    }

    #[gpui::test]
    fn the_layout_lane_sits_under_the_comparison_row_and_only_with_the_track(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            let before: Vec<_> = editor.timeline.rows.iter().map(|row| row.kind).collect();
            assert!(!before.contains(&TrackKind::ComparisonLayout));
            editor.add_comparison_track(window, cx);
            let kinds: Vec<_> = editor.timeline.rows.iter().map(|row| row.kind).collect();
            assert_eq!(
                kinds[..3],
                [
                    TrackKind::Clip,
                    TrackKind::Comparison,
                    TrackKind::ComparisonLayout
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
            editor.add_comparison_track(window, cx);
            assert!(editor.add_comparison_layout_at(4.0, window, cx));
            assert_eq!(
                layouts(editor),
                vec![(ComparisonLayoutKind::SideBySide, 4.0, 14.0)]
            );
            let selection = editor.selection.clone().unwrap();
            assert_eq!(selection.track, TrackKind::ComparisonLayout);
            assert_eq!(selection.indices, vec![0]);
            assert!(!editor.add_comparison_layout_at(6.0, window, cx));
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
            editor.add_comparison_track(window, cx);
            assert!(editor.add_comparison_layout_at(12.0, window, cx));
            assert!(editor.add_comparison_layout_at(2.0, window, cx));
            assert_eq!(
                layouts(editor),
                vec![
                    (ComparisonLayoutKind::SideBySide, 2.0, 12.0),
                    (ComparisonLayoutKind::SideBySide, 12.0, 20.0),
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
            editor.add_comparison_track(window, cx);
            editor.add_comparison_layout_at(0.0, window, cx);
            editor.apply_panel_slider(
                crate::editor_panels::PanelSlider::ComparisonDivider,
                0,
                70.0,
                window,
                cx,
            );
            editor.edit_layout_segment("test", 0, window, cx, |segment| {
                segment.kind = ComparisonLayoutKind::Wipe;
                true
            });
            fn segment(editor: &EditorWindow) -> ComparisonLayoutSegment {
                editor
                    .project
                    .timeline
                    .as_ref()
                    .unwrap()
                    .comparison
                    .as_ref()
                    .unwrap()
                    .layouts[0]
                    .clone()
            }
            assert_eq!(segment(editor).divider, 70.0);
            assert_eq!(segment(editor).kind, ComparisonLayoutKind::Wipe);
            editor.undo(window, cx);
            assert_eq!(segment(editor).kind, ComparisonLayoutKind::SideBySide);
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
            editor.add_comparison_track(window, cx);
            editor.add_comparison_layout_at(0.0, window, cx);
            editor.frame_layout = Some(frameever_rendering::FrameLayout {
                display: [0., 0., 1000., 500.],
                camera: None,
                output_size: [1000, 500],
                caption: None,
                comparison_content: Some([0., 0., 1000., 500.]),
                comparison_panes: None,
            });
            editor.history.pause();
            editor.comparison_divider_drag = Some(0);
            for percent in [60.0, 70.0, 80.0] {
                editor.edit_layout_segment("comparison-divider", 0, window, cx, move |segment| {
                    segment.divider = percent;
                    true
                });
            }
            editor.comparison_divider_up(window, cx);
            assert!(editor.comparison_divider_drag.is_none());
            let divider = |editor: &EditorWindow| {
                editor
                    .project
                    .timeline
                    .as_ref()
                    .unwrap()
                    .comparison
                    .as_ref()
                    .unwrap()
                    .layouts[0]
                    .divider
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
            layout(0.0, 5.0, ComparisonLayoutKind::SideBySide),
            layout(8.0, 12.0, ComparisonLayoutKind::Wipe),
        ]);
        assert!(edits::set_segment_end(
            &mut timeline,
            TrackKind::ComparisonLayout,
            0,
            6.5
        ));
        assert!(edits::set_segment_start(
            &mut timeline,
            TrackKind::ComparisonLayout,
            1,
            7.0
        ));
        assert!(edits::move_segment(
            &mut timeline,
            TrackKind::ComparisonLayout,
            1,
            9.0,
            13.0
        ));
        let layouts = &timeline.comparison.as_ref().unwrap().layouts;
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
            .comparison_layout,
            0,
            1,
            1.0,
            20.0,
        );
        assert!(bounds.min >= 6.5);
    }

    #[test]
    fn a_layout_segment_can_be_split_deleted_and_duplicated() {
        let mut timeline = layout_timeline(vec![layout(0.0, 8.0, ComparisonLayoutKind::Wipe)]);
        assert!(edits::split_segment(
            &mut timeline,
            TrackKind::ComparisonLayout,
            0,
            3.0
        ));
        let layouts = &timeline.comparison.as_ref().unwrap().layouts;
        assert_eq!(layouts.len(), 2);
        assert_eq!((layouts[0].end, layouts[1].start), (3.0, 3.0));
        assert_eq!(layouts[1].kind, ComparisonLayoutKind::Wipe);
        assert!(edits::delete_segments(
            &mut timeline,
            TrackKind::ComparisonLayout,
            &[0]
        ));
        assert_eq!(timeline.comparison.as_ref().unwrap().layouts.len(), 1);
        let selection = edits::Selection::single(TrackKind::ComparisonLayout, 0);
        let pasted = edits::duplicate_segments(&mut timeline, &selection, 20.0).unwrap();
        assert_eq!(pasted.track, TrackKind::ComparisonLayout);
        let layouts = &timeline.comparison.as_ref().unwrap().layouts;
        assert_eq!(layouts.len(), 2);
        assert_eq!((layouts[1].start, layouts[1].end), (8.0, 13.0));
    }

    #[test]
    fn layout_placement_requires_a_free_second_inside_the_timeline() {
        let model = crate::editor_timeline::TimelineModel {
            total_duration: 20.0,
            comparison_layout: vec![crate::editor_timeline::Segment {
                start: 5.0,
                end: 8.0,
                lane: 0,
                detail: crate::editor_timeline::SegmentDetail::ComparisonLayout {
                    kind: ComparisonLayoutKind::Wipe,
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

    fn track(editor: &EditorWindow) -> ComparisonTrack {
        editor
            .project
            .timeline
            .as_ref()
            .unwrap()
            .comparison
            .clone()
            .unwrap()
    }

    #[gpui::test]
    fn the_framing_controls_edit_the_track_and_undo_one_step_each(cx: &mut gpui::TestAppContext) {
        use crate::editor_panels::PanelSlider;
        use frameever_project::{ComparisonFit, ComparisonHalf};

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_comparison_track(window, cx);
            editor.apply_panel_slider(
                PanelSlider::ComparisonZoom(ComparisonHalf::Comparison),
                0,
                200.0,
                window,
                cx,
            );
            assert_eq!(track(editor).framing.comparison.zoom, 2.0);
            assert_eq!(track(editor).framing.main.zoom, 1.0);
            editor.set_comparison_fit(ComparisonHalf::Main, ComparisonFit::Fit, window, cx);
            assert_eq!(track(editor).framing.main.fit, ComparisonFit::Fit);

            editor.undo(window, cx);
            assert_eq!(track(editor).framing.main.fit, ComparisonFit::Fill);
            assert_eq!(track(editor).framing.comparison.zoom, 2.0);
            editor.undo(window, cx);
            assert!(track(editor).framing.is_default());
            editor.redo(window, cx);
            editor.redo(window, cx);
            assert_eq!(track(editor).framing.main.fit, ComparisonFit::Fit);

            editor.reset_comparison_framing(ComparisonHalf::Main, window, cx);
            assert_eq!(track(editor).framing.main, Default::default());
            assert_eq!(track(editor).framing.comparison.zoom, 2.0);
            editor.undo(window, cx);
            assert_eq!(track(editor).framing.main.fit, ComparisonFit::Fit);
        });
    }

    #[gpui::test]
    fn the_audio_controls_edit_the_track_and_the_clips_and_undo(cx: &mut gpui::TestAppContext) {
        use crate::editor_panels::PanelSlider;
        use crate::editor_sidebar::SliderKey;
        use frameever_project::ComparisonHalf;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.project.timeline.as_mut().unwrap().comparison = Some(ComparisonTrack {
                clips: vec![clip(1, 0.0, 0.0, 5.0)],
                ..Default::default()
            });
            assert!(track(editor).audio.comparison_muted);
            editor.toggle_comparison_track_mute(ComparisonHalf::Comparison, window, cx);
            assert!(!track(editor).audio.comparison_muted);
            editor.toggle_comparison_track_mute(ComparisonHalf::Main, window, cx);
            assert!(track(editor).audio.main_muted);
            editor.apply_panel_slider(
                PanelSlider::ComparisonVolume(ComparisonHalf::Comparison),
                0,
                50.0,
                window,
                cx,
            );
            assert_eq!(track(editor).audio.comparison_volume, 0.5);
            assert_eq!(
                editor.slider_value(SliderKey::Panel(
                    PanelSlider::ComparisonVolume(ComparisonHalf::Comparison),
                    0
                )),
                50.0
            );
            editor.toggle_comparison_clip_mute(0, window, cx);
            editor.apply_panel_slider(PanelSlider::ComparisonClipVolume, 0, 150.0, window, cx);
            let clip = track(editor).clips[0].clone();
            assert!(clip.muted);
            assert_eq!(clip.volume, 1.5);

            editor.undo(window, cx);
            assert_eq!(track(editor).clips[0].volume, 1.0);
            editor.undo(window, cx);
            assert!(!track(editor).clips[0].muted);
            editor.undo(window, cx);
            assert_eq!(track(editor).audio.comparison_volume, 1.0);
            editor.undo(window, cx);
            assert!(!track(editor).audio.main_muted);
            editor.redo(window, cx);
            assert!(track(editor).audio.main_muted);
        });
    }

    fn reframe_fixture(editor: &mut EditorWindow) {
        use frameever_project::{ComparisonPanes, PaneArea};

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
            comparison_content: Some([0., 0., 1000., 500.]),
            comparison_panes: Some(ComparisonPanes {
                main: area([0., 0., 490., 500.]),
                comparison: area([510., 0., 1000., 500.]),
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
    fn dragging_a_half_pans_it_and_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        use frameever_project::ComparisonHalf;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_comparison_track(window, cx);
            reframe_fixture(editor);
            editor.comparison_reframe.begin_for_test(
                ComparisonHalf::Comparison,
                gpui::point(gpui::px(400.), gpui::px(150.)),
            );
            editor.history.pause();
            editor.comparison_reframe_move(&move_at(410., 150.), window, cx);
            editor.comparison_reframe_move(&move_at(420., 160.), window, cx);
            editor.comparison_reframe_up(window, cx);
            assert!(!editor.comparison_reframe.dragging());
            let framing = track(editor).framing;
            assert_eq!(framing.main.pan_x, 0.0);
            assert!((framing.comparison.pan_x - 0.2).abs() < 1e-6, "{framing:?}");
            assert!((framing.comparison.pan_y - 0.2).abs() < 1e-6, "{framing:?}");

            editor.undo(window, cx);
            assert!(track(editor).framing.is_default());
            editor.redo(window, cx);
            assert!((track(editor).framing.comparison.pan_x - 0.2).abs() < 1e-6);
        });
    }

    #[gpui::test]
    fn scrolling_over_a_half_zooms_it_in_one_undo_step(cx: &mut gpui::TestAppContext) {
        use frameever_project::ComparisonHalf;

        let (editor, cx) = fixture(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.add_comparison_track(window, cx);
            reframe_fixture(editor);
            for _ in 0..5 {
                editor.zoom_comparison_half_by(ComparisonHalf::Main, 1.2, window, cx);
            }
            let zoom = track(editor).framing.main.zoom;
            assert!((zoom - 1.2_f64.powi(5)).abs() < 1e-9, "{zoom}");
            assert_eq!(track(editor).framing.comparison.zoom, 1.0);
            editor.finish_comparison_wheel(window, cx);
            editor.undo(window, cx);
            assert!(track(editor).framing.is_default());
        });
    }
}
