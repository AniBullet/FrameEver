use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
use core_foundation::base::TCFType;
#[cfg(target_os = "macos")]
use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferRef};
use frameever_cursor_info::CursorFamily;
use frameever_editor::{EditorFrameOutput, EditorInstance, EditorState};
use frameever_project::{
    ClipSpeedAudioMode, Cursors, ProjectConfiguration, RecordingMeta, RecordingMetaInner,
    StudioRecordingMeta, TimelineConfiguration, XY,
};
use frameever_rendering::{FrameLayout, ProjectRecordingsMeta, RenderedFrame};
use gpui::{
    Animation, AnimationExt as _, AppContext as _, Bounds, Context, Entity, FocusHandle,
    FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, RenderImage, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Subscription, WeakEntity, Window,
    div, point, prelude::FluentBuilder, px, svg,
};

use crate::{
    editor_audio::{AudioImportRequest, probe_audio_duration, replace_audio_asset},
    editor_edits::{self as edits, DragBounds, Hit, ProjectHistory, SPLIT_SNAP_PX, Selection},
    editor_export::ExportUi,
    i18n::{n, t, tr},
    project_save::PendingProjectSave,
    store::SettingsEnum,
    theme::Theme,
    ui,
};

mod blank_start;
mod chapter_marks;
mod frame;
mod loading;
mod scenes;
mod style_preset_ui;
mod transitions;
mod video_tracks;

pub(crate) use blank_start::blank_canvas_untouched;

// ---------------------------------------------------------------------------
// Window geometry
// ---------------------------------------------------------------------------

pub const EDITOR_WIDTH: f32 = 1275.;
pub const EDITOR_HEIGHT: f32 = 800.;

pub const TRAFFIC_LIGHTS: Option<Point<Pixels>> = Some(point(px(20.), px(20.)));

// ---------------------------------------------------------------------------
// Preview numbers -- the app's, not the crate's
// ---------------------------------------------------------------------------

/// `FPS = 60` (`routes/editor/context.ts:148`), mirrored in Rust as
/// `EDITOR_PREVIEW_FPS` (Tauri `src-tauri/src/lib.rs:146`). FPS is not
/// a constant inside `frameever-editor` -- it is a parameter on `start_playback` and
/// on the `preview_tx` tuple, so the app owns it.
pub const EDITOR_PREVIEW_FPS: u32 = 60;

const PREVIEW_SPEED_BUTTON_WIDTH: f32 = 46.;

/// `OUTPUT_SIZE = { x: 1920, y: 1080 }` (`context.ts:150-153`,
/// `lib.rs:147`).
const EDITOR_OUTPUT_SIZE: XY<u32> = XY { x: 1920, y: 1080 };

pub fn preview_resolution(quality: crate::store::EditorPreviewQuality) -> XY<u32> {
    let scale = quality.scale();
    let width = ((EDITOR_OUTPUT_SIZE.x as f32 * scale).round() as u32)
        .max(4)
        .div_ceil(4)
        * 4;
    let height = ((EDITOR_OUTPUT_SIZE.y as f32 * scale).round() as u32)
        .max(2)
        .div_ceil(2)
        * 2;
    XY::new(width, height)
}

pub fn default_preview_resolution() -> XY<u32> {
    preview_resolution(crate::store::EditorPreviewQuality::Half)
}

fn last_preview_frame(duration: f64) -> Option<u32> {
    if duration <= 0.0 {
        return None;
    }
    let fps = f64::from(EDITOR_PREVIEW_FPS);
    let mut last = ((duration * fps).ceil() as u32).saturating_sub(1);
    if f64::from(last) / fps >= duration {
        last = last.saturating_sub(1);
    }
    Some(last)
}

fn sharp_preview_needed(canvas: [u32; 2], shown: (f32, f32)) -> bool {
    let covers = |shown: f32, canvas: u32| shown >= canvas as f32 * 0.98;
    canvas[0] > 0 && canvas[1] > 0 && !covers(shown.0, canvas[0]) && !covers(shown.1, canvas[1])
}

// ---------------------------------------------------------------------------
// Shell metrics (`routes/editor/Editor.tsx:77-82`)
// ---------------------------------------------------------------------------

const DEFAULT_TIMELINE_HEIGHT: f32 = 260.;
/// The reference height the player/timeline split scales against on a short
/// viewport. It is not the floor -- see [`timeline::MIN_HUG_HEIGHT`].
pub const MIN_TIMELINE_HEIGHT: f32 = 240.;
/// The player card's floor: both control rows plus a stage worth looking at.
const MIN_PLAYER_HEIGHT: f32 = 320.;

/// The player's two control rows: the actions toolbar across the top of the
/// card, the transport across the bottom.
const PLAYER_TOOLBAR_HEIGHT: f32 = 40.;
const PLAYER_BAR_HEIGHT: f32 = 44.;

/// The resize grip: a hit zone straddling the 8px gap between the player row
/// and the timeline card, with the pill drawn in the middle of the gap.
const RESIZE_GRIP_HEIGHT: f32 = 14.;
const RESIZE_GRIP_TOP: f32 = -11.;
const RESIZE_GRIP_PILL_TOP: f32 = 5.;

/// The magnetic radius for a segment drag, in pixels. Shift disables it, the
/// same as the canvas overlays' snap.
const DRAG_SNAP_PX: f64 = 8.;

/// Blip's `TIMELINE_RESIZE_DURATION`: releasing a ghost trim glides every clip
/// box into its packed position over this window, on a quintic ease-out.
const CLIP_RESIZE_ANIM_DURATION: Duration = Duration::from_millis(180);
const CLIP_RESIZE_ANIM_TICK: Duration = Duration::from_millis(16);

/// The header row.
const HEADER_HEIGHT: f32 = crate::editor_chrome::TITLE_BAR_HEIGHT;

/// `w-104 min-w-104` on the sidebar column (`Editor.tsx:728`). Tailwind v4
/// arbitrary spacing: 104 x 0.25rem = 26rem = 416px. The column also carries
/// `ml-2`, i.e. an 8px gutter.
pub(crate) const SIDEBAR_WIDTH: f32 = crate::editor_chrome::INSPECTOR_WIDTH;
const SIDEBAR_MAX_WIDTH: f32 = 606.;
const MIN_PLAYER_WIDTH: f32 = 480.;
const ENHANCE_LABELS_MIN_PLAYER_WIDTH: f32 = 920.;
const TOOLBAR_LABELS_MIN_PLAYER_WIDTH: f32 = 760.;
const SIDEBAR_KEY_STEP: f32 = 16.;
const SIDEBAR_GRIP_WIDTH: f32 = 8.;
const SIDEBAR_WIDTH_SETTING: &str = "editorSidebarWidth";
/// The sidebar's tab rail.

/// `padding = 4` inside `PreviewCanvas` (`Player.tsx:566`).
const PLAYER_CANVAS_PADDING: f32 = 4.;

#[derive(Clone, Copy, Debug)]
struct EditorVerticalLayout {
    player_min_height: f32,
    timeline_height: f32,
}

impl EditorVerticalLayout {
    fn new(viewport_height: f32, preferred_timeline_height: f32) -> Self {
        // The header, the 8px gap between the player row and the timeline, and
        // the 8px gutter under the timeline card.
        let available = (viewport_height - HEADER_HEIGHT - 8.).max(0.);
        let scale = (available / (MIN_PLAYER_HEIGHT + MIN_TIMELINE_HEIGHT)).min(1.);
        let player_min_height = MIN_PLAYER_HEIGHT * scale;
        // The floor is one visible row, not the reference split: a project with
        // three tracks hugs to well under `MIN_TIMELINE_HEIGHT`.
        let timeline_min_height = (MIN_TIMELINE_HEIGHT * scale).min(timeline::MIN_HUG_HEIGHT);
        Self {
            player_min_height,
            timeline_height: preferred_timeline_height.clamp(
                timeline_min_height,
                (available - player_min_height).max(timeline_min_height),
            ),
        }
    }
}

const PRESETS_MENU_WIDTH: f32 = 384.;
const PRESET_SUBMENU_WIDTH: f32 = 208.;
const PRESET_SUBMENU_HEIGHT: f32 = 5. * 32. + 4. * 2. + 8.;
const POPOVER_WINDOW_INSET: f32 = 8.;

fn look_preview_card(
    theme: &crate::theme::Theme,
    look: &crate::looks::Look,
    image: Option<Arc<RenderImage>>,
    selected: bool,
) -> gpui::Div {
    use crate::looks::LookBackground;
    use gpui::StyledImage as _;
    const HEIGHT: f32 = 60.;
    let rgb = |c: [u16; 3]| -> Hsla {
        gpui::Rgba {
            r: c[0] as f32 / 255.,
            g: c[1] as f32 / 255.,
            b: c[2] as f32 / 255.,
            a: 1.,
        }
        .into()
    };
    let pad = (look.padding as f32 * 0.9).clamp(4., 14.);
    let radius = (look.rounding as f32 * 0.5).clamp(2., 7.);
    let (app, line) = if look.dark_app {
        (gpui::rgb(0x1d1d21), gpui::hsla(0., 0., 1., 0.14))
    } else {
        (gpui::rgb(0xffffff), gpui::hsla(0., 0., 0., 0.08))
    };
    let frame = look.frame.map(|(style, _)| style);
    let window = div()
        .absolute()
        .left(px(pad))
        .right(px(pad))
        .top(px(pad * 0.8))
        .bottom(px(pad * 0.8))
        .rounded(px(radius))
        .bg(app)
        .overflow_hidden()
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., (look.shadow.0 / 100.) * 0.5),
            offset: gpui::point(px(0.), px(2.)),
            blur_radius: px(8.),
            spread_radius: px(0.),
            inset: false,
        }])
        .when_some(look.border, |this, _| {
            this.border_1().border_color(gpui::hsla(0., 0., 1., 0.35))
        })
        .flex()
        .flex_col()
        .when(
            matches!(
                frame,
                Some(frameever_project::FrameStyle::MacOS | frameever_project::FrameStyle::Browser)
            ),
            |this| {
                this.child(
                    div()
                        .h(px(7.))
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.))
                        .px(px(3.))
                        .bg(gpui::rgb(0xececee))
                        .children(
                            [0xff5f57_u32, 0xfebc2e, 0x28c840].map(|color| {
                                div().size(px(3.)).rounded_full().bg(gpui::rgb(color))
                            }),
                        )
                        .when(
                            frame == Some(frameever_project::FrameStyle::Browser),
                            |bar| {
                                bar.child(
                                    div()
                                        .ml(px(5.))
                                        .h(px(3.))
                                        .w(px(22.))
                                        .rounded(px(2.))
                                        .bg(gpui::rgb(0xffffff)),
                                )
                            },
                        ),
                )
            },
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .p(px(4.))
                .child(div().h(px(3.)).w(px(24.)).rounded(px(2.)).bg(line))
                .child(div().h(px(3.)).w(px(34.)).rounded(px(2.)).bg(line))
                .child(div().h(px(3.)).w(px(18.)).rounded(px(2.)).bg(line)),
        );
    div()
        .relative()
        .h(px(HEIGHT))
        .w_full()
        .rounded(px(8.))
        .overflow_hidden()
        .map(|this| match (look.background, image) {
            (LookBackground::Wallpaper(_), Some(image)) => this.child(
                gpui::img(image)
                    .absolute()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            ),
            (LookBackground::Gradient { from, to, angle }, _) => this.bg(gpui::linear_gradient(
                angle as f32,
                gpui::linear_color_stop(rgb(from), 0.),
                gpui::linear_color_stop(rgb(to), 1.),
            )),
            (LookBackground::Color(color), _) => this.bg(rgb(color)),
            (LookBackground::Animated(name), _) => {
                match crate::looks::animated_background_ends(name) {
                    Some((first, last)) => this.bg(gpui::linear_gradient(
                        135.,
                        gpui::linear_color_stop(rgb(first), 0.),
                        gpui::linear_color_stop(rgb(last), 1.),
                    )),
                    None => this.bg(Hsla::from(theme.editor.ctl_active)),
                }
            }
            _ => this.bg(Hsla::from(theme.editor.ctl_active)),
        })
        .child(window)
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(8.))
                .border_1()
                .border_color(gpui::hsla(0., 0., 0., 0.08))
                .when(selected, |this| {
                    this.border_2()
                        .border_color(Hsla::from(theme.editor.accent))
                }),
        )
}

/// The per-preset submenu sits beside the menu, aligned with the row that
/// summoned it: to the right when it fits, otherwise flipped to the left, and
/// never past the window's bottom edge.
fn preset_submenu_origin(
    menu_origin: gpui::Point<Pixels>,
    click: gpui::Point<Pixels>,
    viewport: gpui::Size<Pixels>,
) -> gpui::Point<Pixels> {
    let viewport_width: f32 = viewport.width.into();
    let viewport_height: f32 = viewport.height.into();
    let menu_x: f32 = menu_origin.x.into();
    let right = menu_x + PRESETS_MENU_WIDTH + 4.;
    let x = if right + PRESET_SUBMENU_WIDTH + POPOVER_WINDOW_INSET <= viewport_width {
        right
    } else {
        (menu_x - PRESET_SUBMENU_WIDTH - 4.).max(POPOVER_WINDOW_INSET)
    };
    let row_top: f32 = f32::from(click.y) - 20.;
    let max_y =
        (viewport_height - PRESET_SUBMENU_HEIGHT - POPOVER_WINDOW_INSET).max(POPOVER_WINDOW_INSET);
    point(px(x), px(row_top.clamp(POPOVER_WINDOW_INSET, max_y)))
}

pub(crate) fn traverse_editor_focus(
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    if event.keystroke.key != "tab" {
        return false;
    }
    if event.keystroke.modifiers.shift {
        window.focus_prev(cx);
    } else {
        window.focus_next(cx);
    }
    window.prevent_default();
    cx.stop_propagation();
    true
}

fn compact_header_controls(viewport_width: f32, windows: bool, captions: bool) -> bool {
    let actions_width = if captions { 416. } else { 304. };
    let caption_controls_width = if windows { 138. } else { 0. };
    viewport_width < actions_width * 2. + 144. + caption_controls_width
}

fn editor_player_width(viewport_width: f32, sidebar_width: f32) -> f32 {
    (viewport_width - sidebar_width).max(0.)
}

fn clamp_sidebar_width(value: f32, viewport_width: f32) -> f32 {
    let room = (viewport_width - MIN_PLAYER_WIDTH).max(SIDEBAR_WIDTH);
    value.clamp(SIDEBAR_WIDTH, SIDEBAR_MAX_WIDTH.min(room))
}

fn keyboard_sidebar_width(current: f32, key: &str, shift: bool) -> Option<f32> {
    let step = if shift {
        SIDEBAR_KEY_STEP * 4.
    } else {
        SIDEBAR_KEY_STEP
    };
    match key {
        "left" => Some(current + step),
        "right" => Some(current - step),
        "home" => Some(SIDEBAR_WIDTH),
        "end" => Some(SIDEBAR_MAX_WIDTH),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Timeline metrics -- all of them now live in [`crate::editor_timeline`],
// which owns the strip itself (`routes/editor/Timeline/index.tsx:62-68`).
// ---------------------------------------------------------------------------

use crate::editor_timeline::{
    self as timeline, ADD_TRACK_OPTIONS, MINIMAP_HEIGHT, SCROLL_BODY_PADDING_RIGHT, START_SNAP_PX,
    TIMELINE_BOTTOM_PADDING, TIMELINE_CARD_BORDER, TIMELINE_HEADER_HEIGHT, TIMELINE_PADDING,
    TIMELINE_SLOT_PADDING, TIMELINE_TOP_PADDING, TRACK_GUTTER, TRACK_ICON_WIDTH, TRACK_ROW_GAP,
    TimelineModel, TimelineView, TrackKind, TrackLanes, TrackRow, Transform,
};

// ---------------------------------------------------------------------------
// Letterboxing
// ---------------------------------------------------------------------------

/// `PreviewCanvas`'s fit maths (`Player.tsx:566-601`), verbatim: subtract the
/// 4px padding from both axes, then fit the frame's aspect inside what is
/// left. With no frame yet the source defaults to 1920x1080 (`:567-568`).
///
/// Returns the on-screen size of the frame, in logical pixels.
pub fn letterbox(container: (f32, f32), frame: (f32, f32)) -> (f32, f32) {
    let available_width = (container.0 - PLAYER_CANVAS_PADDING * 2.).max(0.);
    let available_height = (container.1 - PLAYER_CANVAS_PADDING * 2.).max(0.);

    let container_aspect = if available_width == 0. || available_height == 0. {
        1.
    } else {
        available_width / available_height
    };
    let frame_aspect = if frame.0 == 0. || frame.1 == 0. {
        container_aspect
    } else {
        frame.0 / frame.1
    };

    if frame_aspect < container_aspect {
        (available_height * frame_aspect, available_height)
    } else {
        (available_width, available_width / frame_aspect)
    }
}

fn canvas_hit_layout(layout: FrameLayout, overlay_live: bool) -> FrameLayout {
    FrameLayout {
        caption: layout
            .caption
            .filter(|caption| overlay_live && caption.is_manual()),
        ..layout
    }
}

fn frame_layout_requires_editor_invalidation(
    first_frame: bool,
    playing: bool,
    layout_changed: bool,
    cleared_drag_rect: bool,
) -> bool {
    first_frame || cleared_drag_rect || (!playing && layout_changed)
}

// ---------------------------------------------------------------------------
// Loading a project
// ---------------------------------------------------------------------------

/// What the shell needs off the bundle before (and independently of) the
/// renderer: the header's name, the timeline's clips, and the two sidebar tabs
/// whose disabled state is data-driven.
#[derive(Debug, Clone)]
pub struct ProjectSummary {
    pub recordings: Arc<ProjectRecordingsMeta>,
    /// `meta().prettyName` -- the header's editable name.
    pub pretty_name: String,
    /// Every track the timeline draws, derived from the bundle's own
    /// `project-config.json`. Replaced once the instance exists, because
    /// `EditorInstance::new` synthesises a timeline for a raw bundle.
    pub timeline: TimelineModel,
    /// `timeline.duration()`, the transport's total.
    pub duration: f64,
    /// The camera tab is disabled when every segment has `camera === null`
    /// (`ConfigSidebar.tsx:602-604`).
    pub has_camera: bool,
    /// The cursor tab is disabled on `!meta().hasRecordedCursorData`
    /// (`ConfigSidebar.tsx:610`).
    pub has_cursor_data: bool,
    pub has_keyboard_data: bool,
    /// The asset family the recorded cursor shapes belong to, which the style
    /// picker highlights as "Recorded" and falls back to while the project's
    /// own type is `Auto`.
    pub recorded_cursor_family: Option<CursorFamily>,
    /// `editorInstance.recordings.segments[i].display.duration` -- the ceiling
    /// a clip's end handle trims out to (`TL/ClipTrack.tsx:1160-1162`).
    pub clip_display_durations: Vec<f64>,
    pub chapter_markers: Vec<frameever_utils::storage::ChapterMarker>,
    /// `editorInstance.recordingDuration` (`lib.rs:3114` =
    /// `recordings.duration()`), the other half of that clamp.
    pub recording_duration: f64,
    /// Whether the bundle has more than one recording clip, which decides
    /// `"Clip"` vs `"Clip N"`. Kept so the model can be rebuilt after an edit.
    pub multiple_clips: bool,
    /// `meta().hasMicrophone` / `hasSystemAudio` (`ED/context.ts:1776-1783`):
    /// the first segment's tracks, which is what the audio tab's two volume
    /// fields and the sync-offset block are gated on.
    pub has_microphone: bool,
    pub has_system_audio: bool,
    pub audio_only: bool,
    /// `recordings.segments[0].mic?.channels` -- the stereo-mode row appears
    /// only for a two-channel microphone (`ConfigSidebar.tsx:712`).
    pub mic_channels: Option<u16>,
    /// `editorInstance.recordings.segments.length`, which is what
    /// `SyncOffsetsConfig` iterates: offsets are per *recording* clip.
    pub recording_clips: usize,
    pub blank: bool,
    pub recorded_fps: Vec<(u32, Option<u32>)>,
}

pub fn preflight(path: &std::path::Path) -> Result<ProjectSummary, String> {
    if !path.exists() {
        return Err(t!("Video path {path} not found!", path = path.display()));
    }

    crate::unused_media::settle(path)
        .map_err(|error| t!("Failed to load recording meta: {error}", error = error))?;

    // Repairs tracks older recorders stamped at the wrong rate, and display
    // fps that finalization replaced with the average rate, before anything
    // reads them. Non-fatal: the editor opens the files as they are.
    match frameever_recording::track_heal::heal_stretched_tracks(path) {
        Ok(true) => tracing::info!(?path, "Healed recording tracks"),
        Ok(false) => {}
        Err(error) => tracing::warn!(?path, "Track heal check failed: {error:#}"),
    }

    let meta = RecordingMeta::load_for_project(path)
        .map_err(|error| t!("Failed to load recording meta: {error}", error = error))?;

    let RecordingMetaInner::Studio(studio) = &meta.inner else {
        return Err(t!("Cannot edit non-studio recordings").to_string());
    };

    let (segment_count, has_camera, multiple_recording_segments) = match studio.as_ref() {
        StudioRecordingMeta::SingleSegment { segment } => (1, segment.camera.is_some(), false),
        StudioRecordingMeta::MultipleSegments { inner } => (
            inner.segments.len(),
            inner.segments.iter().any(|s| s.camera.is_some()),
            inner.segments.len() > 1,
        ),
    };

    // `hasMicrophone` reads `audio` on a single-segment recording and `mic` on
    // a multi-segment one; `hasSystemAudio` is a multi-segment concept only
    // (`ED/context.ts:1776-1783`).
    let (has_microphone, has_system_audio) = match studio.as_ref() {
        StudioRecordingMeta::SingleSegment { segment } => (segment.audio.is_some(), false),
        StudioRecordingMeta::MultipleSegments { inner } => {
            inner.segments.first().map_or((false, false), |segment| {
                (segment.mic.is_some(), segment.system_audio.is_some())
            })
        }
    };

    if segment_count == 0 {
        return Err(
            t!("Recording has no segments. It may need to be recovered first.").to_string(),
        );
    }

    // The panicking call, contained. `AssertUnwindSafe` because neither
    // borrow escapes the closure and nothing is left half-mutated by an
    // unwind here -- the value is constructed and dropped inside it.
    let owned_path = path.to_path_buf();
    let recordings = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ProjectRecordingsMeta::new(&owned_path, studio.as_ref())
    }))
    .map_err(|_| {
        t!("This recording's video tracks could not be opened. The bundle looks damaged.")
            .to_string()
    })?
    .map_err(|error| {
        t!(
            "Failed to read this recording's media: {error}",
            error = error
        )
    })?;
    let recordings = Arc::new(recordings);

    // `RecordingMeta::project_config()` loads `project-config.json` (falling
    // back to the default) and overlays `captions.json` -- the same read
    // `EditorInstance::new` starts from, so the timeline shown here is the one
    // that will be rendered.
    let mut config = meta.project_config();
    // With no persisted timeline `EditorInstance::new` synthesises one from
    // the per-segment display durations (`editor_instance.rs:210-230`) and
    // writes it back. Synthesise the same shape here so the strip is not empty
    // for the second or two before the instance exists -- the timeline the
    // instance hands over then replaces it wholesale.
    if config.timeline.is_none() {
        config.timeline = Some(frameever_project::TimelineConfiguration {
            segments: recordings
                .segments
                .iter()
                .enumerate()
                .map(|(index, segment)| frameever_project::TimelineSegment {
                    recording_clip: index as u32,
                    timescale: 1.0,
                    start: 0.0,
                    end: segment.duration(),
                    name: None,
                    speed_audio_mode: None,
                    hide_cursor: None,
                    voice_eq: None,
                    volume: None,
                })
                .collect(),
            // `TimelineConfiguration` has no `Default`, so the eight other
            // track vectors are spelled out empty.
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

    let timeline = TimelineModel::build(&config, has_camera, multiple_recording_segments);
    let duration = timeline.total_duration;
    let clip_display_durations: Vec<f64> = recordings
        .segments
        .iter()
        .map(|segment| segment.display.duration)
        .collect();
    let mut chapter_markers = frameever_utils::storage::chapter_markers(path);
    frameever_utils::storage::shift_chapter_markers(
        &mut chapter_markers,
        &clip_display_durations,
        &frameever_project::pending_late_audio_shifts(&config, studio.as_ref()),
    );

    Ok(ProjectSummary {
        recordings: recordings.clone(),
        pretty_name: meta.pretty_name.clone(),
        timeline,
        duration: duration.max(0.0),
        has_camera,
        has_cursor_data: has_recorded_cursor_data(&meta, studio.as_ref()),
        has_keyboard_data: frameever_project::has_recorded_keyboard_events(&meta),
        recorded_cursor_family: recorded_cursor_family(studio.as_ref()),
        clip_display_durations,
        chapter_markers,
        recording_duration: recordings.duration(),
        multiple_clips: multiple_recording_segments,
        has_microphone,
        has_system_audio,
        audio_only: studio.is_audio_only(),
        mic_channels: recordings
            .segments
            .first()
            .and_then(|segment| segment.mic.as_ref())
            .map(|mic| mic.channels),
        recording_clips: recordings.segments.len(),
        blank: studio.is_blank(),
        recorded_fps: match studio.as_ref() {
            StudioRecordingMeta::SingleSegment { segment } => vec![(
                segment.display.fps,
                segment.camera.as_ref().map(|camera| camera.fps),
            )],
            StudioRecordingMeta::MultipleSegments { inner } => inner
                .segments
                .iter()
                .map(|segment| {
                    (
                        segment.display.fps,
                        segment.camera.as_ref().map(|camera| camera.fps),
                    )
                })
                .collect(),
        },
    })
}

const NO_AUTO_ZOOM_CLICKS_MESSAGE: &str =
    n!("No clicks found to zoom into. Drag across the lane to add one.");

fn new_zoom_amount(auto_zoom_version: u32) -> f64 {
    f64::from(crate::store::GeneralSettings::load().zoom_amount_for(auto_zoom_version))
}

fn load_recording_clicks(
    project_path: &std::path::Path,
) -> Vec<Vec<frameever_project::CursorClickEvent>> {
    let Ok(meta) = RecordingMeta::load_for_project(project_path) else {
        return Vec::new();
    };
    let RecordingMetaInner::Studio(studio) = &meta.inner else {
        return Vec::new();
    };
    let load = |cursor: Option<PathBuf>| {
        cursor
            .and_then(|cursor| frameever_project::CursorEvents::load_clicks_from_file(&cursor).ok())
            .unwrap_or_default()
    };
    match &**studio {
        StudioRecordingMeta::SingleSegment { segment } => {
            vec![load(
                segment.cursor.as_ref().map(|cursor| meta.path(cursor)),
            )]
        }
        StudioRecordingMeta::MultipleSegments { inner } => inner
            .segments
            .iter()
            .map(|segment| load(segment.cursor.as_ref().map(|cursor| meta.path(cursor))))
            .collect(),
    }
}

fn has_recorded_cursor_data(meta: &RecordingMeta, studio: &StudioRecordingMeta) -> bool {
    match studio {
        StudioRecordingMeta::SingleSegment { segment } => segment
            .cursor
            .as_ref()
            .is_some_and(|cursor| meta.path(cursor).exists()),
        StudioRecordingMeta::MultipleSegments { inner } => inner.segments.iter().any(|segment| {
            segment
                .cursor
                .as_ref()
                .is_some_and(|cursor| meta.path(cursor).exists())
        }),
    }
}

/// The family the recording's own cursor shapes belong to.
///
/// Keyed by cursor id so the answer does not depend on `HashMap` iteration
/// order: a bundle whose shapes span two families would otherwise pick a
/// different card between two opens of the same recording.
fn recorded_cursor_family(studio: &StudioRecordingMeta) -> Option<CursorFamily> {
    let StudioRecordingMeta::MultipleSegments { inner } = studio else {
        return None;
    };
    let Cursors::Correct(cursors) = &inner.cursors else {
        return None;
    };
    let mut ids: Vec<_> = cursors.keys().collect();
    ids.sort();
    ids.into_iter()
        .find_map(|id| cursors.get(id).and_then(|cursor| cursor.shape))
        .map(|shape| shape.family())
}

/// One rendered frame, lifted into gpui's sprite atlas.
///
/// Two conversions, both mandatory:
///
/// * **un-padding.** `RenderedFrame.data` is `padded_bytes_per_row * height`
///   bytes, where the stride is rounded up to wgpu's 256-byte
///   `COPY_BYTES_PER_ROW_ALIGNMENT` -- 1080x702 arrives as 4352 bytes per row,
///   not 4320. Feeding the padded buffer to `from_raw` gives a sheared image.
/// * **RGBA -> BGRA.** The render target is `Rgba8Unorm`
///   (`frame_pipeline.rs:809-827`) and gpui's atlas expects BGRA, the same
///   swap `library::decode_thumbnail` does after decoding a thumbnail.
pub fn frame_image(frame: &RenderedFrame) -> Option<Arc<RenderImage>> {
    let tight = frameever_gpui_kernels::frame::unpad_rgba_to_bgra(
        &frame.data,
        frame.width as usize,
        frame.padded_bytes_per_row as usize,
        frame.height as usize,
    )?;
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, tight)?;
    Some(Arc::new(RenderImage::new(smallvec::smallvec![
        image::Frame::new(buffer)
    ])))
}

/// What the frame pump hands the window.
#[derive(Clone)]
pub(crate) enum EditorPreviewFrame {
    Image(Arc<RenderImage>),
    #[cfg(not(target_os = "macos"))]
    Stream(gpui::StreamingImage),
    #[cfg(target_os = "macos")]
    Surface(CVPixelBuffer),
}

pub(crate) enum ArrivingFrame {
    Ready(EditorPreviewFrame),
    #[cfg(not(target_os = "macos"))]
    Rgba(RenderedFrame),
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn frame_can_stream(frame: &RenderedFrame) -> bool {
    let stride = frame.padded_bytes_per_row as usize;
    let Some(row_bytes) = (frame.width as usize).checked_mul(4) else {
        return false;
    };
    frame.width > 0
        && frame.height > 0
        && i32::try_from(frame.width).is_ok()
        && i32::try_from(frame.height).is_ok()
        && stride >= row_bytes
        && stride.is_multiple_of(4)
        && stride
            .checked_mul(frame.height as usize)
            .is_some_and(|bytes| frame.data.len() >= bytes)
}

#[cfg(not(target_os = "macos"))]
fn stream_frame(stream: &gpui::StreamingImage, frame: RenderedFrame) -> bool {
    if !frame_can_stream(&frame) {
        return false;
    }
    let size = gpui::size(
        gpui::DevicePixels(frame.width as i32),
        gpui::DevicePixels(frame.height as i32),
    );
    let stride = frame.padded_bytes_per_row as usize;
    let streamed = match Arc::try_unwrap(frame.data) {
        Ok(rows) => stream.set_frame(size, stride, rows).map(drop),
        Err(rows) => stream.copy_frame(size, stride, &rows),
    };
    if let Err(error) = &streamed {
        tracing::warn!(%error, "a rendered frame could not be streamed to the preview");
    }
    streamed.is_ok()
}

impl EditorPreviewFrame {
    pub(crate) fn paint(&self, bounds: gpui::Bounds<Pixels>, radius: Pixels, window: &mut Window) {
        let corners = gpui::Corners::all(radius);
        match self {
            Self::Image(image) => {
                let _ = window.paint_image(bounds, bounds, corners, Arc::clone(image), 0, false);
            }
            #[cfg(not(target_os = "macos"))]
            Self::Stream(stream) => {
                let _ = window.paint_streaming_image(bounds, corners, stream, false);
            }
            #[cfg(target_os = "macos")]
            Self::Surface(surface) => window.paint_surface_fitted(
                bounds,
                bounds,
                corners,
                crate::platform::gpui_pixel_buffer(surface),
            ),
        }
    }
}

/// The stage's rounded preview: radius and the hairline ring around it.
const PREVIEW_RADIUS: f32 = 6.;

/// The breathing room between the fitted frame and the card. [`letterbox`] --
/// which the crop dialog shares -- already eats `PLAYER_CANVAS_PADDING`, so the
/// stage only has to inset the remainder before fitting.
const PLAYER_STAGE_PADDING: f32 = 16.;
const STAGE_INSET: f32 = PLAYER_STAGE_PADDING - PLAYER_CANVAS_PADDING;

const SHARP_PREVIEW_IDLE: Duration = Duration::from_millis(150);
const SHARP_PREVIEW_ENGINE_WAIT: Duration = Duration::from_millis(500);
const SHARP_PREVIEW_ENGINE_POLL: Duration = Duration::from_millis(10);

type PreviewRequests = tokio::sync::watch::Receiver<Option<(u32, u32, XY<u32>)>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SharpPreview {
    Scheduled,
    Playing,
    ChosenQuality,
    Handoff,
    NoEngine,
    NoCanvas,
    AlreadySharp,
}

fn toolbar_is_compact(player_width: f32) -> bool {
    player_width < TOOLBAR_LABELS_MIN_PLAYER_WIDTH
}

fn compare_redraw_size(
    shown: (f32, f32),
    canvas: Option<[u32; 2]>,
    interactive: XY<u32>,
) -> XY<u32> {
    let sharp = shown.0 > interactive.x as f32 || shown.1 > interactive.y as f32;
    match canvas {
        Some(canvas) if sharp => XY::new(canvas[0], canvas[1]),
        _ => interactive,
    }
}

fn paused_redraw_size(sharpens: bool, canvas: [u32; 2], interactive: XY<u32>) -> XY<u32> {
    if sharpens {
        XY::new(canvas[0], canvas[1])
    } else {
        interactive
    }
}

pub(crate) type PreviewCanvasPx = Rc<std::cell::Cell<Option<[u32; 2]>>>;

#[derive(Default)]
pub(crate) struct PreviewPaints {
    painted: std::cell::Cell<u64>,
    waiting: std::cell::Cell<bool>,
}

struct WaitingFrame<T> {
    waiting: Option<T>,
    since_collision: u32,
}

const COLLISION_WINDOW: u32 = 60;

impl<T> Default for WaitingFrame<T> {
    fn default() -> Self {
        Self {
            waiting: None,
            since_collision: u32::MAX,
        }
    }
}

impl<T> WaitingFrame<T> {
    fn arrive(&mut self, frame: T, may_wait: bool, previous_unpainted: bool) -> [Option<T>; 2] {
        let earlier = self.waiting.take();
        if !may_wait {
            self.since_collision = u32::MAX;
            return [earlier, Some(frame)];
        }
        let collided = previous_unpainted || earlier.is_some();
        let repeated = earlier.is_some() || self.since_collision < COLLISION_WINDOW;
        self.since_collision = if collided {
            0
        } else {
            self.since_collision.saturating_add(1)
        };
        if collided && repeated {
            self.waiting = Some(frame);
            [earlier, None]
        } else {
            [earlier, Some(frame)]
        }
    }

    fn take(&mut self) -> Option<T> {
        self.waiting.take()
    }

    fn is_some(&self) -> bool {
        self.waiting.is_some()
    }
}

struct PreviewFrameView {
    frame: Option<EditorPreviewFrame>,
    frame_size: (f32, f32),
    frame_rect: crate::editor_canvas::CanvasRect,
    canvas_px: PreviewCanvasPx,
    paints: Rc<PreviewPaints>,
    editor: WeakEntity<EditorWindow>,
    stats: Option<Arc<PumpStats>>,
    frame_sequence: u64,
    frame_number: u32,
}

impl PreviewFrameView {
    fn new(
        frame_rect: crate::editor_canvas::CanvasRect,
        canvas_px: PreviewCanvasPx,
        paints: Rc<PreviewPaints>,
        editor: WeakEntity<EditorWindow>,
    ) -> Self {
        Self {
            frame: None,
            frame_size: (1920., 1080.),
            frame_rect,
            canvas_px,
            paints,
            editor,
            stats: None,
            frame_sequence: 0,
            frame_number: 0,
        }
    }

    fn set_frame(
        &mut self,
        frame: EditorPreviewFrame,
        frame_number: u32,
        frame_size: (f32, f32),
        stats: Option<Arc<PumpStats>>,
        cx: &mut Context<Self>,
    ) -> Option<EditorPreviewFrame> {
        self.frame_size = frame_size;
        self.stats = stats;
        self.frame_sequence = self.frame_sequence.wrapping_add(1);
        self.frame_number = frame_number;
        crate::editor_latency::mark(
            crate::editor_latency::Stage::Arrived,
            frame_number,
            self.frame_sequence,
        );
        crate::editor_latency::sized(
            self.frame_sequence,
            [frame_size.0 as u32, frame_size.1 as u32],
        );
        let previous = self.frame.replace(frame);
        cx.notify();
        previous
    }
}

impl Render for PreviewFrameView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = self.frame.clone() else {
            return div().size_full().into_any_element();
        };
        let frame_size = self.frame_size;
        let frame_rect = self.frame_rect.clone();
        let canvas_px = self.canvas_px.clone();
        let paints = self.paints.clone();
        let editor = self.editor.clone();
        let painted = self.stats.clone();
        let frame_sequence = self.frame_sequence;
        let frame_number = self.frame_number;

        gpui::canvas(
            |bounds, _window, _cx| bounds,
            move |_, bounds, window, cx| {
                let container_width: f32 = bounds.size.width.into();
                let container_height: f32 = bounds.size.height.into();
                let (width, height) = letterbox(
                    (
                        (container_width - STAGE_INSET * 2.).max(0.),
                        (container_height - STAGE_INSET * 2.).max(0.),
                    ),
                    frame_size,
                );
                let fitted = gpui::Bounds {
                    origin: gpui::point(
                        bounds.origin.x + px((container_width - width) / 2.),
                        bounds.origin.y + px((container_height - height) / 2.),
                    ),
                    size: gpui::size(px(width), px(height)),
                };
                frame_rect.set(Some(crate::editor_canvas::PlayerFrame {
                    container: bounds,
                    frame: fitted,
                }));
                let scale = window.scale_factor() * crate::editor_latency::backing_scale();
                let device = [
                    (width * scale).round() as u32,
                    (height * scale).round() as u32,
                ];
                if canvas_px.replace(Some(device)) != Some(device) {
                    let editor = editor.clone();
                    cx.defer(move |cx| {
                        let _ = editor.update(cx, |editor, cx| {
                            editor.schedule_sharp_preview(SHARP_PREVIEW_IDLE, cx);
                        });
                    });
                }
                let radius = px(PREVIEW_RADIUS);
                window.paint_quad(gpui::fill(fitted, gpui::black()).corner_radii(radius));
                frame.paint(fitted, radius, window);
                window.paint_quad(gpui::quad(
                    fitted,
                    gpui::Corners::all(radius),
                    gpui::transparent_black(),
                    gpui::Edges::all(px(1.)),
                    gpui::hsla(0., 0., 0., 0.12),
                    gpui::BorderStyle::Solid,
                ));
                if let Some(stats) = &painted {
                    stats.record_paint(frame_sequence);
                }
                crate::editor_latency::mark(
                    crate::editor_latency::Stage::Painted,
                    frame_number,
                    frame_sequence,
                );
                paints.painted.set(frame_sequence);
                if paints.waiting.get() {
                    let editor = editor.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = editor.update(cx, |editor, cx| {
                            editor.show_waiting_frame(window, cx);
                        });
                    });
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum EditorSection {
    Header,
    Toolbar,
    Transport,
    Sidebar,
    Timeline,
    TimelineOverlay,
}

struct EditorSectionView {
    editor: WeakEntity<EditorWindow>,
    section: EditorSection,
    _editor_subscription: Subscription,
}

impl EditorSectionView {
    fn new(editor: &Entity<EditorWindow>, section: EditorSection, cx: &mut Context<Self>) -> Self {
        let editor_subscription = cx.observe(editor, |_, _, cx| cx.notify());
        Self {
            editor: editor.downgrade(),
            section,
            _editor_subscription: editor_subscription,
        }
    }
}

impl Render for EditorSectionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        editor.update(cx, |editor, cx| {
            match self.section {
                EditorSection::Header => editor.render_header(window, cx).into_any_element(),
                EditorSection::Toolbar => {
                    editor.render_player_toolbar(window, cx).into_any_element()
                }
                EditorSection::Transport => editor.render_transport(window, cx).into_any_element(),
                // The Clips layout mode swaps the config sidebar's column for the
                // clips sidebar; the config sidebar is hidden, not destroyed
                // (`Editor.tsx:728-747`).
                EditorSection::Sidebar => {
                    if !editor.visual_ready() {
                        return editor.render_preparing_sidebar(!matches!(
                            editor.state,
                            LoadState::Failed(_)
                        ));
                    }
                    let sidebar = editor.render_side_panel(window, cx);
                    loading::reveal(
                        "editor-sidebar-ready",
                        sidebar,
                        editor.render_preparing_sidebar(false),
                    )
                }
                EditorSection::Timeline => {
                    let viewport_width: f32 = window.viewport_size().width.into();
                    let viewport_height: f32 = window.viewport_size().height.into();
                    editor
                        .render_timeline(viewport_width, viewport_height, cx)
                        .into_any_element()
                }
                EditorSection::TimelineOverlay => {
                    let viewport_width: f32 = window.viewport_size().width.into();
                    editor.render_timeline_overlay(viewport_width, cx)
                }
            }
        })
    }
}

pub struct EditorFrame {
    pub(crate) frame: ArrivingFrame,
    pub layout: FrameLayout,
    /// `RenderedFrame.frame_number` -- which frame this picture actually is.
    /// Logged at debug so a seek can be checked against what it asked for.
    pub number: u32,
}

// ---------------------------------------------------------------------------
// Instrumentation
// ---------------------------------------------------------------------------

/// Counters along the frame pump, so a playback run can be *measured* rather
/// than eyeballed. Every stage between the renderer and the screen gets one,
/// because "playback is slow" has four different answers and they need
/// separating:
///
/// * `rendered` -- `frame_cb` invocations, i.e. frames the editor's renderer
///   actually produced. Compare with the engine's own `Playback stats`
///   `total_rendered` to see what the renderer's latest-wins drain discarded.
/// * `dropped` -- frames the pump's bounded channel refused because the UI was
///   behind.
/// * `presented` -- frames delivered to [`EditorWindow::frame_arrived`],
///   which can be replaced by another frame before the next canvas paint.
/// * `painted_frames` -- distinct delivered frames submitted by the canvas.
///   This excludes repeat paints but does not prove physical display scanout.
/// * `painted` -- *paints* of the preview canvas, not frames. The window also
///   repaints for the clock and the playhead, so this runs ahead of
///   `presented` (~1.65x during playback) and must never be reported as fps.
///   It is here to show the invalidation cost, and because a `painted` that
///   fell *below* `presented` would mean gpui was coalescing frames away.
/// * `convert_nanos` / `convert_samples` -- the cost of [`frame_image`], which
///   is the CPU-vs-zero-copy decision's evidence.
#[derive(Default, Debug)]
pub struct PumpStats {
    pub rendered: AtomicU64,
    pub dropped: AtomicU64,
    pub presented: AtomicU64,
    pub painted: AtomicU64,
    pub painted_frames: AtomicU64,
    last_painted_sequence: AtomicU64,
    pub convert_nanos: AtomicU64,
    pub convert_samples: AtomicU64,
}

/// A read of every counter at one instant. Deltas between two of these are
/// what a run reports; the counters themselves are cumulative for the window's
/// whole life.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsSnapshot {
    pub rendered: u64,
    pub dropped: u64,
    pub presented: u64,
    pub painted: u64,
    pub painted_frames: u64,
    pub convert_nanos: u64,
    pub convert_samples: u64,
}

impl PumpStats {
    fn record_paint(&self, frame_sequence: u64) {
        self.painted.fetch_add(1, Ordering::Relaxed);
        if self
            .last_painted_sequence
            .swap(frame_sequence, Ordering::Relaxed)
            != frame_sequence
        {
            self.painted_frames.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            rendered: self.rendered.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            presented: self.presented.load(Ordering::Relaxed),
            painted: self.painted.load(Ordering::Relaxed),
            painted_frames: self.painted_frames.load(Ordering::Relaxed),
            convert_nanos: self.convert_nanos.load(Ordering::Relaxed),
            convert_samples: self.convert_samples.load(Ordering::Relaxed),
        }
    }
}

impl StatsSnapshot {
    pub fn since(self, before: StatsSnapshot) -> StatsSnapshot {
        StatsSnapshot {
            rendered: self.rendered.saturating_sub(before.rendered),
            dropped: self.dropped.saturating_sub(before.dropped),
            presented: self.presented.saturating_sub(before.presented),
            painted: self.painted.saturating_sub(before.painted),
            painted_frames: self.painted_frames.saturating_sub(before.painted_frames),
            convert_nanos: self.convert_nanos.saturating_sub(before.convert_nanos),
            convert_samples: self.convert_samples.saturating_sub(before.convert_samples),
        }
    }

    /// Average `frame_image` cost, in microseconds.
    pub fn convert_micros(self) -> f64 {
        if self.convert_samples == 0 {
            return 0.0;
        }
        self.convert_nanos as f64 / self.convert_samples as f64 / 1000.0
    }

    /// The one line the perf gate asks for, plus the stage breakdown that says
    /// *where* a shortfall happened.
    ///
    /// `fps` is **delivered** frames per second -- distinct pictures that
    /// reached the window, including frames replaced before painting.
    /// `paint_submitted_fps` counts distinct frames the canvas painted.
    /// `paints` is deliberately separate and is *not* a
    /// frame rate: the window also repaints for the playhead and the clock, so
    /// it runs ahead of the frame count and would flatter the number.
    pub fn report(self, seconds: f64) -> String {
        let seconds = seconds.max(0.001);
        format!(
            "playback fps={:.1} frames={} dropped={} (rendered={} rendered_fps={:.1} paints={} \
             convert_avg={:.0}us over {:.2}s painted_frames={} paint_submitted_fps={:.1})",
            self.presented as f64 / seconds,
            self.presented,
            self.dropped,
            self.rendered,
            self.rendered as f64 / seconds,
            self.painted,
            self.convert_micros(),
            seconds,
            self.painted_frames,
            self.painted_frames as f64 / seconds,
        )
    }
}

// ---------------------------------------------------------------------------
// The playhead signal
// ---------------------------------------------------------------------------

pub struct PlayheadSignal {
    position: AtomicU32,
    wake: flume::Sender<()>,
}

impl PlayheadSignal {
    pub fn new() -> (Arc<Self>, flume::Receiver<()>) {
        let (wake, rx) = flume::bounded(1);
        (
            Arc::new(Self {
                position: AtomicU32::new(0),
                wake,
            }),
            rx,
        )
    }

    pub fn position(&self) -> u32 {
        self.position.load(Ordering::Relaxed)
    }
}

/// The `on_state_change` E1 left as `|_state| {}`.
pub fn make_state_callback(
    signal: Arc<PlayheadSignal>,
) -> impl Fn(&EditorState) + Send + Sync + 'static {
    move |state: &EditorState| {
        signal
            .position
            .store(state.playhead_position, Ordering::Relaxed);
        let _ = signal.wake.try_send(());
    }
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

/// The transport as a *desired state* rather than a command stream.
///
/// Every UI action writes this and pokes the driver; the driver applies the
/// difference between it and what the engine is actually doing. Latest-wins
/// state cannot queue up a backlog of stale positions, which is the property
/// the source built by hand with `beginRulerScrub`'s
/// `seekInFlight`/`seekQueued` (`Timeline/index.tsx:890-909`). Where the
/// source then pays a stop/seek/restart round trip per applied seek
/// (`Timeline/index.tsx:829-853`), the driver seeks the running engine in
/// place (`PlaybackHandle::seek`) and restarts only when the engine is not
/// running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Desired {
    pub playing: bool,
    /// The frame the *last* seek asked for, with a generation so that seeking
    /// to the frame you are already on still re-applies.
    pub seek: Option<u32>,
    pub seek_gen: u64,
    pub resolution: XY<u32>,
}

impl Default for Desired {
    fn default() -> Self {
        Self {
            playing: false,
            seek: None,
            seek_gen: 0,
            resolution: default_preview_resolution(),
        }
    }
}

/// The UI half. Cheap to clone, safe to call from the main thread: writing it
/// takes an uncontended `Mutex` and a `try_send` on a one-slot channel.
#[derive(Clone)]
pub struct TransportHandle {
    desired: Arc<Mutex<Desired>>,
    wake: flume::Sender<()>,
}

/// The driver half, handed to [`run_transport`] on the tokio runtime.
///
/// `engine_stopped` is the driver's one message back to the window: the
/// engine went away on its own -- end of timeline, warmup abort, error --
/// while the desired state still said playing. The UI answers by running its
/// ordinary pause path, so `Desired` stays written by the UI alone and the
/// driver never mutates it.
pub struct TransportDriver {
    desired: Arc<Mutex<Desired>>,
    wake: flume::Receiver<()>,
    engine_stopped: flume::Sender<()>,
}

pub fn transport() -> (TransportHandle, TransportDriver, flume::Receiver<()>) {
    let desired = Arc::new(Mutex::new(Desired::default()));
    let (tx, rx) = flume::bounded(1);
    let (stopped_tx, stopped_rx) = flume::bounded(1);
    (
        TransportHandle {
            desired: desired.clone(),
            wake: tx,
        },
        TransportDriver {
            desired,
            wake: rx,
            engine_stopped: stopped_tx,
        },
        stopped_rx,
    )
}

impl TransportHandle {
    fn modify(&self, change: impl FnOnce(&mut Desired)) {
        {
            let mut desired = self
                .desired
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            change(&mut desired);
        }
        // A full channel means the driver has not read the previous poke yet,
        // and it will read the *latest* state when it does -- so dropping this
        // one loses nothing.
        let _ = self.wake.try_send(());
    }

    /// `seekTo(frame)` then `startPlayback(FPS, previewResolutionBase())` --
    /// the shape every play in `handlePlayPauseClick` takes
    /// (`Player.tsx:212-233`).
    pub fn set_resolution(&self, resolution: XY<u32>) {
        self.modify(|desired| desired.resolution = resolution);
    }

    pub fn play_from(&self, frame: u32) {
        self.modify(|desired| {
            desired.playing = true;
            desired.seek = Some(frame);
            desired.seek_gen += 1;
        });
    }

    /// `stopPlayback()`: `state.playback_task.take().map(|h| h.stop())`.
    pub fn pause(&self) {
        self.modify(|desired| desired.playing = false);
    }

    /// A paused seek: move `playhead_position` *and* push `preview_tx`, which
    /// is the only thing that produces a picture.
    pub fn seek(&self, frame: u32) {
        self.modify(|desired| {
            desired.seek = Some(frame);
            desired.seek_gen += 1;
        });
    }
}

/// Apply the desired transport state to the instance, forever.
///
/// Runs on the tokio runtime because every call here locks
/// `instance.state` -- `start_playback` also decodes the project's music
/// tracks before it can begin. None of it may happen on the UI thread.
pub async fn run_transport(instance: Arc<EditorInstance>, driver: TransportDriver) {
    let fps = EDITOR_PREVIEW_FPS;
    let mut applied_playing = false;
    let mut applied_gen = 0u64;
    // The engine's own liveness, epoch-guarded inside `EditorInstance` so a
    // deliberate stop/start transition can never masquerade as a death.
    let mut active_rx = instance.playback_watch();
    active_rx.mark_unchanged();

    loop {
        tokio::select! {
            wake = driver.wake.recv_async() => {
                if wake.is_err() {
                    break;
                }
            }
            changed = active_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let active = *active_rx.borrow_and_update();
                if active && instance.preparing_adoption().is_some() {
                    applied_playing = true;
                }
                // A false while this driver believes it is playing is an
                // engine-initiated stop: the driver marks the engine gone and
                // tells the window, which answers through its ordinary pause
                // path (so `Desired` remains UI-owned). A deliberate stop
                // below flips `applied_playing` first, so it never lands here.
                if !active && applied_playing {
                    tracing::debug!("engine stopped without a pause request");
                    applied_playing = false;
                    let _ = driver.engine_stopped.try_send(());
                }
                continue;
            }
        }

        let want = *driver
            .desired
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let seeking = want.seek_gen != applied_gen;

        // A pause stops the engine outright. A seek no longer does: the
        // engine holds a live-seek input (`PlaybackHandle::seek`), so
        // scrubbing during playback re-anchors the running engine in place
        // instead of paying stop/warmup/audio-attach per tick -- the round
        // trip the source pays in `seekPlayheadTo`
        // (`Timeline/index.tsx:829-853`).
        if applied_playing && !want.playing {
            applied_playing = false;
            let handle = {
                let mut state = instance.state.lock().await;
                state.playback_task.take()
            };
            if let Some(handle) = handle {
                handle.stop();
            }
        }

        if seeking {
            applied_gen = want.seek_gen;
            if let Some(frame) = want.seek {
                if want.playing && applied_playing {
                    if !instance.seek_playback(frame).await {
                        // The engine died between the UI's write and this
                        // apply. Clean up the dead handle and fall through to
                        // the restart below, which begins from this playhead.
                        applied_playing = false;
                        let handle = {
                            let mut state = instance.state.lock().await;
                            state.playback_task.take()
                        };
                        if let Some(handle) = handle {
                            handle.stop();
                        }
                        instance
                            .modify_and_emit_state(|state| state.playhead_position = frame)
                            .await;
                    }
                } else {
                    // `seek_to` (`lib.rs:4230`) -- moves the playhead the next
                    // `start_playback` will begin from, and renders nothing.
                    instance
                        .modify_and_emit_state(|state| state.playhead_position = frame)
                        .await;
                    if !want.playing {
                        // The repaint half, which `seek_to` does not do: the
                        // frontend emits `RenderFrameEvent` and Rust forwards
                        // it into `preview_tx` (`lib.rs:3009-3014,
                        // 6603-6614`).
                        request_frame(&instance, frame, want.resolution);
                    }
                }
            }
        }

        if want.playing && !applied_playing {
            match instance
                .start_playback_with_handle(fps, want.resolution, None)
                .await
            {
                Ok(_) => applied_playing = true,
                Err(error) => {
                    tracing::warn!(?error, "Editor playback could not start");
                    applied_playing = false;
                    let _ = driver.engine_stopped.try_send(());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

enum LoadState {
    /// `<Suspense fallback={<EditorSkeleton/>}>` plus the spinner at
    /// `Editor.tsx:216-217`; here, the same message the skeleton implies.
    Loading,
    Ready(Box<ProjectSummary>),
    /// `EditorErrorScreen` (`Editor.tsx:234-241, 282-289`).
    Failed(String),
}

/// A press or drag on the timeline.
///
/// The two are separate because the source's are: the ruler's own hit surface
/// scrubs continuously from the mousedown onwards (`beginRulerScrub`,
/// `Timeline/index.tsx:873-957`), while a press anywhere else in the timeline
/// seeks **once, on release, to the press position** -- `handleUpdatePlayhead`
/// is registered on mouseup but closes over the mousedown event
/// (`Timeline/index.tsx:1155-1169`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scrub {
    Ruler,
    Press { time: f64 },
}

const FADE_RESET_MIN_PX: f64 = 8.;

/// `PROJECT_SAVE_DEBOUNCE_MS` (`ED/context.ts:185`).
const PROJECT_SAVE_DEBOUNCE: Duration = Duration::from_millis(250);

/// Which edge -- or the whole box -- a live drag is moving.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DragKind {
    /// `SegmentContent`'s drag: the whole segment slides between its
    /// neighbours (`TL/MaskTrack.tsx:445-479`).
    Move {
        start: f64,
        end: f64,
        bounds: DragBounds,
    },
    /// `SegmentHandle position="start"`.
    TrimStart {
        start: f64,
        bounds: DragBounds,
    },
    /// `SegmentHandle position="end"`.
    TrimEnd {
        end: f64,
        bounds: DragBounds,
    },
    /// The clip track's own handles, which move a *recording*-domain edge
    /// scaled by the clip's timescale (`TL/ClipTrack.tsx:1134-1230`).
    ClipTrimStart {
        start: f64,
    },
    ClipTrimEnd {
        end: f64,
    },
    TransitionDuration {
        index: usize,
        initial: f64,
        grow: f64,
        kind: frameever_project::ClipTransitionType,
        from_body: bool,
    },
    /// `TL/ZoomTrack.tsx:188-295`: a press on bare zoom track, which becomes a
    /// segment either on the first move (dragged to length) or on release
    /// (the default one-`minDuration` box).
    CreateZoom {
        base_start: f64,
        base_end: f64,
        max: f64,
        min_duration: f64,
        created: Option<usize>,
    },
}

fn keep_drag_in_window(kind: DragKind, window: (f64, f64)) -> DragKind {
    match kind {
        DragKind::TrimStart { start, bounds } => DragKind::TrimStart {
            start,
            bounds: edits::window_trim_start_bounds(window, bounds),
        },
        DragKind::TrimEnd { end, bounds } => DragKind::TrimEnd {
            end,
            bounds: edits::window_trim_end_bounds(window, bounds),
        },
        DragKind::Move { start, end, bounds } => DragKind::Move {
            start,
            end,
            bounds: edits::window_move_bounds(window, (start, end), bounds),
        },
        other => other,
    }
}

/// One live pointer drag on a segment.
///
/// `createMouseDownDrag` (`TL/ZoomTrack.tsx:401-513` and its seven siblings) is
/// the shape: a press arms the drag, the *second* pointer position more than
/// 2px away promotes it to a move, and a release that never promoted is a
/// selection instead. `initialMouseX` is captured at promotion, not at the
/// press, so the first two pixels are a genuine dead zone.
#[derive(Clone, Copy, Debug)]
struct Drag {
    track: TrackKind,
    index: usize,
    kind: DragKind,
    down_x: f32,
    /// `initialMouseX` -- `None` until the drag promotes.
    origin_x: Option<f32>,
    moved: bool,
    /// The promotion threshold in pixels. 2 on every track that goes through
    /// `createMouseDownDrag` (`ZoomTrack.tsx:485`); 0 on the clip's handles,
    /// which bind `update` straight to `mousemove` and measure from the press.
    threshold: f32,
    /// Whether a release without movement selects. The clip's handles do not
    /// (their press never reaches `selectClip`).
    selects_on_click: bool,
    shift: bool,
    multi: bool,
    /// The time the press landed on, for the `handleUpdatePlayhead` a
    /// selection carries with it (`TL/ZoomTrack.tsx:478`).
    press_time: f64,
    /// Whether this drag took `projectHistory.pause()` and owes a resume.
    paused: bool,
}

#[derive(Clone, Copy, Debug)]
struct LaneReorder {
    source: TrackRow,
    target_index: usize,
    down_x: f32,
    down_y: f32,
    pointer_x: f32,
    pointer_y: f32,
    dragging: bool,
    paused: bool,
    autoscroll_pending: bool,
}

/// The recording-domain edges a clip handle is dragging, uncommitted.
#[derive(Clone, Copy, Debug)]
struct ClipDraft {
    index: usize,
    start_edge: bool,
    start: f64,
    end: f64,
}

/// One release animation: where every clip box was drawn when the pointer
/// came up, eased toward wherever the committed config puts it.
struct ClipReleaseAnim {
    from: Vec<(f64, f64)>,
    started: Instant,
    generation: u64,
}

pub struct EditorWindow {
    pub(crate) theme: Theme,
    pub(crate) project_path: PathBuf,
    state: LoadState,
    preparing_consumer: Option<crate::editor_preparing::PreparingConsumer>,
    preparing_candidate_frame: Option<u32>,
    preparing_retry_pending: bool,
    preparing_sequence: u64,
    preparing_presentation: Option<crate::editor_preparing::presentation::PreparingPresentation>,
    ordinary_handoff_frame: Option<u32>,
    #[cfg(debug_assertions)]
    preparing_auto_played: bool,
    #[cfg(debug_assertions)]
    preparing_frame_presented: bool,
    preparing_seed: Option<Arc<crate::editor_preparing::presentation::PreparingTimelineSeed>>,
    pub(crate) latest_frame: Option<EditorPreviewFrame>,
    #[cfg(not(target_os = "macos"))]
    preview_stream: gpui::StreamingImage,
    preview: Entity<PreviewFrameView>,
    preview_paints: Rc<PreviewPaints>,
    waiting_frame: WaitingFrame<(std::sync::Weak<EditorInstance>, EditorFrame)>,
    preview_canvas_px: PreviewCanvasPx,
    sharp_preview: Option<gpui::Task<()>>,
    paused_requests: Option<PreviewRequests>,
    enhanced_redraw_due: bool,
    preview_comparing: bool,
    #[cfg(test)]
    pub(crate) ready_without_engine: bool,
    header: Entity<EditorSectionView>,
    toolbar: Entity<EditorSectionView>,
    transport_controls: Entity<EditorSectionView>,
    transport_drawn: std::cell::Cell<Option<TransportClock>>,
    sidebar_view: Entity<EditorSectionView>,
    timeline_view: Entity<EditorSectionView>,
    timeline_overlay_view: Entity<EditorSectionView>,
    timeline_rows_key: std::cell::Cell<Option<TimelineRowsKey>>,
    timeline_drawn: TimelineView,
    pub(crate) frame_layout: Option<FrameLayout>,
    /// Kept alive for the window's lifetime: dropping the last `Arc` is what
    /// tears the decoders down, and `dispose()` on close does it explicitly.
    pub(crate) instance: Option<Arc<EditorInstance>>,
    focus: FocusHandle,
    palette: crate::command_palette::view::Slot,

    // -- Transport ----------------------------------------------------------
    /// `editorState.playing`.
    pub(crate) playing: bool,
    /// `editorState.playbackTime`, in seconds.
    pub(crate) playhead: f64,
    last_playhead_redraw: Instant,
    /// Whether the current play epoch has applied at least one engine sample.
    /// Every path that (re)starts the engine clears it -- `start_playback`,
    /// and `seek_to_time` while playing, which is a stop/seek/restart round
    /// trip in the driver -- and the first sample past the epoch's start
    /// frame sets it. Until then the drawn line must not extrapolate, because
    /// `last_playhead_redraw` still dates from the previous epoch. See
    /// [`playhead_extrapolation`].
    playhead_epoch_live: bool,
    /// The frame the current epoch's engine was told to start from. The
    /// driver's own seek echo and the engine's first tick both report exactly
    /// this frame, and neither proves frames are flowing yet -- only a sample
    /// past it arms extrapolation.
    playhead_epoch_start: u32,
    /// `totalDuration()`. Taken from the instance's own timeline once it
    /// exists, because that is the number the playback engine stops at
    /// (`playback.rs:560-570`, `TimelineConfiguration::duration`).
    total: f64,
    transport: Option<TransportHandle>,
    scrub: Option<Scrub>,
    stats: Option<Arc<PumpStats>>,
    /// Wall clock and counters at the moment playback started, so a run can be
    /// reported as a rate.
    play_mark: Option<(Instant, StatsSnapshot)>,

    // -- Timeline -----------------------------------------------------------
    /// Every track the strip draws.
    pub(crate) timeline: TimelineModel,
    /// The viewport, the hover ghost and the hovered track.
    pub(crate) view: TimelineView,
    playback_follow: timeline::PlaybackFollow,
    /// `onMount`'s `checkBounds` runs once, when the timeline first has a
    /// width (`TL/index.tsx:689-703`). There is no mount hook here, so the
    /// first render that knows both the width and the duration does it.
    fitted: bool,
    restore_transform: Option<Transform>,
    media_decode_stop: timeline::filmstrip::DecodeStop,
    music_waveforms_loading: std::collections::HashSet<SharedString>,
    /// The transport's zoom slider track rect, written by the slider's own
    /// prepaint canvas and read by the pointer maths.
    zoom_slider_track: ui::SliderTrack,
    /// A live drag on the zoom slider. Window-wide, the camera bubble's
    /// root-handler pattern -- a slider drag that leaves its 96px row keeps
    /// tracking.
    zoom_slider_drag: bool,

    // -- Editing (E4) --------------------------------------------------------
    /// The live project. Every edit mutates this, the watch channel carries it
    /// to the renderer, and the debounced save writes it. Seeded from the
    /// instance's own config once it exists -- `EditorInstance::new`
    /// synthesises a timeline for a raw bundle, so the pre-flight's is not the
    /// one being rendered.
    pub(crate) project: ProjectConfiguration,
    /// `projectHistory` (`ED/context.ts:1724`).
    pub(crate) history: ProjectHistory,
    pub(crate) input_record_present: std::cell::OnceCell<bool>,
    /// `editorState.timeline.selection`.
    pub(crate) selection: Option<Selection>,
    segment_clipboard: Option<edits::SegmentClipboard>,
    /// `editorState.timeline.interactMode === "split"`.
    split_mode: bool,
    /// `editorState.timeline.splitPreview` -- `(time, snapped)`.
    split_preview: Option<(f64, bool)>,
    /// The segment under the pointer: `(track, lane, index)`. This is the
    /// `group-hover` the trim handles' reveal hangs off.
    hovered_segment: Option<(TrackKind, u32, usize)>,
    scene_preview_time: Option<f64>,
    /// The gutter chip under the pointer, which is what reveals the red
    /// per-track delete button (`TL/index.tsx:1516-1546`, `group/icon`).
    hovered_gutter: Option<(TrackKind, u32)>,
    /// The live segment drag, if any.
    drag: Option<Drag>,
    lane_reorder: Option<LaneReorder>,
    full_screen_preview: bool,
    /// Generation guard for the 60Hz playback redraw ticker.
    playback_tick: u64,
    /// `isGeneratingAutoZoom` / `sessionDismissedGenerateZoomPrompt`
    /// (`TL/ZoomTrack.tsx:60-65`).
    generating_auto_zoom: bool,
    auto_zoom_message: Option<&'static str>,
    zoom_prompt_dismissed: bool,
    hovering_generate_zoom: bool,
    pub(crate) generating_keyboard: bool,
    pub(crate) keyboard_generation_message: Option<String>,
    clip_speed: Option<ClipSpeedMenu>,
    clip_speed_input: Option<Entity<ui::TextInputState>>,
    transition_popover: Option<transitions::TransitionPopover>,
    transition_drag_base: Option<TimelineConfiguration>,
    timeline_scroll: gpui::ScrollHandle,
    minimap_drag: Option<timeline::MinimapDrag>,
    /// Magnetic edges for the live drag: playhead, clip cuts and every other
    /// segment's edges, gathered once when the drag arms.
    drag_snap_targets: Vec<f64>,
    /// The target the drag is currently snapped onto, for the guide line.
    drag_snap_time: Option<f64>,
    /// Blip-style ghost trim: while a clip handle drags, only this draft
    /// moves -- the config is untouched until release, so nothing downstream
    /// shuffles mid-drag and nothing rebuilds or publishes per pointer move.
    clip_draft: Option<ClipDraft>,
    /// The release animation gliding the clip boxes from the ghost layout to
    /// the committed one.
    clip_anim: Option<ClipReleaseAnim>,
    clip_anim_generation: u64,
    /// `editorInstance.recordings.segments[i].display.duration`, which the clip
    /// trim clamps read (`TL/ClipTrack.tsx:1160-1162`).
    pub(crate) clip_display_durations: Vec<f64>,
    chapter_marks: crate::editor_chapter_marks::ChapterMarks,
    chapter_marks_panel: Option<chapter_marks::ChapterMarksPanel>,
    chapter_mark_name_input: Entity<ui::TextInputState>,
    chapter_marks_saved: Arc<std::sync::Mutex<Vec<frameever_utils::storage::ChapterMarker>>>,
    /// `editorInstance.recordingDuration` = `recordings.duration()`.
    recording_duration: f64,
    /// `meta().hasCamera` and "more than one recording clip", the two facts
    /// outside the config that [`TimelineModel::build`] needs. Kept so the
    /// model can be rebuilt after every edit.
    has_camera: bool,
    multiple_clips: bool,
    /// `ProjectSummary::recorded_cursor_family`, kept here because the cursor
    /// tab renders long before (and independently of) the load state's box.
    pub(crate) recorded_cursor_family: Option<CursorFamily>,
    /// The debounced `project-config.json` write, and the task driving it.
    pending_save: Rc<RefCell<PendingProjectSave>>,
    save_task: Option<gpui::Task<()>>,

    // -- Text fields (E5.5) ---------------------------------------------------
    /// `NameEditor` (`Header.tsx:276-330`). The value lives in
    /// `recording-meta.json`, not in `project-config.json`, so it is committed
    /// through `RecordingMeta::save_for_project` rather than through the
    /// project's own debounced write -- and, exactly as in the Tauri app, it is
    /// therefore not part of the project undo history.
    pub(crate) name_input: Entity<ui::TextInputState>,
    /// One hex field per `RgbInput` / `HexColorInput` the sidebar can show.
    /// The background tab's four exist up front; the tabs' and panels' are
    /// created on the first frame that draws them, because `TextInputState`
    /// needs a `&mut Window` and the sidebar renders from `&self`.
    pub(crate) hex_inputs: HashMap<crate::editor_sidebar::ColorTarget, Entity<ui::TextInputState>>,
    /// The colour picker popover's own hex field. One entity for the window:
    /// the popover edits one colour at a time, and its commits route through
    /// whatever `sidebar.color_target` is current.
    pub(crate) picker_hex: Entity<ui::TextInputState>,
    /// The preset create/rename dialogs' name field, shared between the two.
    preset_name_input: Entity<ui::TextInputState>,
    /// Every other text field the sidebar can show -- segment content, names,
    /// numeric boxes -- same lazy story, keyed by what it edits.
    pub(crate) fields: HashMap<crate::editor_panels::FieldKey, Entity<ui::TextInputState>>,
    /// Whether a field is currently holding a `history.pause()`, and which.
    pub(crate) field_editing: Option<crate::editor_panels::FieldKey>,
    _text_events: Vec<gpui::Subscription>,

    // -- Config sidebar (E5a) -------------------------------------------------
    /// The sidebar's own state: the tab, the background source panel, the
    /// collapsibles, the live slider drag and the colour panel. Everything it
    /// *writes* lives in `project` like every other edit.
    pub(crate) sidebar: crate::editor_sidebar::SidebarState,
    /// `generalSettings.data?.custom_cursor_capture2` -- the one shared-store
    /// setting the sidebar reads (`ConfigSidebar.tsx:5633, 6008`). The source
    /// resolves it through a `createResource` and never refetches inside the
    /// editor, so one read at open is the same behaviour.
    pub(crate) cursor_capture: bool,

    // -- Crop mode (E6) -------------------------------------------------------
    /// The open crop dialog, if any. `None` is `dialog().type !== "crop"`.
    pub(crate) crop: Option<crate::editor_crop::CropState>,
    /// `snapToRatio`, a `makePersisted` signal defaulting to `true`
    /// (`Editor.tsx:1143-1146`). It lives on the window rather than in the
    /// dialog so it survives a close, which is the closest thing to the
    /// source's `localStorage` this app has -- see the README deviation.
    pub(crate) crop_snap_to_ratio: bool,
    /// The crop box's painted rect, written from its own prepaint canvas and
    /// read by the pointer maths -- gpui has no `getBoundingClientRect`.
    pub(crate) crop_area_rect: ui::SliderTrack,

    // -- The canvas display drag (E6) -----------------------------------------
    /// The letterboxed frame rect the preview canvas last painted.
    pub(crate) player_frame_rect: crate::editor_canvas::CanvasRect,
    pub(crate) player_panel_bounds: ui::SliderTrack,
    blank_start: blank_start::BlankStart,
    blank_panel: blank_start::BlankPanel,
    pub(crate) player_panel_hovered: bool,
    /// `editorState.canvasSelection`.
    pub(crate) canvas_selection: Option<crate::editor_canvas::CanvasSelection>,
    /// `hovered` on `ElementBox` (`CanvasElementsOverlay.tsx:790`).
    pub(crate) hovered_canvas: Option<crate::editor_canvas::CanvasSelection>,
    /// The live display/camera drag.
    pub(crate) canvas_drag: Option<crate::editor_canvas::CanvasDrag>,
    pub(crate) video_divider_drag: Option<frameever_project::LayoutTarget>,
    pub(crate) video_reframe: crate::editor_canvas::reframe::ReframeState,
    pub(crate) video_header: Option<crate::editor_panels::VideoHeader>,
    /// `dragRects().display` -- the optimistic rect that follows the pointer
    /// at input rate while the rendered frame catches up.
    pub(crate) canvas_drag_rect: Option<crate::editor_canvas::NormRect>,
    /// `dragRects().camera`.
    pub(crate) canvas_drag_camera_rect: Option<crate::editor_canvas::NormRect>,
    pub(crate) canvas_overlay_rect: Option<crate::editor_canvas::NormRect>,
    /// `snapGuides()`.
    pub(crate) snap_guides: Vec<crate::editor_canvas::SnapGuide>,

    preview_quality: crate::store::EditorPreviewQuality,
    preview_speed: frameever_editor::PreviewSpeed,
    pub(crate) tracks: TrackLanes,
    toolbar_menu: Option<OpenToolbarMenu>,
    frame_controls: frame::FrameControls,
    add_track: Option<AddTrackMenu>,
    add_track_opens: usize,
    pub(crate) audio_picker: Option<crate::editor_audio::AudioPicker>,
    pub(crate) audio_picker_generation: u64,
    pub(crate) audio_import_pending: Option<u64>,
    audio_picker_request: Option<AudioImportRequest>,
    /// A transient line over the player: the one place an action that cannot
    /// apply says so (the editor has no toast host of its own).
    pub(crate) notice: Option<EditorNotice>,
    notice_seq: u64,
    /// While a shot is being auditioned, the time playback stops itself at.
    play_until: Option<f64>,
    /// The empty 3D lane's "How many shots?" picker, and the pill under the
    /// pointer in it or in the panel's Auto scene row -- which is what the
    /// lane draws its preview ghosts from.
    pub(crate) camera3d_picker: bool,
    pub(crate) camera3d_count_hover: Option<usize>,
    /// The user's drag on the resize grip. `None` means the card hugs its
    /// track rows and re-hugs whenever a track is added or removed.
    timeline_height_override: Option<f32>,
    initial_timeline_hug: Option<f32>,
    timeline_resize: Option<(f32, f32)>,
    sidebar_width_preference: f32,
    sidebar_resize: Option<(f32, f32)>,
    /// The header's Presets dropdown (`PresetsDropdown.tsx`), and whichever
    /// of its three dialogs is up. The dialog closes the menu when it opens,
    /// exactly as the Solid dialogs replace the dropdown.
    presets_menu: Option<PresetsMenu>,
    look_preview: Option<(usize, ProjectConfiguration)>,
    preset_dialog: Option<PresetDialog>,
    style_presets: style_preset_ui::StylePresetsState,
    pub(crate) shapes: crate::editor_shapes::ShapesState,
    caption_sync_signature: Option<u64>,
    pub(crate) export: Option<ExportUi>,
    /// The Clips layout mode (`ClipsSidebar.tsx`): while open, the config
    /// sidebar's column draws the clips sidebar instead.
    pub(crate) clips: crate::editor_clips::ClipsState,
    pub(crate) transcript: crate::transcript::TranscriptState,
    pub(crate) panel_window: gpui::AnyWindowHandle,
}

struct PresetsMenu {
    origin: gpui::Point<Pixels>,
    store: crate::presets::PresetsStore,
    /// An open per-preset submenu: which row, and where it was summoned.
    submenu: Option<(PresetRow, gpui::Point<Pixels>)>,
    scroll: gpui::ScrollHandle,
    look_images: Vec<Option<Arc<RenderImage>>>,
}

/// A row of the presets menu: the built-in Default, or a saved preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PresetRow {
    Default,
    Saved(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PresetDialog {
    Create { default: bool },
    Rename { index: usize },
    Delete { index: usize },
    Style(style_preset_ui::StyleDialog),
}

/// The add-track tray, computed once when it opens. It slides out of the
/// gutter's right edge with its bottom on the ruler's baseline (Kobalte
/// `placement: "right-end"` on the gutter anchor, `TrackManager.tsx`), so
/// every track type is on screen at once and nothing scrolls.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AddTrackMenu {
    left: Pixels,
    /// Distance from the window's bottom edge to the tray's bottom edge.
    bottom: Pixels,
    /// Bumped per open so the entrance animation replays each time.
    generation: usize,
    hovered: Option<TrackKind>,
}

const ADD_TRACK_TRAY_ANIMATION: Duration = Duration::from_millis(620);
const ADD_TRACK_TRAY_IN_MS: f32 = 220.;
const ADD_TRACK_TRAY_SLIDE: f32 = 12.;
const ADD_TRACK_TILE_DELAY_MS: f32 = 60.;
const ADD_TRACK_TILE_STAGGER_MS: f32 = 24.;
const ADD_TRACK_TILE_IN_MS: f32 = 320.;
const ADD_TRACK_TILE_SLIDE: f32 = 10.;

fn ease_out_quint(t: f32) -> f32 {
    1. - (1. - t).powi(5)
}

/// `cubic-bezier(0.34, 1.35, 0.64, 1)`-style overshoot: lands past 1 and
/// settles back, which is what makes the tiles feel like they pop in.
fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.35;
    let c3 = c1 + 1.;
    let x = t - 1.;
    1. + c3 * x * x * x + c1 * x * x
}

fn add_track_tray_progress(delta: f32) -> f32 {
    ease_out_quint(
        (delta * ADD_TRACK_TRAY_ANIMATION.as_millis() as f32 / ADD_TRACK_TRAY_IN_MS).clamp(0., 1.),
    )
}

fn add_track_tile_progress(delta: f32, index: usize) -> f32 {
    let elapsed = delta * ADD_TRACK_TRAY_ANIMATION.as_millis() as f32
        - ADD_TRACK_TILE_DELAY_MS
        - index as f32 * ADD_TRACK_TILE_STAGGER_MS;
    ease_out_back((elapsed / ADD_TRACK_TILE_IN_MS).clamp(0., 1.))
}

const CLIP_MENU_WIDTH: f32 = 300.;
/// Roughly the menu's laid-out height; only decides which side of its anchor
/// the card opens on.
const CLIP_MENU_HEIGHT_ESTIMATE: f32 = 468.;

/// The clip settings menu (`ClipSettingsControl`, `TL/ClipTrack.tsx`), opened
/// from the clip's cog or by right-clicking the clip.
#[derive(Clone, Copy)]
struct ClipSpeedMenu {
    index: usize,
    /// Left edge, clamped so the card stays inside the window.
    left: Pixels,
    anchor: ClipMenuAnchor,
}

#[derive(Clone, Copy, Debug)]
enum ClipMenuAnchor {
    /// Grows upward from just above the anchor point (the usual case: the
    /// timeline sits at the bottom of the window).
    Above { bottom: Pixels },
    /// Hangs below the anchor when there is no room above it.
    Below { top: Pixels },
}

fn clip_menu_placement(
    index: usize,
    origin: Point<Pixels>,
    viewport: gpui::Size<Pixels>,
) -> ClipSpeedMenu {
    let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
    let left = px((f32::from(origin.x) - 8.)
        .min(width - CLIP_MENU_WIDTH - 12.)
        .max(12.));
    let y = f32::from(origin.y);
    let room_above = y - 20.;
    let room_below = height - y - 20.;
    let anchor = if room_above >= CLIP_MENU_HEIGHT_ESTIMATE || room_above >= room_below {
        ClipMenuAnchor::Above {
            bottom: px(height - y + 8.),
        }
    } else {
        ClipMenuAnchor::Below { top: px(y + 8.) }
    };
    ClipSpeedMenu {
        index,
        left,
        anchor,
    }
}

enum ClipMenuTrailing {
    None,
    Hint(&'static str),
    Kbd(&'static str),
}

const CLIP_SPEED_PRESETS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0, 8.0];

fn parse_clip_speed(text: &str) -> Option<f64> {
    let number = text
        .trim()
        .trim_end_matches(['x', 'X', '×'])
        .trim()
        .replace(',', ".");
    let speed = number
        .parse::<f64>()
        .ok()
        .filter(|speed| speed.is_finite())?;
    let speed = (speed * 20.).round() / 20.;
    (0.25..=8.0).contains(&speed).then_some(speed)
}

fn custom_clip_speed_text(speed: f64) -> String {
    if CLIP_SPEED_PRESETS
        .iter()
        .any(|preset| (preset - speed).abs() < 1e-6)
    {
        String::new()
    } else {
        format!("{}", (speed * 100.).round() / 100.)
    }
}

fn format_clip_speed(speed: f64) -> String {
    if (speed - speed.round()).abs() < 1e-6 {
        format!("{}x", speed.round() as i32)
    } else {
        format!("{speed}x")
    }
}

fn clip_menu_section(theme: &Theme, label: &'static str) -> gpui::Div {
    div()
        .px(px(8.))
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(Hsla::from(theme.editor.text_3))
        .child(label)
}

fn clip_menu_toggle_row(
    theme: &Theme,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    description: &'static str,
    checked: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(gpui::Role::Switch)
        .aria_label(label)
        .aria_toggled(if checked {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .h(px(40.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(8.))
        .px(px(8.))
        .tab_index(0)
        .cursor_pointer()
        .hover(|this| this.bg(Hsla::from(theme.editor.ctl_hover)))
        .child(
            svg()
                .path(icon)
                .size(px(14.))
                .flex_none()
                .text_color(Hsla::from(if checked {
                    theme.foreground
                } else {
                    theme.editor.text_2
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(Hsla::from(theme.editor.text_1))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(Hsla::from(theme.editor.text_3))
                        .child(description),
                ),
        )
        .child(ui::Toggle::plain(
            theme,
            SharedString::from(format!("{id}-toggle")),
            checked,
        ))
}

fn clip_menu_row(
    theme: &Theme,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    trailing: ClipMenuTrailing,
    enabled: bool,
    danger: bool,
) -> gpui::Stateful<gpui::Div> {
    let red = Hsla::from(theme.danger_text);
    let red_wash = Hsla::from(theme.danger_tint);
    let text = if !enabled {
        Hsla::from(theme.editor.text_3)
    } else if danger {
        red
    } else {
        Hsla::from(theme.editor.text_1)
    };
    let icon_color = if !enabled {
        Hsla::from(theme.editor.text_3)
    } else if danger {
        red
    } else {
        Hsla::from(theme.editor.text_2)
    };
    let hover_bg = if danger {
        red_wash
    } else {
        Hsla::from(theme.editor.ctl_hover)
    };
    let row = div()
        .id(id)
        .role(gpui::Role::MenuItem)
        .aria_label(label)
        .h(px(32.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(8.))
        .px(px(8.))
        .text_size(px(12.5))
        .text_color(text)
        .when(enabled, |this| {
            this.tab_index(0)
                .cursor_pointer()
                .hover(move |this| this.bg(hover_bg))
        })
        .child(
            svg()
                .path(icon)
                .size(px(14.))
                .flex_none()
                .text_color(icon_color),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label),
        );
    match trailing {
        ClipMenuTrailing::Hint(hint) if !enabled => row.child(
            div()
                .flex_none()
                .text_size(px(10.5))
                .text_color(Hsla::from(theme.editor.text_3))
                .child(hint),
        ),
        ClipMenuTrailing::Kbd(key) if enabled => row.child(ui::KbdChip::row(theme, key)),
        _ => row,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolbarMenu {
    AspectRatio,
    Snapshot,
    PreviewSpeed,
    CaptionDownload,
    AddClips,
}

struct OpenToolbarMenu {
    kind: ToolbarMenu,
    state: ui::MenuState,
}

impl EditorWindow {
    pub fn new(project_path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::theme::bind_window(window, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.set_preview_comparing(false, cx);
                if let Some(crop) = this.crop.as_mut()
                    && crop.keys.release()
                {
                    cx.notify();
                }
                let minimap_canceled = this.minimap_drag.take().is_some();
                let lane_reorder_canceled = this.lane_reorder.is_some();
                if lane_reorder_canceled {
                    this.cancel_lane_reorder(cx);
                }
                if minimap_canceled {
                    cx.notify();
                }
            }
        })
        .detach();
        let path = project_path.clone();
        let window_id = window.window_handle().window_id();
        window.on_window_should_close(cx, move |window, cx| {
            let blocked = window.root::<Self>().flatten().and_then(|editor| {
                editor.update(cx, |editor, cx| {
                    if let Some(reason) = editor.busy_reason() {
                        return Some(reason.to_string());
                    }
                    editor.flush_pending_saves(cx).err()
                })
            });
            if let Some(message) = blocked {
                cx.spawn(async move |_| {
                    crate::platform::alert_dialog(t!("Recording retained"), &message);
                })
                .detach();
                return false;
            }
            let path = path.clone();
            cx.defer(move |cx| crate::app_windows::editor_closed(&path, window_id, cx));
            true
        });

        let name_input = cx.new(|cx| {
            let mut input = ui::TextInputState::single_line(window, cx);
            input.set_disabled(true, cx);
            input
        });
        let hex_targets = [
            crate::editor_sidebar::ColorTarget::BackgroundColor,
            crate::editor_sidebar::ColorTarget::GradientFrom,
            crate::editor_sidebar::ColorTarget::GradientTo,
            crate::editor_sidebar::ColorTarget::BorderColor,
        ];
        let hex_inputs: HashMap<_, _> = hex_targets
            .iter()
            .map(|target| {
                (
                    *target,
                    cx.new(|cx| ui::TextInputState::single_line(window, cx)),
                )
            })
            .collect();
        let mut text_events = vec![cx.subscribe_in(
            &name_input,
            window,
            |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                this.on_name_event(event, window, cx)
            },
        )];
        for (target, input) in &hex_inputs {
            let target = *target;
            text_events.push(cx.subscribe_in(
                input,
                window,
                move |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                    this.on_hex_event(target, event, window, cx)
                },
            ));
        }
        let picker_hex = cx.new(|cx| ui::TextInputState::single_line(window, cx));
        text_events.push(cx.subscribe_in(
            &picker_hex,
            window,
            |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                this.on_picker_hex_event(event, window, cx)
            },
        ));
        let preset_name_input = cx.new(|cx| {
            let mut input = ui::TextInputState::single_line(window, cx);
            input.set_placeholder(t!("Preset name"));
            input
        });
        text_events.push(cx.subscribe_in(
            &preset_name_input,
            window,
            |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| match event {
                ui::TextInputEvent::Confirmed => this.commit_preset_dialog(window, cx),
                ui::TextInputEvent::Cancelled => {
                    this.preset_dialog = None;
                    cx.notify();
                }
                _ => {}
            },
        ));
        let chapter_mark_name_input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
        text_events.push(cx.subscribe_in(
            &chapter_mark_name_input,
            window,
            |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| match event {
                ui::TextInputEvent::Confirmed => this.finish_chapter_mark_rename(true, window, cx),
                ui::TextInputEvent::Cancelled => this.finish_chapter_mark_rename(false, window, cx),
                _ => {}
            },
        ));
        let player_frame_rect = crate::editor_canvas::canvas_rect_cell();
        let preview_canvas_px = PreviewCanvasPx::default();
        let preview_paints = Rc::new(PreviewPaints::default());
        let preview = cx.new({
            let frame_rect = player_frame_rect.clone();
            let canvas_px = preview_canvas_px.clone();
            let paints = preview_paints.clone();
            let editor = cx.entity().downgrade();
            move |_| PreviewFrameView::new(frame_rect, canvas_px, paints, editor)
        });
        let editor = cx.entity();
        let header = cx.new({
            let editor = editor.clone();
            move |cx| EditorSectionView::new(&editor, EditorSection::Header, cx)
        });
        text_events.push(cx.observe(&name_input, {
            let header = header.clone();
            move |_, _, cx| header.update(cx, |_, cx| cx.notify())
        }));
        let toolbar = cx.new({
            let editor = editor.clone();
            move |cx| EditorSectionView::new(&editor, EditorSection::Toolbar, cx)
        });
        let transport_controls = cx.new({
            let editor = editor.clone();
            move |cx| EditorSectionView::new(&editor, EditorSection::Transport, cx)
        });
        let sidebar_view = cx.new({
            let editor = editor.clone();
            move |cx| EditorSectionView::new(&editor, EditorSection::Sidebar, cx)
        });
        let timeline_view = cx.new({
            let editor = editor.clone();
            move |cx| EditorSectionView::new(&editor, EditorSection::Timeline, cx)
        });
        let timeline_overlay_view =
            cx.new(move |cx| EditorSectionView::new(&editor, EditorSection::TimelineOverlay, cx));

        Self {
            // No material and no transparency: `applyMacOSWindowMaterial` runs
            // in the `(window-chrome)` layout and `/editor` is not one of its
            // routes, and `is_transparent()` (`windows.rs:1069-1082`) does not
            // list Editor. The root paints `bg-gray-2 dark:bg-gray-1`.
            theme: Theme::for_window(window, cx, false),
            pending_save: Rc::new(RefCell::new(PendingProjectSave::new(project_path.clone()))),
            project_path,
            state: LoadState::Loading,
            preparing_consumer: None,
            preparing_candidate_frame: None,
            preparing_retry_pending: false,
            preparing_sequence: 0,
            preparing_presentation: None,
            ordinary_handoff_frame: None,
            #[cfg(debug_assertions)]
            preparing_auto_played: false,
            #[cfg(debug_assertions)]
            preparing_frame_presented: false,
            preparing_seed: None,
            latest_frame: None,
            #[cfg(not(target_os = "macos"))]
            preview_stream: gpui::StreamingImage::new(gpui::StreamingImageFormat::Rgba8),
            preview,
            preview_paints,
            waiting_frame: WaitingFrame::default(),
            preview_canvas_px,
            sharp_preview: None,
            paused_requests: None,
            enhanced_redraw_due: false,
            preview_comparing: false,
            #[cfg(test)]
            ready_without_engine: false,
            header,
            toolbar,
            transport_controls,
            transport_drawn: std::cell::Cell::new(None),
            sidebar_view,
            timeline_view,
            timeline_overlay_view,
            timeline_rows_key: std::cell::Cell::new(None),
            timeline_drawn: TimelineView::default(),
            frame_layout: None,
            instance: None,
            focus: cx.focus_handle(),
            palette: Default::default(),
            playing: false,
            playhead: 0.0,
            last_playhead_redraw: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
            playhead_epoch_live: false,
            playhead_epoch_start: 0,
            total: 0.0,
            transport: None,
            scrub: None,
            stats: None,
            play_mark: None,
            timeline: TimelineModel::default(),
            view: TimelineView::default(),
            playback_follow: timeline::PlaybackFollow::default(),
            fitted: false,
            restore_transform: None,
            media_decode_stop: timeline::filmstrip::DecodeStop::default(),
            music_waveforms_loading: std::collections::HashSet::new(),
            zoom_slider_track: ui::SliderTrack::default(),
            zoom_slider_drag: false,
            project: ProjectConfiguration::default(),
            history: ProjectHistory::new(ProjectConfiguration::default()),
            input_record_present: std::cell::OnceCell::new(),
            selection: None,
            segment_clipboard: None,
            split_mode: false,
            split_preview: None,
            hovered_segment: None,
            scene_preview_time: None,
            hovered_gutter: None,
            drag: None,
            lane_reorder: None,
            full_screen_preview: false,
            playback_tick: 0,
            generating_auto_zoom: false,
            auto_zoom_message: None,
            zoom_prompt_dismissed: false,
            hovering_generate_zoom: false,
            generating_keyboard: false,
            keyboard_generation_message: None,
            clip_speed: None,
            clip_speed_input: None,
            transition_popover: None,
            transition_drag_base: None,
            timeline_scroll: gpui::ScrollHandle::new(),
            minimap_drag: None,
            drag_snap_targets: Vec::new(),
            drag_snap_time: None,
            clip_draft: None,
            clip_anim: None,
            clip_anim_generation: 0,
            clip_display_durations: Vec::new(),
            chapter_marks: Default::default(),
            chapter_marks_panel: None,
            chapter_mark_name_input,
            chapter_marks_saved: Default::default(),
            recording_duration: 0.0,
            has_camera: false,
            multiple_clips: false,
            recorded_cursor_family: None,
            save_task: None,
            name_input,
            hex_inputs,
            picker_hex,
            preset_name_input,
            fields: HashMap::new(),
            field_editing: None,
            _text_events: text_events,
            sidebar: crate::editor_sidebar::SidebarState::new(&ProjectConfiguration::default()),
            cursor_capture: crate::store::GeneralSettings::load().custom_cursor_capture,
            crop: None,
            crop_snap_to_ratio: true,
            crop_area_rect: ui::SliderTrack::default(),
            player_frame_rect,
            canvas_selection: None,
            hovered_canvas: None,
            player_panel_bounds: ui::SliderTrack::default(),
            blank_start: blank_start::BlankStart::default(),
            blank_panel: blank_start::BlankPanel::default(),
            player_panel_hovered: false,
            canvas_drag: None,
            video_divider_drag: None,
            video_reframe: Default::default(),
            video_header: None,
            canvas_drag_rect: None,
            canvas_drag_camera_rect: None,
            canvas_overlay_rect: None,
            snap_guides: Vec::new(),
            preview_quality: crate::store::GeneralSettings::load().editor_preview_quality,
            preview_speed: crate::store::GeneralSettings::load().editor_preview_speed,
            tracks: TrackLanes::from_project(&ProjectConfiguration::default(), false),
            toolbar_menu: None,
            frame_controls: frame::FrameControls::default(),
            add_track: None,
            add_track_opens: 0,
            audio_picker: None,
            audio_picker_generation: 0,
            audio_import_pending: None,
            audio_picker_request: None,
            notice: None,
            notice_seq: 0,
            play_until: None,
            camera3d_picker: false,
            camera3d_count_hover: None,
            timeline_height_override: None,
            initial_timeline_hug: None,
            timeline_resize: None,
            sidebar_width_preference: crate::store::GeneralSettings::load()
                .editor_sidebar_width
                .unwrap_or(SIDEBAR_WIDTH),
            sidebar_resize: None,
            presets_menu: None,
            look_preview: None,
            preset_dialog: None,
            style_presets: style_preset_ui::StylePresetsState::load(),
            shapes: Default::default(),
            caption_sync_signature: None,
            export: None,
            clips: crate::editor_clips::ClipsState::default(),
            transcript: crate::transcript::TranscriptState::new(cx.focus_handle()),
            panel_window: window.window_handle(),
        }
    }

    /// `frameNumberToRender`'s time: `previewTime ?? playbackTime`
    /// (`Editor.tsx:515-519`), floored at zero.
    /// Where the playhead stands, for the panels that mark the pose on it.
    pub(crate) fn playhead_time(&self) -> f64 {
        self.playhead
    }

    pub(crate) fn preview_or_playhead(&self) -> f64 {
        self.view.preview_time.unwrap_or(self.playhead).max(0.0)
    }

    pub(crate) fn preview_resolution(&self) -> XY<u32> {
        preview_resolution(self.preview_quality)
    }

    /// The transport's own play toggle, reachable from the crop dialog's open
    /// path (which stops playback first).
    pub(crate) fn toggle_play_from_crop(&mut self, cx: &mut Context<Self>) {
        self.stop_playback(cx);
    }

    pub(crate) fn pending_save(&self) -> Rc<RefCell<PendingProjectSave>> {
        self.pending_save.clone()
    }

    pub(crate) fn flush_pending_saves(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.flush_input_display_setup();
        self.commit_pretty_name(cx)?;
        self.pending_save.borrow_mut().try_flush().map_err(|error| {
            t!(
                "Could not save {path}. Keep the editor open and try again: {error}",
                path = self.project_path.display(),
                error = error
            )
        })
    }

    /// Every lazily-created field's subscription lives here for the window's
    /// lifetime; dropping one would stop the field reporting.
    pub(crate) fn push_text_subscription(&mut self, subscription: gpui::Subscription) {
        self._text_events.push(subscription);
    }

    /// Where focus goes when a menu opens or a field commits: the root, so the
    /// window's own key handling (and the menu's arrows) resume.
    pub(crate) fn focus_handle_for_menu(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    pub fn set_summary(
        &mut self,
        summary: ProjectSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.timeline = summary.timeline.clone();
        self.clip_display_durations = summary.clip_display_durations.clone();
        self.chapter_marks =
            crate::editor_chapter_marks::ChapterMarks::new(summary.chapter_markers.clone());
        self.recording_duration = summary.recording_duration;
        self.has_camera = summary.has_camera;
        self.multiple_clips = summary.multiple_clips;
        self.recorded_cursor_family = summary.recorded_cursor_family;
        // `zoom: zoomOutLimit()` is the store's *initial* value
        // (`ED/context.ts:1455`), so it is set the moment a duration exists --
        // the on-mount 80px fit then narrows it on the first render that knows
        // the timeline's width.
        if self.preparing_presentation.is_none() {
            self.view.transform = Transform::initial(summary.duration);
        }
        self.name_input.update(cx, |input, cx| {
            input.set_text(summary.pretty_name.clone(), cx);
            input.set_disabled(false, cx);
        });
        self.state = LoadState::Ready(Box::new(summary));
        self.apply_audio_only_timeline();
        cx.notify();
        window.refresh();
    }

    /// The project `EditorInstance::new` actually loaded, which may differ from
    /// the pre-flight's: the constructor synthesises a timeline and clip
    /// offsets for a raw bundle and writes them back
    /// (`editor_instance.rs:227, 263`). This is the config every edit mutates
    /// from here on, and the first entry on the undo stack.
    pub fn set_project(
        &mut self,
        config: ProjectConfiguration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.style_target = None;
        self.sidebar.menu = None;
        self.selection = None;
        self.canvas_selection = None;
        self.project = config;
        self.synchronize_caption_track(true);
        self.history = ProjectHistory::new(self.project.clone());
        self.tracks = TrackLanes::from_project(&self.project, self.has_camera);
        self.refresh_blank_start(true);
        self.rebuild_timeline(cx);
        // The sidebar's own signals are seeded from the config the instance
        // actually loaded, not the pre-flight's: `backgroundSourceTab`'s
        // initial value reads `background.padding`/`rounding` (`CS:1799-1802`).
        self.flush_animated_gradient_selection();
        self.sidebar = crate::editor_sidebar::SidebarState::new(&self.project);
        self.sidebar_loaded(window, cx);
        cx.notify();
        window.refresh();
    }

    /// Re-derive the drawn model from the live config. Runs after every edit;
    /// the waveforms arrive separately and later, so whatever has landed is
    /// carried across.
    fn rebuild_timeline(&mut self, cx: &mut Context<Self>) {
        dismiss_indexed_sidebar_menu(&mut self.sidebar.menu);
        self.close_stale_transition_popover();
        self.tracks.video = self
            .project
            .timeline
            .as_ref()
            .map_or(0, |timeline| timeline.video.tracks.len() as u32);
        if let Some(crate::editor_panels::VideoHeader::Track(track)) = self.video_header
            && track >= self.tracks.video as usize
        {
            self.video_header = None;
        }
        if self.tracks.video == 0 {
            self.video_header = None;
        }
        let mic = std::mem::take(&mut self.timeline.mic_waveforms);
        let system = std::mem::take(&mut self.timeline.system_waveforms);
        let waveform_paths = self.timeline.waveform_paths.clone();
        let clip_paths = self.timeline.clip_paths.clone();
        let filmstrips = std::mem::take(&mut self.timeline.filmstrips);
        let music_waveforms = std::mem::take(&mut self.timeline.music_waveforms);
        self.timeline = TimelineModel::build_with_lanes(
            &self.project,
            self.has_camera,
            self.multiple_clips,
            &self.tracks,
        );
        self.timeline.mic_waveforms = mic;
        self.timeline.system_waveforms = system;
        self.timeline.waveform_paths = waveform_paths;
        self.timeline.clip_paths = clip_paths;
        self.timeline.filmstrips = filmstrips;
        self.timeline.music_waveforms = music_waveforms;
        if self.summary().is_some_and(|summary| summary.blank) {
            timeline::label_blank_canvas(&mut self.timeline);
        }
        self.apply_audio_only_timeline();
        self.refresh_blank_start(false);
        if self.timeline.total_duration > 0.0 {
            self.total = self.timeline.total_duration;
        }
        self.load_missing_music_waveforms(cx);
    }

    fn load_missing_music_waveforms(&mut self, cx: &mut Context<Self>) {
        let missing = self
            .timeline
            .missing_music_waveforms(|path| self.music_waveforms_loading.contains(path));
        if missing.is_empty() {
            return;
        }
        self.music_waveforms_loading.extend(missing.iter().cloned());
        let project_path = self.project_path.clone();
        let stop = self.media_decode_stop.flag();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    missing
                        .into_iter()
                        .map(|path| {
                            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                                return (path, Vec::new());
                            }
                            let resolved = project_path.join(&*path);
                            let peaks = match frameever_audio::AudioData::from_file(&resolved) {
                                Ok(audio) => {
                                    timeline::waveform_peaks(&[audio.samples()], audio.channels())
                                }
                                Err(error) => {
                                    tracing::warn!(
                                        path = %resolved.display(),
                                        error,
                                        "audio track waveform unavailable"
                                    );
                                    Vec::new()
                                }
                            };
                            (path, peaks)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                for (path, peaks) in loaded {
                    this.music_waveforms_loading.remove(&path);
                    this.timeline.music_waveforms.insert(path, Arc::new(peaks));
                }
                this.timeline_view.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// `getMicWaveforms()` / `getSystemAudioWaveforms()` resolving
    /// (`ED/context.ts:1526-1539`). Plain state, not a resource: the decode
    /// runs in the background after the editor opens, so the waveform simply
    /// appears once it lands and the editor never falls back to a skeleton.
    pub fn set_waveforms(
        &mut self,
        mic: Vec<std::sync::Arc<Vec<f32>>>,
        system: Vec<std::sync::Arc<Vec<f32>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.timeline.mic_waveforms = mic;
        self.timeline.system_waveforms = system;
        self.refresh_audio_levels();
        cx.notify();
        window.refresh();
    }

    pub fn set_clip_paths(&mut self, clip_paths: Vec<PathBuf>) {
        self.timeline.clip_paths = Arc::new(clip_paths);
    }

    pub fn filmstrip_decode_stop(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.media_decode_stop.flag()
    }

    pub fn has_filmstrip(&self, path: &std::path::Path) -> bool {
        self.timeline.filmstrips.contains_key(path)
    }

    pub fn timeline_media(&self) -> timeline::TimelineMedia {
        timeline::TimelineMedia {
            filmstrips: self.timeline.filmstrips.clone(),
            music_waveforms: self.timeline.music_waveforms.clone(),
        }
    }

    pub fn adopt_timeline_media(&mut self, media: timeline::TimelineMedia) {
        self.timeline.filmstrips.extend(media.filmstrips);
        self.timeline.music_waveforms.extend(media.music_waveforms);
    }

    pub fn add_filmstrips(
        &mut self,
        filmstrips: Vec<(PathBuf, Arc<timeline::filmstrip::Frames>)>,
        cx: &mut Context<Self>,
    ) {
        self.timeline.filmstrips.extend(filmstrips);
        self.timeline_view.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    // -- Editing: the write path ---------------------------------------------

    /// Every mutation goes through here.
    ///
    /// The Tauri editor's writes fan out three ways from one store change, and
    /// so do these:
    ///
    /// * **the undo stack** -- the tracked memo snapshots the store
    ///   (`ED/context.ts:1921-1929`), suppressed while a drag holds the pause;
    /// * **the renderer** -- `updateProjectConfigInMemory(config, frame, fps,
    ///   base)` (`Editor.tsx:536-541`) pushes the config into
    ///   `editor_instance.project_config` *and* re-renders the current frame
    ///   through `preview_tx`, which is what makes an edit visible
    ///   immediately;
    /// * **the disk** -- `scheduleProjectConfigSave`'s 250ms debounce
    ///   (`ED/context.ts:1235-1244`), so a drag writes once rather than sixty
    ///   times.
    fn edit_caption_project(
        &mut self,
        change: impl FnOnce(&mut ProjectConfiguration) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !change(&mut self.project) {
            return false;
        }
        self.project_changed(window, cx);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn double_click_segment(
        &mut self,
        kind: TrackKind,
        lane: u32,
        hit: edits::Hit,
        pointer_time: f64,
        secs_per_pixel: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let selection = self.selection.clone();
        let changed = match (kind, hit) {
            (TrackKind::Zoom | TrackKind::Scene, edits::Hit::Handle { index, start }) => {
                let segments = self.timeline.segments(kind);
                if index >= segments.len() {
                    return false;
                }
                let edge =
                    edits::fill_gap_edge(segments, lane, index, start, self.total_duration());
                let changed = self.edit(
                    |timeline| {
                        if start {
                            edits::set_segment_start(timeline, kind, index, edge)
                        } else {
                            edits::set_segment_end(timeline, kind, index, edge)
                        }
                    },
                    window,
                    cx,
                );
                if changed {
                    self.set_preview_time(edge);
                    self.note_edit("fill-gap", Some(kind));
                }
                changed
            }
            (TrackKind::Audio, edits::Hit::Body { index } | edits::Hit::Handle { index, .. }) => {
                let Some(fade_in) = self
                    .project
                    .timeline
                    .as_ref()
                    .and_then(|timeline| timeline.audio_segments.get(index))
                    .and_then(|segment| {
                        edits::fade_reset_at(
                            segment.start,
                            segment.end,
                            segment.fade_in,
                            segment.fade_out,
                            pointer_time,
                            FADE_RESET_MIN_PX * secs_per_pixel,
                        )
                    })
                else {
                    return false;
                };
                let changed = self.edit(
                    |timeline| {
                        let Some(segment) = timeline.audio_segments.get_mut(index) else {
                            return false;
                        };
                        if fade_in {
                            segment.fade_in = 0.;
                        } else {
                            segment.fade_out = 0.;
                        }
                        true
                    },
                    window,
                    cx,
                );
                if changed {
                    self.note_edit("fade-reset", Some(kind));
                }
                changed
            }
            _ => return false,
        };
        if changed {
            self.set_selection(selection, cx);
        }
        changed
    }

    fn edit(
        &mut self,
        change: impl FnOnce(&mut TimelineConfiguration) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.edit_timeline_project(
            |project| {
                let Some(timeline) = project.timeline.as_mut() else {
                    return false;
                };
                change(timeline)
            },
            window,
            cx,
        )
    }

    pub(crate) fn edit_timeline_project(
        &mut self,
        change: impl FnOnce(&mut ProjectConfiguration) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.dismiss_frame_controls(cx);
        if !change(&mut self.project) {
            return false;
        }
        self.set_selection(None, cx);
        self.project_changed(window, cx);
        true
    }

    /// One line per *committed* edit, at `info`, for the same reason
    /// `note_transform` exists: a drag's arithmetic is only checkable end to
    /// end if the numbers come out of the running app. Intermediate drag
    /// frames log at `debug`; the line below is the settled one.
    pub(crate) fn note_edit(&self, reason: &'static str, track: Option<TrackKind>) {
        let timeline = self.project.timeline.as_ref();
        // The affected track's boxes, four decimals, so a scripted drag's
        // predicted seconds can be checked against what actually landed.
        let bounds = track.map(|track| {
            if track == TrackKind::Clip {
                timeline.map_or_else(String::new, |timeline| {
                    timeline
                        .segments
                        .iter()
                        .map(|segment| format!("{:.4}..{:.4}", segment.start, segment.end))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
            } else {
                self.timeline
                    .segments(track)
                    .iter()
                    .map(|segment| format!("{:.4}..{:.4}", segment.start, segment.end))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        });
        tracing::info!(
            reason,
            track = ?track,
            bounds,
            clips = timeline.map_or(0, |timeline| timeline.segments.len()),
            zoom = timeline.map_or(0, |timeline| timeline.zoom_segments.len()),
            total = format!("{:.4}", self.timeline.total_duration),
            selection = ?self.selection.as_ref().map(|selection| (selection.track, selection.indices.clone())),
            undo = self.history.can_undo(),
            redo = self.history.can_redo(),
            "timeline edit"
        );
    }

    pub(crate) fn project_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        self.keep_edit_under_look_preview();
        self.synchronize_caption_track(false);
        self.project.match_audio_visuals_to_background();
        self.history.record(&self.project);
        self.rebuild_timeline(cx);
        self.publish_project();
        self.schedule_save(window, cx);
        cx.notify();
        window.refresh();
    }

    pub(crate) fn project_changed_live(&mut self, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        self.keep_edit_under_look_preview();
        self.synchronize_caption_track(false);
        self.project.match_audio_visuals_to_background();
        self.history.record(&self.project);
        self.publish_project();
        cx.notify();
    }

    fn synchronize_caption_track(&mut self, force: bool) {
        let signature = self.caption_projection_signature();
        if !force && self.caption_sync_signature == signature {
            return;
        }
        frameever_project::synchronize_captions(&mut self.project, &self.clip_display_durations);
        self.caption_sync_signature = self.caption_projection_signature();
    }

    fn caption_projection_signature(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};

        let captions = self.project.captions.as_ref()?;
        let timeline = self.project.timeline.as_ref()?;
        let mut hasher = std::hash::DefaultHasher::new();
        captions.source_timed.hash(&mut hasher);
        for segment in &captions.segments {
            segment.id.hash(&mut hasher);
            segment.start.to_bits().hash(&mut hasher);
            segment.end.to_bits().hash(&mut hasher);
            segment.text.hash(&mut hasher);
            for word in &segment.words {
                word.text.hash(&mut hasher);
                word.start.to_bits().hash(&mut hasher);
                word.end.to_bits().hash(&mut hasher);
            }
        }
        for segment in &timeline.segments {
            segment.start.to_bits().hash(&mut hasher);
            segment.end.to_bits().hash(&mut hasher);
            segment.timescale.to_bits().hash(&mut hasher);
            segment.recording_clip.hash(&mut hasher);
        }
        for transition in &timeline.transitions {
            transition.segment_index.hash(&mut hasher);
            format!("{:?}", transition.kind).hash(&mut hasher);
            transition.duration.to_bits().hash(&mut hasher);
        }
        for (start, end) in timeline.hold_windows() {
            start.to_bits().hash(&mut hasher);
            end.to_bits().hash(&mut hasher);
        }
        Some(hasher.finish())
    }

    /// The renderer half. `frameNumberToRender` is `previewTime ??
    /// playbackTime` (`Editor.tsx:515-519`), floored into a frame number, and
    /// the re-render is skipped while playing exactly as `emitRenderFrame`'s
    /// `if (!editorState.playing)` gate does (`:493`).
    pub(crate) fn publish_project(&self) {
        self.publish_project_at(self.preview_resolution());
    }

    fn publish_project_at(&self, resolution: XY<u32>) {
        if !self.project_ready() {
            return;
        }
        let Some(instance) = &self.instance else {
            return;
        };
        instance
            .project_config
            .0
            .send(self.previewed_project())
            .ok();
        if !self.playing {
            let time = self.view.preview_time.unwrap_or(self.playhead).max(0.0);
            request_frame(
                instance,
                (time * EDITOR_PREVIEW_FPS as f64).floor() as u32,
                resolution,
            );
        }
    }

    fn previewed_project(&self) -> ProjectConfiguration {
        let mut project = self.project.clone();
        project.enhance_quality &= !self.preview_comparing;
        project
    }

    pub(crate) fn toggle_enhance_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_comparing = false;
        self.edit_project("enhance-quality", window, cx, |project| {
            project.enhance_quality = !project.enhance_quality;
            true
        });
    }

    pub(crate) fn set_preview_comparing(&mut self, comparing: bool, cx: &mut Context<Self>) {
        let comparing = comparing && !self.preparing_retry_pending;
        if self.preview_comparing == comparing {
            return;
        }
        self.preview_comparing = comparing;
        let size = compare_redraw_size(
            self.preview.read(cx).frame_size,
            self.preview_canvas_px.get(),
            self.preview_resolution(),
        );
        self.publish_project_at(size);
        cx.notify();
    }

    /// The disk half: restart the 250ms timer, then write on the background
    /// executor. A later edit drops this task, which is `clearTimeout` plus a
    /// fresh `setTimeout`.
    pub(crate) fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        self.pending_save.borrow_mut().queue(self.project.clone());
        let pending = self.pending_save.clone();
        self.save_task = Some(cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(PROJECT_SAVE_DEBOUNCE).await;
            let Some(save) = pending.borrow().snapshot() else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { save.write() })
                .await;
            pending.borrow_mut().complete(result);
        }));
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::command_palette::{Surface, view};
        if self.crop.is_some() {
            return;
        }
        let mut slot = std::mem::take(&mut self.palette);
        view::toggle(
            &mut slot,
            Surface::Editor,
            Self::on_palette_event,
            window,
            cx,
        );
        self.palette = slot;
    }

    fn on_palette_event(
        &mut self,
        palette: &Entity<crate::command_palette::view::CommandPalette>,
        event: &crate::command_palette::view::PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::command_palette::{Command, view};
        self.palette.close(window, cx);
        cx.notify();
        let view::PaletteEvent::Chosen(outcome) = event else {
            return;
        };
        match view::act(palette, outcome, cx) {
            Some(Command::PlayPause) => self.toggle_play(window, cx),
            Some(Command::ExportProject) => self.open_export(window, cx),
            Some(Command::Undo) => self.undo(window, cx),
            Some(Command::Redo) => self.redo(window, cx),
            _ => {}
        }
    }

    // -- Editing: undo and redo ----------------------------------------------

    /// `projectHistory.undo()` -- reconcile the previous snapshot back over the
    /// store. The playhead is not moved and the selection is not restored;
    /// neither is in the snapshot (`editorState` is a separate store).
    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_frame_controls(window, cx);
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.end_timeline_gesture(window, cx);
        let Some(config) = self.history.undo().cloned() else {
            return;
        };
        self.apply_history(config, window, cx);
        self.note_edit("undo", None);
    }

    pub(crate) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_frame_controls(window, cx);
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.end_timeline_gesture(window, cx);
        let Some(config) = self.history.redo().cloned() else {
            return;
        };
        self.apply_history(config, window, cx);
        self.note_edit("redo", None);
    }

    /// The `ignoreNext` half of `move()`: applying a history entry must not
    /// push a new one, so this deliberately skips `history.record`.
    fn apply_history(
        &mut self,
        config: ProjectConfiguration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.style_target = None;
        self.sidebar.menu = None;
        self.selection = None;
        self.sidebar.image_asset_status = None;
        self.canvas_selection = None;
        self.canvas_drag = None;
        self.shapes.drag = None;
        self.shapes.hover = None;
        let previous_animated_gradient = self.animated_gradient_config().cloned();
        let animated_background_changed = self.animated_gradient_config()
            != match &config.background.source {
                frameever_project::BackgroundSource::AnimatedGradient { config } => Some(config),
                _ => None,
            }
            || crate::editor_sidebar::is_none_background(&self.project)
                != crate::editor_sidebar::is_none_background(&config);
        self.project = config;
        self.preview_comparing = false;
        let restored = TrackLanes::from_project(&self.project, self.has_camera);
        self.tracks.video = restored.video;
        self.tracks.caption = restored.caption;
        self.tracks.keyboard = restored.keyboard;
        self.synchronize_caption_track(false);
        self.transcript.dirty = true;
        self.rebuild_timeline(cx);
        if self.animated_gradient_config().is_some() {
            self.sidebar.source_tab = crate::editor_sidebar::initial_source_tab(&self.project);
        } else {
            self.sync_background_source_tab();
        }
        self.publish_project();
        self.schedule_save(window, cx);
        if animated_background_changed {
            self.remember_animated_gradient_selection(previous_animated_gradient, window, cx);
        }
        // A segment the undo removed must not stay selected.
        if let Some(selection) = &self.selection
            && let Some(timeline) = self.project.timeline.as_ref()
        {
            let count = edits::segment_count(timeline, selection.track);
            if selection.indices.iter().any(|index| *index >= count) {
                self.selection = None;
            }
        }
        cx.notify();
        window.refresh();
    }

    pub fn set_error(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        tracing::error!(path = %self.project_path.display(), "editor project failed to open: {message}");
        self.cancel_preparing();
        self.state = LoadState::Failed(message);
        cx.notify();
        window.refresh();
    }

    // The two seams the config-sidebar unit reads. Unused here by design: this
    // unit owns the selection, the next one routes on it.
    #[allow(dead_code)]
    /// The timeline selection, for the config sidebar's context-sensitive
    /// panels. `editorState.timeline.selection` is what `ConfigSidebar` reads
    /// to decide whether it is showing the project's settings or a selected
    /// segment's, and the sidebar unit reads it from here.
    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    fn visual_ready(&self) -> bool {
        self.project_ready()
            && self.latest_frame.is_some()
            && self.preparing_consumer.is_none()
            && self.ordinary_handoff_frame.is_none()
            && self.preparing_candidate_frame.is_none()
    }

    pub(crate) fn project_ready(&self) -> bool {
        #[cfg(test)]
        if self.ready_without_engine {
            return true;
        }
        self.instance.is_some() && matches!(&self.state, LoadState::Ready(_))
    }

    #[allow(dead_code)]
    /// The live project config, for the units that render from it (the config
    /// sidebar's controls) or serialise it (export).
    pub fn project(&self) -> &ProjectConfiguration {
        &self.project
    }

    pub(crate) fn begin_preparing(&mut self, consumer: crate::editor_preparing::PreparingConsumer) {
        self.preparing_sequence = 0;
        #[cfg(debug_assertions)]
        {
            self.preparing_auto_played = false;
            self.preparing_frame_presented = false;
        }
        self.preparing_presentation = Some(Default::default());
        self.preparing_consumer = Some(consumer);
    }

    pub(crate) fn cancel_preparing(&mut self) {
        drop(self.preparing_consumer.take());
        if self.preparing_presentation.take().is_some() {
            self.playing = false;
            self.view.playing = false;
        }
        self.preparing_seed = None;
        self.ordinary_handoff_frame = None;
    }

    pub(crate) fn finish_preparing(
        &mut self,
        joined: &crate::editor_preparing::PreparingJoined,
    ) -> bool {
        if !self
            .preparing_consumer
            .as_ref()
            .is_some_and(|consumer| joined.matches(consumer))
        {
            return false;
        }
        if let Some(presentation) = &mut self.preparing_presentation {
            if let Some(exit) = &joined.exit
                && let Some(sequence) = exit.snapshot.sequence.checked_add(2)
            {
                presentation.apply(
                    sequence,
                    exit.snapshot.progress.clone(),
                    exit.snapshot.playback,
                );
            }
            presentation.handoff();
            self.playhead = presentation.playback.playhead_seconds;
            self.view.playhead = self.playhead;
            self.playing = false;
            self.view.playing = false;
        }
        drop(self.preparing_consumer.take());
        true
    }

    fn preparing_transport_active(&self) -> bool {
        self.preparing_consumer.is_some()
            && self
                .instance
                .as_ref()
                .and_then(|instance| instance.preparing_adoption())
                .is_none_or(|adoption| !adoption.is_owner())
    }

    fn preparing_controls_ready(&self) -> bool {
        self.preparing_consumer
            .as_ref()
            .is_some_and(|consumer| consumer.can_command())
            && self
                .preparing_presentation
                .as_ref()
                .is_some_and(|presentation| presentation.controls_ready())
    }

    fn preparing_command(&self, seek: Option<f64>, playing: Option<bool>) -> bool {
        self.preparing_consumer.as_ref().is_some_and(|consumer| {
            consumer.command(crate::editor_preparing::PreparingCommand { seek, playing })
        })
    }

    pub(crate) fn preparing_progress_arrived(
        &mut self,
        update: crate::editor_preparing::PreparingUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.project_ready() && !self.preparing_transport_active())
            || !self
                .preparing_consumer
                .as_ref()
                .is_some_and(|consumer| consumer.accepts_status(&update))
        {
            return;
        }
        let Some(presentation) = &mut self.preparing_presentation else {
            return;
        };
        let previous_playback = presentation.playback;
        if !presentation.apply(update.sequence, update.progress, update.playback) {
            return;
        }
        if previous_playback.playing != presentation.playback.playing
            || previous_playback.buffering != presentation.playback.buffering
        {
            tracing::debug!(
                playing = presentation.playback.playing,
                buffering = presentation.playback.buffering,
                playhead = presentation.playback.playhead_seconds,
                playable_until = presentation.progress.playable_until,
                "GPUI preparing playback state"
            );
        }
        let initial_duration = self.total <= 0.0;
        self.total = presentation.progress.total_duration.unwrap_or(0.0);
        self.playhead = presentation.playback.playhead_seconds;
        self.playing = presentation.playback.playing;
        self.view.playhead = self.playhead;
        self.view.playing = self.playing;
        if !self
            .preparing_seed
            .as_ref()
            .is_some_and(|seed| Arc::ptr_eq(seed, &update.seed))
        {
            self.has_camera = update.seed.has_camera;
            self.multiple_clips = update.seed.multiple_clips;
            self.timeline =
                TimelineModel::build(&update.seed.project, self.has_camera, self.multiple_clips);
            self.name_input.update(cx, |input, cx| {
                input.set_text(update.seed.pretty_name.clone(), cx)
            });
            self.preparing_seed = Some(update.seed);
        }
        if initial_duration && self.total > 0.0 {
            self.view.transform = Transform::initial(self.total);
            self.fitted = false;
        }
        if self.preparing_sequence > 0 {
            presentation.progress.preview_available = true;
        }
        #[cfg(debug_assertions)]
        self.drive_auto_preparing_playback(window, cx);
        self.retry_preparing_candidate(window, cx);
        cx.notify();
        window.refresh();
    }

    pub(crate) fn initial_frame_number(&self) -> u32 {
        self.preparing_presentation.as_ref().map_or(
            (self.playhead * f64::from(EDITOR_PREVIEW_FPS)).round() as u32,
            |presentation| presentation.handoff_frame(self.total_duration(), EDITOR_PREVIEW_FPS),
        )
    }

    pub(crate) fn preparing_frame_arrived(
        &mut self,
        epoch: &crate::editor_preparing::PreparingEpoch,
        identity: &frameever_recording::recovery::PreparingStudioIdentity,
        sequence: u64,
        frame: EditorFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.project_ready() && !self.preparing_transport_active())
            || self.preparing_candidate_frame.is_some()
            || sequence <= self.preparing_sequence
            || !self
                .preparing_consumer
                .as_ref()
                .is_some_and(|consumer| consumer.accepts(epoch, identity))
        {
            return;
        }
        self.preparing_sequence = sequence;
        if let Some(presentation) = &mut self.preparing_presentation {
            presentation.progress.preview_available = true;
        }
        self.display_frame(frame, false, window, cx);
        let epoch = epoch.clone();
        let identity = identity.clone();
        cx.on_next_frame(window, move |this, window, cx| {
            tracing::info!("Preparing composed frame reached presentation cycle");
            if !this
                .preparing_consumer
                .as_ref()
                .is_some_and(|consumer| consumer.accepts(&epoch, &identity))
            {
                return;
            }
            #[cfg(debug_assertions)]
            {
                this.preparing_frame_presented = true;
                this.drive_auto_preparing_playback(window, cx);
            }
            #[cfg(not(debug_assertions))]
            let _ = (window, cx);
        });
        window.refresh();
    }

    #[cfg(debug_assertions)]
    fn drive_auto_preparing_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preparing_auto_played
            || !self.preparing_frame_presented
            || !self.preparing_controls_ready()
            || !std::env::var("FRAMEEVER_GPUI_AUTO_PREPARING_PLAY").is_ok_and(|value| value == "1")
        {
            return;
        }
        self.preparing_auto_played = true;
        tracing::info!("auto preparing playback requested");
        self.toggle_play(window, cx);
    }

    pub(crate) fn is_instance(&self, instance: &Arc<EditorInstance>) -> bool {
        self.instance
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, instance))
    }

    pub(crate) fn holds_instance(&self, instance: &std::sync::Weak<EditorInstance>) -> bool {
        self.instance
            .as_ref()
            .is_some_and(|current| std::ptr::eq(Arc::as_ptr(current), instance.as_ptr()))
    }

    fn retry_preparing_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preparing_retry_pending {
            return;
        }
        let Some(instance) = self
            .instance
            .as_ref()
            .filter(|instance| {
                instance
                    .preparing_adoption()
                    .is_some_and(|adoption| adoption.invalidated())
            })
            .cloned()
        else {
            return;
        };
        let Some(handle) = window.window_handle().downcast::<Self>() else {
            return;
        };
        self.set_preview_comparing(false, cx);
        self.preparing_retry_pending = true;
        self.preparing_candidate_frame = None;
        let path = self.project_path.clone();
        cx.defer(move |cx| crate::app_windows::retry_preparing_editor(path, handle, instance, cx));
    }

    pub fn set_instance(&mut self, instance: Arc<EditorInstance>) {
        self.initial_timeline_hug = Some(timeline::hug_height(&self.timeline.rows));
        self.preparing_retry_pending = false;
        self.preparing_candidate_frame = None;
        self.ordinary_handoff_frame = self
            .preparing_presentation
            .as_ref()
            .map(|_| self.initial_frame_number());
        if instance.preparing_adoption().is_some() {
            self.ordinary_handoff_frame = None;
        }
        instance.set_preview_speed(self.preview_speed);
        self.instance = Some(instance);
    }

    pub fn take_instance(&mut self) -> Option<Arc<EditorInstance>> {
        self.instance.take()
    }

    pub(crate) fn unused_media_request(&self) -> Option<crate::unused_media::Request> {
        let instance = self.instance.as_ref()?;
        crate::unused_media::Request::new(
            &self.project,
            &instance.recordings,
            self.summary().is_some_and(|summary| summary.blank),
        )
    }

    pub fn timeline_transform(&self) -> Transform {
        self.view.transform
    }

    pub fn restore_timeline_transform(&mut self, transform: Transform) {
        self.restore_transform = Some(transform);
    }

    /// Hand the window its transport, the pump's counters, and the duration
    /// the engine will actually stop at.
    pub fn set_transport(
        &mut self,
        transport: TransportHandle,
        stats: Arc<PumpStats>,
        total: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview_quality = crate::store::GeneralSettings::load().editor_preview_quality;
        transport.set_resolution(self.preview_resolution());
        self.transport = Some(transport);
        self.stats = Some(stats);
        if total > 0.0 {
            self.total = total;
        }
        let initial_frame = self.initial_frame_number();
        self.ordinary_handoff_frame = self.preparing_presentation.as_ref().map(|_| initial_frame);
        self.playhead = self.preparing_presentation.as_ref().map_or(
            f64::from(initial_frame) / f64::from(EDITOR_PREVIEW_FPS),
            |presentation| {
                presentation
                    .playback
                    .playhead_seconds
                    .clamp(0.0, self.total_duration())
            },
        );
        self.view.playhead = self.playhead;
        if let Some(instance) = &self.instance {
            if instance.preparing_adoption().is_some() {
                self.ordinary_handoff_frame = None;
                let instance = instance.clone();
                let resolution = self.preview_resolution();
                gpui_tokio::Tokio::spawn(cx, async move {
                    match instance
                        .start_preparing_handoff(EDITOR_PREVIEW_FPS, resolution)
                        .await
                    {
                        Ok(true) => {}
                        _ => request_frame(&instance, initial_frame, resolution),
                    }
                })
                .detach();
            } else {
                request_frame(instance, initial_frame, self.preview_resolution());
            }
        }
        cx.notify();
        window.refresh();
    }

    // -- Transport -----------------------------------------------------------

    /// `isAtEnd()` (`Player.tsx:156-159`): `total > 0 && total - playbackTime
    /// <= 0.1`.
    fn is_at_end(&self) -> bool {
        is_at_end(self.total, self.playhead)
    }

    pub(crate) fn total_duration(&self) -> f64 {
        if self.total > 0.0 {
            self.total
        } else {
            self.summary().map_or(0.0, |summary| summary.duration)
        }
    }

    /// A playhead position off `on_state_change`, drained on the main thread.
    ///
    /// This is the whole live-playhead path: the engine emits
    /// `PlaybackEvent::Frame(n)`, `EditorInstance` turns it into
    /// `modify_and_emit_state(|s| s.playhead_position = n)`
    /// (`editor_instance.rs:476-482`), and the frontend's equivalent of this
    /// is `setEditorState("playbackTime", payload.playhead_position / FPS)`
    /// (`Editor.tsx:482-486`).
    pub fn playhead_changed(&mut self, frame: u32, window: &mut Window, cx: &mut Context<Self>) {
        let next = frame as f64 / EDITOR_PREVIEW_FPS as f64;
        if (next - self.playhead).abs() < f64::EPSILON {
            return;
        }
        self.playhead = next;
        self.view.playhead = next;
        self.view.playing = self.playing;
        if self.playing && frame != self.playhead_epoch_start {
            // The first sample past the epoch's start frame is what proves
            // the engine is live. Samples *at* the start frame are the play
            // command's own seek echo and the engine's first tick -- both can
            // arrive long before frames actually flow, and anchoring the
            // extrapolation on them would re-create the jump.
            self.playhead_epoch_live = true;
        }

        // `createEffect(() => { if (isAtEnd() && editorState.playing) {
        // commands.stopPlayback(); setEditorState("playing", false); } })`
        // (`Player.tsx:205-210`). The playhead is *not* rewound -- it stays at
        // the end, which is what makes the button show Play again and the next
        // press restart from 0.
        // `Play shot` stops itself at the shot's own end, the way the
        // end-of-media effect stops at the timeline's.
        if self.playing
            && let Some(until) = self.play_until
            && next >= until - 1. / f64::from(EDITOR_PREVIEW_FPS)
        {
            self.stop_playback(cx);
        }

        if self.playing && self.is_at_end() {
            self.stop_playback(cx);
        }

        self.last_playhead_redraw = Instant::now();
        self.invalidate_playback_chrome(window, cx);
        self.transcript_sync_active(self.playing, cx);
    }

    /// The pause half of `handlePlayPauseClick`, also used by the end-of-media
    /// effect, by prev/next, and by the clips sidebar's import path
    /// (`ClipsSidebar.tsx:508-511`).
    pub(crate) fn stop_playback(&mut self, cx: &mut Context<Self>) {
        self.play_until = None;
        self.playback_follow.reset();
        if self.preparing_transport_active() {
            self.preparing_command(None, Some(false));
            return;
        }
        if let Some(transport) = &self.transport {
            transport.pause();
            if let Some(presentation) = &mut self.preparing_presentation {
                presentation.playback.playing = false;
            }
        }
        let was_playing = self.playing;
        if was_playing {
            self.playing = false;
            self.view.playing = false;
            self.report_playback();
        }
        self.paused_requests = self
            .instance
            .as_ref()
            .map(|instance| instance.preview_tx.subscribe());
        self.enhanced_redraw_due = was_playing && self.project.enhance_quality;
        self.schedule_sharp_preview(Duration::ZERO, cx);
        cx.notify();
    }

    /// The engine stopped without being asked -- end of timeline under a live
    /// seek, the warmup's no-frames abort, or an error. Without this the
    /// window would keep showing Pause over a dead engine until the user
    /// pressed it twice. Runs the ordinary pause path so `Desired` stays
    /// UI-owned and the run's stats still get reported.
    pub fn engine_stopped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preparing_transport_active() {
            self.retry_preparing_candidate(window, cx);
            return;
        }
        if !self.playing {
            return;
        }
        tracing::info!("playback engine stopped on its own; resetting transport UI");
        self.stop_playback(cx);
        window.refresh();
    }

    fn start_playback(&mut self, from: f64, cx: &mut Context<Self>) {
        self.set_preview_comparing(false, cx);
        self.enhanced_redraw_due = false;
        let Some(transport) = &self.transport else {
            return;
        };
        self.ordinary_handoff_frame = None;
        self.preparing_presentation = None;
        self.preparing_seed = None;
        self.sharp_preview = None;
        self.playback_follow.reset();
        // `Math.floor(editorState.playbackTime * FPS)`.
        let frame = (from.max(0.0) * EDITOR_PREVIEW_FPS as f64).floor() as u32;
        transport.play_from(frame);
        self.playhead = from.max(0.0);
        self.view.playhead = self.playhead;
        // A new play epoch: `last_playhead_redraw` still points at the
        // previous epoch's final sample, so extrapolating from it would draw
        // the playhead ahead of where it stands and snap back when the
        // engine's first frame lands. Parked until `playhead_changed` applies
        // a sample from this epoch.
        self.playhead_epoch_live = false;
        self.playhead_epoch_start = frame;
        self.playing = true;
        self.view.playing = true;
        self.play_mark = self
            .stats
            .as_ref()
            .map(|stats| (Instant::now(), stats.snapshot()));
        // Playhead events land at the preview fps (`EDITOR_PREVIEW_FPS`,
        // 60Hz), and each one already repaints the timeline and transport
        // through `invalidate_playback_chrome`. The ticker exists for render
        // stalls: when frames stop arriving, it keeps the extrapolated
        // playhead line (`last_playhead_redraw` in the ruler render) gliding.
        // In steady state a tick that lands right after a playhead event
        // would be a duplicate rebuild of both sections, so it only notifies
        // once an event is overdue.
        self.playback_tick += 1;
        let generation = self.playback_tick;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        if this.playback_tick != generation || !this.playing {
                            return false;
                        }
                        if this.last_playhead_redraw.elapsed() < Duration::from_millis(15) {
                            return true;
                        }
                        this.invalidate_playhead_layer(cx);
                        this.invalidate_transport_clock(cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// The 3D panel's `Play shot`: start on the shot's first frame and stop on
    /// its last, so the move can be watched without scrubbing back.
    pub(crate) fn play_camera3d_shot(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((start, end)) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.camera3d_segments.get(index))
            .map(|segment| {
                (
                    crate::editor_panels::camera3d_pose_seek_time(
                        segment,
                        false,
                        EDITOR_PREVIEW_FPS,
                    ),
                    segment.end,
                )
            })
        else {
            return;
        };
        if self.playing {
            self.stop_playback(cx);
        }
        self.start_playback(start, cx);
        self.play_until = Some(end);
        cx.notify();
    }

    pub(crate) fn play_range(&mut self, from: f64, until: f64, cx: &mut Context<Self>) {
        if self.playing {
            self.stop_playback(cx);
        }
        self.start_playback(from.max(0.0), cx);
        self.play_until = Some(until);
        cx.notify();
    }

    /// The perf gate's line, emitted every time playback stops.
    fn report_playback(&mut self) {
        let (Some((started, before)), Some(stats)) = (self.play_mark.take(), self.stats.as_ref())
        else {
            return;
        };
        let elapsed = started.elapsed().as_secs_f64();
        let delta = stats.snapshot().since(before);
        tracing::info!("{}", delta.report(elapsed));
    }

    /// `handlePlayPauseClick` (`Player.tsx:212-233`), verbatim: at the end,
    /// restart from 0; playing, stop; otherwise seek to the playhead and go.
    pub fn toggle_play(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.blank_start_shown() {
            return;
        }
        if self.preparing_transport_active() {
            if self.preparing_controls_ready() {
                let seek = self.is_at_end().then_some(0.0);
                self.preparing_command(seek, Some(!self.playing));
            }
            return;
        }
        if self.ordinary_handoff_frame.is_some() {
            let at_end = self.is_at_end();
            let target = self
                .preparing_presentation
                .as_mut()
                .and_then(|presentation| presentation.toggle_handoff_playback(at_end));
            if let Some(target) = target {
                self.seek_to_time(target, cx);
            }
            cx.notify();
            return;
        }
        if self.is_at_end() {
            self.stop_playback(cx);
            self.start_playback(0.0, cx);
        } else if self.playing {
            self.stop_playback(cx);
        } else {
            let from = self.playhead;
            self.start_playback(from, cx);
        }
    }

    /// `seekPlayheadTo` (`Timeline/index.tsx:829-853`), minus the source's
    /// stop/seek/restart round trip: the driver live-seeks the running engine
    /// (`PlaybackHandle::seek`), so a scrub during playback holds the last
    /// picture for one decode instead of paying a warmup per tick.
    pub fn seek_to_time(&mut self, time: f64, cx: &mut Context<Self>) {
        // Moving the playhead by hand ends any shot audition.
        self.play_until = None;
        if self.preparing_transport_active() {
            self.preparing_command(Some(time), None);
            return;
        }
        let Some(transport) = &self.transport else {
            if let Some(target) = self
                .preparing_presentation
                .as_ref()
                .and_then(|presentation| presentation.seek_target(time, EDITOR_PREVIEW_FPS))
            {
                self.preparing_command(Some(target), None);
            }
            return;
        };
        let time = time.clamp(0.0, self.total_duration());
        // `Math.round(newTime * FPS)` -- "round to nearest frame to prevent
        // off-by-one drift".
        let mut frame = (time * EDITOR_PREVIEW_FPS as f64).round() as u32;
        if self.ordinary_handoff_frame.is_some() {
            frame = frame.min(
                ((self.total_duration() * f64::from(EDITOR_PREVIEW_FPS)).ceil() as u32)
                    .saturating_sub(1),
            );
            self.ordinary_handoff_frame = Some(frame);
            if let Some(presentation) = &mut self.preparing_presentation {
                presentation.playback.playhead_seconds = time;
            }
        }
        if self.playing {
            // A live seek re-anchors the engine's clock at the target, and
            // the drawn line re-anchors with it: the engine's immediate
            // `Frame(target)` echo lands at exactly `playhead_epoch_start`,
            // and only a sample past it proves frames are flowing again (see
            // `playhead_extrapolation`).
            self.playhead_epoch_live = false;
            self.playhead_epoch_start = frame;
            transport.play_from(frame);
        } else {
            transport.seek(frame);
        }
        self.playhead = time;
        self.view.playhead = time;
        self.view.playing = self.playing;
        cx.notify();
    }

    /// The prev button (`Player.tsx:370-381`): stop, playhead to 0, and the
    /// timeline transform back to the start. **Not** a frame step -- neither
    /// transport button is one in the Tauri editor.
    fn chapter_mark_times(&self) -> Vec<f64> {
        timeline::chapter_marker_times(
            &self.chapter_marks.recorded_times(),
            &self.clip_display_durations,
            &self.timeline.clips,
        )
    }

    pub fn jump_to_start(&mut self, cx: &mut Context<Self>) {
        self.jump_to(0.0, cx);
    }

    fn jump_to(&mut self, time: f64, cx: &mut Context<Self>) {
        if self.preparing_transport_active() && self.preparing_controls_ready() {
            self.preparing_command(Some(time), Some(false));
            return;
        }
        self.stop_playback(cx);
        self.seek_to_time(time, cx);
    }

    fn step_playhead(&mut self, frames: i32, cx: &mut Context<Self>) {
        let target = stepped_playhead(self.playhead, self.total_duration(), frames);
        if self.preparing_transport_active() && self.preparing_controls_ready() {
            self.preparing_command(Some(target), Some(false));
            return;
        }
        self.stop_playback(cx);
        self.seek_to_time(target, cx);
    }

    /// The next button (`Player.tsx:395-405`): stop, playhead to the end.
    pub fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        if self.preparing_transport_active() && self.preparing_controls_ready() {
            if let Some(target) = self
                .preparing_presentation
                .as_ref()
                .and_then(|presentation| presentation.last_playable_frame_time(EDITOR_PREVIEW_FPS))
            {
                self.preparing_command(Some(target), Some(false));
            }
            return;
        }
        self.stop_playback(cx);
        let total = self.total_duration();
        self.seek_to_time(total, cx);
    }

    /// Harness only (`FRAMEEVER_GPUI_AUTO_SEEK`, `FRAMEEVER_GPUI_AUTO_PLAYBACK_TORTURE`):
    /// seek to a fraction along the timeline.
    ///
    /// It goes the long way round -- fraction to a window x, then through the
    /// same [`Self::time_at`] mapping a real click takes -- so the geometry is
    /// exercised too. Only gpui's event delivery is skipped, for the same
    /// reason as every other `FRAMEEVER_GPUI_AUTO_*` hook: unprivileged synthetic
    /// clicks are dropped.
    pub fn seek_fraction(&mut self, fraction: f64, window: &mut Window, cx: &mut Context<Self>) {
        let viewport_width: f32 = window.viewport_size().width.into();
        let x = timeline::content_left()
            + timeline::content_width(viewport_width) * fraction.clamp(0.0, 1.0) as f32;
        let time = self.time_at(x, viewport_width);
        self.seek_to_time(time, cx);
    }

    /// Harness only (`FRAMEEVER_GPUI_AUTO_PLAYBACK`): stop and emit the run's
    /// numbers. Identical to pressing pause -- the report is emitted on every
    /// stop, this just guarantees one happens.
    pub fn stop_for_measurement(&mut self, cx: &mut Context<Self>) {
        self.stop_playback(cx);
    }

    pub(crate) fn has_waveforms(&self) -> (bool, bool) {
        let present = |tables: &[Arc<Vec<f32>>]| tables.iter().any(|peaks| !peaks.is_empty());
        (
            present(&self.timeline.mic_waveforms),
            present(&self.timeline.system_waveforms),
        )
    }

    pub(crate) fn waveform_cache_stats(&self) -> crate::editor_timeline::WaveformPathStats {
        self.timeline.waveform_paths.stats()
    }

    pub(crate) fn bench_preview_canvas(&self, window: &Window) -> Option<[u32; 2]> {
        let frame = self.player_frame_rect.get()?.frame;
        let scale = window.scale_factor() * crate::editor_latency::backing_scale();
        let device = |length: Pixels| (f32::from(length) * scale).round() as u32;
        Some([device(frame.size.width), device(frame.size.height)])
    }

    pub(crate) fn bench_pump_snapshot(&self) -> Option<StatsSnapshot> {
        self.stats.as_ref().map(|stats| stats.snapshot())
    }

    pub(crate) fn bench_zoom_end_handle(
        &self,
        index: usize,
        viewport_width: f32,
    ) -> Option<(u32, f32)> {
        let segment = self.timeline.segments(TrackKind::Zoom).get(index)?;
        let content = timeline::content_width(viewport_width);
        let x = ((segment.end - self.view.transform.position) / self.secs_per_pixel(viewport_width))
            as f32
            - 2.;
        (2.0..content)
            .contains(&x)
            .then(|| (segment.lane, timeline::content_left() + x))
    }

    pub(crate) fn bench_zoom_segment(&self, index: usize) -> Option<(f64, f64)> {
        self.timeline
            .segments(TrackKind::Zoom)
            .get(index)
            .map(|segment| (segment.start, segment.end))
    }

    pub(crate) fn bench_zoom_count(&self) -> usize {
        self.timeline.segments(TrackKind::Zoom).len()
    }

    pub(crate) fn bench_zoom_to(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let total = self.total_duration();
        self.view
            .transform
            .update_zoom(seconds, self.playhead, total);
        cx.notify();
    }

    fn capture_playback_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.transcript_word_edit_tab(event, window, cx) {
            return;
        }
        if traverse_editor_focus(event, window, cx) {
            return;
        }
        if !self.visual_ready() {
            let key = &event.keystroke;
            let close = (key.key == "w" && (key.modifiers.platform || key.modifiers.control))
                || (key.key == "f4" && key.modifiers.alt);
            if !close {
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if !is_playback_shortcut(
            &event.keystroke,
            ui::text_input_has_focus(window, cx),
            self.sidebar.menu.is_some() || self.toolbar_menu.is_some(),
        ) {
            return;
        }
        // Focused GPUI buttons arm a second click on key-up unless Space is
        // consumed before their key-down listener runs.
        window.prevent_default();
        cx.stop_propagation();
        if !event.is_held {
            self.toggle_play(window, cx);
        }
    }

    /// The editor's key bindings live in `useEditorShortcuts`
    /// (`Player.tsx:236-286`): `Space` play/pause, `S` split (E4's) and
    /// `Mod+=` / `Mod+-` zoom. `Mod` is Cmd-or-Ctrl
    /// (`useEditorShortcuts.ts:10`) and `e.repeat` is ignored there
    /// (`:42`) as `is_held` is here.
    fn on_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visual_ready() {
            return;
        }
        // Crop mode first. It takes Escape and the four arrows and lets
        // **everything else through**, which is what the source does: the
        // dialog is a Kobalte modal but `useEditorShortcuts` and the
        // timeline's own listener are both bound on `document`, and Kobalte
        // does not stop key events reaching them. So Space still plays, `S`
        // still toggles the scissors and Backspace still deletes the timeline
        // selection with the cropper open. See the README.
        if self.crop.is_some() {
            // gpui delivers AppKit's key repeat; the cropper's own rAF ticker
            // owns repetition (`Cropper.tsx:1019-1022`), so a repeat must not
            // double-apply.
            if event.is_held {
                if crate::editor_crop::is_nudge_key(event.keystroke.key.as_str()).is_some() {
                    cx.stop_propagation();
                }
                return;
            }
            if self.crop_key_down(event, window, cx) {
                cx.stop_propagation();
                window.refresh();
                return;
            }
        }

        if self.full_screen_preview {
            match full_screen_key(&event.keystroke) {
                Some(FullScreenKey::Exit) if !event.is_held => {
                    self.toggle_full_screen_preview(window, cx);
                }
                Some(FullScreenKey::Step(frames)) => {
                    self.step_playhead(frames, cx);
                    window.refresh();
                }
                _ => {}
            }
            cx.stop_propagation();
            return;
        }

        if self.lane_reorder.is_some() && event.keystroke.key == "escape" && !event.is_held {
            self.cancel_lane_reorder(cx);
            cx.stop_propagation();
            return;
        }

        if (self.shapes.tool.is_some() || self.shapes.menu.is_some())
            && event.keystroke.key == "escape"
            && !event.is_held
        {
            self.arm_shape_tool(None, cx);
            cx.stop_propagation();
            window.refresh();
            return;
        }
        if !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !ui::text_input_has_focus(window, cx)
            && self.canvas_overlay_visible()
            && self
                .selection
                .as_ref()
                .is_some_and(|selection| selection.track == TrackKind::Shape)
        {
            let direction = match event.keystroke.key.as_str() {
                "left" => Some((-1., 0.)),
                "right" => Some((1., 0.)),
                "up" => Some((0., -1.)),
                "down" => Some((0., 1.)),
                _ => None,
            };
            if let Some(direction) = direction
                && self.shape_nudge(direction, event.keystroke.modifiers.shift, window, cx)
            {
                cx.stop_propagation();
                window.refresh();
                return;
            }
        }
        // The canvas arrow-key nudge is scoped outside `useEditorShortcuts`
        // precisely so held keys repeat (`CanvasElementsOverlay.tsx:561-565`),
        // so it is the one editor shortcut that runs on a repeat.
        if !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !ui::text_input_has_focus(window, cx)
            && self.canvas_selection.is_some()
        {
            let key = event.keystroke.key.as_str();
            if key == "escape" && !event.is_held {
                self.canvas_selection = None;
                cx.stop_propagation();
                cx.notify();
                window.refresh();
                return;
            }
            let direction = match key {
                "left" => Some((-1., 0.)),
                "right" => Some((1., 0.)),
                "up" => Some((0., -1.)),
                "down" => Some((0., 1.)),
                _ => None,
            };
            if let Some(direction) = direction
                && self.canvas_nudge(direction, event.keystroke.modifiers.shift, window, cx)
            {
                cx.stop_propagation();
                window.refresh();
                return;
            }
        }

        let arrow_owners = ArrowKeyOwners {
            text_input: ui::text_input_has_focus(window, cx),
            canvas_selection: self.canvas_selection.is_some(),
            menu: self.crop.is_some()
                || self.sidebar.menu.is_some()
                || self.toolbar_menu.is_some()
                || self.presets_menu.is_some()
                || self.style_presets.menu_open(),
            lane_reorder: self.lane_reorder.is_some(),
        };
        if let Some(frames) = playhead_step_frames(&event.keystroke, arrow_owners) {
            cx.stop_propagation();
            self.step_playhead(frames, cx);
            window.refresh();
            return;
        }
        if !event.is_held
            && let Some(boundary) = playhead_boundary(&event.keystroke, arrow_owners)
        {
            cx.stop_propagation();
            match boundary {
                PlayheadBoundary::Start => self.jump_to_start(cx),
                PlayheadBoundary::End => self.jump_to_end(cx),
            }
            window.refresh();
            return;
        }
        if !event.is_held
            && let Some(jump) = chapter_jump(&event.keystroke, arrow_owners)
        {
            cx.stop_propagation();
            if let Some(time) = adjacent_chapter(&self.chapter_mark_times(), self.playhead, jump) {
                self.jump_to(time, cx);
            }
            window.refresh();
            return;
        }

        if event.is_held {
            return;
        }
        // `useEditorShortcuts`' scope gate (`Player.tsx:236-245`) and the
        // timeline listener's own guard (`TL/index.tsx:960-966`): a focused
        // `input`/`textarea` suppresses every editor shortcut.
        //
        // Only the *bare* keys below need it. Backspace, Cmd-Z, Cmd-Y, Cmd-A
        // and Cmd-=/- are all bound as actions in the `TextInput` key context,
        // and a matched binding consumes the keystroke before any
        // `on_key_down` listener on the dispatch path runs
        // (`gpui/src/window.rs:5280-5296`), so they never reach here at all.
        // `s`, `c`, `space`, `delete` and `escape` cannot be bound that way:
        // a binding is matched *before* AppKit hands the event to the input
        // context (`gpui_macos/src/window.rs:2217-2250`), so binding a
        // printable key would mean it could never be typed. Hence the gate.
        // An open `KSelect` menu takes its own keys first -- arrows, Home /
        // End, Enter, Escape -- and consuming Escape here is what keeps it from
        // also clearing the timeline selection underneath.
        if self.sidebar.menu.is_some()
            && self.sidebar_menu_key(event.keystroke.key.as_str(), window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.toolbar_menu.is_some()
            && self.toolbar_menu_key(event.keystroke.key.as_str(), window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.chapter_marks_panel.is_some()
            && event.keystroke.key.as_str() == "escape"
            && !ui::text_input_has_focus(window, cx)
        {
            self.chapter_marks_panel = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.add_track.is_some() && event.keystroke.key.as_str() == "escape" {
            self.add_track = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.clip_speed.is_some() && event.keystroke.key.as_str() == "escape" {
            self.clip_speed = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.transition_popover.is_some() && event.keystroke.key.as_str() == "escape" {
            self.transition_popover = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.sidebar.color_picker.is_some() && event.keystroke.key.as_str() == "escape" {
            self.close_color_picker(cx);
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key.as_str() == "escape"
            && (self.presets_menu.is_some()
                || self.preset_dialog.is_some()
                || self.style_presets.menu_open())
        {
            self.end_look_preview(cx);
            self.presets_menu = None;
            self.preset_dialog = None;
            self.style_presets.close_menu();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // The clips overlays -- the import menu and the record modal
        // (`ClipsSidebar.tsx:764-775`).
        if event.keystroke.key.as_str() == "escape" && self.clips_overlay_escape(cx) {
            cx.stop_propagation();
            return;
        }
        if ui::text_input_has_focus(window, cx) {
            return;
        }
        let keystroke = &event.keystroke;
        let modifier = keystroke.modifiers.platform || keystroke.modifiers.control;

        // `if (e.code === "Backspace" || (e.code === "Delete" &&
        // hasNoModifiers))` (`TL/index.tsx:963`) -- note the asymmetry:
        // **Backspace deletes whatever is held**, forward-delete only bare. It
        // is checked before the modifier gates below for that reason.
        if keystroke.key.as_str() == "backspace" {
            cx.stop_propagation();
            self.delete_selection(window, cx);
            return;
        }

        // Undo / redo, registered on `window` by `createStoreHistory`
        // (`ED/context.ts:1931-1948`): `Mod+Z`, `Shift+Mod+Z` and `Mod+Y`.
        if modifier && !keystroke.modifiers.alt {
            match keystroke.key.as_str() {
                "z" => {
                    cx.stop_propagation();
                    if keystroke.modifiers.shift {
                        self.redo(window, cx);
                    } else {
                        self.undo(window, cx);
                    }
                    window.refresh();
                    return;
                }
                "y" => {
                    cx.stop_propagation();
                    self.redo(window, cx);
                    window.refresh();
                    return;
                }
                "c" if !keystroke.modifiers.shift && self.copy_selection() => {
                    cx.stop_propagation();
                    return;
                }
                "v" if !keystroke.modifiers.shift && self.segment_clipboard.is_some() => {
                    cx.stop_propagation();
                    self.paste_segments(window, cx);
                    window.refresh();
                    return;
                }
                "d" if !keystroke.modifiers.shift && self.selection.is_some() => {
                    cx.stop_propagation();
                    self.duplicate_selection(window, cx);
                    window.refresh();
                    return;
                }
                // `Cmd/Ctrl+A` expands the selection to the whole track.
                "a" if !keystroke.modifiers.shift => {
                    cx.stop_propagation();
                    self.select_all_on_track(cx);
                    window.refresh();
                    return;
                }
                _ => {}
            }
        }

        if modifier && !keystroke.modifiers.alt {
            // The combo normaliser maps both `=` and `+` onto `=`
            // (`useEditorShortcuts.ts:12-30`); gpui reports the unshifted key,
            // so `shift-=` arrives as `=` too.
            let step = match keystroke.key.as_str() {
                "=" | "+" => Some(1. / 1.1),
                "-" | "_" => Some(1.1),
                _ => None,
            };
            if let Some(step) = step {
                cx.stop_propagation();
                // The origin is `editorState.playbackTime` -- the playhead, not
                // the pointer and not `previewTime` (`Player.tsx:256-271`).
                let origin = self.playhead;
                self.zoom_by(step, origin, cx);
                window.refresh();
            }
            return;
        }
        if let Some(faster) = preview_speed_shortcut(keystroke)
            && !self.has_open_menu()
        {
            cx.stop_propagation();
            self.step_preview_speed(faster, window, cx);
            return;
        }
        if keystroke.modifiers.platform
            || keystroke.modifiers.control
            || keystroke.modifiers.alt
            || keystroke.modifiers.shift
        {
            return;
        }
        // The Auto scene picker owns the digits while it is open, which is
        // how a count is chosen without reaching for the pointer.
        if self.camera3d_picker
            && let Ok(count) = keystroke.key.parse::<usize>()
            && (1..=crate::editor_panels::AUTO_CAMERA3D_MAX_SHOTS).contains(&count)
        {
            cx.stop_propagation();
            self.apply_auto_camera3d_scene(count, window, cx);
            window.refresh();
            return;
        }
        match keystroke.key.as_str() {
            // `e.code === "Backspace" || (e.code === "Delete" &&
            // hasNoModifiers)` (`TL/index.tsx:963`). gpui reports the main
            // delete key as `backspace` and forward-delete as `delete`, which
            // is the same split `e.code` makes.
            "delete" => {
                cx.stop_propagation();
                self.delete_selection(window, cx);
            }
            // `S` toggles the scissors (`Player.tsx:246-254`) and `C` performs
            // the cut (`TL/index.tsx:1007-1013`) -- two different keys, and
            // two different listeners in the source.
            "s" => {
                cx.stop_propagation();
                self.toggle_split_mode(cx);
                window.refresh();
            }
            "c" => {
                cx.stop_propagation();
                self.split_at_playhead(window, cx);
            }
            "m" => {
                cx.stop_propagation();
                self.add_chapter_mark_at_playhead(window, cx);
            }
            "q" => {
                cx.stop_propagation();
                self.delete_clip_side(None, edits::ClipSide::Left, window, cx);
            }
            "w" => {
                cx.stop_propagation();
                self.delete_clip_side(None, edits::ClipSide::Right, window, cx);
            }
            "f" => {
                cx.stop_propagation();
                self.toggle_full_screen_preview(window, cx);
            }
            "escape" => {
                cx.stop_propagation();
                if self.lane_reorder.is_some() {
                    self.cancel_lane_reorder(cx);
                    return;
                }
                if self.minimap_drag.take().is_some() {
                    cx.notify();
                    return;
                }
                if self.audio_picker.is_some() {
                    self.audio_picker = None;
                    cx.notify();
                    return;
                }
                if self.camera3d_picker {
                    self.close_camera3d_picker(cx);
                    return;
                }
                if self.split_mode {
                    self.toggle_split_mode(cx);
                } else if self.selection.is_some() {
                    self.set_selection(None, cx);
                    self.note_edit("deselect", None);
                } else {
                    self.panel_escape(window, cx);
                }
                window.refresh();
            }
            _ => {}
        }
    }

    // -- The timeline transform ----------------------------------------------

    /// `transform.updateZoom(zoom * factor, origin)`.
    fn zoom_by(&mut self, factor: f64, origin: f64, cx: &mut Context<Self>) {
        let total = self.total_duration();
        let zoom = self.view.transform.zoom;
        self.view
            .transform
            .update_zoom(zoom * factor, origin, total);
        self.note_transform("zoom", Some(origin));
        cx.notify();
    }

    fn minimap_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        cx.stop_propagation();
        let (left, width) = timeline::minimap_bounds(f32::from(window.viewport_size().width));
        let total = self.total_duration();
        self.minimap_drag = timeline::MinimapDrag::begin(
            f32::from(event.position.x),
            left,
            width,
            total,
            &mut self.view.transform,
        );
        if self.minimap_drag.is_some() {
            tracing::debug!(
                kind = ?self.minimap_drag.map(|drag| drag.kind),
                position = ?event.position,
                "timeline minimap drag started"
            );
            self.view.preview_time = None;
            cx.notify();
        }
    }

    /// One line per transform change. The zoom anchor and the pan clamp are
    /// only checkable end to end if the numbers come out of the running app,
    /// so they do -- at `info`, because the frame pump's own logging is at
    /// `debug` and would drown it.
    fn note_transform(&self, reason: &'static str, origin: Option<f64>) {
        tracing::info!(
            reason,
            zoom = format!("{:.4}", self.view.transform.zoom),
            position = format!("{:.4}", self.view.transform.position),
            origin = origin.map(|origin| format!("{origin:.4}")),
            "timeline transform"
        );
    }

    fn wheel_pans_time(&self, event: &gpui::ScrollEvent, window: &Window) -> bool {
        let pixels = event.delta.pixel_delta(window.line_height());
        let (x, y) = (f32::from(pixels.x).abs(), f32::from(pixels.y).abs());
        x > y * 0.5
            || event.modifiers.shift
            || (matches!(event.delta, gpui::ScrollDelta::Lines(_))
                && f32::from(self.timeline_scroll.max_offset().y) <= 0.)
    }

    /// The wheel (`TL/index.tsx:1189-1207`), rAF-coalescing aside.
    ///
    /// gpui's scroll delta is the amount the *content* moves, which is the
    /// opposite sign to the DOM's `deltaX`/`deltaY` (`div.rs:3123-3124` adds it
    /// straight onto a scroll offset that is negative when scrolled down), so
    /// it is negated back into the source's convention before any of the
    /// source's arithmetic touches it.
    fn timeline_wheel(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pixels = event.delta.pixel_delta(window.line_height());
        let delta_x = -f32::from(pixels.x) as f64;
        let delta_y = -f32::from(pixels.y) as f64;
        let total = self.total_duration();

        let horizontal = self.wheel_pans_time(event, window);
        if event.modifiers.control || horizontal {
            let offset = self.timeline_scroll.offset();
            let editor = cx.entity().downgrade();
            cx.defer(move |cx| {
                if let Some(editor) = editor.upgrade() {
                    editor.update(cx, |this, _| {
                        this.timeline_scroll.set_offset(offset);
                    });
                }
            });
        }

        if event.modifiers.control {
            let origin = self.view.preview_time.unwrap_or(self.playhead);
            let delta = timeline::wheel_zoom_delta(delta_y, self.view.transform.zoom);
            let zoom = self.view.transform.zoom;
            self.view.transform.update_zoom(zoom + delta, origin, total);
        } else if horizontal {
            let delta = if delta_x.abs() > 0.5 {
                delta_x
            } else {
                delta_y
            };
            let viewport_width: f32 = window.viewport_size().width.into();
            let content_width = timeline::content_width(viewport_width);
            let delta = if let gpui::ScrollDelta::Lines(_) = event.delta {
                let line = f64::from(f32::from(window.line_height())).max(1.);
                delta / line * (f64::from(content_width) / 25.).max(line)
            } else {
                delta
            };
            let secs_per_pixel = self.view.transform.secs_per_pixel(content_width);
            let position = self.view.transform.position + secs_per_pixel * delta;
            self.view.transform.set_position(position, total);
        } else {
            return;
        }
        self.note_transform("wheel", None);
        cx.notify();
    }

    /// Pinch-to-zoom. In the webview a trackpad pinch arrives as `ctrl+wheel`
    /// and goes down the `e.ctrlKey` branch above; gpui delivers a native
    /// [`gpui::PinchEvent`] instead, so this is the one place the transcription
    /// cannot be literal. The mapping is Chromium's own synthesis --
    /// `deltaY = -delta * 100` -- fed into the same
    /// `deltaY * sqrt(zoom) / 30`, so the feel and the anchor match.
    fn timeline_pinch(
        &mut self,
        event: &gpui::PinchEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = self.total_duration();
        let origin = self.view.preview_time.unwrap_or(self.playhead);
        let delta_y = -(event.delta as f64) * 100.;
        let delta = timeline::wheel_zoom_delta(delta_y, self.view.transform.zoom);
        let zoom = self.view.transform.zoom;
        self.view.transform.update_zoom(zoom + delta, origin, total);
        self.note_transform("pinch", Some(origin));
        cx.notify();
    }

    pub(crate) fn invalidate_playback_chrome(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_playhead_layer(cx);
        self.invalidate_transport_clock(cx);
        // While playing, nothing else the parent renders reads the playhead:
        // the canvas overlay is hidden (`canvas_overlay_visible`) and the
        // scene-mode pane gates on it too. Notifying the parent here would
        // rebuild every cached section -- header, toolbar, sidebar included --
        // at the 60Hz playhead rate, which is the same class of rebuild that
        // measured 40ms/frame on the text-panel sidebar. A paused playhead
        // change keeps the full invalidation: the overlay's element boxes
        // appear and disappear as the playhead crosses segments. Pointer hover
        // goes through `invalidate_hover_chrome` instead, and an arriving
        // paused frame whose layout changed still notifies the whole editor.
        if !self.playing {
            cx.notify();
        }
    }

    fn emit_preview_frame(&self) {
        let Some(instance) = &self.instance else {
            return;
        };
        if self.playing {
            return;
        }
        let time = self.view.preview_time.unwrap_or(self.playhead).max(0.0);
        request_frame(
            instance,
            (time * EDITOR_PREVIEW_FPS as f64).floor() as u32,
            self.preview_resolution(),
        );
    }

    pub(crate) fn schedule_sharp_preview(
        &mut self,
        delay: Duration,
        cx: &mut Context<Self>,
    ) -> SharpPreview {
        self.sharp_preview = None;
        if self.playing {
            return SharpPreview::Playing;
        }
        let may_sharpen = self.preview_quality != crate::store::EditorPreviewQuality::Quarter;
        if !may_sharpen && !self.enhanced_redraw_due {
            return SharpPreview::ChosenQuality;
        }
        if self.preparing_presentation.is_some()
            || self.ordinary_handoff_frame.is_some()
            || self.preparing_transport_active()
        {
            return SharpPreview::Handoff;
        }
        let Some(instance) = self.instance.clone() else {
            return SharpPreview::NoEngine;
        };
        let Some(canvas) = self.preview_canvas_px.get() else {
            return SharpPreview::NoCanvas;
        };
        if !self.enhanced_redraw_due
            && !sharp_preview_needed(canvas, self.preview.read(cx).frame_size)
        {
            return SharpPreview::AlreadySharp;
        }
        let requests = instance.preview_tx.subscribe();
        self.sharp_preview = Some(cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let engine = instance.playback_watch();
            let mut waited = Duration::ZERO;
            while *engine.borrow() {
                if waited >= SHARP_PREVIEW_ENGINE_WAIT {
                    return;
                }
                cx.background_executor()
                    .timer(SHARP_PREVIEW_ENGINE_POLL)
                    .await;
                waited += SHARP_PREVIEW_ENGINE_POLL;
            }
            if requests.has_changed().unwrap_or(true) {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                if view.playing || !view.is_instance(&instance) {
                    return;
                }
                let Some(canvas) = view.preview_canvas_px.get() else {
                    return;
                };
                let frame = view.preview.read(cx).frame_number;
                let requested_since_pause = view
                    .paused_requests
                    .as_ref()
                    .is_none_or(|requests| requests.has_changed().unwrap_or(true));
                let duration = instance
                    .project_config
                    .1
                    .borrow()
                    .timeline
                    .as_ref()
                    .map_or(0.0, |timeline| timeline.duration());
                let pending = instance
                    .preview_tx
                    .borrow()
                    .is_some_and(|(requested, _, _)| {
                        last_preview_frame(duration).map_or(requested, |last| requested.min(last))
                            != frame
                    });
                if requested_since_pause && pending {
                    return;
                }
                let sharpens =
                    may_sharpen && sharp_preview_needed(canvas, view.preview.read(cx).frame_size);
                let size = paused_redraw_size(sharpens, canvas, view.preview_resolution());
                view.enhanced_redraw_due = false;
                instance
                    .preview_tx
                    .send_modify(|value| *value = Some((frame, EDITOR_PREVIEW_FPS, size)));
            });
        }));
        SharpPreview::Scheduled
    }

    fn paused_handoff_done(&mut self, cx: &mut Context<Self>) -> Option<SharpPreview> {
        (!self.playing).then(|| self.schedule_sharp_preview(Duration::ZERO, cx))
    }

    fn finish_ordinary_handoff(
        &mut self,
        target: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SharpPreview> {
        if self.ordinary_handoff_frame != Some(target) {
            return None;
        }
        self.ordinary_handoff_frame = None;
        let resume = self
            .preparing_presentation
            .take()
            .is_some_and(|presentation| presentation.playback.playing);
        self.preparing_seed = None;
        if resume {
            self.start_playback(self.playhead, cx);
        }
        let sharp = self.paused_handoff_done(cx);
        cx.notify();
        window.refresh();
        sharp
    }

    pub(crate) fn preview_frames_presented(&self) -> Option<u64> {
        self.stats
            .as_ref()
            .map(|stats| stats.presented.load(Ordering::Relaxed))
    }

    /// `onMouseMove` on the timeline container (`TL/index.tsx:1170-1188`):
    /// while paused, the pointer's time becomes `previewTime`; outside the
    /// content column, and at all times while playing, it is cleared.
    pub(crate) fn timeline_hover(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        // `if (editorState.playing) return;` -- the handler bails *before* it
        // writes, so a preview time set while paused survives a play rather
        // than being cleared. The ghost is hidden by the render's own
        // `!editorState.playing` gate instead (`TL/index.tsx:1246-1253`).
        if self.playing || self.drag.is_some() || self.minimap_drag.is_some() {
            return;
        }
        let viewport_width: f32 = window.viewport_size().width.into();
        let next = timeline::preview_time_from_x(x, viewport_width, self.view.transform);
        if next != self.view.preview_time {
            self.view.preview_time = next;
            self.emit_preview_frame();
            self.invalidate_playhead_chrome(cx);
        }
    }

    fn timeline_hover_leave(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.playing || self.view.preview_time.is_none() {
            return;
        }
        self.view.preview_time = None;
        self.emit_preview_frame();
        self.invalidate_playhead_chrome(cx);
    }

    pub(crate) fn invalidate_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_view.update(cx, |_, cx| cx.notify());
    }

    /// Pointer-hover state that only the timeline, the transport and the
    /// canvas overlay read. Notifying `self` would rebuild the header, toolbar
    /// and sidebar on every pointer move, because each section observes the
    /// editor. Notifying a child view marks its ancestors dirty instead, so
    /// this window and its canvas overlay still re-render while the untouched
    /// sections are reused from their cache.
    fn invalidate_hover_chrome(&mut self, cx: &mut Context<Self>) {
        self.timeline_view.update(cx, |_, cx| cx.notify());
        self.invalidate_playhead_chrome(cx);
    }

    fn invalidate_playhead_chrome(&mut self, cx: &mut Context<Self>) {
        self.invalidate_playhead_layer(cx);
        self.invalidate_transport_clock(cx);
    }

    fn invalidate_playhead_layer(&mut self, cx: &mut Context<Self>) {
        self.timeline_overlay_view.update(cx, |_, cx| cx.notify());
    }

    fn transport_clock(&self) -> TransportClock {
        transport_clock(self.view, self.playhead, !self.playing || self.is_at_end())
    }

    fn invalidate_transport_clock(&mut self, cx: &mut Context<Self>) {
        if self.transport_drawn.get() != Some(self.transport_clock()) {
            self.transport_controls.update(cx, |_, cx| cx.notify());
        }
    }

    fn set_hovered_track(
        &mut self,
        track: Option<TrackKind>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view.hovered_track != track {
            self.view.hovered_track = track;
            if track != Some(TrackKind::Scene) {
                self.scene_preview_time = None;
            }
            self.invalidate_hover_chrome(cx);
        }
    }

    // -- Timeline seeking ----------------------------------------------------

    fn time_at(&self, x: f32, viewport_width: f32) -> f64 {
        timeline::time_from_x(
            x,
            viewport_width,
            self.view.transform,
            self.total_duration(),
        )
    }

    pub(crate) fn timeline_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        ruler: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.transport.is_none() {
            return;
        }
        self.focus_root(window, cx);
        let viewport_width: f32 = window.viewport_size().width.into();
        let time = self.time_at(f32::from(event.position.x), viewport_width);
        if ruler {
            // `applyScrub()` runs immediately on mousedown.
            self.scrub = Some(Scrub::Ruler);
            self.seek_to_time(time, cx);
        } else {
            self.scrub = Some(Scrub::Press { time });
        }
        cx.notify();
    }

    pub(crate) fn timeline_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scrub != Some(Scrub::Ruler) {
            return;
        }
        // The source clamps the pointer to the content edges while scrubbing
        // (`beginRulerScrub`'s `contentEdges`), so a drag past either end
        // parks the playhead there instead of doing nothing.
        let viewport_width: f32 = window.viewport_size().width.into();
        let left = timeline::content_left();
        let right = left + timeline::content_width(viewport_width);
        let x = f32::from(event.position.x).clamp(left, right);
        let time = self.time_at(x, viewport_width);
        // No throttle: `preview_tx` is a `watch`, so a push that a newer one
        // supersedes is simply overwritten, and the preview renderer cancels
        // in-flight work when it sees a newer instruction
        // (`editor_instance.rs:563-575`).
        self.seek_to_time(time, cx);
    }

    /// The **timeline's own** mouseup, the one the source registers on
    /// `e.currentTarget` (`TL/index.tsx:1157-1162`): a press that is released
    /// over the timeline seeks to where it landed.
    fn timeline_mouse_up(&mut self, cx: &mut Context<Self>) {
        if let Some(Scrub::Press { time }) = self.scrub.take() {
            self.seek_to_time(time, cx);
            // The other half of that listener: a press on bare timeline also
            // clears the selection (`TL/index.tsx:1157-1163`). It is gated on
            // the zoom drag state being idle there, which it always is by the
            // time this runs -- a press *on* a segment stops propagating and
            // never arms this.
            let had = self.selection.is_some();
            self.set_selection(None, cx);
            if had {
                self.note_edit("deselect", None);
            }
        }
        cx.notify();
    }

    /// The **window's** mouseup, which the source uses only to dispose the
    /// press listener (`createEventListener(window, "mouseup", () =>
    /// dispose())`) and to end a ruler scrub. It runs after the timeline's own
    /// handler -- gpui bubbles child to parent -- so a press released *outside*
    /// the timeline is dropped rather than seeking.
    pub(crate) fn window_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.scrub.take().is_some() {
            cx.notify();
        }
    }

    // -- Editing: the pointer ------------------------------------------------

    /// `secsPerPixel()` (`TL/context.ts:91-92`), over the clip track's own box.
    pub(crate) fn secs_per_pixel(&self, viewport_width: f32) -> f64 {
        self.view
            .transform
            .secs_per_pixel(timeline::content_width(viewport_width))
    }

    /// Which pose dot the press landed on, if any. The dots are drawn inside
    /// the box, so this is asked only after the handles have had their say.
    fn camera3d_pose_dot_at(&self, index: usize, x: f64, secs_per_pixel: f64) -> Option<bool> {
        let segment = self.timeline.segments(TrackKind::ThreeD).get(index)?;
        let left = (segment.start - self.view.transform.position) / secs_per_pixel;
        let right = (segment.end - self.view.transform.position) / secs_per_pixel;
        let inset = f64::from(timeline::CAMERA3D_POSE_DOT_INSET);
        let size = f64::from(timeline::CAMERA3D_POSE_DOT);
        if right - left < inset * 2. + size * 2. + 6. {
            return None;
        }
        if (left + inset..=left + inset + size).contains(&x) {
            return Some(false);
        }
        (right - inset - size..=right - inset)
            .contains(&x)
            .then_some(true)
    }

    /// A window x as pixels into the track content column, the space every
    /// segment box is laid out in.
    fn content_x(&self, window_x: f32) -> f64 {
        (window_x - timeline::content_left()) as f64
    }

    /// `useSetPreviewTime` (`TL/Track.tsx:260-266`): every trim writes the edge
    /// it is moving into `previewTime`, so the transport clock reads out the
    /// value being dragged.
    fn set_preview_time(&mut self, time: f64) {
        self.view.preview_time = Some(time.clamp(0.0, self.total_duration()));
        self.emit_preview_frame();
    }

    /// `setEditorState("timeline", "selection", ...)`.
    pub(crate) fn set_selection(&mut self, selection: Option<Selection>, cx: &mut Context<Self>) {
        if selection.is_some() {
            self.video_header = None;
        }
        if self.selection != selection {
            self.style_presets.close_menu();
            self.dismiss_frame_controls(cx);
            self.end_field_edit(cx);
            self.close_color_picker(cx);
            self.sidebar.menu = None;
            dismiss_indexed_sidebar_menu(&mut self.sidebar.menu);
            self.sidebar.style_target = None;
            self.sidebar.scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.follow_camera3d_look(selection.as_ref());
            self.canvas_selection = selection.as_ref().and_then(|selection| {
                if selection.indices.len() != 1 {
                    return None;
                }
                let index = selection.indices[0];
                match selection.track {
                    TrackKind::Image => Some(crate::editor_canvas::CanvasSelection::Image(index)),
                    TrackKind::Text => Some(crate::editor_canvas::CanvasSelection::Text(index)),
                    TrackKind::Mask => Some(crate::editor_canvas::CanvasSelection::Mask(index)),
                    _ => None,
                }
            });
            if selection.is_some()
                && self.audio_import_pending != Some(self.audio_picker_generation)
            {
                self.audio_picker = None;
                self.audio_picker_request = None;
            }
            self.selection = selection;
            self.refresh_image_asset_status();
            cx.notify();
        }
        let selection = self.selection.clone();
        self.follow_selection_to_style(selection.as_ref(), cx);
    }

    /// A 3D shot arriving in the selection brings its own half of the Look
    /// grid with it, so the ring on the look it is sitting on is visible
    /// without hunting for the tab it lives under.
    ///
    /// Only on the way in, and only when the shot itself changed: an edit that
    /// stops a shot matching must not pull the grid out from under the pointer
    /// mid-drag, and a shot that matches nothing keeps whichever half the user
    /// was last looking at.
    fn follow_camera3d_look(&mut self, selection: Option<&Selection>) {
        let Some(next) =
            selection.filter(|next| next.track == TrackKind::ThreeD && next.indices.len() == 1)
        else {
            return;
        };
        let same_shot = self.selection.as_ref().is_some_and(|current| {
            current.track == TrackKind::ThreeD && current.indices == next.indices
        });
        if same_shot {
            return;
        }
        if let Some(look) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.camera3d_segments.get(next.indices[0]))
            .and_then(crate::editor_panels::match_camera3d_look)
        {
            self.sidebar.camera3d_angles = look.kind == crate::editor_panels::LookKind::Angle;
        }
    }

    fn select_lane_header(&mut self, kind: TrackKind, lane: u32, cx: &mut Context<Self>) {
        let time = self.preview_or_playhead();
        let segments = self.timeline.segments(kind);
        let mut active = segments.iter().enumerate().filter(|(_, segment)| {
            segment.lane == lane && time >= segment.start && time < segment.end
        });
        let active_index = if kind == TrackKind::Clip {
            active.next_back()
        } else {
            active.next()
        }
        .map(|(index, _)| index);
        let index = active_index.or_else(|| {
            segments
                .iter()
                .enumerate()
                .find(|(_, segment)| segment.lane == lane)
                .map(|(index, _)| index)
        });
        let seek_time = active_index
            .is_none()
            .then(|| index.and_then(|index| segments.get(index).map(|segment| segment.start)))
            .flatten();
        self.set_selection(index.map(|index| Selection::single(kind, index)), cx);
        if let Some(time) = seek_time {
            self.seek_to_time(time, cx);
        }
    }

    /// A press on a track row. Whatever it lands on decides everything:
    /// a handle trims, a body moves (or splits, in split mode), and bare track
    /// falls through to the timeline container's own press-to-seek -- except on
    /// the zoom track, which creates a segment there.
    pub(crate) fn track_mouse_down(
        &mut self,
        kind: TrackKind,
        lane: u32,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.transport.is_none() {
            return;
        }
        self.focus_root(window, cx);
        if self.clip_anim.is_some() {
            self.clip_anim = None;
            self.clip_anim_generation += 1;
        }
        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let x = self.content_x(f32::from(event.position.x));
        let position = self.view.transform.position;
        let total = self.total_duration();
        let hit = edits::hit_test(
            self.timeline.segments(kind),
            lane,
            x,
            position,
            secs_per_pixel,
        );
        let press_time = self.time_at(f32::from(event.position.x), viewport_width);
        // The whole geometry of the press, so a scripted click's predicted
        // seconds can be checked against what the app actually resolved.
        tracing::debug!(
            track = ?kind,
            lane,
            hit = ?hit,
            x = format!("{x:.2}"),
            secs_per_pixel = format!("{secs_per_pixel:.6}"),
            press_time = format!("{press_time:.4}"),
            split = self.split_mode,
            shift = event.modifiers.shift,
            platform = event.modifiers.platform,
            control = event.modifiers.control,
            alt = event.modifiers.alt,
            selection = ?self.selection,
            "timeline press"
        );

        // The selected 3D shot's pose dots: a press on one picks that pose
        // instead of starting a move. Only inside the body, so the resize
        // handles keep the outer pixels.
        if kind == TrackKind::ThreeD
            && let edits::Hit::Body { index } = hit
            && self
                .selection
                .as_ref()
                .is_some_and(|selection| selection.contains(TrackKind::ThreeD, index))
            && let Some(end) = self.camera3d_pose_dot_at(index, x, secs_per_pixel)
        {
            cx.stop_propagation();
            self.select_camera3d_pose_from_timeline(index, end, cx);
            return;
        }

        let index = match hit {
            Hit::Empty => {
                if matches!(kind, TrackKind::Zoom | TrackKind::ThreeD) {
                    self.begin_gap_create(
                        kind,
                        secs_per_pixel,
                        f32::from(event.position.x),
                        viewport_width,
                        window,
                        cx,
                    );
                } else if kind == TrackKind::Image {
                    cx.stop_propagation();
                    self.import_image_for_lane(lane, press_time, window, cx);
                } else if kind == TrackKind::Style {
                    cx.stop_propagation();
                    self.add_style_at(lane, press_time, window, cx);
                } else if kind == TrackKind::Audio {
                    cx.stop_propagation();
                    self.open_audio_picker(lane, cx);
                } else if kind == TrackKind::VideoTrack {
                    cx.stop_propagation();
                    self.open_video_menu(event.position, lane as usize, press_time, false, cx);
                } else if kind == TrackKind::VideoLayout {
                    cx.stop_propagation();
                    if let Some(time) = timeline::preview_time_from_x(
                        f32::from(event.position.x),
                        viewport_width,
                        self.view.transform,
                    ) {
                        self.add_video_layout_at(time, window, cx);
                    }
                } else if kind == TrackKind::Caption {
                    cx.stop_propagation();
                    let length = (1.0_f64).max(secs_per_pixel * 80.);
                    if self.add_caption_at(press_time, length, true, window, cx) {
                        self.seek_to_time(press_time, cx);
                        self.view.preview_time = None;
                    }
                } else if matches!(
                    kind,
                    TrackKind::Text | TrackKind::Shape | TrackKind::Mask | TrackKind::Scene
                ) {
                    cx.stop_propagation();
                    let time = if kind == TrackKind::Scene {
                        let Some(time) = timeline::preview_time_from_x(
                            f32::from(event.position.x),
                            viewport_width,
                            self.view.transform,
                        ) else {
                            return;
                        };
                        time
                    } else {
                        press_time
                    };
                    self.add_segment_at_click(kind, lane, time, window, cx);
                }
                return;
            }
            Hit::Body { index } | Hit::Handle { index, .. } => index,
        };

        // Everything below is inside a segment, and the source stops the press
        // there (`e.stopPropagation()` at the top of every `SegmentRoot`'s
        // `onMouseDown`, and inside `createMouseDownDrag`).
        cx.stop_propagation();

        if self.split_mode {
            self.split_at_pointer(
                kind,
                index,
                x,
                secs_per_pixel,
                event.modifiers.alt,
                window,
                cx,
            );
            return;
        }

        if event.click_count == 2
            && self.double_click_segment(
                kind,
                lane,
                hit,
                position + x * secs_per_pixel,
                secs_per_pixel,
                window,
                cx,
            )
        {
            return;
        }

        let modifiers = (
            event.modifiers.shift,
            event.modifiers.platform || event.modifiers.control,
        );
        let segments = self.timeline.segments(kind);
        if index >= segments.len() {
            return;
        }
        let (start, end) = (segments[index].start, segments[index].end);

        // The clip's own recording-domain edges, which its handles move.
        let source_edges = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.segments.get(index))
            .map(|segment| (segment.start, segment.end));

        let audio_segment = if kind == TrackKind::Audio {
            self.project
                .timeline
                .as_ref()
                .and_then(|timeline| timeline.audio_segments.get(index))
        } else {
            None
        };
        let video_clip_at = if kind == TrackKind::VideoTrack {
            self.project
                .timeline
                .as_ref()
                .and_then(|timeline| timeline.video.clips.get(index))
        } else {
            None
        };
        let video_source_duration = video_clip_at.and_then(|clip| {
            self.clip_display_durations
                .get(clip.recording_clip as usize)
                .copied()
        });
        let kind_of_drag = match (kind, hit) {
            // The clip's handles: recording-domain, no promotion threshold, no
            // selection on release.
            (TrackKind::Clip, Hit::Handle { start: true, .. }) => {
                source_edges.map(|(start, _)| DragKind::ClipTrimStart { start })
            }
            (TrackKind::Clip, Hit::Handle { start: false, .. }) => {
                source_edges.map(|(_, end)| DragKind::ClipTrimEnd { end })
            }
            // The clip's *body* drag is a crossfade-duration drag, not a move
            // (`TL/ClipTrack.tsx:849-945`); transitions have no drawn
            // affordance here, so a body press only ever selects.
            (TrackKind::Clip, Hit::Body { .. }) => None,
            (_, Hit::Handle { start: true, .. }) => {
                let min = edits::min_segment_duration(kind, secs_per_pixel);
                let bounds = edits::trim_start_bounds(segments, lane, index, min, total);
                Some(DragKind::TrimStart {
                    start,
                    bounds: if let Some(clip) = video_clip_at {
                        edits::video_clip_trim_start_bounds(clip, bounds)
                    } else {
                        audio_segment.map_or(bounds, |segment| {
                            edits::audio_trim_start_bounds(segment, bounds)
                        })
                    },
                })
            }
            (_, Hit::Handle { start: false, .. }) => {
                let min = edits::min_segment_duration(kind, secs_per_pixel);
                let bounds = edits::trim_end_bounds(segments, lane, index, min, total);
                Some(DragKind::TrimEnd {
                    end,
                    bounds: if let Some(clip) = video_clip_at {
                        edits::video_clip_trim_end_bounds(clip, video_source_duration, bounds)
                    } else {
                        audio_segment.map_or(bounds, |segment| {
                            edits::audio_trim_end_bounds(segment, bounds)
                        })
                    },
                })
            }
            (_, Hit::Body { .. }) => Some(DragKind::Move {
                start,
                end,
                bounds: edits::move_bounds(segments, lane, index, total),
            }),
            (_, Hit::Empty) => None,
        };

        let kind_of_drag = match kind {
            TrackKind::Caption => kind_of_drag.map(|drag| {
                crate::transcription::tied_caption_window(
                    &self.project,
                    index,
                    &self.clip_display_durations,
                )
                .map_or(drag, |window| keep_drag_in_window(drag, window))
            }),
            _ => kind_of_drag,
        };
        let clip_handle = matches!(
            kind_of_drag,
            Some(DragKind::ClipTrimStart { .. } | DragKind::ClipTrimEnd { .. })
        );
        let Some(drag_kind) = kind_of_drag else {
            self.press_clip_body(
                index,
                (start, end),
                f32::from(event.position.x),
                modifiers,
                press_time,
                cx,
            );
            return;
        };

        // `projectHistory.pause()` for the whole drag: sixty intermediate
        // states become one undo entry.
        self.history.pause();
        self.arm_drag_snap(kind, Some(index));
        tracing::debug!(track = ?kind, lane, index, kind = ?drag_kind, "timeline drag armed");
        self.drag = Some(Drag {
            track: kind,
            index,
            kind: drag_kind,
            down_x: f32::from(event.position.x),
            // The clip's handles measure from the press; every other drag
            // measures from wherever the 2px promotion happened.
            origin_x: clip_handle.then_some(f32::from(event.position.x)),
            moved: false,
            threshold: if clip_handle { 0. } else { 2. },
            selects_on_click: !clip_handle,
            shift: modifiers.0,
            multi: modifiers.1,
            press_time,
            paused: true,
        });
        cx.notify();
    }

    fn lane_reorderable(kind: TrackKind) -> bool {
        matches!(
            kind,
            TrackKind::Style
                | TrackKind::Image
                | TrackKind::Text
                | TrackKind::Shape
                | TrackKind::Mask
                | TrackKind::Audio
        )
    }

    fn lane_reorder_rows(&self, source: TrackRow) -> Vec<TrackRow> {
        let overlay = source.kind.overlay_track(source.lane).is_some();
        self.timeline
            .rows
            .iter()
            .copied()
            .filter(|row| {
                if overlay {
                    row.kind.overlay_track(row.lane).is_some()
                } else {
                    row.kind == source.kind
                }
            })
            .collect()
    }

    fn can_reorder_lane(&self, source: TrackRow) -> bool {
        Self::lane_reorderable(source.kind) && self.lane_reorder_rows(source).len() > 1
    }

    fn lane_reorder_target_index(&self, source: TrackRow, pointer_y: f32) -> usize {
        let rows = self.lane_reorder_rows(source);
        if rows.is_empty() {
            return 0;
        }
        let bounds = self.timeline_scroll.bounds();
        let content_y =
            pointer_y - f32::from(bounds.origin.y) - f32::from(self.timeline_scroll.offset().y);
        let all_rows = &self.timeline.rows;
        let remaining = self
            .timeline
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| **row != source && rows.contains(row))
            .collect::<Vec<_>>();
        remaining
            .iter()
            .position(|(index, row)| {
                content_y < timeline::row_top(all_rows, *index) + row.kind.row_height() / 2.
            })
            .unwrap_or(remaining.len())
    }

    fn lane_reorder_position_valid(&self, source: TrackRow, x: f32, y: f32) -> bool {
        let bounds = self.timeline_scroll.bounds();
        if !(x >= f32::from(bounds.left())
            && x <= f32::from(bounds.right())
            && y >= f32::from(bounds.top())
            && y <= f32::from(bounds.bottom()))
        {
            return false;
        }
        let content_y = y - f32::from(bounds.top()) - f32::from(self.timeline_scroll.offset().y);
        let Some(row) = timeline::row_at(&self.timeline.rows, content_y.max(0.))
            .and_then(|index| self.timeline.rows.get(index))
        else {
            return true;
        };
        if source.kind.overlay_track(source.lane).is_some() {
            row.kind.overlay_track(row.lane).is_some()
        } else {
            row.kind == source.kind
        }
    }

    fn begin_lane_reorder(
        &mut self,
        source: TrackRow,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_reorder_lane(source) || self.lane_reorder.is_some() {
            return;
        }
        self.focus_root(window, cx);
        let target_index = self
            .lane_reorder_rows(source)
            .iter()
            .position(|row| *row == source)
            .unwrap_or(0);
        self.lane_reorder = Some(LaneReorder {
            source,
            target_index,
            down_x: f32::from(position.x),
            down_y: f32::from(position.y),
            pointer_x: f32::from(position.x),
            pointer_y: f32::from(position.y),
            dragging: false,
            paused: false,
            autoscroll_pending: false,
        });
        cx.notify();
    }

    fn update_lane_reorder(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.lane_reorder else {
            return;
        };
        let x = f32::from(position.x);
        let y = f32::from(position.y);
        let promote = !current.dragging
            && ((x - current.down_x).abs() >= 4. || (y - current.down_y).abs() >= 4.);
        if !current.dragging && !promote {
            return;
        }
        let valid_target = self.lane_reorder_position_valid(current.source, x, y);
        let target_index = valid_target
            .then(|| self.lane_reorder_target_index(current.source, y))
            .unwrap_or(current.target_index);
        if promote {
            self.history.pause();
        }
        if let Some(reorder) = self.lane_reorder.as_mut() {
            reorder.target_index = target_index;
            reorder.pointer_x = x;
            reorder.pointer_y = y;
            reorder.dragging = true;
            reorder.paused = true;
        }
        self.schedule_lane_reorder_autoscroll(window, cx);
        cx.notify();
    }

    fn lane_reorder_autoscroll_delta(&self) -> f32 {
        let Some(reorder) = self.lane_reorder.filter(|reorder| reorder.dragging) else {
            return 0.;
        };
        if !self.lane_reorder_position_valid(reorder.source, reorder.pointer_x, reorder.pointer_y) {
            return 0.;
        }
        let bounds = self.timeline_scroll.bounds();
        let top = f32::from(bounds.top());
        let bottom = f32::from(bounds.bottom());
        let edge = 32.;
        if reorder.pointer_y < top + edge {
            let strength = ((top + edge - reorder.pointer_y) / edge).clamp(0., 1.);
            14. * strength * strength
        } else if reorder.pointer_y > bottom - edge {
            let strength = ((reorder.pointer_y - (bottom - edge)) / edge).clamp(0., 1.);
            -14. * strength * strength
        } else {
            0.
        }
    }

    fn schedule_lane_reorder_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lane_reorder_autoscroll_delta() == 0.
            || self
                .lane_reorder
                .is_none_or(|reorder| reorder.autoscroll_pending)
        {
            return;
        }
        if let Some(reorder) = self.lane_reorder.as_mut() {
            reorder.autoscroll_pending = true;
        }
        cx.on_next_frame(window, |this, window, cx| {
            this.lane_reorder_autoscroll_frame(window, cx);
        });
        window.request_animation_frame();
    }

    fn lane_reorder_autoscroll_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reorder) = self.lane_reorder.as_mut() else {
            return;
        };
        reorder.autoscroll_pending = false;
        let delta = self.lane_reorder_autoscroll_delta();
        if delta == 0. {
            return;
        }
        let offset = self.timeline_scroll.offset();
        let current_y = f32::from(offset.y);
        let max_y = f32::from(self.timeline_scroll.max_offset().y).max(0.);
        let next_y = (current_y + delta).clamp(-max_y, 0.);
        if next_y == current_y {
            return;
        }
        self.timeline_scroll.set_offset(point(offset.x, px(next_y)));
        let Some(reorder) = self.lane_reorder else {
            return;
        };
        let target_index = self.lane_reorder_target_index(reorder.source, reorder.pointer_y);
        if let Some(reorder) = self.lane_reorder.as_mut() {
            reorder.target_index = target_index;
        }
        cx.notify();
        window.refresh();
        self.schedule_lane_reorder_autoscroll(window, cx);
    }

    fn finish_lane_reorder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reorder) = self.lane_reorder.take() else {
            return;
        };
        if !reorder.dragging {
            self.select_lane_header(reorder.source.kind, reorder.source.lane, cx);
            return;
        }
        if !self.lane_reorder_position_valid(reorder.source, reorder.pointer_x, reorder.pointer_y) {
            if reorder.paused {
                let config = self.project.clone();
                self.history.resume(&config);
            }
            cx.notify();
            return;
        }
        let rows = self.lane_reorder_rows(reorder.source);
        let changed = if let Some(from) = reorder.source.kind.overlay_track(reorder.source.lane) {
            let available = rows
                .iter()
                .filter_map(|row| row.kind.overlay_track(row.lane))
                .collect::<Vec<_>>();
            edits::reorder_overlay_track(&mut self.project, &available, from, reorder.target_index)
        } else {
            rows.get(reorder.target_index).is_some_and(|target| {
                self.project.timeline.as_mut().is_some_and(|timeline| {
                    edits::reorder_track_lane(
                        timeline,
                        reorder.source.kind,
                        reorder.source.lane,
                        target.lane,
                    )
                })
            })
        };
        if changed {
            self.project_changed(window, cx);
            self.note_edit("reorder-lane", Some(reorder.source.kind));
        }
        if reorder.paused {
            let config = self.project.clone();
            self.history.resume(&config);
        }
        cx.notify();
    }

    fn end_timeline_gesture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.is_some_and(|drag| drag.moved) {
            self.drag_mouse_up(window, cx);
        } else if let Some(drag) = self.drag.take() {
            self.drag_snap_targets = Vec::new();
            self.drag_snap_time = None;
            self.clip_draft = None;
            if drag.paused {
                let config = self.project.clone();
                self.history.resume(&config);
            }
        }
        self.cancel_lane_reorder(cx);
    }

    fn cancel_lane_reorder(&mut self, cx: &mut Context<Self>) {
        let Some(reorder) = self.lane_reorder.take() else {
            return;
        };
        if reorder.paused {
            let config = self.project.clone();
            self.history.resume(&config);
        }
        cx.notify();
    }

    /// `newSegmentDetails()` plus `createSegment` (`TL/ZoomTrack.tsx:104-295`).
    /// The ghost the track already draws is where the segment lands; the press
    /// arms a drag that stretches its end until the button comes up.
    fn begin_gap_create(
        &mut self,
        kind: TrackKind,
        secs_per_pixel: f64,
        down_x: f32,
        viewport_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ghost = timeline::preview_time_from_x(down_x, viewport_width, self.view.transform)
            .and_then(|preview| {
                // The 3D lane's ghost is a four-second shot, not a
                // minimum-width box, and it never refuses a click: a press
                // inside a shot lands in the next free gap.
                match kind {
                    TrackKind::ThreeD => timeline::new_camera3d_ghost(&self.timeline, preview),
                    _ => timeline::new_gap_segment(&self.timeline, kind, preview, secs_per_pixel),
                }
                .map(|ghost| (preview, ghost))
            });
        let Some((preview, (start, end))) = ghost else {
            if kind == TrackKind::ThreeD {
                self.show_notice(tr(scenes::CAMERA3D_NO_ROOM), window, cx);
            }
            return;
        };
        let max = self
            .timeline
            .segments(kind)
            .iter()
            .find(|segment| start <= segment.start)
            .map_or(self.total_duration(), |segment| segment.start);
        let min_duration = if kind == TrackKind::ThreeD {
            crate::editor_panels::CAMERA3D_MIN_SHOT_DURATION
        } else {
            timeline::new_segment_min_duration(secs_per_pixel)
        };

        self.history.pause();
        self.arm_drag_snap(kind, None);
        self.drag = Some(Drag {
            track: kind,
            index: 0,
            kind: DragKind::CreateZoom {
                base_start: start,
                base_end: end,
                max,
                min_duration,
                created: None,
            },
            down_x,
            origin_x: Some(down_x),
            moved: false,
            threshold: 0.,
            selects_on_click: false,
            shift: false,
            multi: false,
            press_time: preview,
            paused: true,
        });
        cx.notify();
    }

    /// Every edge a live drag can magnetise onto: the playhead, zero, the
    /// total duration, and every other segment's edges across every track.
    /// Gathered once when the drag arms; Shift bypasses them.
    fn arm_drag_snap(&mut self, kind: TrackKind, exclude: Option<usize>) {
        let mut targets = vec![0.0, self.playhead];
        // A clip trim moves every box after it, so downstream clip edges and
        // the total are not stable targets for one; the overlay tracks keep
        // absolute times and are.
        if kind != TrackKind::Clip {
            targets.push(self.total_duration());
        }
        for track in [
            TrackKind::Style,
            TrackKind::Image,
            TrackKind::Clip,
            TrackKind::Caption,
            TrackKind::Keyboard,
            TrackKind::Text,
            TrackKind::Shape,
            TrackKind::Mask,
            TrackKind::Audio,
            TrackKind::Zoom,
            TrackKind::ThreeD,
            TrackKind::Scene,
        ] {
            if kind == TrackKind::Clip && track == TrackKind::Clip {
                continue;
            }
            for (index, segment) in self.timeline.segments(track).iter().enumerate() {
                if track == kind && Some(index) == exclude {
                    continue;
                }
                targets.push(segment.start);
                targets.push(segment.end);
            }
        }
        self.drag_snap_targets = targets;
        self.drag_snap_time = None;
    }

    /// Snap `value` to the nearest armed target within [`DRAG_SNAP_PX`].
    fn snap_dragged_time(
        &self,
        value: f64,
        secs_per_pixel: f64,
        disabled: bool,
    ) -> (f64, Option<f64>) {
        if disabled {
            return (value, None);
        }
        let radius = DRAG_SNAP_PX * secs_per_pixel;
        let mut best: Option<f64> = None;
        for &target in &self.drag_snap_targets {
            let distance = (target - value).abs();
            if distance <= radius && best.is_none_or(|b| (b - value).abs() > distance) {
                best = Some(target);
            }
        }
        match best {
            Some(target) => (target, Some(target)),
            None => (value, None),
        }
    }

    /// A pointer move with a segment drag live. Runs off the root's handler, so
    /// a drag that leaves its own row keeps tracking -- which is what
    /// `createEventListenerMap(window, ...)` gives the source.
    pub(crate) fn drag_mouse_move(
        &mut self,
        x: f32,
        snap_disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        // The promotion: `Math.abs(event.clientX - downEvent.clientX) > 2`,
        // capturing `initialMouseX` the first time it holds.
        let starts_nothing = matches!(
            drag.kind,
            DragKind::TransitionDuration { initial, from_body: true, .. } if initial <= 0.
        ) && x > drag.down_x;
        if (x - drag.down_x).abs() > drag.threshold && !drag.moved && !starts_nothing {
            drag.moved = true;
            if drag.origin_x.is_none() {
                drag.origin_x = Some(x);
            }
        }
        // `origin_x` *is* the promotion marker on every drag with a threshold:
        // it is only filled in once the pointer has passed it.
        let Some(origin_x) = drag.origin_x else {
            return;
        };
        let drag = *drag;

        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let delta = (x - origin_x) as f64 * secs_per_pixel;

        match drag.kind {
            DragKind::Move { start, end, bounds } => {
                let raw = bounds.clamp(delta);
                let mut shift = raw;
                let mut engaged = None;
                if !snap_disabled {
                    let radius = DRAG_SNAP_PX * secs_per_pixel;
                    let mut best = f64::INFINITY;
                    for &target in &self.drag_snap_targets {
                        for edge in [start + raw, end + raw] {
                            let adjust = target - edge;
                            if adjust.abs() <= radius && adjust.abs() < best.abs() {
                                best = adjust;
                                engaged = Some(target);
                            }
                        }
                    }
                    if best.is_finite() {
                        let snapped = bounds.clamp(raw + best);
                        if (snapped - (raw + best)).abs() < 1e-9 {
                            shift = snapped;
                        } else {
                            engaged = None;
                        }
                    }
                }
                self.drag_snap_time = engaged;
                let (track, index) = (drag.track, drag.index);
                self.edit_live(
                    |timeline| {
                        edits::move_segment(timeline, track, index, start + shift, end + shift)
                    },
                    cx,
                );
            }
            DragKind::TrimStart { start, bounds } => {
                let (snapped, engaged) =
                    self.snap_dragged_time(start + delta, secs_per_pixel, snap_disabled);
                let next = bounds.clamp(snapped);
                self.drag_snap_time = engaged.filter(|target| (target - next).abs() < 1e-9);
                let (track, index) = (drag.track, drag.index);
                if self.edit_live(
                    |timeline| edits::set_segment_start(timeline, track, index, next),
                    cx,
                ) {
                    self.set_preview_time(next);
                }
            }
            DragKind::TrimEnd { end, bounds } => {
                let (snapped, engaged) =
                    self.snap_dragged_time(end + delta, secs_per_pixel, snap_disabled);
                let next = bounds.clamp(snapped);
                self.drag_snap_time = engaged.filter(|target| (target - next).abs() < 1e-9);
                let (track, index) = (drag.track, drag.index);
                if self.edit_live(
                    |timeline| edits::set_segment_end(timeline, track, index, next),
                    cx,
                ) {
                    self.set_preview_time(next);
                }
            }
            DragKind::TransitionDuration {
                index,
                initial,
                grow,
                kind,
                ..
            } => {
                if drag.moved {
                    self.drag_transition(index, (initial, grow * delta), kind, cx);
                }
            }
            DragKind::ClipTrimStart { start } => {
                self.clip_trim(
                    drag.index,
                    start,
                    delta,
                    true,
                    secs_per_pixel,
                    snap_disabled,
                    window,
                    cx,
                );
            }
            DragKind::ClipTrimEnd { end } => {
                self.clip_trim(
                    drag.index,
                    end,
                    delta,
                    false,
                    secs_per_pixel,
                    snap_disabled,
                    window,
                    cx,
                );
            }
            DragKind::CreateZoom {
                base_start,
                base_end,
                max,
                min_duration,
                created,
            } => {
                let delta_time = delta - (base_end - base_start);
                let new_end = base_end + delta_time;
                let (new_end, engaged) =
                    self.snap_dragged_time(new_end, secs_per_pixel, snap_disabled);
                let min_end = base_start + min_duration;
                let clamped = new_end.max(min_end).min(max.max(min_end));
                self.drag_snap_time = engaged.filter(|target| (target - clamped).abs() < 1e-9);
                match created {
                    None => {
                        let index =
                            self.create_gap_segment(drag.track, base_start, clamped, window, cx);
                        if let Some(drag) = self.drag.as_mut()
                            && let DragKind::CreateZoom { created, .. } = &mut drag.kind
                        {
                            *created = Some(index);
                        }
                    }
                    Some(index) => {
                        if delta_time < 0. {
                            return;
                        }
                        self.edit_live(
                            |timeline| edits::set_segment_end(timeline, drag.track, index, clamped),
                            cx,
                        );
                    }
                }
            }
        }
    }

    /// The clip handles' shared update (`TL/ClipTrack.tsx:1186-1213,
    /// 1319-1348`). `delta` is already in output seconds; the recording domain
    /// is `delta * timescale`.
    #[allow(clippy::too_many_arguments)]
    fn clip_trim(
        &mut self,
        index: usize,
        anchor: f64,
        delta: f64,
        start_edge: bool,
        secs_per_pixel: f64,
        snap_disabled: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_ref() else {
            return;
        };
        let Some(segment) = timeline.segments.get(index) else {
            return;
        };
        let timescale = segment.timescale;
        let segment_start = segment.start;
        let requested = anchor + delta * timescale;
        let displays = self.clip_display_durations.clone();
        let recording = self.recording_duration;

        let clamped = if start_edge {
            edits::clip_trim_start(
                timeline,
                index,
                requested,
                secs_per_pixel,
                &displays,
                recording,
            )
        } else {
            edits::clip_trim_end(
                timeline,
                index,
                requested,
                secs_per_pixel,
                &displays,
                recording,
            )
        };
        let Some(mut clamped) = clamped else { return };

        // The end handle is the one whose box edge moves on screen, so it is
        // the one that magnetises: project the edge into output time, snap it,
        // and map the snapped time back into the recording domain.
        self.drag_snap_time = None;
        if !start_edge && !snap_disabled && timescale > 0. {
            let box_start = self.timeline.clips.get(index).map_or(0., |clip| clip.start);
            let out_edge = box_start + (clamped - segment_start) / timescale;
            let (snapped_out, engaged) = self.snap_dragged_time(out_edge, secs_per_pixel, false);
            if let Some(target) = engaged
                && (snapped_out - out_edge).abs() > f64::EPSILON
                && let Some(timeline) = self.project.timeline.as_ref()
            {
                let requested = segment_start + (snapped_out - box_start) * timescale;
                if let Some(resnapped) = edits::clip_trim_end(
                    timeline,
                    index,
                    requested,
                    secs_per_pixel,
                    &displays,
                    recording,
                ) && (resnapped - requested).abs() < 1e-9
                {
                    clamped = resnapped;
                    self.drag_snap_time = Some(target);
                }
            } else if engaged.is_some() {
                self.drag_snap_time = engaged;
            }
        }

        // The ghost trim: the config stays untouched for the whole drag --
        // only this draft moves, exactly Blip's `draft_source_*`. Downstream
        // boxes hold still, the removed span is drawn as a gap, and the
        // commit happens once on release.
        let Some(segment) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.segments.get(index))
        else {
            return;
        };
        self.clip_draft = Some(if start_edge {
            ClipDraft {
                index,
                start_edge,
                start: clamped,
                end: segment.end,
            }
        } else {
            ClipDraft {
                index,
                start_edge,
                start: segment.start,
                end: clamped,
            }
        });
        // The frame under the dragged edge: output `box_start + (edge -
        // original_start) / timescale` maps through the *unchanged* config to
        // the draft's source frame, so the preview scrubs the material being
        // trimmed without a commit.
        let box_start = self.timeline.clips.get(index).map_or(0., |clip| clip.start);
        self.set_preview_time(box_start + (clamped - segment_start) / timescale);
        cx.notify();
    }

    /// Blip's `video_segment_drag_layout` in Ghost mode, expressed as deltas
    /// over the frozen model boxes: the dragged edge follows the draft,
    /// shrinking opens a gap in place, growing pushes the boxes after it.
    fn ghost_clip_boxes(&self) -> Option<GhostClipLayout> {
        let draft = self.clip_draft?;
        let timeline = self.project.timeline.as_ref()?;
        let segment = timeline.segments.get(draft.index)?;
        let timescale = segment.timescale.max(0.0001);
        let original_out = (segment.end - segment.start) / timescale;
        let draft_out = (draft.end - draft.start) / timescale;
        let growth = draft_out - original_out;

        let mut boxes = Vec::with_capacity(self.timeline.clips.len());
        let mut gap = None;
        for (index, clip) in self.timeline.clips.iter().enumerate() {
            let range = match index.cmp(&draft.index) {
                std::cmp::Ordering::Less => (clip.start, clip.end),
                std::cmp::Ordering::Greater => {
                    (clip.start + growth.max(0.), clip.end + growth.max(0.))
                }
                std::cmp::Ordering::Equal => {
                    if growth >= 0. {
                        (clip.start, clip.end + growth)
                    } else if draft.start_edge {
                        gap = Some((clip.start, clip.start - growth));
                        (clip.start - growth, clip.end)
                    } else {
                        gap = Some((clip.start + draft_out, clip.end));
                        (clip.start, clip.start + draft_out)
                    }
                }
            };
            boxes.push(range);
        }
        Some((boxes, gap))
    }

    /// The model the timeline should *draw* this frame: the real one, or a
    /// clone with the clip boxes replaced by the ghost layout (mid-drag) or
    /// the release animation's eased positions.
    fn display_timeline_model(&self) -> Option<timeline::TimelineModel> {
        if let Some(draft) = self.clip_draft {
            let (boxes, gap) = self.ghost_clip_boxes()?;
            let mut model = self.timeline.clone();
            for (clip, (start, end)) in model.clips.iter_mut().zip(&boxes) {
                clip.start = *start;
                clip.end = *end;
            }
            if let Some(clip) = model.clips.get_mut(draft.index)
                && let timeline::SegmentDetail::Clip {
                    source_start,
                    source_duration,
                    ..
                } = &mut clip.detail
            {
                *source_start = draft.start;
                *source_duration = draft.end - draft.start;
            }
            model.clip_ghost_gap = gap;
            return Some(model);
        }
        let anim = self.clip_anim.as_ref()?;
        if anim.from.len() != self.timeline.clips.len() {
            return None;
        }
        let progress = (anim.started.elapsed().as_secs_f64()
            / CLIP_RESIZE_ANIM_DURATION.as_secs_f64())
        .clamp(0., 1.);
        if progress >= 1. {
            return None;
        }
        let eased = 1. - (1. - progress).powi(5);
        let mut model = self.timeline.clone();
        for (clip, (from_start, from_end)) in model.clips.iter_mut().zip(&anim.from) {
            clip.start = from_start + (clip.start - from_start) * eased;
            clip.end = from_end + (clip.end - from_end) * eased;
        }
        Some(model)
    }

    /// Commit the ghost draft once, then glide every box from where the drag
    /// left it to where the packed layout puts it -- Blip's
    /// `animate_video_timeline_resize`, 180ms of quintic ease-out.
    fn commit_clip_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.clip_draft.take() else {
            return;
        };
        let Some((from, _)) = self.ghost_clip_boxes_for(draft) else {
            return;
        };
        let committed = self.edit(
            |timeline| {
                let Some(segment) = timeline.segments.get_mut(draft.index) else {
                    return false;
                };
                if segment.start == draft.start && segment.end == draft.end {
                    return false;
                }
                segment.start = draft.start;
                segment.end = draft.end;
                true
            },
            window,
            cx,
        );
        if !committed {
            return;
        }
        self.note_edit("trim", Some(TrackKind::Clip));
        if cx.reduce_motion()
            || from.len() != self.timeline.clips.len()
            || from
                .iter()
                .zip(&self.timeline.clips)
                .all(|((start, end), clip)| {
                    (start - clip.start).abs() < 1e-6 && (end - clip.end).abs() < 1e-6
                })
        {
            return;
        }
        self.clip_anim_generation += 1;
        let generation = self.clip_anim_generation;
        self.clip_anim = Some(ClipReleaseAnim {
            from,
            started: Instant::now(),
            generation,
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(CLIP_RESIZE_ANIM_TICK).await;
                let keep = this
                    .update(cx, |this, cx| {
                        let Some(anim) = this.clip_anim.as_ref() else {
                            return false;
                        };
                        if anim.generation != generation {
                            return false;
                        }
                        let done = anim.started.elapsed() >= CLIP_RESIZE_ANIM_DURATION;
                        if done {
                            this.clip_anim = None;
                        }
                        cx.notify();
                        !done
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// Say why an action did nothing. A second notice replaces the first, and
    /// the timer only clears the message it was started for.
    pub(crate) fn show_notice(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice_seq += 1;
        let id = self.notice_seq;
        self.notice = Some(EditorNotice {
            id,
            message: message.into(),
        });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(EDITOR_NOTICE_DURATION).await;
            this.update(cx, |this, cx| {
                if this.notice.as_ref().is_some_and(|notice| notice.id == id) {
                    this.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn ghost_clip_boxes_for(&mut self, draft: ClipDraft) -> Option<GhostClipLayout> {
        self.clip_draft = Some(draft);
        let result = self.ghost_clip_boxes();
        self.clip_draft = None;
        result
    }
}

type GhostClipLayout = (Vec<(f64, f64)>, Option<(f64, f64)>);

/// One transient line under the player. The editor has no toast host -- the
/// screenshot editor's bubbles are its own -- and exactly one message at a
/// time is all any editor action needs to say.
pub(crate) struct EditorNotice {
    id: u64,
    message: SharedString,
}

/// How long a notice stays up.
const EDITOR_NOTICE_DURATION: Duration = Duration::from_millis(2500);

fn fresh_caption_source_id(project: &ProjectConfiguration, prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};

    loop {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_millis())
            .unwrap_or_default();
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let id = format!("{prefix}-{millis}-{random:x}");
        if project
            .captions
            .as_ref()
            .is_none_or(|captions| captions.segments.iter().all(|segment| segment.id != id))
        {
            return id;
        }
    }
}

fn split_caption_segment(
    project: &mut ProjectConfiguration,
    index: usize,
    at: f64,
    recording_durations: &[f64],
) -> bool {
    let Some(timeline) = project.timeline.as_ref() else {
        return false;
    };
    let Some(track) = timeline.caption_segments.get(index) else {
        return false;
    };
    let source_id = frameever_project::source_caption_id(&track.id);
    let Some((source_index, source)) = project
        .captions
        .as_ref()
        .and_then(|captions| {
            captions
                .segments
                .iter()
                .enumerate()
                .find(|(_, segment)| segment.id == source_id)
        })
        .map(|(index, segment)| (index, segment.clone()))
    else {
        return false;
    };
    let split_output = track.start + at;
    let source_range = Some((f64::from(source.start), f64::from(source.end)));
    let Some((split_source, _)) = crate::transcription::map_edited_time_to_source(
        split_output,
        timeline,
        recording_durations,
        source_range,
        source.recording_clip,
    ) else {
        return false;
    };
    if split_source <= f64::from(source.start) || split_source >= f64::from(source.end) {
        return false;
    }
    let tail_prefix = if crate::transcription::is_manual_caption(&source) {
        crate::transcription::MANUAL_CAPTION_PREFIX.trim_end_matches('-')
    } else {
        "frameever-split"
    };
    let tail_id = fresh_caption_source_id(project, tail_prefix);
    let Some(timeline) = project.timeline.as_mut() else {
        return false;
    };
    if !edits::split_segment(timeline, TrackKind::Caption, index, at) {
        return false;
    }
    timeline.caption_segments[index + 1].id.clone_from(&tail_id);

    let split_source = split_source as f32;
    let mut head = source.clone();
    let mut tail = source;
    head.end = split_source;
    tail.id = tail_id;
    tail.start = split_source;
    if !head.words.is_empty() {
        let words = std::mem::take(&mut head.words);
        tail.words.clear();
        for word in words {
            if word.start < split_source {
                let mut value = word.clone();
                value.end = value.end.min(split_source);
                if value.end > value.start {
                    head.words.push(value);
                }
            }
            if word.end > split_source {
                let mut value = word;
                value.start = value.start.max(split_source);
                if value.end > value.start {
                    tail.words.push(value);
                }
            }
        }
        head.text = frameever_project::caption_text_from_words(&head.words);
        tail.text = frameever_project::caption_text_from_words(&tail.words);
    }
    let Some(captions) = project.captions.as_mut() else {
        return false;
    };
    captions
        .segments
        .splice(source_index..=source_index, [head, tail]);
    true
}

fn add_pasted_caption_sources(
    project: &mut ProjectConfiguration,
    indices: &[usize],
    recording_durations: &[f64],
) -> Vec<String> {
    let Some(timeline) = project.timeline.as_ref() else {
        return Vec::new();
    };
    let to_source_clip = |time: f64| {
        crate::transcription::map_edited_time_to_source(
            time,
            timeline,
            recording_durations,
            None,
            None,
        )
    };
    let to_source = |time: f64| to_source_clip(time).map(|(source, _)| source as f32);
    let sources: Vec<frameever_project::CaptionSegment> = indices
        .iter()
        .filter_map(|index| timeline.caption_segments.get(*index))
        .filter_map(|segment| {
            let (end, end_clip) = to_source_clip(segment.end)?;
            Some(frameever_project::CaptionSegment {
                id: segment.id.clone(),
                start: to_source(segment.start)?,
                end: end as f32,
                text: segment.text.clone(),
                words: segment
                    .words
                    .iter()
                    .filter_map(|word| {
                        Some(frameever_project::CaptionWord {
                            text: word.text.clone(),
                            start: to_source(f64::from(word.start))?,
                            end: to_source(f64::from(word.end))?,
                        })
                    })
                    .collect(),
                recording_clip: frameever_project::held_tail_clip(
                    end_clip,
                    f64::from(end as f32),
                    recording_durations,
                ),
            })
        })
        .collect();
    let ids = sources.iter().map(|source| source.id.clone()).collect();
    if let Some(captions) = project.captions.as_mut() {
        captions.segments.extend(sources);
        captions
            .segments
            .sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    ids
}

fn delete_caption_segments(project: &mut ProjectConfiguration, indices: &[usize]) -> bool {
    let Some(timeline) = project.timeline.as_ref() else {
        return false;
    };
    let source_ids = indices
        .iter()
        .filter_map(|index| timeline.caption_segments.get(*index))
        .map(|segment| frameever_project::source_caption_id(&segment.id).to_string())
        .collect::<Vec<_>>();
    let Some(timeline) = project.timeline.as_mut() else {
        return false;
    };
    if !edits::delete_segments(timeline, TrackKind::Caption, indices) {
        return false;
    }
    if let Some(captions) = project.captions.as_mut() {
        captions
            .segments
            .retain(|segment| !source_ids.contains(&segment.id));
    }
    true
}

impl EditorWindow {
    fn clamp_timeline_height(&self, value: f32, viewport_height: f32) -> f32 {
        EditorVerticalLayout::new(viewport_height, value).timeline_height
    }

    fn render_sidebar_grip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let active = self.sidebar_resize.is_some();
        div()
            .id("sidebar-resize-handle")
            .group("sidebar-grip")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-SIDEBAR_GRIP_WIDTH / 2.))
            .w(px(SIDEBAR_GRIP_WIDTH))
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .tab_index(0)
            .focus_visible(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let viewport_width = f32::from(window.viewport_size().width);
                    this.sidebar_resize = Some((
                        f32::from(event.position.x),
                        this.sidebar_width(viewport_width),
                    ));
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.sidebar_resize_key(event, window, cx);
            }))
            .child(
                div()
                    .w(px(4.))
                    .h(px(36.))
                    .rounded(px(2.))
                    .bg(if active {
                        Hsla::from(theme.editor.text_3)
                    } else {
                        gpui::transparent_black()
                    })
                    .group_hover("sidebar-grip", |this| {
                        this.bg(Hsla::from(theme.editor.text_3))
                    }),
            )
    }

    fn sidebar_width(&self, viewport_width: f32) -> f32 {
        clamp_sidebar_width(self.sidebar_width_preference, viewport_width)
    }

    fn set_sidebar_width(&mut self, width: f32, viewport_width: f32, cx: &mut Context<Self>) {
        let width = clamp_sidebar_width(width, viewport_width);
        if width != self.sidebar_width_preference {
            self.sidebar_width_preference = width;
            cx.notify();
        }
    }

    fn persist_sidebar_width(&self) {
        if !crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            SIDEBAR_WIDTH_SETTING,
            serde_json::json!(self.sidebar_width_preference),
        ) {
            tracing::warn!("failed to persist editor sidebar width");
        }
    }

    fn sidebar_resize_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport_width = f32::from(window.viewport_size().width);
        let current = self.sidebar_width(viewport_width);
        let Some(width) = keyboard_sidebar_width(
            current,
            event.keystroke.key.as_str(),
            event.keystroke.modifiers.shift,
        ) else {
            return;
        };
        cx.stop_propagation();
        self.set_sidebar_width(width, viewport_width, cx);
        self.persist_sidebar_width();
    }

    pub(crate) fn preferred_timeline_height(&self) -> f32 {
        if let Some(height) = self
            .shapes
            .drag
            .as_ref()
            .and_then(|drag| drag.timeline_height)
        {
            return height;
        }
        self.timeline_height_override.unwrap_or_else(|| {
            DEFAULT_TIMELINE_HEIGHT
                + self.initial_timeline_hug.map_or(0., |initial| {
                    timeline::hug_height(&self.timeline.rows) - initial
                })
        })
    }

    fn edit_live(
        &mut self,
        change: impl FnOnce(&mut TimelineConfiguration) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return false;
        };
        if !change(timeline) {
            return false;
        }
        self.history.record(&self.project);
        self.rebuild_timeline(cx);
        self.publish_project();
        cx.notify();
        true
    }

    pub(crate) fn open_audio_picker(&mut self, lane: u32, cx: &mut Context<Self>) {
        self.audio_picker_generation = self.audio_picker_generation.wrapping_add(1);
        self.audio_picker = Some(crate::editor_audio::AudioPicker::Add { lane });
        self.audio_picker_request = AudioImportRequest::new(
            crate::editor_audio::AudioPicker::Add { lane },
            self.audio_picker_generation,
            &self.project,
        );
        self.set_selection(None, cx);
        cx.notify();
    }

    pub(crate) fn open_audio_replace(&mut self, index: usize, cx: &mut Context<Self>) {
        self.audio_picker_generation = self.audio_picker_generation.wrapping_add(1);
        self.audio_picker = Some(crate::editor_audio::AudioPicker::Replace { index });
        self.audio_picker_request = AudioImportRequest::new(
            crate::editor_audio::AudioPicker::Replace { index },
            self.audio_picker_generation,
            &self.project,
        );
        cx.notify();
    }

    fn begin_audio_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AudioImportRequest> {
        self.audio_picker?;
        if self.audio_import_pending == Some(self.audio_picker_generation) {
            return None;
        }
        let request = self.audio_picker_request.as_ref()?;
        if !request.accepts(
            self.audio_picker,
            self.audio_picker_generation,
            &self.project,
        ) {
            self.close_stale_audio_picker(window, cx);
            return None;
        }
        let request = request.clone();
        self.audio_import_pending = Some(request.generation);
        cx.notify();
        Some(request)
    }

    fn close_stale_audio_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.audio_picker = None;
        self.audio_picker_request = None;
        self.show_notice(
            t!("This audio segment changed. Select it and choose a replacement again."),
            window,
            cx,
        );
    }

    pub(crate) fn add_library_track(
        &mut self,
        id: &'static str,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.begin_audio_import(window, cx) else {
            return;
        };
        let project_path = self.project_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let imported = cx
                .background_executor()
                .spawn(
                    async move { crate::editor_audio::copy_library_track(&project_path, id, name) },
                )
                .await;
            this.update_in(cx, |this, window, cx| {
                this.finish_audio_import(
                    request,
                    imported.map(|(path, name, duration)| {
                        Some(ImportedAudio {
                            path,
                            name,
                            duration,
                        })
                    }),
                    window,
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn import_audio_from_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.begin_audio_import(window, cx) else {
            return;
        };
        self.import_audio_from_file(request, window, cx);
    }

    fn finish_audio_import(
        &mut self,
        request: AudioImportRequest,
        imported: Result<Option<ImportedAudio>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.audio_import_pending != Some(request.generation) {
            return;
        }
        self.audio_import_pending = None;
        if !request.accepts(
            self.audio_picker,
            self.audio_picker_generation,
            &self.project,
        ) {
            if self.audio_picker == Some(request.picker)
                && self.audio_picker_generation == request.generation
            {
                self.close_stale_audio_picker(window, cx);
            } else {
                cx.notify();
            }
            return;
        }
        let imported = match imported {
            Ok(Some(imported)) => imported,
            Ok(None) => {
                cx.notify();
                return;
            }
            Err(error) => {
                tracing::error!("importing audio failed: {error}");
                cx.notify();
                return;
            }
        };
        match request.picker {
            crate::editor_audio::AudioPicker::Add { lane } => {
                self.commit_audio_import(lane, imported, window, cx);
            }
            crate::editor_audio::AudioPicker::Replace { index } => {
                self.replace_audio_segment(
                    index,
                    imported.path,
                    imported.name,
                    imported.duration,
                    window,
                    cx,
                );
            }
        }
        self.audio_picker = None;
        cx.notify();
    }

    fn import_audio_from_file(
        &mut self,
        request: AudioImportRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project_path = self.project_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let imported = match crate::platform::open_audio_panel() {
                Some(source)
                    if this
                        .update_in(cx, |this, _, _| {
                            this.audio_import_pending == Some(request.generation)
                                && request.accepts(
                                    this.audio_picker,
                                    this.audio_picker_generation,
                                    &this.project,
                                )
                        })
                        .unwrap_or(false) =>
                {
                    cx.background_executor()
                        .spawn(async move { import_audio_file(&project_path, &source) })
                        .await
                        .map(Some)
                }
                Some(_) | None => Ok(None),
            };
            this.update_in(cx, |this, window, cx| {
                this.finish_audio_import(request, imported, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn replace_audio_segment(
        &mut self,
        index: usize,
        path: String,
        name: String,
        duration: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.edit(
            |timeline| replace_audio_asset(timeline, index, path, name, duration),
            window,
            cx,
        );
        if changed {
            self.note_edit("replace-audio", Some(TrackKind::Audio));
        }
    }

    /// `handleGenerateZoomSegments` (`TL/ZoomTrack.tsx:84-93`): read the
    /// recorded clicks off the bundle, run the auto-zoom pass, and land the
    /// result as the zoom track.
    pub(crate) fn apply_pending_auto_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.project.auto_zoom_pending {
            return;
        }
        let path = self.project_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let clicks = cx
                .background_executor()
                .spawn(async move { load_recording_clicks(&path) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.land_pending_auto_zoom(&clicks, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn land_pending_auto_zoom(
        &mut self,
        clicks: &[Vec<frameever_project::CursorClickEvent>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project.auto_zoom_pending || !self.project_ready() {
            return;
        }
        let untouched = self.history.is_untouched();
        let settings = crate::store::GeneralSettings::load();
        let amount = f64::from(settings.zoom_amount_for(self.project.auto_zoom_version));
        let generated = edits::settle_pending_auto_zoom(
            &mut self.project,
            clicks,
            !untouched,
            settings.auto_zoom_on_clicks,
            amount,
        );
        if generated {
            self.history = ProjectHistory::new(self.project.clone());
            self.tracks = TrackLanes::from_project(&self.project, self.has_camera);
            self.rebuild_timeline(cx);
            self.note_edit("auto-zoom-on-open", Some(TrackKind::Zoom));
        } else {
            self.history
                .amend_all(|entry| entry.auto_zoom_pending = false);
        }
        self.publish_project();
        self.schedule_save(window, cx);
        cx.notify();
        window.refresh();
    }

    pub(crate) fn generate_auto_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.generating_auto_zoom {
            return;
        }
        self.generating_auto_zoom = true;
        self.auto_zoom_message = None;
        cx.notify();
        let path = self.project_path.clone();
        let version = self.project.auto_zoom_version;
        let amount = new_zoom_amount(version);
        cx.spawn_in(window, async move |this, cx| {
            let clicks = cx
                .background_executor()
                .spawn(async move { load_recording_clicks(&path) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.generating_auto_zoom = false;
                this.hovering_generate_zoom = false;
                edits::ensure_timeline(&mut this.project, &this.clip_display_durations);
                let segments = this
                    .project
                    .timeline
                    .as_ref()
                    .map_or_else(Vec::new, |timeline| {
                        edits::generate_zoom_segments_for_timeline(
                            &clicks, timeline, amount, version,
                        )
                    });
                if segments.is_empty() {
                    tracing::info!("auto zoom produced no segments");
                    this.auto_zoom_message = Some(NO_AUTO_ZOOM_CLICKS_MESSAGE);
                    cx.notify();
                    return;
                }
                let applied = this.edit(
                    |timeline| {
                        timeline.zoom_segments = segments;
                        true
                    },
                    window,
                    cx,
                );
                if applied {
                    this.note_edit("generate-zoom", Some(TrackKind::Zoom));
                }
            })
            .ok();
        })
        .detach();
    }

    fn create_gap_segment(
        &mut self,
        kind: TrackKind,
        start: f64,
        end: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        edits::ensure_timeline(&mut self.project, &self.clip_display_durations);
        let auto_zoom_version = self.project.auto_zoom_version;
        let mut index = 0;
        self.edit(
            |timeline| {
                index = match kind {
                    // A shot arrives as a complete look, blur included, the
                    // same one the ghost's label promised.
                    TrackKind::ThreeD => edits::insert_camera3d_segment(
                        timeline,
                        crate::editor_panels::new_camera3d_shot(start, end),
                    ),
                    _ => edits::insert_zoom_segment(
                        timeline,
                        start,
                        end,
                        new_zoom_amount(auto_zoom_version),
                    ),
                };
                true
            },
            window,
            cx,
        );
        if kind == TrackKind::ThreeD {
            self.sidebar.editing_end_pose = false;
            self.seek_camera3d_pose(index, false, cx);
        }
        self.set_selection(Some(Selection::single(kind, index)), cx);
        index
    }

    fn add_segment_at_click(
        &mut self,
        kind: TrackKind,
        lane: u32,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            return;
        }
        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let total = self.total_duration();
        let length = (1.0_f64).max(secs_per_pixel * 80.).min(total);
        if length <= 0.0 {
            return;
        }
        let Some(timeline) = self.project.timeline.as_ref() else {
            return;
        };
        let placement = match kind {
            TrackKind::Text => {
                let lane_segments: Vec<_> = timeline
                    .text_segments
                    .iter()
                    .filter(|segment| segment.track == lane)
                    .cloned()
                    .collect();
                edits::find_placement(&lane_segments, time, length, total)
            }
            TrackKind::Mask => {
                let lane_segments: Vec<_> = timeline
                    .mask_segments
                    .iter()
                    .filter(|segment| segment.track == lane)
                    .cloned()
                    .collect();
                edits::find_placement(&lane_segments, time, length, total)
            }
            TrackKind::Shape => {
                let lane_segments: Vec<_> = timeline
                    .shape_segments
                    .iter()
                    .filter(|segment| segment.track == lane)
                    .cloned()
                    .collect();
                edits::find_placement(&lane_segments, time, length, total)
            }
            TrackKind::Scene => timeline::new_scene_segment(&self.timeline, time),
            _ => None,
        };
        let Some((start, end)) = placement else {
            return;
        };
        match kind {
            TrackKind::Text => self.tracks.text = self.tracks.text.max(lane + 1),
            TrackKind::Mask => self.tracks.mask = self.tracks.mask.max(lane + 1),
            TrackKind::Shape => self.tracks.shape = self.tracks.shape.max(lane + 1),
            TrackKind::Scene => self.tracks.scene = true,
            _ => {}
        }
        let mut index = 0;
        let text = self.preset_text_segment(start, end, lane);
        let mask = self.preset_mask_segment(start, end, lane);
        let shape = self.new_shape_segment(start, end, lane);
        let reveal = (kind == TrackKind::Shape)
            .then_some((shape.animation_in_duration, shape.animation_out_duration));
        let inserted = self.edit(
            |timeline| {
                index = match kind {
                    TrackKind::Text => edits::insert_text_segment(timeline, text),
                    TrackKind::Mask => edits::insert_mask_segment(timeline, mask),
                    TrackKind::Shape => edits::insert_shape_segment(timeline, shape),
                    TrackKind::Scene => edits::insert_scene_segment(
                        timeline,
                        edits::default_scene_segment(start, end),
                    ),
                    _ => return false,
                };
                true
            },
            window,
            cx,
        );
        if !inserted {
            return;
        }
        self.set_selection(Some(Selection::single(kind, index)), cx);
        let target = match reveal {
            Some((animation_in, animation_out)) => {
                crate::editor_shapes::reveal_time(time, start, end, animation_in, animation_out)
            }
            None => time.clamp(start, end),
        };
        self.seek_to_time(target, cx);
        self.view.preview_time = None;
        self.audio_picker = None;
        self.note_edit("add-track", Some(kind));
    }

    pub(crate) fn add_caption_at(
        &mut self,
        time: f64,
        length: f64,
        centered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let durations = self.clip_display_durations.clone();
        if !edits::ensure_timeline(&mut self.project, &durations) {
            return false;
        }
        let total = self.total_duration();
        let length = length.min(total);
        let desired = if centered { time } else { time + length / 2.0 };
        let placement = self.project.timeline.as_ref().and_then(|timeline| {
            edits::find_placement(&timeline.caption_segments, desired, length, total)
        });
        let id = fresh_caption_source_id(
            &self.project,
            crate::transcription::MANUAL_CAPTION_PREFIX.trim_end_matches('-'),
        );
        let showed_track = self.tracks.caption;
        self.tracks.caption = true;
        let mut added = false;
        if let Some((start, end)) = placement {
            self.edit_timeline_project(
                |project| {
                    added = edits::add_caption_segment(
                        project,
                        start..end,
                        id.clone(),
                        &t!("New caption"),
                        &durations,
                    )
                    .is_some();
                    added
                },
                window,
                cx,
            );
        }
        if !added {
            self.tracks.caption = showed_track;
            self.show_notice(t!("No room for another caption here"), window, cx);
            return false;
        }
        let index = self.project.timeline.as_ref().and_then(|timeline| {
            timeline
                .caption_segments
                .iter()
                .position(|segment| frameever_project::source_caption_id(&segment.id) == id)
        });
        if let Some(index) = index {
            self.set_selection(Some(Selection::single(TrackKind::Caption, index)), cx);
        }
        self.note_edit("add-caption", Some(TrackKind::Caption));
        true
    }

    pub(crate) fn add_typed_keys(
        &mut self,
        input: &str,
        at: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = frameever_project::manual_key_text(input);
        if text.trim().is_empty() {
            return false;
        }
        let split = crate::editor_tabs::keyboard_settings(&self.project).typing_split;
        let runs = frameever_project::manual_key_runs(&text, &split);
        let Some(requested) = runs.last().map(|run| run.offset + run.length) else {
            return false;
        };
        let durations = self.clip_display_durations.clone();
        if !edits::ensure_timeline(&mut self.project, &durations) {
            return false;
        }
        let total = self.total_duration();
        let length = requested.min(total);
        let placement = self.project.timeline.as_ref().and_then(|timeline| {
            edits::find_placement(
                &timeline.keyboard_segments,
                at + length / 2.0,
                length,
                total,
            )
        });
        let Some((start, end)) = placement else {
            self.show_notice(t!("No room for keys here"), window, cx);
            return false;
        };
        let showed_track = self.tracks.keyboard;
        self.tracks.keyboard = true;
        let mut first = None;
        let added = self.edit_timeline_project(
            |project| {
                first = edits::add_manual_key_runs(project, start, end, &runs);
                first.is_some()
            },
            window,
            cx,
        );
        let Some(first) = first.filter(|_| added) else {
            self.tracks.keyboard = showed_track;
            return false;
        };
        let index = self.project.timeline.as_ref().and_then(|timeline| {
            timeline
                .keyboard_segments
                .iter()
                .position(|segment| segment.id == first)
        });
        if let Some(index) = index {
            self.set_selection(Some(Selection::single(TrackKind::Keyboard, index)), cx);
        }
        self.seek_to_time((end + 0.15).min(self.total_duration()), cx);
        self.note_edit("add-keyboard", Some(TrackKind::Keyboard));
        true
    }

    /// `finish(e)`: resume the history, and -- if the drag never promoted --
    /// select instead, which also moves the playhead
    /// (`props.handleUpdatePlayhead(e)`).
    pub(crate) fn drag_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drag_snap_targets = Vec::new();
        self.drag_snap_time = None;
        let Some(drag) = self.drag.take() else {
            self.clip_draft = None;
            return;
        };
        if matches!(drag.kind, DragKind::TransitionDuration { .. }) {
            self.finish_transition_drag(drag.moved);
        }

        // The ghost trim's single commit, before the history resume below so
        // the resumed snapshot records the committed config.
        if matches!(
            drag.kind,
            DragKind::ClipTrimStart { .. } | DragKind::ClipTrimEnd { .. }
        ) {
            self.commit_clip_draft(window, cx);
        }

        if let DragKind::CreateZoom {
            base_start,
            base_end,
            created,
            ..
        } = drag.kind
        {
            // "If no movement, create a default 1-second segment"
            // (`TL/ZoomTrack.tsx:284-287`) -- `initialEndTime` is the ghost's
            // own end, which is where the drawn `+` box already was.
            if created.is_none() {
                self.create_gap_segment(drag.track, base_start, base_end, window, cx);
            }
        } else if !drag.moved && drag.selects_on_click {
            let selection = edits::click_selection(
                self.selection.as_ref(),
                drag.track,
                drag.index,
                drag.shift,
                drag.multi,
            );
            self.set_selection(selection, cx);
            self.seek_to_time(drag.press_time, cx);
        }

        if drag.moved && drag.track == TrackKind::Caption {
            crate::transcription::write_caption_edit_to_source(
                &mut self.project,
                drag.index,
                &self.clip_display_durations,
            );
            self.synchronize_caption_track(false);
            self.rebuild_timeline(cx);
            self.publish_project();
        }

        if drag.paused {
            let config = self.project.clone();
            self.history.resume(&config);
        }
        if drag.moved {
            self.schedule_save(window, cx);
        }

        if matches!(
            drag.kind,
            DragKind::ClipTrimStart { .. }
                | DragKind::ClipTrimEnd { .. }
                | DragKind::TransitionDuration { .. }
        ) {
            self.on_handle_released(cx);
        }

        self.note_edit(
            match (drag.moved, drag.kind) {
                (_, DragKind::CreateZoom { .. }) => "create",
                (true, DragKind::TransitionDuration { .. }) => "clip-transition",
                (true, DragKind::Move { .. }) => "move",
                (true, _) => "trim",
                (false, _) => "select",
            },
            Some(drag.track),
        );
        cx.notify();
    }

    /// `onHandleReleased` (`TL/ClipTrack.tsx:549-559`): a trim that shortened
    /// the project below the viewport pulls the viewport back over it.
    /// `normalizeClipTransitions` is the other half and is a no-op here --
    /// `effective_transition` already clamps a transition against the clips it
    /// joins on every read.
    fn on_handle_released(&mut self, cx: &mut Context<Self>) {
        let total = self.total_duration();
        let transform = self.view.transform;
        if transform.position + transform.zoom > total + 4. {
            let origin = self.view.preview_time.unwrap_or(self.playhead);
            self.view.transform.update_zoom(total, origin, total);
            self.note_transform("trim", Some(origin));
            cx.notify();
        }
    }

    /// The pointer over a track row: which segment it is on (the `group-hover`
    /// that reveals the trim handles) and, in split mode, where the cut would
    /// land (`splitPreview`, `TL/ClipTrack.tsx:827-838`).
    fn track_hover(
        &mut self,
        kind: TrackKind,
        lane: u32,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag.is_some() {
            return;
        }
        let window_x = f32::from(event.position.x);
        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let x = self.content_x(window_x);
        let position = self.view.transform.position;
        let hit = edits::hit_test(
            self.timeline.segments(kind),
            lane,
            x,
            position,
            secs_per_pixel,
        );

        let hovered = match hit {
            Hit::Body { index } | Hit::Handle { index, .. } => Some((kind, lane, index)),
            Hit::Empty => None,
        };
        let mut changed = false;
        if self.hovered_segment != hovered {
            self.hovered_segment = hovered;
            changed = true;
        }
        let scene_preview_time = (kind == TrackKind::Scene && matches!(hit, Hit::Empty))
            .then(|| timeline::preview_time_from_x(window_x, viewport_width, self.view.transform))
            .flatten();
        if self.scene_preview_time != scene_preview_time {
            self.scene_preview_time = scene_preview_time;
            changed = true;
        }

        let preview = match (self.split_mode, kind, hit) {
            (true, TrackKind::Clip, Hit::Body { index } | Hit::Handle { index, .. }) => {
                self.split_preview_at(index, x, secs_per_pixel, event.modifiers.alt)
            }
            (true, _, Hit::Body { index } | Hit::Handle { index, .. }) => {
                self.timeline.segments(kind).get(index).and_then(|segment| {
                    non_clip_split_preview(kind, segment, position, x, secs_per_pixel)
                })
            }
            _ => None,
        };
        if self.split_preview != preview {
            self.split_preview = preview;
            changed = true;
        }
        if changed {
            self.invalidate_playhead_chrome(cx);
        }
    }

    /// `splitTimeAt(e)` (`TL/ClipTrack.tsx:666-682`): the pointer's output
    /// time, snapped to the nearest boundary unless Alt is held.
    fn split_preview_at(
        &self,
        index: usize,
        x: f64,
        secs_per_pixel: f64,
        alt: bool,
    ) -> Option<(f64, bool)> {
        let clip = self.timeline.clips.get(index)?;
        let timeline = self.project.timeline.as_ref()?;
        let raw = self.view.transform.position + x * secs_per_pixel;
        Some(edits::split_time_at(
            raw,
            clip.start,
            clip.end,
            SPLIT_SNAP_PX * secs_per_pixel,
            timeline,
            self.playhead,
            alt,
        ))
    }

    /// A press in split mode. On a clip it is `splitClipSegment(time, i)` with
    /// the snapped output time; on every other track it is that track's own
    /// `split*Segment(i, localTime)` with a plain fraction of the box
    /// (`TL/ZoomTrack.tsx:531-543`, `TL/MaskTrack.tsx:391-399`).
    #[allow(clippy::too_many_arguments)]
    fn split_at_pointer(
        &mut self,
        kind: TrackKind,
        index: usize,
        x: f64,
        secs_per_pixel: f64,
        alt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == TrackKind::Clip {
            let Some((time, _)) = self.split_preview_at(index, x, secs_per_pixel, alt) else {
                return;
            };
            if self.edit(
                |timeline| edits::split_clip_segment(timeline, time, Some(index)),
                window,
                cx,
            ) {
                self.set_selection(None, cx);
                self.note_edit("split", Some(TrackKind::Clip));
            }
            return;
        }
        if kind == TrackKind::ThreeD {
            let Some(segment) = self.timeline.segments(kind).get(index) else {
                return;
            };
            let left = (segment.start - self.view.transform.position) / secs_per_pixel;
            let width = (segment.end - segment.start) / secs_per_pixel;
            if width <= 0. {
                return;
            }
            let local = ((x - left) / width) * (segment.end - segment.start);
            if self.edit(
                |timeline| split_camera3d_segment(timeline, index, local),
                window,
                cx,
            ) {
                self.set_selection(None, cx);
                self.note_edit("split", Some(kind));
            }
            return;
        }
        let Some(segment) = self.timeline.segments(kind).get(index) else {
            return;
        };
        let left = (segment.start - self.view.transform.position) / secs_per_pixel;
        let width = (segment.end - segment.start) / secs_per_pixel;
        if width <= 0. {
            return;
        }
        let local = ((x - left) / width) * (segment.end - segment.start);
        let split = if kind == TrackKind::Caption {
            let recording_durations = self.clip_display_durations.clone();
            self.edit_caption_project(
                |project| split_caption_segment(project, index, local, &recording_durations),
                window,
                cx,
            )
        } else {
            self.edit(
                |timeline| edits::split_segment(timeline, kind, index, local),
                window,
                cx,
            )
        };
        if split {
            self.set_selection(None, cx);
            self.note_edit("split", Some(kind));
        }
    }

    // -- Editing: the keyboard -----------------------------------------------

    /// The `Backspace` / `Delete` binding (`TL/index.tsx:963-1006`).
    ///
    /// Every track deletes its selected indices; the clip track alone walks
    /// them in reverse and refuses to empty itself, and the scene track's
    /// action takes one index at a time for the same reason.
    pub(crate) fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.transition_popover.is_some() {
            self.remove_open_transition(window, cx);
            return;
        }
        let Some(selection) = self.selection.clone() else {
            return;
        };
        let deleted = if selection.track == TrackKind::Caption {
            self.edit_caption_project(
                |project| delete_caption_segments(project, &selection.indices),
                window,
                cx,
            )
        } else {
            self.edit(
                |timeline| edits::delete_segments(timeline, selection.track, &selection.indices),
                window,
                cx,
            )
        };
        if deleted {
            self.set_selection(None, cx);
            self.note_edit("delete", Some(selection.track));
        }
    }

    /// `handleDeleteTrackLane` (`TL/index.tsx:497-555`): the red gutter button
    /// on a text/mask/audio row -- drop the lane's segments, renumber the
    /// lanes above it, and lower the lane count.
    fn delete_track_lane(
        &mut self,
        kind: TrackKind,
        lane: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.track == kind)
        {
            self.set_selection(None, cx);
        }
        let available = self
            .timeline
            .rows
            .iter()
            .filter_map(|row| row.kind.overlay_track(row.lane))
            .collect::<Vec<_>>();
        self.edit_timeline_project(
            |project| edits::delete_track_lane_and_order(project, &available, kind, lane),
            window,
            cx,
        );
        let count = match kind {
            TrackKind::Style => &mut self.tracks.style,
            TrackKind::Image => &mut self.tracks.image,
            TrackKind::Text => &mut self.tracks.text,
            TrackKind::Mask => &mut self.tracks.mask,
            TrackKind::Shape => &mut self.tracks.shape,
            TrackKind::Audio => &mut self.tracks.audio,
            _ => return,
        };
        let current = *count;
        let used = match (kind, self.project.timeline.as_ref()) {
            (TrackKind::Style, Some(timeline)) => edits::used_lane_count(&timeline.style_segments),
            (TrackKind::Image, Some(timeline)) => edits::used_lane_count(&timeline.image_segments),
            (TrackKind::Text, Some(timeline)) => edits::used_lane_count(&timeline.text_segments),
            (TrackKind::Mask, Some(timeline)) => edits::used_lane_count(&timeline.mask_segments),
            (TrackKind::Shape, Some(timeline)) => edits::used_lane_count(&timeline.shape_segments),
            (TrackKind::Audio, Some(timeline)) => edits::used_lane_count(&timeline.audio_segments),
            _ => 0,
        };
        let next = used.max(current.saturating_sub(1));
        match kind {
            TrackKind::Style => self.tracks.style = next,
            TrackKind::Image => self.tracks.image = next,
            TrackKind::Text => self.tracks.text = next,
            TrackKind::Mask => self.tracks.mask = next,
            TrackKind::Shape => self.tracks.shape = next,
            TrackKind::Audio => self.tracks.audio = next,
            _ => {}
        }
        self.hovered_gutter = None;
        self.rebuild_timeline(cx);
        self.note_edit("delete-track", Some(kind));
        cx.notify();
    }

    /// `handleDeleteSingleTrack` (`TL/index.tsx:557-620`): caption and
    /// keyboard clear their segments and switch themselves off.
    fn delete_single_track(
        &mut self,
        kind: TrackKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.track == kind)
        {
            self.set_selection(None, cx);
        }
        match kind {
            TrackKind::Caption => {
                if let Some(captions) = self.project.captions.as_mut() {
                    captions.segments.clear();
                    captions.settings.enabled = false;
                }
                if let Some(timeline) = self.project.timeline.as_mut() {
                    timeline.caption_segments.clear();
                }
                self.tracks.caption = false;
            }
            TrackKind::Keyboard => {
                if let Some(keyboard) = self.project.keyboard.as_mut() {
                    keyboard.settings.enabled = false;
                }
                if let Some(timeline) = self.project.timeline.as_mut() {
                    timeline.keyboard_segments.clear();
                }
                self.tracks.keyboard = false;
            }
            _ => return,
        }
        self.hovered_gutter = None;
        self.project_changed(window, cx);
        self.note_edit("delete-track", Some(kind));
    }

    /// `handleClearTrackSegments` (`TL/index.tsx:624-644`): zoom, scene and 3D
    /// keep their row; the button clears every segment on it.
    fn clear_track_segments(
        &mut self,
        kind: TrackKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.track == kind)
        {
            self.set_selection(None, cx);
        }
        let cleared = self.edit(
            |timeline| match kind {
                TrackKind::Zoom => {
                    let had = !timeline.zoom_segments.is_empty();
                    timeline.zoom_segments.clear();
                    had
                }
                TrackKind::ThreeD => {
                    let had = !timeline.camera3d_segments.is_empty();
                    timeline.camera3d_segments.clear();
                    had
                }
                TrackKind::Scene => {
                    let had = !timeline.scene_segments.is_empty();
                    timeline.scene_segments.clear();
                    had
                }
                _ => false,
            },
            window,
            cx,
        );
        if cleared {
            self.hovered_gutter = None;
            self.note_edit("clear-track", Some(kind));
        }
    }

    /// The `C` binding (`TL/index.tsx:1007-1013`): cut the clip under
    /// `previewTime ?? playbackTime`. Works while playing, which is why it
    /// falls back to the playhead.
    fn split_at_playhead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let time = self.view.preview_time.unwrap_or(self.playhead);
        if let Some(selection) = self.selection.clone()
            && matches!(selection.track, TrackKind::Style | TrackKind::Image)
            && selection.indices.len() == 1
        {
            let index = selection.indices[0];
            let Some(segment) = self.timeline.segments(selection.track).get(index) else {
                return;
            };
            let local = time - segment.start;
            if self.edit(
                |timeline| edits::split_segment(timeline, selection.track, index, local),
                window,
                cx,
            ) {
                self.note_edit("split", Some(selection.track));
            }
            return;
        }
        // A selected 3D shot under the playhead cuts itself rather than the
        // footage: the shot is what the user is holding.
        if let Some(selection) = self.selection.clone()
            && selection.track == TrackKind::ThreeD
            && selection.indices.len() == 1
            && let Some(segment) = self
                .timeline
                .segments(TrackKind::ThreeD)
                .get(selection.indices[0])
            && time > segment.start
            && time < segment.end
        {
            let index = selection.indices[0];
            let local = time - segment.start;
            if self.edit(
                |timeline| split_camera3d_segment(timeline, index, local),
                window,
                cx,
            ) {
                self.set_selection(None, cx);
                self.note_edit("split", Some(TrackKind::ThreeD));
            }
            return;
        }
        if self.edit(
            |timeline| edits::split_clip_segment(timeline, time, None),
            window,
            cx,
        ) {
            self.set_selection(None, cx);
            self.note_edit("split", Some(TrackKind::Clip));
        }
    }

    fn copy_selection(&mut self) -> bool {
        let (Some(timeline), Some(selection)) =
            (self.project.timeline.as_ref(), self.selection.as_ref())
        else {
            return false;
        };
        let Some(clipboard) = edits::copy_segments(timeline, selection) else {
            return false;
        };
        self.segment_clipboard = Some(clipboard);
        self.note_edit("copy", Some(selection.track));
        true
    }

    fn paste_segments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = self.segment_clipboard.clone() else {
            return;
        };
        let at = self.playhead.max(0.0);
        self.place_segments(
            "paste",
            |timeline, total| edits::paste_segments(timeline, &clipboard, at, total),
            window,
            cx,
        );
    }

    fn duplicate_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.clone() else {
            return;
        };
        self.place_segments(
            "duplicate",
            |timeline, total| edits::duplicate_segments(timeline, &selection, total),
            window,
            cx,
        );
    }

    fn place_segments(
        &mut self,
        reason: &'static str,
        place: impl FnOnce(&mut TimelineConfiguration, f64) -> Option<Selection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = self.total_duration();
        let durations = self.clip_display_durations.clone();
        let mut placed = None;
        let mut caption_ids = Vec::new();
        self.edit_timeline_project(
            |project| {
                let Some(timeline) = project.timeline.as_mut() else {
                    return false;
                };
                placed = place(timeline, total);
                if let Some(selection) = placed.as_ref()
                    && selection.track == TrackKind::Caption
                {
                    caption_ids =
                        add_pasted_caption_sources(project, &selection.indices, &durations);
                }
                placed.is_some()
            },
            window,
            cx,
        );
        let Some(mut selection) = placed else {
            return;
        };
        if selection.track == TrackKind::Caption {
            selection.indices = self.caption_indices(&caption_ids);
        }
        let track = selection.track;
        self.set_selection(Some(selection), cx);
        self.note_edit(reason, Some(track));
    }

    fn caption_indices(&self, source_ids: &[String]) -> Vec<usize> {
        self.project
            .timeline
            .as_ref()
            .map(|timeline| {
                timeline
                    .caption_segments
                    .iter()
                    .enumerate()
                    .filter(|(_, segment)| {
                        let source = frameever_project::source_caption_id(&segment.id);
                        source_ids.iter().any(|id| id == source)
                    })
                    .map(|(index, _)| index)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `Cmd/Ctrl+A` (`TL/index.tsx:1019-1045`).
    fn select_all_on_track(&mut self, cx: &mut Context<Self>) {
        let Some(timeline) = self.project.timeline.as_ref() else {
            return;
        };
        let Some(selection) = self.selection.as_ref() else {
            return;
        };
        let count = edits::segment_count(timeline, selection.track);
        let next = edits::select_all_on_track(Some(selection), count);
        if next.is_some() {
            self.set_selection(next, cx);
            self.note_edit("select-all", self.selection.as_ref().map(|s| s.track));
        }
    }

    /// The scissors toggle -- `S` and the transport button
    /// (`Player.tsx:246-254, 409-427`).
    fn toggle_split_mode(&mut self, cx: &mut Context<Self>) {
        if self.blank_start_shown() {
            return;
        }
        self.split_mode = !self.split_mode;
        if !self.split_mode {
            // `createEffect(() => { if (!split()) setSplitPreview(null) })`
            // (`TL/ClipTrack.tsx:566-568`).
            self.split_preview = None;
        }
        cx.notify();
    }

    /// A frame off the pump. `refresh` as well as `notify`: this window may be
    /// inactive when the first frame lands, and an inactive window repaints
    /// only when explicitly asked (the unit-2 finding).
    ///
    /// The refresh covers **every** frame delivered while inactive, not just
    /// the first: a deactivated editor measured 259 paints against 292
    /// delivered frames, because a plain `notify` on the preview entity leaves
    /// gpui free to coalesce. The engine-side half of the same finding is the
    /// fork's `will_draw` bypass -- a pending next-frame callback used to arm
    /// the inactive-window energy saver and cap fresh frames at 30fps.
    pub fn frame_arrived(
        &mut self,
        frame: EditorFrame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.instance.as_ref() else {
            self.display_frame(frame, true, window, cx);
            return;
        };
        let may_wait = self.playing
            && self.ordinary_handoff_frame.is_none()
            && self.preparing_candidate_frame.is_none()
            && instance.preparing_adoption().is_none();
        let previous_unpainted = {
            let preview = self.preview.read(cx);
            preview.frame.is_some() && preview.frame_sequence != self.preview_paints.painted.get()
        };
        let frame = (Arc::downgrade(instance), frame);
        let show = self
            .waiting_frame
            .arrive(frame, may_wait, previous_unpainted);
        self.preview_paints
            .waiting
            .set(self.waiting_frame.is_some());
        for (instance, frame) in show.into_iter().flatten() {
            if self.holds_instance(&instance) {
                self.display_frame(frame, true, window, cx);
            }
        }
    }

    fn show_waiting_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_paints.waiting.set(false);
        if let Some((instance, frame)) = self.waiting_frame.take()
            && self.holds_instance(&instance)
        {
            self.display_frame(frame, true, window, cx);
        }
    }

    fn accepted_picture(&mut self, frame: ArrivingFrame) -> Option<EditorPreviewFrame> {
        match frame {
            ArrivingFrame::Ready(picture) => Some(picture),
            #[cfg(not(target_os = "macos"))]
            ArrivingFrame::Rgba(rgba) => {
                let started = Instant::now();
                let streamed = stream_frame(&self.preview_stream, rgba);
                if let Some(stats) = &self.stats {
                    stats
                        .convert_nanos
                        .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    stats.convert_samples.fetch_add(1, Ordering::Relaxed);
                }
                streamed.then(|| EditorPreviewFrame::Stream(self.preview_stream.clone()))
            }
        }
    }

    fn display_frame(
        &mut self,
        frame: EditorFrame,
        ordinary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let adoption = ordinary
            .then(|| {
                self.instance
                    .as_ref()
                    .and_then(|instance| instance.preparing_adoption())
            })
            .flatten()
            .filter(|adoption| !adoption.is_owner());
        if let Some(adoption) = &adoption {
            if adoption.invalidated() {
                self.retry_preparing_candidate(window, cx);
                return;
            }
            let Some(snapshot) = adoption.snapshot() else {
                return;
            };
            let current =
                (snapshot.playback.playhead_seconds * f64::from(EDITOR_PREVIEW_FPS)).floor() as u32;
            if frame.number < current.saturating_sub(2) || frame.number > current.saturating_add(1)
            {
                return;
            }
            self.preparing_candidate_frame = Some(frame.number);
        }
        let candidate_number = frame.number;
        if self
            .ordinary_handoff_frame
            .is_some_and(|target| frame.number != target)
        {
            return;
        }
        let Some(picture) = self.accepted_picture(frame.frame) else {
            return;
        };
        let handoff_target = self.transport.as_ref().and(self.ordinary_handoff_frame);
        let first_frame = self.latest_frame.is_none();
        let overlay_live = self.player_panel_hovered || self.canvas_drag.is_some();
        let layout_changed = self
            .frame_layout
            .clone()
            .map(|layout| canvas_hit_layout(layout, overlay_live))
            != Some(canvas_hit_layout(frame.layout.clone(), overlay_live));
        if self.frame_layout.as_ref().map(|layout| layout.output_size)
            != Some(frame.layout.output_size)
        {
            tracing::info!(
                output_size = ?frame.layout.output_size,
                display = ?frame.layout.display,
                camera = ?frame.layout.camera,
                active = window.is_window_active(),
                "editor frame size"
            );
        }
        tracing::debug!(number = frame.number, "editor frame");
        self.frame_layout = Some(frame.layout.clone());
        // `createEffect(on(latestFrameLayout, () => { if (!dragging)
        // setDragRects(null) }))` (`CanvasElementsOverlay.tsx:214-222`): the
        // optimistic rect is dropped the moment the renderer agrees with it.
        let cleared_drag_rect = self.canvas_drag.is_none()
            && (self.canvas_drag_rect.take().is_some()
                || self.canvas_drag_camera_rect.take().is_some());
        let frame_size = (
            frame.layout.output_size[0] as f32,
            frame.layout.output_size[1] as f32,
        );
        self.latest_frame = Some(picture.clone());
        let previous = self.preview.update(cx, |preview, cx| {
            preview.set_frame(picture, frame.number, frame_size, self.stats.clone(), cx)
        });
        if let Some(EditorPreviewFrame::Image(previous)) = previous {
            let _ = window.drop_image(previous);
        }
        if let Some(stats) = &self.stats {
            stats.presented.fetch_add(1, Ordering::Relaxed);
        }
        let interactive = self.preview_resolution();
        if !self.playing
            && frame_size.0 <= interactive.x as f32
            && frame_size.1 <= interactive.y as f32
        {
            let playback_tail = self
                .paused_requests
                .as_ref()
                .is_some_and(|requests| !requests.has_changed().unwrap_or(true));
            let delay = if playback_tail {
                Duration::ZERO
            } else {
                SHARP_PREVIEW_IDLE
            };
            self.schedule_sharp_preview(delay, cx);
        }
        if frame_layout_requires_editor_invalidation(
            first_frame,
            self.playing,
            layout_changed,
            cleared_drag_rect,
        ) {
            cx.notify();
        }
        // `refresh()` is a whole-window invalidation, so calling it per frame on
        // an inactive window rebuilds the sidebar, timeline and panels at 60Hz:
        // measured, that saturates the main thread and the pump drops 224 of 298
        // frames. The preview entity's own `notify` already marks the frame
        // dirty, and the fork's `will_draw` bypass is what lets a dirty frame
        // through the inactive-window throttle -- so the cheap half is enough
        // and this stays scoped to the first frame and the paused re-render.
        if !window.is_window_active() && (first_frame || !self.playing) {
            window.refresh();
        }
        if let Some(adoption) = adoption {
            cx.on_next_frame(window, move |this, window, cx| {
                if this.preparing_candidate_frame != Some(candidate_number) {
                    return;
                }
                this.preparing_candidate_frame = None;
                if adoption.try_commit(candidate_number, EDITOR_PREVIEW_FPS) {
                    this.preparing_presentation = None;
                    this.preparing_seed = None;
                    this.ordinary_handoff_frame = None;
                    drop(this.preparing_consumer.take());
                    this.paused_handoff_done(cx);
                } else {
                    this.retry_preparing_candidate(window, cx);
                }
                cx.notify();
                window.refresh();
            });
            window.refresh();
        } else if let Some(target) = handoff_target {
            cx.on_next_frame(window, move |this, window, cx| {
                this.finish_ordinary_handoff(target, window, cx);
            });
            window.refresh();
        }
    }

    fn sync_appearance(&mut self, window: &Window, cx: &gpui::App) {
        self.theme.refresh(window, cx, false);
    }

    /// `NameEditor`'s commit (`Header.tsx:303-318`), verbatim.
    ///
    /// Return and Escape both call `blur()` there, and it is `onBlur` that
    /// does the work -- so **Escape commits rather than reverts** in the
    /// shipping app, and it does here too. The guard is the same: a trimmed
    /// name shorter than 5 or longer than 100 characters is rejected and the
    /// field snaps back to the stored one.
    fn on_name_event(
        &mut self,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, ui::TextInputEvent::Changed) {
            return;
        }
        if let Err(error) = self.commit_pretty_name(cx) {
            tracing::error!(%error, "recording title was not saved");
            cx.spawn(async move |_, _| {
                crate::platform::alert_dialog(
                    t!("Title not saved"),
                    &t!(
                        "{error}\n\nYour title is still in the editor. Try saving it again.",
                        error = error
                    ),
                );
            })
            .detach();
            return;
        }
        if matches!(
            event,
            ui::TextInputEvent::Confirmed | ui::TextInputEvent::Cancelled
        ) {
            let focus = self.focus.clone();
            window.focus(&focus, cx);
        }
    }

    fn commit_pretty_name(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.project_ready() {
            return Ok(());
        }
        let Some(stored) = self.summary().map(|summary| summary.pretty_name.clone()) else {
            return Ok(());
        };
        let draft = self.name_input.read(cx).text().trim().to_string();
        let count = draft.chars().count();
        if !(5..=100).contains(&count) || draft == stored {
            if draft != stored {
                self.name_input
                    .update(cx, |input, cx| input.set_text(stored, cx));
                cx.notify();
            }
            return Ok(());
        }

        // `set_pretty_name` (Tauri `src-tauri/src/lib.rs:3175-3179`):
        // load the meta, replace one field, save it back. It is
        // `recording-meta.json`, not `project-config.json`, so it goes nowhere
        // near the debounced project write or the undo history -- the Tauri
        // history is `createStoreHistory` over the *project* store alone
        // (`ED/context.ts:1920-1930`), so a rename is not undoable there either.
        let path = self.project_path.clone();
        let mut meta = RecordingMeta::load_for_project(&path).map_err(|error| {
            t!(
                "Could not read the recording title for {path}: {error}",
                path = path.display(),
                error = error
            )
        })?;
        meta.pretty_name = draft.clone();
        meta.save_for_project().map_err(|error| {
            t!(
                "Could not save the recording title for {path}: {error}",
                path = path.display(),
                error = error
            )
        })?;
        if let LoadState::Ready(summary) = &mut self.state {
            summary.pretty_name = draft.clone();
        }
        self.name_input
            .update(cx, |input, cx| input.set_text(draft.clone(), cx));
        tracing::info!(name = %draft, "renamed project");
        cx.defer(crate::app_windows::refresh_library_everywhere);
        cx.notify();
        Ok(())
    }

    pub(crate) fn hex_input(
        &self,
        target: crate::editor_sidebar::ColorTarget,
    ) -> Option<&Entity<ui::TextInputState>> {
        self.hex_inputs.get(&target)
    }

    /// Create a hex field the first time a frame draws it, and subscribe to it.
    /// The three-line dance is the same one `new` does for the four the
    /// background tab always has.
    pub(crate) fn ensure_hex_input(
        &mut self,
        target: crate::editor_sidebar::ColorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hex_inputs.contains_key(&target) {
            return;
        }
        let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
        self.push_text_subscription(cx.subscribe_in(
            &input,
            window,
            move |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                this.on_hex_event(target, event, window, cx)
            },
        ));
        self.hex_inputs.insert(target, input);
    }

    /// `createWritableMemo(() => rgbToHex(props.value))`: each hex field
    /// re-derives from the colour whenever the colour moves under it -- the
    /// `NSColorPanel`, a preset swatch, an undo -- but never while it has
    /// focus, or it would fight what is being typed.
    ///
    /// It runs from `render` rather than from `render_rgb_input` because the
    /// focus test needs a `&Window` and the sidebar's render chain is threaded
    /// with `&self` alone.
    pub(crate) fn sync_hex_inputs(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (target, input) in self.hex_inputs.clone() {
            let Some(value) = self.color_for(target) else {
                continue;
            };
            if input.read(cx).focus_handle().is_focused(window) {
                continue;
            }
            let hex = crate::editor_sidebar::rgb_to_hex(value);
            if input.read(cx).text() != hex {
                input.update(cx, |input, cx| input.set_text(hex, cx));
            }
        }
    }

    /// `RgbInput`'s three handlers (`color-utils.tsx:27-96`).
    ///
    /// * `onInput` commits live, but only once the text holds a complete
    ///   6- or 8-digit colour -- which is what stops `#4` from being read as
    ///   `#440044` halfway through a paste.
    /// * `onKeyDown` Enter and `onBlur` both commit, and both revert the text
    ///   to the value in force when the field was entered if it does not parse.
    fn on_hex_event(
        &mut self,
        target: crate::editor_sidebar::ColorTarget,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ui::TextInputEvent::Changed => {
                let Some(input) = self.hex_input(target) else {
                    return;
                };
                let text = input.read(cx).text().to_string();
                let digits = crate::editor_sidebar::hex_digit_count(&text);
                if digits != 6 && digits != 8 {
                    return;
                }
                let Some(rgba) = crate::editor_sidebar::hex_to_rgb(text.trim()) else {
                    return;
                };
                let rgb = hex_to_color(rgba);
                if self.color_for(target) != Some(rgb) {
                    self.set_color(target, rgb, window, cx);
                }
            }
            ui::TextInputEvent::Confirmed | ui::TextInputEvent::Cancelled => {
                self.commit_hex(target, window, cx);
                let focus = self.focus.clone();
                window.focus(&focus, cx);
            }
            ui::TextInputEvent::Blurred => self.commit_hex(target, window, cx),
        }
    }

    /// The popover's own hex field -- the same three handlers as
    /// [`Self::on_hex_event`], but a commit also re-seats the picker's HSV so
    /// the field and hue thumb jump to the typed colour.
    fn on_picker_hex_event(
        &mut self,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ui::TextInputEvent::Changed => {
                let text = self.picker_hex.read(cx).text().to_string();
                let digits = crate::editor_sidebar::hex_digit_count(&text);
                if digits != 6 && digits != 8 {
                    return;
                }
                if let Some(rgba) = crate::editor_sidebar::hex_to_rgb(text.trim()) {
                    self.apply_picker_rgb([rgba[0], rgba[1], rgba[2]], window, cx);
                }
            }
            ui::TextInputEvent::Confirmed | ui::TextInputEvent::Cancelled => {
                self.commit_picker_hex(window, cx);
                let focus = self.focus.clone();
                window.focus(&focus, cx);
            }
            ui::TextInputEvent::Blurred => self.commit_picker_hex(window, cx),
        }
    }

    fn commit_picker_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.picker_hex.read(cx).text().trim().to_string();
        match crate::editor_sidebar::hex_to_rgb(&text) {
            Some(rgba) => {
                self.apply_picker_rgb([rgba[0], rgba[1], rgba[2]], window, cx);
                let rgb = crate::editor_sidebar::rgb_to_hex([
                    u16::from(rgba[0]),
                    u16::from(rgba[1]),
                    u16::from(rgba[2]),
                ]);
                self.picker_hex
                    .update(cx, |input, cx| input.set_text(rgb, cx));
            }
            None => {
                let current = self
                    .sidebar
                    .color_picker
                    .map(|picker| {
                        let rgb = picker.rgb();
                        crate::editor_sidebar::rgb_to_hex([
                            u16::from(rgb[0]),
                            u16::from(rgb[1]),
                            u16::from(rgb[2]),
                        ])
                    })
                    .unwrap_or_default();
                self.picker_hex
                    .update(cx, |input, cx| input.set_text(current, cx));
            }
        }
        cx.notify();
    }

    fn apply_picker_rgb(&mut self, rgb: [u8; 3], window: &mut Window, cx: &mut Context<Self>) {
        let (hue, sat, val) = ui::rgb_to_hsv(rgb);
        self.apply_picker_color(hue, sat, val, window, cx);
    }

    fn commit_hex(
        &mut self,
        target: crate::editor_sidebar::ColorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.hex_input(target).cloned() else {
            return;
        };
        let text = input.read(cx).text().trim().to_string();
        match crate::editor_sidebar::hex_to_rgb(&text) {
            Some(rgba) => {
                let rgb = hex_to_color(rgba);
                // `props.onChange(props.value)` on an invalid blur re-fires with
                // the value already in force; pushing a history step for a
                // no-op would cost the user an extra Cmd-Z for nothing.
                if self.color_for(target) != Some(rgb) {
                    self.set_color(target, rgb, window, cx);
                }
                input.update(cx, |input, cx| {
                    input.set_text(crate::editor_sidebar::rgb_to_hex(rgb), cx)
                });
            }
            // `if (!commitValue(..)) { setText(prevHex); props.onChange(props.value) }`
            None => {
                let current = self
                    .color_for(target)
                    .map(crate::editor_sidebar::rgb_to_hex)
                    .unwrap_or_default();
                input.update(cx, |input, cx| input.set_text(current, cx));
            }
        }
        cx.notify();
    }

    pub(crate) fn summary(&self) -> Option<&ProjectSummary> {
        match &self.state {
            LoadState::Ready(summary) => Some(summary),
            _ => None,
        }
    }

    /// `bg-gray-1 dark:bg-gray-2` -- the card/sidebar/panel surface. The
    /// editor takes the plain Radix values, not the material remaps: it is not
    /// a chrome route, so none of the `--macos-settings-*` overrides apply.
    pub(crate) fn panel_bg(&self) -> Hsla {
        self.theme.editor.card.into()
    }

    /// The root's window surface (`--ed-window`).
    fn root_bg(&self) -> Hsla {
        self.theme.editor.window.into()
    }

    /// The hairline every editor card is ringed with (`--ed-line`).
    pub(crate) fn card_line(&self) -> Hsla {
        self.theme.editor.line.into()
    }

    // -- Header --------------------------------------------------------------

    /// The header's undo and redo buttons (`Header.tsx:145-168`).
    ///
    /// Two quirks, both transcribed: the click **clears the timeline selection
    /// first** and only then walks the history, and the disabled predicate is
    /// `!canUndo() && !selection` -- so a button with nothing to undo is still
    /// enabled while something is selected, and pressing it just deselects.
    fn history_button(
        &self,
        id: &'static str,
        icon: &'static str,
        undo: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let can = if undo {
            self.history.can_undo()
        } else {
            self.history.can_redo()
        };
        let enabled = self.project_ready() && (can || self.selection.is_some());
        ui::EditorButton::plain(&theme, id)
            .left_icon(icon)
            .disabled(!enabled)
            .tooltip(&theme, if undo { t!("Undo") } else { t!("Redo") })
            .on_click(cx.listener(move |this, _, window, cx| {
                if !(this.history.can_undo() || this.history.can_redo() || this.selection.is_some())
                {
                    return;
                }
                let had_selection = this.selection.is_some();
                if had_selection {
                    this.set_selection(None, cx);
                }
                if undo {
                    this.undo(window, cx);
                } else {
                    this.redo(window, cx);
                }
                window.refresh();
            }))
    }

    fn aspect_ratio_label(aspect: Option<&frameever_project::AspectRatio>) -> &'static str {
        match aspect {
            None => t!("Auto"),
            Some(frameever_project::AspectRatio::Wide) => t!("Wide"),
            Some(frameever_project::AspectRatio::Vertical) => t!("Vertical"),
            Some(frameever_project::AspectRatio::Square) => t!("Square"),
            Some(frameever_project::AspectRatio::Classic) => t!("Classic"),
            Some(frameever_project::AspectRatio::Tall) => t!("Tall"),
        }
    }

    fn toolbar_menu_items(&self, kind: ToolbarMenu) -> Vec<ui::MenuItem> {
        match kind {
            ToolbarMenu::AspectRatio => {
                const OPTIONS: &[(Option<frameever_project::AspectRatio>, &str)] = &[
                    (None, n!("Auto")),
                    (Some(frameever_project::AspectRatio::Wide), n!("Wide ⋅16:9")),
                    (
                        Some(frameever_project::AspectRatio::Vertical),
                        n!("Vertical ⋅9:16"),
                    ),
                    (
                        Some(frameever_project::AspectRatio::Square),
                        n!("Square ⋅1:1"),
                    ),
                    (
                        Some(frameever_project::AspectRatio::Classic),
                        n!("Classic ⋅4:3"),
                    ),
                    (Some(frameever_project::AspectRatio::Tall), n!("Tall ⋅3:4")),
                ];
                OPTIONS
                    .iter()
                    .map(|(value, label)| {
                        ui::MenuItem::new(
                            tr(label),
                            aspect_ratio_eq(value, &self.project.aspect_ratio),
                        )
                    })
                    .collect()
            }
            ToolbarMenu::Snapshot => crate::editor_snapshot::SnapshotAction::ALL
                .iter()
                .map(|action| ui::MenuItem::new(action.label(), false))
                .collect(),
            ToolbarMenu::PreviewSpeed => frameever_editor::PreviewSpeed::ALL
                .iter()
                .map(|speed| ui::MenuItem::new(speed.label(), *speed == self.preview_speed))
                .collect(),
            ToolbarMenu::CaptionDownload => frameever_project::caption_export::CaptionFormat::ALL
                .iter()
                .map(|format| ui::MenuItem::new(format.label(), false))
                .collect(),
            ToolbarMenu::AddClips => vec![
                ui::MenuItem::new(t!("From a recording"), false),
                ui::MenuItem::new(t!("From an MP4 file"), false),
            ],
        }
    }

    pub(crate) fn caption_download_menu_open(&self) -> bool {
        self.toolbar_menu
            .as_ref()
            .is_some_and(|menu| menu.kind == ToolbarMenu::CaptionDownload)
    }

    pub(crate) fn open_caption_download_menu(
        &mut self,
        trigger_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_toolbar_menu(ToolbarMenu::CaptionDownload, trigger_bounds, window, cx);
    }

    pub(crate) fn download_captions(
        &mut self,
        format: frameever_project::caption_export::CaptionFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cues = frameever_project::caption_export::cues(&self.project);
        if cues.is_empty() {
            return;
        }
        let contents = frameever_project::caption_export::format(&cues, format);
        let extension = format.extension();
        let pretty_name = self
            .summary()
            .map(|summary| summary.pretty_name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "FrameEver Recording".into());
        let name = format!("{pretty_name}.{extension}");
        tracing::info!(format = extension, cues = cues.len(), "caption download");
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = crate::platform::save_file_panel_async(&name, &[extension], cx).await
            else {
                return;
            };
            let written = cx
                .background_executor()
                .spawn({
                    let path = path.clone();
                    async move { std::fs::write(&path, contents) }
                })
                .await;
            this.update_in(cx, |this, window, cx| match written {
                Ok(()) => {
                    tracing::info!(path = %path.display(), "captions saved");
                    this.show_notice(t!("Captions saved"), window, cx);
                }
                Err(error) => {
                    tracing::error!(%error, "saving captions failed");
                    this.show_notice(
                        t!(
                            "Could not save the captions: {error}",
                            error = error.to_string()
                        ),
                        window,
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    fn open_toolbar_menu(
        &mut self,
        kind: ToolbarMenu,
        trigger_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.focus_handle_for_menu();
        window.focus(&focus, cx);
        self.add_track = None;
        let items = self.toolbar_menu_items(kind);
        self.toolbar_menu = Some(OpenToolbarMenu {
            kind,
            state: ui::MenuState::anchored(trigger_bounds, &items),
        });
        cx.notify();
    }

    fn toolbar_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.toolbar_menu.as_mut() else {
            return false;
        };
        let kind = menu.kind;
        match menu.state.on_key(key) {
            ui::MenuKey::Moved => {
                cx.notify();
                true
            }
            ui::MenuKey::Commit(index) => {
                self.choose_toolbar_menu(kind, index, window, cx);
                true
            }
            ui::MenuKey::Dismiss => {
                self.toolbar_menu = None;
                cx.notify();
                true
            }
            ui::MenuKey::Ignored => false,
        }
    }

    fn choose_toolbar_menu(
        &mut self,
        kind: ToolbarMenu,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toolbar_menu = None;
        match kind {
            ToolbarMenu::AspectRatio => {
                const OPTIONS: [Option<frameever_project::AspectRatio>; 6] = [
                    None,
                    Some(frameever_project::AspectRatio::Wide),
                    Some(frameever_project::AspectRatio::Vertical),
                    Some(frameever_project::AspectRatio::Square),
                    Some(frameever_project::AspectRatio::Classic),
                    Some(frameever_project::AspectRatio::Tall),
                ];
                let Some(next) = OPTIONS.get(index).cloned() else {
                    return;
                };
                self.edit_project("aspect-ratio", window, cx, move |project| {
                    if aspect_ratio_eq(&project.aspect_ratio, &next) {
                        return false;
                    }
                    project.aspect_ratio = next;
                    true
                });
            }
            ToolbarMenu::Snapshot => {
                if let Some(action) = crate::editor_snapshot::SnapshotAction::ALL.get(index) {
                    self.take_snapshot(*action, window, cx);
                }
            }
            ToolbarMenu::PreviewSpeed => {
                if let Some(speed) = frameever_editor::PreviewSpeed::ALL.get(index) {
                    self.set_preview_speed(*speed, window, cx);
                }
            }
            ToolbarMenu::CaptionDownload => {
                if let Some(format) =
                    frameever_project::caption_export::CaptionFormat::ALL.get(index)
                {
                    self.download_captions(*format, window, cx);
                }
            }
            ToolbarMenu::AddClips => match index {
                0 => self.pick_existing_recording(window, cx),
                1 => self.pick_mp4(window, cx),
                _ => {}
            },
        }
        cx.notify();
        window.refresh();
    }

    fn render_toolbar_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.toolbar_menu.as_ref()?;
        let kind = menu.kind;
        let items = self.toolbar_menu_items(kind);
        Some(
            ui::Menu::editor(&self.theme, "toolbar-menu", items, &menu.state)
                .min_width(match kind {
                    ToolbarMenu::PreviewSpeed => px(96.),
                    ToolbarMenu::CaptionDownload => px(160.),
                    _ => px(200.),
                })
                .on_select(cx.listener(move |this, index: &usize, window, cx| {
                    this.choose_toolbar_menu(kind, *index, window, cx);
                }))
                .on_dismiss(cx.listener(|this, _, _window, cx| {
                    this.toolbar_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn set_preview_speed(
        &mut self,
        speed: frameever_editor::PreviewSpeed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if speed == self.preview_speed {
            return;
        }
        self.preview_speed = speed;
        if let Some(instance) = &self.instance {
            instance.set_preview_speed(speed);
        }
        tracing::info!(speed = speed.as_f64(), "preview speed");
        if !crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            crate::store::EDITOR_PREVIEW_SPEED_KEY,
            serde_json::json!(speed.as_f64()),
        ) {
            tracing::warn!("failed to persist preview speed");
        }
        self.invalidate_playback_chrome(window, cx);
        cx.notify();
    }

    fn has_open_menu(&self) -> bool {
        self.sidebar.menu.is_some()
            || self.toolbar_menu.is_some()
            || self.add_track.is_some()
            || self.clip_speed.is_some()
            || self.sidebar.color_picker.is_some()
            || self.presets_menu.is_some()
            || self.preset_dialog.is_some()
            || self.clips.has_open_menu()
            || self.audio_picker.is_some()
            || self.camera3d_picker
            || self.frame_controls.is_open()
    }

    fn step_preview_speed(&mut self, faster: bool, window: &mut Window, cx: &mut Context<Self>) {
        let next = if faster {
            self.preview_speed.faster()
        } else {
            self.preview_speed.slower()
        };
        if let Some(next) = next {
            self.set_preview_speed(next, window, cx);
        }
    }

    fn set_preview_quality(
        &mut self,
        quality: crate::store::EditorPreviewQuality,
        cx: &mut Context<Self>,
    ) {
        if !crate::store::set_editor_preview_quality(quality) {
            tracing::warn!("failed to persist preview quality");
        }
        if quality == self.preview_quality {
            return;
        }
        let was_playing = self.playing;
        let from = self.playhead;
        self.preview_quality = quality;
        let resolution = self.preview_resolution();
        if let Some(transport) = &self.transport {
            transport.set_resolution(resolution);
        }
        if was_playing {
            self.stop_playback(cx);
            self.start_playback(from, cx);
        } else {
            self.publish_project();
        }
        cx.notify();
    }

    fn open_recording_bundle(&mut self, cx: &mut Context<Self>) {
        self.set_selection(None, cx);
        crate::library::reveal_path(&self.project_path, cx);
    }

    fn delete_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_selection(None, cx);
        let path = self.project_path.clone();
        let handle = window.window_handle().downcast::<Self>();
        if let Some(handle) = handle {
            cx.defer(move |cx| crate::app_windows::request_editor_deletion(path, handle, cx));
        }
    }

    pub(crate) fn busy_reason(&self) -> Option<&'static str> {
        if self
            .export
            .as_ref()
            .is_some_and(|export| export.phase.is_busy())
        {
            Some(t!(
                "Wait for the export or its cancellation to finish before closing or deleting this recording."
            ))
        } else if self.clips.is_importing() {
            Some(t!(
                "Wait for the clip import to finish before closing or deleting this recording."
            ))
        } else {
            None
        }
    }

    pub(crate) fn deletion_blocked_reason(&self) -> Option<&'static str> {
        self.busy_reason().or((self.instance.is_none()
            && !matches!(self.state, LoadState::Failed(_)))
        .then_some(t!(
            "Wait for the recording to finish opening before deleting it."
        )))
    }

    pub(crate) fn prepare_for_deletion(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<Option<Arc<EditorInstance>>, String> {
        if let Some(reason) = self.deletion_blocked_reason() {
            return Err(reason.into());
        }
        self.pending_save
            .borrow_mut()
            .try_flush()
            .map_err(|error| {
                t!(
                    "Could not save the recording before deleting it: {error}",
                    error = error
                )
            })?;
        self.save_task = None;
        self.stop_playback(cx);
        self.export = None;
        Ok(self.take_instance())
    }

    pub(crate) fn open_add_track(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.add_track.is_some() {
            self.add_track = None;
            cx.notify();
            return;
        }
        let focus = self.focus_handle_for_menu();
        window.focus(&focus, cx);
        self.toolbar_menu = None;
        let viewport = window.viewport_size();
        // The header strip is the first thing inside the timeline card, whose
        // geometry is fixed from the window's bottom edge, so the ruler's
        // baseline is a constant offset from the bottom-left corner.
        let timeline_height = self
            .clamp_timeline_height(self.preferred_timeline_height(), f32::from(viewport.height));
        let header_bottom = f32::from(viewport.height) - timeline_height
            + TIMELINE_CARD_BORDER
            + 36.
            + TIMELINE_TOP_PADDING
            + TIMELINE_HEADER_HEIGHT;
        self.add_track_opens += 1;
        self.add_track = Some(AddTrackMenu {
            left: px(TIMELINE_SLOT_PADDING
                + TIMELINE_CARD_BORDER
                + TIMELINE_PADDING
                + TRACK_GUTTER),
            bottom: px(f32::from(viewport.height) - header_bottom),
            generation: self.add_track_opens,
            hovered: None,
        });
        cx.notify();
    }

    fn open_presets_menu(
        &mut self,
        anchor: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() {
            return;
        }
        if self.presets_menu.is_some() {
            self.end_look_preview(cx);
            self.presets_menu = None;
            cx.notify();
            return;
        }
        let focus = self.focus_handle_for_menu();
        window.focus(&focus, cx);
        self.toolbar_menu = None;
        let viewport = window.viewport_size();
        // `gutter={8}`, opening downward from the header trigger; `w-72`.
        let x = f32::from(anchor.x)
            .min(f32::from(viewport.width) - PRESETS_MENU_WIDTH - 12.)
            .max(12.);
        let y = f32::from(anchor.y) + 8.;
        let look_images = crate::looks::LOOKS
            .iter()
            .map(|look| match look.background {
                crate::looks::LookBackground::Wallpaper(id) => {
                    crate::editor_sidebar::decode_wallpaper_thumbnail(id)
                }
                _ => None,
            })
            .collect();
        self.presets_menu = Some(PresetsMenu {
            origin: point(px(x), px(y)),
            store: crate::presets::PresetsStore::load(),
            submenu: None,
            scroll: gpui::ScrollHandle::new(),
            look_images,
        });
        cx.notify();
    }

    fn render_looks_gallery(&self, menu: &PresetsMenu, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let editor = theme.editor;
        let current = crate::looks::current_look(&self.project);
        let cards: Vec<gpui::AnyElement> = crate::looks::LOOKS
            .iter()
            .enumerate()
            .map(|(index, look)| {
                let selected = current == Some(look.id);
                let image = menu.look_images.get(index).cloned().flatten();
                let description = crate::i18n::tr(look.description);
                div()
                    .id(SharedString::from(format!("look-{}", look.id)))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(4.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(move |style| style.bg(Hsla::from(editor.ctl)))
                    .tooltip(move |_, cx| crate::ui::Tooltip::new(&theme, description).view(cx))
                    .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                        if *hovered {
                            this.preview_look(index, cx);
                        } else if this
                            .look_preview
                            .as_ref()
                            .is_some_and(|(shown, _)| *shown == index)
                        {
                            this.end_look_preview(cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_look_at(index, window, cx);
                    }))
                    .child(look_preview_card(&theme, look, image, selected))
                    .child(
                        div()
                            .px(px(2.))
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .text_color(Hsla::from(if selected {
                                editor.text_1
                            } else {
                                editor.text_2
                            }))
                            .truncate()
                            .child(crate::i18n::tr(look.name)),
                    )
                    .into_any_element()
            })
            .collect();
        let mut rows = Vec::new();
        let mut cards = cards.into_iter();
        loop {
            let row: Vec<_> = cards.by_ref().take(4).collect();
            if row.is_empty() {
                break;
            }
            rows.push(div().flex().flex_row().gap(px(4.)).children(row));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(8.))
            .pt(px(10.))
            .pb(px(8.))
            .border_b_1()
            .border_color(Hsla::from(editor.line))
            .child(
                div()
                    .px(px(6.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(editor.text_2))
                    .child(t!("Looks")),
            )
            .children(rows)
            .into_any_element()
    }

    pub(crate) fn apply_look_at(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(look) = crate::looks::LOOKS.get(index) else {
            return;
        };
        self.end_look_preview(cx);
        let next = crate::looks::apply_look(look, &self.project);
        tracing::info!(look = look.id, "look applied");
        self.apply_project_preset(next, window, cx);
    }

    pub(crate) fn preview_look(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(look) = crate::looks::LOOKS.get(index) else {
            return;
        };
        if self
            .look_preview
            .as_ref()
            .is_some_and(|(shown, _)| *shown == index)
        {
            return;
        }
        let saved = match self.look_preview.take() {
            Some((_, saved)) => saved,
            None => self.project.clone(),
        };
        self.project = crate::looks::apply_look(look, &saved);
        self.look_preview = Some((index, saved));
        self.publish_project();
        cx.notify();
    }

    fn keep_edit_under_look_preview(&mut self) {
        crate::looks::keep_edit_under_preview(&mut self.project, &mut self.look_preview);
    }

    pub(crate) fn end_look_preview(&mut self, cx: &mut Context<Self>) {
        let Some((_, saved)) = self.look_preview.take() else {
            return;
        };
        self.project = saved;
        self.publish_project();
        cx.notify();
    }

    /// Apply row `index`: the preset's config with the current timeline and
    /// clips kept -- one undo entry, like any other config edit.
    fn apply_preset_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_look_preview(cx);
        let Some(menu) = self.presets_menu.as_ref() else {
            return;
        };
        let Some(entry) = menu.store.presets.get(index) else {
            return;
        };
        let Some(next) = crate::presets::apply_preset(&entry.config, &self.project) else {
            tracing::warn!("preset {index} no longer deserializes; not applied");
            return;
        };
        self.apply_project_preset(next, window, cx);
    }

    fn apply_default_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_look_preview(cx);
        let next = crate::presets::default_project_config(&self.project);
        self.apply_project_preset(next, window, cx);
    }

    pub(crate) fn apply_project_preset(
        &mut self,
        next: ProjectConfiguration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.presets_menu = None;
        self.refresh_animated_gradient_library();
        let previous_animated_gradient = self.animated_gradient_config().cloned();
        self.edit_project("apply-preset", window, cx, move |project| {
            *project = next.clone();
            true
        });
        self.sidebar.source_tab =
            crate::editor_sidebar::initial_source_tab(&self.style_control_project());
        self.close_color_picker(cx);
        self.remember_animated_gradient_selection(previous_animated_gradient, window, cx);
    }

    pub(crate) fn apply_preset_config(
        &mut self,
        config: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.project_ready() {
            return Err(crate::automation::EDITOR_LOADING.to_string());
        }
        let next = crate::presets::apply_preset(config, &self.project)
            .ok_or_else(|| "The preset could not be read".to_string())?;
        self.apply_project_preset(next, window, cx);
        self.pending_save
            .borrow_mut()
            .try_flush()
            .map_err(|error| format!("Failed to save {}: {error}", self.project_path.display()))
    }

    /// The submenu's store mutations: everything but Apply and the two
    /// dialog-opening rows.
    fn mutate_presets(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut crate::presets::PresetsStore),
    ) {
        let Some(menu) = self.presets_menu.as_mut() else {
            return;
        };
        mutate(&mut menu.store);
        if !menu.store.save() {
            tracing::warn!("the presets store could not be written");
        }
        menu.submenu = None;
        cx.notify();
    }

    fn open_preset_dialog(
        &mut self,
        dialog: PresetDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefill = match dialog {
            PresetDialog::Rename { index } => self
                .presets_menu
                .as_ref()
                .and_then(|menu| menu.store.presets.get(index))
                .map(|entry| entry.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.end_look_preview(cx);
        self.presets_menu = None;
        self.preset_dialog = Some(dialog);
        if !matches!(dialog, PresetDialog::Delete { .. }) {
            self.preset_name_input.update(cx, |input, cx| {
                input.set_text(prefill, cx);
                input.focus_and_select_all(window, cx);
            });
        }
        cx.notify();
    }

    fn commit_preset_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.preset_dialog else {
            return;
        };
        let name = self.preset_name_input.read(cx).text().trim().to_string();
        match dialog {
            PresetDialog::Create { default } => {
                if name.is_empty() {
                    return;
                }
                let config = crate::presets::preset_config(&self.project);
                let mut store = crate::presets::PresetsStore::load();
                store.create(name, config, default);
                if !store.save() {
                    tracing::warn!("the presets store could not be written");
                }
            }
            PresetDialog::Rename { index } => {
                if name.is_empty() {
                    return;
                }
                let mut store = crate::presets::PresetsStore::load();
                store.rename(index, name);
                if !store.save() {
                    tracing::warn!("the presets store could not be written");
                }
            }
            PresetDialog::Delete { index } => {
                let mut store = crate::presets::PresetsStore::load();
                store.delete(index);
                if !store.save() {
                    tracing::warn!("the presets store could not be written");
                }
            }
            PresetDialog::Style(dialog) => {
                if !self.commit_style_dialog(dialog, &name, window, cx) {
                    return;
                }
            }
        }
        self.preset_dialog = None;
        let focus = self.focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn scene_available(&self) -> bool {
        timeline::scene_available(&self.project, self.has_camera)
    }

    pub(crate) fn toggle_track(
        &mut self,
        kind: TrackKind,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            TrackKind::Caption => {
                self.edit_project("caption-enabled", window, cx, move |project| {
                    let captions = project
                        .captions
                        .get_or_insert_with(frameever_project::CaptionsData::default);
                    if captions.settings.enabled == next {
                        return false;
                    }
                    captions.settings.enabled = next;
                    true
                });
                self.tracks.caption = next;
            }
            TrackKind::Keyboard => {
                self.edit_project("keyboard-enabled", window, cx, move |project| {
                    let keyboard = project
                        .keyboard
                        .get_or_insert_with(frameever_project::KeyboardData::default);
                    if keyboard.settings.enabled == next {
                        return false;
                    }
                    keyboard.settings.enabled = next;
                    true
                });
                self.tracks.keyboard = next;
            }
            TrackKind::Scene => self.tracks.scene = next,
            TrackKind::VideoTrack => {
                if next {
                    self.add_video_track(window, cx);
                }
                return;
            }
            // Showing the lane is all the tile does: an empty lane draws its
            // own two openings, and hiding one that has shots keeps them.
            TrackKind::ThreeD => self.tracks.three_d = next,
            _ => return,
        }
        if !next
            && self
                .selection
                .as_ref()
                .is_some_and(|selection| selection.track == kind)
        {
            self.set_selection(None, cx);
        }
        self.rebuild_timeline(cx);
        cx.notify();
        window.refresh();
    }

    fn add_track_kind(&mut self, kind: TrackKind, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            TrackKind::Style | TrackKind::Image => {
                let lane_count = self.tracks.count(kind);
                let segments = self.timeline.segments(kind);
                let length = self.total_duration().min(3.0);
                let lane = (0..lane_count)
                    .find(|lane| {
                        !segments.iter().any(|segment| {
                            segment.lane == *lane
                                && segment.end > self.playhead
                                && segment.start < self.playhead + length
                        })
                    })
                    .unwrap_or(lane_count);
                if kind == TrackKind::Style {
                    self.add_style_at(lane, self.playhead, window, cx);
                } else {
                    self.import_image_for_lane(lane, self.playhead, window, cx);
                }
            }
            TrackKind::Audio => {
                let segments = self
                    .project
                    .timeline
                    .as_ref()
                    .map(|timeline| timeline.audio_segments.as_slice())
                    .unwrap_or(&[]);
                let lane_count = self.tracks.audio.max(edits::used_lane_count(segments));
                let lane = (0..lane_count)
                    .find(|lane| !segments.iter().any(|segment| segment.track == *lane))
                    .unwrap_or(lane_count);
                self.tracks.audio = lane_count.max(lane + 1);
                self.rebuild_timeline(cx);
                self.open_audio_picker(lane, cx);
            }
            TrackKind::Text | TrackKind::Mask => {
                self.add_overlay_segment(kind, window, cx);
            }
            TrackKind::Shape => self.add_shape_at_playhead(window, cx),
            TrackKind::VideoTrack => self.add_video_track(window, cx),
            _ => {}
        }
        cx.notify();
        window.refresh();
    }

    fn add_overlay_segment(
        &mut self,
        kind: TrackKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            return;
        }
        let Some(timeline) = self.project.timeline.as_ref() else {
            return;
        };
        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let total = self.total_duration();
        let length = (1.0_f64).max(secs_per_pixel * 80.).min(total);
        let time = self.playhead.max(0.0);
        let lane_count = match kind {
            TrackKind::Text => self
                .tracks
                .text
                .max(edits::used_lane_count(&timeline.text_segments)),
            TrackKind::Mask => self
                .tracks
                .mask
                .max(edits::used_lane_count(&timeline.mask_segments)),
            _ => return,
        };

        let mut lane = lane_count;
        let mut placement = None;
        for index in 0..lane_count {
            let candidate = match kind {
                TrackKind::Text => {
                    let lane_segments: Vec<_> = timeline
                        .text_segments
                        .iter()
                        .filter(|segment| segment.track == index)
                        .cloned()
                        .collect();
                    edits::place_segment_at_time(&lane_segments, time, length, total)
                }
                TrackKind::Mask => {
                    let lane_segments: Vec<_> = timeline
                        .mask_segments
                        .iter()
                        .filter(|segment| segment.track == index)
                        .cloned()
                        .collect();
                    edits::place_segment_at_time(&lane_segments, time, length, total)
                }
                _ => None,
            };
            if let Some(found) = candidate {
                lane = index;
                placement = Some(found);
                break;
            }
        }
        if placement.is_none() {
            placement = edits::place_segment_at_time(
                &[] as &[frameever_project::TextSegment],
                time,
                length,
                total,
            );
        }
        let Some((start, end)) = placement else {
            match kind {
                TrackKind::Text => self.tracks.text += 1,
                TrackKind::Mask => self.tracks.mask += 1,
                _ => {}
            }
            self.rebuild_timeline(cx);
            return;
        };

        self.tracks.text = if kind == TrackKind::Text {
            lane_count.max(lane + 1)
        } else {
            self.tracks.text
        };
        self.tracks.mask = if kind == TrackKind::Mask {
            lane_count.max(lane + 1)
        } else {
            self.tracks.mask
        };

        let text = self.preset_text_segment(start, end, lane);
        let mask = self.preset_mask_segment(start, end, lane);
        let inserted = self.edit(
            |timeline| {
                let index = match kind {
                    TrackKind::Text => edits::insert_text_segment(timeline, text),
                    TrackKind::Mask => edits::insert_mask_segment(timeline, mask),
                    _ => return false,
                };
                let _ = index;
                true
            },
            window,
            cx,
        );
        if !inserted {
            return;
        }
        let index = match kind {
            TrackKind::Text => self
                .project
                .timeline
                .as_ref()
                .and_then(|timeline| {
                    timeline
                        .text_segments
                        .iter()
                        .rposition(|segment| segment.start == start && segment.track == lane)
                })
                .unwrap_or(0),
            TrackKind::Mask => self
                .project
                .timeline
                .as_ref()
                .and_then(|timeline| {
                    timeline
                        .mask_segments
                        .iter()
                        .rposition(|segment| segment.start == start && segment.track == lane)
                })
                .unwrap_or(0),
            _ => 0,
        };
        self.set_selection(Some(Selection::single(kind, index)), cx);
        let pad = 0.15_f64.min(length / 4.0);
        let target = time.max(start + pad).min(end - pad);
        if (target - time).abs() > f64::EPSILON {
            self.seek_to_time(target, cx);
        }
        self.view.preview_time = None;
        self.note_edit("add-track", Some(kind));
    }

    fn add_style_at(&mut self, lane: u32, time: f64, window: &mut Window, cx: &mut Context<Self>) {
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            return;
        }
        let Some(timeline) = self.project.timeline.as_ref() else {
            return;
        };
        let segments: Vec<_> = timeline
            .style_segments
            .iter()
            .filter(|segment| segment.track == lane)
            .cloned()
            .collect();
        let total = self.total_duration();
        let Some((start, end)) = edits::find_placement(&segments, time, 3.0_f64.min(total), total)
        else {
            return;
        };
        self.tracks.style = self.tracks.style.max(lane + 1);
        let mut index = 0;
        let segment = self.preset_style_segment(start, end, lane);
        if self.edit(
            |timeline| {
                index = edits::insert_style_segment(timeline, segment);
                true
            },
            window,
            cx,
        ) {
            self.set_selection(Some(Selection::single(TrackKind::Style, index)), cx);
            self.seek_to_time(start, cx);
        }
    }

    fn import_image_for_lane(
        &mut self,
        lane: u32,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick_timeline_image(None, lane, time, window, cx);
    }

    pub(crate) fn replace_timeline_image(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.image_segments.get(index))
        else {
            return;
        };
        let Ok(fingerprint) = serde_json::to_string(segment) else {
            return;
        };
        self.pick_timeline_image(
            Some((index, fingerprint)),
            segment.track,
            segment.start,
            window,
            cx,
        );
    }

    pub(crate) fn refresh_image_asset_status(&mut self) {
        self.sidebar.image_asset_status = self
            .selection
            .as_ref()
            .filter(|selection| selection.track == TrackKind::Image && selection.indices.len() == 1)
            .and_then(|selection| {
                self.project
                    .timeline
                    .as_ref()?
                    .image_segments
                    .get(selection.indices[0])
            })
            .map(|segment| {
                (
                    segment.path.clone(),
                    self.project_path.join(&segment.path).is_file(),
                )
            });
    }

    fn pick_timeline_image(
        &mut self,
        replace: Option<(usize, String)>,
        lane: u32,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.picking_image {
            return;
        }
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.sidebar.image_import_error = None;
        self.sidebar.picking_image = true;
        let project_path = self.project_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let source = crate::import::pick_import_file(
                &[(t!("Images"), crate::import::OVERLAY_IMAGE_EXTENSIONS)],
                cx,
            )
            .await;
            if this.update_in(cx, |_, _, _| ()).is_err() {
                return;
            }
            let imported =
                match source {
                    Some(source) => Some(
                        cx.background_executor()
                            .spawn(async move {
                                crate::import::import_editor_image(&project_path, &source)
                            })
                            .await,
                    ),
                    None => None,
                };
            this.update_in(cx, |this, window, cx| {
                this.sidebar.picking_image = false;
                match imported {
                    Some(Ok(imported)) => {
                        if let Some((index, fingerprint)) = replace {
                            if edits::replace_image_asset(&mut this.project, index, &fingerprint, imported.path, imported.name) {
                                this.project_changed(window, cx);
                                this.refresh_image_asset_status();
                            } else {
                                this.sidebar.image_import_error = Some(t!("This image changed while choosing a replacement. Select it and try again.").into());
                                cx.notify();
                            }
                        } else { this.commit_image_import(lane, time, imported, window, cx); }
                    }
                    Some(Err(error)) => {
                        this.sidebar.image_import_error = Some(error);
                        cx.notify();
                    }
                    None => cx.notify(),
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn commit_image_import(
        &mut self,
        mut lane: u32,
        time: f64,
        imported: crate::import::ImportedEditorImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !edits::ensure_timeline(&mut self.project, &self.clip_display_durations) {
            self.sidebar.image_import_error = Some(
                t!("The recording is no longer available for this image. Please reopen the project.")
                    .into(),
            );
            cx.notify();
            return;
        }
        let total = self.total_duration();
        if total <= 0.0 {
            self.sidebar.image_import_error = Some(
                t!("The recording is no longer available for this image. Please reopen the project.")
                    .into(),
            );
            cx.notify();
            return;
        }
        let Some(timeline) = self.project.timeline.as_ref() else {
            self.sidebar.image_import_error = Some(
                t!("The recording is no longer available for this image. Please reopen the project.")
                    .into(),
            );
            cx.notify();
            return;
        };
        let length = total.min(3.0);
        let mut segments: Vec<_> = timeline
            .image_segments
            .iter()
            .filter(|segment| segment.track == lane)
            .cloned()
            .collect();
        if edits::find_placement(&segments, time, length, total).is_none() {
            lane = self
                .tracks
                .image
                .max(edits::used_lane_count(&timeline.image_segments));
            segments.clear();
        }
        let Some((start, end)) = edits::find_placement(&segments, time, length, total) else {
            return;
        };
        let output = self
            .frame_layout
            .as_ref()
            .map_or([1920, 1080], |layout| layout.output_size);
        let ratio = f64::from(imported.width) / f64::from(imported.height) * f64::from(output[1])
            / f64::from(output[0]);
        let size = if ratio >= 1.0 {
            frameever_project::XY::new(0.3, 0.3 / ratio)
        } else {
            frameever_project::XY::new(0.3 * ratio, 0.3)
        };
        self.tracks.image = self.tracks.image.max(lane + 1);
        let mut index = 0;
        if self.edit(
            |timeline| {
                index = edits::insert_image_segment(
                    timeline,
                    frameever_project::ImageSegment {
                        start,
                        end,
                        track: lane,
                        path: imported.path,
                        name: imported.name,
                        size,
                        ..Default::default()
                    },
                );
                true
            },
            window,
            cx,
        ) {
            self.sidebar.image_import_error = None;
            self.set_selection(Some(Selection::single(TrackKind::Image, index)), cx);
            self.seek_to_time(start, cx);
        }
    }

    fn commit_audio_import(
        &mut self,
        lane: u32,
        imported: ImportedAudio,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = self.total_duration();
        let has_source = imported.duration > 0.0;
        let source_duration = if has_source { imported.duration } else { total };
        let length = edits::MIN_AUDIO_SEGMENT_DURATION.max(source_duration.min(if total > 0.0 {
            total
        } else {
            source_duration
        }));
        let max_start = (total - length).max(0.0);
        let start = self.playhead.max(0.0).min(max_start);
        let end = start + length;
        let path = imported.path.clone();
        let inserted = self.edit(
            |timeline| {
                edits::insert_audio_segment(
                    timeline,
                    edits::default_audio_segment(
                        start,
                        end,
                        lane,
                        imported.path,
                        imported.name,
                        has_source.then_some(imported.duration),
                    ),
                );
                true
            },
            window,
            cx,
        );
        if !inserted {
            return;
        }
        let segments = self
            .project
            .timeline
            .as_ref()
            .map(|timeline| timeline.audio_segments.as_slice())
            .unwrap_or(&[]);
        self.tracks.audio = edits::used_lane_count(segments).max(lane + 1);
        if let Some(index) = segments.iter().rposition(|segment| {
            segment.track == lane && segment.start == start && segment.path == path
        }) {
            self.set_selection(Some(Selection::single(TrackKind::Audio, index)), cx);
        }
        self.rebuild_timeline(cx);
        self.note_edit("add-audio", Some(TrackKind::Audio));
        cx.notify();
        window.refresh();
    }

    fn open_clip_speed(
        &mut self,
        index: usize,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .clip_speed
            .as_ref()
            .is_some_and(|menu| menu.index == index)
        {
            self.clip_speed = None;
            cx.notify();
            return;
        }
        self.open_clip_menu_at(index, origin, window, cx);
    }

    /// Opens (or re-anchors) the clip menu at `origin`: the cog's press, or a
    /// right-click anywhere on the clip.
    pub(crate) fn open_clip_menu_at(
        &mut self,
        index: usize,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_selection(Some(Selection::single(TrackKind::Clip, index)), cx);
        let focus = self.focus_handle_for_menu();
        window.focus(&focus, cx);
        let menu = clip_menu_placement(index, origin, window.viewport_size());
        tracing::info!(
            index,
            left = f32::from(menu.left),
            anchor = ?menu.anchor,
            "clip menu opened"
        );
        self.clip_speed = Some(menu);
        self.reset_clip_speed_input(window, cx);
        cx.notify();
    }

    fn reset_clip_speed_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.clip_speed.map(|menu| menu.index) else {
            return;
        };
        let Some(speed) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.segments.get(index))
            .map(|segment| segment.timescale)
        else {
            return;
        };
        let input = match self.clip_speed_input.clone() {
            Some(input) => input,
            None => {
                let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
                let subscription = cx.subscribe_in(
                    &input,
                    window,
                    |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                        this.on_clip_speed_input(event, window, cx);
                    },
                );
                self.push_text_subscription(subscription);
                self.clip_speed_input = Some(input.clone());
                input
            }
        };
        input.update(cx, |input, cx| {
            input.set_placeholder(t!("Custom"));
            input.set_text(custom_clip_speed_text(speed), cx);
        });
    }

    fn on_clip_speed_input(
        &mut self,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ui::TextInputEvent::Confirmed => {
                self.commit_clip_speed_input(window, cx);
                window.focus(&self.focus_handle_for_menu(), cx);
            }
            ui::TextInputEvent::Blurred => self.commit_clip_speed_input(window, cx),
            ui::TextInputEvent::Cancelled => {
                self.reset_clip_speed_input(window, cx);
                window.focus(&self.focus_handle_for_menu(), cx);
            }
            ui::TextInputEvent::Changed => {}
        }
    }

    fn commit_clip_speed_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(menu), Some(input)) = (self.clip_speed, self.clip_speed_input.clone()) else {
            return;
        };
        if let Some(speed) = parse_clip_speed(input.read(cx).text()) {
            self.set_clip_timescale(menu.index, speed, window, cx);
        }
        self.reset_clip_speed_input(window, cx);
    }

    /// `FRAMEEVER_GPUI_AUTO_ADD_TRACK` (see `app_windows::drive_auto_sidebar`).
    pub(crate) fn auto_add_track(
        &mut self,
        spec: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_add_track(window, cx);
        let kind = match spec {
            "style" => TrackKind::Style,
            "image" => TrackKind::Image,
            "caption" => TrackKind::Caption,
            "keyboard" => TrackKind::Keyboard,
            "text" => TrackKind::Text,
            "mask" => TrackKind::Mask,
            "shape" => TrackKind::Shape,
            "audio" => TrackKind::Audio,
            "scene" => TrackKind::Scene,
            "3d" => TrackKind::ThreeD,
            _ => return,
        };
        self.add_track = None;
        if kind.supports_multiple() {
            self.add_track_kind(kind, window, cx);
        } else {
            self.toggle_track(kind, !self.tracks.is_active(kind), window, cx);
        }
        self.player_panel_hovered = true;
        cx.notify();
    }

    /// `FRAMEEVER_GPUI_AUTO_CLIP_MENU` (see `app_windows::drive_auto_sidebar`).
    pub(crate) fn auto_clip_menu(
        &mut self,
        spec: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (index, split) = match spec.split_once(':') {
            Some((index, flag)) => (index, flag == "split"),
            None => (spec, false),
        };
        let index = index.parse::<usize>().unwrap_or(0);
        if split {
            let total = self.timeline.total_duration;
            if self.edit(
                |timeline| edits::split_clip_segment(timeline, total * 0.4, Some(0)),
                window,
                cx,
            ) {
                self.note_edit("split", Some(TrackKind::Clip));
            }
        }
        let viewport = window.viewport_size();
        let Some(clip) = self.timeline.clips.get(index) else {
            return;
        };
        let viewport_width = f32::from(viewport.width);
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let mid = (clip.start + clip.end) / 2.;
        let x = timeline::content_left()
            + ((mid - self.view.transform.position) / secs_per_pixel) as f32;
        let origin = point(px(x), viewport.height - px(120.));
        self.set_selection(Some(Selection::single(TrackKind::Clip, index)), cx);
        self.open_clip_menu_at(index, origin, window, cx);
    }

    /// `onContextMenu` on a clip's `SegmentRoot` (`TL/ClipTrack.tsx`): select
    /// the clip unless it is already part of the selection, then open its
    /// menu at the pointer. Other tracks have no context menu, and split mode
    /// keeps every press for the cut.
    fn track_context_menu(
        &mut self,
        kind: TrackKind,
        lane: u32,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind != TrackKind::Clip || self.split_mode || self.transport.is_none() {
            return;
        }
        let viewport_width: f32 = window.viewport_size().width.into();
        let secs_per_pixel = self.secs_per_pixel(viewport_width);
        let x = self.content_x(f32::from(event.position.x));
        let hit = edits::hit_test(
            self.timeline.segments(kind),
            lane,
            x,
            self.view.transform.position,
            secs_per_pixel,
        );
        let (Hit::Body { index } | Hit::Handle { index, .. }) = hit else {
            return;
        };
        cx.stop_propagation();
        let already_selected = self.selection.as_ref().is_some_and(|selection| {
            selection.track == TrackKind::Clip && selection.indices.contains(&index)
        });
        if !already_selected {
            self.set_selection(Some(Selection::single(TrackKind::Clip, index)), cx);
        }
        self.open_clip_menu_at(index, event.position, window, cx);
    }

    fn set_clip_timescale(
        &mut self,
        index: usize,
        timescale: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        if !edits::set_clip_segment_timescale(timeline, index, timescale) {
            return;
        }
        self.project_changed(window, cx);
        self.note_edit("clip-speed", Some(TrackKind::Clip));
    }

    fn detach_clip_audio(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(summary) = self.summary() else {
            return;
        };
        let sources = [
            summary
                .has_microphone
                .then_some(frameever_project::RecordedAudioSource::Microphone),
            summary
                .has_system_audio
                .then_some(frameever_project::RecordedAudioSource::System),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let source_duration = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.segments.get(index))
            .and_then(|segment| {
                self.clip_display_durations
                    .get(segment.recording_clip as usize)
                    .copied()
            });
        self.clip_speed = None;
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        let added = edits::detach_clip_audio(timeline, index, &sources, source_duration);
        let Some(first) = added.first().copied() else {
            return;
        };
        self.tracks.audio = edits::used_lane_count(&timeline.audio_segments).max(self.tracks.audio);
        self.set_selection(Some(Selection::single(TrackKind::Audio, first)), cx);
        self.project_changed(window, cx);
        self.note_edit("detach-audio", Some(TrackKind::Audio));
    }

    pub(crate) fn set_clip_volume(
        &mut self,
        index: usize,
        volume: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        if !edits::set_clip_volume(timeline, index, volume) {
            return;
        }
        self.project_changed(window, cx);
        self.note_edit("clip-volume", Some(TrackKind::Clip));
    }

    fn set_clip_muted(
        &mut self,
        index: usize,
        muted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        if !edits::set_clip_muted(timeline, index, muted) {
            return;
        }
        self.project_changed(window, cx);
        self.note_edit("clip-mute", Some(TrackKind::Clip));
    }

    fn set_clip_speed_audio_mode(
        &mut self,
        index: usize,
        mode: ClipSpeedAudioMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        if !edits::set_clip_segment_speed_audio_mode(timeline, index, mode) {
            return;
        }
        self.project_changed(window, cx);
        self.note_edit("clip-speed-audio", Some(TrackKind::Clip));
    }

    fn set_clip_hide_cursor(
        &mut self,
        index: usize,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(timeline) = self.project.timeline.as_mut() else {
            return;
        };
        if !edits::set_clip_hide_cursor(timeline, index, hidden) {
            return;
        }
        self.project_changed(window, cx);
        self.note_edit("clip-hide-cursor", Some(TrackKind::Clip));
    }

    fn merge_clip(
        &mut self,
        index: usize,
        direction: edits::ClipMergeDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clip_speed = None;
        let mut merged = None;
        let changed = self.edit(
            |timeline| {
                merged = edits::merge_clip_segments(timeline, index, direction);
                merged.is_some()
            },
            window,
            cx,
        );
        if !changed {
            cx.notify();
            return;
        }
        if let Some(kept) = merged {
            self.set_selection(Some(Selection::single(TrackKind::Clip, kept)), cx);
        }
        self.note_edit("clip-merge", Some(TrackKind::Clip));
    }

    fn split_clip_at_playhead(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clip_speed = None;
        let time = self.view.preview_time.unwrap_or(self.playhead);
        if self.edit(
            |timeline| edits::split_clip_segment(timeline, time, Some(index)),
            window,
            cx,
        ) {
            self.set_selection(None, cx);
            self.note_edit("split", Some(TrackKind::Clip));
        }
        cx.notify();
    }

    fn delete_clip_side(
        &mut self,
        index: Option<usize>,
        side: edits::ClipSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clip_speed = None;
        let time = self.view.preview_time.unwrap_or(self.playhead);
        let cut_start = index
            .or_else(|| {
                self.timeline
                    .clips
                    .iter()
                    .position(|clip| time > clip.start && time < clip.end)
            })
            .and_then(|index| self.timeline.clips.get(index))
            .map(|clip| clip.start);
        if let Some(blocker) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| edits::clip_side_blocker(timeline, time, index, side))
        {
            self.show_notice(blocker.hint(), window, cx);
            return;
        }
        if self.edit(
            |timeline| edits::delete_clip_side(timeline, time, index, side),
            window,
            cx,
        ) {
            if side == edits::ClipSide::Left
                && let Some(start) = cut_start
            {
                self.seek_to_time(start, cx);
            }
            self.note_edit("clip-delete-side", Some(TrackKind::Clip));
        }
        cx.notify();
    }

    fn render_clip_speed_overlays(
        &self,
        model: &timeline::TimelineModel,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let lane_width = timeline::content_width(viewport_width);
        let secs_per_pixel = self.view.transform.secs_per_pixel(lane_width);
        let open = self.clip_speed.as_ref().map(|menu| menu.index);
        let hovered = match self.hovered_segment {
            Some((TrackKind::Clip, _, index)) => Some(index),
            _ => None,
        };
        let mut layer = div()
            .absolute()
            .left(px(timeline::TRACK_GUTTER))
            .right_0()
            .top_0()
            .bottom_0()
            .overflow_hidden();
        for (index, segment) in model.clips.iter().enumerate() {
            if !self
                .view
                .transform
                .segment_visible(segment.start, segment.end)
            {
                continue;
            }
            let active = open == Some(index);
            if !active && hovered != Some(index) {
                continue;
            }
            let x = ((segment.start - self.view.transform.position) / secs_per_pixel) as f32;
            let width = ((segment.end - segment.start) / secs_per_pixel) as f32;
            if width < 28. {
                continue;
            }
            // Trailing edge, clamped into view: the segment's label now runs
            // from its left edge and the trim handle owns the last 8px.
            let button_left = (x + width - 32.).min(lane_width - 32.).max(x + 6.);
            layer = layer.child(
                div()
                    .id(gpui::ElementId::NamedInteger(
                        "clip-settings".into(),
                        index as u64,
                    ))
                    .role(gpui::Role::Button)
                    .aria_label(t!("Clip options"))
                    .absolute()
                    .left(px(button_left))
                    .bottom(px(6.))
                    .size(px(22.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .tab_index(0)
                    .cursor_pointer()
                    .border_1()
                    .border_color(Hsla::from(self.theme.editor.line))
                    .bg(Hsla::from(self.theme.editor.card))
                    .when(active, |this| {
                        this.bg(Hsla::from(self.theme.editor.ctl_active))
                    })
                    .hover(|this| this.bg(Hsla::from(self.theme.editor.ctl_hover)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            this.open_clip_speed(index, event.position(), window, cx);
                        }),
                    )
                    .child(
                        svg()
                            .path("icons/settings.svg")
                            .size(px(14.))
                            .text_color(Hsla::from(self.theme.editor.text_2)),
                    ),
            );
        }
        layer.into_any_element()
    }

    fn render_clip_speed_popover(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let menu = self.clip_speed?;
        let theme = self.theme;
        let timeline = self.project.timeline.as_ref()?;
        let segment = timeline.segments.get(menu.index)?;
        let index = menu.index;
        let timescale = segment.timescale;
        let muted = edits::clip_is_muted(segment);
        let audio_mode = segment.speed_audio_mode.unwrap_or_default();
        let cursor_hidden = segment.hides_cursor();
        let voice_eq_summary = crate::editor_voice_eq::voice_eq_summary(segment);
        let has_microphone = self.summary().is_some_and(|summary| summary.has_microphone);
        let can_detach = !muted
            && segment.volume() > 0.0
            && self
                .summary()
                .is_some_and(|summary| summary.has_microphone || summary.has_system_audio);
        let normal_speed = (timescale - 1.0).abs() < f64::EPSILON;
        let title = match self.timeline.clips.get(index).map(|clip| &clip.detail) {
            Some(timeline::SegmentDetail::Clip { name, .. }) => name.clone(),
            _ => SharedString::from(crate::editor_clips::display_name(&timeline.segments, index)),
        };
        let duration = crate::editor_clips::format_clip_duration(segment.end - segment.start);
        let summary = if normal_speed {
            duration
        } else {
            format!("{duration} · {}", format_clip_speed(timescale))
        };
        let playhead = self.view.preview_time.unwrap_or(self.playhead);
        let can_split = self
            .timeline
            .clips
            .get(index)
            .is_some_and(|clip| playhead > clip.start && playhead < clip.end);
        let merge_previous = edits::clip_merge_blocker(
            &timeline.segments,
            index,
            edits::ClipMergeDirection::Previous,
        );
        let merge_next =
            edits::clip_merge_blocker(&timeline.segments, index, edits::ClipMergeDirection::Next);
        let can_delete = timeline.segments.len() > 1;
        let export_ready = self.project_ready();
        let side_blockers = [edits::ClipSide::Left, edits::ClipSide::Right].map(|side| {
            (
                side,
                edits::clip_side_blocker(timeline, playhead, Some(index), side),
            )
        });
        let rename_input = self
            .clips
            .rename_in_progress()
            .filter(|(editing, _)| *editing == index)
            .map(|(_, input)| input);
        let speed_input = self.clip_speed_input.clone();
        let audio_modes = [
            (ClipSpeedAudioMode::Mute, t!("Mute")),
            (ClipSpeedAudioMode::MaintainPitch, t!("Keep pitch")),
            (ClipSpeedAudioMode::MatchSpeed, t!("Match speed")),
        ];
        let chip = |id: SharedString, selected: bool, label: String| {
            div()
                .id(id)
                .role(gpui::Role::RadioButton)
                .aria_label(SharedString::from(label.clone()))
                .aria_toggled(if selected {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .flex_1()
                .rounded(px(6.))
                .px(px(6.))
                .py(px(4.))
                .text_size(px(11.5))
                .text_center()
                .whitespace_nowrap()
                .tab_index(0)
                .cursor_pointer()
                .bg(if selected {
                    Hsla::from(theme.editor.ctl_active)
                } else {
                    gpui::transparent_black()
                })
                .text_color(Hsla::from(if selected {
                    theme.editor.text_1
                } else {
                    theme.editor.text_2
                }))
                .hover(|this| this.text_color(Hsla::from(theme.editor.text_1)))
                .child(label)
        };
        let chip_row = || {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .p(px(2.))
        };
        let divider = || div().h(px(1.)).bg(Hsla::from(theme.editor.line));

        let mut card = div()
            .id("clip-speed-popover")
            .absolute()
            .left(menu.left)
            .w(px(CLIP_MENU_WIDTH))
            .max_h(match menu.anchor {
                ClipMenuAnchor::Above { bottom } => {
                    (window.viewport_size().height - bottom - px(12.)).max(px(120.))
                }
                ClipMenuAnchor::Below { top } => {
                    (window.viewport_size().height - top - px(12.)).max(px(120.))
                }
            })
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_color(Hsla::from(theme.editor.line))
            .bg(Hsla::from(theme.editor.card))
            .p(px(6.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );
        card = match menu.anchor {
            ClipMenuAnchor::Above { bottom } => card.bottom(bottom),
            ClipMenuAnchor::Below { top } => card.top(top),
        };

        let card = card
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .pt(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.editor.text_1))
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(Hsla::from(theme.editor.text_3))
                            .child(summary),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(clip_menu_section(&theme, t!("SPEED")))
                    .children(
                        CLIP_SPEED_PRESETS
                            .chunks(5)
                            .enumerate()
                            .map(|(row, speeds)| {
                                chip_row()
                                    .children(speeds.iter().map(|&speed| {
                                        let selected = (timescale - speed).abs() < 1e-6;
                                        chip(
                                            SharedString::from(format!("clip-speed-{speed}")),
                                            selected,
                                            format_clip_speed(speed),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.set_clip_timescale(index, speed, window, cx);
                                            this.reset_clip_speed_input(window, cx);
                                        }))
                                        .into_any_element()
                                    }))
                                    .when(row == 1, |this| {
                                        this.children(speed_input.as_ref().map(|input| {
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .px(px(6.))
                                                .child(
                                                    ui::TextInput::plain(
                                                        &theme,
                                                        "clip-speed-custom",
                                                        input,
                                                    )
                                                    .text_size(px(11.5)),
                                                )
                                                .into_any_element()
                                        }))
                                    })
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(clip_menu_section(&theme, t!("AUDIO")))
                    .child(self.slider_field_disabled(
                        t!("Volume"),
                        crate::editor_sidebar::SliderKey::ClipVolume(index),
                        "%",
                        muted,
                        cx,
                    ))
                    .child(
                        clip_menu_row(
                            &theme,
                            "clip-menu-detach-audio",
                            "icons/square-split-horizontal.svg",
                            t!("Detach audio"),
                            ClipMenuTrailing::None,
                            can_detach,
                            false,
                        )
                        .when(can_detach, |this| {
                            this.on_click(cx.listener(move |this, _, window, cx| {
                                this.detach_clip_audio(index, window, cx);
                            }))
                        }),
                    )
                    .child(if normal_speed {
                        clip_menu_toggle_row(
                            &theme,
                            "clip-menu-mute",
                            "icons/volume-x.svg",
                            t!("Mute clip"),
                            t!("Silence this clip's audio"),
                            muted,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_clip_muted(index, !muted, window, cx);
                        }))
                        .into_any_element()
                    } else {
                        chip_row()
                            .children(audio_modes.into_iter().map(|(mode, label)| {
                                let selected = audio_mode == mode
                                    || (mode == ClipSpeedAudioMode::Mute && muted);
                                chip(
                                    SharedString::from(format!("clip-speed-audio-{label}")),
                                    selected,
                                    label.to_string(),
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.set_clip_speed_audio_mode(index, mode, window, cx);
                                    },
                                ))
                            }))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(clip_menu_section(&theme, t!("CURSOR")))
                    .child(
                        clip_menu_toggle_row(
                            &theme,
                            "clip-menu-hide-cursor",
                            "icons/mouse-pointer-ban.svg",
                            t!("Hide cursor"),
                            t!("Fades out while this clip plays"),
                            cursor_hidden,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.set_clip_hide_cursor(index, !cursor_hidden, window, cx);
                            },
                        )),
                    ),
            )
            .children(has_microphone.then(|| {
                clip_menu_row(
                    &theme,
                    "clip-menu-voice-eq",
                    "icons/sliders-horizontal.svg",
                    t!("Voice EQ"),
                    ClipMenuTrailing::None,
                    true,
                    false,
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(Hsla::from(theme.editor.text_3))
                        .child(voice_eq_summary),
                )
                .child(
                    svg()
                        .path("icons/chevron-right.svg")
                        .size(px(14.))
                        .flex_none()
                        .text_color(Hsla::from(theme.editor.text_3)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.clip_speed = None;
                    this.open_clip_voice_eq(index, window, cx);
                }))
            }))
            .children(self.render_clip_menu_transition_row(index, menu.anchor, window, cx))
            .children(
                [(true, t!("Move clip up")), (false, t!("Move clip down"))]
                    .into_iter()
                    .map(|(up, label)| {
                        let enabled = if up {
                            index > 0
                        } else {
                            index + 1 < timeline.segments.len()
                        };
                        clip_menu_row(
                            &theme,
                            if up { "clip-up" } else { "clip-down" },
                            if up {
                                "icons/arrow-up.svg"
                            } else {
                                "icons/arrow-down.svg"
                            },
                            label,
                            ClipMenuTrailing::None,
                            enabled,
                            false,
                        )
                        .when(enabled, |row| {
                            row.on_click(cx.listener(move |this, _, window, cx| {
                                this.clip_speed = None;
                                let insertion = if up { index - 1 } else { index + 2 };
                                this.edit_project("clip-reorder", window, cx, |project| {
                                    project.timeline.as_mut().is_some_and(|timeline| {
                                        crate::editor_clips::move_clip(timeline, index, insertion)
                                    })
                                });
                            }))
                        })
                        .into_any_element()
                    }),
            )
            .child(divider())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        clip_menu_row(
                            &theme,
                            "clip-menu-split",
                            "icons/scissors.svg",
                            t!("Split at playhead"),
                            if can_split {
                                ClipMenuTrailing::Kbd("C")
                            } else {
                                ClipMenuTrailing::Hint(t!("Move the playhead into this clip"))
                            },
                            can_split,
                            false,
                        )
                        .when(can_split, |this| {
                            this.on_click(cx.listener(move |this, _, window, cx| {
                                this.split_clip_at_playhead(index, window, cx);
                            }))
                        }),
                    )
                    .child(
                        clip_menu_row(
                            &theme,
                            "clip-menu-merge-previous",
                            "icons/arrow-left-to-line.svg",
                            t!("Merge with previous clip"),
                            merge_previous.map_or(ClipMenuTrailing::None, |blocker| {
                                ClipMenuTrailing::Hint(blocker.hint())
                            }),
                            merge_previous.is_none(),
                            false,
                        )
                        .when(merge_previous.is_none(), |this| {
                            this.on_click(cx.listener(move |this, _, window, cx| {
                                this.merge_clip(
                                    index,
                                    edits::ClipMergeDirection::Previous,
                                    window,
                                    cx,
                                );
                            }))
                        }),
                    )
                    .child(
                        clip_menu_row(
                            &theme,
                            "clip-menu-merge-next",
                            "icons/arrow-right-to-line.svg",
                            t!("Merge with next clip"),
                            merge_next.map_or(ClipMenuTrailing::None, |blocker| {
                                ClipMenuTrailing::Hint(blocker.hint())
                            }),
                            merge_next.is_none(),
                            false,
                        )
                        .when(merge_next.is_none(), |this| {
                            this.on_click(cx.listener(move |this, _, window, cx| {
                                this.merge_clip(index, edits::ClipMergeDirection::Next, window, cx);
                            }))
                        }),
                    )
                    .child(match rename_input {
                        Some(input) => div()
                            .px(px(4.))
                            .py(px(2.))
                            .child(
                                ui::TextInput::plain(&theme, "clip-menu-rename", &input)
                                    .text_size(px(12.)),
                            )
                            .into_any_element(),
                        None => clip_menu_row(
                            &theme,
                            "clip-menu-rename-row",
                            "icons/pencil.svg",
                            t!("Rename clip"),
                            ClipMenuTrailing::None,
                            true,
                            false,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_clip_rename(index, window, cx);
                        }))
                        .into_any_element(),
                    })
                    .child(
                        clip_menu_row(
                            &theme,
                            "clip-menu-export",
                            "icons/download.svg",
                            t!("Export this clip…"),
                            ClipMenuTrailing::None,
                            export_ready,
                            false,
                        )
                        .when(export_ready, |this| {
                            this.on_click(cx.listener(move |this, _, window, cx| {
                                this.clip_speed = None;
                                this.open_clip_export(index, window, cx);
                            }))
                        }),
                    ),
            )
            .child(divider())
            .children(side_blockers.into_iter().map(|(side, blocker)| {
                let (id, label, key) = match side {
                    edits::ClipSide::Left => {
                        ("clip-menu-delete-left", t!("Delete before playhead"), "Q")
                    }
                    edits::ClipSide::Right => {
                        ("clip-menu-delete-right", t!("Delete after playhead"), "W")
                    }
                };
                clip_menu_row(
                    &theme,
                    id,
                    "icons/trash.svg",
                    label,
                    blocker.map_or(ClipMenuTrailing::Kbd(key), |blocker| {
                        ClipMenuTrailing::Hint(blocker.hint())
                    }),
                    blocker.is_none(),
                    true,
                )
                .when(blocker.is_none(), |this| {
                    this.on_click(cx.listener(move |this, _, window, cx| {
                        this.delete_clip_side(Some(index), side, window, cx);
                    }))
                })
            }))
            .child(
                clip_menu_row(
                    &theme,
                    "clip-menu-delete",
                    "icons/trash.svg",
                    t!("Delete clip"),
                    if can_delete {
                        ClipMenuTrailing::Kbd("backspace")
                    } else {
                        ClipMenuTrailing::Hint(t!("Can't delete the only clip"))
                    },
                    can_delete,
                    true,
                )
                .when(can_delete, |this| {
                    this.on_click(cx.listener(move |this, _, window, cx| {
                        this.clip_speed = None;
                        this.delete_clip(index, window, cx);
                        cx.notify();
                    }))
                }),
            );

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("clip-speed-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clip_speed = None;
                            cx.notify();
                        })),
                )
                .child(card)
                .into_any_element(),
        )
    }

    fn render_add_track_popover(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.add_track?;
        let theme = self.theme;
        let scene_available = self.scene_available();
        let audio_only = self.is_audio_only();
        let hint: SharedString = match menu.hovered {
            None => t!("Choose a track to add to your timeline.").into(),
            Some(kind) => {
                if kind == TrackKind::Scene && !scene_available {
                    kind.picker_unavailable().into()
                } else if kind == TrackKind::ThreeD && self.tracks.is_active(kind) {
                    // The 3D tile only shows and hides the lane; the shots on
                    // it survive either way.
                    t!("Hide the 3D track.").into()
                } else if !kind.supports_multiple() && self.tracks.is_active(kind) {
                    t!("Remove the {track} track.", track = kind.picker_label()).into()
                } else {
                    kind.picker_description().into()
                }
            }
        };
        let generation = menu.generation;
        let left = f32::from(menu.left);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("add-track-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.add_track = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("add-track-tray")
                        .absolute()
                        .left(menu.left)
                        .bottom(menu.bottom)
                        .occlude()
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(Hsla::from(theme.editor.line))
                        .bg(Hsla::from(theme.editor.card))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div().flex().flex_row().gap(px(4.)).p(px(6.)).children(
                                ADD_TRACK_OPTIONS
                                    .iter()
                                    .copied()
                                    .filter(|kind| !audio_only || kind.shown_in_audio_only())
                                    .enumerate()
                                    .map(|(index, kind)| {
                                        self.render_add_track_tile(
                                            index,
                                            kind,
                                            generation,
                                            scene_available,
                                            cx,
                                        )
                                    }),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(crate::theme::ROW_HEIGHT))
                                .px(px(12.))
                                .border_t_1()
                                .border_color(Hsla::from(theme.editor.line))
                                .text_size(px(11.))
                                .text_color(Hsla::from(theme.editor.text_2))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(hint),
                        )
                        .with_animation(
                            ("add-track-tray", generation),
                            Animation::new(ADD_TRACK_TRAY_ANIMATION),
                            move |tray, delta| {
                                let progress = add_track_tray_progress(delta);
                                tray.opacity(progress)
                                    .left(px(left - ADD_TRACK_TRAY_SLIDE * (1. - progress)))
                            },
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_add_track_tile(
        &self,
        index: usize,
        kind: TrackKind,
        generation: usize,
        scene_available: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let available = kind != TrackKind::Scene || scene_available;
        let active = !kind.supports_multiple() && self.tracks.is_active(kind);
        let count = if kind.supports_multiple() {
            self.tracks.count(kind)
        } else {
            0
        };
        let color = kind.color();
        let group = SharedString::from(format!("add-track-tile-{kind:?}"));
        let badge = |this: gpui::Div| {
            this.absolute()
                .top(px(-4.))
                .right(px(-4.))
                .flex()
                .items_center()
                .justify_center()
                .h(px(14.))
                .min_w(px(14.))
                .rounded_full()
                .border_2()
                .border_color(Hsla::from(theme.editor.card))
        };
        div()
            .id(SharedString::from(format!("add-track-{kind:?}")))
            .role(gpui::Role::Button)
            .aria_label(kind.picker_label())
            .group(group.clone())
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(64.))
            .flex_none()
            .pt(px(8.))
            .pb(px(6.))
            .rounded(px(8.))
            .when(!available, |this| this.opacity(0.45))
            .when(available, |this| {
                this.tab_index(0)
                    .cursor_pointer()
                    .hover(|this| this.bg(Hsla::from(theme.editor.ctl)))
                    .active(|this| this.bg(Hsla::from(theme.editor.ctl_hover)))
            })
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded(px(8.))
                            .bg(if available {
                                timeline::tile_bg(&theme, color)
                            } else {
                                Hsla::from(theme.editor.ctl)
                            })
                            .child(svg().path(kind.icon()).size(px(14.)).text_color(
                                if available {
                                    timeline::tile_fg(&theme, color)
                                } else {
                                    Hsla::from(theme.editor.text_3)
                                },
                            )),
                    )
                    .when(active, |this| {
                        this.child(
                            badge(div())
                                .w(px(14.))
                                .bg(Hsla::from(theme.foreground))
                                .child(
                                    svg()
                                        .path("icons/check.svg")
                                        .size(px(14.))
                                        .text_color(theme.background),
                                ),
                        )
                    })
                    .when(count > 0, |this| {
                        this.child(
                            badge(div())
                                .px(px(4.))
                                .bg(Hsla::from(theme.editor.text_1))
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(theme.editor.card))
                                .child(format!("{count}")),
                        )
                    }),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(if available {
                        theme.editor.text_2
                    } else {
                        theme.editor.text_3
                    }))
                    .when(available, |this| {
                        this.group_hover(group, |this| {
                            this.text_color(Hsla::from(theme.editor.text_1))
                        })
                    })
                    .child(kind.picker_label()),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let Some(menu) = this.add_track.as_mut() else {
                    return;
                };
                let next = if *hovered {
                    Some(kind)
                } else if menu.hovered == Some(kind) {
                    None
                } else {
                    menu.hovered
                };
                if menu.hovered != next {
                    menu.hovered = next;
                    cx.notify();
                }
            }))
            .when(available, |this| {
                this.on_click(cx.listener(move |this, _, window, cx| {
                    this.add_track = None;
                    if kind.supports_multiple() {
                        this.add_track_kind(kind, window, cx);
                    } else {
                        this.toggle_track(kind, !this.tracks.is_active(kind), window, cx);
                    }
                }))
            })
            .with_animation(
                ("add-track-tile", generation * 32 + index),
                Animation::new(ADD_TRACK_TRAY_ANIMATION),
                move |tile, delta| {
                    let progress = add_track_tile_progress(delta, index);
                    tile.opacity(progress.clamp(0., 1.))
                        .left(px(-ADD_TRACK_TILE_SLIDE * (1. - progress)))
                },
            )
            .into_any_element()
    }

    /// `PresetsDropdown.tsx`'s menu: `w-72 max-h-56` on the dropdown palette
    /// (`rounded-xl border-gray-3 bg-gray-1 shadow-s`), a scrollable row list,
    /// and a bordered footer with "Create new preset". Each row applies on
    /// click; its gear opens the five-item submenu.
    fn render_presets_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.presets_menu.as_ref()?;
        let theme = self.theme;
        let store = menu.store.clone();
        let submenu = menu.submenu;

        let mut rows: Vec<gpui::AnyElement> = vec![self.render_preset_row(
            PresetRow::Default,
            t!("Default").into(),
            store.default.is_none(),
            cx,
        )];
        if store.presets.is_empty() {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(32.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_3))
                    .child(t!("No saved presets"))
                    .into_any_element(),
            );
        } else {
            rows.extend(store.presets.iter().enumerate().map(|(index, entry)| {
                self.render_preset_row(
                    PresetRow::Saved(index),
                    SharedString::from(entry.name.clone()),
                    store.default == Some(index),
                    cx,
                )
            }));
        }

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("presets-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.end_look_preview(cx);
                            this.presets_menu = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .left(menu.origin.x)
                        .top(menu.origin.y)
                        .w(px(PRESETS_MENU_WIDTH))
                        .occlude()
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(Hsla::from(theme.editor.line))
                        .bg(Hsla::from(theme.editor.card))
                        .overflow_hidden()
                        .child(self.render_looks_gallery(menu, cx))
                        .child(
                            div()
                                .px(px(14.))
                                .pt(px(8.))
                                .text_size(px(12.))
                                .text_color(Hsla::from(theme.editor.text_2))
                                .child(t!("Your presets")),
                        )
                        .child(
                            div()
                                .id("presets-list")
                                .flex()
                                .flex_col()
                                .max_h(px(224.))
                                .min_h_0()
                                .p(px(6.))
                                .gap(px(2.))
                                .overflow_y_scroll()
                                .track_scroll(&menu.scroll)
                                .children(rows),
                        )
                        .child(
                            div()
                                .p(px(6.))
                                .border_t_1()
                                .border_color(Hsla::from(theme.editor.line))
                                .child(
                                    div()
                                        .id("preset-create")
                                        .role(gpui::Role::MenuItem)
                                        .aria_label(t!("Create new preset"))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .h(px(40.))
                                        .px(px(8.))
                                        .rounded(px(8.))
                                        .tab_index(0)
                                        .cursor_pointer()
                                        .hover(|this| this.bg(Hsla::from(theme.editor.ctl_hover)))
                                        .text_size(px(14.))
                                        .text_color(Hsla::from(theme.editor.text_1))
                                        .child(div().flex_1().child(t!("Create new preset")))
                                        .child(
                                            svg()
                                                .path("icons/circle-plus.svg")
                                                .size(px(16.))
                                                .text_color(Hsla::from(theme.editor.text_2)),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_preset_dialog(
                                                PresetDialog::Create { default: false },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                .children(submenu.map(|(row, at)| self.render_preset_submenu(row, at, cx)))
                .into_any_element(),
        )
    }

    /// One menu row: the name, the "Default" badge when it is what new
    /// recordings get, and the gear that opens the row's submenu. Clicking the
    /// row applies it.
    fn render_preset_row(
        &self,
        row: PresetRow,
        name: SharedString,
        is_default: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let key = match row {
            PresetRow::Default => "builtin".to_string(),
            PresetRow::Saved(index) => index.to_string(),
        };
        div()
            .id(SharedString::from(format!("preset-{key}")))
            .role(gpui::Role::MenuItem)
            .aria_label(name.clone())
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(8.))
            .h(px(40.))
            .px(px(8.))
            .rounded(px(8.))
            .tab_index(0)
            .cursor_pointer()
            .hover(|this| this.bg(Hsla::from(theme.editor.ctl_hover)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .text_color(Hsla::from(theme.editor.text_1))
                    .child(name),
            )
            .when(is_default, |this| {
                this.child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded_full()
                        .flex_none()
                        .text_size(px(11.))
                        .bg(Hsla::from(theme.editor.ctl))
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(t!("Default")),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("preset-gear-{key}")))
                    .role(gpui::Role::Button)
                    .aria_label(t!("Preset options"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(6.))
                    .flex_none()
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(|this| this.bg(Hsla::from(theme.editor.ctl_active)))
                    .child(
                        svg()
                            .path("icons/settings.svg")
                            .size(px(16.))
                            .text_color(Hsla::from(theme.editor.text_2)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            cx.stop_propagation();
                            let viewport = window.viewport_size();
                            if let Some(menu) = this.presets_menu.as_mut() {
                                menu.submenu = match menu.submenu {
                                    Some((open, _)) if open == row => None,
                                    _ => Some((
                                        row,
                                        preset_submenu_origin(
                                            menu.origin,
                                            event.position(),
                                            viewport,
                                        ),
                                    )),
                                };
                            }
                            cx.notify();
                        }),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| match row {
                PresetRow::Default => this.apply_default_preset(window, cx),
                PresetRow::Saved(index) => this.apply_preset_at(index, window, cx),
            }))
            .into_any_element()
    }

    /// The per-preset submenu (`w-52`): Apply, Save settings to preset, Set
    /// as default, Rename, Delete.
    fn render_preset_submenu(
        &self,
        row: PresetRow,
        at: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let menu_row = |id: SharedString, label: &'static str, danger: bool| {
            div()
                .id(id)
                .role(gpui::Role::MenuItem)
                .aria_label(label)
                .flex()
                .flex_row()
                .items_center()
                .h(px(32.))
                .px(px(8.))
                .rounded(px(6.))
                .tab_index(0)
                .cursor_pointer()
                .hover(move |this| this.bg(Hsla::from(theme.editor.ctl_hover)))
                .text_size(px(13.))
                .text_color(if danger {
                    Hsla::from(theme.danger_text)
                } else {
                    Hsla::from(theme.editor.text_1)
                })
                .child(label)
        };

        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(PRESET_SUBMENU_WIDTH))
            .occlude()
            .flex()
            .flex_col()
            .p(px(4.))
            .gap(px(2.))
            .rounded(px(12.))
            .border_1()
            .border_color(Hsla::from(theme.editor.line))
            .bg(Hsla::from(theme.editor.card))
            .child(
                menu_row("preset-apply".into(), t!("Apply"), false).on_click(cx.listener(
                    move |this, _, window, cx| match row {
                        PresetRow::Default => this.apply_default_preset(window, cx),
                        PresetRow::Saved(index) => this.apply_preset_at(index, window, cx),
                    },
                )),
            )
            .when(row == PresetRow::Default, |this| {
                this.child(
                    menu_row("preset-clear-default".into(), t!("Set as default"), false).on_click(
                        cx.listener(move |this, _, _window, cx| {
                            this.mutate_presets(cx, |store| store.clear_default());
                        }),
                    ),
                )
            })
            .when_some(
                match row {
                    PresetRow::Saved(index) => Some(index),
                    PresetRow::Default => None,
                },
                |this, index| {
                    this.child(
                        menu_row("preset-save".into(), t!("Save settings to preset"), false)
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                let config = crate::presets::preset_config(&this.project);
                                this.mutate_presets(cx, |store| store.save_to(index, config));
                            })),
                    )
                    .child(
                        menu_row("preset-default".into(), t!("Set as default"), false).on_click(
                            cx.listener(move |this, _, _window, cx| {
                                this.mutate_presets(cx, |store| store.set_default(index));
                            }),
                        ),
                    )
                    .child(
                        menu_row("preset-rename".into(), t!("Rename"), false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.open_preset_dialog(PresetDialog::Rename { index }, window, cx);
                            }),
                        ),
                    )
                    .child(
                        menu_row("preset-delete".into(), t!("Delete"), true).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_preset_dialog(PresetDialog::Delete { index }, window, cx);
                            },
                        )),
                    )
                },
            )
            .into_any_element()
    }

    /// The three preset dialogs, centred over a dimmed backdrop like the
    /// Solid `Dialog.Root`s in `Editor.tsx`.
    fn render_preset_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let dialog = self.preset_dialog?;
        let theme = self.theme;

        let mut style_body = None;
        let (title, primary, danger) = match dialog {
            PresetDialog::Style(style) => {
                let (title, primary, danger, body) = self.style_dialog_parts(style);
                style_body = Some(body);
                (title, primary, danger)
            }
            PresetDialog::Create { .. } => (t!("Create Preset"), t!("Create"), false),
            PresetDialog::Rename { .. } => (t!("Rename Preset"), t!("Rename"), false),
            PresetDialog::Delete { .. } => (t!("Delete Preset"), t!("Delete"), true),
        };

        let body: gpui::AnyElement = match dialog {
            PresetDialog::Style(_) => style_body.unwrap_or_else(|| div().into_any_element()),
            PresetDialog::Delete { index } => div()
                .text_size(px(14.))
                .text_color(Hsla::from(theme.editor.text_2))
                .child(SharedString::from(t!(
                    "Are you sure you want to delete \"{name}\"?",
                    name = crate::presets::PresetsStore::load()
                        .presets
                        .get(index)
                        .map(|entry| entry.name.clone())
                        .unwrap_or_default()
                )))
                .into_any_element(),
            PresetDialog::Create { default } => div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    ui::TextInput::plain(&theme, "preset-name", &self.preset_name_input)
                        .padding_x(px(12.))
                        .height(px(36.))
                        .radius(px(8.))
                        .text_size(px(14.)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.))
                                .text_color(Hsla::from(theme.editor.text_1))
                                .child(t!("Set as default")),
                        )
                        .child(
                            ui::Toggle::plain(&theme, "preset-default", default)
                                .on_click(cx.listener(move |this, _, _window, cx| {
                                    this.preset_dialog =
                                        Some(PresetDialog::Create { default: !default });
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ),
                )
                .into_any_element(),
            PresetDialog::Rename { .. } => div()
                .child(
                    ui::TextInput::plain(&theme, "preset-name", &self.preset_name_input)
                        .padding_x(px(12.))
                        .height(px(36.))
                        .radius(px(8.))
                        .text_size(px(14.)),
                )
                .into_any_element(),
        };

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("preset-dialog-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(gpui::hsla(0., 0., 0., 0.5))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.preset_dialog = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .w(px(400.))
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(Hsla::from(theme.editor.line))
                        .bg(Hsla::from(theme.editor.card))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(px(16.))
                                .py(px(12.))
                                .border_b_1()
                                .border_color(Hsla::from(theme.editor.line))
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(theme.editor.text_1))
                                .child(title),
                        )
                        .child(div().p(px(16.)).child(body))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.))
                                .px(px(16.))
                                .pb(px(16.))
                                .child(
                                    ui::Button::plain(
                                        &theme,
                                        "preset-cancel",
                                        ui::ButtonVariant::Gray,
                                        ui::ButtonSize::Md,
                                    )
                                    .label(t!("Cancel"))
                                    .on_click(cx.listener(
                                        |this, _, _window, cx| {
                                            this.preset_dialog = None;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    ui::Button::plain(
                                        &theme,
                                        "preset-confirm",
                                        if danger {
                                            ui::ButtonVariant::Destructive
                                        } else {
                                            ui::ButtonVariant::Blue
                                        },
                                        ui::ButtonSize::Md,
                                    )
                                    .label(primary)
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.commit_preset_dialog(window, cx);
                                        },
                                    )),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The colour picker popover: backdrop for click-away, the panel itself,
    /// and -- while a thumb is being dragged -- a window-wide capture layer,
    /// because gpui has no pointer capture and the drag would die the moment
    /// the pointer left the 240px field.
    fn render_color_picker_popover(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let snapshot = self.sidebar.color_picker?;
        let theme = self.theme;
        let dragging = self.sidebar.color_drag.is_some();

        let hex_field = ui::TextInput::plain(&theme, "picker-hex", &self.picker_hex)
            .width(px(96.))
            .padding_x(px(6.))
            .padding_y(px(6.))
            .height(px(30.))
            .radius(px(8.))
            .bg(Hsla::from(theme.editor.card))
            .border(Hsla::from(theme.editor.line_strong))
            .text_size(px(13.))
            .text_color(Hsla::from(theme.editor.text_1))
            .into_any_element();

        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("color-picker-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.close_color_picker(cx);
                        })),
                )
                .child(
                    ui::ColorPicker::new(&theme, snapshot)
                        .hex_field(hex_field)
                        .on_sv_down(cx.listener(
                            |this, event: &gpui::MouseDownEvent, window, cx| {
                                this.sidebar.color_drag =
                                    Some(crate::editor_sidebar::ColorPickerDrag::Field);
                                this.picker_pointer(event.position, window, cx);
                            },
                        ))
                        .on_hue_down(cx.listener(
                            |this, event: &gpui::MouseDownEvent, window, cx| {
                                this.sidebar.color_drag =
                                    Some(crate::editor_sidebar::ColorPickerDrag::Hue);
                                this.picker_pointer(event.position, window, cx);
                            },
                        )),
                )
                .children(dragging.then(|| {
                    ui::Slider::drag_layer(
                        "color-picker-drag",
                        cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                            this.picker_pointer(event.position, window, cx);
                        }),
                        cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                            this.sidebar.color_drag = None;
                            cx.notify();
                        }),
                    )
                }))
                .into_any_element(),
        )
    }

    /// The header row: title block on the left, action cluster on the right.
    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let name_focused = self.name_input.read(cx).focus_handle().is_focused(window);
        let has_captions = self.project.captions.as_ref().is_some_and(|captions| {
            captions
                .segments
                .iter()
                .any(|segment| !segment.words.is_empty())
        });
        let compact = compact_header_controls(
            f32::from(window.viewport_size().width),
            cfg!(target_os = "windows"),
            has_captions,
        );

        let name_group = div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .flex_shrink(1.)
            .when(cfg!(target_os = "windows"), |group| group.occlude())
            .child(
                div()
                    .min_w_0()
                    .max_w(px(220.))
                    .overflow_hidden()
                    .border_b_1()
                    .border_color(if name_focused {
                        Hsla::from(theme.editor.line_strong)
                    } else {
                        gpui::transparent_black()
                    })
                    .child(
                        ui::TextInput::bare(&theme, "editor-name", &self.name_input)
                            .fit_content()
                            .padding_x(px(1.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.editor.text_1)),
                    ),
            )
            .child(crate::editor_chrome::project_extension_suffix(&theme));
        let file_group = crate::editor_chrome::title_bar_group()
            .child(
                ui::EditorButton::plain(&theme, "open-recording-bundle")
                    .left_icon("icons/folder.svg")
                    .tooltip(&theme, t!("Open recording bundle"))
                    .disabled(!self.visual_ready())
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.open_recording_bundle(cx);
                    })),
            )
            .child(
                ui::EditorButton::plain(&theme, "delete-recording")
                    .left_icon("icons/trash.svg")
                    .tooltip(&theme, t!("Delete recording"))
                    .disabled(!self.visual_ready())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.delete_recording(window, cx);
                    })),
            )
            .child(
                ui::EditorButton::plain(&theme, "clear-input-record")
                    .left_icon("icons/eraser.svg")
                    .tooltip(&theme, t!("Clear input record"))
                    .disabled(!self.visual_ready() || !self.has_input_record())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.clear_input_record_clicked(window, cx);
                    })),
            );
        let actions = crate::editor_chrome::title_bar_group()
            .child(self.history_button("editor-undo", "icons/undo-2.svg", true, cx))
            .child(self.history_button("editor-redo", "icons/redo-2.svg", false, cx))
            .child(self.header_divider())
            .child(
                ui::EditorButton::plain(&theme, "presets")
                    .left_icon("icons/wand-sparkles.svg")
                    .when(!compact, |button| button.label(t!("Presets")))
                    .tooltip(&theme, t!("Presets"))
                    .disabled(!self.project_ready())
                    .right_icon("icons/chevron-down.svg")
                    .pressed(self.presets_menu.is_some())
                    .on_open(cx.listener(|this, bounds: &Bounds<Pixels>, window, cx| {
                        this.open_presets_menu(bounds.bottom_left(), window, cx);
                    })),
            )
            .child(self.render_export_button(cx))
            .relative()
            .children((!self.visual_ready()).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            }));

        crate::editor_chrome::title_bar(
            theme,
            window,
            compact,
            vec![name_group.into_any_element(), file_group.into_any_element()],
            actions.into_any_element(),
        )
    }

    fn header_divider(&self) -> impl IntoElement {
        crate::editor_chrome::title_bar_divider(&self.theme)
    }

    fn render_export_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        crate::editor_chrome::primary_button(
            &self.theme,
            "editor-export",
            Some("icons/upload.svg"),
            t!("Export"),
            self.project_ready() && !self.blank_start_shown(),
        )
        .accessibility_id("export")
        .when(
            self.project_ready() && !self.blank_start_shown(),
            |button| {
                button.on_click(cx.listener(|this, _, window, cx| {
                    if this.project_ready() && !this.blank_start_shown() {
                        this.open_export(window, cx);
                    }
                }))
            },
        )
    }

    // -- Player --------------------------------------------------------------

    /// `PlayerContent`: one surface -- the actions toolbar, the stage, and the
    /// transport, with no rule between them.
    fn render_player(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel_bounds = self.player_panel_bounds.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                gpui::canvas(
                    move |bounds, _, _| panel_bounds.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                self.toolbar.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(PLAYER_TOOLBAR_HEIGHT)),
                ),
            )
            .child(self.render_preview_canvas(cx, true))
            .children(self.render_blank_start_layer(cx))
            .child(
                self.transport_controls
                    .clone()
                    .cached(StyleRefinement::default().w_full().h(px(PLAYER_BAR_HEIGHT))),
            )
            .children(self.render_notice())
    }

    /// The transient line, floating over the bottom of the player card.
    fn render_notice(&self) -> Option<gpui::AnyElement> {
        let notice = self.notice.as_ref()?;
        let theme = self.theme;
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(PLAYER_BAR_HEIGHT + 10.))
                .flex()
                .flex_row()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .h(px(crate::theme::CONTROL_HEIGHT))
                        .rounded(px(9.))
                        .bg(Hsla::from(theme.editor.card_2))
                        .border_1()
                        .border_color(Hsla::from(theme.editor.line_strong))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Hsla::from(theme.editor.text_1))
                        .child(
                            svg()
                                .path("icons/info.svg")
                                .size(px(14.))
                                .flex_none()
                                .text_color(Hsla::from(theme.editor.text_3)),
                        )
                        .child(notice.message.clone()),
                )
                .into_any_element(),
        )
    }

    fn render_preparing_sidebar(&self, animated: bool) -> gpui::AnyElement {
        let theme = self.theme;
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(self.card_line())
            .bg(self.panel_bg())
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .h(px(44.))
                    .flex_none()
                    .children(
                        crate::editor_sidebar::SidebarTab::ALL
                            .into_iter()
                            .map(|tab| {
                                div()
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .opacity(0.45)
                                    .child(
                                        svg()
                                            .path(tab.icon())
                                            .size(px(16.))
                                            .text_color(Hsla::from(theme.editor.text_2)),
                                    )
                            }),
                    ),
            )
            .child(loading::sidebar(&theme, animated))
            .into_any_element()
    }

    /// The player's top row: the stage's own triggers on the left, the
    /// preview-resolution control on the right.
    fn render_player_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let player_width = {
            let viewport_width = f32::from(window.viewport_size().width);
            editor_player_width(viewport_width, self.sidebar_width(viewport_width))
        };
        let narrow = toolbar_is_compact(player_width);
        let toolbar = div()
            .w_full()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(if narrow { 4. } else { 8. }))
            .px(px(12.))
            .flex_none()
            .overflow_hidden();
        if self.shows_audio_card() {
            return toolbar;
        }
        toolbar.child(self.render_player_actions(narrow, cx)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_none()
                .gap(px(if narrow { 2. } else { 8. }))
                .child(
                    self.render_enhance_controls(
                        player_width >= ENHANCE_LABELS_MIN_PLAYER_WIDTH,
                        cx,
                    ),
                )
                .child(
                    ui::EditorButton::plain(&theme, "full-screen-preview")
                        .left_icon("icons/maximize.svg")
                        .tooltip(&theme, t!("Full-screen preview"))
                        .disabled(!self.project_ready())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_full_screen_preview(window, cx);
                        })),
                )
                .children((!narrow).then(|| {
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(t!("Preview"))
                }))
                .child(self.render_preview_quality(cx)),
        )
    }

    fn render_enhance_controls(&self, labels: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let ready = self.project_ready();
        let enhanced = self.project.enhance_quality;
        let can_compare = ready && !self.playing;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(
                ui::EditorButton::plain(&theme, "enhance-quality")
                    .text(&theme)
                    .left_icon("icons/wand-sparkles.svg")
                    .when(labels, |button| button.label(t!("Enhance")))
                    .tooltip(
                        &theme,
                        if labels {
                            t!("Show the paused frame enhanced")
                        } else {
                            t!("Enhance")
                        },
                    )
                    .disabled(!ready)
                    .pressed(enhanced)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_enhance_quality(window, cx);
                    })),
            )
            .children(enhanced.then(|| {
                div()
                    .id("compare-hold")
                    .when(can_compare, |this| {
                        this.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                this.set_preview_comparing(true, cx);
                            }),
                        )
                    })
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.set_preview_comparing(false, cx);
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.set_preview_comparing(false, cx);
                        }),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "compare-original")
                            .text(&theme)
                            .left_icon("icons/columns-2.svg")
                            .when(labels, |button| button.label(t!("Compare")))
                            .tooltip(
                                &theme,
                                if labels {
                                    t!("Hold to see the original")
                                } else {
                                    t!("Compare (hold)")
                                },
                            )
                            .disabled(!can_compare)
                            .pressed(self.preview_comparing),
                    )
            }))
    }

    /// The toolbar's left cluster.
    fn render_player_actions(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(
                ui::EditorButton::plain(&theme, "aspect-ratio")
                    .text(&theme)
                    .left_icon("icons/ratio.svg")
                    .when(!narrow, |button| {
                        button.label(Self::aspect_ratio_label(
                            self.preparing_seed
                                .as_ref()
                                .map_or(&self.project, |seed| &seed.project)
                                .aspect_ratio
                                .as_ref(),
                        ))
                    })
                    .tooltip(&theme, t!("Aspect Ratio"))
                    .disabled(!self.project_ready())
                    .pressed(
                        self.toolbar_menu
                            .as_ref()
                            .is_some_and(|menu| menu.kind == ToolbarMenu::AspectRatio),
                    )
                    .on_open(cx.listener(|this, bounds: &Bounds<Pixels>, window, cx| {
                        this.open_toolbar_menu(ToolbarMenu::AspectRatio, *bounds, window, cx);
                    })),
            )
            // `EditorButton tooltipText="Crop Video"` (`Player.tsx:293-299`)
            // -> `cropDialogHandler`.
            .when(!self.is_audio_only(), |actions| {
                actions.child(
                    ui::EditorButton::plain(&theme, "crop")
                        .text(&theme)
                        .left_icon("icons/crop.svg")
                        .when(!narrow, |button| button.label(t!("Crop")))
                        .tooltip(&theme, t!("Crop Video"))
                        .disabled(!self.project_ready())
                        .pressed(self.crop.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_crop(window, cx);
                        })),
                )
            })
            .child(
                ui::EditorButton::plain(&theme, "snapshot")
                    .text(&theme)
                    .left_icon("icons/image.svg")
                    .right_icon("icons/chevron-down.svg")
                    .when(!narrow, |button| button.label(t!("Snapshot")))
                    .tooltip(&theme, t!("Snapshot"))
                    .disabled(!self.project_ready())
                    .pressed(
                        self.toolbar_menu
                            .as_ref()
                            .is_some_and(|menu| menu.kind == ToolbarMenu::Snapshot),
                    )
                    .on_open(cx.listener(|this, bounds: &Bounds<Pixels>, window, cx| {
                        this.open_toolbar_menu(ToolbarMenu::Snapshot, *bounds, window, cx);
                    })),
            )
            .child(self.render_shape_tool_button(narrow, cx))
    }

    /// The preview-resolution control: a segmented `Full | Half | Quarter`.
    fn render_preview_quality(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let editor = theme.editor;
        let qualities: Vec<crate::store::EditorPreviewQuality> =
            crate::store::EditorPreviewQuality::ALL
                .iter()
                .rev()
                .copied()
                .collect();
        let selected_bg = if theme.is_dark() {
            gpui::hsla(0., 0., 1., 0.12)
        } else {
            Hsla::from(editor.card)
        };
        div()
            .id("preview-quality")
            .flex()
            .flex_row()
            .flex_none()
            .p(px(2.))
            .rounded(px(8.))
            .bg(Hsla::from(editor.ctl))
            .children(qualities.iter().enumerate().map(|(index, quality)| {
                let quality = *quality;
                let selected = quality == self.preview_quality;
                div()
                    .id(gpui::ElementId::NamedInteger(
                        "preview-quality-item".into(),
                        index as u64,
                    ))
                    .role(gpui::Role::RadioButton)
                    .aria_label(quality.label())
                    .aria_toggled(if selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(24.))
                    .min_w(px(24.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .map(|this| {
                        if selected {
                            this.bg(selected_bg).text_color(Hsla::from(editor.text_1))
                        } else {
                            this.text_color(Hsla::from(editor.text_2))
                                .tab_index(0)
                                .cursor_pointer()
                                .hover(|style| style.bg(Hsla::from(editor.ctl_hover)))
                        }
                    })
                    .child(quality.label())
                    .when(self.project_ready(), |button| {
                        button.on_click(cx.listener(move |this, _, _window, cx| {
                            this.set_preview_quality(quality, cx);
                        }))
                    })
            }))
    }

    fn toggle_full_screen_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visual_ready() {
            return;
        }
        self.set_preview_comparing(false, cx);
        self.full_screen_preview = !self.full_screen_preview;
        if self.full_screen_preview != window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// `PreviewCanvas` (`Player.tsx:605-648`): the stage, with the frame
    /// centred inside it at its letterboxed size.
    ///
    /// On macOS the frame stays on the GPU end to end: the renderer blits into
    /// a BGRA IOSurface-backed CVPixelBuffer and gpui paints it directly via
    /// `paint_surface` -- the camera preview does the same through
    /// `paint_surface_fitted`. Elsewhere the picture arrives as a CPU
    /// `RenderedFrame`, gets un-padded and BGRA-swapped once, and goes through
    /// the sprite atlas.
    fn render_preview_canvas(&self, cx: &mut Context<Self>, overlay: bool) -> impl IntoElement {
        let theme = self.theme;
        let audio_card = self.shows_audio_card();
        let body = match (&self.state, self.latest_frame.is_some()) {
            (LoadState::Failed(message), _) => self.render_error_state(message).into_any_element(),
            _ if audio_card => self.render_audio_card(cx),
            (_, true) => loading::reveal(
                "editor-preview-ready",
                self.preview
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
                loading::preview(&theme, false),
            ),
            (_, false) => loading::preview(&theme, true),
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(Hsla::from(theme.editor.card))
            .child(body)
            // `CanvasElementsOverlay` + `SnapGuidesOverlay`
            // (`Player.tsx:636-643`), both mounted inside the letterbox
            // wrapper and only while a frame exists.
            .children(if overlay && self.project_ready() && !audio_card {
                self.render_canvas_overlay(cx)
            } else {
                None
            })
    }

    /// `EditorErrorScreen` -- what a bundle that will not open shows instead of
    /// the canvas.
    fn render_error_state(&self, message: &str) -> impl IntoElement {
        let theme = self.theme;
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .p(px(32.))
            .child(
                svg()
                    .path("icons/triangle-alert.svg")
                    .size(px(32.))
                    .text_color(Hsla::from(theme.danger_text)),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(theme.editor.text_1))
                    .child(t!("This recording could not be opened")),
            )
            .child(
                div()
                    .max_w(px(520.))
                    .text_size(px(13.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(SharedString::from(message.to_string())),
            )
            .child(
                div()
                    .max_w(px(520.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_3))
                    .child(SharedString::from(self.project_path.display().to_string())),
            )
    }

    /// One of the transport's two zoom glyphs. `factor` is the multiplier the
    /// source applies to `transform.zoom`, anchored on `playbackTime`.
    fn zoom_button(
        &self,
        id: &'static str,
        icon: &'static str,
        factor: f64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let (label, key) = if factor > 1. {
            (t!("Zoom out"), "-")
        } else {
            (t!("Zoom in"), "+")
        };
        let modifier = if cfg!(target_os = "macos") {
            "meta"
        } else {
            "ctrl"
        };
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .group(SharedString::from(format!("{id}-group")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .flex_none()
            .rounded(px(7.))
            .tab_index(0)
            .cursor_pointer()
            .hover(|this| this.bg(Hsla::from(theme.editor.ctl_hover)))
            .active(|this| this.bg(Hsla::from(theme.editor.ctl_active)))
            .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
            .tooltip(move |_window, cx| {
                ui::Tooltip::new(&theme, label)
                    .keys([modifier, key])
                    .view(cx)
            })
            .child(
                svg()
                    .path(icon)
                    .size(px(16.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .group_hover(SharedString::from(format!("{id}-group")), move |style| {
                        style.text_color(Hsla::from(theme.editor.text_1))
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let origin = this.playhead;
                this.zoom_by(factor, origin, cx);
                window.refresh();
            }))
    }

    /// The zoom slider's pointer maths, shared by the press and the drag.
    fn apply_zoom_slider(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(fraction) = ui::slider_value_at(&self.zoom_slider_track, position, 0., 1., 0.001)
        else {
            return;
        };
        let total = self.total_duration();
        let origin = self.playhead;
        self.view.transform.apply_slider(fraction, origin, total);
        self.note_transform("slider", Some(origin));
        cx.notify();
    }

    /// The player's transport bar: the clock on the left, the transport cluster
    /// centred across the row, split and zoom on the right.
    fn render_transport(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.transport_drawn.set(Some(self.transport_clock()));
        let theme = self.theme;
        let editor = theme.editor;
        let player_width = {
            let viewport_width = f32::from(window.viewport_size().width);
            editor_player_width(viewport_width, self.sidebar_width(viewport_width))
        };
        let compact = player_width < 760.;
        let narrow = player_width < 620.;
        let total = self.total_duration();
        // `Math.max(editorState.previewTime ?? editorState.playbackTime, 0)`
        // (`Player.tsx:359-365`) -- the clock reads the *hover* time when there
        // is one, which is what makes it a readout for the ghost playhead.
        let current = self.view.preview_time.unwrap_or(self.playhead).max(0.0);
        let live = self.transport.is_some() || self.preparing_controls_ready();
        // `{!editorState.playing || isAtEnd() ? <IconCapPlay/> :
        // <IconCapPause/>}` (`Player.tsx:388-392`).
        let icon = if !self.playing || self.is_at_end() {
            "icons/play.svg"
        } else {
            "icons/pause.svg"
        };

        let skip = |id: &'static str,
                    name: &'static str,
                    glyph: &'static str,
                    handler: ui::ClickHandler| {
            div()
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(name)
                .accessibility_id(id)
                .tab_index(0)
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .when(live, |this| {
                    this.tab_index(0)
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.7))
                })
                .child(
                    svg()
                        .path(glyph)
                        .size(px(14.))
                        .text_color(Hsla::from(editor.text_2)),
                )
                .on_click(handler)
        };

        div()
            .relative()
            .w_full()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(14.))
            .flex_none()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_none()
                    .text_size(px(13.))
                    .when(narrow, |clock| clock.text_size(px(12.)))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(editor.text_1))
                            .child(timeline::format_time(current)),
                    )
                    .children((!narrow).then(|| {
                        div()
                            .text_color(Hsla::from(editor.text_3))
                            .child(SharedString::from(format!(
                                " / {}",
                                if total > 0.0 {
                                    timeline::format_time(total)
                                } else {
                                    "--:--".into()
                                }
                            )))
                    })),
            )
            .child(
                div()
                    .when(!compact, |group| group.absolute().inset_0())
                    .when(compact, |group| group.flex_shrink_0())
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(14.))
                            .when(!live, |this| this.opacity(0.5))
                            .child(skip(
                                "transport-prev",
                                t!("Go to start"),
                                "icons/skip-back.svg",
                                Box::new(
                                    cx.listener(|this, _, _window, cx| this.jump_to_start(cx)),
                                ),
                            ))
                            .child(
                                div()
                                    .id("transport-play-tooltip")
                                    .flex()
                                    .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                                    .tooltip(move |_window, cx| {
                                        ui::Tooltip::new(&theme, t!("Play/Pause video"))
                                            .keys(["Space"])
                                            .view(cx)
                                    })
                                    .child(
                                        ui::IconButton::new(
                                            "transport-play",
                                            icon,
                                            if icon == "icons/play.svg" {
                                                t!("Play")
                                            } else {
                                                t!("Pause")
                                            },
                                        )
                                        .accessibility_id("play")
                                        .size(px(32.))
                                        .icon_size(px(14.))
                                        .color(Hsla::from(editor.card))
                                        .filled(Hsla::from(editor.text_1), None)
                                        .disabled(!live)
                                        .hover_bg(Hsla::from(crate::theme::mix(
                                            editor.text_1,
                                            editor.card,
                                            0.15,
                                        )))
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.toggle_play(window, cx);
                                            }),
                                        ),
                                    ),
                            )
                            .child(skip(
                                "transport-next",
                                t!("Go to end"),
                                "icons/skip-forward.svg",
                                Box::new(cx.listener(|this, _, _window, cx| this.jump_to_end(cx))),
                            )),
                    ),
            )
            .child(div().flex_none().child(self.render_preview_speed(cx)))
    }

    fn render_timeline_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let editor = theme.editor;
        let total = self.total_duration();
        let compact = false;
        div()
            .h(px(36.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(8.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .gap(px(2.))
                    .items_center()
                    .child(
                        div()
                            .id("transport-split-tooltip")
                            .tooltip_show_delay(crate::ui::TOOLTIP_SHOW_DELAY)
                            .tooltip(move |_, cx| {
                                ui::Tooltip::new(
                                    &theme,
                                    t!("Click a segment to split. Esc to finish."),
                                )
                                .keys(["S"])
                                .view(cx)
                            })
                            .child(
                                ui::Button::plain(
                                    &theme,
                                    "transport-split",
                                    if self.split_mode {
                                        ui::ButtonVariant::Outline
                                    } else {
                                        ui::ButtonVariant::Gray
                                    },
                                    ui::ButtonSize::Sm,
                                )
                                .icon("icons/scissors.svg")
                                .label(if self.split_mode {
                                    t!("Done splitting")
                                } else {
                                    t!("Split")
                                })
                                .radius(px(7.))
                                .disabled(!self.project_ready() || self.blank_start_shown())
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.toggle_split_mode(cx);
                                        window.refresh();
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .id("timeline-delete-tooltip")
                            .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                            .tooltip(move |_, cx| {
                                ui::Tooltip::new(&theme, t!("Delete"))
                                    .keys(["Delete"])
                                    .view(cx)
                            })
                            .child(
                                ui::IconButton::new(
                                    "timeline-delete",
                                    "icons/trash.svg",
                                    t!("Delete"),
                                )
                                .size(px(28.))
                                .icon_size(px(16.))
                                .color(theme.muted_foreground.into())
                                .disabled(self.selection().is_none())
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.delete_selection(window, cx),
                                )),
                            ),
                    )
                    .child(self.header_divider())
                    .child(
                        ui::EditorButton::plain(&theme, "timeline-add-track")
                            .left_icon("icons/plus.svg")
                            .label(t!("Add track"))
                            .disabled(!self.project_ready())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_add_track(window, cx)),
                            ),
                    )
                    .child(self.render_chapter_marks_button(cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_none()
                    .gap(px(2.))
                    .items_center()
                    .child(self.zoom_button("transport-zoom-out", "icons/zoom-out.svg", 1.1, cx))
                    // `Slider class="w-24" minValue={0} maxValue={1}
                    // step={0.001}`. Fully left is fully zoomed *out* -- the
                    // value is `1 - zoom / zoomOutLimit()`.
                    .children((!compact).then(|| {
                        div()
                            .id("timeline-zoom-keys")
                            .tab_index(0)
                            .focus_visible(|style| style.bg(theme.selection))
                            .on_key_down(cx.listener(
                                |this, event: &gpui::KeyDownEvent, window, cx| {
                                    let total = this.total_duration();
                                    if let Some(value) = ui::keyboard_slider_value(
                                        event.keystroke.key.as_str(),
                                        this.view.transform.slider_fraction(total),
                                        0.,
                                        1.,
                                        0.01,
                                    ) {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                        this.view.transform.apply_slider(
                                            value,
                                            this.playhead,
                                            total,
                                        );
                                        this.note_transform("keyboard", Some(this.playhead));
                                        cx.notify();
                                    }
                                },
                            ))
                            .child(
                                ui::Slider::new(
                                    "timeline-zoom",
                                    self.view.transform.slider_fraction(total),
                                    self.zoom_slider_track.clone(),
                                )
                                .row_width(px(72.))
                                .row_height(px(20.))
                                .track(px(3.), Hsla::from(editor.ctl_active))
                                .fill(Hsla::from(editor.accent))
                                .thumb(
                                    px(12.),
                                    Hsla::from(editor.thumb),
                                    Some(gpui::hsla(0., 0., 0., 0.12)),
                                )
                                .on_drag_start(cx.listener(
                                    |this, event: &MouseDownEvent, window, cx| {
                                        this.zoom_slider_drag = true;
                                        this.apply_zoom_slider(event.position, window, cx);
                                    },
                                )),
                            )
                    }))
                    .child(self.zoom_button(
                        "transport-zoom-in",
                        "icons/zoom-in.svg",
                        1. / 1.1,
                        cx,
                    )),
            )
    }

    fn render_preview_speed(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let editor = theme.editor;
        let enabled = self.visual_ready();
        let open = self
            .toolbar_menu
            .as_ref()
            .is_some_and(|menu| menu.kind == ToolbarMenu::PreviewSpeed);
        let on = open || !self.preview_speed.is_normal();
        let trigger = div()
            .id("transport-speed")
            .role(gpui::Role::ComboBox)
            .aria_label(t!("Preview speed"))
            .aria_value(SharedString::from(self.preview_speed.label()))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(PREVIEW_SPEED_BUTTON_WIDTH))
            .h(px(24.))
            .rounded(px(7.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .map(|this| {
                if on {
                    this.bg(Hsla::from(theme.selection))
                        .text_color(Hsla::from(theme.foreground))
                } else {
                    this.text_color(Hsla::from(editor.text_2))
                }
            })
            .when(!enabled, |this| this.opacity(0.45))
            .when(enabled && !open, |this| {
                this.cursor_pointer()
                    .hover(move |style| style.text_color(Hsla::from(theme.foreground)))
            })
            .when(!open, |this| {
                this.tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                    .tooltip(move |_window, cx| {
                        ui::Tooltip::new(&theme, t!("Preview speed"))
                            .keys(["<", ">"])
                            .view(cx)
                    })
            })
            .child(self.preview_speed.label());
        if enabled {
            ui::Menu::trigger(
                trigger,
                cx.listener(|this, bounds: &Bounds<Pixels>, window, cx| {
                    this.open_toolbar_menu(ToolbarMenu::PreviewSpeed, *bounds, window, cx);
                }),
            )
        } else {
            trigger
        }
    }

    // -- Timeline ------------------------------------------------------------

    fn render_timeline(
        &mut self,
        viewport_width: f32,
        _viewport_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        self.timeline.waveform_paths.sweep();
        self.timeline_rows_key
            .set(Some(timeline_rows_key(self.view)));
        if !self.project_ready() {
            if self
                .preparing_presentation
                .as_ref()
                .and_then(|presentation| presentation.progress.total_duration)
                .is_none()
            {
                return loading::timeline(&theme, !matches!(self.state, LoadState::Failed(_)));
            }
            return div()
                .size_full()
                .child(timeline::render_preparing_timeline(
                    &theme,
                    &self.timeline,
                    self.view,
                    viewport_width,
                    self.preparing_presentation
                        .as_ref()
                        .map(|presentation| &presentation.progress),
                ))
                .when(self.preparing_controls_ready(), |timeline| {
                    timeline.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            let time = this.time_at(f32::from(event.position.x), viewport_width);
                            this.seek_to_time(time, cx);
                            cx.stop_propagation();
                        }),
                    )
                })
                .into_any_element();
        }
        let live = self.transport.is_some() && !self.blank_start_shown();

        // The card itself is the root shell's; this is its inside, at the
        // brief's `10px 12px 12px` less the hairline the card already draws.
        timeline_layer()
            .child(
                div()
                    .id("timeline-container")
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(timeline::TIMELINE_HEADER_GAP))
                    .h_full()
                    .overflow_hidden()
                    // The container's own `onMouseDown` -- a press
                    // anywhere in the timeline seeks to that point when it
                    // is released (`TL/index.tsx:1155-1169`). The ruler's
                    // dedicated surface below sits on top of it and takes
                    // precedence, exactly as its `z-40` does.
                    .when(live, |this| {
                        this.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                this.timeline_mouse_down(event, false, window, cx);
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                                this.timeline_mouse_up(cx)
                            }),
                        )
                    })
                    // `onMouseMove` -> `previewTime` (`:1170-1184`).
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.timeline_hover(f32::from(event.position.x), window, cx);
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                        if !*hovered {
                            this.timeline_hover_leave(window, cx);
                        }
                    }))
                    // `onWheel` (`:1189-1207`) and the pinch the webview
                    // would have delivered as `ctrl+wheel`.
                    .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, window, cx| {
                        this.timeline_wheel(event, window, cx);
                    }))
                    .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, window, cx| {
                        this.timeline_pinch(event, window, cx);
                    }))
                    .child(self.render_timeline_header(viewport_width, live, cx))
                    .children(
                        (!self.blank_start_shown())
                            .then(|| self.render_timeline_body(viewport_width, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_timeline_overlay(
        &mut self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let content_width = timeline::content_width(viewport_width);
        let live = self.transport.is_some() && !self.blank_start_shown();
        let playhead_x = timeline::playhead_offset(self.timeline_drawn, content_width);
        let ghost_x = timeline::ghost_offset(self.view, content_width);
        let (_, minimap_width) = timeline::minimap_bounds(viewport_width);

        timeline_layer()
            // The minimap's 4px scroll indicator sits in the card's bottom
            // padding, under the last row rather than over it.
            .child(
                div()
                    .id("timeline-minimap")
                    .absolute()
                    .bottom(px((TIMELINE_BOTTOM_PADDING - MINIMAP_HEIGHT) / 2.))
                    .right(px(TIMELINE_PADDING))
                    .w(px(minimap_width))
                    .h(px(MINIMAP_HEIGHT))
                    .when(
                        live && self.total_duration() - self.view.transform.zoom > 0.01,
                        |bar| {
                            bar.tab_index(0)
                                .cursor_pointer()
                                .capture_any_mouse_down(cx.listener(Self::minimap_mouse_down))
                                .on_mouse_move(cx.listener(|this, _, window, cx| {
                                    if this.minimap_drag.is_none() {
                                        this.timeline_hover_leave(window, cx);
                                        cx.stop_propagation();
                                    }
                                }))
                        },
                    )
                    .child(timeline::render_minimap(
                        &theme,
                        &self.timeline,
                        self.view,
                        minimap_width,
                    )),
            )
            // The hover ghost (`TL/index.tsx:1246-1278`). Drawn only
            // while paused and while the pointer is over the content
            // column.
            .children(ghost_x.map(|x| timeline::render_preview_line(&theme, x)))
            // The playhead (`:1279-1295`). It dims to 50 % in split
            // mode, where the cut line is the thing to watch
            // (`TL/index.tsx:1281`).
            .child(timeline::render_playhead(
                &theme,
                playhead_x,
                if self.split_mode { 0.5 } else { 1. },
            ))
            // The split preview (`TL/index.tsx:1296-1316`): a 1px
            // column at the cut, the accent with an 8px marker when it
            // snapped to a boundary and grey otherwise.
            .children(self.split_mode.then_some(()).and_then(|()| {
                let (time, snapped) = self.split_preview?;
                let x = ((time - self.view.transform.position)
                    / self.view.transform.secs_per_pixel(content_width))
                    as f32;
                Some(render_split_preview(&theme, x, snapped, true))
            }))
            // The drag-snap guide: while a trim, move or create is
            // magnetised onto an edge, a 1px accent column marks it.
            .children(self.drag_snap_time.and_then(|time| {
                let x = ((time - self.view.transform.position)
                    / self.view.transform.secs_per_pixel(content_width))
                    as f32;
                x.is_finite()
                    .then(|| render_split_preview(&theme, x, true, false))
            }))
            .into_any_element()
    }

    fn timeline_rows_element(&self) -> gpui::AnyElement {
        let rows = self.timeline_view.clone();
        if self.timeline_rows_key.get() == Some(timeline_rows_key(self.view)) {
            rows.cached(StyleRefinement::default().w_full().h_full())
                .into_any_element()
        } else {
            rows.into_any_element()
        }
    }

    fn settle_timeline_playhead(&mut self) {
        if !self.project_ready() {
            return;
        }
        let mut playhead_view = {
            let mut view = self.view;
            let ahead = playhead_extrapolation(
                self.playing,
                self.playhead_epoch_live,
                self.last_playhead_redraw.elapsed().as_secs_f64(),
                self.preview_speed.as_f64(),
            );
            if ahead > 0.0 {
                view.playhead = (view.playhead + ahead).min(self.total_duration());
            }
            view
        };
        if self.playing {
            let interacting = self.scrub.is_some()
                || self.drag.is_some()
                || self.lane_reorder.is_some()
                || self.minimap_drag.is_some()
                || self.zoom_slider_drag;
            let total = self.total_duration();
            self.playback_follow.update(
                &mut self.view.transform,
                playhead_view.playhead,
                total,
                Instant::now(),
                interacting,
            );
            playhead_view.transform = self.view.transform;
        }
        self.timeline_drawn = playhead_view;
    }

    fn render_timeline_header(
        &self,
        viewport_width: f32,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .relative()
            .h(px(TIMELINE_HEADER_HEIGHT))
            .flex_none()
            .child(timeline::render_ruler(
                &self.theme,
                self.view,
                viewport_width,
            ))
            .child(timeline::render_chapter_marks(
                &self.theme,
                self.view,
                viewport_width,
                &self.chapter_mark_times(),
            ))
            // `absolute inset-y-0 right-0 z-40` at
            // `left: TRACK_GUTTER - START_SNAP_PX` -- the ruler's scrub
            // surface, which reaches into the snap-to-zero zone so hitting
            // 0:00 is not a battle (`TL/index.tsx:1237-1244`).
            .when(live, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(TRACK_GUTTER - START_SNAP_PX as f32))
                        .right_0()
                        .cursor(gpui::CursorStyle::ResizeLeftRight)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.timeline_mouse_down(event, true, window, cx);
                            }),
                        ),
                )
            })
    }

    /// The scroll body (`TL/index.tsx:1317-1499`): `relative flex-1 min-h-0`
    /// carrying the edge-fade mask, with `absolute inset-0 overflow-y-auto
    /// overflow-x-hidden pr-1` inside it and the rows in a `flex flex-col
    /// gap-2 min-h-full`.
    fn timeline_row_key(
        &mut self,
        kind: TrackKind,
        lane: u32,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.control
            || event.keystroke.modifiers.platform
            || event.keystroke.modifiers.alt
        {
            return;
        }
        let mut segments: Vec<_> = self
            .timeline
            .segments(kind)
            .iter()
            .enumerate()
            .filter(|(_, segment)| segment.lane == lane)
            .map(|(index, segment)| (index, segment.start))
            .collect();
        segments.sort_by(|a, b| a.1.total_cmp(&b.1));
        if segments.is_empty() {
            return;
        }
        let current = self
            .selection()
            .filter(|selection| selection.track == kind)
            .and_then(|selection| selection.indices.first())
            .and_then(|index| segments.iter().position(|segment| segment.0 == *index));
        let position = match event.keystroke.key.as_str() {
            "enter" => current.unwrap_or(0),
            "right" => current.map_or(0, |index| (index + 1).min(segments.len() - 1)),
            "left" => current.unwrap_or(0).saturating_sub(1),
            "home" => 0,
            "end" => segments.len() - 1,
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        let (index, start) = segments[position];
        self.set_selection(Some(Selection::single(kind, index)), cx);
        self.seek_to_time(start, cx);
        window.refresh();
    }

    fn render_timeline_body(
        &self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let camera3d_preview = self.camera3d_auto_preview();
        let display = self.display_timeline_model();
        let model = display.as_ref().unwrap_or(&self.timeline);
        let keyboard_prompt = model.segments(TrackKind::Keyboard).is_empty()
            && self
                .summary()
                .is_some_and(|summary| summary.has_keyboard_data)
            && self.transport.is_some();
        let ui = timeline::SegmentUi {
            selection: self.selection.as_ref(),
            split_mode: self.split_mode,
            hovered: self.hovered_segment,
            dragging: self.drag.is_some(),
            audio_picker_lane: match self.audio_picker {
                Some(crate::editor_audio::AudioPicker::Add { lane }) => Some(lane),
                _ => None,
            },
            hovering_generate_zoom: self.hovering_generate_zoom,
            keyboard_generate_prompt: keyboard_prompt,
            scene_preview_time: self.scene_preview_time,
            camera3d_preview: &camera3d_preview,
            camera3d_editing_end: self.sidebar.editing_end_pose,
            selected_row: self.video_header.map(|header| match header {
                crate::editor_panels::VideoHeader::ProjectLayout => timeline::TrackRow {
                    kind: TrackKind::VideoLayout,
                    lane: 0,
                },
                crate::editor_panels::VideoHeader::Track(track) => timeline::TrackRow {
                    kind: TrackKind::VideoTrack,
                    lane: track as u32,
                },
            }),
        };
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(TRACK_ROW_GAP))
            .min_h_full()
            .w_full();

        // The empty 3D lane's two openings, drawn like the zoom lane's
        // Generate row rather than as inert copy: this is where a shot is
        // made from nothing.
        let camera3d_prompt =
            model.segments(TrackKind::ThreeD).is_empty() && self.transport.is_some();
        let zoom_prompt = !self.zoom_prompt_dismissed
            && model.segments(TrackKind::Zoom).is_empty()
            && self
                .summary()
                .is_some_and(|summary| summary.has_cursor_data)
            && self.transport.is_some();
        for row in &model.rows {
            let kind = row.kind;
            let lane = row.lane;
            let track_row = *row;
            let overlay = kind.overlay_track(lane).is_some();
            let can_reorder = Self::lane_reorderable(kind)
                && model
                    .rows
                    .iter()
                    .filter(|candidate| {
                        if overlay {
                            candidate.kind.overlay_track(candidate.lane).is_some()
                        } else {
                            candidate.kind == kind
                        }
                    })
                    .count()
                    > 1;
            let row_hovered = self.view.hovered_track == Some(kind);
            let reorder_source = self
                .lane_reorder
                .is_some_and(|reorder| reorder.dragging && reorder.source == track_row);
            let insertion_before = self.lane_reorder.and_then(|reorder| {
                if !reorder.dragging
                    || !self.lane_reorder_position_valid(
                        reorder.source,
                        reorder.pointer_x,
                        reorder.pointer_y,
                    )
                {
                    return None;
                }
                let rows = self.lane_reorder_rows(reorder.source);
                let source_index = rows
                    .iter()
                    .position(|candidate| *candidate == reorder.source)?;
                if reorder.target_index == source_index {
                    return None;
                }
                let remaining = rows
                    .into_iter()
                    .filter(|candidate| *candidate != reorder.source)
                    .collect::<Vec<_>>();
                let (indicator, before) = remaining
                    .get(reorder.target_index)
                    .copied()
                    .map(|indicator| (indicator, true))
                    .or_else(|| {
                        remaining
                            .last()
                            .copied()
                            .map(|indicator| (indicator, false))
                    })?;
                (indicator == *row).then_some(before)
            });
            // `TrackRow`'s hover-reveal delete (`TL/index.tsx:1505-1546`):
            // caption/keyboard delete themselves, the multi-lane tracks delete
            // one lane, and zoom/3D/scene offer "Clear all" once they have
            // segments. The clip row has none.
            let delete_label = match kind {
                TrackKind::Clip => None,
                TrackKind::Caption | TrackKind::Keyboard => Some(t!("Delete")),
                TrackKind::Text
                | TrackKind::Shape
                | TrackKind::Mask
                | TrackKind::Audio
                | TrackKind::Style
                | TrackKind::Image => Some(t!("Delete")),
                TrackKind::Zoom | TrackKind::ThreeD | TrackKind::Scene => {
                    (!model.segments(kind).is_empty()).then_some(t!("Clear all"))
                }
                TrackKind::VideoTrack => Some(t!("Remove track")),
                TrackKind::VideoLayout => {
                    (!model.segments(kind).is_empty()).then_some(t!("Clear all"))
                }
            };
            rows = rows.child(
                div()
                    .id(gpui::ElementId::NamedInteger(
                        "timeline-row".into(),
                        (kind as usize as u64) << 16 | row.lane as u64,
                    ))
                    .tab_index(0)
                    .focus_visible(|style| style.border_1().border_color(theme.foreground))
                    .on_key_down(cx.listener(
                        move |this, event: &gpui::KeyDownEvent, window, cx| {
                            this.timeline_row_key(kind, lane, event, window, cx)
                        },
                    ))
                    .relative()
                    // Every track sets `hoveredTrack` on enter and clears it
                    // on leave (`TL/ZoomTrack.tsx:170-171` and its eight
                    // siblings); the zoom and 3D tracks read it to decide
                    // whether to draw their new-segment ghost.
                    .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                        this.set_hovered_track(hovered.then_some(kind), window, cx);
                        if !*hovered
                            && this.hovered_segment.map(|(kind, lane, _)| (kind, lane))
                                == Some((kind, lane))
                        {
                            this.hovered_segment = None;
                            this.split_preview = None;
                            cx.notify();
                            let _ = window;
                        }
                    }))
                    // The per-segment hover the trim handles' reveal reads,
                    // and split mode's cut preview.
                    .on_mouse_move(
                        cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                            this.track_hover(kind, lane, event, window, cx);
                        }),
                    )
                    // The press: a handle, a body or bare track, resolved by
                    // the same geometry the row was drawn from.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if f32::from(event.position.x) < timeline::content_left() {
                                if kind == TrackKind::VideoTrack {
                                    this.set_video_header(
                                        Some(crate::editor_panels::VideoHeader::Track(
                                            lane as usize,
                                        )),
                                        cx,
                                    );
                                } else if kind == TrackKind::VideoLayout {
                                    this.set_video_header(
                                        Some(crate::editor_panels::VideoHeader::ProjectLayout),
                                        cx,
                                    );
                                } else if can_reorder {
                                    this.begin_lane_reorder(track_row, event.position, window, cx);
                                } else {
                                    this.select_lane_header(kind, lane, cx);
                                }
                                cx.stop_propagation();
                            } else {
                                this.track_mouse_down(kind, lane, event, window, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if f32::from(event.position.x) >= timeline::content_left() {
                                this.track_context_menu(kind, lane, event, window, cx);
                            }
                        }),
                    )
                    .child(timeline::render_row(
                        &theme,
                        model,
                        *row,
                        self.view,
                        viewport_width,
                        ui,
                    ))
                    .when(reorder_source, |this| this.opacity(0.45))
                    .children(insertion_before.map(|before| {
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .when(before, |this| this.top(px(1.)))
                            .when(!before, |this| this.bottom(px(1.)))
                            .h(px(2.))
                            .rounded_full()
                            .bg(Hsla::from(theme.foreground))
                    }))
                    // The reorder grip takes the gutter tile's place while
                    // the row is hovered, so the two never overlap.
                    .children(can_reorder.then(|| {
                        div()
                            .id(gpui::ElementId::NamedInteger(
                                "track-reorder-grip".into(),
                                (kind as usize as u64) << 16 | lane as u64,
                            ))
                            .absolute()
                            .left_0()
                            .top_0()
                            .w(px(TRACK_ICON_WIDTH))
                            .h(px(kind.row_height()))
                            .flex()
                            .items_center()
                            .justify_start()
                            .pl(px(4.))
                            .cursor(if self.lane_reorder.is_some() {
                                gpui::CursorStyle::ClosedHand
                            } else {
                                gpui::CursorStyle::OpenHand
                            })
                            .when(row_hovered, |this| {
                                this.child(
                                    div()
                                        .size(px(22.))
                                        .rounded(px(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(Hsla::from(theme.editor.ctl_active))
                                        .child(
                                            svg()
                                                .path("icons/grip-vertical.svg")
                                                .size(px(14.))
                                                .text_color(Hsla::from(theme.editor.text_3)),
                                        ),
                                )
                            })
                    }))
                    // The empty zoom track's generate prompt
                    // (`TL/ZoomTrack.tsx:297-336`): a centered button plus a
                    // session-dismiss X, shown while cursor data exists.
                    .children(
                        (kind == TrackKind::Clip)
                            .then(|| self.render_transition_overlays(model, viewport_width, cx)),
                    )
                    .children(
                        (kind == TrackKind::Clip)
                            .then(|| self.render_clip_speed_overlays(model, viewport_width, cx)),
                    )
                    // The empty zoom lane's prompt, as the same dashed row
                    // every other empty lane draws.
                    .children((kind == TrackKind::Zoom && zoom_prompt).then(|| {
                        let generating = self.generating_auto_zoom;
                        let hovering = self.hovering_generate_zoom;
                        div()
                            .id("zoom-generate-prompt")
                            .absolute()
                            .left(px(timeline::TRACK_GUTTER))
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .when(generating, |lane| {
                                lane.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                )
                            })
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .pl(px(10.))
                                    .pr(px(32.))
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(Hsla::from(if hovering {
                                        theme.editor.text_2
                                    } else {
                                        theme.editor.text_3
                                    }))
                                    .child(
                                        div()
                                            .id("zoom-generate-hit")
                                            .min_w_0()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                            )
                                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                                if this.hovering_generate_zoom != *hovered {
                                                    this.hovering_generate_zoom = *hovered;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                div().min_w_0().truncate().child(tr(self
                                                    .auto_zoom_message
                                                    .unwrap_or(n!("Add zooms automatically")))),
                                            )
                                            .child(
                                                ui::Button::plain(
                                                    &theme,
                                                    "zoom-generate-button",
                                                    ui::ButtonVariant::Gray,
                                                    ui::ButtonSize::Sm,
                                                )
                                                .label(if generating {
                                                    t!("Generating…")
                                                } else {
                                                    t!("Generate")
                                                })
                                                .height(px(20.))
                                                .radius(px(5.))
                                                .disabled(generating)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.generate_auto_zoom(window, cx);
                                                })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px((kind.row_height() - 20.) / 2.))
                                    .right(px(6.))
                                    .child(
                                        ui::IconButton::new(
                                            "zoom-generate-dismiss",
                                            "icons/x.svg",
                                            t!("Dismiss"),
                                        )
                                        .size(px(20.))
                                        .icon_size(px(14.))
                                        .color(Hsla::from(theme.editor.text_3))
                                        .hover_bg(Hsla::from(theme.editor.ctl_hover))
                                        .disabled(generating)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.zoom_prompt_dismissed = true;
                                                this.hovering_generate_zoom = false;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                    }))
                    .children((kind == TrackKind::Keyboard && keyboard_prompt).then(|| {
                        let generating = self.generating_keyboard;
                        let message = self
                            .keyboard_generation_message
                            .clone()
                            .unwrap_or_else(|| t!("Keys pressed in this recording appear here").into());
                        div()
                            .id("keyboard-generate-prompt")
                            .absolute()
                            .left(px(timeline::TRACK_GUTTER))
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(10.))
                            .px(px(10.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(Hsla::from(if row_hovered {
                                theme.editor.text_2
                            } else {
                                theme.editor.text_3
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                            )
                            .child(
                                div()
                                    .id("keyboard-generate-message")
                                    .min_w_0()
                                    .truncate()
                                    .tooltip(move |_, cx| {
                                        ui::Tooltip::new(
                                            &theme,
                                            t!("Turns the key presses saved with this recording into segments"),
                                        )
                                        .view(cx)
                                    })
                                    .child(message),
                            )
                            .child(
                                ui::Button::plain(
                                    &theme,
                                    "keyboard-generate-button",
                                    ui::ButtonVariant::Gray,
                                    ui::ButtonSize::Sm,
                                )
                                .label(if generating {
                                    t!("Generating…")
                                } else {
                                    t!("Generate Keyboard Segments")
                                })
                                .height(px(20.))
                                .radius(px(5.))
                                .disabled(generating)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.generate_keyboard_segments_clicked(window, cx);
                                })),
                            )
                            .child(
                                ui::Button::plain(
                                    &theme,
                                    "keyboard-add-keys-button",
                                    ui::ButtonVariant::Gray,
                                    ui::ButtonSize::Sm,
                                )
                                .label(t!("Add keys"))
                                .height(px(20.))
                                .radius(px(5.))
                                .disabled(generating)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_key_composer(window, cx);
                                })),
                            )
                    }))
                    .children((kind == TrackKind::ThreeD && camera3d_prompt).then(|| {
                        div()
                            .id("camera3d-empty-prompt")
                            .absolute()
                            .left(px(timeline::TRACK_GUTTER))
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(10.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(Hsla::from(if row_hovered {
                                theme.editor.text_2
                            } else {
                                theme.editor.text_3
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                            )
                            // Closed, the lane offers the two ways in. Open,
                            // the same row becomes the count picker, so the
                            // question is asked where the answer will land.
                            .when(!self.camera3d_picker, |this| {
                                this.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .child(t!("Add cinematic 3D shots to your recording")),
                                )
                                .child(
                                    ui::Button::plain(
                                        &theme,
                                        "camera3d-auto-scene",
                                        ui::ButtonVariant::Gray,
                                        ui::ButtonSize::Sm,
                                    )
                                    .label(t!("Auto scene"))
                                    .height(px(20.))
                                    .radius(px(5.))
                                    .on_click(cx.listener(
                                        |this, _, _window, cx| {
                                            this.open_camera3d_picker(cx);
                                        },
                                    )),
                                )
                            })
                            .when(self.camera3d_picker, |this| {
                                let maximum = crate::editor_panels::max_auto_camera3d_shots(
                                    self.total_duration(),
                                );
                                this.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(Hsla::from(theme.editor.text_2))
                                        .child(t!("How many shots?")),
                                )
                                .child(self.render_camera3d_count_pills("lane", 0, maximum, cx))
                                .child(
                                    ui::IconButton::new(
                                        "camera3d-picker-close",
                                        "icons/x.svg",
                                        t!("Close"),
                                    )
                                    .size(px(22.))
                                    .icon_size(px(14.))
                                    .color(Hsla::from(theme.editor.text_3))
                                    .hover_bg(Hsla::from(theme.editor.ctl_hover))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.close_camera3d_picker(cx);
                                        },
                                    )),
                                )
                            })
                            .child(
                                ui::Button::plain(
                                    &theme,
                                    "camera3d-add-shot",
                                    ui::ButtonVariant::Outline,
                                    ui::ButtonSize::Sm,
                                )
                                .label(t!("+ Add shot"))
                                .radius(px(7.))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        // The playhead, not the pointer: the
                                        // pointer is over this button.
                                        let time = this.playhead;
                                        this.add_camera3d_shot_at(time, window, cx);
                                    },
                                )),
                            )
                    }))
                    // The lane's delete: a ghost that only appears with the
                    // row under the pointer, and only turns red under its own.
                    .children(delete_label.map(|_| {
                        let hovered = self.hovered_gutter == Some((kind, lane));
                        div()
                            .id(gpui::ElementId::NamedInteger(
                                "track-gutter".into(),
                                (kind as usize as u64) << 16 | lane as u64,
                            ))
                            .absolute()
                            .left(px(timeline::TRACK_GUTTER - 24.))
                            .top(px((kind.row_height() - 20.) / 2.))
                            .w(px(20.))
                            .h(px(20.))
                            .on_hover(cx.listener(move |this, entered: &bool, _, cx| {
                                let next = if *entered {
                                    Some((kind, lane))
                                } else if this.hovered_gutter == Some((kind, lane)) {
                                    None
                                } else {
                                    this.hovered_gutter
                                };
                                if this.hovered_gutter != next {
                                    this.hovered_gutter = next;
                                    cx.notify();
                                }
                            }))
                            .when(row_hovered || hovered, |this| {
                                this.tab_index(0)
                                    .role(gpui::Role::Button)
                                    .aria_label(t!("Delete track"))
                                    .cursor_pointer()
                                    .tab_index(0)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .bg(Hsla::from(theme.editor.ctl_active))
                                    .text_color(if hovered {
                                        Hsla::from(theme.danger_text)
                                    } else {
                                        Hsla::from(theme.editor.text_3)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            match kind {
                                                TrackKind::Caption | TrackKind::Keyboard => {
                                                    this.delete_single_track(kind, window, cx);
                                                }
                                                TrackKind::Text
                                                | TrackKind::Shape
                                                | TrackKind::Mask
                                                | TrackKind::Audio
                                                | TrackKind::Style
                                                | TrackKind::Image => {
                                                    this.delete_track_lane(kind, lane, window, cx);
                                                }
                                                TrackKind::Zoom
                                                | TrackKind::ThreeD
                                                | TrackKind::Scene
                                                | TrackKind::VideoLayout => {
                                                    this.clear_track_segments(kind, window, cx);
                                                }
                                                TrackKind::VideoTrack => {
                                                    this.remove_video_track(
                                                        lane as usize,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                                TrackKind::Clip => {}
                                            }
                                        }),
                                    )
                                    .child(svg().path("icons/trash.svg").size(px(14.)).text_color(
                                        if hovered {
                                            Hsla::from(theme.danger_text)
                                        } else {
                                            Hsla::from(theme.editor.text_3)
                                        },
                                    ))
                            })
                    })),
            );
        }

        let reorder_ghost = self.lane_reorder.filter(|reorder| reorder.dragging);

        div()
            .relative()
            .flex_1()
            .min_h_0()
            // The lane area clips at its own top edge: a scrolled first row
            // must never bleed into the ruler above it.
            .overflow_hidden()
            .child(
                div()
                    .id("timeline-scroll")
                    .absolute()
                    .inset_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.timeline_scroll)
                    .pr(px(SCROLL_BODY_PADDING_RIGHT))
                    .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, window, cx| {
                        if !event.modifiers.control && !this.wheel_pans_time(event, window) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(rows),
            )
            .children(reorder_ghost.map(|reorder| {
                let bounds = self.timeline_scroll.bounds();
                let height = reorder.source.kind.row_height();
                let max_top = (f32::from(bounds.size.height) - height).max(0.);
                let top =
                    (reorder.pointer_y - f32::from(bounds.top()) - height / 2.).clamp(0., max_top);
                div()
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .w(px(TRACK_ICON_WIDTH))
                    .h(px(height))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(Hsla::from(theme.ring))
                    .bg(Hsla::from(theme.editor.card))
                    .cursor(gpui::CursorStyle::ClosedHand)
                    .child(
                        svg()
                            .path("icons/grip-vertical.svg")
                            .size(px(14.))
                            .flex_none()
                            .text_color(Hsla::from(theme.editor.text_3)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.editor.text_2))
                            .child(format!(
                                "{} {}",
                                reorder.source.kind.label(),
                                reorder.source.lane + 1
                            )),
                    )
            }))
    }
}

fn render_split_preview(theme: &Theme, x: f32, snapped: bool, splitting: bool) -> impl IntoElement {
    let color = Hsla::from(theme.foreground);
    div()
        .absolute()
        .left(px(TIMELINE_PADDING + TRACK_GUTTER + x))
        .top(px(timeline::PLAYHEAD_TOP_OFFSET))
        .bottom_0()
        .w(px(if splitting { 2. } else { 1. }))
        .bg(color)
        .when(splitting, |this| {
            this.child(
                div()
                    .absolute()
                    .top(px(-20.))
                    .left(px(-9.))
                    .size(px(20.))
                    .rounded(px(5.))
                    .bg(color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("icons/scissors.svg")
                            .size(px(14.))
                            .text_color(gpui::white()),
                    ),
            )
        })
        .when(snapped && !splitting, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(-3.5))
                    .size(px(8.))
                    .rounded(px(2.))
                    .bg(color),
            )
        })
}

/// `isAtEnd()` (`Player.tsx:156-159`).
fn is_at_end(total: f64, playhead: f64) -> bool {
    total > 0.0 && total - playhead <= 0.1
}

fn timeline_layer() -> gpui::Div {
    div()
        .size_full()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .pt(px(TIMELINE_TOP_PADDING))
        .pl(px(TIMELINE_PADDING))
        .pr(px(TIMELINE_PADDING))
        .pb(px(TIMELINE_BOTTOM_PADDING))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TimelineRowsKey {
    transform: Transform,
    ghost_time: Option<f64>,
}

fn timeline_rows_key(view: TimelineView) -> TimelineRowsKey {
    TimelineRowsKey {
        transform: view.transform,
        ghost_time: matches!(
            view.hovered_track,
            Some(TrackKind::Zoom | TrackKind::ThreeD)
        )
        .then_some(view.preview_time)
        .flatten(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TransportClock {
    seconds: u64,
    shows_play: bool,
    zoom: f64,
}

fn transport_clock(view: TimelineView, playhead: f64, shows_play: bool) -> TransportClock {
    TransportClock {
        seconds: view.preview_time.unwrap_or(playhead).max(0.0).floor() as u64,
        shows_play,
        zoom: view.transform.zoom,
    }
}

/// The most the drawn playhead may run ahead of the last applied engine
/// sample. Big enough to bridge a render stall, small enough that a wrongly
/// anchored extrapolation cannot wander far.
const MAX_PLAYHEAD_EXTRAPOLATION: f64 = 0.25;

/// How far ahead of the last applied playhead sample the *drawn* line may
/// extrapolate, in seconds.
///
/// The Tauri editor draws `editorState.playbackTime` exactly where the last
/// engine event put it (`TL/index.tsx:1288`); this port extrapolates by the
/// wall clock between events so the 60Hz ticker's repaints land between them.
/// That extrapolation is only honest once the *current* play epoch has
/// produced a sample: pressing play flips `playing` immediately, but the
/// engine takes hundreds of milliseconds to come up (`start_playback` decodes
/// music tracks and warms the decoders), and the anchor instant still dates
/// from the previous epoch -- a seek echo or the last run's final frame. Off
/// a stale anchor the first paint after play drew the playhead up to 0.25s
/// ahead of where it stood, and the engine's first real sample snapped it
/// back: the "playhead jumps on play, then goes back" glitch. So: no epoch
/// sample yet, no extrapolation -- the line holds still, which is exactly
/// what the engine is doing.
fn playhead_extrapolation(
    playing: bool,
    epoch_has_sample: bool,
    since_last_sample: f64,
    speed: f64,
) -> f64 {
    if !playing || !epoch_has_sample {
        return 0.0;
    }
    since_last_sample.clamp(0.0, MAX_PLAYHEAD_EXTRAPOLATION) * speed
}

fn preview_speed_shortcut(keystroke: &gpui::Keystroke) -> Option<bool> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
        return None;
    }
    let typed = keystroke.key_char.as_deref();
    let shifted = |key: &str, symbol: &str| {
        modifiers.shift && keystroke.key == key && typed.is_none_or(|typed| typed == symbol)
    };
    if typed == Some(">") || keystroke.key == ">" || shifted(".", ">") {
        Some(true)
    } else if typed == Some("<") || keystroke.key == "<" || shifted(",", "<") {
        Some(false)
    } else {
        None
    }
}

fn dismiss_indexed_sidebar_menu(menu: &mut Option<crate::editor_tabs::OpenMenu>) {
    use crate::editor_tabs::SidebarMenu;

    let indexed = menu.as_ref().is_some_and(|menu| match menu.kind {
        SidebarMenu::TextFontFamily(_)
        | SidebarMenu::TextWeight(_)
        | SidebarMenu::Camera3DEasing(_) => true,
        SidebarMenu::BackgroundCornerStyle
        | SidebarMenu::BackgroundPaddingMode
        | SidebarMenu::CameraBlur
        | SidebarMenu::CameraShape
        | SidebarMenu::CameraCornerStyle
        | SidebarMenu::AudioStereo
        | SidebarMenu::CaptionModel
        | SidebarMenu::CaptionLanguage
        | SidebarMenu::CaptionFont
        | SidebarMenu::CaptionHighlightStyle
        | SidebarMenu::CaptionPosition
        | SidebarMenu::CaptionAnimation
        | SidebarMenu::CaptionWeight
        | SidebarMenu::KeyboardFont
        | SidebarMenu::KeyboardPosition
        | SidebarMenu::KeyboardWeight => false,
    });
    if indexed {
        *menu = None;
    }
}

fn is_playback_shortcut(
    keystroke: &gpui::Keystroke,
    text_input_focused: bool,
    menu_open: bool,
) -> bool {
    keystroke.key == "space" && !keystroke.modifiers.modified() && !text_input_focused && !menu_open
}

#[derive(Clone, Copy, Default)]
struct ArrowKeyOwners {
    text_input: bool,
    canvas_selection: bool,
    menu: bool,
    lane_reorder: bool,
}

impl ArrowKeyOwners {
    fn any(self) -> bool {
        self.text_input || self.canvas_selection || self.menu || self.lane_reorder
    }
}

fn playhead_step_frames(keystroke: &gpui::Keystroke, owners: ArrowKeyOwners) -> Option<i32> {
    let modifiers = &keystroke.modifiers;
    if owners.any()
        || modifiers.platform
        || modifiers.control
        || modifiers.alt
        || modifiers.function
    {
        return None;
    }
    let frames = if modifiers.shift { 10 } else { 1 };
    match keystroke.key.as_str() {
        "left" => Some(-frames),
        "right" => Some(frames),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayheadBoundary {
    Start,
    End,
}

fn playhead_boundary(
    keystroke: &gpui::Keystroke,
    owners: ArrowKeyOwners,
) -> Option<PlayheadBoundary> {
    if owners.any() || keystroke.modifiers.modified() {
        return None;
    }
    match keystroke.key.as_str() {
        "home" => Some(PlayheadBoundary::Start),
        "end" => Some(PlayheadBoundary::End),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChapterJump {
    Previous,
    Next,
}

fn chapter_jump(keystroke: &gpui::Keystroke, owners: ArrowKeyOwners) -> Option<ChapterJump> {
    let modifiers = &keystroke.modifiers;
    if owners.any()
        || !modifiers.shift
        || modifiers.platform
        || modifiers.control
        || modifiers.alt
        || modifiers.function
    {
        return None;
    }
    match keystroke.key.as_str() {
        "up" => Some(ChapterJump::Previous),
        "down" => Some(ChapterJump::Next),
        _ => None,
    }
}

fn adjacent_chapter(markers: &[f64], playhead: f64, jump: ChapterJump) -> Option<f64> {
    let tolerance = 0.5 / f64::from(EDITOR_PREVIEW_FPS);
    match jump {
        ChapterJump::Next => markers
            .iter()
            .copied()
            .find(|time| *time > playhead + tolerance),
        ChapterJump::Previous => markers
            .iter()
            .copied()
            .rev()
            .find(|time| *time < playhead - tolerance),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FullScreenKey {
    Exit,
    Step(i32),
}

fn full_screen_key(keystroke: &gpui::Keystroke) -> Option<FullScreenKey> {
    let modifiers = &keystroke.modifiers;
    if modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
        return None;
    }
    match keystroke.key.as_str() {
        "escape" | "f" => Some(FullScreenKey::Exit),
        "left" | "right" => {
            let frames = if modifiers.shift { 10 } else { 1 };
            Some(FullScreenKey::Step(if keystroke.key == "left" {
                -frames
            } else {
                frames
            }))
        }
        _ => None,
    }
}

fn stepped_playhead(playhead: f64, total: f64, frames: i32) -> f64 {
    let fps = f64::from(EDITOR_PREVIEW_FPS);
    let frame = (playhead * fps).round() + f64::from(frames);
    (frame / fps).clamp(0.0, total.max(0.0))
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_appearance(window, cx);
        let title_disabled = !self.visual_ready();
        if self.name_input.read(cx).is_disabled() != title_disabled {
            self.name_input
                .update(cx, |input, cx| input.set_disabled(title_disabled, cx));
        }
        // Fields first: a field created this frame has no text yet, and gpui
        // only renders on invalidation, so syncing before creating would leave
        // a brand-new box empty until something else asked for a frame.
        self.with_style_controls(|this| {
            this.prepare_sidebar_fields(window, cx);
            this.prepare_animated_gradient_fields(window, cx);
            this.prepare_cursor_fields(window, cx);
            this.sync_hex_inputs(window, cx);
            this.sync_picker_hex(window, cx);
        });
        self.prepare_frame_fields(window, cx);
        self.sync_crop_container(window);
        self.sidebar.release_retired_images(window);
        self.settle_timeline_playhead();
        let theme = self.theme;
        // The timeline's own bounds are what `secsPerPixel` divides by, and
        // this window is resizable, so read them off the viewport rather than
        // assuming the default width.
        let viewport_width: f32 = window.viewport_size().width.into();
        let sidebar_width = self.sidebar_width(viewport_width);

        let layout = EditorVerticalLayout::new(
            f32::from(window.viewport_size().height),
            self.preferred_timeline_height(),
        );

        // `onMount`'s `checkBounds` (`TL/index.tsx:689-703`): once the
        // timeline has a width, zoom in until a segment would be at least
        // 80px. The source retries every 10ms until the bounds exist; here the
        // first render that knows both the width and a duration is that
        // moment, and `fitted` makes it once-only exactly as the mount hook is.
        if !self.fitted && self.total_duration() > 0.0 {
            self.fitted = true;
            let total = self.total_duration();
            match self
                .restore_transform
                .take()
                .and_then(|saved| Transform::restored(saved, total))
            {
                Some(transform) => self.view.transform = transform,
                None => self
                    .view
                    .transform
                    .fit_on_mount(timeline::content_width(viewport_width), total),
            }
        }

        if self.full_screen_preview {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(self.theme.fixed_preview)
                .track_focus(&self.focus)
                .capture_key_down(cx.listener(Self::capture_playback_key))
                .on_key_down(cx.listener(Self::on_key))
                .child(self.render_preview_canvas(cx, false));
        }

        if self.export.is_some() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .font_family(crate::theme::ui_font())
                .bg(self.root_bg())
                .text_color(Hsla::from(theme.foreground))
                .track_focus(&self.focus)
                .capture_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, window, cx| {
                    traverse_editor_focus(event, window, cx);
                }))
                .child(self.render_export_page(window, cx));
        }

        let timeline_drag_cursor = self
            .drag
            .map(|drag| match drag.kind {
                DragKind::Move { .. } => gpui::CursorStyle::ClosedHand,
                DragKind::TrimStart { .. }
                | DragKind::TrimEnd { .. }
                | DragKind::ClipTrimStart { .. }
                | DragKind::ClipTrimEnd { .. }
                | DragKind::TransitionDuration { .. } => gpui::CursorStyle::ResizeLeftRight,
                DragKind::CreateZoom { .. } => gpui::CursorStyle::Arrow,
            })
            .or(self
                .lane_reorder
                .filter(|reorder| reorder.dragging)
                .map(|_| gpui::CursorStyle::ClosedHand))
            .or((self.scrub == Some(Scrub::Ruler)).then_some(gpui::CursorStyle::ResizeLeftRight));

        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(crate::theme::ui_font())
            .bg(self.root_bg())
            .text_color(Hsla::from(theme.foreground))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_playback_key))
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(
                |this, _: &crate::command_palette::view::Toggle, window, cx| {
                    this.toggle_palette(window, cx);
                },
            ))
            // Only the cropper needs key-*up*: its nudge loop runs until every
            // arrow is released (`Cropper.tsx:1025-1051`).
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _window, cx| {
                this.crop_key_up(event, cx);
            }))
            // A drag continues while the pointer is anywhere -- including
            // *outside the window*, which is what `createEventListenerMap(
            // window, {mousemove, mouseup})` gives the source
            // (`TL/index.tsx:938-955`). gpui element listeners are
            // hitbox-gated, so a release past the window edge would never
            // land and the drag would stay armed; window-level listeners are
            // not gated, and macOS keeps routing drag events to the mouse-down
            // window wherever the pointer is.
            // A fast drag can finish before the next frame, so its listeners
            // must already exist when the mouse-down arms it.
            .child({
                let move_editor = cx.entity().downgrade();
                let up_editor = cx.entity().downgrade();
                let hover_editor = cx.entity().downgrade();
                let exit_editor = cx.entity().downgrade();
                gpui::canvas(
                    |_bounds, _window, _cx| (),
                    move |_bounds, (), window, _cx| {
                        let editor = hover_editor.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            editor
                                .update(cx, |this, cx| {
                                    let hovered = this
                                        .player_panel_bounds
                                        .get()
                                        .is_some_and(|bounds| bounds.contains(&event.position));
                                    this.set_player_panel_hovered(hovered, cx);
                                })
                                .ok();
                        });
                        let editor = exit_editor.clone();
                        window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
                            if phase == gpui::DispatchPhase::Capture {
                                editor
                                    .update(cx, |this, cx| {
                                        this.set_player_panel_hovered(false, cx);
                                    })
                                    .ok();
                            }
                        });
                        let editor = move_editor.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble {
                                return;
                            }
                            let event = event.clone();
                            editor
                                .update(cx, |this, cx| {
                                    if this.scrub.is_none()
                                        && this.drag.is_none()
                                        && this.lane_reorder.is_none()
                                        && this.minimap_drag.is_none()
                                    {
                                        return;
                                    }
                                    if !event.dragging() {
                                        // The release happened somewhere the
                                        // window never heard about (another
                                        // app, a system gesture): settle the
                                        // drag at its last state.
                                        this.window_mouse_up(cx);
                                        this.drag_mouse_up(window, cx);
                                        this.cancel_lane_reorder(cx);
                                        if this.minimap_drag.take().is_some() {
                                            cx.notify();
                                        }
                                        return;
                                    }
                                    if this.lane_reorder.is_some() {
                                        this.update_lane_reorder(event.position, window, cx);
                                        return;
                                    }
                                    if let Some(drag) = this.minimap_drag {
                                        this.view.transform = drag.update(
                                            f32::from(event.position.x),
                                            this.total_duration(),
                                        );
                                        this.view.preview_time = None;
                                        cx.notify();
                                        return;
                                    }
                                    this.timeline_mouse_move(&event, window, cx);
                                    this.drag_mouse_move(
                                        f32::from(event.position.x),
                                        event.modifiers.shift,
                                        window,
                                        cx,
                                    );
                                })
                                .ok();
                        });
                        let editor = up_editor.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                            {
                                return;
                            }
                            editor
                                .update(cx, |this, cx| {
                                    if this.scrub.is_none()
                                        && this.drag.is_none()
                                        && this.lane_reorder.is_none()
                                        && this.minimap_drag.is_none()
                                    {
                                        return;
                                    }
                                    this.window_mouse_up(cx);
                                    this.drag_mouse_up(window, cx);
                                    this.finish_lane_reorder(window, cx);
                                    if this.minimap_drag.take().is_some() {
                                        this.note_transform("minimap", None);
                                        cx.notify();
                                    }
                                })
                                .ok();
                        });
                    },
                )
                .absolute()
                .inset_0()
            })
            .child(
                self.header
                    .clone()
                    .cached(StyleRefinement::default().w_full().h(px(HEADER_HEIGHT))),
            )
            // `flex overflow-y-hidden flex-col flex-1 gap-2 w-full min-h-0
            // leading-5` (`Editor.tsx:676`).
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pb(px(0.))
                    .overflow_hidden()
                    // No `overflow_hidden` from here down: every card clips its
                    // own children, and an intermediate content mask would cut
                    // the cards' drop shadows off at their own edges.
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .gap(px(8.))
                            // The split container: `flex overflow-hidden
                            // flex-row flex-1 min-h-0 px-2`, `min-height:
                            // MIN_PLAYER_HEIGHT`.
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_1()
                                    .min_h_0()
                                    .px(px(0.))
                                    .min_h(px(layout.player_min_height))
                                    // The player card.
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .bg(self.panel_bg())
                                            .overflow_hidden()
                                            .child(self.render_player(cx)),
                                    )
                                    // The 8px gutter is the wrapper's, not the
                                    // sidebar view's: a margin inside a cached
                                    // element is not honoured.
                                    .children(self.render_sidebar_slot(sidebar_width, cx)),
                            )
                            // The timeline card: the wrapper is owned here so
                            // `render_timeline` keeps laying out inside a plain
                            // box.
                            .child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .w_full()
                                    .px(px(0.))
                                    .h(px(layout.timeline_height))
                                    .child(
                                        div()
                                            .size_full()
                                            .border_1()
                                            .border_color(self.card_line())
                                            .bg(self.panel_bg())
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .child(self.render_timeline_toolbar(cx))
                                            .child(
                                                div()
                                                    .relative()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .child(self.timeline_rows_element())
                                                    .child(
                                                        div()
                                                            .absolute()
                                                            .top_0()
                                                            .left_0()
                                                            .size_full()
                                                            .child(
                                                                self.timeline_overlay_view
                                                                    .clone()
                                                                    .cached(
                                                                        StyleRefinement::default()
                                                                            .w_full()
                                                                            .h_full(),
                                                                    ),
                                                            ),
                                                    ),
                                            ),
                                    )
                                    // The grip rides the gap between the two
                                    // cards rather than taking a strip of the
                                    // player card for itself.
                                    .child(
                                        div()
                                            .id("timeline-resize-handle")
                                            .group("resize-grip")
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .top(px(RESIZE_GRIP_TOP))
                                            .h(px(RESIZE_GRIP_HEIGHT))
                                            .flex()
                                            .flex_row()
                                            .items_start()
                                            .justify_center()
                                            .pt(px(RESIZE_GRIP_PILL_TOP))
                                            .cursor(gpui::CursorStyle::ResizeRow)
                                            .tab_index(0)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |this, event: &MouseDownEvent, window, cx| {
                                                        this.timeline_resize = Some((
                                                            f32::from(event.position.y),
                                                            this.clamp_timeline_height(
                                                                this.preferred_timeline_height(),
                                                                f32::from(
                                                                    window.viewport_size().height,
                                                                ),
                                                            ),
                                                        ));
                                                        cx.notify();
                                                    },
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .h(px(4.))
                                                    .w(px(36.))
                                                    .rounded(px(2.))
                                                    .bg(if self.timeline_resize.is_some() {
                                                        Hsla::from(theme.editor.text_3)
                                                    } else {
                                                        Hsla::from(theme.editor.line_strong)
                                                    })
                                                    .group_hover("resize-grip", |this| {
                                                        this.bg(Hsla::from(theme.editor.text_3))
                                                    }),
                                            ),
                                    ),
                            ),
                    ),
            )
            // The zoom slider's window-wide drag layer, painted last so it is
            // over everything -- the same shape the settings window's sliders
            // use, because gpui has no pointer capture and a 96px row would
            // otherwise lose the drag the moment the pointer left it.
            .children(timeline_drag_cursor.map(|cursor| {
                div()
                    .id("timeline-active-drag-cursor")
                    .absolute()
                    .inset_0()
                    .cursor(cursor)
            }))
            .children(self.sidebar_resize.is_some().then(|| {
                ui::Slider::drag_layer(
                    "sidebar-width-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        let Some((start_x, start_width)) = this.sidebar_resize else {
                            return;
                        };
                        let delta = start_x - f32::from(event.position.x);
                        this.set_sidebar_width(
                            start_width + delta,
                            f32::from(window.viewport_size().width),
                            cx,
                        );
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.sidebar_resize = None;
                        this.persist_sidebar_width();
                        cx.notify();
                    }),
                )
                .cursor(gpui::CursorStyle::ResizeLeftRight)
            }))
            .children(self.timeline_resize.is_some().then(|| {
                ui::Slider::drag_layer(
                    "timeline-height-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        let Some((start_y, start_height)) = this.timeline_resize else {
                            return;
                        };
                        let viewport_height: f32 = window.viewport_size().height.into();
                        let delta = f32::from(event.position.y) - start_y;
                        this.timeline_height_override =
                            Some(this.clamp_timeline_height(start_height - delta, viewport_height));
                        cx.notify();
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.timeline_resize = None;
                        cx.notify();
                    }),
                )
                .cursor(gpui::CursorStyle::ResizeRow)
            }))
            .children(self.zoom_slider_drag.then(|| {
                ui::Slider::drag_layer(
                    "timeline-zoom-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.apply_zoom_slider(event.position, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.zoom_slider_drag = false;
                        cx.notify();
                    }),
                )
            }))
            .children(self.minimap_drag.map(|drag| {
                div()
                    .id("timeline-minimap-drag")
                    .absolute()
                    .inset_0()
                    .cursor(match drag.kind {
                        timeline::MinimapDragKind::Move => gpui::CursorStyle::ClosedHand,
                        timeline::MinimapDragKind::Left | timeline::MinimapDragKind::Right => {
                            gpui::CursorStyle::ResizeLeftRight
                        }
                    })
            }))
            // The `PositionPad`s use it too: `createEventListenerMap(window,
            // {mousemove, mouseup})` is exactly what the pad's own press
            // installs (`ConfigSidebar.tsx:6264-6271`), and its release is
            // what closes the pad's undo bracket.
            .children(self.voice_eq_dragging().then(|| {
                ui::Slider::drag_layer(
                    "voice-eq-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.voice_eq_mouse_move(event.position, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.voice_eq_mouse_up(cx);
                    }),
                )
                .cursor(gpui::CursorStyle::ClosedHand)
            }))
            .children(self.pad_dragging().then(|| {
                ui::Slider::drag_layer(
                    "sidebar-pad-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.pad_mouse_move(event.position, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.pad_mouse_up(cx);
                    }),
                )
                .cursor(gpui::CursorStyle::Crosshair)
            }))
            // The canvas display drag: the source installs `mousemove` /
            // `mouseup` on `window` for the duration (`CEO.tsx:611-618`), so
            // a drag that leaves the letterboxed rect keeps tracking and the
            // release closes the undo bracket wherever it happens.
            .children(self.canvas_drag.as_ref().map(|drag| {
                let cursor = drag
                    .resize
                    .as_ref()
                    .map_or(gpui::CursorStyle::ClosedHand, |resize| {
                        if resize.dir_x == resize.dir_y {
                            gpui::CursorStyle::ResizeUpLeftDownRight
                        } else {
                            gpui::CursorStyle::ResizeUpRightDownLeft
                        }
                    });
                ui::Slider::drag_layer(
                    "canvas-display-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.canvas_mouse_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.canvas_mouse_up(window, cx);
                    }),
                )
                .cursor(cursor)
            }))
            .children(self.video_divider_drag.map(|_| {
                ui::Slider::drag_layer(
                    "video-divider-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.video_divider_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.video_divider_up(window, cx);
                    }),
                )
                .cursor(gpui::CursorStyle::ResizeLeftRight)
            }))
            .children(self.video_reframe.dragging().then(|| {
                ui::Slider::drag_layer(
                    "video-reframe-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.video_reframe_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.video_reframe_up(window, cx);
                    }),
                )
                .cursor(gpui::CursorStyle::ClosedHand)
            }))
            .children(self.shapes.drag.as_ref().map(|drag| {
                ui::Slider::drag_layer(
                    "canvas-shape-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.shape_drag_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.shape_drag_up(window, cx);
                    }),
                )
                .cursor(drag.cursor())
            }))
            // The open `KSelect` menu, painted last of all so it is over the
            // sidebar and the drag layers alike.
            .children(
                (!self.visual_ready() && !matches!(self.state, LoadState::Failed(_))).then(|| {
                    div()
                        .absolute()
                        .top(px(HEADER_HEIGHT))
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                }),
            )
            .children(self.with_style_controls(|this| this.render_sidebar_menu(cx)))
            .children(self.render_toolbar_menu(cx))
            .children(self.render_add_track_popover(cx))
            .children(self.render_shape_tool_popover(cx))
            .children(self.render_chapter_marks_panel(cx))
            .children(self.render_clip_speed_popover(window, cx))
            .children(self.render_transition_popover(cx))
            // The config sidebar's sliders take the same layer, for the same
            // reason -- and its release is what closes the undo bracket, so a
            // drag that ends outside the 32px row still records exactly one
            // history entry.
            .children(self.sidebar_dragging().then(|| {
                ui::Slider::drag_layer(
                    "sidebar-slider-drag",
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.sidebar_drag_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.sidebar_mouse_up(cx);
                    }),
                )
            }))
            .children(self.with_style_controls(|this| this.render_color_picker_popover(cx)))
            .children(self.render_presets_menu(cx))
            .children(self.render_style_presets_menu(cx))
            .children(self.render_preset_dialog(cx))
            // The clips overlays: import menu, record modal, and the card
            // drag's window-wide layer with its floating ghost.
            .children(self.render_clips_overlays(cx))
            // Crop mode is a modal: it goes over everything, including the
            // menu above.
            .children(self.render_crop_dialog(cx))
            .children(self.palette.view())
            // ...and its own pointer-capture stand-in over that, which is
            // `trackPointerSession`'s `setPointerCapture` + window listeners
            // (`Cropper.tsx:686-733`).
            .children(
                self.crop
                    .as_ref()
                    .and_then(|state| state.drag.as_ref())
                    .map(|drag| {
                        ui::Slider::drag_layer(
                            "crop-drag",
                            cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                                this.crop_mouse_move(event, window, cx);
                            }),
                            cx.listener(|this, _: &MouseUpEvent, window, cx| {
                                this.crop_mouse_up(window, cx);
                            }),
                        )
                        .cursor(drag.cursor())
                    }),
            )
    }
}

struct ImportedAudio {
    path: String,
    name: String,
    duration: f64,
}

fn import_audio_file(
    project_path: &std::path::Path,
    source: &std::path::Path,
) -> Result<ImportedAudio, String> {
    let extension = source
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .ok_or_else(|| t!("Audio file has no extension").to_string())?;
    const EXTENSIONS: &[&str] = &["mp3", "wav", "m4a", "ogg", "flac", "aac"];
    if !EXTENSIONS.contains(&extension.as_str()) {
        return Err(t!(
            "Unsupported audio format: .{extension}",
            extension = extension
        ));
    }
    if !source.exists() {
        return Err(t!("Audio file not found: {path}", path = source.display()));
    }
    let display_name = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Audio")
        .to_string();
    let audio_dir = project_path.join("assets").join("audio");
    std::fs::create_dir_all(&audio_dir)
        .map_err(|error| t!("Failed to create audio directory: {error}", error = error))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dest_name = format!("{stamp}.{extension}");
    let dest = audio_dir.join(&dest_name);
    std::fs::copy(source, &dest)
        .map_err(|error| t!("Failed to copy audio file: {error}", error = error))?;
    Ok(ImportedAudio {
        path: format!("assets/audio/{dest_name}"),
        name: display_name,
        duration: probe_audio_duration(&dest),
    })
}

fn aspect_ratio_eq(
    left: &Option<frameever_project::AspectRatio>,
    right: &Option<frameever_project::AspectRatio>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => std::mem::discriminant(left) == std::mem::discriminant(right),
        _ => false,
    }
}

fn non_clip_split_preview(
    kind: TrackKind,
    segment: &timeline::Segment,
    position: f64,
    x: f64,
    secs_per_pixel: f64,
) -> Option<(f64, bool)> {
    let duration = segment.end - segment.start;
    let left = (segment.start - position) / secs_per_pixel;
    let width = duration / secs_per_pixel;
    if width <= 0. {
        return None;
    }
    let local = ((x - left) / width) * duration;
    let min = edits::min_split_duration(kind);
    (local >= min && duration - local >= min).then_some((segment.start + local, false))
}

fn split_camera3d_segment(timeline: &mut TimelineConfiguration, index: usize, at: f64) -> bool {
    let Some(segment) = timeline.camera3d_segments.get(index).cloned() else {
        return false;
    };
    let duration = segment.end - segment.start;
    if at < 1.0 || duration - at < 1.0 {
        return false;
    }
    let start_pose = crate::editor_panels::start_pose(&segment);
    let mid_pose = crate::editor_panels::evaluate_pose(&segment, at);
    let end_pose = crate::editor_panels::end_pose(&segment);
    let easing =
        crate::editor_panels::MOTION_EASINGS[crate::editor_panels::motion_easing(&segment)];
    let cut = segment.start + at;

    let mut right = segment.clone();
    right.start = cut;
    right.end = segment.end;
    right.tracks = Default::default();
    crate::editor_panels::set_motion(&mut right, &mid_pose, &end_pose, (easing.2, easing.3));

    let Some(left) = timeline.camera3d_segments.get_mut(index) else {
        return false;
    };
    left.end = cut;
    left.tracks = Default::default();
    crate::editor_panels::set_motion(left, &start_pose, &mid_pose, (easing.2, easing.3));
    timeline.camera3d_segments.insert(index + 1, right);
    true
}

/// The instruction that actually produces a picture. `seek_to` and
/// `set_playhead_position` would move the playhead and render nothing --
/// the classic "the editor opened but the canvas is black" bug.
pub fn request_frame(instance: &EditorInstance, frame_number: u32, resolution: XY<u32>) {
    crate::editor_latency::mark(crate::editor_latency::Stage::Demand, frame_number, 0);
    instance
        .preview_tx
        .send_modify(|value| *value = Some((frame_number, EDITOR_PREVIEW_FPS, resolution)));
}

/// Wrap the flume sender the pump drains into an `EditorFrameCallback`.
///
/// The renderer is already latest-wins (it drains its mpsc with `try_recv` and
/// discards all but the newest, `editor.rs:242-312`), so a small bounded
/// channel that drops on a full queue is the right backpressure here.
pub fn make_frame_callback(
    tx: flume::Sender<(EditorFrameOutput, FrameLayout)>,
    stats: Arc<PumpStats>,
) -> frameever_editor::EditorFrameCallback {
    Box::new(move |output, layout| {
        stats.rendered.fetch_add(1, Ordering::Relaxed);
        if crate::editor_latency::enabled() {
            let frame_number = match &output {
                EditorFrameOutput::Rgba(frame) => frame.frame_number,
                EditorFrameOutput::Nv12(frame) => frame.frame_number,
                #[cfg(target_os = "macos")]
                EditorFrameOutput::Surface(frame) => frame.frame_number,
            };
            crate::editor_latency::mark(crate::editor_latency::Stage::Rendered, frame_number, 0);
        }
        #[cfg(target_os = "windows")]
        let sent = tx
            .send_timeout((output, layout), Duration::from_millis(100))
            .is_ok();
        #[cfg(not(target_os = "windows"))]
        let sent = tx.try_send((output, layout)).is_ok();

        if !sent {
            stats.dropped.fetch_add(1, Ordering::Relaxed);
        }
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn surface_preview_frame(
    frame: frameever_rendering::SurfaceFrame,
) -> EditorPreviewFrame {
    let raw = frame.pixel_buffer.as_ref() as *const cidre::cv::PixelBuf as CVPixelBufferRef;
    let pixel_buffer = unsafe { CVPixelBuffer::wrap_under_get_rule(raw) };
    EditorPreviewFrame::Surface(pixel_buffer)
}

/// [`frame_image`], timed. The pump calls this so the CPU conversion's cost is
/// a number rather than a hunch.
#[cfg(target_os = "macos")]
pub fn frame_image_timed(frame: &RenderedFrame, stats: &PumpStats) -> Option<Arc<RenderImage>> {
    let started = Instant::now();
    let image = frame_image(frame);
    stats
        .convert_nanos
        .fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    stats.convert_samples.fetch_add(1, Ordering::Relaxed);
    image
}

/// `hexToRgb` hands back RGBA bytes; `frameever_project::Color` is `[u16; 3]` and
/// the alpha lives on the background source, not on the swatch.
fn hex_to_color(rgba: [u8; 4]) -> frameever_project::Color {
    [rgba[0] as u16, rgba[1] as u16, rgba[2] as u16]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tied_caption_drag_stops_at_its_clip_piece() {
        let durations = [10.0, 10.0];
        let caption = |recording_clip| frameever_project::CaptionSegment {
            id: "caption-tied".into(),
            start: 12.0,
            end: 13.0,
            text: "typed".into(),
            words: Vec::new(),
            recording_clip,
        };
        let project = |recording_clip| {
            let mut project = ProjectConfiguration {
                timeline: Some(
                    serde_json::from_value(serde_json::json!({
                        "segments": [
                            { "recordingSegment": 1, "timescale": 1.0, "start": 0.0, "end": 10.0 },
                            { "recordingSegment": 0, "timescale": 1.0, "start": 4.0, "end": 14.0 }
                        ],
                        "zoomSegments": []
                    }))
                    .unwrap(),
                ),
                captions: Some(frameever_project::CaptionsData {
                    segments: vec![caption(recording_clip)],
                    source_timed: true,
                    ..Default::default()
                }),
                ..Default::default()
            };
            frameever_project::synchronize_captions(&mut project, &durations);
            project
        };

        let tied = project(Some(0));
        let item = &tied.timeline.as_ref().unwrap().caption_segments[0];
        assert_eq!((item.start, item.end), (18.0, 19.0));
        let window = crate::transcription::tied_caption_window(&tied, 0, &durations);
        assert_eq!(window, Some((10.0, 20.0)));
        let window = window.unwrap();

        let free = edits::DragBounds { min: 0., max: 20. };
        let DragKind::TrimStart { bounds, .. } = keep_drag_in_window(
            DragKind::TrimStart {
                start: 18.,
                bounds: edits::DragBounds { min: 0., max: 18.5 },
            },
            window,
        ) else {
            unreachable!()
        };
        assert_eq!((bounds.clamp(4.), bounds.clamp(12.)), (10., 12.));
        let DragKind::TrimEnd { bounds, .. } = keep_drag_in_window(
            DragKind::TrimEnd {
                end: 19.,
                bounds: edits::DragBounds {
                    min: 18.5,
                    max: 30.,
                },
            },
            window,
        ) else {
            unreachable!()
        };
        assert_eq!((bounds.clamp(25.), bounds.clamp(19.5)), (20., 19.5));
        let DragKind::Move { bounds, .. } = keep_drag_in_window(
            DragKind::Move {
                start: 18.,
                end: 19.,
                bounds: edits::DragBounds {
                    min: -18.,
                    max: 11.,
                },
            },
            window,
        ) else {
            unreachable!()
        };
        assert_eq!((bounds.clamp(-12.), bounds.clamp(5.)), (-8., 1.));
        let DragKind::TrimEnd { bounds, .. } = keep_drag_in_window(
            DragKind::TrimEnd {
                end: 19.,
                bounds: free,
            },
            window,
        ) else {
            unreachable!()
        };
        assert_eq!(bounds.max, 20.);

        let untied = project(None);
        assert_eq!(
            crate::transcription::tied_caption_window(&untied, 0, &durations),
            None
        );
    }

    #[test]
    fn both_halves_of_a_split_hand_added_caption_survive_a_new_transcript() {
        let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "start": 0.0, "end": 10.0, "timescale": 1.0 }],
                "zoomSegments": []
            },
            "captions": {
                "segments": [{ "id": "caption-1-a", "start": 4.0, "end": 6.0, "text": "Chapter two" }],
                "settings": { "enabled": true },
                "sourceTimed": true
            }
        }))
        .unwrap();
        frameever_project::synchronize_captions(&mut project, &[10.0]);

        assert!(split_caption_segment(&mut project, 0, 1.0, &[10.0]));
        let ids: Vec<String> = project
            .captions
            .as_ref()
            .unwrap()
            .segments
            .iter()
            .map(|segment| segment.id.clone())
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.iter().all(|id| id.starts_with("caption-")), "{ids:?}");

        crate::transcription::apply_caption_result(&mut project, Vec::new(), &[10.0], 10.0);
        assert_eq!(project.captions.as_ref().unwrap().segments.len(), 2);
    }

    #[test]
    fn both_halves_of_a_split_typed_caption_stay_typed() {
        let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [
                    { "recordingSegment": 0, "start": 0.0, "end": 10.0, "timescale": 1.0 }
                ],
                "zoomSegments": []
            },
            "captions": {
                "segments": [{ "id": "caption-typed", "start": 2.0, "end": 6.0, "text": "Typed" }],
                "settings": { "enabled": true },
                "sourceTimed": true
            }
        }))
        .unwrap();
        frameever_project::synchronize_captions(&mut project, &[10.0]);
        assert!(split_caption_segment(&mut project, 0, 2.0, &[10.0]));
        let halves = &project.captions.as_ref().unwrap().segments;
        assert_eq!(halves.len(), 2);
        assert!(halves.iter().all(crate::transcription::is_manual_caption));
    }

    #[test]
    fn a_tied_caption_inside_a_crossfade_of_its_own_clip_splits() {
        let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [
                    { "recordingSegment": 0, "start": 4.0, "end": 12.0, "timescale": 1.0 },
                    { "recordingSegment": 0, "start": 12.0, "end": 14.0, "timescale": 1.0 }
                ],
                "transitions": [{ "segmentIndex": 1, "type": "cross-fade", "duration": 1.0 }],
                "zoomSegments": []
            },
            "captions": {
                "segments": [{
                    "id": "caption-tail", "start": 12.2, "end": 13.8,
                    "text": "Held tail", "recordingSegment": 0
                }],
                "settings": { "enabled": true },
                "sourceTimed": true
            }
        }))
        .unwrap();
        frameever_project::synchronize_captions(&mut project, &[10.0]);
        let track = project.timeline.as_ref().unwrap().caption_segments[0].clone();
        assert!((track.start - 7.2).abs() < 1e-4 && (track.end - 8.8).abs() < 1e-4);

        assert!(split_caption_segment(
            &mut project,
            0,
            7.9 - track.start,
            &[10.0]
        ));
        let halves: Vec<_> = project
            .captions
            .as_ref()
            .unwrap()
            .segments
            .iter()
            .map(|segment| {
                let near = |time: f32| (f64::from(time) * 1000.0).round() / 1000.0;
                (
                    near(segment.start),
                    near(segment.end),
                    segment.recording_clip,
                )
            })
            .collect();
        assert_eq!(halves, [(12.2, 12.9, Some(0)), (12.9, 13.8, Some(0))]);
    }

    #[test]
    fn auto_zoom_loads_clicks_without_losing_take_indices() {
        let root =
            std::env::temp_dir().join(format!("frameever-auto-zoom-clicks-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let click = frameever_project::CursorClickEvent {
            active_modifiers: vec!["Shift".into()],
            cursor_num: 1,
            cursor_id: "pointer".into(),
            time_ms: 4000.0,
            down: true,
        };
        let events = frameever_project::CursorEvents {
            clicks: vec![click.clone()],
            moves: vec![frameever_project::CursorMoveEvent {
                active_modifiers: Vec::new(),
                cursor_id: "arrow".into(),
                time_ms: 4000.0,
                x: 0.5,
                y: 0.5,
            }],
        };
        std::fs::write(
            root.join("cursor.json"),
            serde_json::to_vec(&events).unwrap(),
        )
        .unwrap();
        std::fs::write(root.join("broken.json"), b"{\"clicks\":[").unwrap();
        let display = serde_json::json!({ "path": "display.mp4", "fps": 30 });
        let meta_path = root.join("recording-meta.json");
        std::fs::write(
            &meta_path,
            serde_json::to_vec(&serde_json::json!({
                "pretty_name": "Auto zoom test", "platform": "MacOS",
                "segments": [
                    { "display": display },
                    { "display": display, "cursor": "missing.json" },
                    { "display": display, "cursor": "broken.json" },
                    { "display": display, "cursor": "cursor.json" }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            load_recording_clicks(&root),
            vec![vec![], vec![], vec![], vec![click.clone()]]
        );
        std::fs::write(
            &meta_path,
            serde_json::to_vec(&serde_json::json!({
                "pretty_name": "Auto zoom test", "platform": "MacOS",
                "display": display, "cursor": "cursor.json"
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(load_recording_clicks(&root), vec![vec![click]]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_zooms_start_at_the_zoom_amount_settings_shows() {
        let settings = tempfile::tempdir().unwrap();
        let store = settings.path().join("store");
        for (contents, expected) in [
            (r#"{ "general_settings": {} }"#, 2.0),
            (
                r#"{ "general_settings": { "defaultZoomAmount": null } }"#,
                2.0,
            ),
            (
                r#"{ "general_settings": { "defaultZoomAmount": 2.5 } }"#,
                2.5,
            ),
        ] {
            std::fs::write(&store, contents).unwrap();
            crate::store::set_test_tauri_store_path(Some(store.clone()));
            let shown = crate::store::GeneralSettings::load().new_zoom_amount();
            let amount = new_zoom_amount(frameever_project::auto_zoom::AUTO_ZOOM_VERSION);
            crate::store::set_test_tauri_store_path(None);
            assert_eq!(f64::from(shown), expected, "{contents}");
            assert_eq!(amount, expected, "{contents}");
        }
    }

    #[test]
    #[ignore = "set FRAMEEVER_AUTO_ZOOM_BENCH_PROJECT to a disposable recording bundle"]
    fn auto_zoom_click_loading_benchmark() {
        let path = PathBuf::from(std::env::var_os("FRAMEEVER_AUTO_ZOOM_BENCH_PROJECT").unwrap());
        let meta = RecordingMeta::load_for_project(&path).unwrap();
        let RecordingMetaInner::Studio(studio) = &meta.inner else {
            panic!("benchmark requires a Studio recording");
        };
        let full_events = || match &**studio {
            StudioRecordingMeta::SingleSegment { segment } => {
                let mut events = segment.cursor.as_ref().map_or_else(
                    frameever_project::CursorEvents::default,
                    |cursor| {
                        frameever_project::CursorEvents::load_from_file(&meta.path(cursor)).unwrap()
                    },
                );
                studio.stabilize_cursor_shapes(None, &mut events);
                vec![events.clicks]
            }
            StudioRecordingMeta::MultipleSegments { inner } => inner
                .segments
                .iter()
                .map(|segment| segment.cursor_events(&meta).clicks)
                .collect(),
        };
        let times = |clips: Vec<Vec<frameever_project::CursorClickEvent>>| {
            clips
                .into_iter()
                .map(|clicks| {
                    clicks
                        .into_iter()
                        .map(|click| click.time_ms)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(times(full_events()), times(load_recording_clicks(&path)));
        for round in 0..7 {
            for full in if round % 2 == 0 {
                [true, false]
            } else {
                [false, true]
            } {
                let start = std::time::Instant::now();
                let clicks = if full {
                    full_events()
                } else {
                    load_recording_clicks(&path)
                };
                std::hint::black_box(&clicks);
                println!(
                    "round={round} full_events={full} elapsed_ms={:.3}",
                    start.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
    }

    #[test]
    fn importing_short_audio_keeps_source_and_probes_copied_duration() {
        let root = std::env::temp_dir().join(format!(
            "frameever-gpui-short-audio-import-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("short.wav");
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&32_036_u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&8_000_u32.to_le_bytes());
        wav.extend_from_slice(&16_000_u32.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&32_000_u32.to_le_bytes());
        wav.resize(32_044, 0);
        std::fs::write(&source, &wav).unwrap();
        let project = root.join("project.ever");
        let imported = import_audio_file(&project, &source).unwrap();
        assert!((imported.duration - 2.0).abs() < 0.001);
        assert_eq!(imported.name, "short");
        assert_eq!(std::fs::read(&source).unwrap(), wav);
        assert_eq!(std::fs::read(project.join(imported.path)).unwrap(), wav);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn add_track_tray_and_tiles_animate_in_sequence_and_settle() {
        let total = ADD_TRACK_TRAY_ANIMATION.as_millis() as f32;
        let at = |ms: f32| ms / total;
        let near = |value: f32, target: f32| (value - target).abs() < 1e-3;

        assert!(near(add_track_tray_progress(0.), 0.));
        assert!(add_track_tray_progress(at(100.)) > 0.6);
        assert!(near(add_track_tray_progress(at(ADD_TRACK_TRAY_IN_MS)), 1.));
        assert!(near(add_track_tray_progress(1.), 1.));

        let last = ADD_TRACK_OPTIONS.len() - 1;
        assert!(near(add_track_tile_progress(0., 0), 0.));
        assert!(near(
            add_track_tile_progress(at(ADD_TRACK_TILE_DELAY_MS), 0),
            0.
        ));
        assert!(add_track_tile_progress(at(ADD_TRACK_TILE_DELAY_MS + 100.), 0) > 0.5);
        assert!(
            near(
                add_track_tile_progress(at(ADD_TRACK_TILE_DELAY_MS + 100.), last),
                0.
            ),
            "the last tile must still be waiting while the first is halfway in"
        );
        let overshoot = (0..=100)
            .map(|step| add_track_tile_progress(at(ADD_TRACK_TILE_DELAY_MS + step as f32 * 3.2), 0))
            .fold(0f32, f32::max);
        assert!(overshoot > 1.05 && overshoot < 1.2, "{overshoot}");
        assert!(near(add_track_tile_progress(1., last), 1.));
        assert!(
            ADD_TRACK_TILE_DELAY_MS
                + last as f32 * ADD_TRACK_TILE_STAGGER_MS
                + ADD_TRACK_TILE_IN_MS
                <= total
        );
    }

    #[test]
    fn non_clip_split_preview_respects_track_limits_in_scrolled_timelines() {
        let segment = timeline::Segment {
            start: 10.,
            end: 14.,
            lane: 0,
            detail: timeline::SegmentDetail::Zoom {
                amount: 2.,
                automatic: false,
            },
        };
        for (kind, near_edge, middle) in [
            (TrackKind::Zoom, 0.75, 1.),
            (TrackKind::ThreeD, 0.75, 1.),
            (TrackKind::Audio, 0.4, 0.5),
            (TrackKind::Caption, 0.4, 0.5),
            (TrackKind::Keyboard, 0.2, 0.4),
        ] {
            for (local, valid) in [
                (near_edge, false),
                (middle, true),
                (2., true),
                (4. - middle, true),
                (4. - near_edge, false),
            ] {
                let time = segment.start + local;
                let preview = non_clip_split_preview(kind, &segment, 8., (time - 8.) / 0.25, 0.25);
                assert_eq!(
                    preview,
                    valid.then_some((time, false)),
                    "{kind:?} at {local}"
                );
            }
        }
    }

    #[test]
    fn caption_split_and_delete_update_the_source_master() {
        let words = vec![
            frameever_project::CaptionWord {
                text: "hello".into(),
                start: 1.0,
                end: 2.0,
            },
            frameever_project::CaptionWord {
                text: "world".into(),
                start: 3.0,
                end: 4.0,
            },
        ];
        let track = frameever_project::CaptionTrackSegment {
            id: "spoken".into(),
            start: 1.0,
            end: 4.0,
            text: "hello world".into(),
            words: words.clone(),
            fade_duration_override: None,
            linger_duration_override: None,
            position_override: None,
            color_override: None,
            background_color_override: None,
            font_size_override: None,
        };
        let mut project = ProjectConfiguration {
            timeline: Some(TimelineConfiguration {
                segments: vec![frameever_project::TimelineSegment {
                    recording_clip: 0,
                    start: 0.0,
                    end: 10.0,
                    timescale: 1.0,
                    name: None,
                    speed_audio_mode: None,
                    hide_cursor: None,
                    voice_eq: None,
                    volume: None,
                }],
                transitions: Vec::new(),
                zoom_segments: Vec::new(),
                scene_segments: Vec::new(),
                mask_segments: Vec::new(),
                text_segments: Vec::new(),
                caption_segments: vec![track],
                keyboard_segments: Vec::new(),
                audio_segments: Vec::new(),
                camera3d_segments: Vec::new(),
                video: Default::default(),
                style_segments: Vec::new(),
                image_segments: Vec::new(),
                shape_segments: Vec::new(),
            }),
            captions: Some(frameever_project::CaptionsData {
                segments: vec![frameever_project::CaptionSegment {
                    id: "spoken".into(),
                    start: 1.0,
                    end: 4.0,
                    text: "hello world".into(),
                    words,
                    recording_clip: None,
                }],
                source_timed: true,
                ..Default::default()
            }),
            ..Default::default()
        };

        assert!(split_caption_segment(&mut project, 0, 1.5, &[10.0]));
        frameever_project::synchronize_captions(&mut project, &[10.0]);
        let captions = project.captions.as_ref().unwrap();
        assert_eq!(captions.segments.len(), 2);
        assert_eq!(captions.segments[0].text, "hello");
        assert_eq!(captions.segments[1].text, "world");
        assert_eq!(project.timeline.as_ref().unwrap().caption_segments.len(), 2);

        assert!(delete_caption_segments(&mut project, &[1]));
        frameever_project::synchronize_captions(&mut project, &[10.0]);
        assert_eq!(project.captions.as_ref().unwrap().segments.len(), 1);
        assert_eq!(project.timeline.as_ref().unwrap().caption_segments.len(), 1);
    }

    #[test]
    fn a_duplicated_caption_gets_its_own_source_and_survives_a_resync() {
        let word = |text: &str, start: f32, end: f32| frameever_project::CaptionWord {
            text: text.into(),
            start,
            end,
        };
        let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "timescale": 1.0, "start": 2.0, "end": 12.0 }],
                "zoomSegments": []
            }
        }))
        .unwrap();
        project.captions = Some(frameever_project::CaptionsData {
            segments: vec![frameever_project::CaptionSegment {
                id: "spoken".into(),
                start: 3.0,
                end: 6.0,
                text: "hello world".into(),
                words: vec![word("hello", 3.0, 4.0), word("world", 5.0, 6.0)],
                recording_clip: None,
            }],
            source_timed: true,
            ..Default::default()
        });
        frameever_project::synchronize_captions(&mut project, &[12.0]);
        let timeline = project.timeline.as_mut().unwrap();
        timeline.caption_segments[0].position_override = Some("top".into());
        let pasted =
            edits::duplicate_segments(timeline, &Selection::single(TrackKind::Caption, 0), 10.0)
                .unwrap();

        let ids = add_pasted_caption_sources(&mut project, &pasted.indices, &[12.0]);
        frameever_project::synchronize_captions(&mut project, &[12.0]);

        let sources = &project.captions.as_ref().unwrap().segments;
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[1].id, ids[0]);
        assert_eq!((sources[1].start, sources[1].end), (6.0, 9.0));
        assert_eq!(sources[1].words[1].start, 8.0);
        let track = &project.timeline.as_ref().unwrap().caption_segments;
        assert_eq!(track.len(), 2);
        assert_eq!((track[1].start, track[1].end), (4.0, 7.0));
        assert_eq!(track[1].text, "hello world");
        assert_eq!(track[1].position_override.as_deref(), Some("top"));
    }

    #[test]
    fn caption_split_delete_survives_a_repeated_trimmed_edl() {
        let mut project = ProjectConfiguration {
            timeline: Some(TimelineConfiguration {
                segments: vec![
                    frameever_project::TimelineSegment {
                        recording_clip: 0,
                        start: 0.5,
                        end: 4.5,
                        timescale: 1.0,
                        name: None,
                        speed_audio_mode: None,
                        hide_cursor: None,
                        voice_eq: None,
                        volume: None,
                    },
                    frameever_project::TimelineSegment {
                        recording_clip: 0,
                        start: 0.5,
                        end: 4.5,
                        timescale: 1.0,
                        name: None,
                        speed_audio_mode: None,
                        hide_cursor: None,
                        voice_eq: None,
                        volume: None,
                    },
                ],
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
            }),
            captions: Some(frameever_project::CaptionsData {
                segments: vec![frameever_project::CaptionSegment {
                    id: "spoken".into(),
                    start: 1.0,
                    end: 4.0,
                    text: "hello world".into(),
                    words: vec![
                        frameever_project::CaptionWord {
                            text: "hello".into(),
                            start: 1.0,
                            end: 2.0,
                        },
                        frameever_project::CaptionWord {
                            text: "world".into(),
                            start: 3.0,
                            end: 4.0,
                        },
                    ],
                    recording_clip: None,
                }],
                source_timed: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        frameever_project::synchronize_captions(&mut project, &[10.0]);
        assert_eq!(
            project.timeline.as_ref().unwrap().caption_segments[0].id,
            "spoken::edl0"
        );

        assert!(split_caption_segment(&mut project, 0, 1.5, &[10.0]));
        let tail_source_id = project.captions.as_ref().unwrap().segments[1].id.clone();
        assert_ne!(tail_source_id, "spoken");
        assert_eq!(
            frameever_project::source_caption_id(&tail_source_id),
            tail_source_id
        );
        assert_eq!(
            project.timeline.as_ref().unwrap().caption_segments[1].id,
            tail_source_id
        );

        frameever_project::synchronize_captions(&mut project, &[10.0]);
        assert_eq!(project.timeline.as_ref().unwrap().caption_segments.len(), 4);
        let tail_index = project
            .timeline
            .as_ref()
            .unwrap()
            .caption_segments
            .iter()
            .position(|segment| frameever_project::source_caption_id(&segment.id) == tail_source_id)
            .unwrap();
        assert!(delete_caption_segments(&mut project, &[tail_index]));
        frameever_project::synchronize_captions(&mut project, &[10.0]);

        assert_eq!(project.captions.as_ref().unwrap().segments.len(), 1);
        assert_eq!(project.captions.as_ref().unwrap().segments[0].id, "spoken");
        let remaining = &project.timeline.as_ref().unwrap().caption_segments;
        assert_eq!(remaining.len(), 2);
        assert!(
            remaining
                .iter()
                .all(|segment| frameever_project::source_caption_id(&segment.id) == "spoken")
        );
    }

    #[test]
    fn responsive_editor_fits_the_intel_visible_workarea() {
        let layout = EditorVerticalLayout::new(652., DEFAULT_TIMELINE_HEIGHT);
        assert_eq!(layout.player_min_height, MIN_PLAYER_HEIGHT);
        assert_eq!(layout.timeline_height, DEFAULT_TIMELINE_HEIGHT);
        assert_eq!(editor_player_width(992., SIDEBAR_WIDTH), 606.);
    }

    #[test]
    fn responsive_editor_hugs_its_rows_and_still_fits_a_short_viewport() {
        let row = |kind| timeline::TrackRow { kind, lane: 0 };
        let scratch = [
            row(TrackKind::Clip),
            row(TrackKind::Zoom),
            row(TrackKind::Caption),
            row(TrackKind::Audio),
        ];
        assert_eq!(timeline::hug_height(&scratch), 224.);
        assert_eq!(timeline::hug_height(&[]), timeline::MIN_HUG_HEIGHT);
        for rows in 1..12usize {
            let mut kinds = vec![row(TrackKind::Clip)];
            kinds.extend(std::iter::repeat_n(row(TrackKind::Audio), rows - 1));
            let hug = timeline::hug_height(&kinds);
            assert_eq!(
                EditorVerticalLayout::new(1200., hug).timeline_height,
                hug,
                "{rows} rows should hug exactly on a tall window"
            );
            let layout = EditorVerticalLayout::new(652., hug);
            assert!(
                layout.player_min_height + layout.timeline_height + HEADER_HEIGHT + 8. <= 652.001
            );
        }
    }

    #[test]
    fn responsive_editor_restores_the_preferred_split_after_resize() {
        let preferred = 500.;
        let sizes = [1200., 652., 600., 480., 1200.];
        let layouts = sizes.map(|height| EditorVerticalLayout::new(height, preferred));
        assert_eq!(layouts[0].timeline_height, preferred);
        assert_eq!(layouts[1].timeline_height, 280.);
        assert_eq!(layouts[4].timeline_height, preferred);
        for (height, layout) in sizes.into_iter().zip(layouts) {
            assert!(layout.player_min_height > 156.);
            assert!(layout.timeline_height > 160.);
            assert!(
                layout.player_min_height + layout.timeline_height + HEADER_HEIGHT + 8.
                    <= height + 0.001
            );
        }
    }

    #[test]
    fn responsive_editor_clamps_both_ends_of_the_resize_gesture() {
        for height in [480., 600., 652., 800., 1200.] {
            let low = EditorVerticalLayout::new(height, -1000.);
            let high = EditorVerticalLayout::new(height, 10000.);
            assert!(low.timeline_height <= high.timeline_height);
            assert!(low.timeline_height > 0.);
            assert!(
                high.player_min_height + high.timeline_height + HEADER_HEIGHT + 8.
                    <= height + 0.001
            );
        }
        // The floor is one visible row, which is what lets a two-track project
        // hug instead of padding the card out to the reference split.
        assert_eq!(
            EditorVerticalLayout::new(800., -1000.).timeline_height,
            timeline::MIN_HUG_HEIGHT
        );
        assert_eq!(
            EditorVerticalLayout::new(800., 10000.).timeline_height,
            428.
        );
    }

    #[test]
    fn sidebar_resize_keeps_the_inspector_between_its_limits_and_the_player_usable() {
        assert_eq!(clamp_sidebar_width(500., 1600.), 500.);
        assert_eq!(clamp_sidebar_width(100., 1600.), SIDEBAR_WIDTH);
        assert_eq!(clamp_sidebar_width(9000., 1600.), SIDEBAR_MAX_WIDTH);
        assert_eq!(clamp_sidebar_width(600., 1000.), 1000. - MIN_PLAYER_WIDTH);
        assert_eq!(clamp_sidebar_width(600., 700.), SIDEBAR_WIDTH);
        assert_eq!(editor_player_width(1600., 500.), 1100.);
    }

    #[test]
    fn sidebar_resize_keys_widen_left_narrow_right_and_jump_to_the_ends() {
        let step = SIDEBAR_KEY_STEP;
        assert_eq!(
            keyboard_sidebar_width(400., "left", false),
            Some(400. + step)
        );
        assert_eq!(
            keyboard_sidebar_width(400., "right", false),
            Some(400. - step)
        );
        assert_eq!(
            keyboard_sidebar_width(400., "left", true),
            Some(400. + step * 4.)
        );
        assert_eq!(
            keyboard_sidebar_width(400., "home", false),
            Some(SIDEBAR_WIDTH)
        );
        assert_eq!(
            keyboard_sidebar_width(400., "end", false),
            Some(SIDEBAR_MAX_WIDTH)
        );
        assert_eq!(keyboard_sidebar_width(400., "up", false), None);
    }

    #[test]
    fn responsive_editor_preserves_the_spacious_layout() {
        let layout = EditorVerticalLayout::new(800., DEFAULT_TIMELINE_HEIGHT);
        assert_eq!(layout.player_min_height, MIN_PLAYER_HEIGHT);
        assert_eq!(layout.timeline_height, DEFAULT_TIMELINE_HEIGHT);
        for windows in [false, true] {
            for captions in [false, true] {
                assert!(!compact_header_controls(1275., windows, captions));
            }
        }
    }

    #[test]
    fn responsive_editor_reserves_space_for_windows_controls_and_captions() {
        assert!(compact_header_controls(992., true, true));
        assert!(!compact_header_controls(992., true, false));
        assert!(!compact_header_controls(992., false, true));
        assert!(compact_header_controls(800., true, false));
        assert!(compact_header_controls(800., false, true));
        assert_eq!(editor_player_width(800., SIDEBAR_WIDTH), 414.);
    }

    fn open_sidebar_menu_for_test(
        kind: crate::editor_tabs::SidebarMenu,
    ) -> Option<crate::editor_tabs::OpenMenu> {
        Some(crate::editor_tabs::OpenMenu {
            kind,
            state: ui::MenuState::new(
                point(px(12.), px(24.)),
                &[
                    ui::MenuItem::new("First", true),
                    ui::MenuItem::new("Second", false),
                ],
            ),
        })
    }

    #[test]
    fn indexed_sidebar_menus_are_dismissed_when_their_target_can_change() {
        use crate::editor_tabs::SidebarMenu;

        for kind in [
            SidebarMenu::TextFontFamily(0),
            SidebarMenu::TextWeight(1),
            SidebarMenu::Camera3DEasing(5),
        ] {
            let mut menu = open_sidebar_menu_for_test(kind);
            dismiss_indexed_sidebar_menu(&mut menu);
            assert!(menu.is_none(), "{kind:?}");
        }
    }

    #[test]
    fn indexed_sidebar_menu_invalidation_preserves_global_menu_navigation() {
        use crate::editor_tabs::SidebarMenu;

        for kind in [
            SidebarMenu::BackgroundCornerStyle,
            SidebarMenu::BackgroundPaddingMode,
            SidebarMenu::CameraBlur,
            SidebarMenu::CameraShape,
            SidebarMenu::CameraCornerStyle,
            SidebarMenu::AudioStereo,
            SidebarMenu::CaptionModel,
            SidebarMenu::CaptionLanguage,
            SidebarMenu::CaptionFont,
            SidebarMenu::CaptionHighlightStyle,
            SidebarMenu::CaptionPosition,
            SidebarMenu::CaptionAnimation,
            SidebarMenu::CaptionWeight,
            SidebarMenu::KeyboardFont,
            SidebarMenu::KeyboardPosition,
            SidebarMenu::KeyboardWeight,
        ] {
            let mut menu = open_sidebar_menu_for_test(kind);
            let state = &mut menu.as_mut().unwrap().state;
            assert_eq!(state.on_key("down"), ui::MenuKey::Moved);
            let expected = state.clone();
            dismiss_indexed_sidebar_menu(&mut menu);
            let remaining = menu.as_mut().unwrap();
            assert_eq!(remaining.kind, kind);
            assert_eq!(remaining.state, expected);
            assert_eq!(remaining.state.on_key("enter"), ui::MenuKey::Commit(1));
        }
    }

    #[test]
    fn indexed_sidebar_menu_cannot_retarget_after_delete_or_history_change() {
        use crate::editor_tabs::SidebarMenu;

        let mut project = ProjectConfiguration {
            timeline: Some(TimelineConfiguration {
                style_segments: Vec::new(),
                image_segments: Vec::new(),
                shape_segments: Vec::new(),
                segments: Vec::new(),
                transitions: Vec::new(),
                zoom_segments: Vec::new(),
                scene_segments: Vec::new(),
                mask_segments: Vec::new(),
                text_segments: Vec::new(),
                caption_segments: Vec::new(),
                keyboard_segments: Vec::new(),
                audio_segments: Vec::new(),
                camera3d_segments: vec![
                    edits::default_camera3d_segment(0.0, 2.0),
                    edits::default_camera3d_segment(2.0, 4.0),
                ],
                video: Default::default(),
            }),
            ..Default::default()
        };
        let mut history = ProjectHistory::new(project.clone());
        let mut menu = open_sidebar_menu_for_test(SidebarMenu::Camera3DEasing(0));
        assert_eq!(
            menu.as_mut().unwrap().state.on_key("backspace"),
            ui::MenuKey::Ignored
        );
        assert!(edits::delete_segments(
            project.timeline.as_mut().unwrap(),
            TrackKind::ThreeD,
            &[0],
        ));
        assert_eq!(
            project.timeline.as_ref().unwrap().camera3d_segments[0].start,
            2.0
        );
        dismiss_indexed_sidebar_menu(&mut menu);
        assert!(menu.is_none());
        history.record(&project);

        menu = open_sidebar_menu_for_test(SidebarMenu::Camera3DEasing(0));
        project = history.undo().unwrap().clone();
        assert_eq!(
            project.timeline.as_ref().unwrap().camera3d_segments[0].start,
            0.0
        );
        dismiss_indexed_sidebar_menu(&mut menu);
        assert!(menu.is_none());

        menu = open_sidebar_menu_for_test(SidebarMenu::Camera3DEasing(1));
        project = history.redo().unwrap().clone();
        assert_eq!(
            project.timeline.as_ref().unwrap().camera3d_segments.len(),
            1
        );
        dismiss_indexed_sidebar_menu(&mut menu);
        assert!(menu.is_none());
    }

    #[test]
    fn playback_shortcut_is_reserved_for_bare_space_outside_text_fields_and_menus() {
        let space = gpui::Keystroke::parse("space").unwrap();
        assert!(is_playback_shortcut(&space, false, false));
        assert!(!is_playback_shortcut(&space, true, false));
        assert!(!is_playback_shortcut(&space, false, true));
        for key in [
            "enter",
            "s",
            "shift-space",
            "cmd-space",
            "ctrl-space",
            "alt-space",
        ] {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            assert!(!is_playback_shortcut(&keystroke, false, false), "{key}");
        }
    }

    #[test]
    fn arrows_step_the_playhead_only_when_nothing_else_takes_them() {
        let key = |text: &'static str| gpui::Keystroke::parse(text).unwrap();
        let free = ArrowKeyOwners::default();
        assert_eq!(playhead_step_frames(&key("left"), free), Some(-1));
        assert_eq!(playhead_step_frames(&key("right"), free), Some(1));
        assert_eq!(playhead_step_frames(&key("shift-left"), free), Some(-10));
        assert_eq!(playhead_step_frames(&key("shift-right"), free), Some(10));
        for owners in [
            ArrowKeyOwners {
                text_input: true,
                ..free
            },
            ArrowKeyOwners {
                canvas_selection: true,
                ..free
            },
            ArrowKeyOwners { menu: true, ..free },
            ArrowKeyOwners {
                lane_reorder: true,
                ..free
            },
        ] {
            assert_eq!(playhead_step_frames(&key("left"), owners), None);
            assert_eq!(playhead_step_frames(&key("right"), owners), None);
        }
        for text in ["up", "down", "cmd-right", "ctrl-left", "alt-right", "space"] {
            assert_eq!(playhead_step_frames(&key(text), free), None, "{text}");
        }
    }

    #[test]
    fn home_and_end_jump_the_playhead_only_when_nothing_else_takes_them() {
        let key = |text: &'static str| gpui::Keystroke::parse(text).unwrap();
        let free = ArrowKeyOwners::default();
        assert_eq!(
            playhead_boundary(&key("home"), free),
            Some(PlayheadBoundary::Start)
        );
        assert_eq!(
            playhead_boundary(&key("end"), free),
            Some(PlayheadBoundary::End)
        );
        for owners in [
            ArrowKeyOwners {
                text_input: true,
                ..free
            },
            ArrowKeyOwners {
                canvas_selection: true,
                ..free
            },
            ArrowKeyOwners { menu: true, ..free },
            ArrowKeyOwners {
                lane_reorder: true,
                ..free
            },
        ] {
            assert_eq!(playhead_boundary(&key("home"), owners), None);
            assert_eq!(playhead_boundary(&key("end"), owners), None);
        }
        for text in [
            "shift-home",
            "ctrl-end",
            "alt-home",
            "cmd-end",
            "left",
            "up",
            "space",
        ] {
            assert_eq!(playhead_boundary(&key(text), free), None, "{text}");
        }
    }

    #[test]
    fn shift_up_and_down_jump_between_chapter_markers_only_when_nothing_else_takes_them() {
        let key = |text: &'static str| gpui::Keystroke::parse(text).unwrap();
        let free = ArrowKeyOwners::default();
        assert_eq!(
            chapter_jump(&key("shift-up"), free),
            Some(ChapterJump::Previous)
        );
        assert_eq!(
            chapter_jump(&key("shift-down"), free),
            Some(ChapterJump::Next)
        );
        for owners in [
            ArrowKeyOwners {
                text_input: true,
                ..free
            },
            ArrowKeyOwners {
                canvas_selection: true,
                ..free
            },
            ArrowKeyOwners { menu: true, ..free },
        ] {
            assert_eq!(chapter_jump(&key("shift-down"), owners), None);
        }
        for text in [
            "up",
            "down",
            "ctrl-shift-down",
            "alt-shift-up",
            "shift-left",
        ] {
            assert_eq!(chapter_jump(&key(text), free), None, "{text}");
        }
    }

    #[test]
    fn a_chapter_jump_lands_on_the_nearest_marker_past_the_playhead() {
        let markers = [2.0, 5.0, 9.0];
        assert_eq!(
            adjacent_chapter(&markers, 0.0, ChapterJump::Next),
            Some(2.0)
        );
        assert_eq!(
            adjacent_chapter(&markers, 5.0, ChapterJump::Next),
            Some(9.0)
        );
        assert_eq!(
            adjacent_chapter(&markers, 5.004, ChapterJump::Next),
            Some(9.0)
        );
        assert_eq!(adjacent_chapter(&markers, 9.0, ChapterJump::Next), None);
        assert_eq!(
            adjacent_chapter(&markers, 5.0, ChapterJump::Previous),
            Some(2.0)
        );
        assert_eq!(
            adjacent_chapter(&markers, 6.0, ChapterJump::Previous),
            Some(5.0)
        );
        assert_eq!(adjacent_chapter(&markers, 2.0, ChapterJump::Previous), None);
        assert_eq!(adjacent_chapter(&[], 2.0, ChapterJump::Next), None);
    }

    #[test]
    fn full_screen_preview_keys_map_to_exit_play_and_step() {
        let key = |text: &'static str| gpui::Keystroke::parse(text).unwrap();
        assert_eq!(full_screen_key(&key("escape")), Some(FullScreenKey::Exit));
        assert_eq!(full_screen_key(&key("f")), Some(FullScreenKey::Exit));
        assert_eq!(full_screen_key(&key("space")), None);
        assert_eq!(full_screen_key(&key("left")), Some(FullScreenKey::Step(-1)));
        assert_eq!(full_screen_key(&key("right")), Some(FullScreenKey::Step(1)));
        assert_eq!(
            full_screen_key(&key("shift-right")),
            Some(FullScreenKey::Step(10))
        );
        assert_eq!(full_screen_key(&key("ctrl-f")), None);
        assert_eq!(full_screen_key(&key("s")), None);
    }

    #[test]
    fn a_playhead_step_moves_whole_frames_and_stays_on_the_timeline() {
        assert_eq!(stepped_playhead(1.0, 10.0, 1), 61.0 / 60.0);
        assert_eq!(stepped_playhead(1.0, 10.0, -10), 50.0 / 60.0);
        assert_eq!(stepped_playhead(1.004, 10.0, 1), 61.0 / 60.0);
        assert_eq!(stepped_playhead(0.0, 10.0, -1), 0.0);
        assert_eq!(stepped_playhead(9.99, 10.0, 10), 10.0);
    }

    /// `default_editor_preview_resolution()` is asserted to be 1248x702 in the
    /// Tauri app itself (`lib.rs:192-194`); the render size of a display
    /// recording follows from it.
    #[test]
    fn preview_resolution_matches_the_tauri_editor() {
        let base = default_preview_resolution();
        assert_eq!((base.x, base.y), (1248, 702));
        assert_eq!(
            preview_resolution(crate::store::EditorPreviewQuality::Full),
            XY::new(1920, 1080)
        );
        assert_eq!(
            preview_resolution(crate::store::EditorPreviewQuality::Quarter),
            XY::new(480, 270)
        );
    }

    #[test]
    fn a_half_frame_on_a_high_density_canvas_is_redrawn_until_the_canvas_size_lands() {
        let mut project = ProjectConfiguration::default();
        let options = frameever_rendering::RenderOptions {
            camera_size: None,
            screen_size: XY::new(3024, 1964),
            preserve_screen_alpha: false,
        };
        for padding in [0.0, 10.0, 30.0] {
            project.background.padding = padding;
            let half = frameever_rendering::ProjectUniforms::get_output_size(
                &options,
                &project,
                default_preview_resolution(),
            );
            let half = (half.0 as f32, half.1 as f32);
            for logical in [(640., 400.), (1018., 702.), (1436., 933.), (2560., 1440.)] {
                let (width, height) = letterbox(logical, half);
                let canvas = [(width * 2.).round() as u32, (height * 2.).round() as u32];
                assert!(
                    sharp_preview_needed(canvas, half),
                    "{padding} {logical:?}: a 2x canvas magnifies the Half frame"
                );
                let sharp = frameever_rendering::ProjectUniforms::get_output_size(
                    &options,
                    &project,
                    XY::new(canvas[0], canvas[1]),
                );
                assert!(
                    !sharp_preview_needed(canvas, (sharp.0 as f32, sharp.1 as f32)),
                    "{padding} {logical:?}: {sharp:?} must cover {canvas:?} or the redraw repeats"
                );
            }
        }
    }

    #[test]
    fn a_request_past_the_end_counts_as_answered_by_the_last_frame() {
        assert_eq!(last_preview_frame(0.0), None);
        assert_eq!(last_preview_frame(1.0), Some(59));
        assert_eq!(last_preview_frame(1.01), Some(60));
    }

    #[test]
    fn a_frame_drawn_at_or_above_the_canvas_size_needs_no_redraw() {
        assert!(!sharp_preview_needed([1200, 700], (1248., 702.)));
        assert!(!sharp_preview_needed([1000, 650], (1018., 702.)));
        assert!(!sharp_preview_needed([0, 0], (1018., 702.)));
        assert!(sharp_preview_needed([1436, 990], (1018., 702.)));
    }

    #[test]
    fn letterbox_fits_a_wide_frame_by_width() {
        // A 1080x702 frame (aspect 1.538) in a 1000x900 container (aspect
        // 1.117 after padding): the frame is wider, so width wins.
        let (width, height) = letterbox((1000., 900.), (1080., 702.));
        assert_eq!(width, 992.);
        assert!((height - 992. / (1080. / 702.)).abs() < 0.001);
        assert!(height <= 892.);
    }

    #[test]
    fn letterbox_fits_a_tall_frame_by_height() {
        // A 720x1280 frame in a wide container: height wins.
        let (width, height) = letterbox((1000., 400.), (720., 1280.));
        assert_eq!(height, 392.);
        assert!((width - 392. * (720. / 1280.)).abs() < 0.001);
        assert!(width <= 992.);
    }

    #[test]
    fn letterbox_never_goes_negative() {
        // A container smaller than its own padding.
        let (width, height) = letterbox((4., 2.), (1920., 1080.));
        assert_eq!((width, height), (0., 0.));
    }

    #[test]
    fn letterbox_falls_back_to_the_container_aspect_for_a_degenerate_frame() {
        let (width, height) = letterbox((1000., 500.), (0., 0.));
        assert_eq!(width, 992.);
        assert!((width / height - 992. / 492.).abs() < 0.001);
    }

    #[test]
    fn animated_frame_layout_does_not_invalidate_editor_during_playback() {
        assert!(!frame_layout_requires_editor_invalidation(
            false, true, true, false
        ));
        assert!(!frame_layout_requires_editor_invalidation(
            false, true, false, false
        ));
        assert!(!frame_layout_requires_editor_invalidation(
            false, false, false, false
        ));
        assert!(frame_layout_requires_editor_invalidation(
            false, false, true, false
        ));
        assert!(frame_layout_requires_editor_invalidation(
            true, true, true, false
        ));
        assert!(frame_layout_requires_editor_invalidation(
            false, true, false, true
        ));
        assert!(frame_layout_requires_editor_invalidation(
            false, true, true, true
        ));
    }

    #[test]
    fn only_a_manual_caption_box_changes_the_canvas_layout() {
        let base = FrameLayout {
            display: [0., 0., 1920., 1080.],
            camera: None,
            output_size: [1920, 1080],
            caption: None,
            video_content: None,
            video_pictures: None,
        };
        let preset = |bounds| FrameLayout {
            caption: Some(frameever_rendering::CaptionFrameBox::new(
                bounds,
                "bottom-center",
            )),
            ..base.clone()
        };
        let manual = |bounds| FrameLayout {
            caption: Some(frameever_rendering::CaptionFrameBox::new(bounds, "manual")),
            ..base.clone()
        };
        assert_eq!(
            canvas_hit_layout(preset([0., 0., 10., 10.]), true),
            base.clone()
        );
        assert_eq!(
            canvas_hit_layout(preset([0., 0., 10., 10.]), true),
            canvas_hit_layout(preset([5., 5., 50., 20.]), true)
        );
        assert_ne!(
            canvas_hit_layout(manual([0., 0., 10., 10.]), true),
            canvas_hit_layout(manual([5., 5., 50., 20.]), true)
        );
        assert_ne!(canvas_hit_layout(manual([0., 0., 10., 10.]), true), base);
        assert_eq!(
            canvas_hit_layout(manual([0., 0., 10., 10.]), false),
            canvas_hit_layout(manual([5., 5., 50., 20.]), false)
        );
    }

    /// Every failure `EditorInstance::new` would return, plus the one it would
    /// panic on, has to come back as a message.
    #[test]
    fn preflight_rejects_a_missing_bundle() {
        let error = preflight(std::path::Path::new("/nonexistent/nope.ever")).unwrap_err();
        assert!(error.contains("not found"), "{error}");
    }

    #[test]
    fn preflight_rejects_a_bundle_with_no_meta() {
        let dir = std::env::temp_dir().join(format!(
            "frameever-gpui-preflight-{}.ever",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let error = preflight(&dir).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(error.contains("recording meta"), "{error}");
    }

    // -- Playback ------------------------------------------------------------

    /// `isAtEnd()` is `total > 0 && total - playbackTime <= 0.1`
    /// (`Player.tsx:156-159`) -- the 0.1s slack is what stops the button from
    /// showing Pause over a playhead that has nowhere left to go, and it is
    /// what auto-stops playback before the engine's own end.
    #[test]
    fn end_of_media_uses_the_sources_tenth_of_a_second() {
        assert!(!is_at_end(0.0, 0.0), "an empty project is never at the end");
        assert!(!is_at_end(10.0, 9.89));
        assert!(is_at_end(10.0, 9.9));
        assert!(is_at_end(10.0, 10.0));
        // Overshoot -- the engine can report a frame past the timeline end.
        assert!(is_at_end(10.0, 10.4));
    }

    /// The play-press glitch: `playing` flips immediately, but the anchor
    /// instant still dates from the *previous* epoch (a seek echo, or the last
    /// run's final frame -- measured at 206ms and 1081ms in the probe run).
    /// Extrapolating from it drew the playhead up to 0.25s ahead and the
    /// engine's first sample snapped it back. A sample from a previous epoch
    /// must never anchor the drawn line.
    #[test]
    fn playhead_never_extrapolates_before_the_epochs_first_sample() {
        // Freshly pressed play, stale anchor: hold the line still.
        assert_eq!(playhead_extrapolation(true, false, 0.206, 1.0), 0.0);
        assert_eq!(playhead_extrapolation(true, false, 1.081, 2.0), 0.0);
        // Paused, no matter what the anchor says.
        assert_eq!(playhead_extrapolation(false, true, 0.5, 1.0), 0.0);
        assert_eq!(playhead_extrapolation(false, false, 0.5, 3.0), 0.0);
    }

    /// Once the epoch is live the line glides by the wall clock between
    /// samples, capped so a render stall cannot run it far ahead.
    #[test]
    fn playhead_extrapolation_tracks_the_wall_clock_and_caps() {
        assert_eq!(playhead_extrapolation(true, true, 0.016, 1.0), 0.016);
        assert_eq!(
            playhead_extrapolation(true, true, 3.0, 1.0),
            MAX_PLAYHEAD_EXTRAPOLATION
        );
        // A clock hiccup must not pull the playhead backwards.
        assert_eq!(playhead_extrapolation(true, true, -0.01, 1.0), 0.0);
    }

    #[test]
    fn timeline_rows_are_reused_across_playhead_and_ghost_line_moves() {
        let mut view = TimelineView {
            hovered_track: Some(TrackKind::Clip),
            preview_time: Some(2.0),
            ..TimelineView::default()
        };
        let built = timeline_rows_key(view);

        view.playhead = 7.5;
        view.preview_time = Some(3.0);
        assert_eq!(timeline_rows_key(view), built);
        view.preview_time = None;
        assert_eq!(timeline_rows_key(view), built);

        view.transform.position += 1.0;
        assert_ne!(timeline_rows_key(view), built);
    }

    #[test]
    fn a_create_ghost_rebuilds_the_rows_as_the_pointer_moves() {
        for track in [TrackKind::Zoom, TrackKind::ThreeD] {
            let mut view = TimelineView {
                hovered_track: Some(track),
                preview_time: Some(2.0),
                ..TimelineView::default()
            };
            let built = timeline_rows_key(view);
            view.preview_time = Some(2.5);
            assert_ne!(timeline_rows_key(view), built, "{track:?}");
        }
    }

    #[test]
    fn the_transport_redraws_only_for_what_it_shows() {
        let view = TimelineView {
            transform: Transform {
                zoom: 20.0,
                position: 0.0,
            },
            ..TimelineView::default()
        };
        let drawn = transport_clock(view, 12.1, false);
        assert_eq!(transport_clock(view, 12.9, false), drawn);
        assert_ne!(transport_clock(view, 13.0, false), drawn);
        assert_ne!(transport_clock(view, 12.5, true), drawn);

        let mut hovered = view;
        hovered.preview_time = Some(4.2);
        assert_ne!(transport_clock(hovered, 12.5, false), drawn);

        let mut zoomed = view;
        zoomed.transform.zoom /= 1.1;
        assert_ne!(transport_clock(zoomed, 12.5, false), drawn);
    }

    #[test]
    fn playhead_extrapolation_runs_at_the_preview_speed() {
        assert_eq!(playhead_extrapolation(true, true, 0.016, 2.0), 0.032);
        assert_eq!(playhead_extrapolation(true, true, 0.016, 0.5), 0.008);
        assert_eq!(
            playhead_extrapolation(true, true, 3.0, 3.0),
            MAX_PLAYHEAD_EXTRAPOLATION * 3.0
        );
    }

    #[test]
    fn preview_speed_shortcuts_follow_the_typed_angle_brackets() {
        let keystroke =
            |key: &str, key_char: Option<&str>, modifiers: gpui::Modifiers| gpui::Keystroke {
                modifiers,
                key: key.into(),
                key_char: key_char.map(Into::into),
            };
        let shift = gpui::Modifiers {
            shift: true,
            ..Default::default()
        };
        let none = gpui::Modifiers::default();
        for (key, typed, modifiers, expected) in [
            (".", Some(">"), shift, Some(true)),
            (",", Some("<"), shift, Some(false)),
            (".", None, shift, Some(true)),
            (",", None, shift, Some(false)),
            ("<", Some("<"), none, Some(false)),
            ("<", Some(">"), shift, Some(true)),
            (">", None, shift, Some(true)),
            (".", Some(":"), shift, None),
            (".", Some("."), none, None),
            (",", Some(","), none, None),
        ] {
            assert_eq!(
                preview_speed_shortcut(&keystroke(key, typed, modifiers)),
                expected,
                "{key} {typed:?}"
            );
        }
        for modifiers in [
            gpui::Modifiers {
                platform: true,
                shift: true,
                ..Default::default()
            },
            gpui::Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
            gpui::Modifiers {
                alt: true,
                shift: true,
                ..Default::default()
            },
        ] {
            assert_eq!(
                preview_speed_shortcut(&keystroke(".", Some(">"), modifiers)),
                None
            );
        }
        for key in ["space", "s", "c", "up", "down", "home", "end", "delete"] {
            let parsed = gpui::Keystroke::parse(key).unwrap();
            assert_eq!(preview_speed_shortcut(&parsed), None, "{key}");
        }
        assert!(!is_playback_shortcut(
            &keystroke(".", Some(">"), shift),
            false,
            false
        ));
    }

    /// The perf gate's line. `frames` is what reached the window, `dropped`
    /// what the pump refused, and the rate is measured on *painted* frames.
    #[test]
    fn stats_report_is_a_rate_over_the_run() {
        let before = StatsSnapshot::default();
        let after = StatsSnapshot {
            rendered: 620,
            dropped: 20,
            presented: 600,
            painted: 600,
            painted_frames: 300,
            convert_nanos: 600 * 1_500_000,
            convert_samples: 600,
        };
        let delta = after.since(before);
        assert_eq!(delta.convert_micros(), 1500.0);
        let report = delta.report(10.0);
        assert!(report.contains("painted_frames=300 paint_submitted_fps=30.0"));
        assert!(
            report.starts_with("playback fps=60.0 frames=600 dropped=20"),
            "{report}"
        );
        // The rate is delivered frames, never paints -- the window repaints
        // for the clock and the playhead too.
        let noisy_paints = StatsSnapshot {
            painted: 5_000,
            ..after
        }
        .since(before);
        assert!(
            noisy_paints.report(10.0).starts_with("playback fps=60.0 "),
            "paints must not inflate the frame rate"
        );
    }

    #[test]
    fn a_lone_collision_replaces_the_unpainted_frame_as_before() {
        let mut waiting = WaitingFrame::default();
        assert_eq!(waiting.arrive(1, true, false), [None, Some(1)]);
        assert_eq!(waiting.arrive(2, true, true), [None, Some(2)]);
        assert!(!waiting.is_some());
        for frame in 3..3 + COLLISION_WINDOW {
            assert_eq!(waiting.arrive(frame, true, false), [None, Some(frame)]);
        }
        let later = 3 + COLLISION_WINDOW;
        assert_eq!(waiting.arrive(later, true, true), [None, Some(later)]);
        assert!(!waiting.is_some());
        assert_eq!(
            waiting.arrive(later + 1, true, false),
            [None, Some(later + 1)]
        );
        assert_eq!(waiting.arrive(later + 2, true, true), [None, None]);
        assert!(waiting.is_some());
    }

    #[test]
    fn a_repeated_collision_waits_for_the_paint() {
        let mut waiting = WaitingFrame::default();
        assert_eq!(waiting.arrive(1, true, true), [None, Some(1)]);
        assert_eq!(waiting.arrive(2, true, false), [None, Some(2)]);
        assert_eq!(waiting.arrive(3, true, true), [None, None]);
        assert!(waiting.is_some());
        assert_eq!(waiting.take(), Some(3));
        assert_eq!(waiting.arrive(4, true, true), [None, None]);
        assert_eq!(waiting.take(), Some(4));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn a_third_arrival_shows_the_waiting_frame_and_waits_in_its_place() {
        let mut waiting = WaitingFrame::default();
        assert_eq!(waiting.arrive(1, true, true), [None, Some(1)]);
        assert_eq!(waiting.arrive(2, true, true), [None, None]);
        assert_eq!(waiting.arrive(3, true, true), [Some(2), None]);
        assert_eq!(waiting.arrive(4, true, false), [Some(3), None]);
        assert_eq!(waiting.take(), Some(4));
    }

    #[test]
    fn frames_that_may_not_wait_follow_the_waiting_one_and_forget_collisions() {
        let mut waiting = WaitingFrame::default();
        assert_eq!(waiting.arrive(1, true, true), [None, Some(1)]);
        assert_eq!(waiting.arrive(2, true, true), [None, None]);
        assert_eq!(waiting.arrive(3, false, true), [Some(2), Some(3)]);
        assert!(!waiting.is_some());
        assert_eq!(waiting.arrive(4, true, true), [None, Some(4)]);
        assert!(!waiting.is_some());
    }

    #[test]
    fn waiting_never_reorders_duplicates_or_loses_frames() {
        let mut waiting = WaitingFrame::default();
        let mut shown = Vec::new();
        let mut unpainted = false;
        let mut state = 0x9e37_79b9_u32;
        for frame in 0..10_000_u32 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if state >> 30 != 0 {
                unpainted = false;
                if let Some(next) = waiting.take() {
                    shown.push(next);
                    unpainted = true;
                }
            }
            let may_wait = (state >> 20) & 7 != 0;
            for next in waiting
                .arrive(frame, may_wait, unpainted)
                .into_iter()
                .flatten()
            {
                shown.push(next);
                unpainted = true;
            }
        }
        shown.extend(waiting.take());
        assert_eq!(shown, (0..10_000).collect::<Vec<_>>());
    }

    #[test]
    fn painted_frames_exclude_repaints_and_frames_replaced_before_paint() {
        let stats = PumpStats::default();
        stats.record_paint(1);
        stats.record_paint(1);
        let before = stats.snapshot();
        stats.record_paint(4);
        stats.record_paint(4);
        stats.record_paint(5);
        let after = stats.snapshot();
        assert_eq!(after.painted, 5);
        assert_eq!(after.painted_frames, 3);
        assert_eq!(after.since(before).painted_frames, 2);
    }

    /// Playhead seconds come from the engine's frame number over the app's
    /// FPS -- `payload.playhead_position / FPS` (`Editor.tsx:485`).
    #[test]
    fn playhead_seconds_are_frames_over_fps() {
        assert_eq!(90.0 / EDITOR_PREVIEW_FPS as f64, 1.5);
        // And a seek rounds to the nearest frame, as `seekPlayheadTo` does.
        assert_eq!((1.5051 * EDITOR_PREVIEW_FPS as f64).round() as u32, 90);
    }

    /// The desired-state transport: a play is always a seek plus a start, a
    /// seek always bumps the generation (so seeking to the frame you are on
    /// still re-renders), and a pause moves nothing else.
    #[test]
    fn transport_desired_state_tracks_the_sources_call_order() {
        let (handle, driver, _engine_stopped_rx) = transport();
        let read = || {
            *driver
                .desired
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        };
        assert_eq!(read(), Desired::default());

        handle.play_from(120);
        let after_play = read();
        assert!(after_play.playing);
        assert_eq!(after_play.seek, Some(120));
        assert_eq!(after_play.seek_gen, 1);

        handle.pause();
        let after_pause = read();
        assert!(!after_pause.playing);
        assert_eq!(
            after_pause.seek,
            Some(120),
            "pause does not move the playhead"
        );
        assert_eq!(after_pause.seek_gen, 1);

        handle.seek(120);
        assert_eq!(read().seek_gen, 2, "a repeat seek still re-applies");
        assert!(!read().playing);
    }

    /// The row-padding + BGRA conversion, on a frame shaped like a real one:
    /// wgpu pads 1080 * 4 = 4320 up to 4352.
    #[test]
    fn frame_image_unpads_and_swaps_channels() {
        let width = 3u32;
        let height = 2u32;
        let padded = 16u32; // > width * 4, as wgpu's 256-byte alignment gives
        let mut data = vec![0u8; padded as usize * height as usize];
        for row in 0..height as usize {
            for column in 0..width as usize {
                let base = row * padded as usize + column * 4;
                // RGBA in, distinct per channel.
                data[base] = 10;
                data[base + 1] = 20;
                data[base + 2] = 30;
                data[base + 3] = 255;
            }
            // Padding bytes that must not survive.
            for byte in data
                .iter_mut()
                .skip(row * padded as usize + width as usize * 4)
                .take(padded as usize - width as usize * 4)
            {
                *byte = 99;
            }
        }

        let frame = RenderedFrame {
            data: Arc::new(data),
            width,
            height,
            padded_bytes_per_row: padded,
            frame_number: 0,
            target_time_ns: 0,
        };
        let image = frame_image(&frame).expect("frame converts");
        assert_eq!(image.size(0).width.0 as u32, width);
        assert_eq!(image.size(0).height.0 as u32, height);
        let bytes = image.as_bytes(0).expect("single frame");
        assert_eq!(bytes.len(), (width * height * 4) as usize);
        // BGRA out: the red and blue channels are swapped, no 99 anywhere.
        assert_eq!(&bytes[0..4], &[30, 20, 10, 255]);
        assert!(!bytes.contains(&99));
    }

    #[cfg(not(target_os = "macos"))]
    fn padded_frame(width: u32, height: u32, padded: u32, rows: usize) -> RenderedFrame {
        RenderedFrame {
            data: Arc::new((0..padded as usize * rows).map(|i| i as u8).collect()),
            width,
            height,
            padded_bytes_per_row: padded,
            frame_number: 7,
            target_time_ns: 0,
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_streamed_frame_keeps_its_padded_rows_and_moves_an_unshared_buffer() {
        let stream = gpui::StreamingImage::new(gpui::StreamingImageFormat::Rgba8);
        let frame = padded_frame(1080, 2, 4352, 2);
        let expected = frame.data.as_ref().clone();
        let buffer = frame.data.as_ptr();
        assert!(frame_can_stream(&frame));
        assert!(stream_frame(&stream, frame));

        let current = stream.current().expect("the stream holds the frame");
        assert_eq!(current.size().width.0, 1080);
        assert_eq!(current.size().height.0, 2);
        assert_eq!(current.stride(), 4352);
        assert_eq!(current.bytes(), expected.as_slice());
        assert_eq!(current.bytes().as_ptr(), buffer);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_streamed_frame_whose_buffer_is_shared_is_copied() {
        let stream = gpui::StreamingImage::new(gpui::StreamingImageFormat::Rgba8);
        let frame = padded_frame(64, 2, 256, 2);
        let held = Arc::clone(&frame.data);
        assert!(stream_frame(&stream, frame));

        let current = stream.current().expect("the stream holds the frame");
        assert_eq!(current.bytes(), held.as_slice());
        assert_ne!(current.bytes().as_ptr(), held.as_ptr());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_frame_without_its_rows_leaves_the_stream_as_it_was() {
        let stream = gpui::StreamingImage::new(gpui::StreamingImageFormat::Rgba8);
        assert!(stream_frame(&stream, padded_frame(64, 2, 256, 2)));
        let shown = stream.current().expect("the stream holds the frame");

        for refused in [
            padded_frame(64, 2, 256, 1),
            padded_frame(64, 2, 252, 2),
            padded_frame(64, 2, 258, 2),
            padded_frame(0, 2, 256, 2),
            padded_frame(64, 0, 256, 2),
        ] {
            assert!(!frame_can_stream(&refused));
            assert!(!stream_frame(&stream, refused));
            let current = stream.current().expect("the stream still holds a frame");
            assert_eq!(current.generation(), shown.generation());
            assert_eq!(current.bytes(), shown.bytes());
        }
    }

    fn timeline_with_captions(captions: Vec<serde_json::Value>) -> TimelineConfiguration {
        TimelineConfiguration {
            style_segments: Vec::new(),
            image_segments: Vec::new(),
            shape_segments: Vec::new(),
            segments: Vec::new(),
            transitions: Vec::new(),
            zoom_segments: Vec::new(),
            scene_segments: Vec::new(),
            mask_segments: Vec::new(),
            text_segments: Vec::new(),
            caption_segments: captions
                .into_iter()
                .map(|value| serde_json::from_value(value).unwrap())
                .collect(),
            keyboard_segments: vec![
                serde_json::from_value(serde_json::json!({
                    "id": "keys",
                    "start": 0.5,
                    "end": 2.0,
                    "displayText": "Cmd K",
                }))
                .unwrap(),
            ],
            audio_segments: Vec::new(),
            camera3d_segments: Vec::new(),
            video: Default::default(),
        }
    }

    #[gpui::test]
    fn editor_layout_keyboard_navigation_reaches_existing_segments(cx: &mut gpui::TestAppContext) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("navigation fixture".into(), window, cx);
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [], "zoomSegments": [], "styleSegments": [
                        {"start": 5, "end": 7, "track": 1},
                        {"start": 1, "end": 2, "track": 0},
                        {"start": 3, "end": 4, "track": 0}
                    ]
                }))
                .unwrap(),
            );
            editor.timeline = timeline::TimelineModel::build(&editor.project, false, false);
            let before = serde_json::to_value(&editor.project).unwrap();
            for (lane, key, expected) in [
                (0, "enter", 1),
                (0, "right", 2),
                (0, "left", 1),
                (0, "end", 2),
                (1, "enter", 0),
            ] {
                let event = gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                };
                editor.timeline_row_key(TrackKind::Style, lane, &event, window, cx);
                assert_eq!(
                    editor.selection(),
                    Some(&Selection::single(TrackKind::Style, expected))
                );
            }
            assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
        });
    }

    #[gpui::test]
    fn every_editor_control_has_a_role_and_a_name(cx: &mut gpui::TestAppContext) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (_editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        crate::accessibility::assert_every_control_is_named(cx, &["export"]);
    }

    #[gpui::test]
    fn selecting_a_segment_closes_the_audio_library(cx: &mut gpui::TestAppContext) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("audio library fixture".into(), window, cx);
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [], "zoomSegments": [], "styleSegments": [
                        {"start": 1, "end": 2, "track": 0}
                    ]
                }))
                .unwrap(),
            );
            editor.timeline = timeline::TimelineModel::build(&editor.project, false, false);
            editor.open_audio_picker(0, cx);
            assert!(editor.audio_picker.is_some());
            editor.set_selection(Some(Selection::single(TrackKind::Style, 0)), cx);
            assert!(editor.audio_picker.is_none());
            assert!(editor.audio_picker_request.is_none());
        });
    }

    mod edit_scope {
        use super::*;
        use crate::editor_sidebar::{ColorTarget, StyleGroup};

        const GROUPS: [StyleGroup; 3] = [
            StyleGroup::Background,
            StyleGroup::Camera,
            StyleGroup::Cursor,
        ];

        fn editing_a_segment(
            cx: &mut gpui::TestAppContext,
            group: StyleGroup,
        ) -> (
            Entity<EditorWindow>,
            &mut gpui::VisualTestContext,
            tempfile::TempDir,
            tempfile::TempDir,
        ) {
            let settings = tempfile::tempdir().unwrap();
            crate::store::set_test_tauri_store_path(Some(settings.path().join("store")));
            let (editor, cx, directory) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, _| {
                let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
                    "timeline": {
                        "zoomSegments": [],
                        "segments": [
                            { "start": 0, "end": 4, "timescale": 1 },
                            { "start": 4, "end": 8, "timescale": 1 }
                        ],
                        "styleSegments": [{ "start": 1, "end": 5 }]
                    }
                }))
                .unwrap();
                let mut background = project.background.clone();
                background.padding = 7.;
                let mut camera = project.camera.clone();
                camera.size = 7.;
                let mut cursor = project.cursor.clone();
                cursor.size = 7;
                let overrides = &mut project.timeline.as_mut().unwrap().style_segments[0].overrides;
                overrides.background = Some(background);
                overrides.camera = Some(camera);
                overrides.cursor = Some(cursor);
                editor.history = ProjectHistory::new(project.clone());
                editor.project = project;
                editor.ready_without_engine = true;
                editor.sidebar.style_target = Some((0, group));
            });
            (editor, cx, directory, settings)
        }

        fn segment(editor: &EditorWindow) -> serde_json::Value {
            serde_json::to_value(&editor.project.timeline.as_ref().unwrap().style_segments[0])
                .unwrap()
        }

        #[gpui::test]
        fn aspect_ratio_changes_the_project(cx: &mut gpui::TestAppContext) {
            for group in GROUPS {
                let (editor, cx, _directory, _store) = editing_a_segment(cx, group);
                editor.update_in(cx, |editor, window, cx| {
                    let before = segment(editor);
                    editor.choose_toolbar_menu(ToolbarMenu::AspectRatio, 2, window, cx);
                    assert!(matches!(
                        editor.project.aspect_ratio,
                        Some(frameever_project::AspectRatio::Vertical)
                    ));
                    assert_eq!(segment(editor), before);
                });
            }
        }

        #[gpui::test]
        fn a_preset_changes_the_project_and_leaves_the_segment(cx: &mut gpui::TestAppContext) {
            for group in GROUPS {
                let (editor, cx, _directory, _store) = editing_a_segment(cx, group);
                editor.update_in(cx, |editor, window, cx| {
                    let before = segment(editor);
                    let mut next = editor.project.clone();
                    next.background.padding = 21.;
                    next.camera.size = 21.;
                    next.cursor.size = 21;
                    editor.apply_project_preset(next, window, cx);
                    assert_eq!(editor.project.background.padding, 21.);
                    assert_eq!(editor.project.camera.size, 21.);
                    assert_eq!(editor.project.cursor.size, 21);
                    assert_eq!(segment(editor), before);
                });
            }
        }

        #[gpui::test]
        fn a_preset_keeps_the_source_tab_of_the_segment_being_edited(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let timeline = editor.project.timeline.as_mut().unwrap();
                timeline.style_segments[0]
                    .overrides
                    .background
                    .as_mut()
                    .unwrap()
                    .source = frameever_project::BackgroundSource::Color {
                    value: [1, 2, 3],
                    alpha: 255,
                };
                let shown =
                    crate::editor_sidebar::initial_source_tab(&editor.style_control_project());
                let mut next = editor.project.clone();
                next.background.padding = 21.;
                next.background.source = frameever_project::BackgroundSource::Gradient {
                    from: [0, 0, 0],
                    to: [9, 9, 9],
                    angle: 90,
                    noise_intensity: None,
                    noise_scale: None,
                    animation_speed: None,
                    animated: Default::default(),
                };
                editor.apply_project_preset(next, window, cx);
                assert!(editor.sidebar.source_tab == shown);
            });
        }

        #[gpui::test]
        fn the_captions_track_switch_matches_the_saved_setting(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Cursor);
            editor.update_in(cx, |editor, window, cx| {
                for shown in [true, false] {
                    editor.toggle_track(TrackKind::Caption, shown, window, cx);
                    let saved = editor
                        .project
                        .captions
                        .as_ref()
                        .map(|captions| captions.settings.enabled);
                    assert_eq!(saved, Some(shown));
                    assert_eq!(editor.tracks.caption, shown);
                }
            });
        }

        #[gpui::test]
        fn the_keyboard_track_switch_matches_the_saved_setting(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Camera);
            editor.update_in(cx, |editor, window, cx| {
                for shown in [true, false] {
                    editor.toggle_track(TrackKind::Keyboard, shown, window, cx);
                    let saved = editor
                        .project
                        .keyboard
                        .as_ref()
                        .map(|keyboard| keyboard.settings.enabled);
                    assert_eq!(saved, Some(shown));
                    assert_eq!(editor.tracks.keyboard, shown);
                }
            });
        }

        #[gpui::test]
        fn captions_that_finish_generating_are_kept(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let heard = serde_json::from_value(serde_json::json!([{
                    "id": "heard",
                    "start": 0.5,
                    "end": 1.5,
                    "text": "Kept",
                    "words": [{ "text": "Kept", "start": 0.5, "end": 1.5 }]
                }]))
                .unwrap();
                editor.apply_generated_captions(heard, &[8.], 8., true, window, cx);
                let captions = editor
                    .project
                    .captions
                    .as_ref()
                    .expect("captions are saved");
                assert_eq!(captions.segments.len(), 1);
                assert!(captions.settings.enabled);
                assert!(!editor.transcript.offer_captions);
            });
        }

        #[gpui::test]
        fn a_transcript_leaves_captions_off_and_offers_them(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                editor.toggle_track(TrackKind::Caption, false, window, cx);
                let heard: Vec<frameever_project::CaptionSegment> =
                    serde_json::from_value(serde_json::json!([{
                        "id": "heard",
                        "start": 0.5,
                        "end": 1.5,
                        "text": "Kept",
                        "words": [{ "text": "Kept", "start": 0.5, "end": 1.5 }]
                    }]))
                    .unwrap();
                editor.apply_generated_captions(heard.clone(), &[8.], 8., false, window, cx);
                let captions = editor.project.captions.as_ref().unwrap();
                assert_eq!(captions.segments.len(), 1);
                assert!(!captions.settings.enabled);
                assert!(editor.transcript.offer_captions);
                assert!(!editor.tracks.caption);

                editor.accept_captions_offer(window, cx);
                assert!(editor.project.captions.as_ref().unwrap().settings.enabled);
                assert!(editor.tracks.caption);
                assert!(!editor.transcript.offer_captions);

                editor.apply_generated_captions(heard, &[8.], 8., false, window, cx);
                assert!(editor.project.captions.as_ref().unwrap().settings.enabled);
                assert!(!editor.transcript.offer_captions);

                editor.transcript.offer_captions = true;
                editor.dismiss_captions_offer(cx);
                assert!(!editor.transcript.offer_captions);
            });
        }

        #[gpui::test]
        fn pointing_at_a_look_shows_it_and_leaving_puts_the_project_back(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, _, cx| {
                let before = serde_json::to_value(&editor.project).unwrap();
                let undo_steps = editor.history.can_undo();
                editor.preview_look(2, cx);
                let look = &crate::looks::LOOKS[2];
                assert_eq!(editor.project.background.padding, look.padding);
                assert_eq!(crate::looks::current_look(&editor.project), Some(look.id));
                assert_eq!(editor.history.can_undo(), undo_steps);
                editor.preview_look(4, cx);
                assert_eq!(
                    crate::looks::current_look(&editor.project),
                    Some(crate::looks::LOOKS[4].id)
                );
                editor.end_look_preview(cx);
                assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
                assert!(editor.look_preview.is_none());
            });
        }

        #[gpui::test]
        fn an_edit_under_a_previewed_look_keeps_the_edit_and_drops_the_look(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, _, cx| {
                let padding = editor.project.background.padding;
                editor.preview_look(3, cx);
                editor.project.camera.size = 41.;
                editor.project_changed_live(cx);
                assert!(editor.look_preview.is_none());
                assert_eq!(editor.project.camera.size, 41.);
                assert_eq!(editor.project.background.padding, padding);
                assert_eq!(crate::looks::current_look(&editor.project), None);
            });
        }

        #[gpui::test]
        fn clicking_a_look_applies_it_as_one_undo_step(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let before = serde_json::to_value(&editor.project).unwrap();
                editor.preview_look(1, cx);
                editor.apply_look_at(1, window, cx);
                assert!(editor.look_preview.is_none());
                assert_eq!(
                    crate::looks::current_look(&editor.project),
                    Some(crate::looks::LOOKS[1].id)
                );
                editor.undo(window, cx);
                assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
            });
        }

        #[gpui::test]
        fn the_caption_style_button_opens_the_captions_tab(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                assert_ne!(
                    editor.sidebar.tab,
                    crate::editor_sidebar::SidebarTab::Captions
                );
                editor.open_caption_style(window, cx);
                assert_eq!(
                    editor.sidebar.tab,
                    crate::editor_sidebar::SidebarTab::Captions
                );
            });
        }

        #[gpui::test]
        fn an_input_display_edit_is_kept(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Cursor);
            editor.update_in(cx, |editor, window, cx| {
                editor.edit_input_display("test", window, cx, |project| {
                    project.input_display = Some(Default::default());
                    true
                });
                assert!(editor.project.input_display.is_some());
            });
        }

        #[gpui::test]
        fn deleting_a_clip_deletes_it(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                editor.selection = Some(Selection::single(TrackKind::Style, 0));
                editor.delete_clip(1, window, cx);
                assert_eq!(editor.project.timeline.as_ref().unwrap().segments.len(), 1);
                assert!(editor.sidebar.style_target.is_none());
            });
        }

        #[gpui::test]
        fn opening_export_leaves_the_segment_so_a_later_delete_cannot_retarget_it(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let timeline = editor.project.timeline.as_mut().unwrap();
                let edited = timeline.style_segments[0].clone();
                let mut before = edited.clone();
                before.start = 0.2;
                before.end = 0.8;
                let mut after = edited;
                after.start = 6.;
                after.end = 7.;
                timeline.style_segments.insert(0, before);
                timeline.style_segments.push(after);
                editor.selection = Some(Selection::single(TrackKind::Style, 1));
                editor.sidebar.style_target = Some((1, StyleGroup::Background));

                editor.open_export(window, cx);
                editor.export = None;
                editor.delete_clip(0, window, cx);

                assert!(editor.sidebar.style_target.is_none());
            });
        }

        #[gpui::test]
        fn a_clip_transition_is_kept(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Camera);
            editor.update_in(cx, |editor, window, cx| {
                editor.set_clip_transition(
                    1,
                    Some((frameever_project::ClipTransitionType::CrossFade, 0.5)),
                    window,
                    cx,
                );
                assert_eq!(
                    editor.project.timeline.as_ref().unwrap().transitions.len(),
                    1
                );
            });
        }

        #[gpui::test]
        fn enhance_quality_changes_the_project(cx: &mut gpui::TestAppContext) {
            for group in GROUPS {
                let (editor, cx, _directory, _store) = editing_a_segment(cx, group);
                editor.update_in(cx, |editor, window, cx| {
                    editor.toggle_enhance_quality(window, cx);
                    assert!(editor.project.enhance_quality);
                });
            }
        }

        #[gpui::test]
        fn a_background_control_still_edits_the_segment(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let base = serde_json::to_value(&editor.project.background).unwrap();
                editor.set_color(ColorTarget::BackgroundColor, [4, 5, 6], window, cx);
                assert_eq!(
                    serde_json::to_value(&editor.project.background).unwrap(),
                    base
                );
                assert_eq!(
                    segment(editor)["overrides"]["background"]["source"]["value"],
                    serde_json::json!([4, 5, 6])
                );
            });
        }

        #[gpui::test]
        fn follow_hover_highlights_edits_the_segment(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Cursor);
            editor.update_in(cx, |editor, window, cx| {
                let base = editor.project.cursor.follows_hover_highlights();
                for expected in [false, true] {
                    editor.toggle_follow_hover_highlights(window, cx);
                    let cursor = &segment(editor)["overrides"]["cursor"];
                    assert_eq!(cursor["hoverAnchors"], expected);
                    assert_eq!(editor.project.cursor.follows_hover_highlights(), base);
                }
            });
        }

        #[gpui::test]
        fn follow_hover_highlights_edits_the_project_outside_a_segment(
            cx: &mut gpui::TestAppContext,
        ) {
            let settings = tempfile::tempdir().unwrap();
            crate::store::set_test_tauri_store_path(Some(settings.path().join("store")));
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                editor.ready_without_engine = true;
                editor.project.cursor.interaction_anchors = false;
                editor.project.cursor.hover_anchors = false;

                editor.toggle_follow_hover_highlights(window, cx);
                assert!(editor.project.cursor.hover_anchors);
                assert!(editor.project.cursor.interaction_anchors);

                editor.toggle_follow_hover_highlights(window, cx);
                assert!(!editor.project.cursor.hover_anchors);
            });
        }

        #[gpui::test]
        fn a_camera_control_still_edits_the_segment(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Camera);
            editor.update_in(cx, |editor, window, cx| {
                let base = editor.project.camera.size;
                editor.apply_camera_slider(crate::editor_tabs::CameraSlider::Size, 44., window, cx);
                assert_eq!(editor.project.camera.size, base);
                assert_eq!(segment(editor)["overrides"]["camera"]["size"], 44.0);
            });
        }

        #[gpui::test]
        fn a_cursor_control_still_edits_the_segment(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Cursor);
            editor.update_in(cx, |editor, window, cx| {
                let base = editor.project.cursor.size;
                editor.apply_cursor_slider(crate::editor_tabs::CursorSlider::Size, 44., window, cx);
                assert_eq!(editor.project.cursor.size, base);
                assert_eq!(segment(editor)["overrides"]["cursor"]["size"], 44);
            });
        }

        #[gpui::test]
        fn a_control_of_another_group_changes_the_project(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _directory, _store) = editing_a_segment(cx, StyleGroup::Background);
            editor.update_in(cx, |editor, window, cx| {
                let before = segment(editor);
                editor.apply_camera_slider(crate::editor_tabs::CameraSlider::Size, 44., window, cx);
                assert_eq!(editor.project.camera.size, 44.);
                assert_eq!(segment(editor), before);
            });
        }
    }

    mod enhance_quality {
        use super::*;

        #[gpui::test]
        fn compare_shows_the_original_and_leaves_the_project_alone(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.project.enhance_quality = true;
                assert!(editor.previewed_project().enhance_quality);
                editor.set_preview_comparing(true, cx);
                assert!(!editor.previewed_project().enhance_quality);
                assert!(editor.project.enhance_quality);
                editor.set_preview_comparing(false, cx);
                assert!(editor.previewed_project().enhance_quality);
            });
        }

        #[gpui::test]
        fn playback_ends_a_held_compare(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.project.enhance_quality = true;
                editor.set_preview_comparing(true, cx);
                editor.start_playback(0.0, cx);
                assert!(editor.previewed_project().enhance_quality);
            });
        }

        #[gpui::test]
        fn undo_ends_a_held_compare(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                editor.set_preview_comparing(true, cx);
                let mut undone = editor.project.clone();
                undone.enhance_quality = true;
                editor.apply_history(undone, window, cx);
                assert!(editor.previewed_project().enhance_quality);
            });
        }

        #[gpui::test]
        fn pausing_redraws_the_enhanced_frame_at_any_preview_quality(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.preview_quality = crate::store::EditorPreviewQuality::Quarter;
                editor.playing = true;
                editor.stop_playback(cx);
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::ChosenQuality
                );

                editor.project.enhance_quality = true;
                editor.playing = true;
                editor.stop_playback(cx);
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::NoEngine
                );
            });
        }

        #[gpui::test]
        fn stepping_while_paused_asks_for_no_second_redraw(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.preview_quality = crate::store::EditorPreviewQuality::Quarter;
                editor.project.enhance_quality = true;
                editor.playing = false;
                editor.stop_playback(cx);
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::ChosenQuality
                );
            });
        }

        #[gpui::test]
        fn compare_cannot_start_while_the_editor_reloads_its_project(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.project.enhance_quality = true;
                editor.preparing_retry_pending = true;
                editor.set_preview_comparing(true, cx);
                assert!(editor.previewed_project().enhance_quality);
            });
        }

        #[gpui::test]
        fn opening_export_ends_a_held_compare(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                editor.project.enhance_quality = true;
                editor.set_preview_comparing(true, cx);
                editor.open_export(window, cx);
                assert!(editor.previewed_project().enhance_quality);
            });
        }

        #[test]
        fn compare_keeps_the_size_of_the_frame_on_screen() {
            let interactive = XY::new(960, 540);
            let canvas = Some([1920, 1080]);
            assert_eq!(
                compare_redraw_size((1920., 1080.), canvas, interactive),
                XY::new(1920, 1080)
            );
            assert_eq!(
                compare_redraw_size((960., 540.), canvas, interactive),
                interactive
            );
            assert_eq!(
                compare_redraw_size((1920., 1080.), None, interactive),
                interactive
            );
        }

        #[test]
        fn the_toolbar_drops_its_labels_before_enhance_and_compare_clip_it() {
            let widest_english_row = 744.;
            assert!(toolbar_is_compact(widest_english_row - 1.));
            assert!(toolbar_is_compact(669.));
            assert!(!toolbar_is_compact(900.));
        }

        #[test]
        fn a_paused_redraw_never_goes_above_a_chosen_quarter_quality() {
            let interactive = XY::new(480, 270);
            let canvas = [1920, 1080];
            assert_eq!(
                paused_redraw_size(true, canvas, interactive),
                XY::new(1920, 1080)
            );
            assert_eq!(paused_redraw_size(false, canvas, interactive), interactive);
        }
    }

    mod paused_handoff {
        use super::*;

        fn hand_off(editor: &mut EditorWindow, target: u32) {
            editor.preview_quality = crate::store::EditorPreviewQuality::Half;
            editor.playing = false;
            editor.preparing_presentation = Some(Default::default());
            editor.ordinary_handoff_frame = Some(target);
        }

        #[gpui::test]
        fn finishing_a_paused_handoff_asks_for_the_sharp_redraw(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                hand_off(editor, 12);
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::Handoff,
                    "the handoff frame's own request is turned away"
                );
                assert_eq!(
                    editor.finish_ordinary_handoff(12, window, cx),
                    Some(SharpPreview::NoEngine),
                    "once the handoff lands the redraw gets past every handoff guard"
                );
                assert!(editor.ordinary_handoff_frame.is_none());
                assert!(editor.preparing_presentation.is_none());
            });
        }

        #[gpui::test]
        fn a_stale_handoff_target_changes_nothing(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                hand_off(editor, 12);
                assert_eq!(editor.finish_ordinary_handoff(13, window, cx), None);
                assert_eq!(editor.ordinary_handoff_frame, Some(12));
                assert!(editor.preparing_presentation.is_some());
            });
        }

        #[gpui::test]
        fn a_committed_adoption_asks_for_the_sharp_redraw_when_paused(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.preview_quality = crate::store::EditorPreviewQuality::Half;
                editor.playing = false;
                assert_eq!(editor.paused_handoff_done(cx), Some(SharpPreview::NoEngine));
                editor.playing = true;
                assert_eq!(editor.paused_handoff_done(cx), None);
            });
        }

        #[gpui::test]
        fn playback_and_a_chosen_quality_are_drawn_as_they_are(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = super::timeline_history::fixture(cx);
            editor.update(cx, |editor, cx| {
                editor.preview_quality = crate::store::EditorPreviewQuality::Half;
                editor.playing = true;
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::Playing
                );
                editor.playing = false;
                editor.preview_quality = crate::store::EditorPreviewQuality::Full;
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::NoEngine
                );
                editor.preview_quality = crate::store::EditorPreviewQuality::Quarter;
                assert_eq!(
                    editor.schedule_sharp_preview(Duration::ZERO, cx),
                    SharpPreview::ChosenQuality
                );
            });
        }
    }

    mod timeline_history {
        use super::*;

        pub(super) fn fixture(
            cx: &mut gpui::TestAppContext,
        ) -> (
            Entity<EditorWindow>,
            &mut gpui::VisualTestContext,
            tempfile::TempDir,
        ) {
            let project = tempfile::tempdir().unwrap();
            let path = project.path().to_path_buf();
            let (editor, cx) =
                cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
            editor.update_in(cx, |editor, window, cx| {
                editor.set_error("timeline history fixture".into(), window, cx);
            });
            (editor, cx, project)
        }

        fn zoom_segments(editor: &EditorWindow) -> Vec<(f64, f64)> {
            editor
                .project
                .timeline
                .as_ref()
                .map(|timeline| {
                    timeline
                        .zoom_segments
                        .iter()
                        .map(|segment| (segment.start, segment.end))
                        .collect()
                })
                .unwrap_or_default()
        }

        #[gpui::test]
        fn a_mouse_wheel_pans_through_time_when_the_tracks_fit(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = fixture(cx);
            editor.update(cx, |editor, _| {
                two_zooms(editor);
                editor.total = 10.;
                editor.view.transform = Transform::initial(10.);
                editor.view.transform.zoom = 2.;
                editor.view.transform.position = 0.;
            });
            let wheel = |delta| gpui::ScrollEvent {
                position: point(px(200.), px(100.)),
                delta,
                modifiers: gpui::Modifiers::default(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            };
            let position = |cx: &mut gpui::VisualTestContext| {
                editor.read_with(cx, |editor, _| editor.view.transform.position)
            };

            let swipe = wheel(gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))));
            editor.update_in(cx, |editor, window, cx| {
                assert!(!editor.wheel_pans_time(&swipe, window));
                editor.timeline_wheel(&swipe, window, cx);
            });
            assert_eq!(position(cx), 0.);

            let notch = wheel(gpui::ScrollDelta::Lines(point(0., -3.)));
            editor.update_in(cx, |editor, window, cx| {
                assert!(editor.wheel_pans_time(&notch, window));
                editor.timeline_wheel(&notch, window, cx);
            });
            let later = position(cx);
            assert!(later > 0., "{later}");

            let back = wheel(gpui::ScrollDelta::Lines(point(0., 3.)));
            editor.update_in(cx, |editor, window, cx| {
                editor.timeline_wheel(&back, window, cx)
            });
            assert!(position(cx) < later);
        }

        fn two_zooms(editor: &mut EditorWindow) {
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [{"recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0}],
                    "zoomSegments": [
                        {"start": 1.0, "end": 2.0, "amount": 1.5, "mode": "auto"},
                        {"start": 6.0, "end": 7.0, "amount": 1.5, "mode": "auto"}
                    ]
                }))
                .unwrap(),
            );
            editor.history.record(&editor.project);
        }

        fn press_zoom(editor: &mut EditorWindow, index: usize, moved: bool) {
            let (start, end) = zoom_segments(editor)[index];
            editor.history.pause();
            editor.drag = Some(Drag {
                track: TrackKind::Zoom,
                index,
                kind: DragKind::Move {
                    start,
                    end,
                    bounds: DragBounds {
                        min: -10.,
                        max: 10.,
                    },
                },
                down_x: 100.,
                origin_x: moved.then_some(100.),
                moved,
                threshold: 2.,
                selects_on_click: true,
                shift: false,
                multi: false,
                press_time: start,
                paused: true,
            });
        }

        #[gpui::test]
        fn undo_during_a_segment_drag_reverts_that_drag(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                two_zooms(editor);
                press_zoom(editor, 1, true);
                editor.edit_live(
                    |timeline| edits::move_segment(timeline, TrackKind::Zoom, 1, 4.0, 5.0),
                    cx,
                );
                editor.undo(window, cx);
                assert!(editor.drag.is_none());
                assert_eq!(zoom_segments(editor), [(1.0, 2.0), (6.0, 7.0)]);
                assert!(editor.history.can_redo());
                editor.drag_mouse_move(400., true, window, cx);
                editor.drag_mouse_up(window, cx);
                assert_eq!(zoom_segments(editor), [(1.0, 2.0), (6.0, 7.0)]);
                assert!(editor.history.can_redo());
                editor.redo(window, cx);
                assert_eq!(zoom_segments(editor), [(1.0, 2.0), (4.0, 5.0)]);
                editor.undo(window, cx);
                editor.undo(window, cx);
                assert!(zoom_segments(editor).is_empty());
            });
        }

        #[gpui::test]
        fn undo_during_a_press_drops_it_and_undoes_the_last_edit(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                two_zooms(editor);
                press_zoom(editor, 1, false);
                editor.undo(window, cx);
                assert!(editor.drag.is_none());
                assert!(zoom_segments(editor).is_empty());
                assert!(editor.history.can_redo());
                editor.drag_mouse_move(400., true, window, cx);
                editor.drag_mouse_up(window, cx);
                assert!(zoom_segments(editor).is_empty());
                assert!(editor.history.can_redo());
                assert!(editor.selection.is_none());
            });
        }

        fn shows_row(editor: &EditorWindow, kind: TrackKind) -> bool {
            editor.timeline.rows.iter().any(|row| row.kind == kind)
        }

        #[gpui::test]
        fn undo_and_redo_bring_caption_and_keyboard_rows_back_with_their_overlay(
            cx: &mut gpui::TestAppContext,
        ) {
            let (editor, cx, _project) = fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                editor.project.timeline = Some(
                    serde_json::from_value(serde_json::json!({
                        "segments": [{"recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0}],
                        "zoomSegments": [],
                        "captionSegments": [{"id": "c", "start": 1.0, "end": 2.0, "text": "hi"}],
                        "keyboardSegments": [{"id": "k", "start": 3.0, "end": 4.0, "displayText": "A"}]
                    }))
                    .unwrap(),
                );
                let mut captions = frameever_project::CaptionsData::default();
                captions.settings.enabled = true;
                editor.project.captions = Some(captions);
                let mut keyboard = frameever_project::KeyboardData::default();
                keyboard.settings.enabled = true;
                editor.project.keyboard = Some(keyboard);
                editor.tracks = TrackLanes::from_project(&editor.project, editor.has_camera);
                editor.history.record(&editor.project);
                editor.rebuild_timeline(cx);
                assert!(shows_row(editor, TrackKind::Caption));
                assert!(shows_row(editor, TrackKind::Keyboard));
                for kind in [TrackKind::Caption, TrackKind::Keyboard] {
                    editor.delete_single_track(kind, window, cx);
                    editor.history.record(&editor.project);
                    editor.rebuild_timeline(cx);
                }
                assert!(!shows_row(editor, TrackKind::Caption));
                assert!(!shows_row(editor, TrackKind::Keyboard));

                editor.undo(window, cx);
                assert!(editor.project.keyboard.as_ref().unwrap().settings.enabled);
                assert!(shows_row(editor, TrackKind::Keyboard));
                assert!(!shows_row(editor, TrackKind::Caption));
                editor.undo(window, cx);
                assert!(editor.project.captions.as_ref().unwrap().settings.enabled);
                assert!(shows_row(editor, TrackKind::Caption));
                assert!(shows_row(editor, TrackKind::Keyboard));
                editor.redo(window, cx);
                editor.redo(window, cx);
                assert!(!editor.project.keyboard.as_ref().unwrap().settings.enabled);
                assert!(!shows_row(editor, TrackKind::Caption));
                assert!(!shows_row(editor, TrackKind::Keyboard));
            });
        }

        #[gpui::test]
        fn undo_during_a_lane_reorder_cancels_it(cx: &mut gpui::TestAppContext) {
            let (editor, cx, _project) = fixture(cx);
            editor.update_in(cx, |editor, window, cx| {
                two_zooms(editor);
                editor.history.pause();
                editor.lane_reorder = Some(LaneReorder {
                    source: TrackRow {
                        kind: TrackKind::Text,
                        lane: 1,
                    },
                    target_index: 0,
                    down_x: 0.,
                    down_y: 0.,
                    pointer_x: 0.,
                    pointer_y: 0.,
                    dragging: true,
                    paused: true,
                    autoscroll_pending: false,
                });
                editor.undo(window, cx);
                assert!(editor.lane_reorder.is_none());
                assert!(zoom_segments(editor).is_empty());
                editor.project.background.padding = 12.;
                editor.history.record(&editor.project);
                assert!(!editor.history.can_redo(), "history is no longer paused");
            });
        }
    }

    #[gpui::test]
    fn a_blocked_side_delete_says_why(cx: &mut gpui::TestAppContext) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("side delete fixture".into(), window, cx);
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [
                        { "recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0 },
                        { "recordingSegment": 1, "timescale": 1.0, "start": 0.0, "end": 8.0 }
                    ],
                    "zoomSegments": []
                }))
                .unwrap(),
            );
            editor.timeline = timeline::TimelineModel::build(&editor.project, false, false);
            editor.playhead = 9.5;
            editor.delete_clip_side(None, edits::ClipSide::Left, window, cx);
            assert_eq!(
                editor
                    .notice
                    .as_ref()
                    .map(|notice| notice.message.to_string()),
                Some("Less than 1 second would remain".to_string())
            );
        });
    }

    #[gpui::test]
    fn caption_download_tick_rebuilds_only_the_sidebar(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;

        let project = tempfile::tempdir().unwrap();
        let project_path = project.path().to_path_buf();
        let (editor, cx) = cx
            .add_window_view(move |window, cx| EditorWindow::new(project_path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("captions".into(), window, cx);
        });
        let sidebar = editor.read_with(cx, |editor, _| editor.sidebar_view.clone());
        let editor_notifies = Rc::new(Cell::new(0));
        let sidebar_notifies = Rc::new(Cell::new(0));
        let _subscriptions = cx.update(|_, cx| {
            let editor_count = editor_notifies.clone();
            let sidebar_count = sidebar_notifies.clone();
            [
                cx.observe(&editor, move |_, _| {
                    editor_count.set(editor_count.get() + 1)
                }),
                cx.observe(&sidebar, move |_, _| {
                    sidebar_count.set(sidebar_count.get() + 1)
                }),
            ]
        });
        cx.run_until_parked();
        editor_notifies.set(0);
        sidebar_notifies.set(0);

        editor.update(cx, |editor, cx| editor.repaint_caption_download(cx));

        assert_eq!(editor_notifies.get(), 0);
        assert_eq!(sidebar_notifies.get(), 1);
    }

    #[gpui::test]
    #[ignore = "benchmark"]
    fn caption_download_ticks_rebuild_count_benchmark(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;

        const TICKS: usize = 100;
        let project = tempfile::tempdir().unwrap();
        let project_path = project.path().to_path_buf();
        let (editor, cx) = cx
            .add_window_view(move |window, cx| EditorWindow::new(project_path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("captions".into(), window, cx);
        });
        let views = editor.read_with(cx, |editor, _| {
            [
                editor.header.clone(),
                editor.toolbar.clone(),
                editor.transport_controls.clone(),
                editor.sidebar_view.clone(),
                editor.timeline_view.clone(),
            ]
        });
        let rebuilds = Rc::new(Cell::new(0usize));
        let _subscriptions = cx.update(|_, cx| {
            let mut subscriptions = Vec::new();
            for view in &views {
                let count = rebuilds.clone();
                subscriptions.push(cx.observe(view, move |_, _| count.set(count.get() + 1)));
            }
            subscriptions
        });
        cx.run_until_parked();
        rebuilds.set(0);

        for _ in 0..TICKS {
            editor.update(cx, |editor, cx| editor.repaint_caption_download(cx));
            cx.run_until_parked();
        }
        println!(
            "caption download: {} section view rebuilds for {TICKS} ticks",
            rebuilds.get()
        );
    }

    #[gpui::test]
    fn field_sync_rewrites_only_unfocused_fields_whose_value_moved(cx: &mut gpui::TestAppContext) {
        use crate::{editor_panels::FieldKey, editor_tabs::OffsetKind};

        fn text(
            editor: &Entity<EditorWindow>,
            key: FieldKey,
            cx: &mut gpui::VisualTestContext,
        ) -> String {
            editor.read_with(cx, |editor, cx| {
                editor.field(key).unwrap().read(cx).text().to_string()
            })
        }

        let project = tempfile::tempdir().unwrap();
        let project_path = project.path().to_path_buf();
        let (editor, cx) = cx
            .add_window_view(move |window, cx| EditorWindow::new(project_path.clone(), window, cx));
        let keys = [
            FieldKey::CaptionText(0),
            FieldKey::CaptionStart(0),
            FieldKey::CaptionEnd(0),
            FieldKey::CaptionText(1),
            FieldKey::KeyboardText(0),
            FieldKey::KeyboardEnd(0),
            FieldKey::SyncOffset(0, OffsetKind::Mic),
        ];
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("fields".into(), window, cx);
            editor.project.timeline = Some(timeline_with_captions(vec![serde_json::json!({
                "id": "caption",
                "start": 1.25,
                "end": 3.5,
                "text": "Hello",
            })]));
            for key in keys {
                editor.ensure_field(key, window, cx);
            }
            editor.sync_fields(window, cx);
        });
        let texts = keys.map(|key| text(&editor, key, cx));
        assert_eq!(texts, ["Hello", "1.25", "3.50", "", "Cmd K", "2.00", "0"]);

        let caption = editor.read_with(cx, |editor, _| {
            editor.field(FieldKey::CaptionText(0)).unwrap().clone()
        });
        caption.update(cx, |input, cx| input.select_all_text(cx));
        editor.update_in(cx, |editor, window, cx| editor.sync_fields(window, cx));
        assert_eq!(caption.read_with(cx, |input, _| input.selection()), 0..5);

        let start_focus = editor.read_with(cx, |editor, cx| {
            editor
                .field(FieldKey::CaptionStart(0))
                .unwrap()
                .read(cx)
                .focus_handle()
        });
        editor.update_in(cx, |editor, window, cx| {
            window.focus(&start_focus, cx);
            let segment = &mut editor.project.timeline.as_mut().unwrap().caption_segments[0];
            segment.start = 2.;
            segment.text = "Bye".into();
            editor.sync_fields(window, cx);
        });
        assert_eq!(text(&editor, FieldKey::CaptionText(0), cx), "Bye");
        assert_eq!(caption.read_with(cx, |input, _| input.selection()), 3..3);
        assert_eq!(text(&editor, FieldKey::CaptionStart(0), cx), "1.25");
    }

    #[gpui::test]
    #[ignore = "benchmark"]
    fn field_sync_benchmark(cx: &mut gpui::TestAppContext) {
        use crate::editor_panels::FieldKey;

        const CAPTIONS: usize = 300;
        const PASSES: usize = 200;
        let project = tempfile::tempdir().unwrap();
        let project_path = project.path().to_path_buf();
        let (editor, cx) = cx
            .add_window_view(move |window, cx| EditorWindow::new(project_path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("fields".into(), window, cx);
            let captions = (0..CAPTIONS)
                .map(|index| {
                    serde_json::json!({
                        "id": format!("caption-{index}"),
                        "start": index as f64,
                        "end": index as f64 + 0.9,
                        "text": "A caption line of ordinary length with some words in it",
                    })
                })
                .collect();
            editor.project.timeline = Some(timeline_with_captions(captions));
            for index in 0..CAPTIONS {
                editor.ensure_field(FieldKey::CaptionText(index), window, cx);
                editor.ensure_field(FieldKey::CaptionStart(index), window, cx);
                editor.ensure_field(FieldKey::CaptionEnd(index), window, cx);
            }
            editor.sync_fields(window, cx);
        });
        let started = std::time::Instant::now();
        editor.update_in(cx, |editor, window, cx| {
            for _ in 0..PASSES {
                editor.sync_fields(window, cx);
            }
        });
        let elapsed = started.elapsed();
        println!(
            "field sync: {} fields, {:.1} us per pass",
            CAPTIONS * 3,
            elapsed.as_secs_f64() * 1e6 / PASSES as f64
        );
    }
}

#[cfg(test)]
mod add_caption_ui_tests {
    use gpui::{AppContext, Context, Entity, IntoElement, Render, Window, div};

    use crate::editor_window::EditorWindow;

    struct View {
        editor: Entity<EditorWindow>,
        _project: tempfile::TempDir,
    }

    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn fixture(
        cx: &mut gpui::TestAppContext,
        captions: serde_json::Value,
    ) -> (Entity<EditorWindow>, &mut gpui::VisualTestContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let editor = cx.new(|cx| EditorWindow::new(path, window, cx));
            editor.update(cx, |editor, _| {
                editor.project = serde_json::from_value(serde_json::json!({
                    "timeline": {
                        "segments": [{ "start": 0.0, "end": 10.0, "timescale": 1.0 }],
                        "zoomSegments": []
                    },
                    "captions": captions
                }))
                .unwrap();
                editor.clip_display_durations = vec![10.0];
                editor.total = 10.0;
                frameever_project::synchronize_captions(&mut editor.project, &[10.0]);
            });
            View {
                editor,
                _project: directory,
            }
        });
        (view.read_with(cx, |view, _| view.editor.clone()), cx)
    }

    fn texts(editor: &mut EditorWindow) -> Vec<(String, f64, f64)> {
        frameever_project::synchronize_captions(&mut editor.project, &[10.0]);
        editor
            .project
            .timeline
            .as_ref()
            .unwrap()
            .caption_segments
            .iter()
            .map(|segment| (segment.text.clone(), segment.start, segment.end))
            .collect()
    }

    #[gpui::test]
    fn the_playhead_caption_takes_the_next_free_gap(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(
            cx,
            serde_json::json!({
                "segments": [{ "id": "segment-0", "start": 2.0, "end": 4.0, "text": "spoken",
                    "words": [{ "text": "spoken", "start": 2.0, "end": 4.0 }] }],
                "settings": { "enabled": false },
                "sourceTimed": true
            }),
        );
        editor.update_in(cx, |editor, window, cx| {
            assert!(editor.add_caption_at(
                2.5,
                crate::editor_edits::NEW_CAPTION_LENGTH,
                false,
                window,
                cx
            ));
            assert!(editor.tracks.caption);
            assert!(editor.project.captions.as_ref().unwrap().settings.enabled);
            assert_eq!(
                texts(editor),
                [
                    ("spoken".to_string(), 2.0, 4.0),
                    ("New caption".to_string(), 4.0, 6.0)
                ]
            );
            assert!(editor.add_caption_at(9.5, 1.0, true, window, cx));
            assert_eq!(texts(editor)[2], ("New caption".to_string(), 9.0, 10.0));
            let doc =
                crate::transcript::model::flatten_words(editor.project.captions.as_ref().unwrap());
            assert_eq!(doc.len(), 1);
        });
    }

    #[gpui::test]
    fn a_full_caption_track_refuses_with_a_notice(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(
            cx,
            serde_json::json!({
                "segments": [{ "id": "caption-full", "start": 0.0, "end": 10.0, "text": "all" }],
                "settings": { "enabled": true },
                "sourceTimed": true
            }),
        );
        editor.update_in(cx, |editor, window, cx| {
            let before = serde_json::to_value(&editor.project).unwrap();
            assert!(!editor.add_caption_at(5.0, 2.0, false, window, cx));
            assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
            assert!(editor.notice.is_some());
        });
    }
}

#[cfg(test)]
mod typed_keys_ui_tests {
    use gpui::{AppContext, Context, Entity, IntoElement, Render, Window, div};

    use crate::editor_window::EditorWindow;

    struct View {
        editor: Entity<EditorWindow>,
        _project: tempfile::TempDir,
    }

    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn fixture(
        cx: &mut gpui::TestAppContext,
        keyboard_segments: serde_json::Value,
    ) -> (Entity<EditorWindow>, &mut gpui::VisualTestContext) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let editor = cx.new(|cx| EditorWindow::new(path, window, cx));
            editor.update(cx, |editor, _| {
                editor.project = serde_json::from_value(serde_json::json!({
                    "timeline": {
                        "segments": [{ "start": 0.0, "end": 20.0, "timescale": 1.0 }],
                        "zoomSegments": [],
                        "keyboardSegments": keyboard_segments
                    }
                }))
                .unwrap();
                editor.clip_display_durations = vec![20.0];
                editor.total = 20.0;
            });
            View {
                editor,
                _project: directory,
            }
        });
        (view.read_with(cx, |view, _| view.editor.clone()), cx)
    }

    fn shown(editor: &EditorWindow) -> Vec<(String, f64, f64)> {
        editor
            .project
            .timeline
            .as_ref()
            .unwrap()
            .keyboard_segments
            .iter()
            .map(|segment| (segment.display_text.clone(), segment.start, segment.end))
            .collect()
    }

    #[gpui::test]
    fn typed_words_are_added_from_the_playhead_one_key_per_word(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx, serde_json::json!([]));
        editor.update_in(cx, |editor, window, cx| {
            assert!(editor.add_typed_keys("hello big world", 3.0, window, cx));
            let added = shown(editor);
            let words: Vec<_> = added.iter().map(|(text, _, _)| text.as_str()).collect();
            assert_eq!(words, ["hello", "big", "world"]);
            assert!((added[0].1 - 3.0).abs() < 1e-9);
            assert!(added.windows(2).all(|pair| pair[0].2 <= pair[1].1 + 1e-9));
            assert!(editor.tracks.keyboard);
            assert!(editor.project.keyboard.as_ref().unwrap().settings.enabled);
        });
    }

    #[gpui::test]
    fn a_shortcut_written_in_words_is_one_key_whatever_the_split(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx, serde_json::json!([]));
        editor.update_in(cx, |editor, window, cx| {
            editor.project.keyboard = Some(frameever_project::KeyboardData::default());
            editor
                .project
                .keyboard
                .as_mut()
                .unwrap()
                .settings
                .typing_split = "keys".into();
            assert!(editor.add_typed_keys("cmd+shift+p", 1.0, window, cx));
            let added = shown(editor);
            assert_eq!(added.len(), 1);
            assert_eq!(added[0].0, "⌘⇧P");
        });
    }

    #[gpui::test]
    fn blank_text_adds_nothing(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx, serde_json::json!([]));
        editor.update_in(cx, |editor, window, cx| {
            let before = serde_json::to_value(&editor.project).unwrap();
            assert!(!editor.add_typed_keys("   ", 1.0, window, cx));
            assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
        });
    }

    #[gpui::test]
    fn a_full_keyboard_track_refuses_with_a_notice(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(
            cx,
            serde_json::json!([{ "id": "kb-0", "start": 0.0, "end": 20.0, "displayText": "x" }]),
        );
        editor.update_in(cx, |editor, window, cx| {
            let before = serde_json::to_value(&editor.project).unwrap();
            assert!(!editor.add_typed_keys("hello", 5.0, window, cx));
            assert_eq!(serde_json::to_value(&editor.project).unwrap(), before);
            assert!(editor.notice.is_some());
        });
    }

    #[gpui::test]
    fn the_sound_volumes_write_the_project_whichever_segment_is_edited(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = fixture(cx, serde_json::json!([]));
        editor.update_in(cx, |editor, window, cx| {
            editor.ready_without_engine = true;
            editor.sidebar.style_target = Some((0, crate::editor_sidebar::StyleGroup::Cursor));
            editor.apply_keyboard_slider(
                crate::editor_tabs::KeyboardSlider::SoundVolume,
                30.,
                window,
                cx,
            );
            editor.apply_cursor_slider(
                crate::editor_tabs::CursorSlider::ClickSoundVolume,
                40.,
                window,
                cx,
            );
            let keyboard = editor.project.keyboard.as_ref().unwrap();
            assert!((keyboard.settings.key_sound_volume - 0.3).abs() < 1e-6);
            assert!((editor.project.cursor.click_sound_volume - 0.4).abs() < 1e-6);
        });
    }

    #[gpui::test]
    fn the_keyboard_and_cursor_tabs_build_with_the_sounds_on(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = fixture(cx, serde_json::json!([]));
        editor.update_in(cx, |editor, window, cx| {
            editor.ready_without_engine = true;
            editor.project.keyboard = Some(frameever_project::KeyboardData::default());
            editor
                .project
                .keyboard
                .as_mut()
                .unwrap()
                .settings
                .key_sounds = true;
            editor.project.cursor.click_sounds = true;
            editor.open_key_composer(window, cx);
            assert_eq!(
                editor.sidebar.tab,
                crate::editor_sidebar::SidebarTab::Keyboard
            );
            assert!(
                editor
                    .field(crate::editor_panels::FieldKey::KeyComposer)
                    .is_some()
            );
            let _ = editor.render_keyboard_tab(cx);
            let _ = editor.render_cursor_tab(cx);
        });
    }
}

#[cfg(test)]
mod clip_speed_tests {
    use super::*;

    #[test]
    fn typed_clip_speeds_round_to_a_twentieth_and_stay_in_range() {
        assert_eq!(parse_clip_speed("1.25"), Some(1.25));
        assert_eq!(parse_clip_speed(" 1.3x "), Some(1.3));
        assert_eq!(parse_clip_speed("0,75"), Some(0.75));
        assert_eq!(parse_clip_speed("1.234"), Some(1.25));
        assert_eq!(parse_clip_speed("8"), Some(8.0));
        assert_eq!(parse_clip_speed("0.2"), None);
        assert_eq!(parse_clip_speed("9"), None);
        assert_eq!(parse_clip_speed("fast"), None);
        assert_eq!(parse_clip_speed(""), None);
        assert!(CLIP_SPEED_PRESETS.contains(&0.75));
        assert!(CLIP_SPEED_PRESETS.contains(&1.25));
    }

    #[gpui::test]
    fn a_typed_speed_sets_the_clip_and_a_bad_one_is_dropped(cx: &mut gpui::TestAppContext) {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().to_path_buf();
        let (editor, cx) =
            cx.add_window_view(move |window, cx| EditorWindow::new(path.clone(), window, cx));
        editor.update_in(cx, |editor, window, cx| {
            editor.project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [
                        {"recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 4.0}
                    ],
                    "zoomSegments": []
                }))
                .unwrap(),
            );
            editor.history.record(&editor.project);
            editor.open_clip_menu_at(0, point(px(200.), px(400.)), window, cx);
            let input = editor.clip_speed_input.clone().unwrap();
            let timescale = |editor: &EditorWindow| {
                editor.project.timeline.as_ref().unwrap().segments[0].timescale
            };
            for (typed, expected, shown) in
                [("1.3", 1.3, "1.3"), ("12", 1.3, "1.3"), ("1.25x", 1.25, "")]
            {
                input.update(cx, |input, cx| input.set_text(typed.to_string(), cx));
                editor.on_clip_speed_input(&ui::TextInputEvent::Confirmed, window, cx);
                assert!(
                    (timescale(editor) - expected).abs() < 1e-9,
                    "typing {typed} left the clip at {}",
                    timescale(editor)
                );
                assert_eq!(input.read(cx).text(), shown);
            }
        });
        drop(project);
    }
}
