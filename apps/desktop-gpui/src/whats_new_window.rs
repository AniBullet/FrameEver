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

const WIDTH: f32 = 560.;
const PADDING: f32 = 20.;
const PICTURE_WIDTH: f32 = WIDTH - 2. * PADDING;
const PICTURE_HEIGHT: f32 = PICTURE_WIDTH * 9. / 16.;
const HEIGHT: f32 = 616.;
const CHANGES_HEIGHT: f32 = 220.;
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

pub(crate) fn open(tab: Option<usize>, cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<WindowGlobal>()
        .and_then(|global| global.handle)
    {
        let reused = handle
            .update(cx, |this, window, cx| {
                if let Some(tab) = tab {
                    this.show_tab(tab, window, cx);
                }
                window.activate_window();
            })
            .is_ok();
        if reused {
            cx.activate(true);
            return;
        }
    }
    let Some((version, notes)) = newest() else {
        return;
    };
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
    changes_open: bool,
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
        let count = notes
            .highlights_for(english)
            .len()
            .min(whats_new_clip::CLIPS.len());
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
            changes_open: false,
            last_tick: Instant::now(),
            _ticker: ticker,
        };
        this.show_frame(window);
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
        if !self.carousel.animating() {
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
        self.carousel.select(index);
        self.last_tick = Instant::now();
        self.show_frame(window);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        cx.defer(closed);
    }

    fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changes_open = !self.changes_open;
        let height = if self.changes_open {
            HEIGHT + CHANGES_HEIGHT
        } else {
            HEIGHT
        };
        window.resize(size(px(WIDTH), px(height)));
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.close(window, cx),
            "left" => {
                self.carousel.step(-1);
                self.last_tick = Instant::now();
                self.show_frame(window);
                cx.notify();
            }
            "right" => {
                self.carousel.step(1);
                self.last_tick = Instant::now();
                self.show_frame(window);
                cx.notify();
            }
            _ => {}
        }
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let active = self.carousel.active();
        let progress = if self.carousel.shows_play_button() {
            0.
        } else {
            self.carousel.progress().clamp(0., 1.)
        };
        div()
            .id("whats-new-tabs")
            .track_focus(&self.tabs_focus)
            .flex()
            .items_center()
            .justify_between()
            .h(px(36.))
            .border_b_1()
            .border_color(theme.border)
            .children(self.highlights().iter().enumerate().map(|(index, item)| {
                let selected = index == active;
                div()
                    .id(("whats-new-tab", index))
                    .role(gpui::Role::Tab)
                    .aria_label(SharedString::from(item.title.clone()))
                    .relative()
                    .flex()
                    .items_center()
                    .h_full()
                    .px(px(4.))
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if selected {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .cursor_pointer()
                    .hover(move |style| style.text_color(theme.foreground))
                    .child(item.title.clone())
                    .when(selected, |this| {
                        this.child(
                            div()
                                .absolute()
                                .left_0()
                                .bottom(px(-1.))
                                .h(px(2.))
                                .w(relative(progress))
                                .bg(theme.primary),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_tab(index, window, cx);
                    }))
            }))
    }

    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let count = self.count();
        let position = self
            .carousel
            .strip_position(motion::ease_move)
            .clamp(0., count.saturating_sub(1) as f32);
        let play = self.carousel.shows_play_button();
        div()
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
        div()
            .id("whats-new-changes")
            .flex()
            .flex_col()
            .gap(px(10.))
            .h(px(CHANGES_HEIGHT - 12.))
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
        let headline = self.notes.headline_for(self.english).to_string();
        let changes_open = self.changes_open;
        let change_count = self.notes.change_count();
        div()
            .id("whats-new")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(PADDING))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .font_family(crate::theme::ui_font())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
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
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child(t!("Updated to {version}", version = self.version)),
                    )
                    .child(
                        div()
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
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(headline),
            )
            .child(self.tabs(cx))
            .child(
                div()
                    .h(px(40.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(theme.muted_foreground)
                    .child(line),
            )
            .child(self.stage(cx))
            .when(changes_open, |this| this.child(self.changes()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("whats-new-all")
                            .role(gpui::Role::Button)
                            .aria_label(t!("All changes"))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .text_color(theme.link)
                            .cursor_pointer()
                            .hover(|style| style.underline())
                            .child(t!("All changes"))
                            .child(format!("· {change_count}"))
                            .child(
                                svg()
                                    .path(if changes_open {
                                        "icons/chevron-up.svg"
                                    } else {
                                        "icons/chevron-down.svg"
                                    })
                                    .size(px(12.))
                                    .text_color(theme.link),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_changes(window, cx)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::plain(
                            &theme,
                            "whats-new-continue",
                            ButtonVariant::Primary,
                            ButtonSize::Sm,
                        )
                        .label(t!("Continue"))
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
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

    #[gpui::test]
    fn the_changelog_tile_opens_the_window_on_its_tab(cx: &mut gpui::TestAppContext) {
        let (view, cx) = window(cx, Some(2));
        view.read_with(cx, |this, _| {
            assert_eq!(this.carousel.active(), 2);
            assert_eq!(this.carousel.mode(), crate::carousel::Mode::Pinned);
        });
    }
}
