use frameever_project::{DividerAxis, divider_line, divider_percent_at};
use gpui::{
    AnyElement, Context, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Styled, Window, div, px,
};

use frameever_project::{LayoutTarget, VideoLayout};

use crate::{editor_edits::Selection, editor_timeline::TrackKind, editor_window::EditorWindow};

const HANDLE_SIZE: f32 = 24.;
const LINE_WIDTH: f32 = 2.;

impl EditorWindow {
    fn divider_layout(&self) -> Option<(LayoutTarget, VideoLayout)> {
        let time = self.preview_or_playhead();
        let video = &self.project.timeline.as_ref()?.video;
        let target = match frameever_project::layout_segment_at(&video.layouts, time) {
            Some(index) => LayoutTarget::Segment(index),
            None => LayoutTarget::Project,
        };
        video
            .layout_of(target)
            .filter(|layout| layout.kind.has_divider())
            .map(|layout| (target, layout))
    }

    pub(super) fn render_video_divider(
        &self,
        canvas_width: f32,
        canvas_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layout = self.frame_layout.as_ref()?;
        let content = layout.video_content?;
        let (target, segment) = self.divider_layout()?;
        let line = divider_line(segment.kind, segment.divider, content)?;
        let scale_x = canvas_width / layout.output_size[0].max(1) as f32;
        let scale_y = canvas_height / layout.output_size[1].max(1) as f32;
        let vertical = line.axis == DividerAxis::Vertical;
        let (scale_along, scale_across) = if vertical {
            (scale_y, scale_x)
        } else {
            (scale_x, scale_y)
        };
        let across = line.position * scale_across;
        let from = line.from * scale_along;
        let length = (line.to - line.from) * scale_along;
        let middle = from + length / 2.;
        let ink = Hsla::from(gpui::white());
        let theme = self.theme;

        let mut guide = div().absolute().bg(ink.opacity(0.7));
        let mut handle = div()
            .id("video-divider-handle")
            .absolute()
            .size(px(HANDLE_SIZE))
            .rounded_full()
            .bg(ink)
            .border_1()
            .border_color(Hsla::from(theme.border_strong))
            .cursor(if vertical {
                CursorStyle::ResizeLeftRight
            } else {
                CursorStyle::ResizeUpDown
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.begin_video_divider_drag(target, event, window, cx);
                }),
            );
        if vertical {
            guide = guide
                .left(px(across - LINE_WIDTH / 2.))
                .top(px(from))
                .w(px(LINE_WIDTH))
                .h(px(length));
            handle = handle
                .left(px(across - HANDLE_SIZE / 2.))
                .top(px(middle - HANDLE_SIZE / 2.));
        } else {
            guide = guide
                .top(px(across - LINE_WIDTH / 2.))
                .left(px(from))
                .h(px(LINE_WIDTH))
                .w(px(length));
            handle = handle
                .top(px(across - HANDLE_SIZE / 2.))
                .left(px(middle - HANDLE_SIZE / 2.));
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(guide)
                .child(handle)
                .into_any_element(),
        )
    }

    fn begin_video_divider_drag(
        &mut self,
        target: LayoutTarget,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            LayoutTarget::Segment(index) => {
                self.set_selection(Some(Selection::single(TrackKind::VideoLayout, index)), cx)
            }
            LayoutTarget::Project => {
                self.set_video_header(Some(crate::editor_panels::VideoHeader::ProjectLayout), cx)
            }
        }
        self.history.pause();
        self.video_divider_drag = Some(target);
        cx.notify();
        window.refresh();
    }

    pub(crate) fn video_divider_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.video_divider_drag else {
            return;
        };
        let (Some(canvas), Some(layout)) = (self.canvas_bounds(), self.frame_layout.as_ref())
        else {
            return;
        };
        let Some(content) = layout.video_content else {
            return;
        };
        let output_size = layout.output_size;
        let Some(kind) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.video.layout_of(target))
            .map(|layout| layout.kind)
        else {
            return;
        };
        let width = f32::from(canvas.size.width).max(1.);
        let height = f32::from(canvas.size.height).max(1.);
        let x = f32::from(event.position.x - canvas.origin.x) / width * output_size[0] as f32;
        let y = f32::from(event.position.y - canvas.origin.y) / height * output_size[1] as f32;
        let Some(percent) = divider_percent_at(kind, content, x, y) else {
            return;
        };
        let percent = (percent * 10.).round() / 10.;
        self.edit_video_layout("video-divider", target, window, cx, move |layout| {
            let changed = (layout.divider - percent).abs() > 1e-6;
            layout.divider = percent;
            changed
        });
    }

    pub(crate) fn video_divider_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_divider_drag.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
        cx.notify();
    }
}
