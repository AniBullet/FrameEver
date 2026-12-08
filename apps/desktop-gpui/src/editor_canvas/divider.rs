use frameever_project::{DividerAxis, divider_line, divider_percent_at};
use gpui::{
    AnyElement, Context, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Styled, Window, div, px,
};

use crate::{editor_edits::Selection, editor_timeline::TrackKind, editor_window::EditorWindow};

const HANDLE_SIZE: f32 = 24.;
const LINE_WIDTH: f32 = 2.;

impl EditorWindow {
    fn divider_layout(&self) -> Option<(usize, frameever_project::ComparisonLayoutSegment)> {
        let time = self.preview_or_playhead();
        self.project
            .timeline
            .as_ref()?
            .comparison
            .as_ref()?
            .layouts
            .iter()
            .enumerate()
            .find(|(_, segment)| time >= segment.start && time < segment.end)
            .filter(|(_, segment)| segment.kind.has_divider())
            .map(|(index, segment)| (index, segment.clone()))
    }

    pub(super) fn render_comparison_divider(
        &self,
        canvas_width: f32,
        canvas_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layout = self.frame_layout?;
        let content = layout.comparison_content?;
        let (index, segment) = self.divider_layout()?;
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
            .id("comparison-divider-handle")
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
                    this.begin_comparison_divider_drag(index, event, window, cx);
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

    fn begin_comparison_divider_drag(
        &mut self,
        index: usize,
        _event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_selection(
            Some(Selection::single(TrackKind::ComparisonLayout, index)),
            cx,
        );
        self.history.pause();
        self.comparison_divider_drag = Some(index);
        cx.notify();
        window.refresh();
    }

    pub(crate) fn comparison_divider_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.comparison_divider_drag else {
            return;
        };
        let (Some(canvas), Some(layout)) = (self.canvas_bounds(), self.frame_layout) else {
            return;
        };
        let Some(content) = layout.comparison_content else {
            return;
        };
        let Some(kind) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.comparison.as_ref())
            .and_then(|track| track.layouts.get(index))
            .map(|segment| segment.kind)
        else {
            return;
        };
        let width = f32::from(canvas.size.width).max(1.);
        let height = f32::from(canvas.size.height).max(1.);
        let x =
            f32::from(event.position.x - canvas.origin.x) / width * layout.output_size[0] as f32;
        let y =
            f32::from(event.position.y - canvas.origin.y) / height * layout.output_size[1] as f32;
        let Some(percent) = divider_percent_at(kind, content, x, y) else {
            return;
        };
        let percent = (percent * 10.).round() / 10.;
        self.edit_layout_segment("comparison-divider", index, window, cx, move |segment| {
            let changed = (segment.divider - percent).abs() > 1e-6;
            segment.divider = percent;
            changed
        });
    }

    pub(crate) fn comparison_divider_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison_divider_drag.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
        cx.notify();
    }
}
