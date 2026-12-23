//! `ClipsSidebar` (`routes/editor/ClipsSidebar.tsx`) -- the layout mode that
//! replaces the config sidebar while the header's Clips button is active:
//! list, rename, reorder and delete the timeline's clip segments, plus the
//! import and record-a-new-clip entry points.
//!
//! * **Thumbnails** are decoded in-process off the main thread and cached in
//!   memory keyed by `(recording segment, start ms)` -- `get_clip_thumbnail`
//!   (`src-tauri/src/clip_thumbnails.rs`) writes a JPEG cache under the
//!   bundle instead, because a webview needs a URL. Same decode, same key.
//! * **"Existing recording"** ports `add_existing_recording_to_editor`
//!   (`src-tauri/src/import.rs`) whole: the source bundle's segments are
//!   copied into this bundle, the metas and the timeline extended, and the
//!   editor reloaded -- `window.location.reload()`'s native spelling is
//!   [`crate::app_windows::reload_editor`].

use std::{
    cell::RefCell,
    collections::HashMap,
    io::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use frameever_project::{
    AudioMeta, ClipConfiguration, ClipTransition, CursorEvents, CursorMeta, Cursors,
    MultipleSegment, MultipleSegments, ProjectConfiguration, RecordingMeta, RecordingMetaInner,
    StudioRecordingMeta, StudioRecordingStatus, TimelineConfiguration, TimelineSegment, VideoMeta,
    XY,
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, CursorStyle, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, RenderImage, SharedString, StatefulInteractiveElement as _,
    Styled, StyledImage as _, UniformListScrollHandle, Window, WindowHandle, div, img,
    prelude::FluentBuilder, px, svg, uniform_list,
};

use crate::{
    app_windows, editor_edits as edits,
    editor_timeline::clip_timeline_offsets,
    editor_window::EditorWindow,
    i18n::t,
    session::{Phase, RecordingSession},
    theme::Theme,
    ui,
};

// ---------------------------------------------------------------------------
// Naming (`ClipsSidebar.tsx:558-609`)
// ---------------------------------------------------------------------------

/// `formatClipDuration` (`ClipsSidebar.tsx:79-85`).
pub(crate) fn format_clip_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.round() as i64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// `clipLabel` (`:563`).
pub(crate) fn clip_label(clip_index: usize) -> String {
    t!("Clip {number}", number = clip_index + 1)
}

/// `segmentClipIndex` (`:565-567`). The `?? Math.min(index, ...)` fallback is
/// for a null `recordingSegment`, which the Rust config cannot hold --
/// `#[serde(default)]` already resolves a missing value to 0.
fn segment_clip_index(segment: &TimelineSegment) -> usize {
    segment.recording_clip as usize
}

/// `segmentSplitNumber` (`:569-580`): this segment's 1-based position among
/// the timeline segments cut from the same recording clip.
fn segment_split_number(segments: &[TimelineSegment], index: usize) -> usize {
    let clip = segment_clip_index(&segments[index]);
    segments[..=index]
        .iter()
        .filter(|segment| segment_clip_index(segment) == clip)
        .count()
}

/// `segmentLabel` (`:582-587`): `"Clip N"` for the first piece of a recording
/// clip, `"Split N"` for the later ones.
pub(crate) fn segment_label(segments: &[TimelineSegment], index: usize) -> String {
    let split_number = segment_split_number(segments, index);
    if split_number == 1 {
        clip_label(segment_clip_index(&segments[index]))
    } else {
        t!("Split {number}", number = split_number - 1)
    }
}

/// `displayName` (`:589-592`): the custom name when one is set, the derived
/// label otherwise.
pub(crate) fn display_name(segments: &[TimelineSegment], index: usize) -> String {
    let name = segments[index]
        .name
        .as_deref()
        .map(str::trim)
        .unwrap_or_default();
    if name.is_empty() {
        segment_label(segments, index)
    } else {
        name.to_string()
    }
}

/// `displayNameAt` (`:593-596`) -- the drag ghost's caption.
fn display_name_at(segments: &[TimelineSegment], index: usize) -> String {
    if index < segments.len() {
        display_name(segments, index)
    } else {
        clip_label(index)
    }
}

/// `segmentDescription` (`:598-609`): `m:ss`, prefixed with the parent clip's
/// label for a split.
pub(crate) fn segment_description(segments: &[TimelineSegment], index: usize) -> String {
    let formatted = format_clip_duration(segments[index].duration());
    if segment_split_number(segments, index) > 1 {
        format!(
            "{} · {}",
            clip_label(segment_clip_index(&segments[index])),
            formatted
        )
    } else {
        formatted
    }
}

// ---------------------------------------------------------------------------
// Reorder (`ClipsSidebar.tsx:639-713`, `ED/clip-transitions.ts:277-306`)
// ---------------------------------------------------------------------------

/// `transitionsAfterClipMove` (`ED/clip-transitions.ts:277-306`): a transition
/// survives the move only if the two clips it joined are still adjacent in the
/// new order, in which case it follows them to their new boundary.
pub(crate) fn transitions_after_clip_move(
    segment_count: usize,
    transitions: &[ClipTransition],
    from: usize,
    to: usize,
) -> (Vec<ClipTransition>, Vec<ClipTransition>) {
    let mut order: Vec<usize> = (0..segment_count).collect();
    let moved = order.remove(from);
    order.insert(to, moved);

    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for transition in transitions {
        let original = transition.segment_index as usize;
        let next_index = (original > 0)
            .then(|| {
                order.iter().enumerate().position(|(index, segment)| {
                    index > 0 && order[index - 1] == original - 1 && *segment == original
                })
            })
            .flatten();
        match next_index {
            Some(next) => kept.push(ClipTransition {
                segment_index: next as u32,
                ..*transition
            }),
            None => dropped.push(*transition),
        }
    }

    kept.sort_by_key(|transition| transition.segment_index);
    (kept, dropped)
}

pub(crate) fn set_clip_transition(
    timeline: &mut TimelineConfiguration,
    segment_index: usize,
    transition: Option<(frameever_project::ClipTransitionType, f64)>,
) -> bool {
    if segment_index == 0 || segment_index >= timeline.segments.len() {
        return false;
    }
    let old = timeline.effective_transition(segment_index);
    let next = match transition {
        Some((kind, duration)) => {
            let maximum = timeline.segments[segment_index - 1]
                .duration()
                .min(timeline.segments[segment_index].duration())
                / 2.;
            if !duration.is_finite()
                || !maximum.is_finite()
                || maximum < frameever_project::MIN_CLIP_TRANSITION_DURATION
            {
                return false;
            }
            Some(ClipTransition {
                segment_index: segment_index as u32,
                kind,
                duration: duration.clamp(frameever_project::MIN_CLIP_TRANSITION_DURATION, maximum),
            })
        }
        None => None,
    };
    if old.map(|value| (value.kind, value.duration))
        == next.map(|value| (value.kind, value.duration))
    {
        return false;
    }
    let old_duration = old.map_or(0., |value| value.duration);
    let incoming = clip_timeline_offsets(timeline)[segment_index];
    let holds = timeline.hold_windows();
    let boundary = edits::effective_to_output(&holds, incoming + old_duration);
    let incoming = edits::effective_to_output(&holds, incoming);
    let shift = old_duration - next.map_or(0., |value| value.duration);
    timeline
        .transitions
        .retain(|value| value.segment_index as usize != segment_index);
    if let Some(next) = next {
        timeline.transitions.push(next);
        timeline
            .transitions
            .sort_by_key(|value| value.segment_index);
    }
    if shift.abs() <= f64::EPSILON {
        return true;
    }
    edits::ripple_transition_change(timeline, incoming, boundary, shift);
    true
}
/// Removes the transition on `segment_index`'s leading boundary and ripples
/// every other track past it by the overlap the transition gave back, so
/// nothing downstream shifts under the user (`setClipTransition(index, null)`,
/// `ED/context.ts`). Returns false when there was no effective transition.
pub(crate) fn drop_clip_transition(
    timeline: &mut TimelineConfiguration,
    segment_index: usize,
) -> bool {
    if timeline.effective_transition(segment_index).is_none() {
        timeline
            .transitions
            .retain(|candidate| candidate.segment_index as usize != segment_index);
        return false;
    }
    set_clip_transition(timeline, segment_index, None)
}

pub(crate) fn max_transition_duration(
    timeline: &TimelineConfiguration,
    segment_index: usize,
) -> f64 {
    let (Some(previous), Some(current)) = (
        segment_index
            .checked_sub(1)
            .and_then(|previous| timeline.segments.get(previous)),
        timeline.segments.get(segment_index),
    ) else {
        return 0.;
    };
    previous.duration().min(current.duration()) / 2.
}

pub(crate) fn can_add_transition(timeline: &TimelineConfiguration, segment_index: usize) -> bool {
    segment_index > 0
        && max_transition_duration(timeline, segment_index)
            >= frameever_project::MIN_CLIP_TRANSITION_DURATION
}

pub(crate) fn dragged_transition_duration(initial: f64, grow_by: f64, maximum: f64) -> Option<f64> {
    let minimum = frameever_project::MIN_CLIP_TRANSITION_DURATION;
    if !maximum.is_finite() || maximum < minimum {
        return None;
    }
    let requested = initial + grow_by;
    if !requested.is_finite() || requested < minimum / 2. {
        return None;
    }
    Some(requested.clamp(minimum, maximum))
}

pub(crate) fn apply_dragged_transition(
    base: &TimelineConfiguration,
    segment_index: usize,
    kind: frameever_project::ClipTransitionType,
    duration: Option<f64>,
) -> TimelineConfiguration {
    let mut timeline = base.clone();
    match duration {
        Some(duration) => {
            set_clip_transition(&mut timeline, segment_index, Some((kind, duration)));
        }
        None => {
            drop_clip_transition(&mut timeline, segment_index);
        }
    }
    timeline
}

/// `moveClip` (`ClipsSidebar.tsx:639-690`): reorder `timeline.segments`,
/// remapping the transitions that survive and -- for each one that does not --
/// rippling every other track across the boundary the removed overlap used to
/// occupy, so nothing downstream shifts under the user.
pub(crate) fn move_clip(
    timeline: &mut TimelineConfiguration,
    from: usize,
    insertion_index: usize,
) -> bool {
    let count = timeline.segments.len();
    if from >= count || insertion_index > count {
        return false;
    }
    let mut to = insertion_index;
    if from < insertion_index {
        to -= 1;
    }
    if from == to {
        return false;
    }

    let mut proposed = timeline.segments.clone();
    let moved = proposed.remove(from);
    proposed.insert(to, moved);

    let (kept, mut dropped) = transitions_after_clip_move(count, &timeline.transitions, from, to);
    dropped.sort_by_key(|transition| std::cmp::Reverse(transition.segment_index));

    for transition in &dropped {
        drop_clip_transition(timeline, transition.segment_index as usize);
    }

    timeline.segments = proposed;
    timeline.transitions = kept;
    true
}

/// `computeDropIndex` (`ClipsSidebar.tsx:692-703`): the insertion point is
/// after every card whose vertical midpoint the pointer has passed.
fn compute_drop_index(pointer_y: Pixels, cards: &[ClipCardBounds]) -> usize {
    let mut insertion = cards.first().map_or(0, |card| card.index);
    for card in cards {
        if pointer_y > card.bounds.origin.y + card.bounds.size.height / 2. {
            insertion = card.index + 1;
        }
    }
    insertion
}

/// `startClipDrag`'s activation threshold (`:729`).
const DRAG_THRESHOLD_PX: f32 = 5.;
const CLIP_CARD_GAP: f32 = 8.;

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// A thumbnail cache key: `(recordingSegment, start ms)` --
/// `clipThumbnailKey` (`ClipsSidebar.tsx:95-99`) minus the project path,
/// which is constant per window.
type ThumbKey = (u32, i64);

enum ClipThumb {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}

struct ClipCardBounds {
    index: usize,
    bounds: Bounds<Pixels>,
}

/// `MAX_THUMBNAIL_LOADS` (`:93`).
const MAX_THUMBNAIL_LOADS: usize = 2;

/// A live card drag: armed on mouse-down, activated past the 5px threshold.
pub(crate) struct ClipDrag {
    index: usize,
    start: Point<Pixels>,
    position: Point<Pixels>,
    active: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum ImportDestination {
    #[default]
    Main,
    VideoTrack {
        track: usize,
        start: f64,
    },
}

/// Everything the clips layout mode owns. Lives on [`EditorWindow`] so the
/// mode is hidden, not destroyed, while closed -- the Tauri sidebar stays
/// mounted with `class="hidden"` (`Editor.tsx:739-746`).
pub(crate) struct ClipsState {
    /// `isClipsMode()` (`Editor.tsx:347-350`).
    pub(crate) open: bool,
    /// The import menu's anchor, while it is up. A native `Menu.popup()` in
    /// the Tauri app (`:541-556`); here the `ui::Menu` shape -- full-window
    /// backdrop, panel at the click position.
    pub(crate) import_menu: Option<Point<Pixels>>,
    pub(crate) import_destination: ImportDestination,
    pub(crate) import_menu_removes_track: bool,
    /// `importing`.
    importing: bool,
    import_progress: Option<f64>,
    import_cancelled: Option<Arc<AtomicBool>>,
    import_reload_subscription: Option<gpui::Subscription>,
    prepared_mp4_import: Option<PreparedMp4Import>,
    /// `editingIndex`.
    editing: Option<usize>,
    /// The inline rename field, created on first use (it needs a window).
    rename_input: Option<Entity<ui::TextInputState>>,
    drag: Option<ClipDrag>,
    /// `dropIndex`.
    drop_index: Option<usize>,
    /// Visible card bounds retain timeline indices for scrolled drop targets.
    card_bounds: Rc<RefCell<Vec<ClipCardBounds>>>,
    scroll: UniformListScrollHandle,
    thumbs: HashMap<ThumbKey, ClipThumb>,
    thumbs_inflight: usize,
}

impl ClipsState {
    pub(crate) fn has_open_menu(&self) -> bool {
        self.import_menu.is_some()
    }
}

impl Default for ClipsState {
    fn default() -> Self {
        Self {
            open: false,
            import_menu: None,
            import_destination: ImportDestination::Main,
            import_menu_removes_track: false,
            importing: false,
            import_progress: None,
            import_cancelled: None,
            import_reload_subscription: None,
            prepared_mp4_import: None,
            editing: None,
            rename_input: None,
            drag: None,
            drop_index: None,
            card_bounds: Rc::new(RefCell::new(Vec::new())),
            scroll: UniformListScrollHandle::new(),
            thumbs: HashMap::new(),
            thumbs_inflight: 0,
        }
    }
}

impl ClipsState {
    pub(crate) fn is_importing(&self) -> bool {
        self.importing
    }

    pub(crate) fn importing_label(&self) -> Option<String> {
        self.importing.then(|| match self.import_progress {
            Some(progress) => t!(
                "Importing… {percent}%",
                percent = (progress.clamp(0., 1.) * 100.).floor() as u32
            ),
            None => t!("Importing…").to_owned(),
        })
    }

    /// The clip whose name is being edited, and the input holding the draft.
    pub(crate) fn rename_in_progress(&self) -> Option<(usize, Entity<ui::TextInputState>)> {
        Some((self.editing?, self.rename_input.clone()?))
    }
}

impl Drop for ClipsState {
    fn drop(&mut self) {
        if let Some(cancelled) = &self.import_cancelled {
            cancelled.store(true, Ordering::Release);
        }
    }
}

/// `bg-gray-2 dark:bg-gray-3` -- the card and the drag ghost (`:877, 1228`).
fn card_bg(theme: &Theme) -> Hsla {
    if theme.is_dark() {
        theme.secondary
    } else {
        theme.card
    }
    .into()
}

impl EditorWindow {
    fn clip_segments(&self) -> &[TimelineSegment] {
        self.project
            .timeline
            .as_ref()
            .map(|timeline| timeline.segments.as_slice())
            .unwrap_or_default()
    }

    // -- The header pill and the mode toggle ---------------------------------

    /// The Clips toggle (`Header.tsx:173-187`): `Button variant={open ?
    /// "white" : "gray"}` at `flex gap-1.5 justify-center h-[40px]`, clearing
    /// the timeline selection on every press.
    pub(crate) fn close_clips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clips.editing.is_some() {
            self.commit_clip_rename(window, cx);
        }
        self.clips.open = false;
        self.clips.import_menu = None;
        self.clips.drag = None;
        self.clips.drop_index = None;
        let session = RecordingSession::global(cx);
        if session.read(cx).phase == Phase::Idle
            && session.read(cx).editor_recording_target().as_ref() == Some(&self.project_path)
        {
            let main = cx.global::<app_windows::AppWindows>().main;
            main.update(cx, |view, _, _| view.cancel_deep_link_start())
                .ok();
            let editor_path = self.project_path.clone();
            cx.defer(move |cx| {
                if RecordingSession::global(cx)
                    .read(cx)
                    .editor_recording_target()
                    .as_ref()
                    == Some(&editor_path)
                {
                    app_windows::abort_editor_recording_flow(cx);
                }
            });
        }
        cx.notify();
    }

    /// Escape while a clips overlay is up, checked from the window's own
    /// key handler alongside the other overlay guards.
    pub(crate) fn clips_overlay_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.clips.import_menu.is_some() {
            self.clips.import_menu = None;
            cx.notify();
            return true;
        }
        false
    }

    // -- Rename (`ClipsSidebar.tsx:611-629`) ----------------------------------

    fn ensure_clip_rename_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clips.rename_input.is_some() {
            return;
        }
        let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                this.on_clip_rename_event(event, window, cx);
            },
        );
        self.push_text_subscription(subscription);
        self.clips.rename_input = Some(input);
    }

    /// `startRename(index, segment.name ?? "")` (`:613-616`), plus the
    /// focus-and-select the source does through `requestAnimationFrame`. A
    /// rename already live on another card commits first -- in the DOM the
    /// old input blurs before the new one mounts.
    pub(crate) fn start_clip_rename(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clips.editing.is_some_and(|editing| editing != index) {
            self.commit_clip_rename(window, cx);
        }
        self.ensure_clip_rename_input(window, cx);
        let segments = self.clip_segments();
        if index >= segments.len() {
            return;
        }
        let current = segments[index].name.clone().unwrap_or_default();
        let placeholder = segment_label(segments, index);
        if let Some(input) = self.clips.rename_input.clone() {
            input.update(cx, |input, cx| {
                input.set_placeholder(placeholder);
                input.set_text(current, cx);
                input.focus_and_select_all(window, cx);
            });
        }
        self.clips.editing = Some(index);
        cx.notify();
    }

    /// `commitRename` (`:617-628`): the trimmed draft, or `null` when empty.
    fn commit_clip_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.clips.editing.take() else {
            return;
        };
        let Some(input) = self.clips.rename_input.clone() else {
            return;
        };
        let value = input.read(cx).text().to_string();
        self.edit_project("clip-rename", window, cx, move |project| {
            project
                .timeline
                .as_mut()
                .is_some_and(|timeline| edits::set_clip_name(timeline, index, &value))
        });
        cx.notify();
    }

    fn on_clip_rename_event(
        &mut self,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ui::TextInputEvent::Confirmed => {
                self.commit_clip_rename(window, cx);
                self.focus_root(window, cx);
            }
            ui::TextInputEvent::Cancelled => {
                self.clips.editing = None;
                self.focus_root(window, cx);
                cx.notify();
            }
            ui::TextInputEvent::Blurred => self.commit_clip_rename(window, cx),
            ui::TextInputEvent::Changed => {}
        }
    }

    // -- Delete (`ClipsSidebar.tsx:759-762`) ----------------------------------

    /// `deleteClip`: `projectActions.deleteClipSegment(index)`, whose maths
    /// already lives in [`edits::delete_clip_segments`] -- one undo entry,
    /// selection cleared, last clip protected.
    pub(crate) fn delete_clip(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clip_segments().len() < 2 {
            return;
        }
        self.commit_clip_rename(window, cx);
        self.edit_project("clip-delete", window, cx, move |project| {
            project
                .timeline
                .as_mut()
                .is_some_and(|timeline| edits::delete_clip_segments(timeline, &[index]))
        });
        self.set_selection(None, cx);
    }

    // -- Drag reorder (`ClipsSidebar.tsx:631-757`) -----------------------------

    fn clip_card_mouse_down(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.clips.editing == Some(index) {
            return;
        }
        // A press outside the rename input is the DOM's blur: commit.
        if self.clips.editing.is_some() {
            self.commit_clip_rename(window, cx);
        }
        self.clips.drag = Some(ClipDrag {
            index,
            start: event.position,
            position: event.position,
            active: false,
        });
        cx.notify();
    }

    fn clips_drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let card_bounds = self.clips.card_bounds.clone();
        let Some(drag) = self.clips.drag.as_mut() else {
            return;
        };
        if !drag.active {
            let dx = f32::from(event.position.x - drag.start.x);
            let dy = f32::from(event.position.y - drag.start.y);
            if dx.hypot(dy) < DRAG_THRESHOLD_PX {
                return;
            }
            drag.active = true;
        }
        drag.position = event.position;
        self.clips.drop_index = Some(compute_drop_index(event.position.y, &card_bounds.borrow()));
        cx.notify();
    }

    /// `commitDrop` (`:705-713`).
    fn clips_drag_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drag = self.clips.drag.take();
        let insertion = self.clips.drop_index.take();
        cx.notify();
        let Some(drag) = drag else { return };
        let (Some(insertion), true) = (insertion, drag.active) else {
            return;
        };

        // `moveClip`'s own no-op gate (`:639-642`), checked here so a no-op
        // drop neither records history nor clears the selection.
        let from = drag.index;
        let mut to = insertion;
        if from < insertion {
            to -= 1;
        }
        if from == to || from >= self.clip_segments().len() {
            return;
        }

        self.edit_project("clip-reorder", window, cx, move |project| {
            project
                .timeline
                .as_mut()
                .is_some_and(|timeline| move_clip(timeline, from, insertion))
        });
        self.set_selection(None, cx);
    }

    // -- Thumbnails ------------------------------------------------------------

    fn request_clip_thumbnail(&mut self, key: ThumbKey, start: f64, cx: &mut Context<Self>) {
        if self.clips.thumbs_inflight >= MAX_THUMBNAIL_LOADS || self.clips.thumbs.contains_key(&key)
        {
            return;
        }
        self.clips.thumbs.insert(key, ClipThumb::Loading);
        self.clips.thumbs_inflight += 1;
        let project_path = self.project_path.clone();
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { decode_clip_thumbnail(&project_path, key.0, start) })
                .await;
            this.update(cx, |this, cx| {
                this.clips.thumbs_inflight = this.clips.thumbs_inflight.saturating_sub(1);
                let entry = match decoded {
                    Ok(image) => ClipThumb::Ready(image),
                    Err(error) => {
                        tracing::warn!(
                            segment = key.0,
                            start_ms = key.1,
                            "clip thumbnail decode failed: {error}"
                        );
                        ClipThumb::Failed
                    }
                };
                this.clips.thumbs.insert(key, entry);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // -- The sidebar ------------------------------------------------------------

    /// The whole clips column, drawn in the config sidebar's slot while the
    /// mode is open. Same `ml-2 w-104` wrapper the config sidebar carries, and
    /// the same card.
    pub(crate) fn render_clips_body(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let recorded_clip_count = self
            .summary()
            .map(|summary| summary.recording_clips)
            .unwrap_or_default();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(12.))
            .p(px(12.))
            .min_h_0()
            // The action row (`:808-826`).
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .gap(px(8.))
                    .child(
                        div().flex_1().child(
                            ui::Button::plain(
                                &theme,
                                "clips-record",
                                ui::ButtonVariant::Blue,
                                ui::ButtonSize::Md,
                            )
                            .icon("icons/video.svg")
                            .label(t!("Record a new clip"))
                            .height(px(40.))
                            .gap(px(8.))
                            .font_weight(FontWeight::MEDIUM)
                            .full_width()
                            .disabled(self.clips.importing)
                            .on_click(cx.listener(
                                |this, _, _window, cx| {
                                    if !this.begin_editor_recording(cx) {
                                        return;
                                    }
                                    let project_path = this.project_path.clone();
                                    cx.defer(move |cx| {
                                        app_windows::open_editor_recording_main(project_path, cx);
                                    });
                                },
                            )),
                        ),
                    )
                    .child(
                        ui::Button::plain(
                            &theme,
                            "clips-import",
                            ui::ButtonVariant::Gray,
                            ui::ButtonSize::Md,
                        )
                        .icon("icons/circle-plus.svg")
                        .label(
                            self.clips
                                .importing_label()
                                .unwrap_or_else(|| t!("Import").to_owned()),
                        )
                        .height(px(40.))
                        .gap(px(8.))
                        .font_weight(FontWeight::MEDIUM)
                        .disabled(self.clips.importing)
                        .on_open(cx.listener(
                            |this, bounds: &Bounds<Pixels>, _window, cx| {
                                if this.clips.importing {
                                    return;
                                }
                                this.clips.import_destination = ImportDestination::Main;
                                this.clips.import_menu_removes_track = false;
                                this.clips.import_menu =
                                    Some(bounds.bottom_left() + gpui::point(px(0.), px(4.)));
                                cx.notify();
                            },
                        )),
                    ),
            )
            // The section label and the recording-clip count (`:828-835`).
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.foreground))
                            .child(t!("Clips")),
                    )
                    .children((recorded_clip_count > 0).then(|| {
                        div()
                            .rounded(px(6.))
                            .bg(Hsla::from(theme.secondary))
                            .px(px(6.))
                            .py(px(2.))
                            .text_size(px(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.muted_foreground))
                            .child(recorded_clip_count.to_string())
                    })),
            )
            // The scroll region (`:837`): `overflow-y-auto flex-1 -mx-1 px-1`.
            .child(
                div()
                    .id("clips-scroll")
                    .flex_1()
                    .min_h_0()
                    .mx(px(-4.))
                    .px(px(4.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(self.clip_segments().is_empty(), |this| {
                        this.overflow_y_scroll()
                    })
                    .child(if self.clip_segments().is_empty() {
                        self.render_clips_empty().into_any_element()
                    } else {
                        self.render_clip_list(cx)
                    }),
            )
    }

    /// The empty state (`:841-849`).
    fn render_clips_empty(&self) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .justify_center()
            .items_center()
            .px(px(16.))
            .py(px(48.))
            .text_center()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .items_center()
                    .size(px(40.))
                    .rounded_full()
                    .bg(Hsla::from(theme.secondary))
                    .child(
                        svg()
                            .path("icons/clapperboard.svg")
                            .size(px(20.))
                            .text_color(Hsla::from(theme.muted_foreground)),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(theme.foreground))
                    .child(t!("No clips yet")),
            )
            .child(
                div()
                    .max_w(px(200.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.muted_foreground))
                    .child(t!("Record or import a clip and it will show up here.")),
            )
    }

    /// The card list (`:852-964`).
    fn render_clip_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let count = self.clip_segments().len();
        self.clips.card_bounds.borrow_mut().clear();

        // Offscreen virtual rows lose their key handlers. Keep the rename input
        // mounted until editing ends so Enter and Escape still reach it.
        if self.clips.editing.is_some() {
            let scroll = self.clips.scroll.0.borrow().base_handle.clone();
            return div()
                .id("clips-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(CLIP_CARD_GAP))
                        .children((0..count).map(|index| self.render_clip_card(index, cx))),
                )
                .into_any_element();
        }

        uniform_list(
            "clips-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        div()
                            .pb(px(CLIP_CARD_GAP))
                            .child(this.render_clip_card(index, cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.clips.scroll)
        .flex_1()
        .min_h_0()
        // Clip the last row's gap so the scroll range matches the original list.
        .mb(px(-CLIP_CARD_GAP))
        .into_any_element()
    }

    fn render_clip_card(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let segments = self.clip_segments();
        let segment = &segments[index];
        let count = segments.len();
        let title = display_name(segments, index);
        let subtitle = segment_description(segments, index);
        let editing = self.clips.editing == Some(index);
        let dragging = self.clips.drag.as_ref().is_some_and(|drag| drag.active);
        let is_dragged = dragging
            && self
                .clips
                .drag
                .as_ref()
                .is_some_and(|drag| drag.index == index);
        let show_top_bar = dragging && self.clips.drop_index == Some(index);
        let show_bottom_bar =
            dragging && index == count - 1 && self.clips.drop_index == Some(count);

        let thumb_key: ThumbKey = (
            segment.recording_clip,
            (segment.start * 1000.0).round() as i64,
        );
        let thumb = match self.clips.thumbs.get(&thumb_key) {
            Some(ClipThumb::Ready(image)) => Some(image.clone()),
            _ => None,
        };
        let group: SharedString = SharedString::from(format!("clip-card-{index}"));
        let probe = {
            let cell = self.clips.card_bounds.clone();
            let editor = cx.weak_entity();
            let start = segment.start;
            gpui::canvas(
                move |bounds, window, cx| {
                    cell.borrow_mut().push(ClipCardBounds { index, bounds });
                    if bounds.intersects(&window.content_mask().bounds) {
                        editor
                            .update(cx, |editor, cx| {
                                editor.request_clip_thumbnail(thumb_key, start, cx);
                            })
                            .ok();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };

        div()
            .relative()
            // The drop indicators (`:867-872`).
            .children(show_top_bar.then(|| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(-4.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(Hsla::from(theme.foreground))
            }))
            .children(show_bottom_bar.then(|| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(-4.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(Hsla::from(theme.foreground))
            }))
            .child(
                // The card (`:873-879`).
                div()
                    .id(SharedString::from(format!("clip-card-box-{index}")))
                    .group(group.clone())
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(Hsla::from(theme.secondary_hover))
                    .p(px(8.))
                    .bg(card_bg(&theme))
                    .cursor(if dragging {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::OpenHand
                    })
                    .hover(move |style| style.border_color(Hsla::from(theme.border_strong)))
                    .when(is_dragged, |this| this.opacity(0.4))
                    .child(probe)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.clip_card_mouse_down(index, event, window, cx);
                        }),
                    )
                    // The thumbnail well (`:881-887`): `w-24 aspect-video
                    // rounded-md bg-gray-4`, the 1-based index as the
                    // placeholder until a frame lands.
                    .child(
                        div()
                            .relative()
                            .overflow_hidden()
                            .w(px(96.))
                            .h(px(54.))
                            .rounded(px(6.))
                            .flex_shrink_0()
                            .bg(Hsla::from(theme.secondary_hover))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .justify_center()
                                    .items_center()
                                    .bg(if theme.is_dark() {
                                        Hsla::from(theme.secondary_hover)
                                    } else {
                                        Hsla::from(theme.secondary)
                                    })
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Hsla::from(theme.muted_foreground))
                                    .child((index + 1).to_string()),
                            )
                            .children(thumb.map(|image| {
                                div().absolute().inset_0().child(
                                    img(image).size_full().object_fit(gpui::ObjectFit::Cover),
                                )
                            })),
                    )
                    // Title and duration (`:889-934`).
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(2.))
                            .min_w_0()
                            .child(if editing {
                                match self.clips.rename_input.as_ref() {
                                    Some(input) => ui::TextInput::plain(
                                        &theme,
                                        SharedString::from(format!("clip-rename-{index}")),
                                        input,
                                    )
                                    .height(px(24.))
                                    .text_size(px(14.))
                                    .padding_x(px(6.))
                                    .radius(px(4.))
                                    .bg(if theme.is_dark() {
                                        Hsla::from(theme.secondary_hover)
                                    } else {
                                        Hsla::from(theme.background)
                                    })
                                    .border(Hsla::from(theme.secondary_active))
                                    .flex(true)
                                    .into_any_element(),
                                    None => div().into_any_element(),
                                }
                            } else {
                                div()
                                    .id(SharedString::from(format!("clip-title-{index}")))
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .text_color(Hsla::from(theme.foreground))
                                    .child(title)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |this, event: &MouseDownEvent, window, cx| {
                                                if event.click_count == 2 {
                                                    cx.stop_propagation();
                                                    this.start_clip_rename(index, window, cx);
                                                }
                                            },
                                        ),
                                    )
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(Hsla::from(theme.muted_foreground))
                                    .child(subtitle),
                            ),
                    )
                    // The hover actions (`:935-958`).
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id(("clip-menu-trigger", index))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        ui::EditorButton::plain(
                                            &theme,
                                            SharedString::from(format!("clip-menu-{index}")),
                                        )
                                        .left_icon("icons/settings.svg")
                                        .tooltip(&theme, t!("Clip options"))
                                        .on_click(cx.listener(
                                            move |this, event: &gpui::ClickEvent, window, cx| {
                                                this.open_clip_menu_at(
                                                    index,
                                                    event.position(),
                                                    window,
                                                    cx,
                                                );
                                            },
                                        )),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("clip-edit-{index}")))
                                    .role(gpui::Role::Button)
                                    .aria_label(t!("Rename"))
                                    .tab_index(0)
                                    .focus_visible(|style| style.opacity(1.))
                                    .flex()
                                    .flex_none()
                                    .justify_center()
                                    .items_center()
                                    .rounded(px(6.))
                                    .size(px(28.))
                                    .opacity(0.)
                                    .group_hover(group.clone(), |style| style.opacity(1.))
                                    .group("clip-edit")
                                    .text_color(Hsla::from(theme.muted_foreground))
                                    .hover(move |style| {
                                        style
                                            .bg(Hsla::from(theme.border))
                                            .text_color(Hsla::from(theme.foreground))
                                    })
                                    .child(
                                        svg()
                                            .path("icons/square-pen.svg")
                                            .size(px(14.))
                                            .text_color(Hsla::from(theme.muted_foreground))
                                            .group_hover("clip-edit", move |style| {
                                                style.text_color(Hsla::from(theme.foreground))
                                            }),
                                    )
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_clip_rename(index, window, cx);
                                    })),
                            )
                            .children((count > 1).then(|| {
                                div()
                                    .id(SharedString::from(format!("clip-delete-{index}")))
                                    .role(gpui::Role::Button)
                                    .aria_label(t!("Delete"))
                                    .tab_index(0)
                                    .focus_visible(|style| style.opacity(1.))
                                    .flex()
                                    .flex_none()
                                    .justify_center()
                                    .items_center()
                                    .rounded(px(6.))
                                    .size(px(28.))
                                    .opacity(0.)
                                    .group_hover(group.clone(), |style| style.opacity(1.))
                                    .group("clip-delete")
                                    .text_color(Hsla::from(theme.muted_foreground))
                                    .hover(move |style| {
                                        style.bg(theme.danger_tint).text_color(theme.danger_text)
                                    })
                                    .child(
                                        svg()
                                            .path("icons/trash.svg")
                                            .size(px(14.))
                                            .text_color(Hsla::from(theme.muted_foreground))
                                            .group_hover("clip-delete", move |style| {
                                                style.text_color(theme.danger_text)
                                            }),
                                    )
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_clip(index, window, cx);
                                    }))
                            })),
                    ),
            )
            .into_any_element()
    }

    fn begin_editor_recording(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.project_ready() || self.clips.importing {
            return false;
        }
        let session = RecordingSession::global(cx);
        if session.read(cx).phase != Phase::Idle {
            tracing::warn!("a recording is already live; not starting another from the editor");
            return false;
        }
        if self.playing {
            self.stop_playback(cx);
        }
        self.pending_save().borrow_mut().flush();
        if let Err(error) = self.project.write(&self.project_path) {
            tracing::error!("failed to persist the project config before recording: {error}");
            let message = t!(
                "Could not save the current project before recording: {error}",
                error = error
            );
            cx.spawn(async move |_, _| show_append_error(&message))
                .detach();
            return false;
        }
        let main = cx.global::<app_windows::AppWindows>().main;
        if let Err(error) = main.update(cx, |view, _, _| view.cancel_deep_link_start()) {
            let message = t!(
                "Could not prepare the recording controls: {error}",
                error = error
            );
            cx.spawn(async move |_, _| show_append_error(&message))
                .detach();
            return false;
        }
        session.update(cx, |session, cx| {
            session.set_editor_recording_target(Some(self.project_path.clone()));
            cx.notify();
        });
        cx.notify();
        true
    }

    pub(crate) fn editor_picker_dismissed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// `appendRecordedClip` (`Editor.tsx:319-335`), driven by the session
    /// observer where the Tauri app has the `EditorRecordingAdded` event:
    /// stop playback, persist the live config, append the finished bundle
    /// through the same whole-segment-copy the import path uses, delete the
    /// recording directory (best-effort, the `.catch(() => {})`), and reload
    /// the editor. On failure the recording directory is left alone -- it
    /// stays a standalone library project, exactly what an errored append
    /// leaves behind over there.
    pub(crate) fn append_recorded_clip(
        &mut self,
        recording_dir: PathBuf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() {
            tracing::warn!(
                recording = %recording_dir.display(),
                "the editor is not ready; leaving the recording in the library"
            );
            return;
        }
        if self.clips.importing {
            // A concurrent import owns the bundle merge; the capture stays in
            // the library and can be pulled in through "Existing recording".
            tracing::warn!(
                recording = %recording_dir.display(),
                "an import is already running; leaving the recording in the library"
            );
            return;
        }
        if self.playing {
            self.stop_playback(cx);
        }
        self.pending_save().borrow_mut().flush();
        if let Err(error) = self.project.write(&self.project_path) {
            tracing::error!("failed to persist the project config before append: {error}");
        }
        self.clips.importing = true;
        self.clips.import_progress = None;
        cx.notify();

        let target = self.project_path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let target = target.clone();
                    let recording_dir = recording_dir.clone();
                    async move {
                        let count = append_cap_project_to_editor(&target, &recording_dir)?;
                        if let Err(error) =
                            crate::recording::delete_recording_directory(&recording_dir)
                        {
                            tracing::warn!(
                                recording = %recording_dir.display(),
                                "could not delete the appended recording: {error}"
                            );
                        }
                        Ok::<usize, String>(count)
                    }
                })
                .await;
            match result {
                Ok(count) => {
                    tracing::info!(
                        count,
                        path = %target.display(),
                        "recorded clip appended to the editor project"
                    );
                    cx.update(|cx| crate::app_windows::reload_editor(&target, cx));
                }
                Err(error) => {
                    tracing::error!("failed to add the recorded clip: {error}");
                    this.update(cx, |this, cx| {
                        this.clips.importing = false;
                        cx.notify();
                    })
                    .ok();
                    show_append_error(&error);
                }
            }
        })
        .detach();
    }

    pub(crate) fn render_clips_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if let Some(menu) = self.render_clips_import_menu(cx) {
            overlays.push(menu);
        }
        if let Some(layer) = self.render_clips_drag_layer(cx) {
            overlays.push(layer);
        }
        overlays
    }

    fn render_clips_import_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let origin = self.clips.import_menu?;
        let theme = self.theme;
        let removes_track = self.clips.import_menu_removes_track;

        let row = |id: &str, label: &'static str| {
            div()
                .id(SharedString::from(id.to_string()))
                .role(gpui::Role::MenuItem)
                .aria_label(label)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .rounded(px(4.))
                .child(div().w(px(12.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().truncate().child(label))
        };

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("clips-import-backdrop")
                        .occlude()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.clips.import_menu = None;
                            cx.notify();
                        })),
                )
                .child(
                    gpui::anchored()
                        .position(origin)
                        .snap_to_window_with_margin(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(180.))
                                .p(px(4.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(Hsla::from(theme.secondary))
                                .bg(Hsla::from(theme.background))
                                .text_size(px(12.))
                                .text_color(Hsla::from(theme.foreground))
                                .child(
                                    row("clips-import-existing", t!("From a recording"))
                                        .hover(move |style| style.bg(Hsla::from(theme.secondary)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clips.import_menu = None;
                                            cx.notify();
                                            let destination = this.clips.import_destination;
                                            this.pick_existing_recording_to(
                                                destination,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    row("clips-import-mp4", t!("From an MP4 file"))
                                        .hover(move |style| style.bg(Hsla::from(theme.secondary)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clips.import_menu = None;
                                            cx.notify();
                                            let destination = this.clips.import_destination;
                                            this.pick_mp4_to(destination, window, cx);
                                        })),
                                )
                                .children(removes_track.then(|| {
                                    row("clips-import-remove", t!("Remove video track"))
                                        .hover(move |style| style.bg(Hsla::from(theme.secondary)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clips.import_menu = None;
                                            cx.notify();
                                            if let ImportDestination::VideoTrack { track, .. } =
                                                this.clips.import_destination
                                            {
                                                this.remove_video_track(track, window, cx);
                                            }
                                        }))
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The drag layer: gpui has no pointer capture, so while a card drag is
    /// live a full-window transparent layer owns the move/up handlers (the
    /// `createRoot` window listeners at `:726-756`), and the floating ghost
    /// (`:1224-1240`) rides on it.
    fn render_clips_drag_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let drag = self.clips.drag.as_ref()?;
        let theme = self.theme;
        let ghost = drag.active.then(|| {
            let segments = self.clip_segments();
            div()
                .absolute()
                .left(drag.position.x + px(14.))
                .top(drag.position.y + px(14.))
                .flex()
                .flex_col()
                .items_center()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(Hsla::from(theme.secondary_active))
                .bg(card_bg(&theme))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(Hsla::from(theme.foreground))
                .child(display_name_at(segments, drag.index))
        });

        Some(
            div()
                .id("clips-drag-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(drag.active, |this| this.cursor(CursorStyle::ClosedHand))
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                    this.clips_drag_move(event, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.clips_drag_up(window, cx);
                    }),
                )
                .children(ghost)
                .into_any_element(),
        )
    }

    // -- Import (`ClipsSidebar.tsx:503-539`) -----------------------------------

    pub(crate) fn pick_existing_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_existing_recording_to(ImportDestination::Main, window, cx);
    }

    pub(crate) fn pick_existing_recording_to(
        &mut self,
        destination: ImportDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clips.importing {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            // Blocking modal, so from a spawned task with no borrow held --
            // the `save_file_panel` rule.
            let Some(path) = pick_existing_recording_path(cx).await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.import_recording_path_to(path, destination, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn pick_mp4(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_mp4_to(ImportDestination::Main, window, cx);
    }

    pub(crate) fn pick_mp4_to(
        &mut self,
        destination: ImportDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clips.importing {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            #[cfg(target_os = "macos")]
            let source = crate::platform::open_image_panel(&["mp4"]);
            #[cfg(not(target_os = "macos"))]
            let source = rfd::FileDialog::new()
                .add_filter(t!("MP4 Video"), &["mp4"])
                .pick_file();
            if let Some(source) = source {
                this.update_in(cx, |this, window, cx| {
                    this.import_recording_path_to(source, destination, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// `importRecordingPath` (`:503-523`): stop playback, persist the live
    /// config (the `setProjectConfig` call -- the import merges into what is
    /// on disk), run the import off-thread, then reload the editor the way
    /// `window.location.reload()` does.
    pub(crate) fn import_recording_path(
        &mut self,
        source: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.import_recording_path_to(source, ImportDestination::Main, window, cx);
    }

    pub(crate) fn import_recording_path_to(
        &mut self,
        source: PathBuf,
        destination: ImportDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() || self.clips.importing {
            return;
        }
        if crate::app_windows::refuse_older_project(&source, cx) {
            return;
        }
        if self.playing {
            self.stop_playback(cx);
        }
        self.pending_save().borrow_mut().flush();
        if let Err(error) = self.project.write(&self.project_path) {
            tracing::error!("failed to persist the project config before import: {error}");
            cx.spawn(async move |_, _| show_import_error(&error.to_string()))
                .detach();
            return;
        }
        if source.is_file() && has_allowed_extension(&source.to_string_lossy(), &["mp4"]) {
            if self.is_audio_only() {
                cx.spawn(async move |_, _| {
                    show_import_error(t!(
                        "Audio only recordings and video clips can't be combined in one project."
                    ))
                })
                .detach();
                return;
            }
            self.import_mp4(source, destination, window, cx);
            return;
        }
        let Some(editor) = window.window_handle().downcast::<Self>() else {
            return;
        };
        self.clips.importing = true;
        self.clips.import_progress = None;
        cx.notify();

        let target = self.project_path.clone();
        let in_flight = crate::import::InFlightImport::begin();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let target = target.clone();
                    async move {
                        let _in_flight = in_flight;
                        append_cap_project_with(&target, &source, destination)
                    }
                })
                .await;
            match result {
                Ok(count) => {
                    tracing::info!(count, path = %target.display(), "clips imported");
                    cx.update(|cx| {
                        if import_editor_is_open(editor, cx) {
                            editor
                                .update(cx, |view, _, cx| view.schedule_import_reload(editor, cx))
                                .ok();
                        }
                    });
                }
                Err(error) => {
                    tracing::error!("failed to import clip: {error}");
                    this.update(cx, |this, cx| {
                        this.clips.importing = false;
                        cx.notify();
                    })
                    .ok();
                    // Outside the update: the modal spins AppKit's own run
                    // loop and may not hold a gpui borrow.
                    show_import_error(&error);
                }
            }
        })
        .detach();
    }

    fn import_mp4(
        &mut self,
        source: PathBuf,
        destination: ImportDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = window.window_handle().downcast::<Self>() else {
            return;
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        self.clips.import_cancelled = Some(cancelled.clone());
        self.clips.importing = true;
        self.clips.import_progress = None;
        cx.notify();
        let target = self.project_path.clone();
        let in_flight = crate::import::InFlightImport::begin();
        let worker_cancelled = cancelled.clone();
        let config = self.project.clone();
        let (send, receive) = flume::bounded(1);
        let (progress_send, progress_receive) = flume::unbounded::<f64>();
        let worker = std::thread::Builder::new()
            .name("frameever-editor-import".to_string())
            .stack_size(crate::MEDIA_THREAD_STACK_SIZE)
            .spawn(move || {
                let result = PreparedMp4Import::prepare(
                    &target,
                    &source,
                    &config,
                    worker_cancelled,
                    in_flight,
                    &|progress| {
                        let _ = progress_send.send(progress);
                    },
                )
                .map(|prepared| PreparedMp4Import {
                    destination,
                    ..prepared
                });
                let _ = send.send(result);
            });
        if let Err(error) = worker {
            self.clips.import_cancelled = None;
            self.clips.importing = false;
            cx.notify();
            cx.spawn(async move |_, _| show_import_error(&error.to_string()))
                .detach();
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = progress_receive.recv_async().await {
                let shown = this.update(cx, |this, cx| {
                    if this.clips.importing {
                        this.clips.import_progress = Some(progress);
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |_, cx| {
            let result = receive
                .recv_async()
                .await
                .map_err(|error| format!("Video import worker failed: {error}"))
                .and_then(std::convert::identity);
            let completion = cx.update(|cx| {
                if cancelled.load(Ordering::Acquire) || !import_editor_is_open(editor, cx) {
                    return None;
                }
                editor
                    .update(cx, |view, _, cx| {
                        if !view
                            .clips
                            .import_cancelled
                            .as_ref()
                            .is_some_and(|current| Arc::ptr_eq(current, &cancelled))
                        {
                            return None;
                        }
                        match result {
                            Ok(prepared) => {
                                view.clips.prepared_mp4_import = Some(prepared);
                                view.schedule_import_reload(editor, cx);
                                None
                            }
                            Err(error) => {
                                view.clips.import_cancelled = None;
                                view.clips.importing = false;
                                cx.notify();
                                Some(error)
                            }
                        }
                    })
                    .ok()
                    .flatten()
            });
            if let Some(error) = completion {
                show_import_error(&error);
            }
        })
        .detach();
    }

    fn schedule_import_reload(&mut self, editor: WindowHandle<Self>, cx: &mut Context<Self>) {
        let cancelled = self.clips.import_cancelled.clone();
        let observed_cancelled = cancelled.clone();
        let session = RecordingSession::global(cx);
        self.clips.import_reload_subscription =
            Some(cx.observe(&session, move |_, session, cx| {
                if session.read(cx).phase == Phase::Idle {
                    let cancelled = observed_cancelled.clone();
                    cx.defer(move |cx| reload_imported_editor_if_idle(editor, cancelled, cx));
                }
            }));
        cx.defer(move |cx| reload_imported_editor_if_idle(editor, cancelled, cx));
    }
}

fn reload_imported_editor_if_idle(
    editor: WindowHandle<EditorWindow>,
    cancelled: Option<Arc<AtomicBool>>,
    cx: &mut App,
) {
    if cancelled
        .as_ref()
        .is_some_and(|cancelled| cancelled.load(Ordering::Acquire))
        || !import_editor_is_open(editor, cx)
        || RecordingSession::global(cx).read(cx).phase != Phase::Idle
    {
        return;
    }
    let outcome = editor
        .update(cx, |view, window, cx| {
            let owns_import = match (&view.clips.import_cancelled, &cancelled) {
                (Some(current), Some(expected)) => Arc::ptr_eq(current, expected),
                (None, None) => view.clips.importing,
                _ => false,
            };
            if !owns_import {
                return None;
            }
            let phase = RecordingSession::global(cx).read(cx).phase;
            if phase != Phase::Idle {
                return None;
            }
            if view.clips.prepared_mp4_import.is_some() {
                view.pending_save().borrow_mut().flush();
            }
            match PreparedMp4Import::commit_if_idle(
                &mut view.clips.prepared_mp4_import,
                phase,
                &view.project,
            ) {
                Ok(Some(config)) => view.project = config,
                Ok(None) => {}
                Err(error) => {
                    view.clips.import_cancelled = None;
                    view.clips.importing = false;
                    view.clips.import_reload_subscription = None;
                    cx.notify();
                    window.refresh();
                    return Some(Err(error));
                }
            }
            Some(Ok(view.project_path.clone()))
        })
        .ok()
        .flatten();
    match outcome {
        Some(Ok(target)) => app_windows::reload_editor(&target, cx),
        Some(Err(error)) => {
            cx.spawn(async move |_| show_import_error(&error)).detach();
        }
        None => {}
    }
}

fn import_editor_is_open(editor: WindowHandle<EditorWindow>, cx: &App) -> bool {
    cx.try_global::<app_windows::AppWindows>()
        .is_some_and(|windows| windows.editors.iter().any(|(_, handle)| *handle == editor))
}

struct PendingImportDirectory {
    path: PathBuf,
    retain: bool,
}

impl Drop for PendingImportDirectory {
    fn drop(&mut self) {
        if self.retain {
            return;
        }
        let Ok(metadata) = std::fs::symlink_metadata(&self.path) else {
            return;
        };
        if !metadata.is_dir() {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&self.path)
            .and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        else {
            return;
        };
        if entries.iter().any(|entry| {
            !matches!(
                entry.file_name().to_str(),
                Some("display.mp4" | "display-source.mp4" | "audio.ogg")
            ) || !entry.file_type().is_ok_and(|kind| kind.is_file())
        }) {
            tracing::warn!(path = %self.path.display(), "retaining unexpected import staging contents");
            return;
        }
        for entry in entries {
            if let Err(error) = std::fs::remove_file(entry.path()) {
                tracing::warn!(%error, path = %entry.path().display(), "could not remove partial import");
            }
        }
        if let Err(error) = std::fs::remove_dir(&self.path) {
            tracing::warn!(%error, path = %self.path.display(), "could not remove import staging directory");
        }
    }
}

struct PreparedMp4Import {
    target: PathBuf,
    original_meta: Vec<u8>,
    meta: RecordingMeta,
    fallback_timeline: Option<TimelineConfiguration>,
    segment: MultipleSegment,
    name: Option<String>,
    duration: f64,
    destination: ImportDestination,
    cancelled: Arc<AtomicBool>,
    directory: PendingImportDirectory,
    _project_lock: frameever_recording::project_lock::ProjectLock,
    _in_flight: crate::import::InFlightImport,
}

impl PreparedMp4Import {
    fn commit_if_idle(
        pending: &mut Option<Self>,
        phase: Phase,
        latest: &ProjectConfiguration,
    ) -> Result<Option<ProjectConfiguration>, String> {
        if phase != Phase::Idle {
            return Ok(None);
        }
        pending
            .take()
            .map(|prepared| prepared.commit(latest))
            .transpose()
    }

    fn prepare(
        target: &Path,
        source: &Path,
        config: &ProjectConfiguration,
        cancelled: Arc<AtomicBool>,
        in_flight: crate::import::InFlightImport,
        progress: &dyn Fn(f64),
    ) -> Result<Self, String> {
        if cancelled.load(Ordering::Acquire) {
            return Err("Import cancelled".to_string());
        }
        let target = target.canonicalize().map_err(|error| error.to_string())?;
        let project_lock = frameever_recording::project_lock::ProjectLock::acquire(&target)
            .map_err(|error| {
                t!(
                    "Cannot import while this recording is in use: {error}",
                    error = error
                )
            })?;
        let original_meta =
            std::fs::read(target.join("recording-meta.json")).map_err(|error| error.to_string())?;
        let mut meta = RecordingMeta::load_for_project(&target).map_err(|error| {
            t!(
                "Failed to load target project metadata: {error}",
                error = error
            )
        })?;
        let RecordingMetaInner::Studio(studio) = &meta.inner else {
            return Err(t!("Instant mode recordings cannot be edited").to_string());
        };
        if !matches!(studio.status(), StudioRecordingStatus::Complete) {
            return Err(t!("Finish or recover this recording before importing a clip").to_string());
        }
        let segments = ensure_multiple_segments(&mut meta)?.segments.clone();
        let fallback_timeline = if config.timeline.is_none() {
            let mut fallback = ProjectConfiguration::default();
            Some(ensure_project_timeline(&mut fallback, &target, &segments)?.clone())
        } else {
            None
        };
        if cancelled.load(Ordering::Acquire) {
            return Err("Import cancelled".to_string());
        }
        let index = u32::try_from(segments.len()).map_err(|error| error.to_string())?;
        let (directory, relative) = unique_segment_dir(&target, index)?;
        let directory = PendingImportDirectory {
            path: directory,
            retain: false,
        };
        let display_path = directory.path.join("display.mp4");
        let audio_path = directory.path.join("audio.ogg");
        let (fps, sample_rate) = crate::import::transcode_editor_video(
            source,
            &display_path,
            &audio_path,
            &target,
            &cancelled,
            progress,
        )?;
        let duration = get_video_duration_secs(&display_path)?;
        if !duration.is_finite() || duration <= 0.0 {
            return Err(t!("Imported video has no valid duration").to_string());
        }
        let system_audio = sample_rate.map(|_| AudioMeta {
            path: format!("{relative}/audio.ogg").into(),
            start_time: Some(0.0),
            device_id: None,
            gap_summary: None,
        });
        Ok(Self {
            target,
            original_meta,
            meta,
            fallback_timeline,
            segment: MultipleSegment {
                display: VideoMeta {
                    path: format!("{relative}/display.mp4").into(),
                    fps,
                    start_time: Some(0.0),
                    device_id: None,
                },
                camera: None,
                mic: None,
                system_audio,
                cursor: None,
                keyboard: None,
                display_notch: None,
                cursor_shape_version: None,
            },
            name: imported_clip_name(source),
            duration,
            destination: ImportDestination::Main,
            cancelled,
            directory,
            _project_lock: project_lock,
            _in_flight: in_flight,
        })
    }

    fn commit(self, latest: &ProjectConfiguration) -> Result<ProjectConfiguration, String> {
        self.commit_with(latest, |config, path| config.write(path))
    }

    fn commit_with(
        mut self,
        latest: &ProjectConfiguration,
        write_config: impl FnOnce(&ProjectConfiguration, &Path) -> std::io::Result<()>,
    ) -> Result<ProjectConfiguration, String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("Import cancelled".to_string());
        }
        let meta_path = self.target.join("recording-meta.json");
        if std::fs::read(&meta_path).map_err(|error| error.to_string())? != self.original_meta {
            return Err(t!(
                "Recording metadata changed during import; the original project was retained"
            )
            .to_string());
        }
        let mut config = latest.clone();
        let inner = ensure_multiple_segments(&mut self.meta)?;
        if config.timeline.is_none() {
            config.timeline = self.fallback_timeline.clone();
        }
        let placeholder = if self.destination == ImportDestination::Main {
            replace_untouched_canvas(&mut config, inner)
        } else {
            None
        };
        let index = u32::try_from(inner.segments.len()).map_err(|error| error.to_string())?;
        inner.segments.push(self.segment.clone());
        let timeline = config.timeline.as_mut().ok_or("Missing project timeline")?;
        match self.destination {
            ImportDestination::Main => timeline.segments.push(TimelineSegment {
                recording_clip: index,
                timescale: 1.0,
                start: 0.0,
                end: self.duration,
                name: self.name.clone(),
                speed_audio_mode: None,
                hide_cursor: None,
                voice_eq: None,
                volume: None,
            }),
            ImportDestination::VideoTrack { track, start } => {
                timeline
                    .video
                    .add_clip(track, index, start, 0.0, self.duration, self.name.clone());
            }
        }
        add_clip_configs(&mut config, index, std::slice::from_ref(&self.segment));
        config.validate().map_err(|error| error.to_string())?;
        let backup_path = self
            .directory
            .path
            .join("recording-meta-before-import.json");
        let mut backup = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup_path)
            .map_err(|error| error.to_string())?;
        backup
            .write_all(&self.original_meta)
            .map_err(|error| error.to_string())?;
        backup
            .set_permissions(
                std::fs::metadata(&meta_path)
                    .map_err(|error| error.to_string())?
                    .permissions(),
            )
            .map_err(|error| error.to_string())?;
        backup.sync_all().map_err(|error| error.to_string())?;
        drop(backup);
        self.directory.retain = true;
        self.meta.save_for_project().map_err(|error| {
            t!(
                "Failed to save project metadata: {error}",
                error = format!("{error:?}")
            )
        })?;
        if let Err(error) = write_config(&config, &self.target) {
            let published =
                serde_json::to_vec_pretty(&self.meta).map_err(|error| error.to_string())?;
            if std::fs::read(&meta_path).is_ok_and(|bytes| bytes == published) {
                if let Err(restore_error) = std::fs::rename(&backup_path, &meta_path) {
                    return Err(t!(
                        "Failed to save imported clip: {error}; metadata backup retained at {path}: {restore_error}",
                        error = error,
                        path = backup_path.display(),
                        restore_error = restore_error
                    ));
                }
            } else {
                return Err(t!(
                    "Failed to save imported clip: {error}; recording changed, so metadata backup was retained at {path}",
                    error = error,
                    path = backup_path.display()
                ));
            }
            return Err(t!("Failed to save project config: {error}", error = error));
        }
        if let Err(error) = std::fs::remove_file(&backup_path) {
            tracing::warn!(%error, path = %backup_path.display(), "could not remove completed import backup");
        }
        if let Some(placeholder) = placeholder {
            remove_blank_placeholder(&self.target, &placeholder);
        }
        Ok(config)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExistingRecordingPicker {
    Package,
    Folder,
}

const fn existing_recording_picker(macos: bool) -> ExistingRecordingPicker {
    if macos {
        ExistingRecordingPicker::Package
    } else {
        ExistingRecordingPicker::Folder
    }
}

async fn pick_existing_recording_path(_cx: &mut gpui::AsyncWindowContext) -> Option<PathBuf> {
    match existing_recording_picker(cfg!(target_os = "macos")) {
        ExistingRecordingPicker::Package => {
            crate::platform::open_image_panel(&[frameever_utils::brand::PROJECT_EXTENSION])
        }
        ExistingRecordingPicker::Folder => rfd::FileDialog::new()
            .set_directory(crate::recording::recordings_dir())
            .pick_folder(),
    }
}

/// `toast.error(\`Failed to import clip: ...\`)` (`:520`), as the blocking
/// dialog this app uses where the webview has toasts.
fn imported_clip_name(source: &Path) -> Option<String> {
    let stem = source.file_stem()?.to_string_lossy();
    let name = stem.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn show_import_error(message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title(t!("Import Error"))
        .set_description(t!("Failed to import clip: {message}", message = message))
        .set_level(rfd::MessageLevel::Error)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// `toast.error(\`Failed to add clip: ...\`)` (`Editor.tsx:332-333`), same
/// stand-in.
fn show_append_error(message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title(t!("Recording Error"))
        .set_description(t!("Failed to add clip: {message}", message = message))
        .set_level(rfd::MessageLevel::Error)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

// ---------------------------------------------------------------------------
// Thumbnail decode -- `decode_clip_thumbnail`
// (`src-tauri/src/clip_thumbnails.rs:67-215`), minus the JPEG cache: the
// frame goes straight into a `RenderImage` and lives in [`ClipsState`].
// ---------------------------------------------------------------------------

/// 96px cards at 2x (`w-24` at `ClipsSidebar.tsx:881`).
const THUMB_MAX_WIDTH: u32 = 192;
const SEEK_DECODE_PACKET_LIMIT: usize = 4096;

fn decode_clip_thumbnail(
    project_path: &Path,
    recording_segment: u32,
    time: f64,
) -> Result<Arc<RenderImage>, String> {
    let display_path = recording_display_paths(project_path)?
        .into_iter()
        .nth(recording_segment as usize)
        .ok_or_else(|| format!("Recording segment {recording_segment} not found"))?;
    decode_thumbnail_frame(&display_path, time.max(0.0))
}

pub(crate) fn recording_display_paths(project_path: &Path) -> Result<Vec<PathBuf>, String> {
    let meta = RecordingMeta::load_for_project(project_path)
        .map_err(|error| format!("Failed to load recording meta: {error}"))?;
    let RecordingMetaInner::Studio(studio) = &meta.inner else {
        return Err("Clip thumbnails are only available for studio recordings".to_string());
    };
    Ok(match studio.as_ref() {
        StudioRecordingMeta::SingleSegment { segment } => vec![meta.path(&segment.display.path)],
        StudioRecordingMeta::MultipleSegments { inner } => inner
            .segments
            .iter()
            .map(|segment| meta.path(&segment.display.path))
            .collect(),
    })
}

fn decode_thumbnail_frame(input: &Path, time: f64) -> Result<Arc<RenderImage>, String> {
    decode_thumbnail_frame_with_budget(
        input,
        time,
        SEEK_DECODE_PACKET_LIMIT,
        std::time::Duration::from_secs(2),
    )
}

fn decode_thumbnail_frame_with_budget(
    input: &Path,
    time: f64,
    packet_limit: usize,
    timeout: std::time::Duration,
) -> Result<Arc<RenderImage>, String> {
    use ffmpeg::rescale::{Rescale, TIME_BASE};

    let mut ictx =
        ffmpeg::format::input(input).map_err(|e| format!("Failed to open video: {e}"))?;

    let stream = ictx
        .streams()
        .best(ffmpeg::media::Type::Video)
        .ok_or("No video stream found")?;
    let stream_index = stream.index();
    let stream_time_base = stream.time_base();
    let stream_start = match stream.start_time() {
        ffmpeg::ffi::AV_NOPTS_VALUE => 0,
        timestamp => timestamp,
    };
    let target_timestamp = ((time * 1_000_000.0) as i64)
        .rescale((1, 1_000_000), stream_time_base)
        .saturating_add(stream_start);

    let mut decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
        .map_err(|e| e.to_string())?
        .decoder()
        .video()
        .map_err(|e| e.to_string())?;

    let src_width = decoder.width();
    let src_height = decoder.height();
    if src_width == 0 || src_height == 0 {
        return Err("Invalid video dimensions".to_string());
    }

    let scale = (THUMB_MAX_WIDTH as f32 / src_width as f32).min(1.0);
    let target_width = ((src_width as f32 * scale).round() as u32).max(1);
    let target_height = ((src_height as f32 * scale).round() as u32).max(1);

    // Straight to BGRA: gpui's sprite atlas wants BGRA bytes, the same reason
    // `decode_poster` channel-swaps its RGBA (`editor_window.rs:423-443`).
    let mut scaler = ffmpeg::software::scaling::context::Context::get(
        decoder.format(),
        src_width,
        src_height,
        ffmpeg::format::Pixel::BGRA,
        target_width,
        target_height,
        ffmpeg::software::scaling::flag::Flags::BILINEAR,
    )
    .map_err(|e| e.to_string())?;

    if time > 0.0 {
        let position_us = (time * 1_000_000.0) as i64;
        let seek_target = target_timestamp.rescale(stream_time_base, TIME_BASE);
        decoder.flush();
        ictx.seek(seek_target, ..seek_target)
            .map_err(|e| format!("Failed to seek to {position_us}us: {e}"))?;
    }

    let mut frame = ffmpeg::frame::Video::empty();
    let mut decoded = ffmpeg::frame::Video::empty();
    let mut got_frame = false;
    let mut reached_target = false;
    let mut decoder_finished = false;
    let mut packets_tried = 0usize;
    let decode_started = std::time::Instant::now();

    'outer: for (packet_stream, packet) in ictx.packets() {
        if decode_started.elapsed() >= timeout {
            return Err("Thumbnail decode time budget exhausted".to_string());
        }
        if packet_stream.index() != stream_index {
            continue;
        }

        packets_tried += 1;

        if decoder.send_packet(&packet).is_err() {
            if packets_tried >= packet_limit {
                return Err("Thumbnail decode packet budget exhausted".to_string());
            }
            continue;
        }

        loop {
            if decode_started.elapsed() >= timeout {
                return Err("Thumbnail decode time budget exhausted".to_string());
            }
            match decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    std::mem::swap(&mut frame, &mut decoded);
                    got_frame = true;
                    if thumbnail_frame_reaches_target(&frame, target_timestamp) {
                        reached_target = true;
                        break 'outer;
                    }
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => break,
                Err(ffmpeg::Error::Eof) => {
                    decoder_finished = true;
                    break 'outer;
                }
                Err(e) => {
                    if packets_tried >= packet_limit {
                        return Err(format!("Failed to decode frame: {e}"));
                    }
                    break;
                }
            }
        }

        if packets_tried >= packet_limit {
            return Err("Thumbnail decode packet budget exhausted".to_string());
        }
    }

    if !reached_target && !decoder_finished {
        decoder
            .send_eof()
            .map_err(|e| format!("Failed to flush decoder: {e}"))?;
        loop {
            if decode_started.elapsed() >= timeout {
                return Err("Thumbnail decode time budget exhausted".to_string());
            }
            match decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    std::mem::swap(&mut frame, &mut decoded);
                    got_frame = true;
                    if thumbnail_frame_reaches_target(&frame, target_timestamp) {
                        break;
                    }
                }
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => break,
                Err(e) => return Err(format!("Failed to flush decoder: {e}")),
            }
        }
    }

    if !got_frame {
        return Err("No decodable frames found".to_string());
    }

    let mut bgra_frame = ffmpeg::frame::Video::empty();
    scaler
        .run(&frame, &mut bgra_frame)
        .map_err(|e| e.to_string())?;

    let width = bgra_frame.width() as usize;
    let height = bgra_frame.height() as usize;
    let src_stride = bgra_frame.stride(0);
    let dst_stride = width * 4;
    if src_stride < dst_stride {
        return Err(format!(
            "Unexpected BGRA stride: src_stride={src_stride}, expected >= {dst_stride}"
        ));
    }
    let buffer = frameever_gpui_kernels::frame::copy_rows(
        bgra_frame.data(0),
        dst_stride,
        src_stride,
        height,
        false,
    )
    .ok_or_else(|| "Failed to build thumbnail image".to_string())?;

    let image = image::RgbaImage::from_raw(width as u32, height as u32, buffer)
        .ok_or("Failed to build thumbnail image")?;
    Ok(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(image)
    ])))
}

fn thumbnail_frame_reaches_target(frame: &ffmpeg::frame::Video, target_timestamp: i64) -> bool {
    frame
        .timestamp()
        .or_else(|| frame.pts())
        .is_none_or(|timestamp| timestamp >= target_timestamp)
}

/// `import.rs:38-43` in the Tauri binary.
const VIDEO_IMPORT_EXTENSIONS: &[&str] = &["mp4", "mov", "avi", "mkv", "webm", "wmv", "m4v", "flv"];
const IMAGE_IMPORT_EXTENSIONS: &[&str] =
    &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"];
use crate::import::AUDIO_IMPORT_EXTENSIONS;
const KEYBOARD_IMPORT_EXTENSIONS: &[&str] = &["bin", "json"];
const CURSOR_EVENTS_IMPORT_EXTENSIONS: &[&str] = &["json"];

fn has_allowed_extension(path: &str, extensions: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
}

/// `is_cap_project_path` (`import.rs:160-162`).
fn is_cap_project_path(path: &Path) -> bool {
    path.is_dir() && path.join("recording-meta.json").is_file()
}

/// `same_project_path` (`import.rs:267-271`).
fn same_project_path(a: &Path, b: &Path) -> bool {
    let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    a == b
}

/// `normalized_metadata_relative_path` (`import.rs:164-184`): reject absolute
/// paths, drive letters and `..` components before a metadata path is allowed
/// to resolve inside either bundle.
fn normalized_relative(raw: &str, asset_kind: &str) -> Result<String, String> {
    let normalized = raw.replace('\\', "/");
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.contains(':')
        || normalized.split('/').any(|component| component == "..")
    {
        return Err(format!(
            "Invalid {asset_kind} path in recording metadata: {normalized}"
        ));
    }
    Ok(normalized)
}

/// `source_asset_path` (`import.rs:186-221`).
fn source_asset_path(
    source_project_path: &Path,
    source_relative_path: &str,
    asset_kind: &str,
    allowed_extensions: &[&str],
) -> Result<Option<PathBuf>, String> {
    let relative = normalized_relative(source_relative_path, asset_kind)?;

    if !has_allowed_extension(&relative, allowed_extensions) {
        return Err(format!("Unsupported {asset_kind} file type: {relative}"));
    }

    let source_path = source_project_path.join(&relative);
    if !source_path.is_file() {
        return Ok(None);
    }

    let source_root = source_project_path
        .canonicalize()
        .map_err(|e| format!("Failed to resolve source project path: {e}"))?;
    let canonical = source_path
        .canonicalize()
        .map_err(|e| format!("Failed to resolve {asset_kind} path: {e}"))?;
    if !canonical.starts_with(&source_root) {
        return Err(format!(
            "{asset_kind} path escapes source project: {relative}"
        ));
    }

    Ok(Some(canonical))
}

fn replace_untouched_canvas(
    config: &mut ProjectConfiguration,
    inner: &mut MultipleSegments,
) -> Option<MultipleSegment> {
    if !clear_untouched_canvas(config, inner.blank, inner.segments.len()) {
        return None;
    }
    let timeline = config.timeline.as_mut()?;
    if inner.segments.is_empty()
        || timeline
            .video
            .clips
            .iter()
            .any(|clip| clip.recording_clip == 0)
    {
        return None;
    }
    for clip in &mut timeline.video.clips {
        clip.recording_clip -= 1;
    }
    config.clips.retain_mut(|clip| {
        let Some(index) = clip.index.checked_sub(1) else {
            return false;
        };
        clip.index = index;
        true
    });
    inner.blank = false;
    Some(inner.segments.remove(0))
}

fn remove_blank_placeholder(project: &Path, placeholder: &MultipleSegment) {
    let Some(folder) = crate::unused_media::segment_folder(placeholder) else {
        return;
    };
    let path = project.join(&folder);
    if let Err(error) = std::fs::remove_dir_all(&path) {
        tracing::warn!(%error, path = %path.display(), "could not remove the blank canvas placeholder");
    }
}

fn clear_untouched_canvas(
    config: &mut ProjectConfiguration,
    blank: bool,
    recordings: usize,
) -> bool {
    let mut main_only = config.clone();
    let mut video_only = std::collections::BTreeSet::new();
    if let Some(timeline) = main_only.timeline.as_mut() {
        let video = std::mem::take(&mut timeline.video);
        video_only.extend(video.clips.iter().map(|clip| clip.recording_clip));
        for segment in &timeline.segments {
            video_only.remove(&segment.recording_clip);
        }
    }
    let recordings = recordings.saturating_sub(video_only.len());
    if !crate::editor_window::blank_canvas_untouched(&main_only, blank, false, recordings, false) {
        return false;
    }
    let Some(timeline) = config.timeline.as_mut() else {
        return false;
    };
    timeline.segments.clear();
    timeline.transitions.clear();
    true
}

/// `ensure_multiple_segments` (`import.rs:273-303`): normalise a
/// single-segment studio bundle into the multi-segment shape imports extend.
fn ensure_multiple_segments(meta: &mut RecordingMeta) -> Result<&mut MultipleSegments, String> {
    let RecordingMetaInner::Studio(studio_meta) = &mut meta.inner else {
        return Err(t!("Instant mode recordings cannot be edited").to_string());
    };

    if let StudioRecordingMeta::SingleSegment { segment } = studio_meta.as_ref() {
        let segment = segment.clone();
        **studio_meta = StudioRecordingMeta::MultipleSegments {
            inner: MultipleSegments {
                segments: vec![MultipleSegment {
                    display: segment.display,
                    camera: segment.camera,
                    mic: segment.audio,
                    system_audio: None,
                    cursor: segment.cursor,
                    keyboard: None,
                    display_notch: None,
                    cursor_shape_version: None,
                }],
                cursors: Cursors::default(),
                status: Some(StudioRecordingStatus::Complete),
                cursor_shape_version: 0,
                audio_only: false,
                blank: false,
            },
        };
    }

    match studio_meta.as_mut() {
        StudioRecordingMeta::MultipleSegments { inner } => Ok(inner),
        StudioRecordingMeta::SingleSegment { .. } => {
            Err("Failed to normalize project recording segments".to_string())
        }
    }
}

/// `get_media_duration` (`crates/enc-ffmpeg/src/remux.rs:543-557`), which is
/// not a dependency of this workspace.
fn media_duration_secs(path: &Path) -> Option<f64> {
    let input = ffmpeg::format::input(path).ok()?;
    let duration = input.duration();
    (duration > 0).then(|| duration as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE))
}

fn get_video_duration_secs(path: &Path) -> Result<f64, String> {
    media_duration_secs(path)
        .ok_or_else(|| format!("Could not determine video duration: {}", path.display()))
}

/// `full_timeline_for_segments` (`import.rs:311-330`).
fn full_timeline_for_segments(
    project_path: &Path,
    segments: &[MultipleSegment],
) -> Result<Vec<TimelineSegment>, String> {
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let duration =
                get_video_duration_secs(&project_path.join(segment.display.path.as_str()))?;
            Ok(TimelineSegment {
                recording_clip: index as u32,
                timescale: 1.0,
                start: 0.0,
                end: duration,
                name: None,
                speed_audio_mode: None,
                hide_cursor: None,
                voice_eq: None,
                volume: None,
            })
        })
        .collect()
}

/// `ensure_project_timeline` (`import.rs:366-390`).
fn ensure_project_timeline<'a>(
    config: &'a mut ProjectConfiguration,
    project_path: &Path,
    segments: &[MultipleSegment],
) -> Result<&'a mut TimelineConfiguration, String> {
    if config.timeline.is_none() {
        config.timeline = Some(TimelineConfiguration {
            segments: full_timeline_for_segments(project_path, segments)?,
            transitions: Vec::new(),
            zoom_segments: Vec::new(),
            scene_segments: Vec::new(),
            mask_segments: Vec::new(),
            text_segments: Vec::new(),
            caption_segments: Vec::new(),
            keyboard_segments: Vec::new(),
            audio_segments: Vec::new(),
            camera3d_segments: Vec::new(),
            video: Default::default(),
            style_segments: Vec::new(),
            image_segments: Vec::new(),
            shape_segments: Vec::new(),
        });
    }

    config
        .timeline
        .as_mut()
        .ok_or_else(|| "Failed to prepare project timeline".to_string())
}

/// `add_clip_configs` (`import.rs:392-412`).
fn add_clip_configs(
    config: &mut ProjectConfiguration,
    base_index: u32,
    segments: &[MultipleSegment],
) {
    for (offset, segment) in segments.iter().enumerate() {
        let index = base_index + offset as u32;
        let offsets = segment.calculate_audio_offsets();

        if let Some(existing) = config.clips.iter_mut().find(|clip| clip.index == index) {
            existing.offsets = offsets;
            existing.offsets_auto_calculated = true;
        } else {
            config.clips.push(ClipConfiguration {
                index,
                offsets,
                offsets_auto_calculated: true,
            });
        }
    }
}

/// `unique_segment_dir` (`import.rs:414-435`).
fn unique_segment_dir(project_path: &Path, index: u32) -> Result<(PathBuf, String), String> {
    let content = project_path.join("content");
    let segments_root = content.join("segments");
    for directory in [&content, &segments_root] {
        match std::fs::create_dir(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if !std::fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
                    return Err("Imported segment parent must be a directory".to_string());
                }
            }
            Err(error) => {
                return Err(format!(
                    "Failed to create imported segment directory: {error}"
                ));
            }
        }
    }

    let mut counter = 0;
    loop {
        let name = if counter == 0 {
            format!("segment-{index}")
        } else {
            format!("segment-{index}-import-{counter}")
        };
        let path = segments_root.join(&name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok((path, format!("content/segments/{name}"))),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => counter += 1,
            Err(error) => {
                return Err(format!(
                    "Failed to create imported segment directory: {error}"
                ));
            }
        }
    }
}

/// `sanitize_filename` (`import.rs:125-132`).
fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect()
}

/// `relative_file_extension` (`import.rs:437-444`).
fn relative_file_extension(path: &str, fallback: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// `relative_file_name` (`import.rs:446-453`).
fn relative_file_name(path: &str, fallback: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// `unique_file_name` (`import.rs:455-492`).
fn unique_file_name(dir: &Path, preferred: &str) -> String {
    let sanitized = sanitize_filename(preferred);
    let sanitized = if sanitized.is_empty() {
        "file".to_string()
    } else {
        sanitized
    };

    let path = Path::new(&sanitized);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or("file")
        .to_string();
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string());

    let mut counter = 0;
    loop {
        let candidate = if counter == 0 {
            sanitized.clone()
        } else if let Some(extension) = &extension {
            format!("{stem}-{counter}.{extension}")
        } else {
            format!("{stem}-{counter}")
        };

        if !dir.join(&candidate).exists() {
            return candidate;
        }

        counter += 1;
    }
}

/// `copy_file_to_relative_path` (`import.rs:494-509`).
fn copy_file_to_relative(
    source_path: &Path,
    target_project_path: &Path,
    target_relative_path: &str,
) -> Result<(), String> {
    let target_path = target_project_path.join(target_relative_path);

    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create import directory: {e}"))?;
    }

    std::fs::copy(source_path, &target_path)
        .map(|_| ())
        .map_err(|e| format!("Failed to copy {}: {e}", source_path.display()))
}

/// `probe_video_can_decode` (`crates/enc-ffmpeg/src/remux.rs:322-390`), the
/// same lean transcription `crate::import` carries.
fn probe_video_can_decode(path: &Path) -> Result<bool, String> {
    let input = ffmpeg::format::input(path).map_err(|e| format!("Failed to open file: {e}"))?;

    let input_stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .ok_or_else(|| "No video stream found".to_string())?;

    let decoder_ctx = ffmpeg::codec::context::Context::from_parameters(input_stream.parameters())
        .map_err(|e| format!("Failed to create decoder context: {e}"))?;
    let mut decoder = decoder_ctx
        .decoder()
        .video()
        .map_err(|e| format!("Failed to create video decoder: {e}"))?;

    let stream_index = input_stream.index();
    let mut input =
        ffmpeg::format::input(path).map_err(|e| format!("Failed to reopen file: {e}"))?;

    let mut frame = ffmpeg::frame::Video::empty();
    let mut packets_tried = 0;
    const MAX_PACKETS: usize = 100;

    for (stream, packet) in input.packets() {
        if stream.index() != stream_index {
            continue;
        }

        packets_tried += 1;

        if let Err(e) = decoder.send_packet(&packet) {
            if packets_tried >= MAX_PACKETS {
                return Err(format!(
                    "Failed to send packet after {packets_tried} attempts: {e}"
                ));
            }
            continue;
        }

        match decoder.receive_frame(&mut frame) {
            Ok(()) => return Ok(true),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => continue,
            Err(ffmpeg::Error::Eof) => break,
            Err(e) => {
                if packets_tried >= MAX_PACKETS {
                    return Err(format!(
                        "Failed to decode frame after {packets_tried} packets: {e}"
                    ));
                }
                continue;
            }
        }
    }

    if let Err(e) = decoder.send_eof() {
        return Err(format!("Failed to send EOF: {e}"));
    }

    loop {
        match decoder.receive_frame(&mut frame) {
            Ok(()) => return Ok(true),
            Err(ffmpeg::Error::Eof) => break,
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => continue,
            Err(e) => return Err(format!("Failed to receive frame after EOF: {e}")),
        }
    }

    Ok(false)
}

/// `copy_video_meta` (`import.rs:511-552`).
fn copy_video_meta(
    source_project_path: &Path,
    target_project_path: &Path,
    source: &VideoMeta,
    target_relative_dir: &str,
    name: &str,
    required: bool,
) -> Result<Option<VideoMeta>, String> {
    let Some(source_path) = source_asset_path(
        source_project_path,
        source.path.as_str(),
        "video",
        VIDEO_IMPORT_EXTENSIONS,
    )?
    else {
        if required {
            return Err(t!(
                "Missing video file: {path}",
                path = source_project_path.join(source.path.as_str()).display()
            ));
        }
        return Ok(None);
    };

    let can_decode = probe_video_can_decode(&source_path).map_err(|e| {
        t!(
            "Cannot decode video {path}: {error}",
            path = source_path.display(),
            error = e
        )
    })?;
    if !can_decode {
        if required {
            return Err(t!(
                "Unsupported video file: {path}",
                path = source_path.display()
            ));
        }
        return Ok(None);
    }

    let extension = relative_file_extension(source.path.as_str(), "mp4");
    let target_relative_path = format!("{target_relative_dir}/{name}.{extension}");
    copy_file_to_relative(&source_path, target_project_path, &target_relative_path)?;

    let mut copied = source.clone();
    copied.path = target_relative_path.as_str().into();
    Ok(Some(copied))
}

/// `copy_audio_meta` (`import.rs:554-579`).
fn copy_audio_meta(
    source_project_path: &Path,
    target_project_path: &Path,
    source: &AudioMeta,
    target_relative_dir: &str,
    name: &str,
) -> Result<Option<AudioMeta>, String> {
    let Some(source_path) = source_asset_path(
        source_project_path,
        source.path.as_str(),
        "audio",
        AUDIO_IMPORT_EXTENSIONS,
    )?
    else {
        return Ok(None);
    };

    let extension = relative_file_extension(source.path.as_str(), "ogg");
    let target_relative_path = format!("{target_relative_dir}/{name}.{extension}");
    copy_file_to_relative(&source_path, target_project_path, &target_relative_path)?;

    let mut copied = source.clone();
    copied.path = target_relative_path.as_str().into();
    Ok(Some(copied))
}

/// `copy_keyboard_path` (`import.rs:581-638`): the metadata's own path when
/// it names one, else the two conventional file names next to the display
/// track.
fn copy_keyboard_path(
    source_meta: &RecordingMeta,
    source_segment: &MultipleSegment,
    target_project_path: &Path,
    target_relative_dir: &str,
) -> Result<Option<String>, String> {
    if let Some(source_relative_path) = &source_segment.keyboard {
        let file_name = relative_file_name(
            source_relative_path.as_str(),
            frameever_project::KEYBOARD_EVENTS_FILE_NAME,
        );
        let Some(source_path) = source_asset_path(
            &source_meta.project_path,
            source_relative_path.as_str(),
            "keyboard events",
            KEYBOARD_IMPORT_EXTENSIONS,
        )?
        else {
            return Ok(None);
        };

        let target_relative_path =
            format!("{target_relative_dir}/{}", sanitize_filename(&file_name));
        copy_file_to_relative(&source_path, target_project_path, &target_relative_path)?;

        return Ok(Some(target_relative_path));
    }

    let Some(display_dir) = source_segment.display.path.parent() else {
        return Ok(None);
    };

    for file_name in [
        frameever_project::KEYBOARD_EVENTS_FILE_NAME,
        frameever_project::LEGACY_KEYBOARD_EVENTS_FILE_NAME,
    ] {
        let source_relative_path = display_dir.join(file_name);
        let Some(source_path) = source_asset_path(
            &source_meta.project_path,
            source_relative_path.as_str(),
            "keyboard events",
            KEYBOARD_IMPORT_EXTENSIONS,
        )?
        else {
            continue;
        };

        let target_relative_path =
            format!("{target_relative_dir}/{}", sanitize_filename(file_name));
        copy_file_to_relative(&source_path, target_project_path, &target_relative_path)?;

        return Ok(Some(target_relative_path));
    }

    Ok(None)
}

/// `normalize_cursors_to_correct` (`import.rs:640-662`).
fn normalize_cursors_to_correct(cursors: &mut Cursors) -> &mut HashMap<String, CursorMeta> {
    if let Cursors::Old(old) = cursors {
        let converted = old
            .iter()
            .map(|(id, path)| {
                (
                    id.clone(),
                    CursorMeta {
                        image_path: path.as_str().into(),
                        hotspot: XY::new(0.0, 0.0),
                        shape: None,
                    },
                )
            })
            .collect();
        *cursors = Cursors::Correct(converted);
    }

    match cursors {
        Cursors::Correct(map) => map,
        Cursors::Old(_) => unreachable!(),
    }
}

/// `unique_cursor_id` (`import.rs:664-687`).
fn unique_cursor_id(
    cursors: &HashMap<String, CursorMeta>,
    import_token: &str,
    source_id: &str,
) -> String {
    let source_id = if source_id.is_empty() {
        "cursor"
    } else {
        source_id
    };
    let base = format!("{import_token}-{source_id}");
    if !cursors.contains_key(&base) {
        return base;
    }

    let mut counter = 1;
    loop {
        let candidate = format!("{base}-{counter}");
        if !cursors.contains_key(&candidate) {
            return candidate;
        }
        counter += 1;
    }
}

/// `copy_source_cursor_images` (`import.rs:689-780`).
fn copy_source_cursor_images(
    source_meta: &RecordingMeta,
    source_cursors: &Cursors,
    target_project_path: &Path,
    target_cursors: &mut Cursors,
    import_token: &str,
) -> Result<HashMap<String, String>, String> {
    let target_cursor_dir = target_project_path.join("content").join("cursors");
    std::fs::create_dir_all(&target_cursor_dir)
        .map_err(|e| format!("Failed to create cursor directory: {e}"))?;

    let target_cursors = normalize_cursors_to_correct(target_cursors);
    let mut id_map = HashMap::new();

    // The `Old` arm's values are bare path strings; normalising a copy of the
    // source map first collapses the Tauri version's two near-identical loops
    // (`import.rs:703-777`) into one -- and sidesteps `CursorMeta::shape`'s
    // type, whose crate is not a dependency of this workspace.
    let mut source_cursors = source_cursors.clone();
    let source_map = normalize_cursors_to_correct(&mut source_cursors);

    for (source_id, cursor) in source_map.iter() {
        let source_relative = normalized_relative(cursor.image_path.as_str(), "cursor image")?;
        let Some(source_path) = source_asset_path(
            &source_meta.project_path,
            &source_relative,
            "cursor image",
            IMAGE_IMPORT_EXTENSIONS,
        )?
        else {
            continue;
        };

        let new_id = unique_cursor_id(target_cursors, import_token, source_id);
        let source_file_name = relative_file_name(&source_relative, "cursor.png");
        let target_file_name =
            unique_file_name(&target_cursor_dir, &format!("{new_id}-{source_file_name}"));
        let target_relative_path = format!("content/cursors/{target_file_name}");

        copy_file_to_relative(&source_path, target_project_path, &target_relative_path)?;

        target_cursors.insert(
            new_id.clone(),
            CursorMeta {
                image_path: target_relative_path.as_str().into(),
                hotspot: cursor.hotspot,
                shape: cursor.shape,
            },
        );
        id_map.insert(source_id.clone(), new_id);
    }

    Ok(id_map)
}

/// `copy_cursor_events_path` (`import.rs:782-839`): the events file follows
/// its images, with every cursor id remapped to its imported name.
fn copy_cursor_events_path(
    source_meta: &RecordingMeta,
    source_relative_path: &str,
    target_project_path: &Path,
    target_relative_dir: &str,
    cursor_id_map: &HashMap<String, String>,
) -> Result<Option<String>, String> {
    let Some(source_path) = source_asset_path(
        &source_meta.project_path,
        source_relative_path,
        "cursor events",
        CURSOR_EVENTS_IMPORT_EXTENSIONS,
    )?
    else {
        return Ok(None);
    };

    let target_relative_path = format!("{target_relative_dir}/cursor.json");
    let target_path = target_project_path.join(&target_relative_path);
    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create cursor event directory: {e}"))?;
    }

    if cursor_id_map.is_empty() {
        std::fs::copy(&source_path, &target_path)
            .map(|_| ())
            .map_err(|e| format!("Failed to copy cursor events: {e}"))?;
        return Ok(Some(target_relative_path));
    }

    match CursorEvents::load_from_file(&source_path) {
        Ok(mut events) => {
            for event in &mut events.moves {
                if let Some(new_id) = cursor_id_map.get(&event.cursor_id) {
                    event.cursor_id = new_id.clone();
                }
            }
            for event in &mut events.clicks {
                if let Some(new_id) = cursor_id_map.get(&event.cursor_id) {
                    event.cursor_id = new_id.clone();
                }
            }

            let file = std::fs::File::create(&target_path)
                .map_err(|e| format!("Failed to create cursor event file: {e}"))?;
            serde_json::to_writer_pretty(file, &events)
                .map_err(|e| format!("Failed to write cursor event file: {e}"))?;
        }
        Err(_) => {
            std::fs::copy(&source_path, &target_path)
                .map(|_| ())
                .map_err(|e| format!("Failed to copy cursor events: {e}"))?;
        }
    }

    Ok(Some(target_relative_path))
}

/// `single_segment_to_multiple` (`import.rs:841-851`).
fn single_segment_to_multiple(segment: &frameever_project::SingleSegment) -> MultipleSegment {
    MultipleSegment {
        display: segment.display.clone(),
        camera: segment.camera.clone(),
        mic: segment.audio.clone(),
        system_audio: None,
        cursor: segment.cursor.clone(),
        keyboard: None,
        display_notch: None,
        cursor_shape_version: None,
    }
}

/// `studio_segments_for_import` (`import.rs:853-860`).
fn studio_segments_for_import(studio_meta: &StudioRecordingMeta) -> Vec<MultipleSegment> {
    match studio_meta {
        StudioRecordingMeta::SingleSegment { segment } => {
            vec![single_segment_to_multiple(segment)]
        }
        StudioRecordingMeta::MultipleSegments { inner } => inner.segments.clone(),
    }
}

/// `full_timeline_for_source_segments` (`import.rs:345-364`).
fn full_timeline_for_source_segments(
    source_meta: &RecordingMeta,
    segments: &[MultipleSegment],
) -> Result<Vec<TimelineSegment>, String> {
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            let duration = get_source_video_duration_secs(source_meta, &segment.display)?;
            Ok(TimelineSegment {
                recording_clip: index as u32,
                timescale: 1.0,
                start: 0.0,
                end: duration,
                name: None,
                speed_audio_mode: None,
                hide_cursor: None,
                voice_eq: None,
                volume: None,
            })
        })
        .collect()
}

/// `get_source_video_duration_secs` (`import.rs:332-343`).
fn get_source_video_duration_secs(
    source_meta: &RecordingMeta,
    video: &VideoMeta,
) -> Result<f64, String> {
    let source_path = source_asset_path(
        &source_meta.project_path,
        video.path.as_str(),
        "video",
        VIDEO_IMPORT_EXTENSIONS,
    )?
    .ok_or_else(|| {
        t!(
            "Missing video file: {path}",
            path = source_meta.project_path.join(video.path.as_str()).display()
        )
    })?;
    get_video_duration_secs(&source_path)
}

fn held_tail_survives_reload(
    meta: &RecordingMeta,
    segment: &MultipleSegment,
    duration: f64,
    end: f64,
) -> Result<bool, String> {
    let Some(clock) = segment.latest_start_time() else {
        return Ok(false);
    };
    for audio in [segment.mic.as_ref(), segment.system_audio.as_ref()]
        .into_iter()
        .flatten()
    {
        if let Some(start) = audio.start_time
            && end <= duration + (start - clock) + frameever_project::MAX_CLIP_OVERRUN_SECS
            && source_asset_path(
                &meta.project_path,
                audio.path.as_str(),
                "audio",
                AUDIO_IMPORT_EXTENSIONS,
            )?
            .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn require_held_tail_media(
    meta: &RecordingMeta,
    segment: &MultipleSegment,
    duration: f64,
    end: f64,
) -> Result<(), String> {
    if end <= duration + frameever_project::MAX_CLIP_OVERRUN_SECS
        || held_tail_survives_reload(meta, segment, duration, end)?
    {
        return Ok(());
    }
    Err(t!("Source FrameEver project has no importable recording segments").to_string())
}

fn source_timeline_segments_for_import(
    source_meta: &RecordingMeta,
    studio: &StudioRecordingMeta,
    source_segments: &[MultipleSegment],
    config: &mut ProjectConfiguration,
) -> Result<Vec<TimelineSegment>, String> {
    let mut durations = vec![0.0; source_segments.len()];
    if let Some(timeline) = &config.timeline {
        for clip in &timeline.segments {
            let index = clip.recording_clip as usize;
            if let Some(segment) = source_segments.get(index)
                && durations[index] == 0.0
            {
                durations[index] = get_source_video_duration_secs(source_meta, &segment.display)?;
            }
        }
    }
    frameever_project::migrate_late_audio_alignment(config, studio, || {
        for (duration, segment) in durations.iter_mut().zip(source_segments) {
            if *duration == 0.0 {
                *duration =
                    get_source_video_duration_secs(source_meta, &segment.display).unwrap_or(0.0);
            }
        }
        durations.clone()
    });
    if config.clips.is_empty() && source_segments.iter().any(MultipleSegment::has_late_audio) {
        config.clips =
            frameever_editor::initial_clip_configuration(&source_meta.project_path, studio);
    }
    let Some(timeline) = config.timeline.take() else {
        return full_timeline_for_source_segments(source_meta, source_segments);
    };

    if timeline.segments.is_empty() {
        return full_timeline_for_source_segments(source_meta, source_segments);
    }

    let limits = frameever_project::late_audio_trim_limits(studio, &durations);
    let mut imported_segments = Vec::new();

    for segment in timeline.segments {
        let source_index = segment.recording_clip;
        let index = source_index as usize;
        let Some(&max_duration) = limits.get(index) else {
            continue;
        };

        if max_duration <= 0.0 {
            continue;
        }

        let raw_start = if segment.start.is_finite() {
            segment.start
        } else {
            0.0
        };
        let raw_end = if segment.end.is_finite() {
            segment.end
        } else {
            max_duration
        };
        let start = raw_start.clamp(0.0, max_duration);
        let end = raw_end.clamp(start, max_duration);
        if end <= start {
            continue;
        }
        require_held_tail_media(source_meta, &source_segments[index], durations[index], end)?;

        imported_segments.push(TimelineSegment {
            recording_clip: source_index,
            timescale: if segment.timescale.is_finite() && segment.timescale > 0.0 {
                segment.timescale
            } else {
                1.0
            },
            start,
            end,
            name: segment.name,
            speed_audio_mode: segment.speed_audio_mode,
            hide_cursor: segment.hide_cursor,
            voice_eq: segment.voice_eq,
            volume: segment.volume,
        });
    }

    if imported_segments.is_empty() {
        full_timeline_for_source_segments(source_meta, source_segments)
    } else {
        Ok(imported_segments)
    }
}

/// `copy_source_segment` (`import.rs:933-1027`).
fn copy_source_segment(
    source_meta: &RecordingMeta,
    source_segment: &MultipleSegment,
    target_project_path: &Path,
    target_relative_dir: &str,
    cursor_id_map: &HashMap<String, String>,
) -> Result<MultipleSegment, String> {
    let source_cursor_shape_version = source_meta.studio_meta().map_or(0, |studio| {
        studio.segment_cursor_shape_version(source_segment)
    });
    let display = copy_video_meta(
        &source_meta.project_path,
        target_project_path,
        &source_segment.display,
        target_relative_dir,
        "display",
        true,
    )?
    .ok_or_else(|| "Missing display video".to_string())?;

    let camera = source_segment
        .camera
        .as_ref()
        .map(|camera| {
            copy_video_meta(
                &source_meta.project_path,
                target_project_path,
                camera,
                target_relative_dir,
                "camera",
                false,
            )
        })
        .transpose()?
        .flatten();

    let mic = source_segment
        .mic
        .as_ref()
        .map(|mic| {
            copy_audio_meta(
                &source_meta.project_path,
                target_project_path,
                mic,
                target_relative_dir,
                "mic",
            )
        })
        .transpose()?
        .flatten();

    let system_audio = source_segment
        .system_audio
        .as_ref()
        .map(|system_audio| {
            copy_audio_meta(
                &source_meta.project_path,
                target_project_path,
                system_audio,
                target_relative_dir,
                "system-audio",
            )
        })
        .transpose()?
        .flatten();

    let cursor = source_segment
        .cursor
        .as_ref()
        .map(|cursor| {
            copy_cursor_events_path(
                source_meta,
                cursor.as_str(),
                target_project_path,
                target_relative_dir,
                cursor_id_map,
            )
        })
        .transpose()?
        .flatten();

    let keyboard = copy_keyboard_path(
        source_meta,
        source_segment,
        target_project_path,
        target_relative_dir,
    )?;
    if let Some(input) = source_segment
        .input_events_path(source_meta)
        .filter(|path| path.is_file())
    {
        copy_file_to_relative(
            &input,
            target_project_path,
            &format!(
                "{target_relative_dir}/{}",
                frameever_project::input_display::INPUT_EVENTS_FILE_NAME
            ),
        )?;
    }

    Ok(MultipleSegment {
        display,
        camera,
        mic,
        system_audio,
        cursor: cursor.map(|path| path.as_str().into()),
        keyboard: keyboard.map(|path| path.as_str().into()),
        display_notch: source_segment.display_notch,
        cursor_shape_version: Some(source_cursor_shape_version),
    })
}

pub(crate) fn append_cap_project_to_editor(
    target_project_path: &Path,
    source_path: &Path,
) -> Result<usize, String> {
    append_cap_project_with(target_project_path, source_path, ImportDestination::Main)
}

pub(crate) fn append_cap_project_with(
    target_project_path: &Path,
    source_path: &Path,
    destination: ImportDestination,
) -> Result<usize, String> {
    if same_project_path(target_project_path, source_path) {
        return Err(t!("Cannot import a recording into itself").to_string());
    }
    if !is_cap_project_path(source_path) {
        return Err(t!("Select a FrameEver project folder").to_string());
    }

    let source_meta = RecordingMeta::load_for_project(source_path)
        .map_err(|e| t!("Failed to load source project metadata: {error}", error = e))?;

    let RecordingMetaInner::Studio(source_studio_meta) = &source_meta.inner else {
        return Err(t!("Instant recordings can't be imported into a project yet").to_string());
    };
    match source_studio_meta.status() {
        StudioRecordingStatus::InProgress => {
            return Err(t!("Source FrameEver project is still recording").to_string());
        }
        StudioRecordingStatus::Failed { error } => {
            return Err(t!(
                "Source FrameEver project failed: {error}",
                error = error
            ));
        }
        StudioRecordingStatus::Complete | StudioRecordingStatus::NeedsRemux => {}
    }

    let target_audio_only = RecordingMeta::load_for_project(target_project_path)
        .ok()
        .and_then(|meta| meta.studio_meta().map(|studio| studio.is_audio_only()))
        .unwrap_or(false);
    if source_studio_meta.is_audio_only() != target_audio_only {
        return Err(
            t!("Audio only recordings and video clips can't be combined in one project.")
                .to_string(),
        );
    }

    let source_segments = studio_segments_for_import(source_studio_meta);
    if source_segments.is_empty() {
        return Err(t!("Source FrameEver project has no recording segments").to_string());
    }
    let source_blank = source_studio_meta.is_blank();
    if source_blank && source_segments.len() < 2 {
        return Err(t!("This blank project has no recordings to import").to_string());
    }

    let mut source_config =
        ProjectConfiguration::load_read_only(&source_meta.project_path).unwrap_or_default();
    let mut source_timeline = source_timeline_segments_for_import(
        &source_meta,
        source_studio_meta,
        &source_segments,
        &mut source_config,
    )?;
    let source_cursors = match source_studio_meta.as_ref() {
        StudioRecordingMeta::MultipleSegments { inner } => Some(inner.cursors.clone()),
        StudioRecordingMeta::SingleSegment { .. } => None,
    };

    let mut target_meta = RecordingMeta::load_for_project(target_project_path)
        .map_err(|e| t!("Failed to load target project metadata: {error}", error = e))?;
    let mut config = ProjectConfiguration::load(target_project_path).unwrap_or_default();
    let existing_segments = {
        let inner = ensure_multiple_segments(&mut target_meta)?;
        inner.status = Some(StudioRecordingStatus::Complete);
        inner.segments.clone()
    };
    ensure_project_timeline(&mut config, target_project_path, &existing_segments)?;
    let placeholder = if destination == ImportDestination::Main {
        replace_untouched_canvas(&mut config, ensure_multiple_segments(&mut target_meta)?)
    } else {
        None
    };

    let (base_index, copied_segments, source_to_target_index) = {
        let inner = ensure_multiple_segments(&mut target_meta)?;
        inner.status = Some(StudioRecordingStatus::Complete);
        let base_index = inner.segments.len() as u32;
        // A uuid in the Tauri binary; only uniqueness matters.
        let import_token = format!(
            "import-{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|since| since.as_nanos())
                .unwrap_or_default()
        );
        let cursor_id_map = if let Some(source_cursors) = &source_cursors {
            copy_source_cursor_images(
                &source_meta,
                source_cursors,
                target_project_path,
                &mut inner.cursors,
                &import_token,
            )?
        } else {
            HashMap::new()
        };

        let mut copied_segments = Vec::new();
        let mut source_to_target_index = HashMap::new();

        for (source_index, source_segment) in source_segments.iter().enumerate() {
            if source_blank && source_index == 0 {
                continue;
            }
            let target_index = base_index + copied_segments.len() as u32;
            let (_, target_relative_dir) = unique_segment_dir(target_project_path, target_index)?;
            let copied_segment = copy_source_segment(
                &source_meta,
                source_segment,
                target_project_path,
                &target_relative_dir,
                &cursor_id_map,
            )?;

            inner.segments.push(copied_segment.clone());
            copied_segments.push(copied_segment);
            source_to_target_index.insert(source_index as u32, target_index);
        }

        (base_index, copied_segments, source_to_target_index)
    };

    if copied_segments.is_empty() {
        return Err(
            t!("Source FrameEver project has no importable recording segments").to_string(),
        );
    }

    add_clip_configs(&mut config, base_index, &copied_segments);
    if let StudioRecordingMeta::MultipleSegments { inner } = source_studio_meta.as_ref() {
        for (&source_index, &index) in &source_to_target_index {
            let source = &inner.segments[source_index as usize];
            let copied = &copied_segments[(index - base_index) as usize];
            if !source.has_late_audio() {
                continue;
            }
            let Some((old_start, new_start)) =
                source.latest_start_time().zip(copied.latest_start_time())
            else {
                continue;
            };
            let shift = old_start - new_start;
            let lost_audio = (source.mic.is_some() && copied.mic.is_none())
                || (source.system_audio.is_some() && copied.system_audio.is_none());
            if shift != 0.0 || lost_audio {
                let duration = get_source_video_duration_secs(&target_meta, &copied.display)?;
                for cut in source_timeline
                    .iter_mut()
                    .filter(|cut| cut.recording_clip == source_index)
                {
                    cut.start += shift;
                    cut.end += shift;
                    require_held_tail_media(&target_meta, copied, duration, cut.end)?;
                }
            }
            if let Some(saved) = source_config
                .clips
                .iter()
                .find(|clip| clip.index == source_index)
                && let Some(clip) = config.clips.iter_mut().find(|clip| clip.index == index)
            {
                if copied.mic.is_some() {
                    clip.offsets.mic = saved.offsets.mic - shift as f32;
                }
                if copied.system_audio.is_some() {
                    clip.offsets.system_audio = saved.offsets.system_audio - shift as f32;
                }
                clip.offsets_auto_calculated = saved.offsets_auto_calculated;
            }
        }
    }

    {
        let timeline =
            ensure_project_timeline(&mut config, target_project_path, &existing_segments)?;
        let mut video_at = match destination {
            ImportDestination::VideoTrack { start, .. } => start,
            ImportDestination::Main => 0.0,
        };
        for source_segment in source_timeline {
            let Some(target_index) = source_to_target_index.get(&source_segment.recording_clip)
            else {
                continue;
            };

            if let ImportDestination::VideoTrack { track, .. } = destination {
                let placed = timeline.video.add_clip(
                    track,
                    *target_index,
                    video_at,
                    source_segment.start,
                    source_segment.end,
                    source_segment.name,
                );
                video_at = placed.end();
                continue;
            }

            timeline.segments.push(TimelineSegment {
                recording_clip: *target_index,
                timescale: source_segment.timescale,
                start: source_segment.start,
                end: source_segment.end,
                name: source_segment.name,
                speed_audio_mode: source_segment.speed_audio_mode,
                hide_cursor: source_segment.hide_cursor,
                voice_eq: source_segment.voice_eq,
                volume: source_segment.volume,
            });
        }
    }

    target_meta.save_for_project().map_err(|e| {
        t!(
            "Failed to save project metadata: {error}",
            error = format!("{e:?}")
        )
    })?;
    config
        .write(target_project_path)
        .map_err(|e| t!("Failed to save project config: {error}", error = e))?;
    if let Some(placeholder) = placeholder {
        remove_blank_placeholder(target_project_path, &placeholder);
    }

    Ok(copied_segments.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[gpui::test]
    fn deleting_a_clip_ends_a_live_rename_first(cx: &mut gpui::TestAppContext) {
        for (renamed, deleted) in [(1, 0), (2, 1), (2, 2), (0, 2)] {
            let project = tempfile::tempdir().unwrap();
            let path = project.path().to_path_buf();
            let (editor, cx) =
                cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
            editor.update_in(cx, |editor, window, cx| {
                editor.project.timeline = Some(
                    serde_json::from_value(serde_json::json!({
                        "segments": [
                            {"recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 2.0},
                            {"recordingSegment": 0, "timescale": 1.0, "start": 2.0, "end": 4.0},
                            {"recordingSegment": 0, "timescale": 1.0, "start": 4.0, "end": 6.0}
                        ],
                        "zoomSegments": []
                    }))
                    .unwrap(),
                );
                editor.history.record(&editor.project);
                editor.start_clip_rename(renamed, window, cx);
                assert_eq!(editor.clips.editing, Some(renamed));
                let input = editor.clips.rename_input.clone().unwrap();
                input.update(cx, |input, cx| input.set_text("Intro".to_string(), cx));
                editor.delete_clip(deleted, window, cx);
                assert_eq!(
                    editor.clips.editing, None,
                    "rename of clip {renamed} still live after deleting clip {deleted}"
                );
            });
            drop(project);
        }
    }

    #[test]
    fn split_thumbnails_use_requested_time_inside_keyframe_interval() {
        let fixture = ImportFixture::new(include_bytes!("../test-data/clip-thumbnail-gop.mp4"));
        for (time, expected_channel) in [(0.0, 2), (1.5, 1), (2.5, 0), (3.0, 0)] {
            let thumbnail = decode_thumbnail_frame(&fixture.source, time).unwrap();
            let data = thumbnail.as_bytes(0).unwrap();
            let pixel = &data[..4];
            assert!(
                pixel[expected_channel] > 100,
                "requested {time}s, got {pixel:?}"
            );
            for (channel, value) in pixel[..3].iter().enumerate() {
                if channel != expected_channel {
                    assert!(*value < 20, "requested {time}s, got {pixel:?}");
                }
            }
        }
    }

    #[test]
    fn long_gop_thumbnails_reach_requested_time_and_preserve_eof_fallback() {
        let fixture =
            ImportFixture::new(include_bytes!("../test-data/clip-thumbnail-long-gop.mp4"));
        for time in [8.5, 10.0, 11.0] {
            let thumbnail = decode_thumbnail_frame(&fixture.source, time).unwrap();
            let data = thumbnail.as_bytes(0).unwrap();
            let pixel = &data[..4];
            assert!(
                pixel[0] > 100 && pixel[1] < 20 && pixel[2] < 20,
                "requested {time}s, got {pixel:?}"
            );
        }
    }

    #[test]
    fn exhausted_decode_budget_does_not_return_partial_thumbnail() {
        let fixture =
            ImportFixture::new(include_bytes!("../test-data/clip-thumbnail-long-gop.mp4"));
        for (packet_limit, timeout, expected_error) in [
            (240, std::time::Duration::from_secs(2), "packet budget"),
            (
                SEEK_DECODE_PACKET_LIMIT,
                std::time::Duration::ZERO,
                "time budget",
            ),
        ] {
            let result =
                decode_thumbnail_frame_with_budget(&fixture.source, 8.5, packet_limit, timeout);
            assert!(result.unwrap_err().contains(expected_error));
        }
    }

    const MP4_WITHOUT_AUDIO: &[u8] = include_bytes!("../tests/fixtures/test-no-audio.mp4");
    const MP4_WITH_AUDIO: &[u8] = include_bytes!("../tests/fixtures/test-with-audio.mp4");

    struct ImportFixture {
        root: PathBuf,
        project: PathBuf,
        source: PathBuf,
        config: ProjectConfiguration,
        _imports: std::sync::MutexGuard<'static, ()>,
    }

    impl ImportFixture {
        fn new(source_bytes: &[u8]) -> Self {
            let imports = crate::import::IMPORT_TEST_LOCK.lock().unwrap();
            ffmpeg::init().unwrap();
            let root = std::env::temp_dir().join(format!(
                "frameever-editor-import-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir(&root).unwrap();
            let project = root.join("target.ever");
            let segment_dir = project.join("content/segments/segment-0");
            std::fs::create_dir_all(&segment_dir).unwrap();
            std::fs::write(segment_dir.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
            let source = root.join("source.mp4");
            std::fs::write(&source, source_bytes).unwrap();
            let recording_segment = MultipleSegment {
                display: VideoMeta {
                    path: "content/segments/segment-0/display.mp4".into(),
                    fps: 30,
                    start_time: Some(0.0),
                    device_id: None,
                },
                camera: None,
                mic: None,
                system_audio: None,
                cursor: None,
                keyboard: None,
                display_notch: None,
                cursor_shape_version: None,
            };
            RecordingMeta {
                project_path: project.clone(),
                platform: Some(frameever_project::Platform::default()),
                pretty_name: "Existing project".to_string(),
                inner: RecordingMetaInner::Studio(Box::new(
                    StudioRecordingMeta::MultipleSegments {
                        inner: MultipleSegments {
                            segments: vec![recording_segment.clone()],
                            cursors: Cursors::default(),
                            status: Some(StudioRecordingStatus::Complete),
                            cursor_shape_version: 0,
                            audio_only: false,
                            blank: false,
                        },
                    },
                )),
            }
            .save_for_project()
            .unwrap();
            let mut config = ProjectConfiguration::default();
            config.timeline = Some(timeline(vec![segment(0, 0.0, 0.5)]));
            add_clip_configs(&mut config, 0, &[recording_segment]);
            config.write(&project).unwrap();
            Self {
                root,
                project,
                source,
                config,
                _imports: imports,
            }
        }

        fn prepare(&self, cancelled: Arc<AtomicBool>) -> PreparedMp4Import {
            PreparedMp4Import::prepare(
                &self.project,
                &self.source,
                &self.config,
                cancelled,
                crate::import::InFlightImport::begin(),
                &|_| {},
            )
            .unwrap()
        }

        fn corrupt_last_packet(&self, kind: ffmpeg::media::Type) -> Vec<u8> {
            let mut input = ffmpeg::format::input(&self.source).unwrap();
            let stream_index = input.streams().best(kind).unwrap().index();
            let packet = input
                .packets()
                .filter(|(stream, _)| stream.index() == stream_index)
                .map(|(_, packet)| packet)
                .last()
                .unwrap();
            let start = usize::try_from(packet.position()).unwrap();
            let end = start.checked_add(packet.size()).unwrap();
            let mut bytes = std::fs::read(&self.source).unwrap();
            assert!(packet.size() > 0 && end <= bytes.len());
            bytes[start..end].fill(0xff);
            drop(input);
            std::fs::write(&self.source, &bytes).unwrap();
            bytes
        }

        fn project_bytes(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            (
                std::fs::read(self.project.join("recording-meta.json")).unwrap(),
                std::fs::read(self.project.join("project-config.json")).unwrap(),
                std::fs::read(self.project.join("content/segments/segment-0/display.mp4")).unwrap(),
            )
        }
    }

    impl Drop for ImportFixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }

    #[test]
    fn existing_recording_is_picked_as_a_folder_except_on_macos() {
        assert_eq!(
            existing_recording_picker(true),
            ExistingRecordingPicker::Package
        );
        assert_eq!(
            existing_recording_picker(false),
            ExistingRecordingPicker::Folder
        );
    }

    #[test]
    fn audio_only_and_video_projects_are_never_combined() {
        let target = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let audio_only = target.root.join("audio.ever");
        let audio_segment = audio_only.join("content/segments/segment-0");
        std::fs::create_dir_all(&audio_segment).unwrap();
        std::fs::write(audio_segment.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
        let mut meta = RecordingMeta::load_for_project(&target.project).unwrap();
        meta.project_path = audio_only.clone();
        let RecordingMetaInner::Studio(studio) = &mut meta.inner else {
            panic!("fixture is not a studio recording");
        };
        let StudioRecordingMeta::MultipleSegments { inner } = studio.as_mut() else {
            panic!("fixture is not multi-segment");
        };
        inner.audio_only = true;
        meta.save_for_project().unwrap();
        target.config.write(&audio_only).unwrap();
        let refused = t!("Audio only recordings and video clips can't be combined in one project.")
            .to_string();

        let video_before = target.project_bytes();
        assert_eq!(
            append_cap_project_to_editor(&target.project, &audio_only).unwrap_err(),
            refused
        );
        assert_eq!(target.project_bytes(), video_before);

        let audio_meta_before = std::fs::read(audio_only.join("recording-meta.json")).unwrap();
        assert_eq!(
            append_cap_project_to_editor(&audio_only, &target.project).unwrap_err(),
            refused
        );
        assert_eq!(
            std::fs::read(audio_only.join("recording-meta.json")).unwrap(),
            audio_meta_before
        );
    }

    #[test]
    fn picked_folder_imports_only_when_it_is_a_project() {
        let target = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let source = target.root.join("source.ever");
        let source_segment = source.join("content/segments/segment-0");
        std::fs::create_dir_all(&source_segment).unwrap();
        std::fs::write(source_segment.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
        std::fs::copy(
            target.project.join("recording-meta.json"),
            source.join("recording-meta.json"),
        )
        .unwrap();

        let plain_folder = target.root.join("Holiday photos");
        std::fs::create_dir(&plain_folder).unwrap();
        let before = target.project_bytes();
        let not_a_project = t!("Select a FrameEver project folder").to_string();
        for (picked, expected) in [
            (plain_folder.as_path(), not_a_project.clone()),
            (source_segment.as_path(), not_a_project.clone()),
            (target.root.as_path(), not_a_project.clone()),
            (
                target.project.as_path(),
                t!("Cannot import a recording into itself").to_string(),
            ),
        ] {
            assert_eq!(
                append_cap_project_to_editor(&target.project, picked).unwrap_err(),
                expected,
                "picked {}",
                picked.display()
            );
        }
        assert_eq!(target.project_bytes(), before);

        assert_eq!(
            append_cap_project_to_editor(&target.project, &source).unwrap(),
            1
        );
        let meta = RecordingMeta::load_for_project(&target.project).unwrap();
        let RecordingMetaInner::Studio(studio) = &meta.inner else {
            panic!("target stopped being a studio recording");
        };
        let StudioRecordingMeta::MultipleSegments { inner } = studio.as_ref() else {
            panic!("target is not multi-segment");
        };
        assert_eq!(inner.segments.len(), 2);
        assert!(meta.path(&inner.segments[1].display.path).is_file());
    }

    #[test]
    fn mp4_append_preserves_existing_media_and_edits_made_during_conversion() {
        for source in [MP4_WITHOUT_AUDIO, MP4_WITH_AUDIO] {
            let fixture = ImportFixture::new(source);
            let before = fixture.project_bytes();
            let prepared = fixture.prepare(Arc::new(AtomicBool::new(false)));
            let mut latest = fixture.config.clone();
            latest.background.padding = 37.0;
            latest.timeline.as_mut().unwrap().segments[0].name =
                Some("Edited during import".to_string());
            let result = prepared.commit(&latest).unwrap();
            let meta = RecordingMeta::load_for_project(&fixture.project).unwrap();
            let RecordingMetaInner::Studio(studio) = &meta.inner else {
                panic!("Expected Studio")
            };
            let StudioRecordingMeta::MultipleSegments { inner } = studio.as_ref() else {
                panic!("Expected multiple segments")
            };
            assert_eq!(inner.segments.len(), 2);
            let imported = &inner.segments[1];
            assert!(imported.camera.is_none() && imported.mic.is_none());
            assert_eq!(imported.system_audio.is_some(), source == MP4_WITH_AUDIO);
            assert!(
                frameever_enc_ffmpeg::remux::probe_video_can_decode(
                    &meta.path(&imported.display.path)
                )
                .unwrap()
            );
            if let Some(audio) = &imported.system_audio {
                let input = ffmpeg::format::input(&meta.path(&audio.path)).unwrap();
                assert!(input.streams().best(ffmpeg::media::Type::Audio).is_some());
                assert!(input.duration() > 0);
            }
            assert_eq!(std::fs::read(&fixture.source).unwrap(), source);
            assert_eq!(fixture.project_bytes().2, before.2);
            let timeline = result.timeline.as_ref().unwrap();
            assert_eq!(timeline.segments.len(), 2);
            assert_eq!(timeline.segments[1].recording_clip, 1);
            assert_eq!(timeline.segments[1].name.as_deref(), Some("source"));
            assert!(timeline.segments[1].end > 0.0);
            let mut without_append = result;
            let _ = without_append.timeline.as_mut().unwrap().segments.pop();
            without_append.clips.retain(|clip| clip.index != 1);
            assert_eq!(
                serde_json::to_value(without_append).unwrap(),
                serde_json::to_value(latest).unwrap()
            );
        }
    }

    #[test]
    fn mp4_publication_waits_for_capture_to_be_idle_and_uses_the_latest_edits() {
        let fixture = ImportFixture::new(MP4_WITH_AUDIO);
        let before = fixture.project_bytes();
        let mut pending = Some(fixture.prepare(Arc::new(AtomicBool::new(false))));
        for phase in [
            Phase::Starting,
            Phase::Recording { paused: false },
            Phase::Recording { paused: true },
            Phase::Stopping,
        ] {
            assert!(
                PreparedMp4Import::commit_if_idle(&mut pending, phase, &fixture.config)
                    .unwrap()
                    .is_none()
            );
            assert!(pending.is_some());
            assert_eq!(fixture.project_bytes(), before);
        }
        let mut latest = fixture.config.clone();
        latest.background.padding = 41.0;
        let config = PreparedMp4Import::commit_if_idle(&mut pending, Phase::Idle, &latest)
            .unwrap()
            .unwrap();
        assert!(pending.is_none());
        assert_eq!(config.background.padding, 41.0);
        assert_eq!(config.timeline.unwrap().segments.len(), 2);
        assert_eq!(fixture.project_bytes().2, before.2);
        let meta = RecordingMeta::load_for_project(&fixture.project).unwrap();
        let RecordingMetaInner::Studio(studio) = meta.inner else {
            panic!("Studio expected")
        };
        let StudioRecordingMeta::MultipleSegments { inner } = studio.as_ref() else {
            panic!("Multiple segments expected")
        };
        assert_eq!(inner.segments.len(), 2);
    }

    #[test]
    fn closing_while_mp4_publication_waits_keeps_the_original_project() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let before = fixture.project_bytes();
        let cancelled = Arc::new(AtomicBool::new(false));
        let prepared = fixture.prepare(cancelled.clone());
        let directory = prepared.directory.path.clone();
        let mut clips = ClipsState::default();
        clips.import_cancelled = Some(cancelled.clone());
        clips.prepared_mp4_import = Some(prepared);
        assert!(
            PreparedMp4Import::commit_if_idle(
                &mut clips.prepared_mp4_import,
                Phase::Recording { paused: false },
                &fixture.config
            )
            .unwrap()
            .is_none()
        );
        drop(clips);
        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(fixture.project_bytes(), before);
        assert!(!directory.exists());
    }

    #[test]
    fn corrupt_video_and_audio_tails_never_publish_an_import() {
        for kind in [ffmpeg::media::Type::Video, ffmpeg::media::Type::Audio] {
            let fixture = ImportFixture::new(MP4_WITH_AUDIO);
            let before = fixture.project_bytes();
            let source = fixture.corrupt_last_packet(kind);
            let result = PreparedMp4Import::prepare(
                &fixture.project,
                &fixture.source,
                &fixture.config,
                Arc::new(AtomicBool::new(false)),
                crate::import::InFlightImport::begin(),
                &|_| {},
            );
            assert!(result.is_err(), "corrupt {kind:?} was accepted");
            assert_eq!(fixture.project_bytes(), before);
            assert_eq!(std::fs::read(&fixture.source).unwrap(), source);
        }
    }

    #[test]
    fn unsupported_audio_is_not_imported_as_a_silent_clip() {
        let mut source = MP4_WITH_AUDIO.to_vec();
        let tag = source
            .windows(4)
            .position(|bytes| bytes == b"mp4a")
            .unwrap();
        source[tag..tag + 4].copy_from_slice(b"zzzz");
        let descriptor = source
            .windows(4)
            .position(|bytes| bytes == b"esds")
            .unwrap();
        source[descriptor..descriptor + 4].copy_from_slice(b"free");
        let fixture = ImportFixture::new(&source);
        let before = fixture.project_bytes();
        let input = ffmpeg::format::input(&fixture.source).unwrap();
        let audio = input
            .streams()
            .find(|stream| stream.parameters().medium() == ffmpeg::media::Type::Audio)
            .unwrap();
        assert_eq!(audio.parameters().id(), ffmpeg::codec::Id::None);
        drop(input);
        let result = PreparedMp4Import::prepare(
            &fixture.project,
            &fixture.source,
            &fixture.config,
            Arc::new(AtomicBool::new(false)),
            crate::import::InFlightImport::begin(),
            &|_| {},
        );
        assert!(result.is_err());
        assert_eq!(fixture.project_bytes(), before);
        assert_eq!(std::fs::read(&fixture.source).unwrap(), source);
    }

    #[test]
    fn dropping_editor_state_cancels_prepared_mp4_without_publishing() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let before = fixture.project_bytes();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut clips = ClipsState::default();
        clips.import_cancelled = Some(cancelled.clone());
        let prepared = fixture.prepare(cancelled.clone());
        let directory = prepared.directory.path.clone();
        drop(clips);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(prepared.commit(&fixture.config).is_err());
        assert_eq!(fixture.project_bytes(), before);
        assert_eq!(std::fs::read(&fixture.source).unwrap(), MP4_WITHOUT_AUDIO);
        assert!(!directory.exists());
    }

    #[test]
    fn invalid_mp4_import_preserves_existing_project() {
        let fixture = ImportFixture::new(b"not an MP4");
        let before = fixture.project_bytes();
        let result = PreparedMp4Import::prepare(
            &fixture.project,
            &fixture.source,
            &fixture.config,
            Arc::new(AtomicBool::new(false)),
            crate::import::InFlightImport::begin(),
            &|_| {},
        );
        assert!(result.is_err());
        assert_eq!(fixture.project_bytes(), before);
        assert_eq!(std::fs::read(&fixture.source).unwrap(), b"not an MP4");
        assert!(!fixture.project.join("content/segments/segment-1").exists());
    }

    #[test]
    fn failed_mp4_config_commit_restores_original_metadata_bytes() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let before = fixture.project_bytes();
        let prepared = fixture.prepare(Arc::new(AtomicBool::new(false)));
        let result = prepared.commit_with(&fixture.config, |_, _| {
            Err(std::io::Error::other(
                "injected project config write failure",
            ))
        });
        assert!(result.is_err());
        assert_eq!(fixture.project_bytes(), before);
        assert_eq!(std::fs::read(&fixture.source).unwrap(), MP4_WITHOUT_AUDIO);
    }

    #[test]
    fn mp4_import_refuses_metadata_changed_during_conversion() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let prepared = fixture.prepare(Arc::new(AtomicBool::new(false)));
        let mut meta = RecordingMeta::load_for_project(&fixture.project).unwrap();
        meta.pretty_name = "Changed by another operation".to_string();
        meta.save_for_project().unwrap();
        let changed = fixture.project_bytes();
        assert!(prepared.commit(&fixture.config).is_err());
        assert_eq!(fixture.project_bytes(), changed);
    }

    #[test]
    fn import_segment_allocation_never_recreates_a_deleted_project() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        std::fs::remove_dir_all(&fixture.project).unwrap();
        assert!(unique_segment_dir(&fixture.project, 1).is_err());
        assert!(!fixture.project.exists());
    }

    fn late_mic_source(target: &ImportFixture, mic_start: f64, camera: bool) -> PathBuf {
        let source = target.root.join("recordings").join("source.ever");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("display.mp4"),
            include_bytes!("../test-data/clip-thumbnail-long-gop.mp4"),
        )
        .unwrap();
        std::fs::write(source.join("mic.m4a"), MP4_WITH_AUDIO).unwrap();
        let mut metadata = serde_json::json!({
            "pretty_name": "Late microphone",
            "segments": [{
                "display": {"path": "display.mp4", "fps": 30, "start_time": 0.0},
                "mic": {"path": "mic.m4a", "start_time": mic_start, "device_id": "mic"}
            }],
            "status": {"status": "Complete"}
        });
        if camera {
            metadata["segments"][0]["camera"] = serde_json::json!({
                "path": "display.mp4", "fps": 30, "start_time": 0.0, "device_id": "camera"
            });
        }
        std::fs::write(source.join("recording-meta.json"), metadata.to_string()).unwrap();
        source
    }

    #[test]
    fn importing_a_late_mic_without_saved_clips_uses_the_source_calibration() {
        let target = ImportFixture::new(MP4_WITH_AUDIO);
        let source = late_mic_source(&target, 1.5, true);
        let mut store = frameever_audio::CalibrationStore::new();
        store.update_calibration(&frameever_audio::DeviceSyncCalibration {
            camera_id: "camera".into(),
            microphone_id: "mic".into(),
            measured_offset_secs: 0.125,
            confidence: 1.0,
            measurement_count: 1,
        });
        store.save(&target.root).unwrap();
        let mut config = target.config.clone();
        config.clip_alignment_version = 0;
        config.clips.clear();
        config.write(&source).unwrap();

        append_cap_project_to_editor(&target.project, &source).unwrap();

        let imported = ProjectConfiguration::load(&target.project).unwrap();
        assert_eq!(imported.clips[1].offsets.mic, -1.375);
        assert!(imported.clips[1].offsets_auto_calculated);
        assert!(
            ProjectConfiguration::load(&source)
                .unwrap()
                .clips
                .is_empty()
        );
    }

    #[test]
    fn importing_a_late_mic_keeps_the_edit_when_a_missing_camera_set_the_start() {
        let target = ImportFixture::new(MP4_WITH_AUDIO);
        let source = late_mic_source(&target, 2.0, true);
        let path = source.join("recording-meta.json");
        let mut meta: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        meta["segments"][0]["camera"]["path"] = "missing.mp4".into();
        meta["segments"][0]["camera"]["start_time"] = 0.5.into();
        std::fs::write(path, meta.to_string()).unwrap();
        let mut config = target.config.clone();
        config.clip_alignment_version = 0;
        config.write(&source).unwrap();

        append_cap_project_to_editor(&target.project, &source).unwrap();

        let imported = ProjectConfiguration::load(&target.project).unwrap();
        assert_eq!(imported.clips[1].offsets.mic, -2.0);
        let cut = &imported.timeline.as_ref().unwrap().segments[1];
        assert_eq!((cut.start, cut.end), (2.0, 2.5));
    }

    #[test]
    fn importing_a_late_mic_refuses_a_held_tail_that_would_collapse_on_reload() {
        let target = ImportFixture::new(MP4_WITH_AUDIO);
        let source = late_mic_source(&target, 90.0, false);
        std::fs::remove_file(source.join("mic.m4a")).unwrap();
        let mut config = target.config.clone();
        config.clip_alignment_version = 0;
        config.timeline = Some(timeline(vec![segment(0, 8.0, 10.0)]));
        config.write(&source).unwrap();
        let before = target.project_bytes();

        append_cap_project_to_editor(&target.project, &source).unwrap_err();

        assert_eq!(target.project_bytes(), before);
        assert_eq!(
            std::fs::read_dir(target.project.join("content/segments"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn importing_a_late_mic_project_keeps_its_edits_before_and_after_first_open() {
        let target = ImportFixture::new(MP4_WITH_AUDIO);
        let source = late_mic_source(&target, 1.5, false);
        let mut config = target.config.clone();
        config.clip_alignment_version = 0;
        config.clips[0].offsets.mic = 0.25;
        config.clips[0].offsets_auto_calculated = false;
        config.timeline = Some(timeline(vec![segment(0, 0.0, 2.0), segment(0, 9.0, 10.0)]));
        let path = source.join("project-config.json");
        let mut legacy = serde_json::to_value(&config).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("clipAlignmentVersion");
        legacy.as_object_mut().unwrap().remove("screenMotionBlur");
        let original = legacy.to_string();
        std::fs::write(&path, &original).unwrap();

        append_cap_project_to_editor(&target.project, &source).unwrap();
        let after_import = std::fs::read_to_string(&path).unwrap();
        let meta = RecordingMeta::load_for_project(&source).unwrap();
        assert!(frameever_project::migrate_late_audio_alignment(
            &mut config,
            meta.studio_meta().unwrap(),
            || vec![10.0],
        ));
        config.write(&source).unwrap();
        append_cap_project_to_editor(&target.project, &source).unwrap();

        let imported = ProjectConfiguration::load(&target.project).unwrap();
        let timeline = imported.timeline.unwrap();
        assert_eq!(timeline.segments.len(), 5);
        for (i, pair) in timeline.segments[1..].chunks_exact(2).enumerate() {
            assert_eq!(pair[0].recording_clip, i as u32 + 1);
            assert_eq!((pair[0].start, pair[0].end), (1.5, 3.5));
            assert_eq!((pair[1].start, pair[1].end), (10.5, 11.5));
            assert_eq!(imported.clips[i + 1].offsets.mic, -1.25);
            assert!(!imported.clips[i + 1].offsets_auto_calculated);
        }
        assert_eq!(after_import, original);
    }

    fn segment(recording_clip: u32, start: f64, end: f64) -> TimelineSegment {
        TimelineSegment {
            recording_clip,
            timescale: 1.0,
            start,
            end,
            name: None,
            speed_audio_mode: None,
            hide_cursor: None,
            voice_eq: None,
            volume: None,
        }
    }

    fn timeline(segments: Vec<TimelineSegment>) -> TimelineConfiguration {
        serde_json::from_value(serde_json::json!({
            "segments": [],
            "zoomSegments": []
        }))
        .map(|mut timeline: TimelineConfiguration| {
            timeline.segments = segments;
            timeline
        })
        .unwrap()
    }

    fn transition(segment_index: u32, duration: f64) -> ClipTransition {
        ClipTransition {
            segment_index,
            kind: frameever_project::ClipTransitionType::CrossFade,
            duration,
        }
    }

    #[test]
    fn editor_layout_transition_changes_ripple_tracks_and_round_trip() {
        let mut config = timeline(vec![segment(0, 0., 4.), segment(1, 0., 4.)]);
        config.style_segments.push(frameever_project::StyleSegment {
            start: 5.,
            end: 7.,
            ..Default::default()
        });
        let original = serde_json::to_value(&config).unwrap();
        assert!(!set_clip_transition(
            &mut config,
            0,
            Some((frameever_project::ClipTransitionType::CrossFade, 0.5))
        ));
        assert_eq!(serde_json::to_value(&config).unwrap(), original);
        assert!(set_clip_transition(
            &mut config,
            1,
            Some((frameever_project::ClipTransitionType::CrossFade, 0.5))
        ));
        assert_eq!(
            (config.style_segments[0].start, config.style_segments[0].end),
            (4.5, 6.5)
        );
        assert!(set_clip_transition(
            &mut config,
            1,
            Some((frameever_project::ClipTransitionType::FadeThroughBlack, 1.))
        ));
        assert_eq!(
            (config.style_segments[0].start, config.style_segments[0].end),
            (4., 6.)
        );
        assert_eq!(
            config.effective_transition(1).unwrap().kind,
            frameever_project::ClipTransitionType::FadeThroughBlack
        );
        assert!(!set_clip_transition(
            &mut config,
            1,
            Some((frameever_project::ClipTransitionType::FadeThroughBlack, 1.))
        ));
        assert!(set_clip_transition(&mut config, 1, None));
        assert_eq!(serde_json::to_value(&config).unwrap(), original);
    }

    #[test]
    fn undo_restores_the_state_before_each_transition_edit() {
        let mut project = frameever_project::ProjectConfiguration {
            timeline: Some(timeline(vec![segment(0, 0., 4.), segment(1, 0., 4.)])),
            ..Default::default()
        };
        let mut history = crate::editor_edits::ProjectHistory::new(project.clone());
        let mut states = vec![serde_json::to_value(&project).unwrap()];
        for edit in [
            Some((frameever_project::ClipTransitionType::CrossFade, 0.5)),
            Some((frameever_project::ClipTransitionType::FadeThroughBlack, 1.)),
            None,
        ] {
            assert!(set_clip_transition(
                project.timeline.as_mut().unwrap(),
                1,
                edit
            ));
            history.record(&project);
            states.push(serde_json::to_value(&project).unwrap());
        }
        states.pop();
        while let Some(expected) = states.pop() {
            let restored = history.undo().unwrap();
            assert_eq!(serde_json::to_value(restored).unwrap(), expected);
        }
        assert!(history.undo().is_none());
    }

    #[test]
    fn durations_format_like_the_source() {
        assert_eq!(format_clip_duration(0.0), "0:00");
        assert_eq!(format_clip_duration(-3.0), "0:00");
        assert_eq!(format_clip_duration(f64::NAN), "0:00");
        assert_eq!(format_clip_duration(0.4), "0:00");
        assert_eq!(format_clip_duration(0.6), "0:01");
        assert_eq!(format_clip_duration(59.6), "1:00");
        assert_eq!(format_clip_duration(75.0), "1:15");
        assert_eq!(format_clip_duration(600.0), "10:00");
    }

    /// `segmentLabel` (`ClipsSidebar.tsx:582-587`): the first piece of a
    /// recording clip is "Clip N", the later pieces "Split 1", "Split 2"...
    #[test]
    fn labels_number_clips_and_their_splits() {
        let segments = vec![
            segment(0, 0.0, 10.0),
            segment(0, 10.0, 20.0),
            segment(1, 0.0, 5.0),
            segment(0, 20.0, 30.0),
        ];
        assert_eq!(segment_label(&segments, 0), "Clip 1");
        assert_eq!(segment_label(&segments, 1), "Split 1");
        assert_eq!(segment_label(&segments, 2), "Clip 2");
        assert_eq!(segment_label(&segments, 3), "Split 2");
    }

    #[test]
    fn a_custom_name_wins_and_whitespace_does_not() {
        let mut segments = vec![segment(0, 0.0, 10.0), segment(1, 0.0, 5.0)];
        segments[0].name = Some("Intro".to_string());
        segments[1].name = Some("   ".to_string());
        assert_eq!(display_name(&segments, 0), "Intro");
        assert_eq!(display_name(&segments, 1), "Clip 2");
    }

    /// `segmentDescription` (`:598-609`): splits carry their parent clip's
    /// label ahead of the duration.
    #[test]
    fn descriptions_prefix_splits_with_the_clip_label() {
        let segments = vec![segment(0, 0.0, 90.0), segment(0, 90.0, 100.0)];
        assert_eq!(segment_description(&segments, 0), "1:30");
        assert_eq!(segment_description(&segments, 1), "Clip 1 · 0:10");
    }

    /// `moveClip`'s insertion arithmetic (`:639-642`): an insertion point
    /// after the dragged card shifts down by one once the card is removed.
    #[test]
    fn move_clip_reorders_with_the_insertion_shift() {
        let mut config = timeline(vec![
            segment(0, 0.0, 1.0),
            segment(1, 0.0, 1.0),
            segment(2, 0.0, 1.0),
        ]);
        // Drop clip 0 after clip 1 (insertion index 2 -> to = 1).
        assert!(move_clip(&mut config, 0, 2));
        let order: Vec<u32> = config
            .segments
            .iter()
            .map(|segment| segment.recording_clip)
            .collect();
        assert_eq!(order, vec![1, 0, 2]);

        // Dropping a card back onto its own slot is a no-op...
        assert!(!move_clip(&mut config, 1, 1));
        assert!(!move_clip(&mut config, 1, 2));
        // ...and out-of-range indices do nothing.
        assert!(!move_clip(&mut config, 9, 0));
    }

    #[test]
    fn move_clip_to_the_front_and_the_back() {
        let mut config = timeline(vec![
            segment(0, 0.0, 1.0),
            segment(1, 0.0, 1.0),
            segment(2, 0.0, 1.0),
        ]);
        assert!(move_clip(&mut config, 2, 0));
        let order: Vec<u32> = config
            .segments
            .iter()
            .map(|segment| segment.recording_clip)
            .collect();
        assert_eq!(order, vec![2, 0, 1]);

        assert!(move_clip(&mut config, 0, 3));
        let order: Vec<u32> = config
            .segments
            .iter()
            .map(|segment| segment.recording_clip)
            .collect();
        assert_eq!(order, vec![0, 1, 2]);
    }

    /// `transitionsAfterClipMove` (`ED/clip-transitions.ts:277-306`): a
    /// transition survives only if its two clips stay adjacent.
    #[test]
    fn moving_a_clip_keeps_only_the_transitions_whose_pairs_stay_adjacent() {
        // Order 0-1-2-3 with transitions at 1 (0|1) and 3 (2|3); moving 3 to
        // the front keeps 0|1 (now at index 2) and drops 2|3.
        let transitions = vec![transition(1, 0.5), transition(3, 0.5)];
        let (kept, dropped) = transitions_after_clip_move(4, &transitions, 3, 0);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].segment_index, 2);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].segment_index, 3);
    }

    /// The dropped transition's overlap is given back: every later segment on
    /// the other tracks shifts right by its effective duration
    /// (`ClipsSidebar.tsx:656-683`).
    #[test]
    fn a_dropped_transition_ripples_the_other_tracks() {
        let mut config = timeline(vec![
            segment(0, 0.0, 10.0),
            segment(1, 0.0, 10.0),
            segment(2, 0.0, 10.0),
        ]);
        config.transitions = vec![transition(1, 1.0)];
        config.zoom_segments = vec![frameever_project::ZoomSegment {
            start: 15.0,
            end: 18.0,
            amount: 1.5,
            mode: frameever_project::ZoomMode::Auto,
            glide_direction: Default::default(),
            glide_speed: 0.5,
            instant_animation: false,
            edge_snap_ratio: 0.25,
        }];

        config.style_segments.push(frameever_project::StyleSegment {
            start: 15.,
            end: 18.,
            ..Default::default()
        });
        config.image_segments.push(frameever_project::ImageSegment {
            start: 15.,
            end: 18.,
            path: "content/images/retained.png".into(),
            ..Default::default()
        });
        config.text_segments = serde_json::from_value(serde_json::json!([{
            "start": 10.0,
            "end": 12.0,
            "track": 0,
            "content": "Hold",
            "layout": "fullscreen"
        }]))
        .unwrap();
        config.keyboard_segments = serde_json::from_value(serde_json::json!([
            {
                "id": "before-boundary",
                "start": 11.0,
                "end": 12.0,
                "displayText": "a",
                "keys": [{ "key": "a", "timeOffset": 500.0 }]
            },
            {
                "id": "spanning-boundary",
                "start": 11.0,
                "end": 13.0,
                "displayText": "bc",
                "keys": [
                    { "key": "b", "timeOffset": 500.0 },
                    { "key": "c", "timeOffset": 1500.0 }
                ]
            }
        ]))
        .unwrap();
        config.camera3d_segments = [(2.0, 4.0), (11.0, 15.0), (15.0, 18.0)]
            .into_iter()
            .map(|(start, end)| {
                serde_json::from_value(serde_json::json!({
                    "start": start,
                    "end": end,
                    "tracks": { "zoom": [
                        { "time": 0.0, "value": 1.0 },
                        { "time": (end - start) / 2.0, "value": 1.5 },
                        { "time": end - start, "value": 2.0 }
                    ] }
                }))
                .unwrap()
            })
            .collect();
        // Moving clip 0 to the end separates the 0|1 pair, dropping the 1s
        // transition whose boundary sat at offset(1) + 1.0 = 10.0.
        assert!(move_clip(&mut config, 0, 3));
        assert!(config.transitions.is_empty());
        assert_eq!(config.zoom_segments[0].start, 16.0);
        assert_eq!(config.zoom_segments[0].end, 19.0);
        assert_eq!(
            (config.style_segments[0].start, config.style_segments[0].end),
            (16., 19.)
        );
        assert_eq!(
            (config.image_segments[0].start, config.image_segments[0].end),
            (16., 19.)
        );
        assert_eq!(
            (
                config.keyboard_segments[0].start,
                config.keyboard_segments[0].end,
                config.keyboard_segments[0].keys[0].time_offset,
            ),
            (11.0, 12.0, 500.0)
        );
        assert_eq!(
            (
                config.keyboard_segments[1].start,
                config.keyboard_segments[1].end,
            ),
            (11.0, 14.0)
        );
        assert_eq!(config.keyboard_segments[1].keys[0].time_offset, 500.0);
        assert_eq!(config.keyboard_segments[1].keys[1].time_offset, 2500.0);
        for (shot, (start, end)) in
            config
                .camera3d_segments
                .iter()
                .zip([(2.0, 4.0), (11.0, 16.0), (16.0, 19.0)])
        {
            assert_eq!((shot.start, shot.end), (start, end));
            for (keyframe, (time, value)) in shot.tracks.zoom.iter().zip([
                (0.0, 1.0),
                ((end - start) / 2.0, 1.5),
                (end - start, 2.0),
            ]) {
                assert!((keyframe.time - time).abs() < 1e-9);
                assert_eq!(keyframe.value, value);
            }
        }
    }

    /// `computeDropIndex` (`:692-703`): the insertion point is after every
    /// card whose midpoint the pointer has passed.
    #[test]
    fn drop_index_follows_the_card_midpoints() {
        let card = |index, top: f32| ClipCardBounds {
            index,
            bounds: Bounds {
                origin: point(px(0.), px(top)),
                size: size(px(100.), px(72.)),
            },
        };
        let cards = vec![card(0, 0.), card(1, 80.), card(2, 160.)];
        assert_eq!(compute_drop_index(px(-10.), &cards), 0);
        assert_eq!(compute_drop_index(px(35.), &cards), 0);
        assert_eq!(compute_drop_index(px(37.), &cards), 1);
        assert_eq!(compute_drop_index(px(120.), &cards), 2);
        assert_eq!(compute_drop_index(px(500.), &cards), 3);
    }

    #[test]
    fn scrolled_drop_targets_keep_the_visible_clips_timeline_indices() {
        let cards = [46, 47, 48].map(|index| ClipCardBounds {
            index,
            bounds: Bounds {
                origin: point(px(0.), px((index - 46) as f32 * 80. - 20.)),
                size: size(px(100.), px(72.)),
            },
        });
        assert_eq!(compute_drop_index(px(0.), &cards), 46);
        assert_eq!(compute_drop_index(px(16.), &cards), 46);
        assert_eq!(compute_drop_index(px(17.), &cards), 47);
        assert_eq!(compute_drop_index(px(96.), &cards), 47);
        assert_eq!(compute_drop_index(px(97.), &cards), 48);
        assert_eq!(compute_drop_index(px(300.), &cards), 49);
        assert_eq!(compute_drop_index(px(0.), &[]), 0);
    }

    #[test]
    fn imported_mp4_clips_are_named_after_the_file() {
        for (file, expected) in [
            ("/videos/Product demo.mp4", Some("Product demo")),
            ("/videos/  take 2 .final.mp4", Some("take 2 .final")),
            ("/videos/   .mp4", None),
            ("/videos/片段.mp4", Some("片段")),
        ] {
            assert_eq!(
                imported_clip_name(Path::new(file)).as_deref(),
                expected,
                "{file}"
            );
        }
    }

    #[test]
    fn imported_projects_keep_their_clip_names() {
        let target = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let source = target.root.join("source.ever");
        let source_segment = source.join("content/segments/segment-0");
        std::fs::create_dir_all(&source_segment).unwrap();
        std::fs::write(source_segment.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
        std::fs::copy(
            target.project.join("recording-meta.json"),
            source.join("recording-meta.json"),
        )
        .unwrap();
        let mut source_config = target.config.clone();
        let mut named = segment(0, 0.0, 0.25);
        named.name = Some("Intro".to_string());
        source_config.timeline = Some(timeline(vec![named, segment(0, 0.25, 0.5)]));
        source_config.write(&source).unwrap();

        assert_eq!(
            append_cap_project_to_editor(&target.project, &source).unwrap(),
            1
        );
        let config = ProjectConfiguration::load(&target.project).unwrap();
        let names: Vec<_> = config
            .timeline
            .unwrap()
            .segments
            .into_iter()
            .map(|segment| (segment.recording_clip, segment.name))
            .collect();
        assert_eq!(
            names,
            [(0, None), (1, Some("Intro".to_string())), (1, None)]
        );
    }

    #[test]
    fn a_recording_imported_onto_a_video_track_leaves_the_main_track_alone() {
        let target = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let source = target.root.join("source.ever");
        let source_segment = source.join("content/segments/segment-0");
        std::fs::create_dir_all(&source_segment).unwrap();
        std::fs::write(source_segment.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
        std::fs::copy(
            target.project.join("recording-meta.json"),
            source.join("recording-meta.json"),
        )
        .unwrap();
        let mut source_config = target.config.clone();
        source_config.timeline = Some(timeline(vec![segment(0, 0.1, 0.4)]));
        source_config.write(&source).unwrap();
        let main = |timeline: &TimelineConfiguration| {
            timeline
                .segments
                .iter()
                .map(|segment| (segment.recording_clip, segment.start, segment.end))
                .collect::<Vec<_>>()
        };
        let main_before = main(target.config.timeline.as_ref().unwrap());

        assert_eq!(
            append_cap_project_with(
                &target.project,
                &source,
                ImportDestination::VideoTrack {
                    track: 0,
                    start: 2.0
                }
            )
            .unwrap(),
            1
        );
        let config = ProjectConfiguration::load(&target.project).unwrap();
        let timeline = config.timeline.unwrap();
        assert_eq!(main(&timeline), main_before);
        let clips = timeline.video.clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].recording_clip, 1);
        assert_eq!(clips[0].start, 2.0);
        assert_eq!(clips[0].trim_start, 0.1);
        assert_eq!(clips[0].trim_end, 0.4);
    }

    #[test]
    fn an_mp4_imported_onto_the_second_video_track_lands_there_and_not_on_the_main_track() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let mut prepared = fixture.prepare(Arc::new(AtomicBool::new(false)));
        prepared.destination = ImportDestination::VideoTrack {
            track: 1,
            start: 1.5,
        };
        let result = prepared.commit(&fixture.config).unwrap();
        let timeline = result.timeline.as_ref().unwrap();
        assert_eq!(timeline.segments.len(), 1);
        assert_eq!(timeline.video.tracks.len(), 2);
        let clips = &timeline.video.clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].track, 1);
        assert_eq!(clips[0].recording_clip, 1);
        assert_eq!(clips[0].start, 1.5);
        assert_eq!(clips[0].trim_start, 0.0);
        assert!(clips[0].trim_end > 0.0);
        assert_eq!(clips[0].name.as_deref(), Some("source"));
    }

    fn blank_target(fixture: &ImportFixture) -> PathBuf {
        frameever_export::audio_project::create_blank_project(&fixture.root, "blank", "Blank")
            .unwrap()
            .project_path
    }

    fn clip_order(project: &Path) -> Vec<u32> {
        ProjectConfiguration::load(project)
            .unwrap()
            .timeline
            .unwrap()
            .segments
            .into_iter()
            .map(|segment| segment.recording_clip)
            .collect()
    }

    fn recording_count(project: &Path) -> usize {
        let meta = RecordingMeta::load_for_project(project).unwrap();
        let RecordingMetaInner::Studio(studio) = &meta.inner else {
            panic!("not a studio recording");
        };
        match studio.as_ref() {
            StudioRecordingMeta::MultipleSegments { inner } => inner.segments.len(),
            StudioRecordingMeta::SingleSegment { .. } => 1,
        }
    }

    fn first_recording(project: &Path) -> (bool, String) {
        let meta = RecordingMeta::load_for_project(project).unwrap();
        let studio = meta.studio_meta().unwrap();
        let StudioRecordingMeta::MultipleSegments { inner } = studio else {
            panic!("not a multi-segment project");
        };
        (
            studio.is_blank(),
            inner.segments[0].display.path.as_str().replace('\\', "/"),
        )
    }

    fn placeholder_exists(project: &Path) -> bool {
        project.join("content/segments/segment-0").exists()
    }

    #[test]
    fn the_first_clip_replaces_an_untouched_blank_canvas() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        assert_eq!(clip_order(&blank), [0]);
        assert_eq!(
            append_cap_project_to_editor(&blank, &fixture.project).unwrap(),
            1
        );
        assert_eq!(clip_order(&blank), [0]);
        assert_eq!(recording_count(&blank), 1);
        let (still_blank, first) = first_recording(&blank);
        assert!(!still_blank);
        assert_ne!(first, "content/segments/segment-0/display.mp4");
        assert!(!placeholder_exists(&blank));
        assert_eq!(
            append_cap_project_to_editor(&blank, &fixture.project).unwrap(),
            1
        );
        assert_eq!(clip_order(&blank), [0, 1]);
    }

    #[test]
    fn an_mp4_into_an_untouched_blank_canvas_becomes_the_canvas() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        let latest = ProjectConfiguration::load(&blank).unwrap();
        let prepared = PreparedMp4Import::prepare(
            &blank,
            &fixture.source,
            &latest,
            Arc::new(AtomicBool::new(false)),
            crate::import::InFlightImport::begin(),
            &|_| {},
        )
        .unwrap();
        let config = prepared.commit(&latest).unwrap();
        let order: Vec<u32> = config
            .timeline
            .as_ref()
            .unwrap()
            .segments
            .iter()
            .map(|segment| segment.recording_clip)
            .collect();
        assert_eq!(order, [0]);
        assert_eq!(clip_order(&blank), [0]);
        assert_eq!(recording_count(&blank), 1);
        let (still_blank, first) = first_recording(&blank);
        assert!(!still_blank);
        assert_ne!(first, "content/segments/segment-0/display.mp4");
        assert!(!placeholder_exists(&blank));
        assert!(config.clips.iter().all(|clip| clip.index == 0));
    }

    #[test]
    fn a_video_track_clip_does_not_stop_the_first_main_clip_replacing_the_canvas() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        assert_eq!(
            append_cap_project_with(
                &blank,
                &fixture.project,
                ImportDestination::VideoTrack {
                    track: 0,
                    start: 0.0
                }
            )
            .unwrap(),
            1
        );
        assert_eq!(clip_order(&blank), [0]);
        assert_eq!(recording_count(&blank), 2);
        assert_eq!(
            append_cap_project_to_editor(&blank, &fixture.project).unwrap(),
            1
        );
        assert_eq!(clip_order(&blank), [1]);
        assert_eq!(recording_count(&blank), 2);
        let config = ProjectConfiguration::load(&blank).unwrap();
        let video = config.timeline.unwrap().video;
        assert_eq!(video.clips[0].recording_clip, 0);
    }

    #[test]
    fn a_canvas_with_content_stays_when_a_clip_arrives() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        let mut config = ProjectConfiguration::load(&blank).unwrap();
        config
            .timeline
            .as_mut()
            .unwrap()
            .text_segments
            .push(crate::editor_edits::default_text_segment(1.0, 3.0, 0));
        config.write(&blank).unwrap();
        append_cap_project_to_editor(&blank, &fixture.project).unwrap();
        assert_eq!(clip_order(&blank), [0, 1]);
    }

    #[test]
    fn a_blank_project_as_a_clip_source_gives_only_its_real_recordings() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        append_cap_project_to_editor(&blank, &fixture.project).unwrap();
        assert_eq!(
            append_cap_project_to_editor(&fixture.project, &blank).unwrap(),
            1
        );
        assert_eq!(recording_count(&fixture.project), 2);
        assert_eq!(clip_order(&fixture.project), [0, 1]);
    }

    #[test]
    fn a_blank_project_without_recordings_is_not_a_clip_source() {
        let fixture = ImportFixture::new(MP4_WITHOUT_AUDIO);
        let blank = blank_target(&fixture);
        assert_eq!(
            append_cap_project_to_editor(&fixture.project, &blank).unwrap_err(),
            t!("This blank project has no recordings to import")
        );
        assert_eq!(recording_count(&fixture.project), 1);
    }

    #[test]
    fn relative_paths_are_validated_before_they_resolve() {
        assert!(normalized_relative("content/segments/segment-0/display.mp4", "video").is_ok());
        assert!(normalized_relative("a\\b\\c.mp4", "video").is_ok_and(|p| p == "a/b/c.mp4"));
        assert!(normalized_relative("", "video").is_err());
        assert!(normalized_relative("/etc/passwd", "video").is_err());
        assert!(normalized_relative("../outside.mp4", "video").is_err());
        assert!(normalized_relative("a/../../outside.mp4", "video").is_err());
        assert!(normalized_relative("C:/windows.mp4", "video").is_err());
    }

    fn zoom_at(start: f64, end: f64) -> frameever_project::ZoomSegment {
        frameever_project::ZoomSegment {
            start,
            end,
            amount: 1.5,
            mode: frameever_project::ZoomMode::Auto,
            glide_direction: Default::default(),
            glide_speed: 0.5,
            instant_animation: false,
            edge_snap_ratio: 0.25,
        }
    }

    #[test]
    fn a_transition_drag_grows_from_nothing_and_is_held_to_the_room() {
        let min = frameever_project::MIN_CLIP_TRANSITION_DURATION;
        assert_eq!(dragged_transition_duration(0.0, 0.3, 2.0), Some(0.3));
        assert_eq!(dragged_transition_duration(0.5, 0.25, 2.0), Some(0.75));
        assert_eq!(dragged_transition_duration(0.5, 9.0, 2.0), Some(2.0));
        assert_eq!(dragged_transition_duration(0.0, min * 0.6, 2.0), Some(min));
        assert_eq!(dragged_transition_duration(0.0, min * 0.4, 2.0), None);
        assert_eq!(dragged_transition_duration(0.5, -0.49, 2.0), None);
        assert_eq!(dragged_transition_duration(0.5, -3.0, 2.0), None);
        assert_eq!(dragged_transition_duration(0.0, 0.3, min * 0.9), None);
        assert_eq!(dragged_transition_duration(0.0, f64::NAN, 2.0), None);
        assert_eq!(dragged_transition_duration(0.0, 0.3, f64::NAN), None);
    }

    #[test]
    fn the_two_halves_of_a_split_clip_take_a_transition() {
        let mut config = timeline(vec![segment(0, 0.0, 10.0)]);
        assert!(edits::split_clip_segment(&mut config, 4.0, None));
        assert_eq!(config.segments.len(), 2);
        assert_eq!(config.segments[0].end, config.segments[1].start);
        assert!(can_add_transition(&config, 1));
        assert!(!can_add_transition(&config, 0));

        let kind = frameever_project::ClipTransitionType::PushLeft;
        let dragged = apply_dragged_transition(&config, 1, kind, Some(0.5));
        let transition = dragged.effective_transition(1).unwrap();
        assert_eq!((transition.kind, transition.duration), (kind, 0.5));
        assert_eq!(dragged.duration(), 9.5);
        match dragged.get_frame_mapping(3.75) {
            Some(frameever_project::TimelineFrameMapping::Transition {
                outgoing,
                incoming,
                ..
            }) => {
                assert_eq!(outgoing.segment_index, 0);
                assert_eq!(incoming.segment_index, 1);
                assert_eq!(outgoing.source_time, 3.75);
                assert_eq!(incoming.source_time, 4.25);
            }
            other => panic!("expected a transition, got {other:?}"),
        }

        let mut split_again = apply_dragged_transition(&config, 1, kind, Some(0.5));
        assert!(edits::split_clip_segment(&mut split_again, 7.0, None));
        assert_eq!(split_again.transitions.len(), 1);
        assert_eq!(split_again.transitions[0].segment_index, 1);
        assert!(can_add_transition(&split_again, 2));
    }

    #[test]
    fn clips_from_different_recordings_and_reordered_clips_take_a_transition() {
        let mut config = timeline(vec![
            segment(0, 0.0, 6.0),
            segment(1, 0.0, 6.0),
            segment(2, 2.0, 9.0),
        ]);
        let kind = frameever_project::ClipTransitionType::WipeRight;
        for index in [1, 2] {
            assert!(can_add_transition(&config, index));
            let dragged = apply_dragged_transition(&config, index, kind, Some(1.0));
            assert_eq!(dragged.effective_transition(index).unwrap().kind, kind);
        }
        assert!(move_clip(&mut config, 2, 0));
        assert_eq!(config.segments[0].recording_clip, 2);
        for index in [1, 2] {
            assert!(can_add_transition(&config, index));
            let dragged = apply_dragged_transition(&config, index, kind, Some(1.0));
            assert_eq!(dragged.effective_transition(index).unwrap().duration, 1.0);
        }
    }

    #[test]
    fn a_wandering_transition_drag_lands_like_one_change() {
        let mut base = timeline(vec![segment(0, 0.0, 10.0), segment(1, 0.0, 10.0)]);
        base.zoom_segments = vec![zoom_at(9.8, 11.0), zoom_at(15.0, 18.0)];
        base.scene_segments = vec![frameever_project::SceneSegment {
            start: 10.0,
            end: 14.0,
            mode: frameever_project::SceneMode::CameraOnly,
            split_layout: None,
            transition_in: 0.3,
            transition_out: 0.3,
        }];
        let kind = frameever_project::ClipTransitionType::Zoom;
        let mut live = base.clone();
        for step in [0.2, 1.4, 3.0, 4.5, 0.1, 0.7] {
            live = apply_dragged_transition(&base, 1, kind, Some(step));
        }
        let mut direct = base.clone();
        assert!(set_clip_transition(&mut direct, 1, Some((kind, 0.7))));
        let bounds = |config: &TimelineConfiguration| {
            (
                config
                    .zoom_segments
                    .iter()
                    .map(|zoom| (zoom.start, zoom.end))
                    .collect::<Vec<_>>(),
                config
                    .scene_segments
                    .iter()
                    .map(|scene| (scene.start, scene.end))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(bounds(&live), bounds(&direct));
        assert_eq!(live.transitions, direct.transitions);

        let (zooms, scenes) = bounds(&live);
        assert!(zooms.iter().all(|(start, end)| end > start));
        assert_eq!(scenes.len(), 1);
        assert!((scenes[0].0 - 9.3).abs() < 1e-9 && (scenes[0].1 - 13.3).abs() < 1e-9);

        let removed = apply_dragged_transition(&live, 1, kind, None);
        assert!(removed.transitions.is_empty());
        let restored = apply_dragged_transition(&base, 1, kind, None);
        assert_eq!(bounds(&restored), bounds(&base));
    }

    #[test]
    fn imported_projects_keep_their_own_cursor_shape_rule() {
        fn set_version(project: &Path, version: Option<u32>) {
            let path = project.join("recording-meta.json");
            let mut meta: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let object = meta.as_object_mut().unwrap();
            match version {
                Some(version) => object.insert("cursorShapeVersion".into(), version.into()),
                None => object.remove("cursorShapeVersion"),
            };
            std::fs::write(path, serde_json::to_string(&meta).unwrap()).unwrap();
        }

        for (target_version, source_version) in [
            (None, Some(frameever_project::CURSOR_SHAPE_VERSION)),
            (Some(frameever_project::CURSOR_SHAPE_VERSION), None),
        ] {
            let target = ImportFixture::new(MP4_WITHOUT_AUDIO);
            let source = target.root.join("source.ever");
            let source_segment = source.join("content/segments/segment-0");
            std::fs::create_dir_all(&source_segment).unwrap();
            std::fs::write(source_segment.join("display.mp4"), MP4_WITHOUT_AUDIO).unwrap();
            std::fs::copy(
                target.project.join("recording-meta.json"),
                source.join("recording-meta.json"),
            )
            .unwrap();
            set_version(&target.project, target_version);
            set_version(&source, source_version);

            append_cap_project_to_editor(&target.project, &source).unwrap();

            let meta = RecordingMeta::load_for_project(&target.project).unwrap();
            let studio = meta.studio_meta().unwrap();
            let StudioRecordingMeta::MultipleSegments { inner } = studio else {
                panic!("target is not multi-segment");
            };
            assert_eq!(
                studio.segment_cursor_shape_version(&inner.segments[0]),
                target_version.unwrap_or(0)
            );
            assert_eq!(
                studio.segment_cursor_shape_version(&inner.segments[1]),
                source_version.unwrap_or(0)
            );
        }
    }
}
