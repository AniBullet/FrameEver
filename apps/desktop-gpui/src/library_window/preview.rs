use std::{
    cell::Cell,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Pixels, RenderImage, SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Task,
    Window, div, img, prelude::FluentBuilder, px, svg,
};

use super::{DETAIL_WIDTH, LibraryWindow, focus_ring, t, ui, view};
use crate::library::{
    MediaKind,
    player::{self, Direction, Event, PlayError, Player, Start},
    view::Entry,
};

const STAGE_WIDTH: f32 = DETAIL_WIDTH - 25.;
const STAGE_LOWEST: f32 = STAGE_WIDTH * 9. / 16.;
const BUTTON_SIZE: f32 = 24.;
const SKIP_SECONDS: f64 = 5.;
const ICON_SIZE: f32 = 14.;
const FILLED_ICON_SIZE: f32 = 12.;
const VOLUME_WIDTH: f32 = 72.;
const VOLUME_KEY_STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Looping(bool);

impl Default for Looping {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Volume(f32);

impl Default for Volume {
    fn default() -> Self {
        Self(1.)
    }
}

impl Volume {
    fn new(level: f32) -> Self {
        Self(level.clamp(0., 1.))
    }

    fn level(self) -> f32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grab {
    Seek { resume: bool },
    Volume,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct StepGate {
    in_flight: bool,
}

impl StepGate {
    fn admit(&mut self, held: bool) -> bool {
        if held && self.in_flight {
            return false;
        }
        self.in_flight = true;
        true
    }

    fn settle(&mut self) {
        self.in_flight = false;
    }
}

fn settles_step(event: &Event) -> bool {
    matches!(event, Event::Frame | Event::Stepped | Event::Failed(_))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeekKey {
    PlayPause,
    Step(Direction),
    Swallow,
}

fn overlay_seek_key(key: &str, held: bool) -> Option<SeekKey> {
    match key {
        "space" if held => Some(SeekKey::Swallow),
        "space" => Some(SeekKey::PlayPause),
        "left" => Some(SeekKey::Step(Direction::Back)),
        "right" => Some(SeekKey::Step(Direction::Forward)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Drawn {
    seen: u64,
    count: u64,
    at: Option<Instant>,
    longest_gap: Duration,
}

#[derive(Default)]
pub(super) struct PreviewState {
    player: Option<Player>,
    pump: Option<Task<()>>,
    pub(super) playing: bool,
    muted: bool,
    looping: Looping,
    volume: Volume,
    position: f64,
    duration: Option<f64>,
    frame: Option<Arc<RenderImage>>,
    frame_interval: Option<f64>,
    pub(super) frame_source: Option<(u32, u32)>,
    pub(super) retired: Vec<Arc<RenderImage>>,
    failed: Option<PlayError>,
    track: ui::SliderTrack,
    volume_track: ui::SliderTrack,
    grab: Option<Grab>,
    steps: StepGate,
    bounds: (u32, u32),
    presented: u64,
    drawn: Cell<Drawn>,
}

pub(super) fn bounds_at(scale: f32) -> (u32, u32) {
    (
        (STAGE_WIDTH * scale).round() as u32,
        (STAGE_WIDTH * scale).round() as u32,
    )
}

fn stage_height(picture: Option<(u32, u32)>) -> f32 {
    picture.map_or(STAGE_LOWEST, |(width, height)| {
        (STAGE_WIDTH * height as f32 / width.max(1) as f32).clamp(STAGE_LOWEST, STAGE_WIDTH)
    })
}

fn seek_fraction(position: f64, duration: f64) -> f32 {
    if duration > 0. {
        (position / duration).clamp(0., 1.) as f32
    } else {
        0.
    }
}

fn skip_target(position: f64, duration: f64, forward: bool) -> f64 {
    let moved = if forward {
        position + SKIP_SECONDS
    } else {
        position - SKIP_SECONDS
    };
    moved.clamp(0., duration)
}

fn time_label(position: f64, duration: f64) -> String {
    format!(
        "{} / {}",
        view::format_clock(position.min(duration)),
        view::format_clock(duration)
    )
}

fn frame_label(position: f64, duration: f64, interval: Option<f64>) -> String {
    let Some(interval) = interval.filter(|interval| *interval > 0.) else {
        return time_label(position, duration);
    };
    let total = ((duration / interval).round() as u64).max(1);
    let frame = ((position / interval).round() as u64 + 1).clamp(1, total);
    format!(
        "{} · {frame} / {total}",
        view::format_clock(position.clamp(0., duration))
    )
}

fn failure_hint(error: PlayError) -> &'static str {
    match error {
        PlayError::Missing => t!("The file may have been moved or deleted. Check its folder."),
        PlayError::Unreadable => t!("The file may be damaged. Try opening it in another player."),
    }
}

impl PreviewState {
    pub(super) fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    fn holds_position(&self) -> bool {
        matches!(self.grab, Some(Grab::Seek { .. }))
    }

    pub(super) fn position(&self) -> f64 {
        self.position
    }

    pub(super) fn frame_interval(&self) -> Option<f64> {
        self.frame_interval
    }

    pub(super) fn note_drawn(&self, now: Instant) {
        let mut drawn = self.drawn.get();
        if drawn.seen == self.presented {
            return;
        }
        drawn.seen = self.presented;
        drawn.count += 1;
        if let Some(at) = drawn.at {
            drawn.longest_gap = drawn.longest_gap.max(now.saturating_duration_since(at));
        }
        drawn.at = Some(now);
        self.drawn.set(drawn);
    }

    pub(super) fn stop(&mut self) {
        if let Some(player) = self.player.take() {
            let stats = player.stats();
            tracing::debug!(
                shown = stats.shown,
                skipped = stats.skipped,
                presented = self.presented,
                "the library preview stopped"
            );
        }
        self.pump = None;
        self.presented = 0;
        self.drawn.take();
        self.playing = false;
        self.position = 0.;
        self.duration = None;
        self.failed = None;
        self.grab = None;
        self.steps.settle();
        self.retired.extend(self.frame.take());
        self.frame_source = None;
        self.frame_interval = None;
    }

    pub(super) fn pause(&mut self) {
        if self.playing {
            self.playing = false;
            if let Some(player) = &self.player {
                player.pause();
            }
        }
    }

    pub(super) fn drop_retired(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            if let Err(error) = window.drop_image(image) {
                tracing::debug!("Could not drop a preview frame: {error}");
            }
        }
    }

    pub(super) fn sync_bounds(&mut self, bounds: (u32, u32)) {
        if self.bounds != bounds {
            self.bounds = bounds;
            if let Some(player) = &self.player {
                player.set_bounds(bounds);
            }
        }
    }
}

impl LibraryWindow {
    fn open_library_preview(
        &mut self,
        entry: &Entry,
        position: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !plays_in_place(entry) {
            return false;
        }
        let preview = &mut self.library.detail.preview;
        preview.failed = None;
        let load = {
            let entry = entry.clone();
            move || player::segments_of(&entry)
        };
        let start = Start {
            position,
            muted: preview.muted,
            volume: preview.volume.level(),
            looping: preview.looping.0,
            bounds: preview.bounds,
        };
        let Some((player, events)) = Player::open(&entry.path, load, start, None) else {
            preview.failed = Some(PlayError::Unreadable);
            cx.notify();
            return false;
        };
        preview.player = Some(player);
        preview.pump = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv_async().await {
                let open = this.update_in(cx, |this, window, cx| {
                    this.on_library_preview_event(event, window, cx);
                });
                if open.is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                let preview = &mut this.library.detail.preview;
                if preview.player.is_some() {
                    preview.stop();
                    cx.notify();
                }
            })
            .ok();
        }));
        true
    }

    fn on_library_preview_event(
        &mut self,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = &mut self.library.detail.preview;
        if settles_step(&event) {
            preview.steps.settle();
        }
        match event {
            Event::Opened { duration } => preview.duration = Some(duration),
            Event::Frame => {
                let Some(frame) = preview.player.as_ref().and_then(Player::take_frame) else {
                    return;
                };
                preview.frame_source = Some(frame.source);
                preview.frame_interval =
                    Some(frame.frame_interval).filter(|interval| *interval > 0.);
                if let Some(previous) = preview.frame.replace(frame.image)
                    && let Err(error) = window.drop_image(previous)
                {
                    tracing::debug!("Could not drop a preview frame: {error}");
                }
                preview.presented += 1;
                if !preview.holds_position() {
                    preview.position = frame.position;
                }
            }
            Event::Tick { position } => {
                if !preview.holds_position() {
                    preview.position = position;
                }
            }
            Event::Stepped => return,
            Event::Ended => {
                preview.playing = false;
                if let Some(duration) = preview.duration {
                    preview.position = duration;
                }
            }
            Event::Failed(error) => {
                preview.player = None;
                preview.playing = false;
                preview.failed = Some(error);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_library_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.library.single_entry().cloned() else {
            return;
        };
        let preview = &mut self.library.detail.preview;
        if preview.playing {
            preview.pause();
            cx.notify();
            return;
        }
        if preview.player.is_none() {
            let position = preview.position;
            if !self.open_library_preview(&entry, position, window, cx) {
                return;
            }
        }
        let preview = &mut self.library.detail.preview;
        preview.playing = true;
        if let Some(player) = &preview.player {
            player.play();
        }
        cx.notify();
    }

    pub(super) fn pause_library_preview(&mut self, cx: &mut Context<Self>) {
        self.library.detail.preview.pause();
        cx.notify();
    }

    pub(super) fn seek_library_preview(
        &mut self,
        position: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.library.single_entry().cloned() else {
            return;
        };
        self.library.detail.preview.position = position;
        if self.library.detail.preview.player.is_none() {
            self.open_library_preview(&entry, position, window, cx);
        } else if let Some(player) = &self.library.detail.preview.player {
            player.seek(position);
        }
        cx.notify();
    }

    pub(super) fn step_library_preview(
        &mut self,
        direction: Direction,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.library.single_entry().cloned() else {
            return;
        };
        let preview = &mut self.library.detail.preview;
        if !preview.steps.admit(held) {
            return;
        }
        preview.pause();
        if preview.player.is_none() {
            let position = preview.position;
            if !self.open_library_preview(&entry, position, window, cx) {
                self.library.detail.preview.steps.settle();
                return;
            }
        }
        if let Some(player) = &self.library.detail.preview.player {
            player.step(direction);
        }
        cx.notify();
    }

    fn set_library_volume(&mut self, level: f32, cx: &mut Context<Self>) {
        let preview = &mut self.library.detail.preview;
        preview.volume = Volume::new(level);
        if let Some(player) = &preview.player {
            player.set_volume(preview.volume.level());
        }
        cx.notify();
    }

    fn drag_library_volume(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(fraction) = self
            .library
            .detail
            .preview
            .volume_track
            .get()
            .and_then(|track| ui::fraction_from_x(x, track))
        else {
            return;
        };
        self.set_library_volume(fraction, cx);
    }

    fn on_library_volume_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let level = self.library.detail.preview.volume.level();
        let Some(next) =
            ui::keyboard_slider_value(&event.keystroke.key, level, 0., 1., VOLUME_KEY_STEP)
        else {
            return;
        };
        cx.stop_propagation();
        self.set_library_volume(next, cx);
    }

    pub(super) fn skip_library_preview(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.library.single_entry() else {
            return;
        };
        let duration = self.library_preview_length(entry);
        let target = skip_target(self.library.detail.preview.position, duration, forward);
        self.seek_library_preview(target, window, cx);
    }

    pub(super) fn toggle_library_mute(&mut self, cx: &mut Context<Self>) {
        let preview = &mut self.library.detail.preview;
        preview.muted = !preview.muted;
        if let Some(player) = &preview.player {
            player.set_muted(preview.muted);
        }
        cx.notify();
    }

    pub(super) fn toggle_library_loop(&mut self, cx: &mut Context<Self>) {
        let preview = &mut self.library.detail.preview;
        preview.looping = Looping(!preview.looping.0);
        if let Some(player) = &preview.player {
            player.set_looping(preview.looping.0);
        }
        cx.notify();
    }

    pub(super) fn library_preview_length(&self, entry: &Entry) -> f64 {
        self.library
            .detail
            .preview
            .duration
            .or(entry.duration)
            .unwrap_or(0.)
    }

    fn drag_library_preview(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.library.single_entry() else {
            return;
        };
        let duration = self.library_preview_length(entry);
        let preview = &self.library.detail.preview;
        let Some(fraction) = preview
            .track
            .get()
            .and_then(|track| ui::fraction_from_x(x, track))
        else {
            return;
        };
        self.seek_library_preview(f64::from(fraction) * duration, window, cx);
    }

    fn finish_library_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let grab = self.library.detail.preview.grab.take();
        if grab == Some(Grab::Seek { resume: true }) {
            self.toggle_library_preview(window, cx);
        }
        if self.library_overlay_open() {
            window.focus(&self.library.overlay_focus, cx);
        }
        cx.notify();
    }

    fn on_library_seek_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library_overlay_open() {
            match overlay_seek_key(&event.keystroke.key, event.is_held) {
                Some(SeekKey::PlayPause) => self.toggle_library_preview(window, cx),
                Some(SeekKey::Step(direction)) => {
                    self.step_library_preview(direction, event.is_held, window, cx)
                }
                Some(SeekKey::Swallow) => {}
                None => return self.seek_library_by_key(event, window, cx),
            }
            cx.stop_propagation();
            return;
        }
        self.seek_library_by_key(event, window, cx);
    }

    fn seek_library_by_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.library.single_entry() else {
            return;
        };
        let duration = self.library_preview_length(entry);
        let position = self.library.detail.preview.position;
        let target = match event.keystroke.key.as_str() {
            "left" => skip_target(position, duration, false),
            "right" => skip_target(position, duration, true),
            "home" => 0.,
            "end" => duration,
            _ => return,
        };
        cx.stop_propagation();
        self.seek_library_preview(target, window, cx);
    }

    pub fn auto_library_play(&mut self, spec: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts = spec.splitn(3, ':');
        let seconds = parts.next().and_then(|s| s.parse().ok()).unwrap_or(5.);
        let name = parts.next().unwrap_or_default().to_string();
        let stage = parts.next().unwrap_or_default().to_string();
        cx.spawn_in(window, async move |this, cx| {
            let tick = std::time::Duration::from_millis(100);
            loop {
                cx.background_executor().timer(tick).await;
                let started = this.update_in(cx, |this, window, cx| {
                    let path = this
                        .library
                        .entries
                        .as_ref()?
                        .iter()
                        .find(|entry| {
                            entry.kind != MediaKind::Screenshot && entry.name.contains(&name)
                        })?
                        .path
                        .clone();
                    this.change_selection(cx, |selection, _| selection.click(&path));
                    if stage == "scrub" {
                        cx.spawn_in(window, async move |this, cx| {
                            super::scrub::sweep_library_tile(this, path, seconds, cx).await;
                        })
                        .detach();
                        return Some((Instant::now(), window.bounds()));
                    }
                    this.library.detail.preview.muted = true;
                    let before = window.bounds();
                    if stage.is_empty() {
                        this.toggle_library_preview(window, cx);
                    } else {
                        this.open_library_overlay(&path, window, cx);
                    }
                    if stage == "full" {
                        this.toggle_library_full_screen(window, cx);
                    }
                    Some((Instant::now(), before))
                });
                let Ok(started) = started else { return };
                let Some((started, before)) = started else {
                    continue;
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_secs_f64(seconds))
                    .await;
                this.update(cx, |this, cx| {
                    let preview = &this.library.detail.preview;
                    if let Some(player) = &preview.player {
                        let stats = player.stats();
                        let drawn = preview.drawn.get();
                        tracing::info!(
                            seconds = started.elapsed().as_secs_f64(),
                            shown = stats.shown,
                            skipped = stats.skipped,
                            presented = preview.presented,
                            drawn = drawn.count,
                            longest_gap_ms = drawn.longest_gap.as_secs_f64() * 1000.,
                            bounds = ?preview.bounds,
                            position = preview.position,
                            "library preview playback"
                        );
                    }
                    this.pause_library_preview(cx);
                })
                .ok();
                if stage == "full" {
                    this.update_in(cx, |this, window, cx| {
                        this.close_library_overlay(window, cx);
                    })
                    .ok();
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    this.update_in(cx, |_, window, _| {
                        tracing::info!(
                            restored = window.bounds() == before,
                            full_screen = window.is_fullscreen(),
                            "library whole screen left"
                        );
                    })
                    .ok();
                }
                return;
            }
        })
        .detach();
    }

    pub(super) fn preview_button(
        &self,
        id: &'static str,
        icon: &'static str,
        icon_size: f32,
        label: &'static str,
        keys: &'static [&'static str],
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        focus_ring(
            div()
                .id(id)
                .tab_index(0)
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(BUTTON_SIZE))
                .rounded(px(4.))
                .hover(move |style| style.bg(theme.accent))
                .tooltip(move |_, cx| {
                    ui::Tooltip::new(&theme, label)
                        .keys(keys.iter().copied())
                        .view(cx)
                })
                .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                .child(
                    svg()
                        .path(icon)
                        .size(px(icon_size))
                        .text_color(theme.foreground),
                ),
            theme,
        )
    }

    pub(super) fn preview_image(
        &self,
        entry: &Entry,
        still: Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        still
            .or_else(|| self.library.detail.preview.frame.clone())
            .or_else(|| {
                entry
                    .thumbnail
                    .as_ref()
                    .and_then(|source| self.library.thumbnails.images.get(source))
                    .map(|held| held.image.clone())
            })
    }

    pub(super) fn preview_picture(
        &self,
        entry: &Entry,
        still: Option<Arc<RenderImage>>,
        placed: Option<super::overlay::Placed>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let preview = &self.library.detail.preview;
        let painted = still.is_some();
        let image = self.preview_image(entry, still);
        if let Some(error) = preview.failed {
            div()
                .flex()
                .flex_col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .px(px(16.))
                .text_center()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("Couldn't play this video")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(failure_hint(error)),
                )
                .child(
                    self.detail_button("library-preview-retry", t!("Try again"), false, false)
                        .flex_none()
                        .mt(px(6.))
                        .px(px(12.))
                        .occlude()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_library_preview(window, cx);
                        })),
                )
                .into_any_element()
        } else if preview.frame.is_none() && !painted {
            self.render_tile_cover(entry, image, 24.)
        } else if let Some((image, placed)) = image.clone().zip(placed) {
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(
                    img(image)
                        .absolute()
                        .left(px(placed.origin.0))
                        .top(px(placed.origin.1))
                        .w(px(placed.size.0))
                        .h(px(placed.size.1)),
                )
                .into_any_element()
        } else if let Some(image) = image {
            img(image)
                .size_full()
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element()
        } else {
            self.render_tile_cover(entry, None, 24.)
        }
    }

    fn render_preview_stage(
        &self,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let preview = &self.library.detail.preview;
        let unedited = entry.kind == MediaKind::Studio && !entry.exported();
        let opens = preview.failed.is_none();
        let path = entry.path.clone();
        let picture = self
            .preview_image(entry, None)
            .filter(|_| opens)
            .map(|image| image.size(0))
            .map(|pixels| (u32::from(pixels.width), u32::from(pixels.height)));
        div()
            .id("library-preview-stage")
            .relative()
            .w_full()
            .h(px(stage_height(picture)))
            .flex_shrink_0()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(theme.muted)
            .when(opens, |this| {
                this.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_library_overlay(&path, window, cx);
                    }))
            })
            .child(self.preview_picture(entry, None, None, cx))
            .when(opens, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .rounded(px(4.))
                        .bg(theme.badge)
                        .child(
                            svg()
                                .path("icons/maximize-2.svg")
                                .size(px(14.))
                                .text_color(theme.fixed_white),
                        ),
                )
            })
            .when(unedited && preview.failed.is_none(), |this| {
                this.child(
                    super::tile_corner(&theme)
                        .top(px(4.))
                        .left(px(4.))
                        .child(t!("Unedited")),
                )
            })
    }

    pub(super) fn preview_play_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, label) = if self.library.detail.preview.playing {
            ("icons/pause.svg", t!("Pause"))
        } else {
            ("icons/play.svg", t!("Play"))
        };
        let keys: &'static [&'static str] = if self.library_overlay_open() {
            &["K"]
        } else {
            &[]
        };
        self.preview_button("library-preview-play", icon, FILLED_ICON_SIZE, label, keys)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_library_preview(window, cx);
            }))
    }

    pub(super) fn preview_mute_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, label) = if self.library.detail.preview.muted {
            ("icons/volume-x.svg", t!("Unmute"))
        } else {
            ("icons/volume-2.svg", t!("Mute"))
        };
        let keys: &'static [&'static str] = if self.library_overlay_open() {
            &["M"]
        } else {
            &[]
        };
        self.preview_button("library-preview-mute", icon, ICON_SIZE, label, keys)
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_library_mute(cx);
            }))
    }

    pub(super) fn preview_loop_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let on = self.library.detail.preview.looping.0;
        self.preview_button(
            "library-preview-loop",
            "icons/repeat.svg",
            ICON_SIZE,
            t!("Loop"),
            &["R"],
        )
        .when(on, |this| this.bg(theme.accent))
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_library_loop(cx);
        }))
    }

    pub(super) fn preview_time(&self, duration: f64) -> impl IntoElement {
        let position = self.library.detail.preview.position;
        div()
            .flex_shrink_0()
            .child(SharedString::from(time_label(position, duration)))
    }

    pub(super) fn preview_seek(&self, duration: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let preview = &self.library.detail.preview;
        let slider = ui::Slider::new(
            "library-preview-slider",
            seek_fraction(preview.position, duration),
            preview.track.clone(),
        )
        .flex()
        .track(px(4.), theme.component.slider_bar.into())
        .fill(theme.foreground.into())
        .thumb(px(14.), theme.foreground.into(), None)
        .on_drag_start(
            cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                let preview = &mut this.library.detail.preview;
                preview.grab = Some(Grab::Seek {
                    resume: preview.playing,
                });
                preview.pause();
                this.drag_library_preview(event.position.x, window, cx);
            }),
        );
        focus_ring(
            div()
                .id("library-preview-seek")
                .tab_index(0)
                .flex()
                .flex_1()
                .min_w_0()
                .rounded(px(4.))
                .on_key_down(cx.listener(Self::on_library_seek_key))
                .child(slider),
            theme,
        )
    }

    pub(super) fn preview_frame_time(&self, duration: f64) -> impl IntoElement {
        let preview = &self.library.detail.preview;
        div().flex_shrink_0().child(SharedString::from(frame_label(
            preview.position,
            duration,
            preview.frame_interval,
        )))
    }

    pub(super) fn preview_volume(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let preview = &self.library.detail.preview;
        let slider = ui::Slider::new(
            "library-preview-volume-slider",
            preview.volume.level(),
            preview.volume_track.clone(),
        )
        .row_width(px(VOLUME_WIDTH))
        .track(px(4.), theme.component.slider_bar.into())
        .fill(theme.foreground.into())
        .thumb(px(12.), theme.foreground.into(), None)
        .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
            this.library.detail.preview.grab = Some(Grab::Volume);
            this.drag_library_volume(event.position.x, cx);
        }));
        focus_ring(
            div()
                .id("library-preview-volume")
                .tab_index(0)
                .flex()
                .flex_shrink_0()
                .rounded(px(4.))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    this.on_library_volume_key(event, cx);
                }))
                .child(slider),
            theme,
        )
    }

    fn render_preview_bar(&self, entry: &Entry, cx: &mut Context<Self>) -> gpui::Div {
        let duration = self.library_preview_length(entry);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(self.theme.muted_foreground)
            .child(self.preview_play_button(cx))
            .child(self.preview_seek(duration, cx))
            .child(self.preview_time(duration))
            .child(self.preview_mute_button(cx))
    }

    pub(super) fn render_library_preview(
        &self,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let stage = self.render_preview_stage(entry, cx);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .child(stage)
            .when(plays_in_place(entry), |this| {
                this.child(self.render_preview_bar(entry, cx))
            })
    }

    pub(super) fn library_preview_dragging(&self) -> bool {
        self.library.detail.preview.dragging()
    }

    pub(super) fn render_library_preview_layer(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        ui::Slider::drag_layer(
            "library-preview-drag",
            cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                match this.library.detail.preview.grab {
                    Some(Grab::Volume) => this.drag_library_volume(event.position.x, cx),
                    _ => this.drag_library_preview(event.position.x, window, cx),
                }
            }),
            cx.listener(|this, _: &gpui::MouseUpEvent, window, cx| {
                this.finish_library_drag(window, cx);
            }),
        )
    }
}

fn plays_in_place(entry: &Entry) -> bool {
    match entry.kind {
        MediaKind::Screenshot => false,
        MediaKind::Export => !entry.audio_only,
        MediaKind::Studio | MediaKind::Instant => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: MediaKind, audio_only: bool) -> Entry {
        Entry {
            path: std::path::PathBuf::from("Demo"),
            kind,
            name: "Demo".to_string(),
            size: 0,
            duration: Some(3.),
            created_millis: 0.,
            exports: Vec::new(),
            compression: crate::library::view::Compression::None,
            compressible: false,
            clip_count: 1,
            thumbnail: None,
            thumbnail_version: None,
            screenshot: None,
            opens_editor: false,
            audio_only,
            id: None,
            rebuilt: None,
            app_icon: None,
        }
    }

    #[test]
    fn an_audio_export_has_no_preview_player_because_it_opens_in_the_system_app() {
        assert!(plays_in_place(&entry(MediaKind::Export, false)));
        assert!(plays_in_place(&entry(MediaKind::Instant, false)));
        assert!(plays_in_place(&entry(MediaKind::Studio, true)));
        assert!(!plays_in_place(&entry(MediaKind::Screenshot, false)));
        assert!(!plays_in_place(&entry(MediaKind::Export, true)));
    }

    #[test]
    fn the_stage_decodes_at_the_pixels_it_covers() {
        assert_eq!(bounds_at(1.), (315, 315));
        assert_eq!(bounds_at(2.), (630, 630));
    }

    #[test]
    fn the_stage_follows_the_picture_between_wide_and_square() {
        assert_eq!(stage_height(None), STAGE_LOWEST);
        assert_eq!(stage_height(Some((1920, 1080))), STAGE_LOWEST);
        assert_eq!(stage_height(Some((3440, 1440))), STAGE_LOWEST);
        assert_eq!(stage_height(Some((1600, 1200))), STAGE_WIDTH * 0.75);
        assert_eq!(stage_height(Some((1080, 1920))), STAGE_WIDTH);
    }

    #[test]
    fn the_fraction_stays_on_the_track() {
        assert_eq!(seek_fraction(5., 10.), 0.5);
        assert_eq!(seek_fraction(20., 10.), 1.);
        assert_eq!(seek_fraction(5., 0.), 0.);
    }

    #[test]
    fn skipping_stops_at_either_end() {
        assert_eq!(skip_target(2., 60., false), 0.);
        assert_eq!(skip_target(2., 60., true), 7.);
        assert_eq!(skip_target(58., 60., true), 60.);
    }

    #[test]
    fn the_time_never_runs_past_the_length() {
        assert_eq!(time_label(61.2, 60.), "1:00 / 1:00");
    }

    #[test]
    fn the_frame_label_counts_from_one_and_ends_on_the_last_frame() {
        let interval = 1. / 30.;
        let duration = 240. * interval;
        assert_eq!(frame_label(0., duration, Some(interval)), "0:00 · 1 / 240");
        assert_eq!(
            frame_label(86. * interval, duration, Some(interval)),
            "0:02 · 87 / 240"
        );
        assert_eq!(
            frame_label(239. * interval, duration, Some(interval)),
            "0:07 · 240 / 240"
        );
        assert_eq!(
            frame_label(duration, duration, Some(interval)),
            "0:08 · 240 / 240"
        );
    }

    #[test]
    fn the_frame_label_rounds_timestamps_to_the_nearest_frame() {
        let interval = 1. / 30.;
        let duration = 240. * interval;
        assert_eq!(
            frame_label(86. * interval - 1e-6, duration, Some(interval)),
            "0:02 · 87 / 240"
        );
        assert_eq!(
            frame_label(86. * interval + 1e-6, duration, Some(interval)),
            "0:02 · 87 / 240"
        );
        assert_eq!(
            frame_label(-0.01, duration, Some(interval)),
            "0:00 · 1 / 240"
        );
    }

    #[test]
    fn without_a_frame_interval_the_label_shows_the_time_only() {
        assert_eq!(frame_label(3.2, 8., None), time_label(3.2, 8.));
    }

    #[test]
    fn the_volume_starts_full_and_stays_between_silent_and_full() {
        assert_eq!(Volume::default().level(), 1.);
        assert_eq!(Volume::new(0.4).level(), 0.4);
        assert_eq!(Volume::new(1.5).level(), 1.);
        assert_eq!(Volume::new(-0.2).level(), 0.);
    }

    #[test]
    fn the_preview_starts_looping_and_keeps_the_choice_across_stop() {
        let mut preview = PreviewState::default();
        assert!(preview.looping.0);
        preview.looping = Looping(false);
        preview.stop();
        assert!(!preview.looping.0);
    }

    #[test]
    fn a_held_key_steps_again_only_once_the_last_step_finished() {
        let mut gate = StepGate::default();
        assert!(gate.admit(false));
        assert!(!gate.admit(true));
        assert!(!gate.admit(true));
        gate.settle();
        assert!(gate.admit(true));
        assert!(!gate.admit(true));
    }

    #[test]
    fn every_separate_press_steps_even_while_a_step_is_in_flight() {
        let mut gate = StepGate::default();
        assert!(gate.admit(false));
        assert!(gate.admit(false));
        assert!(!gate.admit(true));
    }

    #[test]
    fn turning_back_after_holding_forward_steps_at_once() {
        let mut gate = StepGate::default();
        assert!(gate.admit(false));
        assert!(!gate.admit(true));
        assert!(gate.admit(false));
    }

    #[test]
    fn a_step_at_the_end_of_the_clip_lets_the_held_key_go_on() {
        let mut gate = StepGate::default();
        assert!(gate.admit(false));
        assert!(settles_step(&Event::Stepped));
        gate.settle();
        assert!(gate.admit(true));
    }

    #[test]
    fn a_shown_frame_or_a_stopped_player_ends_the_wait_and_a_tick_does_not() {
        assert!(settles_step(&Event::Frame));
        assert!(settles_step(&Event::Stepped));
        assert!(settles_step(&Event::Failed(PlayError::Unreadable)));
        assert!(!settles_step(&Event::Tick { position: 1. }));
        assert!(!settles_step(&Event::Opened { duration: 1. }));
    }

    #[test]
    fn a_stopped_preview_waits_for_no_step() {
        let mut preview = PreviewState::default();
        assert!(preview.steps.admit(false));
        preview.stop();
        assert!(preview.steps.admit(true));
    }

    #[test]
    fn a_held_space_on_the_seek_bar_plays_or_pauses_once() {
        assert_eq!(overlay_seek_key("space", false), Some(SeekKey::PlayPause));
        assert_eq!(overlay_seek_key("space", true), Some(SeekKey::Swallow));
        assert_eq!(
            overlay_seek_key("left", true),
            Some(SeekKey::Step(Direction::Back))
        );
        assert_eq!(
            overlay_seek_key("right", false),
            Some(SeekKey::Step(Direction::Forward))
        );
        assert_eq!(overlay_seek_key("home", false), None);
    }

    #[test]
    fn the_volume_outlives_the_player_and_silence_is_not_mute() {
        let mut preview = PreviewState {
            volume: Volume::new(0.),
            ..PreviewState::default()
        };
        preview.stop();
        assert_eq!(preview.volume.level(), 0.);
        assert!(!preview.muted);
    }
}
