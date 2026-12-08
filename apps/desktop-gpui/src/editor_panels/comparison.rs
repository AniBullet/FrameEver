use frameever_project::{
    ComparisonClip, ComparisonCorner, ComparisonFit, ComparisonHalf, ComparisonLayoutKind,
    ComparisonLayoutSegment, ComparisonTrack, Framing, ProjectConfiguration,
};

use super::*;

pub const COMPARISON_LAYOUTS: [(ComparisonLayoutKind, &str, &str); 6] = [
    (
        ComparisonLayoutKind::SideBySide,
        n!("Side by side"),
        n!("The default. Drag the divider to give one side more room."),
    ),
    (
        ComparisonLayoutKind::TopBottom,
        n!("Top and bottom"),
        n!("For wide videos that would lose their edges side by side."),
    ),
    (
        ComparisonLayoutKind::PictureInPicture,
        n!("Picture in picture"),
        n!("The comparison sits in a corner over Main. The slider sets its size."),
    ),
    (
        ComparisonLayoutKind::Wipe,
        n!("Wipe"),
        n!("One frame split at the divider: Main on the left, Comparison on the right."),
    ),
    (
        ComparisonLayoutKind::MainOnly,
        n!("Main only"),
        n!("Main alone, full frame. Use it before the comparison starts."),
    ),
    (
        ComparisonLayoutKind::ComparisonOnly,
        n!("Comparison only"),
        n!("Comparison alone, full frame."),
    ),
];

const CORNERS: [(ComparisonCorner, &str); 4] = [
    (ComparisonCorner::TopLeft, n!("Top left")),
    (ComparisonCorner::TopRight, n!("Top right")),
    (ComparisonCorner::BottomLeft, n!("Bottom left")),
    (ComparisonCorner::BottomRight, n!("Bottom right")),
];

pub fn layout_icon(kind: ComparisonLayoutKind) -> &'static str {
    crate::editor_timeline::comparison_layout_icon(kind)
}

fn layout_segment_mut(
    project: &mut ProjectConfiguration,
    index: usize,
) -> Option<&mut ComparisonLayoutSegment> {
    project
        .timeline
        .as_mut()?
        .comparison
        .as_mut()?
        .layouts
        .get_mut(index)
}

fn comparison_track_mut(project: &mut ProjectConfiguration) -> Option<&mut ComparisonTrack> {
    project.timeline.as_mut()?.comparison.as_mut()
}

const FITS: [(ComparisonFit, &str); 2] = [
    (ComparisonFit::Fill, n!("Fill")),
    (ComparisonFit::Fit, n!("Fit")),
];

impl EditorWindow {
    pub(crate) fn edit_comparison_track(
        &mut self,
        reason: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ComparisonTrack) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            comparison_track_mut(project).is_some_and(change)
        });
    }

    pub(crate) fn edit_comparison_clip(
        &mut self,
        reason: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ComparisonClip) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            comparison_track_mut(project)
                .and_then(|track| track.clips.get_mut(index))
                .is_some_and(change)
        });
    }

    pub(crate) fn set_comparison_fit(
        &mut self,
        half: ComparisonHalf,
        value: ComparisonFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_comparison_track("comparison-fit", window, cx, move |track| {
            let framing = track.framing.half_mut(half);
            let changed = framing.fit != value;
            framing.fit = value;
            changed
        });
    }

    pub(crate) fn reset_comparison_framing(
        &mut self,
        half: ComparisonHalf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_comparison_track("comparison-reset-framing", window, cx, move |track| {
            let framing = track.framing.half_mut(half);
            let changed = !framing.is_default();
            *framing = Framing::default();
            changed
        });
    }

    pub(crate) fn toggle_comparison_track_mute(
        &mut self,
        half: ComparisonHalf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_comparison_track("comparison-track-mute", window, cx, move |track| {
            match half {
                ComparisonHalf::Main => track.audio.main_muted = !track.audio.main_muted,
                ComparisonHalf::Comparison => {
                    track.audio.comparison_muted = !track.audio.comparison_muted;
                }
            }
            true
        });
    }

    pub(crate) fn toggle_comparison_clip_mute(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_comparison_clip("comparison-clip-mute", index, window, cx, |clip| {
            clip.muted = !clip.muted;
            true
        });
    }

    fn comparison_framing(&self, half: ComparisonHalf) -> Framing {
        self.timeline()
            .and_then(|timeline| timeline.comparison.as_ref())
            .map(|track| *track.framing.half(half))
            .unwrap_or_default()
    }

    fn render_framing_group(&self, half: ComparisonHalf, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let framing = self.comparison_framing(half);
        let (id, title) = match half {
            ComparisonHalf::Main => ("main", t!("Main framing")),
            ComparisonHalf::Comparison => ("comparison", t!("Comparison framing")),
        };
        ui::Field::section(&theme, title)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        ui::SegmentedControl::editor(
                            &theme,
                            SharedString::from(format!("comparison-fit-{id}")),
                            FITS.iter()
                                .map(|(value, label)| {
                                    ui::SegmentOption::new(tr(label), *value == framing.fit)
                                })
                                .collect(),
                        )
                        .stretch()
                        .on_select(cx.listener(
                            move |this, choice: &usize, window, cx| {
                                let Some((value, _)) = FITS.get(*choice) else {
                                    return;
                                };
                                this.set_comparison_fit(half, *value, window, cx);
                            },
                        )),
                    )
                    .child(self.slider_field(
                        t!("Zoom"),
                        SliderKey::Panel(PanelSlider::ComparisonZoom(half), 0),
                        "%",
                        cx,
                    ))
                    .child(
                        div().flex().flex_row().justify_end().child(
                            ui::EditorButton::plain(
                                &theme,
                                SharedString::from(format!("comparison-reset-framing-{id}")),
                            )
                            .left_icon("icons/refresh-cw.svg")
                            .label(t!("Reset framing"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.reset_comparison_framing(half, window, cx);
                                },
                            )),
                        ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_comparison_clip_panel(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some(clip) = self
            .timeline()
            .and_then(|timeline| timeline.comparison.as_ref())
            .and_then(|track| track.clips.get(index))
        else {
            return div().into_any_element();
        };
        let muted = clip.muted;
        let name = crate::editor_timeline::comparison_clip_name(clip, index);
        let readout = |label: SharedString, value: SharedString| {
            div()
                .flex()
                .flex_row()
                .justify_between()
                .items_center()
                .text_size(px(12.))
                .text_color(Hsla::from(theme.muted_foreground))
                .child(label)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Hsla::from(theme.foreground))
                        .child(value),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                ui::Field::section(&theme, t!("Clip")).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(readout(t!("Source").into(), name))
                        .child(readout(t!("Start").into(), format_time(clip.start).into()))
                        .child(readout(t!("End").into(), format_time(clip.end()).into()))
                        .child(readout(
                            t!("Duration").into(),
                            SharedString::from(format!("{:.2}s", clip.duration())),
                        )),
                ),
            )
            .child(
                ui::Field::section(&theme, t!("Audio")).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            ui::Field::editor_row(&theme, t!("Mute")).child(
                                ui::Toggle::plain(
                                    &theme,
                                    SharedString::from(format!("comparison-clip-mute-{index}")),
                                    muted,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.toggle_comparison_clip_mute(index, window, cx);
                                    },
                                )),
                            ),
                        )
                        .child(self.slider_field_disabled(
                            t!("Volume"),
                            SliderKey::Panel(PanelSlider::ComparisonClipVolume, index),
                            "%",
                            muted,
                            cx,
                        )),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_comparison_audio_groups(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.theme;
        let audio = self
            .timeline()
            .and_then(|timeline| timeline.comparison.as_ref())
            .map(|track| track.audio)?;
        let mut group = |half: ComparisonHalf, title: &'static str, muted: bool| {
            let id = match half {
                ComparisonHalf::Main => "main",
                ComparisonHalf::Comparison => "comparison",
            };
            ui::Field::section(&theme, title).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        ui::Field::editor_row(&theme, t!("Mute")).child(
                            ui::Toggle::plain(
                                &theme,
                                SharedString::from(format!("comparison-track-mute-{id}")),
                                muted,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.toggle_comparison_track_mute(half, window, cx);
                                },
                            )),
                        ),
                    )
                    .child(self.slider_field_disabled(
                        t!("Volume"),
                        SliderKey::Panel(PanelSlider::ComparisonVolume(half), 0),
                        "%",
                        muted,
                        cx,
                    )),
            )
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(group(
                    ComparisonHalf::Main,
                    t!("Clip track"),
                    audio.main_muted,
                ))
                .child(group(
                    ComparisonHalf::Comparison,
                    t!("Comparison track"),
                    audio.comparison_muted,
                ))
                .into_any_element(),
        )
    }

    pub(crate) fn edit_layout_segment(
        &mut self,
        reason: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ComparisonLayoutSegment) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            layout_segment_mut(project, index).is_some_and(change)
        });
    }

    pub(crate) fn render_comparison_layout_panel(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some(segment) = self
            .timeline()
            .and_then(|timeline| timeline.comparison.as_ref())
            .and_then(|track| track.layouts.get(index))
        else {
            return div().into_any_element();
        };
        let kind = segment.kind;
        let corner = segment.corner;
        let description = COMPARISON_LAYOUTS
            .iter()
            .find(|(candidate, ..)| *candidate == kind)
            .map_or("", |(_, _, text)| tr(text));

        let mut layout = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                    COMPARISON_LAYOUTS
                        .iter()
                        .enumerate()
                        .map(|(choice, (value, label, _))| {
                            let selected = *value == kind;
                            let ink = if selected {
                                Hsla::from(theme.foreground)
                            } else {
                                Hsla::from(theme.muted_foreground)
                            };
                            let value = *value;
                            div()
                                .id(SharedString::from(format!("comparison-layout-{choice}")))
                                .w(px(187.))
                                .flex()
                                .flex_row()
                                .gap(px(6.))
                                .justify_center()
                                .items_center()
                                .py(px(10.))
                                .px(px(8.))
                                .rounded(px(10.))
                                .border_1()
                                .border_color(if selected {
                                    Hsla::from(theme.secondary)
                                } else {
                                    gpui::transparent_black()
                                })
                                .when(selected, |this| this.bg(Hsla::from(theme.secondary)))
                                .text_size(px(12.))
                                .text_color(ink)
                                .child(svg().path(layout_icon(value)).size(px(14.)).text_color(ink))
                                .child(tr(label))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_layout_segment(
                                        "comparison-layout-kind",
                                        index,
                                        window,
                                        cx,
                                        move |segment| {
                                            let changed = segment.kind != value;
                                            segment.kind = value;
                                            changed
                                        },
                                    );
                                }))
                        }),
                ),
            )
            .child(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(Hsla::from(theme.card))
                    .border_1()
                    .border_color(Hsla::from(theme.editor.line))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(12.))
                            .text_center()
                            .text_color(Hsla::from(theme.muted_foreground))
                            .child(description),
                    ),
            );

        if kind.has_divider() {
            layout = layout.child(self.slider_field(
                t!("Divider"),
                SliderKey::Panel(PanelSlider::ComparisonDivider, index),
                "%",
                cx,
            ));
        }
        if kind == ComparisonLayoutKind::PictureInPicture {
            layout = layout
                .child(self.slider_field(
                    t!("Inset size"),
                    SliderKey::Panel(PanelSlider::ComparisonInset, index),
                    "%",
                    cx,
                ))
                .child(ui::Field::stacked(&theme, t!("Corner")).child(
                    div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                        CORNERS.iter().enumerate().map(|(choice, (value, label))| {
                            let selected = *value == corner;
                            let value = *value;
                            div()
                                .id(SharedString::from(format!("comparison-corner-{choice}")))
                                .w(px(90.))
                                .flex()
                                .justify_center()
                                .items_center()
                                .py(px(6.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if selected {
                                    Hsla::from(theme.secondary)
                                } else {
                                    gpui::transparent_black()
                                })
                                .when(selected, |this| this.bg(Hsla::from(theme.secondary)))
                                .text_size(px(12.))
                                .text_color(if selected {
                                    Hsla::from(theme.foreground)
                                } else {
                                    Hsla::from(theme.muted_foreground)
                                })
                                .child(tr(label))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_layout_segment(
                                        "comparison-layout-corner",
                                        index,
                                        window,
                                        cx,
                                        move |segment| {
                                            let changed = segment.corner != value;
                                            segment.corner = value;
                                            changed
                                        },
                                    );
                                }))
                        }),
                    ),
                ));
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(
                        ui::EditorButton::plain(&theme, "comparison-layout-done")
                            .left_icon("icons/check.svg")
                            .label(t!("Done"))
                            .on_click(
                                cx.listener(|this, _, _window, cx| this.set_selection(None, cx)),
                            ),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "comparison-layout-delete")
                            .danger(&theme)
                            .left_icon("icons/trash.svg")
                            .label(t!("Delete"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.delete_selected_segments(window, cx)
                            })),
                    ),
            )
            .child(ui::Field::section(&theme, t!("Layout")).child(layout))
            .child(self.render_framing_group(ComparisonHalf::Main, cx))
            .child(self.render_framing_group(ComparisonHalf::Comparison, cx))
            .child(
                ui::Field::section(&theme, t!("Transition")).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(self.slider_field(
                            t!("In"),
                            SliderKey::Panel(PanelSlider::ComparisonTransitionIn, index),
                            "secs",
                            cx,
                        ))
                        .child(self.slider_field(
                            t!("Out"),
                            SliderKey::Panel(PanelSlider::ComparisonTransitionOut, index),
                            "secs",
                            cx,
                        )),
                ),
            )
            .into_any_element()
    }
}
