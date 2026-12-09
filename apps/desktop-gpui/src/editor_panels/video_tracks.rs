use frameever_project::{
    Framing, FramingFit, LayoutCorner, LayoutTarget, Picture, ProjectConfiguration, VideoClip,
    VideoLayout, VideoLayoutKind, VideoLayoutSegment, VideoTracks,
};

use super::*;
use crate::editor_timeline::video_track_name;

pub const VIDEO_LAYOUTS: [(VideoLayoutKind, &str, &str); 8] = [
    (
        VideoLayoutKind::SideBySide,
        n!("Side by side"),
        n!("Main and one video track next to each other. Drag the divider to give one more room."),
    ),
    (
        VideoLayoutKind::TopBottom,
        n!("Top and bottom"),
        n!("For wide videos that would lose their edges side by side."),
    ),
    (
        VideoLayoutKind::PictureInPicture,
        n!("Picture in picture"),
        n!("The video track sits in a corner over Main. The slider sets its size."),
    ),
    (
        VideoLayoutKind::Wipe,
        n!("Wipe"),
        n!("One frame split at the divider: Main on the left, the video track on the right."),
    ),
    (
        VideoLayoutKind::MainOnly,
        n!("Main only"),
        n!("Main alone, full frame."),
    ),
    (
        VideoLayoutKind::TrackOnly,
        n!("Video only"),
        n!("The video track alone, full frame."),
    ),
    (
        VideoLayoutKind::Grid,
        n!("Grid"),
        n!("Every picture gets an equal cell."),
    ),
    (
        VideoLayoutKind::Feature,
        n!("1 large 2 small"),
        n!("Main large on the left, the video tracks stacked on the right."),
    ),
];

const CORNERS: [(LayoutCorner, &str); 4] = [
    (LayoutCorner::TopLeft, n!("Top left")),
    (LayoutCorner::TopRight, n!("Top right")),
    (LayoutCorner::BottomLeft, n!("Bottom left")),
    (LayoutCorner::BottomRight, n!("Bottom right")),
];

const FITS: [(FramingFit, &str); 2] =
    [(FramingFit::Fill, n!("Fill")), (FramingFit::Fit, n!("Fit"))];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoHeader {
    ProjectLayout,
    Track(usize),
}

pub fn picture_name(picture: Picture) -> SharedString {
    match picture {
        Picture::Main => t!("Main").into(),
        Picture::Track(track) => video_track_name(track),
    }
}

fn video_tracks_mut(project: &mut ProjectConfiguration) -> Option<&mut VideoTracks> {
    project
        .timeline
        .as_mut()
        .map(|timeline| &mut timeline.video)
        .filter(|video| !video.tracks.is_empty())
}

fn layout_segment_mut(
    project: &mut ProjectConfiguration,
    index: usize,
) -> Option<&mut VideoLayoutSegment> {
    video_tracks_mut(project)?.layouts.get_mut(index)
}

fn shown_pictures(layout: &VideoLayout, tracks: usize) -> Vec<Picture> {
    let partner = Picture::Track(layout.track.min(tracks.saturating_sub(1)));
    match layout.kind {
        VideoLayoutKind::MainOnly => vec![Picture::Main],
        VideoLayoutKind::TrackOnly => vec![partner],
        kind if kind.pairs_main_with_one_track() => vec![Picture::Main, partner],
        _ => std::iter::once(Picture::Main)
            .chain((0..tracks).map(Picture::Track))
            .collect(),
    }
}

impl EditorWindow {
    pub(crate) fn video_tracks(&self) -> Option<&VideoTracks> {
        self.timeline()
            .map(|timeline| &timeline.video)
            .filter(|video| !video.tracks.is_empty())
    }

    pub(crate) fn edit_video_tracks(
        &mut self,
        reason: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut VideoTracks) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            video_tracks_mut(project).is_some_and(change)
        });
    }

    pub(crate) fn edit_video_clip(
        &mut self,
        reason: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut VideoClip) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            video_tracks_mut(project)
                .and_then(|video| video.clips.get_mut(index))
                .is_some_and(change)
        });
    }

    pub(crate) fn edit_video_layout(
        &mut self,
        reason: &'static str,
        target: LayoutTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut VideoLayout) -> bool,
    ) {
        self.edit_video_tracks(reason, window, cx, move |video| {
            let Some(mut layout) = video.layout_of(target) else {
                return false;
            };
            change(&mut layout) && video.set_layout_of(target, layout)
        });
    }

    pub(crate) fn edit_framing(
        &mut self,
        reason: &'static str,
        picture: Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Framing) -> bool,
    ) {
        self.edit_video_tracks(reason, window, cx, move |video| {
            video.framing_mut(picture).is_some_and(change)
        });
    }

    pub(crate) fn set_video_fit(
        &mut self,
        picture: Picture,
        value: FramingFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_framing("video-fit", picture, window, cx, move |framing| {
            let changed = framing.fit != value;
            framing.fit = value;
            changed
        });
    }

    pub(crate) fn reset_video_framing(
        &mut self,
        picture: Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_framing("video-reset-framing", picture, window, cx, |framing| {
            let changed = !framing.is_default();
            *framing = Framing::default();
            changed
        });
    }

    pub(crate) fn toggle_video_track_mute(
        &mut self,
        picture: Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_video_tracks("video-track-mute", window, cx, move |video| match picture {
            Picture::Main => {
                video.main_audio.muted = !video.main_audio.muted;
                true
            }
            Picture::Track(track) => video.tracks.get_mut(track).is_some_and(|track| {
                track.muted = !track.muted;
                true
            }),
        });
    }

    pub(crate) fn toggle_video_clip_mute(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_video_clip("video-clip-mute", index, window, cx, |clip| {
            clip.muted = !clip.muted;
            true
        });
    }

    pub(crate) fn picture_muted(&self, picture: Picture) -> bool {
        self.video_tracks().is_some_and(|video| match picture {
            Picture::Main => video.main_audio.muted,
            Picture::Track(track) => video.tracks.get(track).is_none_or(|track| track.muted),
        })
    }

    pub(crate) fn picture_volume(&self, picture: Picture) -> f64 {
        self.video_tracks().map_or(1.0, |video| match picture {
            Picture::Main => video.main_audio.volume,
            Picture::Track(track) => video.tracks.get(track).map_or(1.0, |track| track.volume),
        })
    }

    pub(crate) fn set_picture_volume(
        &mut self,
        picture: Picture,
        volume: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_video_tracks("video-volume", window, cx, move |video| match picture {
            Picture::Main => {
                video.main_audio.volume = volume;
                true
            }
            Picture::Track(track) => video.tracks.get_mut(track).is_some_and(|track| {
                track.volume = volume;
                true
            }),
        });
    }

    fn picture_framing(&self, picture: Picture) -> Framing {
        self.video_tracks()
            .and_then(|video| video.framing(picture).copied())
            .unwrap_or_default()
    }

    fn render_framing_group(&self, picture: Picture, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let framing = self.picture_framing(picture);
        let id = picture.index();
        let title = match picture {
            Picture::Main => SharedString::from(t!("Main framing")),
            Picture::Track(track) => {
                SharedString::from(t!("Video {number} framing", number = track + 1))
            }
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
                            SharedString::from(format!("video-fit-{id}")),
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
                                this.set_video_fit(picture, *value, window, cx);
                            },
                        )),
                    )
                    .child(self.slider_field(
                        t!("Zoom"),
                        SliderKey::Panel(PanelSlider::VideoZoom(picture), 0),
                        "%",
                        cx,
                    ))
                    .child(
                        div().flex().flex_row().justify_end().child(
                            ui::EditorButton::plain(
                                &theme,
                                SharedString::from(format!("video-reset-framing-{id}")),
                            )
                            .left_icon("icons/refresh-cw.svg")
                            .label(t!("Reset framing"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.reset_video_framing(picture, window, cx);
                                },
                            )),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_picture_audio_group(
        &self,
        picture: Picture,
        title: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let muted = self.picture_muted(picture);
        let id = picture.index();
        ui::Field::section(&theme, title)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        ui::Field::editor_row(&theme, t!("Mute")).child(
                            ui::Toggle::plain(
                                &theme,
                                SharedString::from(format!("video-track-mute-{id}")),
                                muted,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.toggle_video_track_mute(picture, window, cx);
                                },
                            )),
                        ),
                    )
                    .child(self.slider_field_disabled(
                        t!("Volume"),
                        SliderKey::Panel(PanelSlider::VideoVolume(picture), 0),
                        "%",
                        muted,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_video_track_panel(
        &self,
        track: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .video_tracks()
            .is_none_or(|video| track >= video.tracks.len())
        {
            return div().into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.render_framing_group(Picture::Track(track), cx))
            .child(self.render_picture_audio_group(
                Picture::Track(track),
                t!("Track audio").into(),
                cx,
            ))
            .into_any_element()
    }

    pub(crate) fn render_video_clip_panel(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some(clip) = self.video_tracks().and_then(|video| video.clips.get(index)) else {
            return div().into_any_element();
        };
        let muted = clip.muted;
        let track = clip.track as usize;
        let name = crate::editor_timeline::video_clip_name(clip, index);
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
                        .child(readout(t!("Track").into(), video_track_name(track)))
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
                ui::Field::section(&theme, t!("Clip audio")).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            ui::Field::editor_row(&theme, t!("Mute")).child(
                                ui::Toggle::plain(
                                    &theme,
                                    SharedString::from(format!("video-clip-mute-{index}")),
                                    muted,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.toggle_video_clip_mute(index, window, cx);
                                    },
                                )),
                            ),
                        )
                        .child(self.slider_field_disabled(
                            t!("Volume"),
                            SliderKey::Panel(PanelSlider::VideoClipVolume, index),
                            "%",
                            muted,
                            cx,
                        )),
                ),
            )
            .child(self.render_video_track_panel(track, cx))
            .into_any_element()
    }

    pub(crate) fn render_video_audio_groups(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tracks = self.video_tracks()?.tracks.len();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(self.render_picture_audio_group(Picture::Main, t!("Clip track").into(), cx))
                .children((0..tracks).map(|track| {
                    self.render_picture_audio_group(
                        Picture::Track(track),
                        video_track_name(track),
                        cx,
                    )
                }))
                .into_any_element(),
        )
    }

    pub(crate) fn edit_layout_segment(
        &mut self,
        reason: &'static str,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut VideoLayoutSegment) -> bool,
    ) {
        self.edit_project(reason, window, cx, move |project| {
            layout_segment_mut(project, index).is_some_and(change)
        });
    }

    fn layout_choice_tile(
        &self,
        id: SharedString,
        label: SharedString,
        icon: Option<&'static str>,
        selected: bool,
        width: f32,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let ink = if selected {
            Hsla::from(theme.foreground)
        } else {
            Hsla::from(theme.muted_foreground)
        };
        div()
            .id(id)
            .w(px(width))
            .flex()
            .flex_row()
            .gap(px(6.))
            .justify_center()
            .items_center()
            .py(px(8.))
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
            .children(icon.map(|icon| svg().path(icon).size(px(14.)).text_color(ink)))
            .child(label)
    }

    fn render_layout_editor(
        &self,
        target: LayoutTarget,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.theme;
        let video = self.video_tracks()?;
        let layout = video.layout_of(target)?;
        let tracks = video.tracks.len();
        let offered = VideoLayoutKind::offered_for(video.pictures());
        let kind = layout.kind;
        let reason_kind = match target {
            LayoutTarget::Project => "project-layout-kind",
            LayoutTarget::Segment(_) => "video-layout-kind",
        };

        let mut column = div().flex().flex_col().gap(px(12.));
        if kind == VideoLayoutKind::Free {
            column = column.child(
                div()
                    .id("video-layout-free")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(theme.foreground))
                    .child(
                        svg()
                            .path(crate::editor_timeline::video_layout_icon(kind))
                            .size(px(14.))
                            .text_color(Hsla::from(theme.foreground)),
                    )
                    .child(t!("Free"))
                    .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                    .tooltip(move |_window, cx| {
                        ui::Tooltip::new(
                            &theme,
                            t!("Every picture stays where you put it. Pick a layout to place them again."),
                        )
                        .view(cx)
                    }),
            );
        }
        column = column.child(
            div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                VIDEO_LAYOUTS
                    .iter()
                    .filter(|(value, ..)| offered.contains(value))
                    .enumerate()
                    .map(|(choice, (value, label, description))| {
                        let value = *value;
                        let description = *description;
                        self.layout_choice_tile(
                            SharedString::from(format!("video-layout-{choice}")),
                            tr(label).into(),
                            Some(crate::editor_timeline::video_layout_icon(value)),
                            value == kind,
                            187.,
                        )
                        .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                        .tooltip(move |_window, cx| {
                            ui::Tooltip::new(&theme, tr(description)).view(cx)
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_video_layout(
                                    reason_kind,
                                    target,
                                    window,
                                    cx,
                                    move |layout| {
                                        let changed = layout.kind != value;
                                        layout.kind = value;
                                        changed
                                    },
                                );
                            },
                        ))
                    }),
            ),
        );

        if kind.pairs_main_with_one_track() && kind != VideoLayoutKind::MainOnly && tracks > 1 {
            let partner = layout.track.min(tracks - 1);
            column = column.child(
                ui::Field::stacked(&theme, t!("With")).child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.))
                        .children((0..tracks).map(|track| {
                            self.layout_choice_tile(
                                SharedString::from(format!("video-layout-with-{track}")),
                                video_track_name(track),
                                None,
                                track == partner,
                                90.,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.edit_video_layout(
                                        "video-layout-with",
                                        target,
                                        window,
                                        cx,
                                        move |layout| {
                                            let changed = layout.track != track;
                                            layout.track = track;
                                            changed
                                        },
                                    );
                                },
                            ))
                        })),
                ),
            );
        }

        if kind.has_divider() {
            column = column.child(self.slider_field(
                t!("Divider"),
                SliderKey::Panel(PanelSlider::VideoDivider(target), 0),
                "%",
                cx,
            ));
        }
        if kind == VideoLayoutKind::PictureInPicture {
            column = column
                .child(self.slider_field(
                    t!("Inset size"),
                    SliderKey::Panel(PanelSlider::VideoInset(target), 0),
                    "%",
                    cx,
                ))
                .child(ui::Field::stacked(&theme, t!("Corner")).child(
                    div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                        CORNERS.iter().enumerate().map(|(choice, (value, label))| {
                            let value = *value;
                            self.layout_choice_tile(
                                SharedString::from(format!("video-corner-{choice}")),
                                tr(label).into(),
                                None,
                                value == layout.corner,
                                90.,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.edit_video_layout(
                                        "video-layout-corner",
                                        target,
                                        window,
                                        cx,
                                        move |layout| {
                                            let changed = layout.corner != value;
                                            layout.corner = value;
                                            changed
                                        },
                                    );
                                },
                            ))
                        }),
                    ),
                ));
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(ui::Field::section(&theme, t!("Layout")).child(column))
                .children(
                    shown_pictures(&layout, tracks)
                        .into_iter()
                        .map(|picture| self.render_framing_group(picture, cx)),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_project_layout_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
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
                        ui::EditorButton::plain(&theme, "project-layout-done")
                            .left_icon("icons/check.svg")
                            .label(t!("Done"))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.set_video_header(None, cx);
                            })),
                    ),
            )
            .children(self.render_layout_editor(LayoutTarget::Project, cx))
            .into_any_element()
    }

    pub(crate) fn render_video_layout_panel(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        if self
            .video_tracks()
            .is_none_or(|video| index >= video.layouts.len())
        {
            return div().into_any_element();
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
                        ui::EditorButton::plain(&theme, "video-layout-done")
                            .left_icon("icons/check.svg")
                            .label(t!("Done"))
                            .on_click(
                                cx.listener(|this, _, _window, cx| this.set_selection(None, cx)),
                            ),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "video-layout-delete")
                            .danger(&theme)
                            .left_icon("icons/trash.svg")
                            .label(t!("Delete"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.delete_selected_segments(window, cx)
                            })),
                    ),
            )
            .children(self.render_layout_editor(LayoutTarget::Segment(index), cx))
            .child(
                ui::Field::section(&theme, t!("Transition")).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(self.slider_field(
                            t!("In"),
                            SliderKey::Panel(PanelSlider::VideoTransitionIn, index),
                            "secs",
                            cx,
                        ))
                        .child(self.slider_field(
                            t!("Out"),
                            SliderKey::Panel(PanelSlider::VideoTransitionOut, index),
                            "secs",
                            cx,
                        )),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_video_header_panel(
        &self,
        header: VideoHeader,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match header {
            VideoHeader::ProjectLayout => self.render_project_layout_panel(cx),
            VideoHeader::Track(track) => self.render_video_track_panel(track, cx),
        }
    }
}
