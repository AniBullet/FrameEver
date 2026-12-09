use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, FontWeight, Global, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    prelude::FluentBuilder as _, px, size, svg,
};

use crate::{
    brand::RELEASES_REPO,
    i18n::t,
    installer::Release,
    store::UpdateChannel,
    theme::Theme,
    ui::{self, Button, ButtonSize, ButtonVariant},
    updates::{self, Indicator, UpdateFailure, UpdateStatus},
};

const WIDTH: f32 = 440.;
const HEIGHT: f32 = 500.;
const BUSY_RECHECK: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Default)]
struct PanelGlobal {
    handle: Option<WindowHandle<UpdatePanel>>,
}

impl Global for PanelGlobal {}

pub fn open(cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<PanelGlobal>()
        .and_then(|panel| panel.handle)
    {
        let reused = handle
            .update(cx, |_, window, cx| {
                window.activate_window();
                cx.notify();
            })
            .is_ok();
        if reused {
            cx.activate(true);
            return;
        }
    }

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
            window.set_window_title(t!("Update FrameEver"));
            cx.new(|cx| UpdatePanel::new(window, cx))
        },
    );
    match opened {
        Ok(handle) => {
            cx.set_global(PanelGlobal {
                handle: Some(handle),
            });
            cx.activate(true);
        }
        Err(error) => tracing::warn!("update panel failed to open: {error:#}"),
    }
}

pub(crate) fn refresh(cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<PanelGlobal>()
        .and_then(|panel| panel.handle)
    {
        handle.update(cx, |_, _, cx| cx.notify()).ok();
    }
}

fn closed(cx: &mut App) {
    cx.set_global(PanelGlobal::default());
}

fn releases_url(release: Option<&Release>) -> String {
    match release {
        Some(release) => format!(
            "https://github.com/{RELEASES_REPO}/releases/tag/v{}",
            release.version
        ),
        None => format!("https://github.com/{RELEASES_REPO}/releases"),
    }
}

fn channel_label(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => t!("Stable"),
        UpdateChannel::Nightly => t!("Pre-release"),
    }
}

pub(crate) fn title_pill(theme: Theme, cx: &App) -> Option<gpui::Stateful<gpui::Div>> {
    let Some(indicator) = updates::current_indicator(cx) else {
        return whats_new_pill(theme, cx);
    };
    Some(indicator_pill(theme, &indicator).on_click(|_, _, cx| updates::open_panel(cx)))
}

fn indicator_pill(theme: Theme, indicator: &Indicator) -> gpui::Stateful<gpui::Div> {
    let (icon, label, short, failed): (&str, SharedString, Option<SharedString>, bool) =
        match indicator {
            Indicator::Available(version) => (
                "icons/download.svg",
                t!("{version} available", version = version).into(),
                None,
                false,
            ),
            Indicator::Downloading { percent, .. } => match percent {
                Some(percent) => (
                    "icons/download.svg",
                    t!("Downloading {percent}%", percent = percent).into(),
                    Some(format!("{percent}%").into()),
                    false,
                ),
                None => ("icons/download.svg", t!("Downloading…").into(), None, false),
            },
            Indicator::Ready(_) => (
                "icons/refresh-cw.svg",
                t!("Restart to update").into(),
                None,
                false,
            ),
            Indicator::Installing(_) => (
                "icons/refresh-cw.svg",
                t!("Installing…").into(),
                None,
                false,
            ),
            Indicator::Failed => (
                "icons/triangle-alert.svg",
                t!("Update failed").into(),
                None,
                true,
            ),
        };
    pill_shell(theme, "update-pill", Some(icon), label, short, failed)
}

const PILL_MAX_WIDTH: f32 = 160.;

fn pill_colors(theme: Theme, failed: bool) -> (Hsla, Hsla) {
    if failed {
        (theme.danger_text.into(), theme.danger_tint.into())
    } else {
        (theme.foreground.into(), theme.secondary.into())
    }
}

fn whats_new_pill(theme: Theme, cx: &App) -> Option<gpui::Stateful<gpui::Div>> {
    updates::whats_new_pill(cx).then(|| {
        pill_shell(
            theme,
            "whats-new-pill",
            Some("icons/wand-sparkles.svg"),
            t!(
                "What's new in {version}",
                version = updates::current_version_label()
            )
            .into(),
            None,
            false,
        )
        .on_click(|_, _, cx| crate::whats_new_window::open(None, cx))
    })
}

fn pill_shell(
    theme: Theme,
    id: &'static str,
    icon: Option<&'static str>,
    label: SharedString,
    short: Option<SharedString>,
    failed: bool,
) -> gpui::Stateful<gpui::Div> {
    let (ink, fill) = pill_colors(theme, failed);
    let hint = label.clone();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .when(cfg!(target_os = "windows"), |this| this.occlude())
        .tab_index(0)
        .flex()
        .min_w(px(22.))
        .max_w(px(PILL_MAX_WIDTH))
        .overflow_hidden()
        .items_center()
        .gap(px(6.))
        .h(px(22.))
        .px(px(8.))
        .rounded(px(11.))
        .bg(fill)
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(ink)
        .cursor_pointer()
        .when(!failed, |this| {
            this.hover(move |style| style.bg(theme.accent))
        })
        .tooltip(move |_, cx| ui::Tooltip::new(&theme, hint.clone()).view(cx))
        .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
        .when_some(icon, |this, icon| {
            this.child(
                svg()
                    .path(icon)
                    .flex_shrink_0()
                    .size(px(14.))
                    .text_color(ink),
            )
        })
        .child(div().min_w_0().truncate().child(short.unwrap_or(label)))
}

pub struct UpdatePanel {
    theme: Theme,
    focus: FocusHandle,
    busy_recheck: Option<gpui::Task<()>>,
    changes_open: bool,
}

impl UpdatePanel {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.on_window_should_close(cx, |_, cx| {
            cx.defer(closed);
            true
        });
        crate::theme::bind_window(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            theme: Theme::for_window(window, cx, true),
            focus,
            busy_recheck: None,
            changes_open: false,
        }
    }

    fn recheck_while_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if !busy {
            self.busy_recheck = None;
            return;
        }
        if self.busy_recheck.is_some() {
            return;
        }
        self.busy_recheck = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BUSY_RECHECK).await;
            this.update(cx, |this, cx| {
                this.busy_recheck = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        cx.defer(closed);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.close(window, cx);
        }
    }

    fn button(
        &self,
        id: &'static str,
        variant: ButtonVariant,
        label: impl Into<SharedString>,
        disabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        Button::plain(&self.theme, id, variant, ButtonSize::Sm)
            .label(label)
            .disabled(disabled)
            .on_click(cx.listener(move |this, _, window, cx| action(this, window, cx)))
    }

    fn link(&self, id: &'static str, label: &'static str, url: String) -> impl IntoElement {
        let theme = self.theme;
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(12.))
            .text_color(theme.link)
            .cursor_pointer()
            .hover(|style| style.underline())
            .child(label)
            .child(
                svg()
                    .path("icons/external-link.svg")
                    .size(px(12.))
                    .text_color(theme.link),
            )
            .on_click(move |_, _, cx| cx.open_url(&url))
    }

    fn notes(&self, release: &Release, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let english = crate::i18n::current() == crate::i18n::Language::English;
        let notes = release
            .notes
            .as_deref()
            .map(crate::changelog::parse_notes)
            .unwrap_or_default();
        let headline = notes.headline_for(english).to_string();
        let highlights = notes.highlights_for(english).to_vec();
        let count = notes.change_count();
        let open = self.changes_open;
        div()
            .id("update-notes")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(theme.muted)
            .text_size(px(13.))
            .when(!headline.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(headline),
                )
            })
            .children(highlights.into_iter().map(move |item| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(item.title),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme.muted_foreground)
                            .child(item.line),
                    )
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(count > 0, |this| {
                        this.child(
                            div()
                                .id("update-all-changes")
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
                                .child(format!("· {count}"))
                                .child(
                                    svg()
                                        .path(if open {
                                            "icons/chevron-up.svg"
                                        } else {
                                            "icons/chevron-down.svg"
                                        })
                                        .size(px(12.))
                                        .text_color(theme.link),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.changes_open = !this.changes_open;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(self.link(
                        "update-changelog",
                        t!("Full changelog"),
                        releases_url(Some(release)),
                    )),
            )
            .when(open, |this| {
                this.children(notes.groups.into_iter().map(move |group| {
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
                                .child(group.heading)
                                .child(
                                    div()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(theme.muted_foreground)
                                        .child(group.items.len().to_string()),
                                ),
                        )
                        .children(group.items.into_iter().map(move |item| {
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(theme.muted_foreground)
                                .child("•")
                                .child(div().flex_1().min_w_0().child(item))
                        }))
                }))
            })
    }

    fn progress(&self, fraction: Option<f32>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .h(px(4.))
            .w_full()
            .rounded(px(2.))
            .bg(theme.muted)
            .child(
                div()
                    .h_full()
                    .rounded(px(2.))
                    .bg(theme.primary)
                    .w(gpui::relative(fraction.unwrap_or(0.).clamp(0., 1.))),
            )
    }

    fn message(&self, icon: &'static str, color: Hsla, text: String) -> impl IntoElement {
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(self.theme.foreground)
            .child(svg().path(icon).size(px(16.)).text_color(color))
            .child(div().flex_1().min_w_0().child(text))
    }

    fn actions(&self) -> gpui::Div {
        div().flex().items_center().gap(px(8.))
    }

    fn body(&mut self, status: &UpdateStatus, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let grow = || div().flex_1();
        match status {
            UpdateStatus::Available { release } => {
                let skipped = updates::skipped_version(cx).as_ref() == Some(&release.version);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(12.))
                    .child(self.notes(release, cx))
                    .child(
                        self.actions()
                            .map(|row| {
                                if skipped {
                                    row.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme.muted_foreground)
                                            .child(t!("You skipped this version.")),
                                    )
                                } else {
                                    row.child(self.button(
                                        "update-skip",
                                        ButtonVariant::Outline,
                                        t!("Skip this version"),
                                        false,
                                        cx,
                                        |this, window, cx| {
                                            updates::skip_version(cx);
                                            this.close(window, cx);
                                        },
                                    ))
                                }
                            })
                            .child(grow())
                            .child(self.button(
                                "update-later",
                                ButtonVariant::Gray,
                                t!("Remind me later"),
                                false,
                                cx,
                                |this, window, cx| {
                                    updates::remind_later(cx);
                                    this.close(window, cx);
                                },
                            ))
                            .child(self.button(
                                "update-download",
                                ButtonVariant::Primary,
                                t!("Download and install"),
                                false,
                                cx,
                                |_, _, cx| updates::download(cx),
                            )),
                    )
                    .into_any_element()
            }
            UpdateStatus::Downloading { release, fraction } => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(12.))
                .child(self.notes(release, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            self.actions()
                                .text_size(px(12.))
                                .text_color(theme.muted_foreground)
                                .child(match fraction {
                                    Some(fraction) => t!(
                                        "Downloading · {percent}%",
                                        percent = (fraction * 100.).round() as u32
                                    ),
                                    None => t!("Downloading…").to_string(),
                                })
                                .child(grow())
                                .child(self.button(
                                    "update-cancel",
                                    ButtonVariant::Gray,
                                    t!("Cancel"),
                                    false,
                                    cx,
                                    |_, _, cx| updates::cancel_download(cx),
                                )),
                        )
                        .child(self.progress(*fraction)),
                )
                .child(self.actions().child(grow()).child(self.button(
                    "update-hide",
                    ButtonVariant::Gray,
                    t!("Hide"),
                    false,
                    cx,
                    |this, window, cx| this.close(window, cx),
                )))
                .into_any_element(),
            UpdateStatus::Ready { .. } | UpdateStatus::Installed { .. } => {
                let busy = updates::work_in_flight(cx);
                self.recheck_while_busy(busy, cx);
                let notes = match status {
                    UpdateStatus::Ready { release } => Some(self.notes(release, cx)),
                    _ => None,
                };
                let without_notes = notes.is_none();
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(12.))
                    .children(notes)
                    .when(without_notes, |this| this.child(grow()))
                    .child(
                        self.actions()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(theme.muted_foreground)
                                    .child(if busy {
                                        updates::busy_message()
                                    } else {
                                        t!("Your recordings and projects are kept.")
                                    }),
                            )
                            .child(self.button(
                                "update-ready-later",
                                ButtonVariant::Gray,
                                t!("Later"),
                                false,
                                cx,
                                |this, window, cx| this.close(window, cx),
                            ))
                            .child(self.button(
                                "update-restart",
                                ButtonVariant::Primary,
                                t!("Restart to update"),
                                busy,
                                cx,
                                |_, _, cx| updates::install_and_relaunch(cx),
                            )),
                    )
                    .into_any_element()
            }
            UpdateStatus::Installing { version } => div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme.foreground)
                        .child(t!(
                            "Installing {version}… FrameEver reopens by itself.",
                            version = version
                        )),
                )
                .child(self.progress(Some(1.)))
                .into_any_element(),
            UpdateStatus::Failed(failure) => {
                let release = match failure {
                    UpdateFailure::Download { release, .. } => Some(release.clone()),
                    UpdateFailure::Check(_) => None,
                };
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(12.))
                    .child(self.message(
                        "icons/triangle-alert.svg",
                        theme.danger_text.into(),
                        failure.message().to_string(),
                    ))
                    .child(grow())
                    .child(
                        self.actions()
                            .child(self.link(
                                "update-github",
                                t!("Download from GitHub"),
                                releases_url(release.as_ref()),
                            ))
                            .child(grow())
                            .child(self.button(
                                "update-failed-close",
                                ButtonVariant::Gray,
                                t!("Close"),
                                false,
                                cx,
                                |this, window, cx| this.close(window, cx),
                            ))
                            .child(self.button(
                                "update-retry",
                                ButtonVariant::Primary,
                                t!("Try again"),
                                false,
                                cx,
                                |_, _, cx| updates::retry(cx),
                            )),
                    )
                    .into_any_element()
            }
            UpdateStatus::Checking => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(theme.muted_foreground)
                .child(t!("Checking for updates…"))
                .into_any_element(),
            UpdateStatus::UpToDate | UpdateStatus::Idle => div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(12.))
                .child(self.message(
                    "icons/circle-check.svg",
                    theme.link.into(),
                    t!(
                        "FrameEver {version} is the newest version.",
                        version = updates::current_version_label()
                    ),
                ))
                .child(grow())
                .child(self.actions().child(grow()).child(self.button(
                    "update-current-close",
                    ButtonVariant::Gray,
                    t!("Close"),
                    false,
                    cx,
                    |this, window, cx| this.close(window, cx),
                )))
                .into_any_element(),
        }
    }
}

fn heading(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::Available { release }
        | UpdateStatus::Downloading { release, .. }
        | UpdateStatus::Ready { release } => {
            t!("FrameEver {version}", version = release.version)
        }
        UpdateStatus::Installing { version } | UpdateStatus::Installed { version, .. } => {
            t!("FrameEver {version}", version = version)
        }
        UpdateStatus::Failed(_) => t!("Update FrameEver").to_string(),
        UpdateStatus::Checking => t!("Checking for updates…").to_string(),
        UpdateStatus::UpToDate | UpdateStatus::Idle => t!("FrameEver is up to date").to_string(),
    }
}

impl Render for UpdatePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = Theme::for_window(window, cx, true);
        let theme = self.theme;
        let status = updates::status(cx);
        let subtitle = t!(
            "You have {version} · {channel}",
            version = updates::current_version_label(),
            channel = channel_label(updates::channel(cx))
        );
        div()
            .id("update-panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(18.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .font_family(crate::theme::ui_font())
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.foreground)
                                    .child(heading(&status)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id("update-close")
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
            .child(self.body(&status, cx))
    }
}

#[cfg(test)]
mod pill_tests {
    use super::*;

    const ROW: f32 = 200.;
    const ICONS: [&str; 4] = ["icon-0", "icon-1", "icon-2", "icon-3"];

    struct TitleRow(Indicator);

    impl Render for TitleRow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let theme = Theme::dark();
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .w(px(ROW))
                .h(px(40.))
                .child(div().flex_1().min_w_0())
                .child(indicator_pill(theme, &self.0).debug_selector(|| "pill".into()))
                .children(ICONS.map(|id| {
                    div().debug_selector(move || id.into()).child(
                        crate::main_window::surfaces::title_icon(theme, id, "icons/x.svg", id),
                    )
                }))
        }
    }

    #[gpui::test]
    fn a_long_update_label_never_pushes_the_title_icons(cx: &mut gpui::TestAppContext) {
        use gpui::{VisualTestContext, size};
        let version = semver::Version::new(12, 34, 56);
        for indicator in [
            Indicator::Available(version.clone()),
            Indicator::Downloading {
                version: version.clone(),
                percent: Some(100),
            },
            Indicator::Downloading {
                version: version.clone(),
                percent: None,
            },
            Indicator::Ready(version.clone()),
            Indicator::Installing(version.clone()),
            Indicator::Failed,
        ] {
            let shown = format!("{indicator:?}");
            let window = cx.open_window(size(px(ROW), px(40.)), move |_, _| TitleRow(indicator));
            cx.run_until_parked();
            let mut visual = VisualTestContext::from_window(window.into(), cx);
            let pill = visual.debug_bounds("pill").unwrap();
            let first = visual.debug_bounds(ICONS[0]).unwrap();
            assert!(
                pill.origin.x + pill.size.width <= first.origin.x,
                "{shown}: pill overlaps the first icon"
            );
            for id in ICONS {
                let icon = visual.debug_bounds(id).unwrap();
                assert_eq!(icon.size.width, px(28.), "{shown}: {id} was squeezed");
                assert!(
                    icon.origin.x + icon.size.width <= px(ROW),
                    "{shown}: {id} ends at {:?}, past the row",
                    icon.origin.x + icon.size.width
                );
            }
        }
    }

    #[test]
    fn the_title_bar_pill_text_reads_on_its_fill_in_both_themes() {
        for theme in [Theme::light(), Theme::dark()] {
            for failed in [false, true] {
                let (ink, fill) = pill_colors(theme, failed);
                let ratio = crate::theme::contrast(gpui::Rgba::from(ink), gpui::Rgba::from(fill));
                assert!(
                    ratio >= 4.5,
                    "{:?} pill (failed: {failed}) is {ratio:.2}:1",
                    theme.appearance
                );
            }
        }
    }
}
