use std::time::Duration;

use frameever_project::ComparisonHalf;
use gpui::{
    AnyElement, Context, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, ScrollEvent, Styled, Task,
    Window, div, px, svg,
};

use crate::{editor_window::EditorWindow, i18n::t};

const WHEEL_SETTLE: Duration = Duration::from_millis(350);
const WHEEL_SENSITIVITY: f32 = 0.0025;
const CHIP_OFFSET: f32 = 8.;

#[derive(Default)]
pub(crate) struct ReframeState {
    drag: Option<(ComparisonHalf, Point<Pixels>)>,
    hover: Option<ComparisonHalf>,
    wheel: Option<Task<()>>,
}

impl ReframeState {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    #[cfg(test)]
    pub(crate) fn begin_for_test(&mut self, half: ComparisonHalf, at: Point<Pixels>) {
        self.drag = Some((half, at));
    }
}

pub(crate) fn half_name(half: ComparisonHalf) -> gpui::SharedString {
    match half {
        ComparisonHalf::Main => t!("Main").into(),
        ComparisonHalf::Comparison => t!("Comparison").into(),
    }
}

impl EditorWindow {
    fn output_point(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let canvas = self.canvas_bounds()?;
        let layout = self.frame_layout?;
        let width = f32::from(canvas.size.width).max(1.);
        let height = f32::from(canvas.size.height).max(1.);
        Some((
            f32::from(position.x - canvas.origin.x) / width * layout.output_size[0] as f32,
            f32::from(position.y - canvas.origin.y) / height * layout.output_size[1] as f32,
        ))
    }

    fn half_at(&self, position: Point<Pixels>) -> Option<ComparisonHalf> {
        let panes = self.frame_layout?.comparison_panes?;
        let (x, y) = self.output_point(position)?;
        panes.hit(x, y)
    }

    pub(super) fn render_comparison_reframe(
        &self,
        canvas_width: f32,
        canvas_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layout = self.frame_layout?;
        let panes = layout.comparison_panes?;
        let active = self
            .comparison_reframe
            .drag
            .map(|(half, _)| half)
            .or(self.comparison_reframe.hover);
        let scale_x = canvas_width / layout.output_size[0].max(1) as f32;
        let scale_y = canvas_height / layout.output_size[1].max(1) as f32;
        let theme = self.theme;

        let mut surface = div()
            .id("comparison-reframe")
            .absolute()
            .inset_0()
            .cursor(if self.comparison_reframe.dragging() {
                CursorStyle::ClosedHand
            } else if active.is_some() {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.begin_comparison_reframe(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.hover_comparison_half(event.position, cx);
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.zoom_comparison_half(event, window, cx);
            }));

        if let Some(half) = active {
            let window = panes.area(half).window;
            surface = surface.child(
                div()
                    .absolute()
                    .left(px(window[0] * scale_x))
                    .top(px(window[1] * scale_y))
                    .w(px((window[2] - window[0]) * scale_x))
                    .h(px((window[3] - window[1]) * scale_y))
                    .border_2()
                    .border_color(Hsla::from(theme.recording).opacity(0.8))
                    .child(
                        div()
                            .absolute()
                            .left(px(CHIP_OFFSET))
                            .top(px(CHIP_OFFSET))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .px(px(8.))
                            .h(px(22.))
                            .rounded_full()
                            .bg(Hsla::from(gpui::black()).opacity(0.65))
                            .text_size(px(11.))
                            .text_color(Hsla::from(gpui::white()))
                            .child(
                                svg()
                                    .path("icons/move.svg")
                                    .size(px(12.))
                                    .text_color(Hsla::from(gpui::white())),
                            )
                            .child(half_name(half)),
                    ),
            );
        }
        Some(surface.into_any_element())
    }

    fn hover_comparison_half(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.comparison_reframe.dragging() {
            return;
        }
        let half = self.half_at(position);
        if self.comparison_reframe.hover != half {
            self.comparison_reframe.hover = half;
            cx.notify();
        }
    }

    fn begin_comparison_reframe(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(half) = self.half_at(event.position) else {
            return;
        };
        cx.stop_propagation();
        self.history.pause();
        self.comparison_reframe.drag = Some((half, event.position));
        cx.notify();
        window.refresh();
    }

    pub(crate) fn comparison_reframe_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((half, last)) = self.comparison_reframe.drag else {
            return;
        };
        let Some(panes) = self.frame_layout.and_then(|layout| layout.comparison_panes) else {
            return;
        };
        let (Some(from), Some(to)) = (self.output_point(last), self.output_point(event.position))
        else {
            return;
        };
        self.comparison_reframe.drag = Some((half, event.position));
        let slack = panes.area(half).slack;
        let delta = [to.0 - from.0, to.1 - from.1];
        self.edit_comparison_track("comparison-reframe", window, cx, move |track| {
            let framing = track.framing.half_mut(half);
            let next = framing.dragged(delta, slack);
            let changed = next != *framing;
            *framing = next;
            changed
        });
    }

    pub(crate) fn comparison_reframe_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison_reframe.drag.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
        cx.notify();
    }

    fn zoom_comparison_half(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(half) = self.half_at(event.position) else {
            return;
        };
        cx.stop_propagation();
        let lines = f32::from(event.delta.pixel_delta(px(20.)).y);
        let factor = f64::from((-lines * WHEEL_SENSITIVITY).exp());
        self.zoom_comparison_half_by(half, factor, window, cx);
    }

    pub(crate) fn zoom_comparison_half_by(
        &mut self,
        half: ComparisonHalf,
        factor: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.comparison_reframe.wheel.is_none() {
            self.history.pause();
        }
        self.comparison_reframe.wheel = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(WHEEL_SETTLE).await;
            this.update_in(cx, |this, window, cx| {
                this.finish_comparison_wheel(window, cx)
            })
            .ok();
        }));
        self.edit_comparison_track("comparison-zoom", window, cx, move |track| {
            let framing = track.framing.half_mut(half);
            let next = framing.zoomed_by(factor);
            let changed = next != *framing;
            *framing = next;
            changed
        });
    }

    pub(crate) fn finish_comparison_wheel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comparison_reframe.wheel.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
    }
}
