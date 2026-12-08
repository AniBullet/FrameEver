use frameever_project::{
    ComparisonCorner, ComparisonLayoutKind, ComparisonLayoutSegment, ProjectConfiguration,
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

impl EditorWindow {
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
