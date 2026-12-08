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
    use frameever_project::{ComparisonClip, ComparisonTrack, TimelineConfiguration};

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
        timeline.comparison = Some(ComparisonTrack { clips });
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
}
