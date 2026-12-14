use std::path::PathBuf;

use gpui::{App, ExternalPaths};

use super::*;

const LEAVE: Duration = Duration::from_millis(220);
const ENTER: Duration = Duration::from_millis(240);
const PANEL_REVEAL: Duration = Duration::from_millis(260);
const COLUMN_WIDTH: f32 = 340.;
const SLATE_PADDING: f32 = 32.;
const TILE_SIZE: f32 = 32.;
const ROW_HEIGHT: f32 = 52.;
const ROWS: [Action; 4] = [Action::Compare, Action::Text, Action::Music, Action::Image];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum BlankStart {
    #[default]
    Off,
    Shown,
    Leaving(Instant),
}

#[derive(Default)]
pub(super) struct BlankPanel {
    hidden: bool,
    since: Option<Instant>,
    reveals: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Compare,
    Text,
    Music,
    Image,
}

impl Action {
    fn track(self) -> TrackKind {
        match self {
            Self::Compare => TrackKind::VideoTrack,
            Self::Text => TrackKind::Text,
            Self::Music => TrackKind::Audio,
            Self::Image => TrackKind::Image,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Compare => "blank-start-compare",
            Self::Text => "blank-start-text",
            Self::Music => "blank-start-music",
            Self::Image => "blank-start-image",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Compare => t!("Video track"),
            Self::Text => t!("Add text"),
            Self::Music => t!("Add music"),
            Self::Image => t!("Add an image"),
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Compare => t!("Play another clip over your recording"),
            Self::Text => t!("Titles and callouts"),
            Self::Music => t!("From the library or a file"),
            Self::Image => t!("Logos, screenshots, overlays"),
        }
    }
}

pub(crate) fn blank_canvas_untouched(
    config: &ProjectConfiguration,
    blank: bool,
    audio_only: bool,
    recording_clips: usize,
    edited: bool,
) -> bool {
    if !blank || audio_only || edited || recording_clips > 1 {
        return false;
    }
    let captions = config
        .captions
        .as_ref()
        .is_some_and(|captions| !captions.segments.is_empty());
    if captions || !config.annotations.is_empty() {
        return false;
    }
    config.timeline.as_ref().is_none_or(|timeline| {
        timeline
            .segments
            .iter()
            .all(|segment| segment.recording_clip == 0)
            && timeline.zoom_segments.is_empty()
            && timeline.scene_segments.is_empty()
            && timeline.mask_segments.is_empty()
            && timeline.text_segments.is_empty()
            && timeline.caption_segments.is_empty()
            && timeline.keyboard_segments.is_empty()
            && timeline.audio_segments.is_empty()
            && timeline.style_segments.is_empty()
            && timeline.image_segments.is_empty()
            && timeline.shape_segments.is_empty()
            && timeline.camera3d_segments.is_empty()
            && timeline.video.is_empty()
    })
}

fn next_phase(phase: BlankStart, untouched: bool, first: bool, now: Instant) -> BlankStart {
    match phase {
        BlankStart::Off if first && untouched => BlankStart::Shown,
        BlankStart::Shown if !untouched => BlankStart::Leaving(now),
        other => other,
    }
}

enum DroppedFiles {
    Recording(PathBuf),
    Media {
        images: Vec<PathBuf>,
        audio: Vec<PathBuf>,
    },
}

fn sort_dropped(paths: &[PathBuf]) -> Option<DroppedFiles> {
    let has_extension = |path: &PathBuf, list: &[&str]| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| list.iter().any(|item| extension.eq_ignore_ascii_case(item)))
    };
    if let Some(recording) = paths.iter().find(|path| {
        (path.is_dir() && frameever_utils::storage::is_project(path))
            || (path.is_file() && has_extension(path, &["mp4"]))
    }) {
        return Some(DroppedFiles::Recording(recording.clone()));
    }
    let images: Vec<PathBuf> = paths
        .iter()
        .filter(|path| {
            path.is_file() && has_extension(path, crate::import::OVERLAY_IMAGE_EXTENSIONS)
        })
        .cloned()
        .collect();
    let audio: Vec<PathBuf> = paths
        .iter()
        .filter(|path| {
            path.is_file() && has_extension(path, crate::import::AUDIO_IMPORT_EXTENSIONS)
        })
        .cloned()
        .collect();
    (!images.is_empty() || !audio.is_empty()).then_some(DroppedFiles::Media { images, audio })
}

impl EditorWindow {
    pub(super) fn blank_start_shown(&self) -> bool {
        self.blank_start == BlankStart::Shown
    }

    pub(super) fn blank_start_leaving(&self, cx: &App) -> Option<Instant> {
        match self.blank_start {
            BlankStart::Leaving(since) if !cx.reduce_motion() && since.elapsed() < LEAVE * 2 => {
                Some(since)
            }
            _ => None,
        }
    }

    pub(super) fn refresh_blank_start(&mut self, first: bool) {
        let untouched = self.summary().is_some_and(|summary| {
            blank_canvas_untouched(
                &self.project,
                summary.blank,
                self.is_audio_only(),
                summary.recording_clips,
                self.history.can_undo(),
            )
        });
        self.blank_start = next_phase(self.blank_start, untouched, first, Instant::now());
    }

    pub(super) fn render_blank_start_layer(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let live = match self.blank_start {
            BlankStart::Off => false,
            BlankStart::Shown => self.project_ready(),
            BlankStart::Leaving(_) => self.blank_start_leaving(cx).is_some(),
        };
        live.then(|| {
            div()
                .absolute()
                .inset_0()
                .child(self.render_blank_start(cx))
                .into_any_element()
        })
    }

    fn render_blank_start(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let leaving = match self.blank_start {
            BlankStart::Off => return div().into_any_element(),
            BlankStart::Shown => false,
            BlankStart::Leaving(_) => true,
        };
        let theme = self.theme;
        let editor = theme.editor;
        let height = self
            .player_panel_bounds
            .get()
            .map_or(600., |bounds| f32::from(bounds.size.height));
        let compact = height < 460.;

        let content =
            div()
                .flex()
                .flex_col()
                .w(px(COLUMN_WIDTH))
                .max_w_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .mb(px(if compact { 16. } else { 24. }))
                        .text_center()
                        .child(
                            div()
                                .text_size(px(if compact { 16. } else { 20. }))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(editor.text_1))
                                .child(t!("Start your video")),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(Hsla::from(editor.text_2))
                                .child(t!("Pick something to add, or drop files here.")),
                        ),
                )
                .child(self.render_blank_start_primary(cx))
                .child(
                    div()
                        .mt(px(16.))
                        .flex()
                        .flex_col()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(Hsla::from(editor.line_strong))
                        .overflow_hidden()
                        .children(ROWS.into_iter().enumerate().map(|(index, action)| {
                            self.render_blank_start_row(action, index > 0, cx)
                        })),
                )
                .children(self.sidebar.image_import_error.clone().map(|error| {
                    div()
                        .mt(px(12.))
                        .text_center()
                        .text_size(px(12.))
                        .text_color(Hsla::from(editor.text_2))
                        .child(error)
                }));

        let surface = div()
            .id("blank-start-slate")
            .debug_selector(|| "editor-blank-start".into())
            .occlude()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(SLATE_PADDING))
            .bg(self.panel_bg())
            .border_1()
            .border_color(Hsla::from(editor.line))
            .child(content);
        if leaving {
            return div()
                .size_full()
                .child(surface)
                .with_animation(
                    "blank-start-leave",
                    Animation::new(LEAVE),
                    |slate, progress| {
                        if progress >= 1. {
                            div()
                        } else {
                            slate.opacity((1. - progress).powi(2))
                        }
                    },
                )
                .into_any_element();
        }
        let slate = surface
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style
                    .border_color(Hsla::from(editor.accent))
                    .bg(Hsla::from(crate::theme::mix(
                        editor.card,
                        editor.accent,
                        0.06,
                    )))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.import_dropped(paths.paths(), window, cx);
            }));
        if cx.reduce_motion() {
            return slate.into_any_element();
        }
        slate
            .with_animation(
                "blank-start-enter",
                Animation::new(ENTER),
                |slate, progress| slate.opacity(1. - (1. - progress).powi(3)),
            )
            .into_any_element()
    }

    pub(super) fn render_sidebar_slot(
        &mut self,
        sidebar_width: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let panel_flow = self.audio_picker.is_some();
        let hidden = self.blank_start_shown() && self.project_ready() && !panel_flow;
        if self.blank_panel.hidden && !hidden && !cx.reduce_motion() {
            self.blank_panel.reveals += 1;
            self.blank_panel.since = Some(Instant::now());
        }
        self.blank_panel.hidden = hidden;
        if hidden {
            return None;
        }
        let sidebar = div()
            .relative()
            .flex_none()
            .h_full()
            .child(
                self.sidebar_view
                    .clone()
                    .cached(StyleRefinement::default().w(px(sidebar_width)).h_full()),
            )
            .child(self.render_sidebar_grip(cx));
        if self
            .blank_panel
            .since
            .is_none_or(|since| since.elapsed() >= PANEL_REVEAL * 2)
        {
            self.blank_panel.since = None;
            return Some(sidebar.into_any_element());
        }
        Some(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .h_full()
                .overflow_hidden()
                .child(sidebar)
                .with_animation(
                    ("blank-start-panel", self.blank_panel.reveals),
                    Animation::new(PANEL_REVEAL),
                    move |slot, progress| {
                        let eased = 1. - (1. - progress).powi(3);
                        slot.w(px(sidebar_width * eased)).opacity(eased)
                    },
                )
                .into_any_element(),
        )
    }

    fn render_blank_start_primary(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let importing = self.clips.importing_label();
        let button = crate::editor_chrome::primary_button(
            &self.theme,
            "blank-start-clips",
            Some("icons/plus.svg"),
            importing
                .clone()
                .unwrap_or_else(|| t!("Add clips").to_owned()),
            importing.is_none(),
        )
        .w_full()
        .h(px(40.))
        .text_size(px(14.));
        let this = cx.entity().downgrade();
        ui::Menu::trigger(button, move |bounds, window, cx| {
            this.update(cx, |this, cx| {
                if this.clips.is_importing() {
                    return;
                }
                this.open_toolbar_menu(ToolbarMenu::AddClips, *bounds, window, cx);
            })
            .ok();
        })
        .into_any_element()
    }

    fn render_blank_start_row(
        &self,
        action: Action,
        divided: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let editor = theme.editor;
        let kind = action.track();
        let color = kind.color();
        div()
            .id(action.id())
            .tab_index(0)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .cursor_pointer()
            .when(divided, |row| {
                row.border_t_1().border_color(Hsla::from(editor.line))
            })
            .hover(move |style| style.bg(Hsla::from(editor.ctl)))
            .active(move |style| style.bg(Hsla::from(editor.ctl_hover)))
            .text_size(px(13.))
            .text_color(Hsla::from(editor.text_1))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_track = None;
                this.add_track_kind(kind, window, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .size(px(TILE_SIZE))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(timeline::tile_bg(&theme, color))
                    .child(
                        svg()
                            .path(kind.icon())
                            .size(px(16.))
                            .flex_none()
                            .text_color(timeline::tile_fg(&theme, color)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().child(action.label()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(Hsla::from(editor.text_2))
                            .child(action.detail()),
                    ),
            )
            .into_any_element()
    }
}

impl EditorWindow {
    fn import_dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if !self.blank_start_shown() || !self.project_ready() {
            return;
        }
        match sort_dropped(paths) {
            Some(DroppedFiles::Recording(path)) => self.import_recording_path(path, window, cx),
            Some(DroppedFiles::Media { images, audio }) => {
                let project_path = self.project_path.clone();
                cx.spawn_in(window, async move |this, cx| {
                    for source in images {
                        let project_path = project_path.clone();
                        let imported = cx
                            .background_executor()
                            .spawn(async move {
                                crate::import::import_editor_image(&project_path, &source)
                            })
                            .await;
                        let landed = this.update_in(cx, |this, window, cx| match imported {
                            Ok(imported) => this.commit_image_import(0, 0.0, imported, window, cx),
                            Err(error) => {
                                this.sidebar.image_import_error = Some(error);
                                cx.notify();
                            }
                        });
                        if landed.is_err() {
                            return;
                        }
                    }
                    for source in audio {
                        let project_path = project_path.clone();
                        let imported = cx
                            .background_executor()
                            .spawn(async move { import_audio_file(&project_path, &source) })
                            .await;
                        let landed = this.update_in(cx, |this, window, cx| match imported {
                            Ok(imported) => {
                                let lane = this.next_audio_lane();
                                this.commit_audio_import(lane, imported, window, cx);
                            }
                            Err(error) => {
                                tracing::error!("importing dropped audio failed: {error}");
                                this.show_notice(
                                    t!("Couldn't add that sound file. Try another file."),
                                    window,
                                    cx,
                                );
                            }
                        });
                        if landed.is_err() {
                            return;
                        }
                    }
                })
                .detach();
            }
            None => self.show_notice(
                t!("Drop a video, image or sound file to add it"),
                window,
                cx,
            ),
        }
    }

    fn next_audio_lane(&self) -> u32 {
        let segments = self
            .project
            .timeline
            .as_ref()
            .map(|timeline| timeline.audio_segments.as_slice())
            .unwrap_or(&[]);
        self.tracks.audio.max(edits::used_lane_count(segments))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> ProjectConfiguration {
        frameever_export::audio_project::blank_project_config()
    }

    fn text_segment() -> frameever_project::TextSegment {
        crate::editor_edits::default_text_segment(1.0, 3.0, 0)
    }

    #[test]
    fn a_fresh_blank_project_opens_on_the_slate() {
        assert!(blank_canvas_untouched(&blank(), true, false, 1, false));
    }

    #[test]
    fn restyling_or_reshaping_the_canvas_adds_nothing() {
        let mut config = blank();
        config.background.padding = 12.;
        let timeline = config.timeline.as_mut().unwrap();
        timeline.segments[0].end = 42.;
        let mut second = timeline.segments[0].clone();
        second.start = 42.;
        second.end = 60.;
        timeline.segments.push(second);
        assert!(blank_canvas_untouched(&config, true, false, 1, false));
    }

    #[test]
    fn any_added_content_ends_the_slate() {
        let cases: Vec<(&str, Box<dyn Fn(&mut ProjectConfiguration)>)> = vec![
            (
                "text",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    timeline.text_segments.push(text_segment());
                }),
            ),
            (
                "image",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    timeline
                        .image_segments
                        .push(frameever_project::ImageSegment {
                            end: 2.0,
                            path: "assets/a.png".into(),
                            ..Default::default()
                        });
                }),
            ),
            (
                "audio",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    timeline.audio_segments.push(edits::default_audio_segment(
                        0.0,
                        2.0,
                        0,
                        "assets/a.mp3".into(),
                        "a".into(),
                        Some(2.0),
                    ));
                }),
            ),
            (
                "zoom",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    timeline.zoom_segments.push(
                        serde_json::from_value(serde_json::json!({
                            "start": 0.0, "end": 1.0, "amount": 1.5, "mode": "auto"
                        }))
                        .unwrap(),
                    );
                }),
            ),
            (
                "video track",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    timeline.video.add_track();
                }),
            ),
            (
                "imported clip",
                Box::new(|config| {
                    let timeline = config.timeline.as_mut().unwrap();
                    let mut clip = timeline.segments[0].clone();
                    clip.recording_clip = 1;
                    timeline.segments.push(clip);
                }),
            ),
        ];
        for (name, add) in cases {
            let mut config = blank();
            add(&mut config);
            assert!(
                !blank_canvas_untouched(&config, true, false, 1, false),
                "{name}"
            );
        }
        assert!(!blank_canvas_untouched(&blank(), true, false, 2, false));
    }

    #[test]
    fn any_edit_in_the_window_ends_the_slate() {
        assert!(!blank_canvas_untouched(&blank(), true, false, 1, true));
    }

    #[test]
    fn recordings_and_audio_only_projects_never_show_it() {
        let config = blank();
        assert!(!blank_canvas_untouched(&config, false, false, 1, false));
        assert!(!blank_canvas_untouched(&config, false, true, 1, false));
        assert!(!blank_canvas_untouched(&config, true, true, 1, false));
    }

    fn blank_editor(
        cx: &mut gpui::TestAppContext,
    ) -> (
        Entity<EditorWindow>,
        &mut gpui::VisualTestContext,
        tempfile::TempDir,
    ) {
        let root = tempfile::tempdir().unwrap();
        let meta =
            frameever_export::audio_project::create_blank_project(root.path(), "blank", "Blank")
                .unwrap();
        let summary = super::super::preflight(&meta.project_path).unwrap();
        let path = meta.project_path.clone();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_summary(summary, window, cx);
            editor.ready_without_engine = true;
            editor.set_project(blank(), window, cx);
        });
        (editor, cx, root)
    }

    #[gpui::test]
    fn a_blank_project_opens_with_its_canvas_and_the_slate(cx: &mut gpui::TestAppContext) {
        let (editor, cx, _root) = blank_editor(cx);
        editor.read_with(cx, |editor, _| {
            let summary = editor.summary().unwrap();
            assert!(summary.blank);
            assert_eq!(summary.recording_clips, 1);
            assert!((summary.duration - 15.0).abs() < 0.01);
            assert!(editor.blank_start_shown());
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("editor-blank-start").is_some());
    }

    #[gpui::test]
    fn the_slate_blocks_play_and_split_until_something_is_added(cx: &mut gpui::TestAppContext) {
        let (editor, cx, _root) = blank_editor(cx);
        editor.update_in(cx, |editor, window, cx| {
            editor.toggle_play(window, cx);
            editor.toggle_split_mode(cx);
            assert!(!editor.playing);
            assert!(!editor.split_mode);
            editor
                .project
                .timeline
                .as_mut()
                .unwrap()
                .text_segments
                .push(edits::default_text_segment(1.0, 3.0, 0));
            editor.history.record(&editor.project);
            editor.rebuild_timeline(cx);
            assert!(!editor.blank_start_shown());
            editor.toggle_split_mode(cx);
            assert!(editor.split_mode);
        });
    }

    #[test]
    fn once_gone_it_never_comes_back() {
        let now = Instant::now();
        let shown = next_phase(BlankStart::Off, true, true, now);
        assert_eq!(shown, BlankStart::Shown);
        assert_eq!(next_phase(shown, true, false, now), BlankStart::Shown);
        let leaving = next_phase(shown, false, false, now);
        assert_eq!(leaving, BlankStart::Leaving(now));
        assert_eq!(next_phase(leaving, true, false, now), leaving);
        assert_eq!(next_phase(leaving, true, true, now), leaving);
        assert_eq!(
            next_phase(BlankStart::Off, true, false, now),
            BlankStart::Off
        );
        assert_eq!(
            next_phase(BlankStart::Off, false, true, now),
            BlankStart::Off
        );
    }
}
