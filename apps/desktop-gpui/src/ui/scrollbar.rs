use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, DispatchPhase, Hitbox, HitboxBehavior, Hsla, IntoElement, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, Styled,
    Window, canvas, div, point, px, size,
};

use crate::theme::Theme;

const TRACK_WIDTH: f32 = 14.;
const INSET: f32 = 3.;
const THIN: f32 = 4.;
const WIDE: f32 = 8.;
const MIN_THUMB: f32 = 28.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollExtent {
    viewport: f32,
    content: f32,
    offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Thumb {
    top: f32,
    length: f32,
}

impl ScrollExtent {
    fn of(list: &ListState) -> Self {
        let viewport = f32::from(list.viewport_bounds().size.height);
        Self {
            viewport,
            content: viewport + f32::from(list.max_offset_for_scrollbar().y),
            offset: -f32::from(list.scroll_px_offset_for_scrollbar().y),
        }
    }

    fn scrollable(self) -> f32 {
        self.content - self.viewport
    }

    fn thumb(self, track: f32) -> Option<Thumb> {
        if self.scrollable() < 1. || track <= 0. {
            return None;
        }
        let length = (track * self.viewport / self.content).clamp(MIN_THUMB.min(track), track);
        let progress = (self.offset / self.scrollable()).clamp(0., 1.);
        Some(Thumb {
            top: (track - length) * progress,
            length,
        })
    }

    fn offset_for_thumb_top(self, track: f32, thumb: Thumb, top: f32) -> f32 {
        let travel = track - thumb.length;
        if travel <= 0. {
            return 0.;
        }
        top.clamp(0., travel) / travel * self.scrollable()
    }
}

#[derive(Default)]
struct DragCells {
    grab: Cell<Option<f32>>,
    hovered: Cell<bool>,
}

#[derive(Clone, Default)]
pub struct ScrollbarState(Rc<DragCells>);

impl ScrollbarState {
    fn end_drag(&self, list: &ListState) {
        if self.0.grab.take().is_some() {
            list.scrollbar_drag_ended();
        }
    }
}

#[derive(IntoElement)]
pub struct Scrollbar {
    list: ListState,
    state: ScrollbarState,
    rest: Hsla,
    active: Hsla,
}

impl Scrollbar {
    pub fn new(list: ListState, state: ScrollbarState, theme: &Theme) -> Self {
        Self {
            list,
            state,
            rest: theme.component.scrollbar_thumb.into(),
            active: theme.component.scrollbar_thumb_hover.into(),
        }
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(TRACK_WIDTH))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| self.paint(bounds, hitbox, window),
                )
                .size_full(),
            )
    }
}

impl Scrollbar {
    fn paint(self, bounds: Bounds<Pixels>, hitbox: Hitbox, window: &mut Window) {
        let Self {
            list,
            state,
            rest,
            active,
        } = self;
        let track = f32::from(bounds.size.height) - INSET * 2.;
        let extent = ScrollExtent::of(&list);
        let Some(thumb) = extent.thumb(track) else {
            state.end_drag(&list);
            return;
        };
        let lit = state.0.grab.get().is_some() || state.0.hovered.get();
        let width = if lit { WIDE } else { THIN };
        let thumb_bounds = Bounds::new(
            point(
                bounds.right() - px(INSET + width),
                bounds.top() + px(INSET + thumb.top),
            ),
            size(px(width), px(thumb.length)),
        );
        window.paint_quad(
            gpui::fill(thumb_bounds, if lit { active } else { rest }).corner_radii(px(width / 2.)),
        );

        let along = move |y: Pixels| f32::from(y - bounds.top()) - INSET;
        let scroll_to = {
            let list = list.clone();
            move |top: f32| {
                let offset = extent.offset_for_thumb_top(track, thumb, top);
                list.set_offset_from_scrollbar(point(px(0.), px(-offset)));
            }
        };

        window.on_mouse_event({
            let (list, state, scroll_to, hitbox) = (
                list.clone(),
                state.clone(),
                scroll_to.clone(),
                hitbox.clone(),
            );
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                let y = along(event.position.y);
                let on_thumb = (thumb.top..=thumb.top + thumb.length).contains(&y);
                let grab = if on_thumb {
                    y - thumb.top
                } else {
                    thumb.length / 2.
                };
                state.0.grab.set(Some(grab));
                list.scrollbar_drag_started();
                scroll_to(y - grab);
                cx.stop_propagation();
                window.refresh();
            }
        });

        window.on_mouse_event({
            let (list, state) = (list.clone(), state.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let hovered = hitbox.is_hovered(window);
                if state.0.hovered.replace(hovered) != hovered {
                    window.refresh();
                }
                let Some(grab) = state.0.grab.get() else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    state.end_drag(&list);
                    window.refresh();
                    return;
                }
                scroll_to(along(event.position.y) - grab);
                cx.stop_propagation();
                window.refresh();
            }
        });

        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                if state.0.grab.get().is_some() {
                    window.refresh();
                }
                state.end_drag(&list);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(offset: f32) -> ScrollExtent {
        ScrollExtent {
            viewport: 500.,
            content: 2000.,
            offset,
        }
    }

    #[test]
    fn content_that_fits_shows_no_thumb() {
        let fits = ScrollExtent {
            viewport: 500.,
            content: 500.,
            offset: 0.,
        };
        assert_eq!(fits.thumb(400.), None);
    }

    #[test]
    fn the_thumb_is_as_long_as_the_visible_share_and_moves_with_the_offset() {
        assert_eq!(
            extent(0.).thumb(400.),
            Some(Thumb {
                top: 0.,
                length: 100.
            })
        );
        assert_eq!(extent(750.).thumb(400.).map(|thumb| thumb.top), Some(150.));
        assert_eq!(extent(1500.).thumb(400.).map(|thumb| thumb.top), Some(300.));
    }

    #[test]
    fn a_long_list_still_gets_a_thumb_big_enough_to_grab() {
        let long = ScrollExtent {
            viewport: 500.,
            content: 500_000.,
            offset: 0.,
        };
        assert_eq!(long.thumb(400.).map(|thumb| thumb.length), Some(MIN_THUMB));
    }

    #[test]
    fn dragging_the_thumb_scrolls_in_proportion_and_stops_at_both_ends() {
        let at_top = extent(0.);
        let thumb = at_top.thumb(400.).unwrap();
        assert_eq!(at_top.offset_for_thumb_top(400., thumb, 150.), 750.);
        assert_eq!(at_top.offset_for_thumb_top(400., thumb, -40.), 0.);
        assert_eq!(at_top.offset_for_thumb_top(400., thumb, 900.), 1500.);
    }
}
