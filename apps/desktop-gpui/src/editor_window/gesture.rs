use gpui::{Context, Window};

use super::EditorWindow;
use crate::editor_edits::Gesture;

const EVERY_GESTURE: [Gesture; 13] = [
    Gesture::Timeline,
    Gesture::LaneReorder,
    Gesture::Canvas,
    Gesture::Shape,
    Gesture::VideoDivider,
    Gesture::VideoReframe,
    Gesture::VideoWheel,
    Gesture::Pad,
    Gesture::Slider,
    Gesture::VoiceEq,
    Gesture::Color,
    Gesture::Field,
    Gesture::FrameText,
];

impl EditorWindow {
    pub(crate) fn begin_gesture(&mut self, gesture: Gesture, cx: &mut Context<Self>) {
        self.end_look_preview(cx);
        if self.history.begin(gesture, &self.project) {
            self.queue_save(cx);
        }
    }

    pub(crate) fn end_gesture(&mut self, gesture: Gesture, cx: &mut Context<Self>) {
        self.end_look_preview(cx);
        if self.history.end(gesture, &self.project) {
            self.queue_save(cx);
        }
    }

    pub(crate) fn finish_gesture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_look_preview(cx);
        if let Some(open) = self.history.open_gesture() {
            self.release(open, window, cx);
        }
        for gesture in EVERY_GESTURE {
            self.release(gesture, window, cx);
        }
        if self.history.close(&self.project) {
            self.queue_save(cx);
        }
    }

    fn release(&mut self, gesture: Gesture, window: &mut Window, cx: &mut Context<Self>) {
        match gesture {
            Gesture::Timeline | Gesture::LaneReorder => self.end_timeline_gesture(window, cx),
            Gesture::Canvas | Gesture::Shape => {
                self.shapes.cancel_unplaced();
                if self.canvas_drag.is_some() || self.shapes.drag.is_some() {
                    self.canvas_mouse_up(window, cx);
                }
            }
            Gesture::VideoDivider => self.video_divider_up(cx),
            Gesture::VideoReframe => self.video_reframe_up(cx),
            Gesture::VideoWheel => self.finish_video_wheel(cx),
            Gesture::Pad => self.pad_mouse_up(cx),
            Gesture::Slider => self.sidebar_mouse_up(cx),
            Gesture::VoiceEq => self.voice_eq_mouse_up(cx),
            Gesture::Color => self.close_color_picker(cx),
            Gesture::Field => self.end_field_edit(cx),
            Gesture::FrameText => self.finish_frame_text_edit(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::EVERY_GESTURE;
    use crate::editor_canvas::{CanvasDrag, CanvasSelection, NormRect};
    use crate::editor_edits::Gesture;
    use crate::editor_shapes::{ShapeDrag, ShapeDragMode};

    fn with_editor(
        cx: &mut gpui::TestAppContext,
        check: impl FnOnce(&mut EditorWindow, &mut Window, &mut Context<EditorWindow>),
    ) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("gesture fixture".into(), window, cx);
            editor.ready_without_engine = true;
            editor.history = ProjectHistory::new(editor.project.clone());
            check(editor, window, cx);
        });
    }

    fn hold(
        editor: &mut EditorWindow,
        gesture: Gesture,
        window: &mut Window,
        cx: &mut Context<EditorWindow>,
    ) {
        use crate::editor_sidebar::{PadKey, SliderKey};
        match gesture {
            Gesture::Canvas => {
                editor.canvas_drag = Some(CanvasDrag {
                    element: CanvasSelection::Display,
                    start: NormRect {
                        x: 0.,
                        y: 0.,
                        w: 1.,
                        h: 1.,
                    },
                    targets: editor.canvas_snap_targets(CanvasSelection::Display),
                    down: point(px(0.), px(0.)),
                    moved: true,
                    resize: None,
                });
            }
            Gesture::Shape => {
                editor.shapes.drag = Some(ShapeDrag {
                    mode: ShapeDragMode::Move,
                    primary: None,
                    starts: Vec::new(),
                    down: point(px(0.), px(0.)),
                    targets: editor.canvas_snap_targets_moving(None, &[]),
                    moved: true,
                    timeline_height: None,
                });
            }
            Gesture::VideoDivider => {
                editor.video_divider_drag = Some(frameever_project::LayoutTarget::Project);
            }
            Gesture::Slider => editor.bench_slider_press(SliderKey::ClipTransition(1), cx),
            Gesture::Pad => editor.sidebar.pad_drag = Some(PadKey::ZoomMulti),
            Gesture::VideoReframe => editor
                .video_reframe
                .begin_for_test(frameever_project::Picture::Main, point(px(0.), px(0.))),
            Gesture::VideoWheel => {
                editor.zoom_video_picture_by(frameever_project::Picture::Main, 1.0, window, cx);
            }
            Gesture::Timeline
            | Gesture::LaneReorder
            | Gesture::VoiceEq
            | Gesture::Color
            | Gesture::Field
            | Gesture::FrameText => {}
        }
        editor.begin_gesture(gesture, cx);
    }

    fn pad(editor: &mut EditorWindow, padding: f64) {
        editor.project.background.padding = padding;
        editor.history.record(&editor.project);
    }

    #[gpui::test]
    fn undo_and_redo_mid_gesture_step_over_it_and_later_edits_still_undo(
        cx: &mut gpui::TestAppContext,
    ) {
        with_editor(cx, |editor, window, cx| {
            for gesture in EVERY_GESTURE {
                editor.history = ProjectHistory::new(editor.project.clone());
                let before = editor.project.background.padding;
                hold(editor, gesture, window, cx);
                pad(editor, 30.);
                pad(editor, 31.);

                editor.undo(window, cx);
                assert_eq!(editor.project.background.padding, before, "{gesture:?}");
                assert!(editor.canvas_drag.is_none() && editor.shapes.drag.is_none());
                assert!(editor.video_divider_drag.is_none() && !editor.sidebar_dragging());
                assert!(!editor.video_reframe.dragging() && !editor.pad_dragging());
                editor.canvas_mouse_up(window, cx);
                editor.redo(window, cx);
                assert_eq!(editor.project.background.padding, 31., "{gesture:?}");

                hold(editor, gesture, window, cx);
                pad(editor, 40.);
                editor.redo(window, cx);
                assert_eq!(editor.project.background.padding, 40., "{gesture:?}");
                pad(editor, 41.);
                editor.undo(window, cx);
                assert_eq!(editor.project.background.padding, 40., "{gesture:?}");
                editor.undo(window, cx);
                assert_eq!(editor.project.background.padding, 31., "{gesture:?}");
                editor.undo(window, cx);
                assert_eq!(editor.project.background.padding, before, "{gesture:?}");
            }
        });
    }

    #[gpui::test]
    fn a_new_gesture_closes_the_open_one_as_its_own_step(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            let before = editor.project.background.padding;
            hold(editor, Gesture::VideoWheel, window, cx);
            pad(editor, 5.);
            hold(editor, Gesture::Canvas, window, cx);
            pad(editor, 6.);
            editor.end_gesture(Gesture::VideoWheel, cx);
            pad(editor, 7.);
            editor.canvas_mouse_up(window, cx);

            editor.undo(window, cx);
            assert_eq!(editor.project.background.padding, 5.);
            editor.undo(window, cx);
            assert_eq!(editor.project.background.padding, before);
        });
    }

    #[gpui::test]
    fn the_wheel_during_a_drag_stays_in_the_drags_undo_step(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            let before = editor.project.background.padding;
            hold(editor, Gesture::Canvas, window, cx);
            pad(editor, 5.);
            hold(editor, Gesture::VideoWheel, window, cx);
            pad(editor, 6.);
            editor.finish_video_wheel(cx);
            pad(editor, 7.);
            pad(editor, 8.);
            editor.save_task = None;
            editor.canvas_mouse_up(window, cx);
            assert!(editor.save_task.is_some());

            editor.undo(window, cx);
            assert_eq!(editor.project.background.padding, before);
            assert!(!editor.history.can_undo());
        });
    }

    #[gpui::test]
    fn redo_while_an_unmoved_shape_is_pressed_places_nothing(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [{"recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0}],
                    "zoomSegments": []
                }))
                .unwrap(),
            );
            editor.history = ProjectHistory::new(editor.project.clone());
            editor.rebuild_timeline(cx);
            let frame = gpui::Bounds::new(point(px(0.), px(0.)), gpui::size(px(1600.), px(900.)));
            editor
                .player_frame_rect
                .set(Some(crate::editor_canvas::PlayerFrame {
                    container: frame,
                    frame,
                }));
            pad(editor, 9.);
            editor.undo(window, cx);
            hold(editor, Gesture::Shape, window, cx);
            let drag = editor.shapes.drag.as_mut().unwrap();
            drag.moved = false;
            drag.mode = ShapeDragMode::Draw {
                kind: frameever_project::ShapeKind::Rectangle,
                anchor: Default::default(),
            };
            editor.redo(window, cx);
            assert!(editor.shapes.drag.is_none());
            assert_eq!(editor.project.background.padding, 9.);
            assert!(editor.shape_segments().is_empty());
        });
    }

    #[gpui::test]
    fn a_gesture_saves_only_when_it_changed_something(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            for gesture in EVERY_GESTURE {
                editor.save_task = None;
                hold(editor, gesture, window, cx);
                editor.finish_gesture(window, cx);
                assert!(editor.save_task.is_none(), "{gesture:?}");
                assert!(!editor.history.can_undo(), "{gesture:?}");
            }
            hold(editor, Gesture::Canvas, window, cx);
            pad(editor, 9.);
            editor.canvas_mouse_up(window, cx);
            assert!(editor.save_task.is_some());
        });
    }

    #[gpui::test]
    fn undo_while_a_look_is_previewed_drops_the_preview(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            let before = serde_json::to_value(&editor.project).unwrap();
            pad(editor, 9.);
            editor.preview_look(1, cx);
            editor.undo(window, cx);
            editor.end_look_preview(cx);
            assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
        });
    }

    #[gpui::test]
    fn loading_a_project_mid_gesture_leaves_nothing_held(cx: &mut gpui::TestAppContext) {
        with_editor(cx, |editor, window, cx| {
            hold(editor, Gesture::Shape, window, cx);
            pad(editor, 9.);
            editor.set_project(ProjectConfiguration::default(), window, cx);
            assert!(editor.shapes.drag.is_none());
            assert!(!editor.history.can_undo());
            pad(editor, 10.);
            assert!(editor.history.can_undo());
        });
    }
}
