use std::time::Duration;

use frameever_project::{
    LayoutCorner, LayoutTarget, Picture, Pictures, moved_window, resized_window,
};
use gpui::{
    AnyElement, Context, CursorStyle, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Point, ScrollEvent, Styled, Task,
    Window, div, px, svg,
};

use crate::{editor_panels::picture_name, editor_window::EditorWindow};

const WHEEL_SETTLE: Duration = Duration::from_millis(350);
const WHEEL_SENSITIVITY: f32 = 0.0025;
const CHIP_OFFSET: f32 = 8.;
const HANDLE_SIZE: f32 = 10.;
const CORNERS: [LayoutCorner; 4] = [
    LayoutCorner::TopLeft,
    LayoutCorner::TopRight,
    LayoutCorner::BottomLeft,
    LayoutCorner::BottomRight,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grip {
    Move,
    Resize(LayoutCorner),
}

#[derive(Clone, Debug)]
pub(crate) struct Placing {
    picture: Picture,
    grip: Grip,
    target: LayoutTarget,
    pictures: Pictures,
    content: [f32; 4],
    window: [f32; 4],
    from: (f32, f32),
}

#[derive(Clone, Debug)]
enum Drag {
    Pan(Picture, Point<Pixels>),
    Place(Box<Placing>),
}

#[derive(Default)]
pub(crate) struct ReframeState {
    drag: Option<Drag>,
    hover: Option<Picture>,
    wheel: Option<Task<()>>,
}

impl ReframeState {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn picture(&self) -> Option<Picture> {
        match self.drag.as_ref()? {
            Drag::Pan(picture, _) => Some(*picture),
            Drag::Place(placing) => Some(placing.picture),
        }
    }

    fn placing(&self) -> bool {
        matches!(self.drag, Some(Drag::Place(_)))
    }

    #[cfg(test)]
    pub(crate) fn begin_for_test(&mut self, picture: Picture, at: Point<Pixels>) {
        self.drag = Some(Drag::Pan(picture, at));
    }
}

impl EditorWindow {
    fn output_point(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let canvas = self.canvas_bounds()?;
        let layout = self.frame_layout.as_ref()?;
        let width = f32::from(canvas.size.width).max(1.);
        let height = f32::from(canvas.size.height).max(1.);
        Some((
            f32::from(position.x - canvas.origin.x) / width * layout.output_size[0] as f32,
            f32::from(position.y - canvas.origin.y) / height * layout.output_size[1] as f32,
        ))
    }

    fn picture_at(&self, position: Point<Pixels>) -> Option<Picture> {
        let pictures = self.frame_layout.as_ref()?.video_pictures.as_ref()?;
        let (x, y) = self.output_point(position)?;
        pictures.hit(x, y)
    }

    pub(super) fn render_video_reframe(
        &self,
        canvas_width: f32,
        canvas_height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layout = self.frame_layout.as_ref()?;
        let pictures = layout.video_pictures.as_ref()?;
        let active = self.video_reframe.picture().or(self.video_reframe.hover);
        let scale_x = canvas_width / layout.output_size[0].max(1) as f32;
        let scale_y = canvas_height / layout.output_size[1].max(1) as f32;
        let theme = self.theme;

        let mut surface = div()
            .id("video-reframe")
            .absolute()
            .inset_0()
            .cursor(if self.video_reframe.placing() {
                CursorStyle::Arrow
            } else if self.video_reframe.dragging() {
                CursorStyle::ClosedHand
            } else if active.is_some() {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.begin_video_pan(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.hover_video_picture(event.position, cx);
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                this.zoom_video_picture(event, window, cx);
            }));

        if let Some(picture) = active
            && let Some(area) = pictures.area(picture)
        {
            let window = area.window;
            let width = (window[2] - window[0]) * scale_x;
            let height = (window[3] - window[1]) * scale_y;
            let ink = Hsla::from(theme.recording);
            let mut outline = div()
                .absolute()
                .left(px(window[0] * scale_x))
                .top(px(window[1] * scale_y))
                .w(px(width))
                .h(px(height))
                .border_2()
                .border_color(ink.opacity(0.8))
                .child(
                    div()
                        .id("video-picture-grip")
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
                        .cursor(CursorStyle::PointingHand)
                        .bg(Hsla::from(gpui::black()).opacity(0.65))
                        .text_size(px(11.))
                        .text_color(Hsla::from(gpui::white()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.begin_video_place(picture, Grip::Move, event, window, cx);
                            }),
                        )
                        .child(
                            svg()
                                .path("icons/move.svg")
                                .size(px(12.))
                                .text_color(Hsla::from(gpui::white())),
                        )
                        .child(picture_name(picture)),
                );
            for corner in CORNERS {
                let left = if corner.is_right() { width } else { 0. } - HANDLE_SIZE / 2.;
                let top = if corner.is_bottom() { height } else { 0. } - HANDLE_SIZE / 2.;
                outline = outline.child(
                    div()
                        .id(gpui::ElementId::NamedInteger(
                            "video-picture-corner".into(),
                            corner as u64,
                        ))
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .size(px(HANDLE_SIZE))
                        .bg(Hsla::from(gpui::white()))
                        .border_1()
                        .border_color(ink)
                        .cursor(if corner.is_right() == corner.is_bottom() {
                            CursorStyle::ResizeUpLeftDownRight
                        } else {
                            CursorStyle::ResizeUpRightDownLeft
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.begin_video_place(
                                    picture,
                                    Grip::Resize(corner),
                                    event,
                                    window,
                                    cx,
                                );
                            }),
                        ),
                );
            }
            surface = surface.child(outline);
        }
        Some(surface.into_any_element())
    }

    fn hover_video_picture(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.video_reframe.dragging() {
            return;
        }
        let picture = self.picture_at(position);
        if self.video_reframe.hover != picture {
            self.video_reframe.hover = picture;
            cx.notify();
        }
    }

    fn begin_video_pan(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picture) = self.picture_at(event.position) else {
            return;
        };
        cx.stop_propagation();
        self.history.pause();
        self.video_reframe.drag = Some(Drag::Pan(picture, event.position));
        cx.notify();
        window.refresh();
    }

    pub(crate) fn begin_video_place(
        &mut self,
        picture: Picture,
        grip: Grip,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(layout) = self.frame_layout.as_ref() else {
            return;
        };
        let (Some(pictures), Some(content)) = (layout.video_pictures.clone(), layout.video_content)
        else {
            return;
        };
        let Some(area) = pictures.area(picture).copied() else {
            return;
        };
        let Some(from) = self.output_point(event.position) else {
            return;
        };
        let time = self.preview_or_playhead();
        let Some(target) = self
            .project
            .timeline
            .as_mut()
            .map(|timeline| timeline.video.layout_mut_at(time))
        else {
            return;
        };
        self.history.pause();
        self.video_reframe.drag = Some(Drag::Place(Box::new(Placing {
            picture,
            grip,
            target,
            pictures,
            content,
            window: area.window,
            from,
        })));
        cx.notify();
        window.refresh();
    }

    pub(crate) fn video_reframe_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.video_reframe.drag.clone() {
            Some(Drag::Pan(picture, last)) => {
                self.pan_video_picture(picture, last, event, window, cx)
            }
            Some(Drag::Place(placing)) => {
                let Some(to) = self.output_point(event.position) else {
                    return;
                };
                self.place_video_picture(&placing, to, window, cx);
            }
            None => {}
        }
    }

    pub(crate) fn place_video_picture(
        &mut self,
        placing: &Placing,
        to: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = match placing.grip {
            Grip::Move => moved_window(
                placing.window,
                [to.0 - placing.from.0, to.1 - placing.from.1],
                placing.content,
            ),
            Grip::Resize(corner) => {
                resized_window(placing.window, corner, [to.0, to.1], placing.content)
            }
        };
        let (picture, target, pictures, content) = (
            placing.picture,
            placing.target,
            placing.pictures.clone(),
            placing.content,
        );
        self.edit_video_layout("video-place", target, window, cx, move |layout| {
            let placed = layout.with_window(&pictures, content, picture, next);
            let changed = placed != *layout;
            *layout = placed;
            changed
        });
    }

    fn pan_video_picture(
        &mut self,
        picture: Picture,
        last: Point<Pixels>,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slack) = self
            .frame_layout
            .as_ref()
            .and_then(|layout| layout.video_pictures.as_ref())
            .and_then(|pictures| pictures.area(picture))
            .map(|area| area.slack)
        else {
            return;
        };
        let (Some(from), Some(to)) = (self.output_point(last), self.output_point(event.position))
        else {
            return;
        };
        self.video_reframe.drag = Some(Drag::Pan(picture, event.position));
        let delta = [to.0 - from.0, to.1 - from.1];
        self.edit_framing("video-reframe", picture, window, cx, move |framing| {
            let next = framing.dragged(delta, slack);
            let changed = next != *framing;
            *framing = next;
            changed
        });
    }

    pub(crate) fn video_reframe_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_reframe.drag.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
        cx.notify();
    }

    fn zoom_video_picture(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picture) = self.picture_at(event.position) else {
            return;
        };
        cx.stop_propagation();
        let lines = f32::from(event.delta.pixel_delta(px(20.)).y);
        let factor = f64::from((-lines * WHEEL_SENSITIVITY).exp());
        self.zoom_video_picture_by(picture, factor, window, cx);
    }

    pub(crate) fn zoom_video_picture_by(
        &mut self,
        picture: Picture,
        factor: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.video_reframe.wheel.is_none() {
            self.history.pause();
        }
        self.video_reframe.wheel = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(WHEEL_SETTLE).await;
            this.update_in(cx, |this, window, cx| this.finish_video_wheel(window, cx))
                .ok();
        }));
        self.edit_framing("video-zoom", picture, window, cx, move |framing| {
            let next = framing.zoomed_by(factor);
            let changed = next != *framing;
            *framing = next;
            changed
        });
    }

    pub(crate) fn finish_video_wheel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_reframe.wheel.take().is_none() {
            return;
        }
        let config = self.project.clone();
        self.history.resume(&config);
        self.schedule_save(window, cx);
    }
}

#[cfg(test)]
impl Placing {
    pub(crate) fn for_test(
        picture: Picture,
        grip: Grip,
        target: LayoutTarget,
        pictures: Pictures,
        content: [f32; 4],
        from: (f32, f32),
    ) -> Self {
        let window = pictures.area(picture).map_or([0.; 4], |area| area.window);
        Self {
            picture,
            grip,
            target,
            pictures,
            content,
            window,
            from,
        }
    }
}
