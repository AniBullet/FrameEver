use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, FontWeight, Global, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, RenderImage, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, Task, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, div, prelude::FluentBuilder as _, px, relative, size, svg,
};

use crate::{
    carousel::Carousel,
    changelog::{self, Notes},
    i18n::{self, Language, t},
    theme::{Theme, motion},
    ui::{self, Button, ButtonSize, ButtonVariant},
    whats_new_clip::{self, ClipPlayer},
};

const WIDTH: f32 = 960.;
const HEIGHT: f32 = 540.;
const BORDER: f32 = 1.;
const SIDEBAR_WIDTH: f32 = 184.;
const PADDING: f32 = 20.;
const BAR_HEIGHT: f32 = 44.;
const ROW_HEIGHT: f32 = 44.;
const CAPTION_GAP: f32 = 16.;
const CAPTION_ROW: f32 = 32.;
const PICTURE_WIDTH: f32 = WIDTH - 2. * BORDER - SIDEBAR_WIDTH - 2. * PADDING;
const PICTURE_HEIGHT: f32 = PICTURE_WIDTH * 9. / 16.;
const TICK: Duration = Duration::from_millis(33);
const FALLBACK_LOOP_MS: u32 = 5000;

#[derive(Default)]
struct WindowGlobal {
    handle: Option<WindowHandle<WhatsNewWindow>>,
}

impl Global for WindowGlobal {}

pub(crate) fn newest() -> Option<(String, Notes)> {
    let sections = changelog::parse(changelog::BUNDLED);
    let section = changelog::section_for(&sections, whats_new_clip::VERSION)?;
    let highlights = section.notes.highlights_for(false).len();
    (highlights > 0 && !whats_new_clip::CLIPS.is_empty())
        .then(|| (section.version.clone(), section.notes.clone()))
}

pub(crate) fn release(version: &str) -> Option<(String, Notes)> {
    let sections = changelog::parse(changelog::BUNDLED);
    let section = changelog::section_for(&sections, version)?;
    (section.notes.change_count() > 0 || !section.notes.highlights_for(false).is_empty())
        .then(|| (section.version.clone(), section.notes.clone()))
}

pub(crate) fn content(tab: Option<usize>) -> Option<(String, Notes)> {
    match tab {
        Some(_) => newest(),
        None => release(crate::updates::current_version_label()).or_else(newest),
    }
}

pub(crate) fn open(tab: Option<usize>, cx: &mut App) {
    let Some((version, notes)) = content(tab) else {
        return;
    };
    if let Some(handle) = cx
        .try_global::<WindowGlobal>()
        .and_then(|global| global.handle)
    {
        let reused = handle
            .update(cx, |this, window, cx| {
                if this.version != version {
                    window.remove_window();
                    return false;
                }
                if let Some(tab) = tab {
                    this.show_tab(tab, window, cx);
                }
                window.activate_window();
                true
            })
            .unwrap_or(false);
        if reused {
            cx.activate(true);
            return;
        }
    }
    crate::updates::whats_new_opened(cx);
    let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(t!("What's new"));
            cx.new(|cx| WhatsNewWindow::new(version, notes, tab, window, cx))
        },
    );
    match opened {
        Ok(handle) => {
            cx.set_global(WindowGlobal {
                handle: Some(handle),
            });
            cx.activate(true);
        }
        Err(error) => tracing::warn!("what's new window failed to open: {error:#}"),
    }
}

fn closed(cx: &mut App) {
    cx.set_global(WindowGlobal::default());
}

pub(crate) struct WhatsNewWindow {
    theme: Theme,
    focus: FocusHandle,
    tabs_focus: FocusHandle,
    version: String,
    notes: Notes,
    english: bool,
    carousel: Carousel,
    clips: Vec<Option<ClipPlayer>>,
    frames: Vec<Option<Arc<RenderImage>>>,
    reduced_motion: bool,
    showing_changes: bool,
    last_tick: Instant,
    _ticker: Task<()>,
}

impl WhatsNewWindow {
    fn new(
        version: String,
        notes: Notes,
        tab: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        window.on_window_should_close(cx, |_, cx| {
            cx.defer(closed);
            true
        });
        crate::theme::bind_window(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let english = i18n::current() == Language::English;
        let count = if version == whats_new_clip::VERSION {
            notes
                .highlights_for(english)
                .len()
                .min(whats_new_clip::CLIPS.len())
        } else {
            0
        };
        let clips: Vec<Option<ClipPlayer>> = (0..count)
            .map(|index| ClipPlayer::new(whats_new_clip::CLIPS[index]))
            .collect();
        let loops = clips
            .iter()
            .map(|clip| clip.as_ref().map_or(FALLBACK_LOOP_MS, ClipPlayer::total_ms))
            .collect();
        let stills = whats_new_clip::stills();
        let frames = (0..count).map(|index| stills.get(index).cloned()).collect();
        let reduced_motion = cx.reduce_motion();
        let carousel = Carousel::new(loops, reduced_motion);
        let carousel = match tab {
            Some(tab) => carousel.open_on(tab),
            None => carousel,
        };
        let ticker = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this
                    .update_in(cx, |this, window, cx| this.tick(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut this = Self {
            theme: Theme::for_window(window, cx, true),
            focus,
            tabs_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            version,
            notes,
            english,
            carousel,
            clips,
            frames,
            reduced_motion,
            showing_changes: count == 0,
            last_tick: Instant::now(),
            _ticker: ticker,
        };
        if count > 0 {
            this.show_frame(window);
        }
        this
    }

    fn count(&self) -> usize {
        self.clips.len()
    }

    fn highlights(&self) -> &[changelog::Highlight] {
        let all = self.notes.highlights_for(self.english);
        &all[..all.len().min(self.count())]
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_millis().min(100) as u32;
        self.last_tick = now;
        if cx.reduce_motion() != self.reduced_motion {
            self.reduced_motion = cx.reduce_motion();
            self.carousel.set_reduced_motion(self.reduced_motion);
            self.show_frame(window);
            cx.notify();
        }
        let was_paused = self.carousel.paused();
        self.carousel
            .set_focus(self.tabs_focus.contains_focused(window, cx));
        if was_paused != self.carousel.paused() {
            cx.notify();
        }
        if self.showing_changes || !self.carousel.animating() {
            return;
        }
        self.carousel.tick(dt);
        self.show_frame(window);
        cx.notify();
    }

    fn show_frame(&mut self, window: &mut Window) {
        let active = self.carousel.active();
        let position = if self.carousel.shows_play_button() {
            0
        } else {
            self.carousel.position_ms()
        };
        let still = whats_new_clip::stills().get(active).cloned();
        let next = if position == 0 {
            if let Some(clip) = self.clips[active].as_mut() {
                clip.rewind();
            }
            still
        } else {
            self.clips[active]
                .as_mut()
                .and_then(|clip| clip.frame_at(position))
                .or(still)
        };
        self.replace_frame(active, next, window);
        if !self.carousel.sliding() {
            for index in 0..self.count() {
                if index != active {
                    if let Some(clip) = self.clips[index].as_mut() {
                        clip.rewind();
                    }
                    let still = whats_new_clip::stills().get(index).cloned();
                    self.replace_frame(index, still, window);
                }
            }
        }
    }

    fn replace_frame(&mut self, index: usize, next: Option<Arc<RenderImage>>, window: &mut Window) {
        let stills = whats_new_clip::stills();
        let old = std::mem::replace(&mut self.frames[index], next);
        if let Some(old) = old {
            let kept = self.frames[index]
                .as_ref()
                .is_some_and(|new| Arc::ptr_eq(new, &old));
            let is_still = stills.iter().any(|still| Arc::ptr_eq(still, &old));
            if !kept && !is_still {
                let _ = window.drop_image(old);
            }
        }
    }

    fn show_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.showing_changes = false;
        self.carousel.select(index);
        self.last_tick = Instant::now();
        self.show_frame(window);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        cx.defer(closed);
    }

    fn show_changes(&mut self, cx: &mut Context<Self>) {
        self.showing_changes = true;
        self.carousel.pin();
        self.carousel.set_hover(false);
        cx.notify();
    }

    fn step_tab(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.count() as i32;
        if count == 0 {
            return;
        }
        let index = if self.showing_changes {
            if delta > 0 { 0 } else { count - 1 }
        } else {
            (self.carousel.active() as i32 + delta).rem_euclid(count)
        };
        self.show_tab(index as usize, window, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.close(window, cx),
            "up" | "left" => self.step_tab(-1, window, cx),
            "down" | "right" => self.step_tab(1, window, cx),
            _ => {}
        }
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let active = self.carousel.active();
        let showing_changes = self.showing_changes;
        let progress = if self.carousel.shows_play_button() {
            0.
        } else {
            self.carousel.progress().clamp(0., 1.)
        };
        let change_count = self.notes.change_count();
        div()
            .id("whats-new-tabs")
            .role(gpui::Role::TabList)
            .aria_label(t!("What's new"))
            .track_focus(&self.tabs_focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(2.))
            .children(self.highlights().iter().enumerate().map(|(index, item)| {
                let selected = index == active && !showing_changes;
                no_drag(tab_row(&theme, ("whats-new-tab", index), selected))
                    .aria_label(SharedString::from(item.title.clone()))
                    .child(div().min_w_0().truncate().child(item.title.clone()))
                    .when(selected, |this| {
                        this.child(
                            div()
                                .absolute()
                                .left(px(12.))
                                .right(px(12.))
                                .bottom(px(6.))
                                .h(px(2.))
                                .rounded_full()
                                .bg(theme.border_strong)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(progress))
                                        .rounded_full()
                                        .bg(theme.primary),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_tab(index, window, cx);
                    }))
            }))
            .child(
                no_drag(tab_row(&theme, "whats-new-all", showing_changes))
                    .aria_label(t!("All changes"))
                    .mt_auto()
                    .child(t!("All changes"))
                    .child(div().text_size(px(12.)).child(change_count.to_string()))
                    .on_click(cx.listener(|this, _, _, cx| this.show_changes(cx))),
            )
    }

    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let count = self.count();
        let position = self
            .carousel
            .strip_position(motion::ease_move)
            .clamp(0., count.saturating_sub(1) as f32);
        let play = self.carousel.shows_play_button();
        no_drag(div())
            .id("whats-new-stage")
            .relative()
            .flex_none()
            .w(px(PICTURE_WIDTH))
            .h(px(PICTURE_HEIGHT))
            .overflow_hidden()
            .rounded(px(8.))
            .bg(theme.muted)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.carousel.set_hover(*hovered);
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(-position * PICTURE_WIDTH))
                    .flex()
                    .flex_row()
                    .h_full()
                    .w(px(PICTURE_WIDTH * count as f32))
                    .children(self.frames.iter().map(|frame| {
                        div().flex_none().w(px(PICTURE_WIDTH)).h_full().when_some(
                            frame.clone(),
                            |this, frame| {
                                this.child(
                                    gpui::img(frame)
                                        .size_full()
                                        .object_fit(gpui::ObjectFit::Cover),
                                )
                            },
                        )
                    })),
            )
            .when(play, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id("whats-new-play")
                                .role(gpui::Role::Button)
                                .aria_label(t!("Play"))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(44.))
                                .rounded_full()
                                .bg(theme.primary)
                                .cursor_pointer()
                                .tooltip(move |_, cx| ui::Tooltip::new(&theme, t!("Play")).view(cx))
                                .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                                .child(
                                    svg()
                                        .path("icons/play.svg")
                                        .size(px(20.))
                                        .text_color(theme.primary_foreground),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.carousel.play_once();
                                    this.last_tick = Instant::now();
                                    this.show_frame(window);
                                    cx.notify();
                                })),
                        ),
                )
            })
    }

    fn changes(&self) -> impl IntoElement {
        let theme = self.theme;
        no_drag(div())
            .id("whats-new-changes")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(theme.secondary)
            .overflow_y_scroll()
            .children(self.notes.groups.iter().map(move |group| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(group.heading.clone())
                            .child(
                                div()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.muted_foreground)
                                    .child(group.items.len().to_string()),
                            ),
                    )
                    .children(group.items.iter().map(move |item| {
                        div()
                            .flex()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme.muted_foreground)
                            .child("•")
                            .child(div().flex_1().min_w_0().child(item.clone()))
                    }))
            }))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(16.))
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .pt(px(PADDING))
            .px(px(12.))
            .pb(px(16.))
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(8.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(t!("What's new")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(20.))
                            .px(px(6.))
                            .rounded(px(4.))
                            .bg(theme.primary)
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.primary_foreground)
                            .child(self.version.clone()),
                    ),
            )
            .child(self.tabs(cx))
    }

    fn close_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        no_drag(div())
            .id("whats-new-close")
            .role(gpui::Role::Button)
            .aria_label(t!("Close"))
            .flex()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.accent))
            .tooltip(move |_, cx| ui::Tooltip::new(&theme, t!("Close")).view(cx))
            .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
            .child(
                svg()
                    .path("icons/x.svg")
                    .size(px(14.))
                    .text_color(theme.muted_foreground),
            )
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
    }
}

fn no_drag<E: InteractiveElement>(element: E) -> E {
    element
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn tab_row(
    theme: &Theme,
    id: impl Into<gpui::ElementId>,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    let theme = *theme;
    div()
        .id(id)
        .role(gpui::Role::Tab)
        .aria_selected(selected)
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .flex_none()
        .h(px(ROW_HEIGHT))
        .px(px(12.))
        .rounded(px(8.))
        .text_size(px(13.5))
        .cursor_pointer()
        .when(selected, |this| {
            this.bg(theme.selection)
                .text_color(theme.selection_foreground)
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!selected, |this| {
            this.text_color(theme.muted_foreground)
                .hover(move |style| style.bg(theme.secondary).text_color(theme.foreground))
        })
}

impl Render for WhatsNewWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = Theme::for_window(window, cx, true);
        let theme = self.theme;
        let active = self.carousel.active();
        let line = self
            .highlights()
            .get(active)
            .map(|item| item.line.clone())
            .unwrap_or_default();
        let root = div()
            .id("whats-new")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .font_family(crate::theme::ui_font());
        #[cfg(target_os = "windows")]
        let root = root.window_control_area(gpui::WindowControlArea::Drag);
        #[cfg(not(target_os = "windows"))]
        let root = root.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.start_window_move();
        });
        root.child(self.sidebar(cx)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .flex_none()
                        .h(px(BAR_HEIGHT))
                        .px(px(12.))
                        .child(self.close_button(cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .px(px(PADDING))
                        .pb(px(PADDING))
                        .when(self.showing_changes, |this| this.child(self.changes()))
                        .when(!self.showing_changes, |this| this.child(self.stage(cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .flex_none()
                                .mt(px(CAPTION_GAP))
                                .h(px(CAPTION_ROW))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.5))
                                        .line_height(px(20.))
                                        .text_color(theme.muted_foreground)
                                        .when(!self.showing_changes, |this| this.child(line)),
                                )
                                .child(
                                    no_drag(div()).child(
                                        Button::plain(
                                            &theme,
                                            "whats-new-continue",
                                            ButtonVariant::Primary,
                                            ButtonSize::Sm,
                                        )
                                        .label(t!("Continue"))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.close(window, cx)
                                            }),
                                        ),
                                    ),
                                ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(
        cx: &mut gpui::TestAppContext,
        tab: Option<usize>,
    ) -> (gpui::Entity<WhatsNewWindow>, &mut gpui::VisualTestContext) {
        let (version, notes) = newest().expect("the newest version has highlights and clips");
        cx.add_window_view(move |window, cx| WhatsNewWindow::new(version, notes, tab, window, cx))
    }

    #[test]
    fn the_picture_takes_the_space_the_sidebar_and_one_caption_row_leave() {
        assert!(SIDEBAR_WIDTH <= 200., "sidebar is {SIDEBAR_WIDTH} px");
        let below_picture =
            HEIGHT - 2. * BORDER - BAR_HEIGHT - PICTURE_HEIGHT - CAPTION_GAP - CAPTION_ROW;
        assert!(
            (0. ..=40.).contains(&below_picture),
            "{below_picture} px left under the caption row"
        );
    }

    #[gpui::test]
    fn the_window_draws_five_named_tabs_over_the_first_picture(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, None);
        let problems = crate::accessibility::unnamed_controls_after_drawing(cx);
        assert!(problems.is_empty(), "{problems:?}");
        view.read_with(cx, |this, _| {
            assert_eq!(this.count(), crate::changelog::MAX_HIGHLIGHTS);
            assert_eq!(this.carousel.active(), 0);
            assert!(this.frames.iter().all(Option::is_some));
        });
    }

    #[gpui::test]
    fn picking_a_tab_shows_that_clip_and_stops_the_auto_advance(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, None);
        view.update_in(cx, |this, window, cx| this.show_tab(3, window, cx));
        view.read_with(cx, |this, _| {
            assert_eq!(this.carousel.active(), 3);
            assert_eq!(this.carousel.mode(), crate::carousel::Mode::Pinned);
        });
        view.update_in(cx, |this, window, cx| {
            this.carousel.tick(60_000);
            this.show_frame(window);
            cx.notify();
        });
        view.read_with(cx, |this, _| assert_eq!(this.carousel.active(), 3));
    }

    #[gpui::test]
    fn the_picture_plays_the_clip_frame_by_frame(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, None);
        let first = view.read_with(cx, |this, _| this.frames[0].clone().unwrap());
        view.update_in(cx, |this, window, cx| {
            this.carousel.tick(1500);
            this.show_frame(window);
            cx.notify();
        });
        let later = view.read_with(cx, |this, _| this.frames[0].clone().unwrap());
        assert!(!Arc::ptr_eq(&first, &later));
        view.update_in(cx, |this, window, cx| {
            this.carousel.tick(4600);
            this.show_frame(window);
            cx.notify();
        });
        view.read_with(cx, |this, _| assert_eq!(this.carousel.active(), 1));
    }

    #[gpui::test]
    fn reduced_motion_opens_on_a_still_with_play_and_play_runs_the_clip_once(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = window(cx, None);
        let still = view.read_with(cx, |this, _| {
            assert!(this.carousel.shows_play_button());
            assert!(!this.carousel.animating());
            this.frames[0].clone().unwrap()
        });
        assert!(Arc::ptr_eq(&still, &whats_new_clip::stills()[0]));
        view.update_in(cx, |this, window, cx| {
            this.carousel.play_once();
            this.carousel.tick(800);
            this.show_frame(window);
            cx.notify();
        });
        let playing = view.read_with(cx, |this, _| this.frames[0].clone().unwrap());
        assert!(!Arc::ptr_eq(&still, &playing));
        view.update_in(cx, |this, window, cx| {
            this.carousel.tick(10_000);
            this.show_frame(window);
            cx.notify();
        });
        view.read_with(cx, |this, _| {
            assert!(this.carousel.shows_play_button());
            assert_eq!(this.carousel.active(), 0);
        });
    }

    #[test]
    fn the_window_is_sixteen_by_nine() {
        assert_eq!(WIDTH * 9., HEIGHT * 16.);
    }

    #[gpui::test]
    fn all_changes_replaces_the_picture_and_stops_the_auto_advance(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, None);
        view.update_in(cx, |this, window, cx| {
            this.last_tick = Instant::now() - Duration::from_millis(100);
            this.tick(window, cx);
        });
        let played = view.read_with(cx, |this, _| this.carousel.position_ms());
        assert!(played > 0);
        view.update_in(cx, |this, window, cx| {
            this.show_changes(cx);
            this.last_tick = Instant::now() - Duration::from_millis(100);
            this.tick(window, cx);
        });
        view.read_with(cx, |this, _| {
            assert_eq!(this.carousel.position_ms(), played);
        });
        view.read_with(cx, |this, _| {
            assert!(this.showing_changes);
            assert_eq!(this.carousel.mode(), crate::carousel::Mode::Pinned);
            assert_eq!(this.carousel.active(), 0);
        });
        let problems = crate::accessibility::unnamed_controls_after_drawing(cx);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[gpui::test]
    fn arrow_keys_leave_all_changes_for_the_ends_of_the_list(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, None);
        view.update_in(cx, |this, _, cx| this.show_changes(cx));
        view.update_in(cx, |this, window, cx| this.step_tab(-1, window, cx));
        view.read_with(cx, |this, _| {
            assert!(!this.showing_changes);
            assert_eq!(this.carousel.active(), this.count() - 1);
        });
        view.update_in(cx, |this, window, cx| {
            this.show_changes(cx);
            this.step_tab(1, window, cx);
        });
        view.read_with(cx, |this, _| {
            assert!(!this.showing_changes);
            assert_eq!(this.carousel.active(), 0);
        });
        view.update_in(cx, |this, window, cx| this.step_tab(1, window, cx));
        view.read_with(cx, |this, _| assert_eq!(this.carousel.active(), 1));
    }

    #[gpui::test]
    fn a_patch_version_opens_on_its_own_changes_without_clips(cx: &mut gpui::TestAppContext) {
        let sections = changelog::parse(changelog::BUNDLED);
        let patch = changelog::section_for(&sections, "1.2.2").expect("1.2.2 is in the changelog");
        let (version, notes) = (patch.version.clone(), patch.notes.clone());
        let (view, cx) = cx.add_window_view(move |window, cx| {
            WhatsNewWindow::new(version, notes, None, window, cx)
        });
        let problems = crate::accessibility::unnamed_controls_after_drawing(cx);
        assert!(problems.is_empty(), "{problems:?}");
        view.read_with(cx, |this, _| {
            assert_eq!(this.version, "1.2.2");
            assert_eq!(this.count(), 0);
            assert!(this.showing_changes);
            assert!(this.notes.change_count() > 0);
        });
    }

    #[gpui::test]
    fn the_changelog_tile_opens_the_window_on_its_tab(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, Some(2));
        view.read_with(cx, |this, _| {
            assert_eq!(this.carousel.active(), 2);
            assert_eq!(this.carousel.mode(), crate::carousel::Mode::Pinned);
        });
    }
}
