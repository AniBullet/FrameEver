//! The fullscreen target-select overlays -- `target-select-overlay.tsx`,
//! natively.
//!
//! One transparent window per display, opened when a capture target mode is
//! armed in the main window. The overlays own the real "Start Recording" flow:
//! the display variant records the display it covers, the window variant the
//! window under the cursor, the area variant a crop drawn on top of the
//! desktop.
//!
//! Two pieces live here:
//!
//! * [`TargetSelect`], an app-scoped entity holding the armed mode and what is
//!   under the cursor. The Tauri app computes the same thing in a 50ms tokio
//!   loop and pushes it to every overlay webview as a `TargetUnderCursor`
//!   event (`src-tauri/src/target_select_overlay.rs`); here the loop runs on
//!   gpui's background executor and the overlays observe the entity.
//! * [`OverlayWindow`], the per-display view.
//!
//! Metrics are transcribed from the TSX with the Tailwind class quoted next to
//! them, the same convention `main_window.rs` uses.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use frameever_recording::sources::screen_capture::ScreenCaptureTarget;
use gpui::{
    App, AppContext as _, Context, Entity, FontWeight, Global, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Render, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px, svg,
};
use scap_targets::{
    DisplayId, WindowId,
    bounds::{LogicalBounds, LogicalPosition, LogicalSize},
};

mod area_math;
mod attached_bar;
mod magnifier;

use attached_bar::{BAR_EDGE, BAR_HEIGHT, BarSpot, BarTarget, place_bar, work_area_on_display};

use area_math::{
    AREA_RATIOS, AreaScreen, area_between, area_exact_size, area_fill, area_from_anchor_with_ratio,
    area_resize_with_ratio, area_resized_by, area_snap_rects, area_with_ratio, drag_ratio,
    exact_common_ratio, fit_candidate, ratio_value, snap_area_point, snap_area_rect,
    snap_area_to_ratio, snap_resize_point, starting_area, store_area_ratio,
    store_area_snap_to_ratio, store_last_area, store_locked_area, stored_area_ratio,
    stored_area_snap_to_ratio, stored_locked_area,
};

fn area_screen(display: &scap_targets::Display, cx: &App) -> AreaScreen {
    AreaScreen {
        id: display.id().to_string(),
        uuid: app_windows::display_uuid(display, cx),
    }
}

const AREA_SELECTION_STORE: &str = "area_selection";

fn usable_last_area(bounds: AreaRect, space: AreaRect, purpose: PickerPurpose) -> Option<AreaRect> {
    [
        bounds.x,
        bounds.y,
        bounds.width,
        bounds.height,
        space.width,
        space.height,
    ]
    .into_iter()
    .all(f32::is_finite)
    .then_some(bounds)
    .filter(|bounds| {
        bounds.x >= space.x
            && bounds.y >= space.y
            && bounds.right() <= space.right()
            && bounds.bottom() <= space.bottom()
            && bounds.is_valid_for(area_min_size(purpose))
    })
}

pub(crate) fn last_locked_target(purpose: PickerPurpose, cx: &App) -> Option<ScreenCaptureTarget> {
    let locked = stored_locked_area()?;
    let display = scap_targets::Display::list()
        .into_iter()
        .find(|display| area_screen(display, cx).owns(&locked))?;
    let size = display.logical_size()?;
    let size = (size.width() as f32, size.height() as f32);
    let space = area_space(DesktopFrame::of(&display), size);
    let bounds = usable_last_area(locked.bounds, space, purpose)?;
    Some(ScreenCaptureTarget::Area {
        screen: display.id(),
        bounds: bounds.to_bounds(),
    })
}

#[cfg(test)]
mod tray_last_area_tests {
    use super::*;

    #[test]
    fn tray_last_area_preserves_the_lock_and_rejects_stale_geometry() {
        let area = AreaRect {
            x: 100.,
            y: 60.,
            width: 800.,
            height: 600.,
        };
        assert_eq!(
            usable_last_area(
                area,
                AreaRect::of_size((1920., 1080.)),
                PickerPurpose::Record
            ),
            Some(area)
        );
        assert_eq!(
            usable_last_area(area, AreaRect::of_size((640., 480.)), PickerPurpose::Record),
            None
        );
        assert_eq!(
            usable_last_area(
                AreaRect {
                    width: f32::NAN,
                    ..area
                },
                AreaRect::of_size((1920., 1080.)),
                PickerPurpose::Record
            ),
            None
        );
        assert_eq!(
            usable_last_area(
                AreaRect { x: -5., ..area },
                AreaRect::of_size((1920., 1080.)),
                PickerPurpose::Screenshot
            ),
            None
        );
        let small = AreaRect {
            width: 40.,
            height: 30.,
            ..area
        };
        assert_eq!(
            usable_last_area(
                small,
                AreaRect::of_size((1920., 1080.)),
                PickerPurpose::Record
            ),
            None
        );
        assert_eq!(
            usable_last_area(
                small,
                AreaRect::of_size((1920., 1080.)),
                PickerPurpose::Screenshot
            ),
            Some(small)
        );
        let across = AreaRect { x: 1700., ..area };
        let two_displays = AreaRect::of_size((3840., 1080.));
        assert_eq!(
            usable_last_area(across, two_displays, PickerPurpose::Record),
            Some(across)
        );
    }
}

use crate::{
    app_windows,
    editor_canvas::{GuideAxis, NormRect, SnapGuide},
    i18n::{n, t, tc, tr},
    main_window::{Mode, TargetType},
    theme::Theme,
};

/// How often the cursor probe runs. The Tauri loop sleeps 50ms between
/// `Display::get_containing_cursor` / `Window::get_topmost_at_cursor` reads;
/// this one is a touch lazier because each probe walks the whole window list
/// through `CGWindowListCopyWindowInfo` and the result only drives a
/// highlight rectangle.
const POLL_INTERVAL: Duration = Duration::from_millis(80);

/// `MIN_SIZE` in the TSX -- the smallest area selection that can be recorded.
const AREA_MIN_SIZE: f32 = 150.;

/// `MIN_SCREENSHOT_SIZE` in the TSX: a screenshot area only has to be a
/// pixel, not the 150px a recording needs.
const SCREENSHOT_MIN_SIZE: f32 = 1.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerPurpose {
    Record,
    Screenshot,
}

fn area_min_size(purpose: PickerPurpose) -> f32 {
    match purpose {
        PickerPurpose::Screenshot => SCREENSHOT_MIN_SIZE,
        PickerPurpose::Record => AREA_MIN_SIZE,
    }
}

fn required_window_title_matches(required: Option<&str>, actual: Option<&str>) -> bool {
    required.is_none_or(|required| actual == Some(required))
}

fn overlay_display_is_active(
    cursor_display: Option<&DisplayId>,
    display: &DisplayId,
    only_overlay: bool,
) -> bool {
    cursor_display.map_or(only_overlay, |cursor| cursor == display)
}

fn overlay_viewport_size(viewport: (f32, f32), previous: (f32, f32)) -> (f32, f32) {
    if viewport.0.is_finite() && viewport.1.is_finite() && viewport.0 > 0. && viewport.1 > 0. {
        viewport
    } else {
        previous
    }
}

fn recording_devices_available(cx: &App) -> bool {
    crate::session::RecordingSession::global(cx).read(cx).phase == crate::session::Phase::Idle
        && cx
            .global::<app_windows::AppWindows>()
            .main
            .read(cx)
            .is_ok_and(|view| !view.is_preparing_recording())
}

/// How close to an edge or corner counts as grabbing that handle. The TSX's
/// corner buttons are 30px boxes hung 12px outside the crop and its edge
/// buttons are 10px strips straddling the border; this is the same reach
/// expressed as a distance test, because the hit zones are computed in one
/// place here rather than being eight elements with their own listeners.
const AREA_HANDLE_GRAB: f32 = 12.;

const COUNTDOWN_OPTIONS: &[(u32, &str)] = &[
    (0, n!("Off")),
    (3, n!("3 seconds")),
    (5, n!("5 seconds")),
    (10, n!("10 seconds")),
];

fn snap_off(modifiers: &gpui::Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

fn render_thirds(crop: AreaRect, theme: &Theme) -> impl IntoElement {
    let line = Theme::with_alpha(theme.fixed_white, 0.28);
    let mut grid = div()
        .absolute()
        .left(px(crop.x))
        .top(px(crop.y))
        .w(px(crop.width))
        .h(px(crop.height));
    for third in [1. / 3., 2. / 3.] {
        grid = grid
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px((crop.width * third).round()))
                    .w(px(1.))
                    .h_full()
                    .bg(line),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px((crop.height * third).round()))
                    .h(px(1.))
                    .w_full()
                    .bg(line),
            );
    }
    grid
}

const AREA_RESHAPE: Duration = Duration::from_millis(240);

/// The window under the cursor, as the overlays need it.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredWindow {
    pub id: WindowId,
    pub app_name: String,
    pub display_id: DisplayId,
    /// Bounds relative to the display's top-left, in logical points -- exactly
    /// what the overlay window's own coordinate space is. Carried as our own
    /// rect rather than `LogicalBounds` so the poll can compare frames for
    /// equality (`scap_targets`' bounds are not `PartialEq`).
    pub bounds: AreaRect,
}

impl HoveredWindow {
    pub fn from_window(window: &scap_targets::Window) -> Option<Self> {
        let bounds = window.display_relative_logical_bounds()?;
        Some(Self {
            id: window.id(),
            app_name: window.owner_name()?,
            display_id: window.display()?.id(),
            bounds: AreaRect {
                x: bounds.position().x() as f32,
                y: bounds.position().y() as f32,
                width: bounds.size().width() as f32,
                height: bounds.size().height() as f32,
            },
        })
    }
}

/// App-scoped target-select state: which mode is armed, what the cursor is
/// over, and which window a click has locked onto.
pub struct TargetSelect {
    capture_epoch: u64,
    /// `None` when no overlays are up.
    pub mode: Option<TargetType>,
    pub recording_mode: Mode,
    pub purpose: PickerPurpose,
    pub cursor_display: Option<DisplayId>,
    pub hovered_window: Option<HoveredWindow>,
    /// A window locked in by a click (or seeded from the main window's picker),
    /// which the highlight sticks to until another window is clicked.
    pub pinned_window: Option<HoveredWindow>,
    microphone_fill: f32,
    /// App icons by window id, fetched once per window.
    arranged: HashMap<String, ArrangedWindow>,
    pub focus_window: bool,
    pub focus_center: bool,
    pub window_audio_only: bool,
    pub span: Option<SpanArea>,
    _poll: Option<gpui::Task<()>>,
}

#[derive(Clone, Copy)]
enum WindowSwitch {
    Alone,
    Center,
    AppSound,
}

#[derive(Clone)]
pub struct ArrangedWindow {
    pub window: HoveredWindow,
    pub placement: Option<crate::foreign_window::Placement>,
}

enum Arrangement {
    Frame(AreaRect),
    PutBack(ArrangedWindow),
}

async fn wait_for_app_control_prompt(cx: &mut gpui::AsyncApp) -> bool {
    let poll = |cx: &mut gpui::AsyncApp| {
        cx.background_executor()
            .spawn(async { crate::platform::app_control_prompt_visible() })
    };
    let mut seen = false;
    for _ in 0..8 {
        if poll(cx).await {
            seen = true;
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
    }
    if !seen {
        return false;
    }
    cx.update(|cx| app_windows::lower_target_overlays(true, cx));
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline && poll(cx).await {
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
    }
    true
}

fn resize_needs_app_choice(arrangement: &Arrangement) -> bool {
    cfg!(target_os = "macos")
        && matches!(arrangement, Arrangement::Frame(_))
        && crate::permissions::grants_are_settings_only()
        && crate::foreign_window::can_arrange()
}

const FOCUS_SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

fn saved_focus() -> bool {
    FOCUS_SUPPORTED
        && crate::store::GeneralSettings::load().window_capture_style
            == crate::store::WindowCaptureStyle::FocusedWindow
}

struct TargetSelectGlobal(Entity<TargetSelect>);
impl Global for TargetSelectGlobal {}

impl TargetSelect {
    pub fn init(cx: &mut App) -> Entity<Self> {
        let select = cx.new(|_| Self {
            capture_epoch: 0,
            mode: None,
            recording_mode: Mode::Instant,
            purpose: PickerPurpose::Record,
            cursor_display: None,
            hovered_window: None,
            pinned_window: None,
            microphone_fill: 0.,
            arranged: HashMap::new(),
            focus_window: saved_focus(),
            focus_center: crate::store::GeneralSettings::load().focus_center,
            window_audio_only: crate::store::GeneralSettings::load().window_audio_only,
            span: None,
            _poll: None,
        });
        cx.set_global(TargetSelectGlobal(select.clone()));
        select
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<TargetSelectGlobal>().0.clone()
    }

    /// Arm (or disarm) a target mode. Starts and stops the cursor probe.
    pub fn arm(
        &mut self,
        mode: Option<TargetType>,
        recording_mode: Mode,
        purpose: PickerPurpose,
        pinned_window: Option<HoveredWindow>,
        cx: &mut Context<Self>,
    ) {
        self.capture_epoch = self.capture_epoch.wrapping_add(1);
        self.recording_mode = recording_mode;
        self.purpose = purpose;
        self.pinned_window = pinned_window;
        if self.mode.is_none() && mode.is_some() {
            crate::foreign_window::put_back_all(self.take_arranged(), cx.background_executor());
            self.focus_window = saved_focus();
            let saved = crate::store::GeneralSettings::load();
            self.focus_center = saved.focus_center;
            self.window_audio_only = saved.window_audio_only;
        }
        if self.mode == mode {
            cx.notify();
            return;
        }
        self.mode = mode;
        self.span = None;
        self.hovered_window = None;
        if mode.is_some() {
            self.start_polling(cx);
        } else {
            self._poll = None;
            self.cursor_display = None;
        }
        cx.notify();
    }

    pub fn set_span(&mut self, span: Option<SpanArea>, cx: &mut Context<Self>) {
        if self.span != span {
            self.span = span;
            cx.notify();
        }
    }

    pub fn set_recording_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.recording_mode != mode {
            self.capture_epoch = self.capture_epoch.wrapping_add(1);
            self.recording_mode = mode;
            cx.notify();
        }
    }

    /// The window the window-variant overlay should highlight: a locked
    /// selection wins over what the cursor is currently over, matching
    /// `activeWindow = selectedWindow() ?? targetUnderCursor.window`.
    pub fn active_window(&self) -> Option<&HoveredWindow> {
        self.pinned_window.as_ref().or(self.hovered_window.as_ref())
    }

    pub fn remember_arranged(&mut self, window: &HoveredWindow) {
        self.arranged
            .entry(window.id.to_string())
            .or_insert_with(|| ArrangedWindow {
                window: window.clone(),
                placement: crate::foreign_window::placement(&window.id),
            });
    }

    pub fn arranged_original(&self, id: &WindowId) -> Option<&ArrangedWindow> {
        self.arranged.get(&id.to_string())
    }

    pub fn has_arranged(&self) -> bool {
        !self.arranged.is_empty()
    }

    pub fn take_arranged(&mut self) -> Vec<ArrangedWindow> {
        self.arranged.drain().map(|(_, window)| window).collect()
    }

    pub fn set_pinned(&mut self, window: HoveredWindow, cx: &mut Context<Self>) {
        if self.pinned_window.as_ref() != Some(&window) {
            self.pinned_window = Some(window);
            cx.notify();
        }
    }

    /// Lock the highlight onto whatever the cursor is over -- the TSX's
    /// click-anywhere-to-select behavior.
    fn pin_hovered(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(hovered) = self.hovered_window.clone()
            && self.pinned_window.as_ref().map(|window| &window.id) != Some(&hovered.id)
        {
            self.pinned_window = Some(hovered);
            cx.notify();
            return true;
        }
        false
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        self._poll = Some(cx.spawn(async move |this, cx| {
            loop {
                // Only the window variant needs the (much more expensive)
                // window probe; the others just want to know which display the
                // cursor is on.
                let Ok(want_window) =
                    this.read_with(cx, |this, _| this.mode == Some(TargetType::Window))
                else {
                    return;
                };

                let probe = cx
                    .background_executor()
                    .spawn(async move {
                        let display = scap_targets::Display::get_containing_cursor()
                            .map(|display| display.id());
                        let window = want_window
                            .then(crate::devices::topmost_foreign_window_at_cursor)
                            .flatten()
                            .as_ref()
                            .and_then(HoveredWindow::from_window);
                        (display, window)
                    })
                    .await;

                let Ok((active, changed)) = this.update(cx, |this: &mut Self, cx| {
                    let (display, window) = probe;
                    let microphone_fill = crate::ui::MicrophoneLevel::capture_fill(cx);
                    let changed = this.cursor_display != display
                        || this.hovered_window != window
                        || this.microphone_fill != microphone_fill;
                    this.microphone_fill = microphone_fill;
                    this.cursor_display = display;
                    this.hovered_window = window;
                    if changed {
                        cx.notify();
                    }

                    (this.active_window().cloned(), changed)
                }) else {
                    return;
                };
                // The overlay's camera-parking effect runs off the same signal
                // as the highlight (`target-select-overlay.tsx:518-545`), and
                // like the repaint below it has to happen with no entity borrow
                // held -- it moves a native window.
                cx.update(|cx| app_windows::sync_camera_park(active, cx));

                // Repaint the overlays explicitly: none of them is the active
                // window while the user hovers another app, and an inactive
                // window only repaints when asked (the unit-2 finding). A tick
                // that changed nothing they draw has nothing to repaint.
                if changed {
                    cx.update(app_windows::refresh_target_overlays);
                }
                cx.background_executor().timer(POLL_INTERVAL).await;
            }
        }));
    }
}

/// A rectangle in the overlay's own coordinate space: display-relative logical
/// points, which is also what `ScreenCaptureTarget::Area` wants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl AreaRect {
    fn right(&self) -> f32 {
        self.x + self.width
    }

    fn bottom(&self) -> f32 {
        self.y + self.height
    }

    fn is_valid_for(&self, min: f32) -> bool {
        self.width >= min && self.height >= min
    }

    fn intersected(self, display: (f32, f32)) -> Option<Self> {
        let (left, top) = (self.x.max(0.), self.y.max(0.));
        let (right, bottom) = (self.right().min(display.0), self.bottom().min(display.1));
        (right > left && bottom > top).then_some(Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    #[cfg(test)]
    fn scaled(self, scale: f32) -> Self {
        Self {
            x: self.x * scale,
            y: self.y * scale,
            width: self.width * scale,
            height: self.height * scale,
        }
    }

    pub(crate) fn of_size(size: (f32, f32)) -> Self {
        Self {
            x: 0.,
            y: 0.,
            width: size.0,
            height: size.1,
        }
    }

    fn offset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    fn clamped_within(self, space: AreaRect) -> Self {
        self.offset(-space.x, -space.y)
            .clamped((space.width, space.height))
            .offset(space.x, space.y)
    }

    fn extends_beyond(&self, display: (f32, f32)) -> bool {
        const SLACK: f32 = 0.5;
        self.x < -SLACK
            || self.y < -SLACK
            || self.right() > display.0 + SLACK
            || self.bottom() > display.1 + SLACK
    }

    fn clamped(self, display: (f32, f32)) -> Self {
        let width = self.width.min(display.0);
        let height = self.height.min(display.1);
        Self {
            x: self.x.clamp(0., (display.0 - width).max(0.)),
            y: self.y.clamp(0., (display.1 - height).max(0.)),
            width,
            height,
        }
    }

    /// `x,y,width,height` -- the `FRAMEEVER_GPUI_AUTO_AREA` harness format.
    pub fn parse(spec: &str) -> Option<Self> {
        let values: Vec<f32> = spec
            .split(',')
            .map(|part| part.trim().parse().ok())
            .collect::<Option<Vec<f32>>>()?;
        let [x, y, width, height] = values[..] else {
            return None;
        };
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    fn to_bounds(self) -> LogicalBounds {
        LogicalBounds::new(
            LogicalPosition::new(self.x as f64, self.y as f64),
            LogicalSize::new(self.width as f64, self.height as f64),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DesktopFrame {
    origin: (f64, f64),
    scale: f64,
}

#[cfg(windows)]
fn physical_display_bounds(display: &scap_targets::Display) -> Option<[f64; 4]> {
    let bounds = display.raw_handle().physical_bounds()?;
    Some([
        bounds.position().x(),
        bounds.position().y(),
        bounds.size().width(),
        bounds.size().height(),
    ])
}

#[cfg(not(windows))]
fn physical_display_bounds(_display: &scap_targets::Display) -> Option<[f64; 4]> {
    None
}

impl DesktopFrame {
    pub(crate) fn of(display: &scap_targets::Display) -> Option<Self> {
        let [x, y, width, _] = physical_display_bounds(display)?;
        let logical = display.logical_size()?;
        Some(Self {
            origin: (x, y),
            scale: width / logical.width().max(1.),
        })
    }

    fn to_desktop(self, area: AreaRect) -> [f64; 4] {
        [
            self.origin.0 + f64::from(area.x) * self.scale,
            self.origin.1 + f64::from(area.y) * self.scale,
            f64::from(area.width) * self.scale,
            f64::from(area.height) * self.scale,
        ]
    }

    fn to_local(self, [x, y, width, height]: [f64; 4]) -> AreaRect {
        AreaRect {
            x: ((x - self.origin.0) / self.scale) as f32,
            y: ((y - self.origin.1) / self.scale) as f32,
            width: (width / self.scale) as f32,
            height: (height / self.scale) as f32,
        }
    }
}

fn desktop_union(displays: &[[f64; 4]]) -> Option<[f64; 4]> {
    let left = displays.iter().map(|d| d[0]).reduce(f64::min)?;
    let top = displays.iter().map(|d| d[1]).reduce(f64::min)?;
    let right = displays.iter().map(|d| d[0] + d[2]).reduce(f64::max)?;
    let bottom = displays.iter().map(|d| d[1] + d[3]).reduce(f64::max)?;
    Some([left, top, right - left, bottom - top])
}

fn area_space(frame: Option<DesktopFrame>, display_size: (f32, f32)) -> AreaRect {
    if !cfg!(windows) {
        return AreaRect::of_size(display_size);
    }
    let displays: Vec<[f64; 4]> = scap_targets::Display::list()
        .iter()
        .filter_map(physical_display_bounds)
        .collect();
    match (frame, desktop_union(&displays)) {
        (Some(frame), Some(union)) if displays.len() > 1 => frame.to_local(union),
        _ => AreaRect::of_size(display_size),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpanArea {
    pub owner: DisplayId,
    pub desktop: [f64; 4],
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AreaHandle {
    North,
    South,
    East,
    West,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

impl AreaHandle {
    const ALL: [Self; 8] = [
        Self::NorthWest,
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
    ];

    fn north(self) -> bool {
        matches!(self, Self::North | Self::NorthWest | Self::NorthEast)
    }

    fn south(self) -> bool {
        matches!(self, Self::South | Self::SouthWest | Self::SouthEast)
    }

    fn west(self) -> bool {
        matches!(self, Self::West | Self::NorthWest | Self::SouthWest)
    }

    fn east(self) -> bool {
        matches!(self, Self::East | Self::NorthEast | Self::SouthEast)
    }

    fn is_corner(self) -> bool {
        matches!(
            self,
            Self::NorthWest | Self::NorthEast | Self::SouthWest | Self::SouthEast
        )
    }

    fn cursor(self) -> gpui::CursorStyle {
        use gpui::CursorStyle::*;
        match self {
            Self::North | Self::South => ResizeUpDown,
            Self::East | Self::West => ResizeLeftRight,
            Self::NorthWest | Self::SouthEast => ResizeUpLeftDownRight,
            Self::NorthEast | Self::SouthWest => ResizeUpRightDownLeft,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::North => "handle-n",
            Self::South => "handle-s",
            Self::East => "handle-e",
            Self::West => "handle-w",
            Self::NorthWest => "handle-nw",
            Self::NorthEast => "handle-ne",
            Self::SouthWest => "handle-sw",
            Self::SouthEast => "handle-se",
        }
    }
}

#[derive(Clone, Copy)]
enum AreaDrag {
    /// Drawing a fresh selection from an anchor point.
    Draw {
        anchor: (f32, f32),
        previous: Option<AreaRect>,
        inside: bool,
    },
    /// Dragging the whole selection.
    Move {
        grab: (f32, f32),
        start: AreaRect,
    },
    Resize {
        handle: AreaHandle,
        start: AreaRect,
    },
}

/// One display's overlay.
pub struct OverlayWindow {
    theme: Theme,
    select: Entity<TargetSelect>,
    display_id: DisplayId,
    display_name: String,
    /// Logical size, which is this window's size and the space every
    /// coordinate here lives in.
    display_size: (f32, f32),
    controls_work_area: AreaRect,
    /// Physical pixels, for the `1920x1080 · 60FPS` line.
    physical_size: Option<(u32, u32)>,
    refresh_rate: f64,
    focus: gpui::FocusHandle,
    desktop_frame: Option<DesktopFrame>,
    space: AreaRect,
    crop: Option<AreaRect>,
    drag: Option<AreaDrag>,
    screenshot_frame: magnifier::Capture,
    screenshot_frame_epoch: u64,
    screenshot_frame_task: Option<gpui::Task<()>>,
    magnifier_cursor: Option<(f32, f32)>,
    snap_guides: Vec<SnapGuide>,
    area_ratio: Option<(u32, u32)>,
    area_locked: bool,
    area_restored: bool,
    area_screen: AreaScreen,
    area_snap_to_ratio: bool,
    area_snap: Vec<NormRect>,
    area_windows: Vec<AreaRect>,
    fit_hover: Option<AreaRect>,
    area_windows_requested: bool,
    aspect_menu: Option<crate::ui::MenuState>,
    reshape: Option<(AreaRect, Instant)>,
    window_menu: Option<crate::ui::MenuState>,
    window_reshape: Option<(AreaRect, Instant)>,
    window_drawn: Cell<Option<AreaRect>>,
    recording_area: bool,
    /// The mode menu the start pill's caret drops down -- `menuModes()`
    /// popped up at the event location (`target-select-overlay.tsx:2064-2090,
    /// 2206-2210`). `Some` while it is open.
    mode_menu: Option<crate::ui::MenuState>,
    countdown_menu: Option<crate::ui::MenuState>,
    inline_camera: Option<Entity<crate::camera_window::CameraWindow>>,
    inline_camera_subscription: Option<gpui::Subscription>,
    empty_camera_state: crate::store::CameraWindowState,
    device_menu: Option<OverlayDeviceMenu>,
    _main_subscription: Option<gpui::Subscription>,
}

#[derive(Clone)]
enum OverlayDeviceChoice {
    Camera(Option<crate::devices::CameraOption>),
    CameraPicture,
    Microphone(Option<crate::devices::MicrophoneOption>),
    Access(crate::permissions::OSPermission),
}

struct OverlayDeviceMenu {
    state: crate::ui::MenuState,
    items: Vec<crate::ui::MenuItem>,
    choices: Vec<OverlayDeviceChoice>,
}

const MODE_MENU: [(&str, Mode); 2] = [
    (n!("Studio Mode"), Mode::Studio),
    (n!("Instant Mode"), Mode::Instant),
];

fn mode_menu_items(current: Mode) -> Vec<crate::ui::MenuItem> {
    MODE_MENU
        .into_iter()
        .map(|(label, mode)| crate::ui::MenuItem::new(tr(label), mode == current))
        .collect()
}

/// Overlays are never the active window while the picker is up, and an
/// inactive window may not present a bare notify, so every state an overlay
/// draws asks for its repaint explicitly.
fn repaint(window: &mut Window, cx: &mut Context<OverlayWindow>) {
    cx.notify();
    window.refresh();
}

impl OverlayWindow {
    pub fn new(
        display: &scap_targets::Display,
        select: Entity<TargetSelect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::theme::bind_window(window, cx);
        let theme = Theme::for_window(window, cx, false);
        cx.observe_in(&select, window, |this, _, window, cx| {
            this.yield_lost_span(cx);
            repaint(window, cx)
        })
        .detach();
        let session = crate::session::RecordingSession::global(cx);
        let mut drawn_phase = session.read(cx).phase;
        cx.observe_in(&session, window, move |_, session, window, cx| {
            let phase = session.read(cx).phase;
            if phase != drawn_phase {
                drawn_phase = phase;
                repaint(window, cx);
            }
        })
        .detach();
        let main = cx.global::<app_windows::AppWindows>().main;
        let main_subscription = main
            .update(cx, |_, _, cx| cx.entity())
            .ok()
            .map(|main| cx.observe_in(&main, window, |_, _, window, cx| repaint(window, cx)));
        let media = crate::media_access::MediaAccess::global(cx);
        media.update(cx, |access, cx| access.refresh(cx));
        cx.observe_in(&media, window, |_, _, window, cx| repaint(window, cx))
            .detach();

        let logical = display
            .logical_size()
            .map(|size| (size.width() as f32, size.height() as f32))
            .unwrap_or((1920., 1080.));

        let controls_work_area = display
            .raw_handle()
            .logical_bounds()
            .zip(app_windows::display_work_area(Some(display), cx))
            .map(|(bounds, available)| {
                work_area_on_display(
                    (bounds.position().x() as f32, bounds.position().y() as f32),
                    logical,
                    AreaRect {
                        x: f32::from(available.origin.x),
                        y: f32::from(available.origin.y),
                        width: f32::from(available.size.width),
                        height: f32::from(available.size.height),
                    },
                )
            })
            .unwrap_or(AreaRect {
                x: 0.,
                y: 0.,
                width: logical.0,
                height: logical.1,
            });

        let area_screen = area_screen(display, cx);
        let desktop_frame = DesktopFrame::of(display);
        let space = area_space(desktop_frame, logical);
        let starting = starting_area(&area_screen, space, area_min_size(select.read(cx).purpose));
        if starting
            .bounds
            .is_some_and(|bounds| bounds.extends_beyond(logical))
        {
            let overlay = cx.weak_entity();
            cx.defer(move |cx| {
                overlay.update(cx, |this, cx| this.publish_span(cx)).ok();
            });
        }

        Self {
            theme,
            select,
            display_id: display.id(),
            display_name: display
                .name()
                .unwrap_or_else(|| t!("Display {id}", id = display.id())),
            display_size: logical,
            controls_work_area,
            physical_size: display
                .physical_size()
                .map(|size| (size.width() as u32, size.height() as u32)),
            refresh_rate: display.refresh_rate(),
            focus: cx.focus_handle(),
            desktop_frame,
            space,
            crop: starting.bounds,
            drag: None,
            screenshot_frame: magnifier::Capture::Empty,
            screenshot_frame_epoch: 0,
            screenshot_frame_task: None,
            magnifier_cursor: None,
            snap_guides: Vec::new(),
            area_ratio: stored_area_ratio(),
            area_locked: starting.locked,
            area_restored: starting.bounds.is_some(),
            area_screen,
            area_snap_to_ratio: stored_area_snap_to_ratio(),
            area_snap: area_snap_rects(controls_work_area, &[], logical),
            area_windows: Vec::new(),
            fit_hover: None,
            area_windows_requested: false,
            aspect_menu: None,
            reshape: None,
            window_menu: None,
            window_reshape: None,
            window_drawn: Cell::new(None),
            recording_area: false,
            mode_menu: None,
            countdown_menu: None,
            inline_camera: None,
            inline_camera_subscription: None,
            empty_camera_state: crate::store::load().camera_window.unwrap_or_default(),
            device_menu: None,
            _main_subscription: main_subscription,
        }
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }

    /// Seed an area selection without drawing one -- the harness path
    /// (`FRAMEEVER_GPUI_AUTO_AREA`), since unprivileged synthetic drags are dropped.
    pub fn set_crop(&mut self, crop: AreaRect, cx: &mut Context<Self>) {
        if self.recording_area {
            return;
        }
        self.crop = Some(crop.clamped_within(self.space_for(Some(crop))));
        self.crop_changed(cx);
        cx.notify();
    }

    pub fn commit_area_for_recording(&mut self, cx: &mut Context<Self>) -> bool {
        if self.select.read(cx).mode != Some(TargetType::Area) || self.target(cx).is_none() {
            return false;
        }
        self.recording_area = true;
        self.drag = None;
        self.snap_guides.clear();
        self.mode_menu = None;
        self.countdown_menu = None;
        self.device_menu = None;
        self.aspect_menu = None;
        self.reshape = None;
        cx.notify();
        true
    }

    pub fn is_recording_area(&self) -> bool {
        self.recording_area
    }

    /// The target this overlay would record, or `None` when it has nothing to
    /// record yet (no window under the cursor, no valid area drawn).
    pub fn target(&self, cx: &App) -> Option<ScreenCaptureTarget> {
        if self.recording_area {
            return self.crop.map(|crop| ScreenCaptureTarget::Area {
                screen: self.display_id.clone(),
                bounds: crop.to_bounds(),
            });
        }
        let select = self.select.read(cx);
        let min = area_min_size(select.purpose);
        match select.mode? {
            TargetType::Display => Some(ScreenCaptureTarget::Display {
                id: self.display_id.clone(),
            }),
            TargetType::Window => {
                select
                    .active_window()
                    .map(|window| ScreenCaptureTarget::Window {
                        id: window.id.clone(),
                    })
            }
            TargetType::Area if self.foreign_span(cx).is_some() => None,
            TargetType::Area => self.crop.filter(|crop| crop.is_valid_for(min)).map(|crop| {
                ScreenCaptureTarget::Area {
                    screen: self.display_id.clone(),
                    bounds: crop.to_bounds(),
                }
            }),
            TargetType::CameraOnly => Some(ScreenCaptureTarget::CameraOnly),
            TargetType::AudioOnly => Some(ScreenCaptureTarget::AudioOnly),
        }
    }

    /// The overlay's Start button: close every overlay, then hand the target to
    /// the main window's start path (which opens the bar, hides the main
    /// window and starts the engine).
    pub fn start_recording(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.available_target(cx) else {
            return;
        };
        tracing::info!(target = ?target.kind_str(), "overlay start pressed");
        if self.select.read(cx).purpose == PickerPurpose::Screenshot {
            self.take_selected_screenshot(target, cx);
            return;
        }
        cx.defer(move |cx: &mut App| app_windows::start_recording_from_overlay(target, cx));
    }

    fn take_target_screenshot(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.available_target(cx) else {
            return;
        };
        tracing::info!(target = ?target.kind_str(), "overlay screenshot pressed");
        self.take_selected_screenshot(target, cx);
    }

    fn available_target(&mut self, cx: &mut Context<Self>) -> Option<ScreenCaptureTarget> {
        let target = self.target(cx)?;
        if let ScreenCaptureTarget::Window { id } = &target {
            let window = scap_targets::Window::from_id(id);
            let expected_title = crate::main_window::auto_window_title();
            let actual_title = window.as_ref().and_then(scap_targets::Window::name);
            if window.is_none()
                || !required_window_title_matches(
                    expected_title.as_deref(),
                    actual_title.as_deref(),
                )
            {
                tracing::warn!(
                    window = %id,
                    expected = ?expected_title,
                    actual = ?actual_title,
                    "refusing unavailable or unexpected recording window"
                );
                cx.defer(app_windows::reject_unavailable_window);
                return None;
            }
        }
        Some(target)
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        cx.defer(app_windows::dismiss_target_overlays);
    }

    fn sync_appearance(&mut self, window: &Window, cx: &gpui::App) {
        self.theme.refresh(window, cx, false);
    }

    fn sync_inline_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let camera = (self.select.read(cx).mode == Some(TargetType::CameraOnly))
            .then(|| app_windows::camera_preview_entity(cx))
            .flatten();
        if self.inline_camera.as_ref().map(Entity::entity_id)
            == camera.as_ref().map(Entity::entity_id)
        {
            return;
        }
        self.inline_camera_subscription = camera
            .as_ref()
            .map(|camera| cx.observe_in(camera, window, |_, _, window, cx| repaint(window, cx)));
        self.inline_camera = camera;
    }

    fn crop_changed(&self, cx: &mut Context<Self>) {
        self.publish_span(cx);
        self.sync_area_camera(cx);
    }

    fn spans(&self, crop: Option<AreaRect>) -> bool {
        crop.is_some_and(|crop| crop.extends_beyond(self.display_size))
    }

    fn space_for(&self, crop: Option<AreaRect>) -> AreaRect {
        if self.spans(crop) {
            self.space
        } else {
            AreaRect::of_size(self.display_size)
        }
    }

    fn visible_part(&self, crop: AreaRect) -> AreaRect {
        crop.intersected(self.display_size).unwrap_or(crop)
    }

    fn foreign_span(&self, cx: &App) -> Option<(AreaRect, bool)> {
        let span = self.select.read(cx).span.as_ref()?;
        if span.owner == self.display_id {
            return None;
        }
        let local = self.desktop_frame?.to_local(span.desktop);
        local
            .intersected(self.display_size)
            .map(|_| (local, span.locked))
    }

    fn publish_span(&self, cx: &mut Context<Self>) {
        let owned = self
            .select
            .read(cx)
            .span
            .as_ref()
            .is_some_and(|span| span.owner == self.display_id);
        let next = self
            .crop
            .filter(|crop| crop.extends_beyond(self.display_size))
            .zip(self.desktop_frame)
            .map(|(crop, frame)| SpanArea {
                owner: self.display_id.clone(),
                desktop: frame.to_desktop(crop),
                locked: self.area_locked,
            });
        if next.is_some() || owned {
            self.select
                .update(cx, |select, cx| select.set_span(next, cx));
        }
    }

    fn claim_foreign_span(&mut self, cx: &mut Context<Self>) {
        let Some((local, locked)) = self.foreign_span(cx) else {
            return;
        };
        self.crop = Some(local);
        self.reshape = None;
        self.area_locked = locked;
        if locked {
            store_locked_area(Some((&self.area_screen, local)));
        }
        self.publish_span(cx);
    }

    fn yield_lost_span(&mut self, cx: &mut Context<Self>) {
        let taken = self
            .select
            .read(cx)
            .span
            .as_ref()
            .is_some_and(|span| span.owner != self.display_id);
        if taken && self.drag.is_none() && self.spans(self.crop) {
            self.crop = None;
            self.reshape = None;
            self.area_locked = false;
        }
    }

    fn sync_area_camera(&self, cx: &mut Context<Self>) {
        if self.select.read(cx).purpose == PickerPurpose::Screenshot {
            return;
        }
        let display = self.display_id.clone();
        let crop = self.crop;
        let epoch = app_windows::camera_picker_epoch(cx);
        cx.defer(move |cx| {
            if app_windows::camera_picker_epoch(cx) == epoch {
                app_windows::sync_camera_area(display, crop, cx);
            }
        });
    }

    /// True when the cursor is on this overlay's display -- `data-over` in the
    /// display variant, `isActiveDisplay` in the area variant.
    fn is_active_display(&self, cx: &App) -> bool {
        overlay_display_is_active(
            self.select.read(cx).cursor_display.as_ref(),
            &self.display_id,
            cx.global::<app_windows::AppWindows>().overlays.len() == 1,
        )
    }
}

impl Render for OverlayWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_appearance(window, cx);
        self.sync_inline_camera(window, cx);
        let viewport = window.viewport_size();
        let display_size = overlay_viewport_size(
            (f32::from(viewport.width), f32::from(viewport.height)),
            self.display_size,
        );
        if !self.recording_area && self.display_size != display_size {
            self.display_size = display_size;
            self.crop = self.crop.map(|crop| crop.clamped(display_size));
            self.drag = None;
            self.snap_guides.clear();
            self.crop_changed(cx);
        }
        let mode = self.select.read(cx).mode;
        self.sync_screenshot_frame(window, cx);

        let root = div()
            .id("overlay-root")
            .track_focus(&self.focus)
            .key_context("TargetSelectOverlay")
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.menu_key(&event.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if this.screenshot_frame_loading() {
                    if key == "escape" {
                        this.dismiss(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if matches!(key, "enter" | "space") && !this.focus.is_focused(window) {
                    return;
                }
                if this.area_key(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                match key {
                    "enter" if this.drag.is_none() && this.target(cx).is_some() => {
                        this.start_recording(window, cx);
                    }
                    "escape" => this.dismiss(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .size_full()
            .relative()
            .font_family(crate::theme::ui_font())
            // `body { font-weight: 500 }` (`ui-solid/src/main.css:189-192`).
            .font_weight(FontWeight::MEDIUM)
            .text_color(gpui::white());

        if self.screenshot_frame_loading() {
            return root.into_any_element();
        }
        let root = if self.recording_area {
            root.child(self.render_area_variant(window, cx))
        } else {
            match mode {
                Some(TargetType::Display) => root.child(self.render_display_variant(cx)),
                Some(TargetType::Window) => root.child(self.render_window_variant(window, cx)),
                Some(TargetType::Area) => root.child(self.render_area_variant(window, cx)),
                Some(TargetType::CameraOnly) => root.child(self.render_camera_variant(cx)),
                Some(TargetType::AudioOnly) | None => root,
            }
        };
        // Painted after the variant so the dropdown sits above the start
        // cluster it drops from.
        root.children(self.render_mode_menu(cx))
            .children(self.render_countdown_menu(cx))
            .children(self.render_aspect_menu(cx))
            .children(self.render_window_menu(cx))
            .children(self.render_device_menu(cx))
            .into_any_element()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum BarBody {
    AreaEmpty,
    WindowPending,
    Area { valid: bool },
    Window { name: String, size: String },
    Display,
    CameraOnly,
}

impl BarBody {
    fn is_ready(&self) -> bool {
        match self {
            Self::AreaEmpty | Self::WindowPending | Self::Area { valid: false } => false,
            Self::Area { valid: true } | Self::Window { .. } | Self::Display | Self::CameraOnly => {
                true
            }
        }
    }

    fn target_type(&self) -> TargetType {
        match self {
            Self::AreaEmpty | Self::Area { .. } => TargetType::Area,
            Self::WindowPending | Self::Window { .. } => TargetType::Window,
            Self::Display => TargetType::Display,
            Self::CameraOnly => TargetType::CameraOnly,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BarScreenshot {
    tooltip: &'static str,
    enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BarControls {
    mode_menu: bool,
    devices: bool,
    screenshot: Option<BarScreenshot>,
    start: &'static str,
}

impl BarControls {
    fn new(
        purpose: PickerPurpose,
        target: TargetType,
        ready: bool,
        editor_recording: bool,
    ) -> Self {
        match purpose {
            PickerPurpose::Screenshot => Self {
                mode_menu: false,
                devices: false,
                screenshot: None,
                start: t!("Take screenshot"),
            },
            PickerPurpose::Record => Self {
                mode_menu: true,
                devices: true,
                screenshot: (!editor_recording).then(|| BarScreenshot {
                    tooltip: match target {
                        TargetType::Area => t!("Screenshot this area"),
                        TargetType::Display
                        | TargetType::Window
                        | TargetType::CameraOnly
                        | TargetType::AudioOnly => {
                            crate::main_window::ScreenshotButton::tooltip(target)
                        }
                    },
                    enabled: ready && target != TargetType::CameraOnly,
                }),
                start: t!("Start recording"),
            },
        }
    }
}

impl OverlayWindow {
    fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if let Some(menu) = &mut self.countdown_menu {
            match menu.on_key(key) {
                crate::ui::MenuKey::Commit(index) => self.choose_countdown(index, cx),
                crate::ui::MenuKey::Dismiss => self.countdown_menu = None,
                crate::ui::MenuKey::Moved => {}
                crate::ui::MenuKey::Ignored => return false,
            }
        } else if let Some(menu) = &mut self.window_menu {
            match menu.on_key(key) {
                crate::ui::MenuKey::Commit(index) => self.choose_window_size(index, cx),
                crate::ui::MenuKey::Dismiss => self.window_menu = None,
                crate::ui::MenuKey::Moved => {}
                crate::ui::MenuKey::Ignored => return false,
            }
        } else if let Some(menu) = &mut self.aspect_menu {
            match menu.on_key(key) {
                crate::ui::MenuKey::Commit(index) => self.choose_aspect(index, cx),
                crate::ui::MenuKey::Dismiss => self.aspect_menu = None,
                crate::ui::MenuKey::Moved => {}
                crate::ui::MenuKey::Ignored => return false,
            }
        } else if let Some(menu) = &mut self.device_menu {
            match menu.state.on_key(key) {
                crate::ui::MenuKey::Commit(index) => self.choose_device(index, cx),
                crate::ui::MenuKey::Dismiss => self.device_menu = None,
                crate::ui::MenuKey::Moved => {}
                crate::ui::MenuKey::Ignored => return false,
            }
        } else if let Some(menu) = &mut self.mode_menu {
            match menu.on_key(key) {
                crate::ui::MenuKey::Commit(index) => self.choose_mode(index, cx),
                crate::ui::MenuKey::Dismiss => self.mode_menu = None,
                crate::ui::MenuKey::Moved => {}
                crate::ui::MenuKey::Ignored => return false,
            }
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn render_device_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.device_menu.as_ref()?;
        Some(
            crate::ui::Menu::plain(
                &self.theme,
                "overlay-device-menu",
                menu.items.clone(),
                &menu.state,
            )
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                this.choose_device(*index, cx);
            }))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.device_menu = None;
                cx.notify();
            }))
            .into_any_element(),
        )
    }

    fn choose_device(&mut self, index: usize, cx: &mut Context<Self>) {
        let choice = self
            .device_menu
            .take()
            .and_then(|menu| menu.choices.get(index).cloned());
        if let Some(choice) = choice {
            self.apply_device_choice(choice, cx);
        }
        cx.notify();
    }

    fn apply_device_choice(&mut self, choice: OverlayDeviceChoice, cx: &mut Context<Self>) {
        self.device_menu = None;
        let main = cx.global::<app_windows::AppWindows>().main;
        let needs_access = match &choice {
            OverlayDeviceChoice::Camera(Some(_)) => Some(crate::permissions::OSPermission::Camera),
            OverlayDeviceChoice::Microphone(Some(_)) => {
                Some(crate::permissions::OSPermission::Microphone)
            }
            OverlayDeviceChoice::Access(permission) => Some(*permission),
            _ => None,
        };
        if let Some(permission) = needs_access {
            request_media_access(permission, cx);
        }
        cx.defer(move |cx| {
            if !recording_devices_available(cx) {
                return;
            }
            if let Err(error) = main.update(cx, |view, _, cx| match choice {
                OverlayDeviceChoice::Camera(camera) => view.set_camera_selection(camera, cx),
                OverlayDeviceChoice::CameraPicture => {
                    if view.device_changes_allowed(cx) {
                        crate::camera_picture::select_or_choose(cx);
                    }
                }
                OverlayDeviceChoice::Microphone(mic) => view.set_microphone_selection(mic, cx),
                OverlayDeviceChoice::Access(_) => {}
            }) {
                tracing::warn!(%error, "could not update the recording device");
            }
        });
        cx.notify();
    }

    fn open_device_menu(&mut self, camera: bool, position: Point<Pixels>, cx: &mut Context<Self>) {
        if !recording_devices_available(cx) {
            return;
        }
        let main = cx.global::<app_windows::AppWindows>().main;
        let Ok(view) = main.read(cx) else { return };
        if view.is_enumerating_devices() {
            return;
        }
        let permission = if camera {
            crate::permissions::OSPermission::Camera
        } else {
            crate::permissions::OSPermission::Microphone
        };
        let access = crate::media_access::MediaAccess::global(cx);
        let access_item = (!access.read(cx).allowed(permission)).then(|| {
            let label = match (
                camera,
                access.read(cx).status(permission)
                    == crate::permissions::OSPermissionStatus::Denied,
            ) {
                (true, true) => t!("Turn on camera access in Settings…"),
                (true, false) => t!("Allow camera access…"),
                (false, true) => t!("Turn on microphone access in Settings…"),
                (false, false) => t!("Allow microphone access…"),
            };
            (
                crate::ui::MenuItem::new(label, false),
                OverlayDeviceChoice::Access(permission),
            )
        });
        let (mut items, mut choices) = if camera {
            let picture = view.camera_picture_selected(cx);
            let mut items = vec![crate::ui::MenuItem::new(
                t!("No Camera"),
                view.camera_selection().is_none() && !picture,
            )];
            let mut choices = vec![OverlayDeviceChoice::Camera(None)];
            for camera in &view.device_snapshot().cameras {
                items.push(crate::ui::MenuItem::new(
                    camera.label.clone(),
                    view.camera_selection()
                        .is_some_and(|selected| selected.device_id == camera.device_id),
                ));
                choices.push(OverlayDeviceChoice::Camera(Some(camera.clone())));
            }
            items.push(crate::ui::MenuItem::new(
                if view.has_remembered_camera_picture(cx) {
                    t!("Picture")
                } else {
                    t!("Use a picture")
                },
                picture,
            ));
            choices.push(OverlayDeviceChoice::CameraPicture);
            (items, choices)
        } else {
            let mut items = vec![crate::ui::MenuItem::new(
                t!("No Microphone"),
                view.microphone_selection().is_none(),
            )];
            let mut choices = vec![OverlayDeviceChoice::Microphone(None)];
            for mic in &view.device_snapshot().microphones {
                items.push(crate::ui::MenuItem::new(
                    mic.name.clone(),
                    view.microphone_selection()
                        .is_some_and(|selected| selected.name == mic.name),
                ));
                choices.push(OverlayDeviceChoice::Microphone(Some(mic.clone())));
            }
            (items, choices)
        };
        if let Some((item, choice)) = access_item {
            items.insert(0, item);
            choices.insert(0, choice);
        }
        self.mode_menu = None;
        self.countdown_menu = None;
        self.device_menu = Some(OverlayDeviceMenu {
            state: crate::ui::MenuState::new(position, &items),
            items,
            choices,
        });
        cx.notify();
    }

    /// The caret's dropdown while it is open -- `Menu.popup` in the source,
    /// rendered with the app's own menu component here (the closest thing to
    /// a native context menu this side of AppKit; check state, outside-click
    /// dismissal and Escape behave the same).
    fn render_mode_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.mode_menu.as_ref()?;
        let items = mode_menu_items(self.select.read(cx).recording_mode);
        Some(
            crate::ui::Menu::plain(&self.theme, "overlay-mode-menu", items, state)
                .on_select(cx.listener(|this, index: &usize, _window, cx| {
                    this.choose_mode(*index, cx);
                }))
                .on_dismiss(cx.listener(|this, _, _window, cx| {
                    this.mode_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn render_countdown_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.countdown_menu.as_ref()?;
        let current = crate::store::GeneralSettings::load()
            .recording_countdown
            .unwrap_or(0);
        let items = COUNTDOWN_OPTIONS
            .iter()
            .map(|(value, label)| crate::ui::MenuItem::new(tr(label), *value == current))
            .collect();
        Some(
            crate::ui::Menu::plain(&self.theme, "overlay-countdown-menu", items, state)
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    this.choose_countdown(*index, cx);
                }))
                .on_dismiss(cx.listener(|this, _, _, cx| {
                    this.countdown_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn choose_countdown(&mut self, index: usize, cx: &mut Context<Self>) {
        self.countdown_menu = None;
        if let Some((value, _)) = COUNTDOWN_OPTIONS.get(index)
            && !crate::store::set_store_setting(
                crate::store::GENERAL_SETTINGS,
                "recordingCountdown",
                serde_json::Value::from(*value),
            )
        {
            tracing::warn!(value, "could not save the recording countdown");
        }
        cx.notify();
    }

    /// A `CheckMenuItem` action: `setOptions("mode", ..)` +
    /// `commands.setRecordingMode(..)` -- the app's single mode funnel
    /// (`app_windows::set_recording_mode` -> `MainWindow::set_mode`), which
    /// writes the shared store key, relabels every open overlay through
    /// `TargetSelect::set_recording_mode`, and refreshes the tray.
    fn choose_mode(&mut self, index: usize, cx: &mut Context<Self>) {
        self.mode_menu = None;
        if crate::session::RecordingSession::global(cx)
            .read(cx)
            .editor_recording_target()
            .is_some()
        {
            cx.notify();
            return;
        }
        if let Some((_, mode)) = MODE_MENU.get(index).copied() {
            app_windows::set_recording_mode(mode, cx);
        }
        cx.notify();
    }

    fn render_display_variant(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let over = self.is_active_display(cx);
        let mut label = self.display_name.clone();
        if let Some((width, height)) = self.physical_size {
            label.push_str(&format!(
                " · {width} × {height} · {} FPS",
                self.refresh_rate.round()
            ));
        }

        div()
            .size_full()
            .relative()
            .when(!over, |this| {
                this.children(scrim(None, self.display_size, self.theme.overlay.into()))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                overlay_badge(&self.theme)
                                    .h(px(32.))
                                    .text_size(px(16.))
                                    .child(SharedString::from(self.display_name.clone())),
                            ),
                    )
            })
            .when(over, |this| {
                this.child(
                    overlay_badge(&self.theme)
                        .absolute()
                        .left(px(12.))
                        .top(px(12.))
                        .child(label),
                )
                .child(
                    self.place_attached_bar(
                        BarTarget::Display,
                        self.render_bar(BarBody::Display, cx),
                    ),
                )
            })
    }

    fn render_window_variant(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let select = self.select.read(cx);
        let focus = select.focus_window && crate::foreign_window::can_arrange();
        let active = select
            .active_window()
            .filter(|window| window.display_id == self.display_id)
            .cloned();

        let pending = select.pinned_window.is_none() && self.is_active_display(cx);
        let pending = pending.then(|| {
            self.place_attached_bar(
                BarTarget::Pending,
                self.render_bar(BarBody::WindowPending, cx),
            )
        });
        let Some(active) = active else {
            self.window_drawn.set(None);
            return div().size_full().children(pending).into_any_element();
        };
        let target = active.bounds;
        let bounds = match self.window_reshape {
            Some((from, started)) => {
                let t = started.elapsed().as_secs_f32() / AREA_RESHAPE.as_secs_f32();
                if t >= 1. {
                    self.window_reshape = None;
                    target
                } else {
                    window.request_animation_frame();
                    area_between(from, target, t)
                }
            }
            None => target,
        };
        self.window_drawn.set(Some(bounds));

        let scale = self.pixels_per_point();
        let tag = format!(
            "{} · {} × {}",
            active.app_name,
            (target.width * scale).round(),
            (target.height * scale).round()
        );
        let (tag_x, tag_y) = tag_position(bounds);
        let bar = match pending {
            Some(pending) => pending,
            None => self.place_attached_bar(
                BarTarget::Rect(bounds.intersected(self.display_size).unwrap_or(bounds)),
                self.render_bar(
                    BarBody::Window {
                        name: active.app_name.clone(),
                        size: format!(
                            "{} × {}",
                            (target.width * scale).round(),
                            (target.height * scale).round()
                        ),
                    },
                    cx,
                ),
            ),
        };

        div()
            .size_full()
            .relative()
            .id("window-variant")
            .on_click(cx.listener(|this, _, _window, cx| {
                this.window_menu = None;
                let picked = this.select.update(cx, |select, cx| select.pin_hovered(cx));
                if picked && this.select.read(cx).focus_window {
                    this.set_focus(true, cx);
                }
                cx.defer(app_windows::release_camera_park);
            }))
            .children(scrim(
                Some(bounds),
                self.display_size,
                self.theme.overlay.into(),
            ))
            .child(selection_frame(bounds, &self.theme))
            .when(focus, |variant| {
                variant.child(focus_ring(bounds, &self.theme))
            })
            .child(
                overlay_badge(&self.theme)
                    .absolute()
                    .left(px(tag_x))
                    .top(px(tag_y))
                    .child(tag),
            )
            .child(bar)
            .into_any_element()
    }

    fn render_camera_variant(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let preview = if let Some(camera) = &self.inline_camera {
            let (width, height) = camera.read(cx).inline_size(self.display_size);
            div()
                .w(px(width))
                .h(px(height))
                .flex_none()
                .child(camera.clone())
                .into_any_element()
        } else {
            let (width, height) = crate::camera_window::inline_preview_size(
                &self.empty_camera_state,
                None,
                self.display_size,
            );
            div()
                .w(px(width))
                .h(px(height))
                .pt(px(crate::camera_window::CAMERA_TOOLBAR_HEIGHT))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .rounded(px(crate::camera_window::preview_radius(
                            &self.empty_camera_state,
                        )))
                        .border_1()
                        .border_color(self.theme.secondary_active)
                        .bg(gpui::black())
                        .text_size(px(14.))
                        .text_color(self.theme.muted_foreground)
                        .child(
                            svg()
                                .path("icons/webcam.svg")
                                .size(px(32.))
                                .text_color(self.theme.muted_foreground),
                        )
                        .child(t!("Please select a camera")),
                )
                .into_any_element()
        };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            // `bg-black/70` with a second `bg-black/60` layer behind it.
            .bg(gpui::hsla(0., 0., 0., 0.7))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .mb(px(16.))
                    .child(
                        div()
                            .mb(px(8.))
                            .text_size(px(30.))
                            // `text-3xl font-semibold`
                            // (`target-select-overlay.tsx:392`): renders 700,
                            // no 600 face loaded.
                            .font_weight(FontWeight::BOLD)
                            .child(t!("Camera Only")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(self.theme.muted_foreground)
                            .child(t!("Record using only your camera and microphone")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_center()
                    .w_full()
                    .px(px(24.))
                    .mb(px(16.))
                    .child(preview),
            )
            .child(self.render_bar(BarBody::CameraOnly, cx))
    }

    /// The crop overlay: `bg-black/45` outside the selection, a `border-white/50`
    /// region with eight handles, a size readout on top and the start cluster
    /// placed against the crop.
    fn render_area_variant(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let interacting = self.drag.is_some();
        let foreign = (!interacting && !self.recording_area)
            .then(|| self.foreign_span(cx))
            .flatten();
        // `shouldShowOverlay = isInteracting() || isActiveDisplay()`.
        let visible = self.recording_area
            || interacting
            || foreign.is_some()
            || self.spans(self.crop)
            || self.is_active_display(cx);
        let crop = self.crop;
        let shown = self.displayed_crop(window);
        let min = area_min_size(self.select.read(cx).purpose);
        let valid = crop.is_some_and(|crop| crop.is_valid_for(min));
        let interactive = !self.recording_area;
        let editable = interactive && !self.area_locked;
        if interactive && !self.area_windows_requested {
            self.load_area_windows(cx);
        }

        let mut root = div()
            .id("area-root")
            .size_full()
            .relative()
            .when(interactive, |this| {
                this.when(editable, |this| this.cursor(gpui::CursorStyle::Crosshair))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _window, cx| {
                            this.area_mouse_down(event.position, cx);
                        }),
                    )
                    .when(!interacting, |this| {
                        this.on_mouse_move(cx.listener(
                            |this, event: &MouseMoveEvent, _window, cx| {
                                this.area_mouse_move(
                                    event.position,
                                    snap_off(&event.modifiers),
                                    event.modifiers.shift,
                                    cx,
                                );
                            },
                        ))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseUpEvent, _window, cx| {
                                this.area_mouse_up(
                                    event.position,
                                    snap_off(&event.modifiers),
                                    event.modifiers.shift,
                                    cx,
                                );
                            }),
                        )
                    })
                    .when(interacting, |this| this.child(self.drag_tracker(cx)))
            });

        if !visible {
            return root.invisible();
        }

        if let Some((slice, _)) = foreign {
            return root
                .children(scrim(
                    Some(slice),
                    self.display_size,
                    self.theme.overlay.into(),
                ))
                .child(self.render_crop_region(slice, false));
        }

        if self.recording_area {
            if let Some(shown) = shown {
                root = root
                    .children(scrim(
                        Some(shown),
                        self.display_size,
                        recording_scrim(&self.theme),
                    ))
                    .child(recording_frame(shown, &self.theme));
            }
            return root;
        }

        root = root
            .children(self.render_screenshot_background())
            .children(scrim(shown, self.display_size, self.theme.overlay.into()));

        if let Some(shown) = shown {
            root = root.child(self.render_crop_region(shown, editable));
            if self.drag.is_some() {
                root = root.child(render_thirds(shown, &self.theme));
            }
        }
        if let Some(hover) = self.fit_hover.filter(|_| editable && !interacting) {
            root = root.child(
                div()
                    .absolute()
                    .left(px(hover.x))
                    .top(px(hover.y))
                    .w(px(hover.width))
                    .h(px(hover.height))
                    .border_1()
                    .border_dashed()
                    .border_color(self.theme.fixed_white),
            );
        }
        if let Some(shown) = shown {
            root = root.child(self.render_size_tag(shown, valid, min));
        }
        if let Some(shown) = shown.filter(|_| self.area_locked && !interacting) {
            root = root.child(self.render_locked_badge(shown, cx));
        }

        root = root
            .children(self.render_snap_guides())
            .children(self.render_magnifier(window));
        if crop.is_none() && !interacting {
            root = root.child(self.render_selection_hint(cx));
        }
        if interacting {
            return root;
        }
        root.child(match shown {
            Some(shown) => self.place_attached_bar(
                BarTarget::Rect(self.visible_part(shown)),
                self.render_bar(BarBody::Area { valid }, cx),
            ),
            None => {
                self.place_attached_bar(BarTarget::Pending, self.render_bar(BarBody::AreaEmpty, cx))
            }
        })
    }

    fn drag_tracker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let overlay = cx.entity().downgrade();
        gpui::canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let moving = overlay.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    moving
                        .update(cx, |this, cx| {
                            this.area_mouse_move(
                                event.position,
                                snap_off(&event.modifiers),
                                event.modifiers.shift,
                                cx,
                            );
                        })
                        .ok();
                });
                let releasing = overlay.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    releasing
                        .update(cx, |this, cx| {
                            this.area_mouse_up(
                                event.position,
                                snap_off(&event.modifiers),
                                event.modifiers.shift,
                                cx,
                            );
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn render_crop_region(&self, crop: AreaRect, interactive: bool) -> impl IntoElement {
        let white = self.theme.fixed_white;
        let shade = edge_shade(&self.theme);
        let mut region = div()
            .absolute()
            .left(px(crop.x))
            .top(px(crop.y))
            .w(px(crop.width))
            .h(px(crop.height))
            .border_2()
            .border_color(white)
            .when(matches!(self.drag, Some(AreaDrag::Move { .. })), |this| {
                this.bg(Theme::with_alpha(white, 0.06))
            })
            .when(interactive && !self.area_restored, |this| {
                this.cursor(gpui::CursorStyle::OpenHand)
            })
            .child(
                div()
                    .absolute()
                    .left(px(-3.))
                    .top(px(-3.))
                    .w(px(crop.width + 2.))
                    .h(px(crop.height + 2.))
                    .border_1()
                    .border_color(shade),
            );

        for handle in AreaHandle::ALL.into_iter().filter(|_| interactive) {
            let mut zone = div().id(handle.id()).absolute().cursor(handle.cursor());
            let reach = px(AREA_HANDLE_GRAB * 2.);
            let grip = |width: f32, height: f32| {
                div()
                    .flex_shrink_0()
                    .w(px(width + 2.))
                    .h(px(height + 2.))
                    .p(px(1.))
                    .rounded(px(3.))
                    .bg(shade)
                    .child(div().size_full().rounded(px(2.)).bg(white))
            };

            zone = if handle.is_corner() {
                let zone = zone.size(reach).child(
                    grip(10., 10.)
                        .absolute()
                        .when(handle.west(), |this| this.left(px(5.)))
                        .when(handle.east(), |this| this.right(px(5.)))
                        .when(handle.north(), |this| this.top(px(5.)))
                        .when(handle.south(), |this| this.bottom(px(5.))),
                );
                let zone = if handle.west() {
                    zone.left(px(-AREA_HANDLE_GRAB))
                } else {
                    zone.right(px(-AREA_HANDLE_GRAB))
                };
                if handle.north() {
                    zone.top(px(-AREA_HANDLE_GRAB))
                } else {
                    zone.bottom(px(-AREA_HANDLE_GRAB))
                }
            } else if handle.north() || handle.south() {
                let zone = zone
                    .left(px(AREA_HANDLE_GRAB))
                    .right(px(AREA_HANDLE_GRAB))
                    .h(reach)
                    .flex()
                    .justify_center()
                    .child(grip(20., 4.).mt(px(if handle.north() { 8. } else { 10. })));
                if handle.north() {
                    zone.top(px(-AREA_HANDLE_GRAB))
                } else {
                    zone.bottom(px(-AREA_HANDLE_GRAB))
                }
            } else {
                let zone = zone
                    .top(px(AREA_HANDLE_GRAB))
                    .bottom(px(AREA_HANDLE_GRAB))
                    .w(reach)
                    .flex()
                    .items_center()
                    .child(grip(4., 20.).ml(px(if handle.west() { 8. } else { 10. })));
                if handle.west() {
                    zone.left(px(-AREA_HANDLE_GRAB))
                } else {
                    zone.right(px(-AREA_HANDLE_GRAB))
                }
            };

            region = region.child(zone);
        }

        region
    }

    fn render_snap_guides(&self) -> Vec<gpui::AnyElement> {
        let white: Hsla = self.theme.fixed_white.into();
        let shade = edge_shade(&self.theme);
        let (width, height) = self.display_size;
        self.snap_guides
            .iter()
            .map(|guide| {
                let line = |thickness: f32, color: Hsla| match guide.axis {
                    GuideAxis::V => div()
                        .absolute()
                        .left(px(guide.pos as f32 * width - (thickness - 1.) / 2.))
                        .top(px(guide.start as f32 * height))
                        .w(px(thickness))
                        .h(px((guide.end - guide.start) as f32 * height))
                        .bg(color),
                    GuideAxis::H => div()
                        .absolute()
                        .top(px(guide.pos as f32 * height - (thickness - 1.) / 2.))
                        .left(px(guide.start as f32 * width))
                        .h(px(thickness))
                        .w(px((guide.end - guide.start) as f32 * width))
                        .bg(color),
                };
                div()
                    .absolute()
                    .inset_0()
                    .child(line(3., shade))
                    .child(line(1., white))
                    .into_any_element()
            })
            .collect()
    }

    fn render_selection_hint(&self, cx: &App) -> impl IntoElement {
        let theme = self.theme;
        let screenshot = self.select.read(cx).purpose == PickerPurpose::Screenshot;
        let key = |label: &'static str| crate::ui::KbdChip::row(&theme, label);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(16.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .text_color(theme.foreground)
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("Drag to select an area")),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme.muted_foreground)
                            .child(t!("Or click a window to fit it")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(13.))
                            .text_color(theme.muted_foreground)
                            .child(key("ctrl"))
                            .child(key("A"))
                            .child(t!("Whole display"))
                            .child(key("escape"))
                            .child(if screenshot {
                                t!("Cancel")
                            } else {
                                t!("Close")
                            }),
                    ),
            )
    }

    fn place_attached_bar(&self, target: BarTarget, bar: gpui::Div) -> gpui::Div {
        let work = self.controls_work_area.clamped(self.display_size);
        let placed = place_bar(target, work);
        let lane_left = work.x + BAR_EDGE;
        let lane_width = (work.width - 2. * BAR_EDGE).max(0.);
        let lane = div()
            .absolute()
            .left(px(lane_left))
            .top(px(placed.top))
            .w(px(lane_width))
            .h(px(BAR_HEIGHT))
            .flex();
        match placed.spot {
            BarSpot::BottomCentre | BarSpot::TopCentre => lane.justify_center().child(bar),
            BarSpot::Below | BarSpot::Above | BarSpot::Inside => lane.child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(px((placed.anchor_x - lane_left).clamp(0., lane_width)))
                    .child(bar),
            ),
        }
    }

    fn bar_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: SharedString,
        key: Option<&'static str>,
        on: bool,
        disabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let color = if disabled {
            theme.faint_foreground
        } else if on {
            theme.selection_foreground
        } else {
            theme.muted_foreground
        };
        div()
            .id(id)
            .group(id)
            .relative()
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .when(on && !disabled, |button| button.bg(theme.selection))
            .when(!disabled, |button| {
                button
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.accent))
                    .focus_visible(move |style| style.border_2().border_color(theme.ring))
            })
            .tooltip(move |_, cx| {
                crate::ui::Tooltip::new(&theme, label.clone())
                    .keys(key)
                    .view(cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                svg()
                    .path(icon)
                    .size(px(16.))
                    .text_color(color)
                    .when(!disabled, |icon| {
                        icon.group_hover(id, move |style| style.text_color(theme.foreground))
                    }),
            )
    }

    fn bar_menu_button(
        &self,
        id: &'static str,
        icon: Option<&'static str>,
        label: Option<SharedString>,
        tooltip: SharedString,
        disabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let color = if disabled {
            theme.faint_foreground
        } else {
            theme.muted_foreground
        };
        let glyph = move |path: &'static str| {
            svg()
                .path(path)
                .size(px(14.))
                .text_color(color)
                .when(!disabled, |icon| {
                    icon.group_hover(id, move |style| style.text_color(theme.foreground))
                })
        };
        div()
            .id(id)
            .group(id)
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(8.))
            .pr(px(6.))
            .rounded_full()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .when(!disabled, |button| {
                button
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.accent).text_color(theme.foreground))
                    .focus_visible(move |style| style.border_2().border_color(theme.ring))
            })
            .tooltip(move |_, cx| crate::ui::Tooltip::new(&theme, tooltip.clone()).view(cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(icon.map(glyph))
            .children(label)
            .child(glyph("icons/chevron-down.svg"))
    }

    fn bar_separator(&self) -> gpui::Div {
        div()
            .w(px(1.))
            .h(px(20.))
            .mx(px(3.))
            .flex_none()
            .bg(self.theme.border)
    }

    fn bar_info(&self, name: SharedString, detail: Option<String>) -> gpui::Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .text_color(self.theme.foreground)
            .font_weight(FontWeight::MEDIUM)
            .child(name)
            .children(detail.map(|detail| {
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(self.theme.muted_foreground)
                    .child(detail)
            }))
    }

    fn render_target_segment(&self, cx: &mut Context<Self>) -> gpui::Div {
        let current = self.select.read(cx).mode;
        let targets = [
            (
                "bar-target-display",
                "icons/monitor.svg",
                t!("Display"),
                TargetType::Display,
            ),
            (
                "bar-target-window",
                "icons/app-window.svg",
                t!("Window"),
                TargetType::Window,
            ),
            (
                "bar-target-area",
                "icons/scan.svg",
                t!("Area"),
                TargetType::Area,
            ),
        ];
        div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .children(targets.into_iter().map(|(id, icon, label, kind)| {
                let on = current == Some(kind);
                self.bar_button(id, icon, label.into(), None, on, false)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if this.select.read(cx).mode != Some(kind) {
                            cx.defer(move |cx| app_windows::switch_overlay_target(kind, cx));
                        }
                    }))
            }))
    }

    fn render_bar_devices(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let main = cx.global::<app_windows::AppWindows>().main;
        let Ok(view) = main.read(cx) else {
            return Vec::new();
        };
        let camera = if view.camera_picture_selected(cx) {
            Some(t!("Picture").to_string())
        } else {
            view.camera_selection()
                .map(|camera| crate::main_window::camera_label(&camera.label))
        };
        let microphone = view.microphone_selection().map(|mic| mic.name.clone());
        let disabled = view.is_enumerating_devices() || !recording_devices_available(cx);
        let theme = self.theme;
        let camera_on = camera.is_some();
        let microphone_on = microphone.is_some();
        let fill = self.select.read(cx).microphone_fill;
        vec![
            self.bar_button(
                "bar-camera",
                "icons/webcam.svg",
                camera.map_or_else(|| t!("No Camera").into(), SharedString::from),
                None,
                camera_on,
                disabled,
            )
            .when(!disabled, |button| {
                button.on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_device_menu(true, event.position(), cx);
                }))
            })
            .into_any_element(),
            self.bar_button(
                "bar-microphone",
                "icons/mic.svg",
                microphone.map_or_else(|| t!("No Microphone").into(), SharedString::from),
                None,
                false,
                disabled,
            )
            .when(microphone_on && !disabled, |button| {
                button.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .right(px(6.))
                        .bottom(px(2.))
                        .h(px(2.))
                        .rounded(px(1.))
                        .overflow_hidden()
                        .bg(theme.border)
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(fill.clamp(0., 1.)))
                                .bg(theme.success),
                        ),
                )
            })
            .when(!disabled, |button| {
                button.on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_device_menu(false, event.position(), cx);
                }))
            })
            .into_any_element(),
            self.bar_button(
                "bar-options",
                "icons/sliders-horizontal.svg",
                t!("Recording options").into(),
                None,
                self.countdown_menu.is_some(),
                false,
            )
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_countdown_menu(event.position(), cx);
            }))
            .into_any_element(),
        ]
    }

    fn open_countdown_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let current = crate::store::GeneralSettings::load()
            .recording_countdown
            .unwrap_or(0);
        let items = COUNTDOWN_OPTIONS
            .iter()
            .map(|(value, label)| crate::ui::MenuItem::new(tr(label), *value == current))
            .collect::<Vec<_>>();
        self.mode_menu = None;
        self.device_menu = None;
        self.aspect_menu = None;
        self.window_menu = None;
        self.countdown_menu = Some(crate::ui::MenuState::new(position, &items));
        cx.notify();
    }

    fn open_mode_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if crate::session::RecordingSession::global(cx)
            .read(cx)
            .editor_recording_target()
            .is_some()
        {
            return;
        }
        let current = self.select.read(cx).recording_mode;
        self.device_menu = None;
        self.countdown_menu = None;
        self.aspect_menu = None;
        self.window_menu = None;
        self.mode_menu = Some(crate::ui::MenuState::new(
            position,
            &mode_menu_items(current),
        ));
        cx.notify();
    }

    fn render_bar_start(
        &self,
        label: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let label: SharedString = label.into();
        let tooltip = label.clone();
        div()
            .id("bar-start")
            .h(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(6.))
            .pr(px(12.))
            .rounded_full()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .bg(if disabled { theme.muted } else { theme.primary })
            .text_color(if disabled {
                theme.faint_foreground
            } else {
                theme.primary_foreground
            })
            .tooltip(move |_, cx| {
                crate::ui::Tooltip::new(&theme, tooltip.clone())
                    .keys(["enter"])
                    .view(cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(crate::ui::record_mark(&theme).when(disabled, |mark| mark.opacity(0.45)))
            .child(label)
            .when(!disabled, |button| {
                button
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.primary_hover))
                    .focus_visible(move |style| style.border_2().border_color(theme.ring))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_recording(window, cx);
                    }))
            })
    }

    fn render_bar(&self, body: BarBody, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let mode = self.select.read(cx).recording_mode;
        let purpose = self.select.read(cx).purpose;
        let editor_recording = crate::session::RecordingSession::global(cx)
            .read(cx)
            .editor_recording_target()
            .is_some();
        let ready = self.target(cx).is_some() && body.is_ready();
        let controls = BarControls::new(purpose, body.target_type(), ready, editor_recording);
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .h(px(BAR_HEIGHT))
            .px(px(4.))
            .rounded(px(20.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.foreground)
            .text_size(px(13.))
            .whitespace_nowrap()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.bar_button(
                    "bar-close",
                    "icons/x.svg",
                    t!("Close").into(),
                    Some("escape"),
                    false,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dismiss(cx);
                })),
            );
        if body != BarBody::CameraOnly {
            bar = bar.child(self.render_target_segment(cx));
        }
        bar = bar.child(self.bar_separator());
        let ratio = |this: &Self, cx: &mut Context<Self>| {
            let label: SharedString = match this.area_ratio {
                Some((width, height)) => format!("{width}:{height}").into(),
                None => t!("Free").into(),
            };
            let locked = this.area_locked;
            this.bar_menu_button(
                "bar-ratio",
                None,
                Some(label),
                t!("Ratio and size").into(),
                locked,
            )
            .when(!locked, |button| {
                button.on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_aspect_menu(event.position(), cx);
                }))
            })
        };
        let mode_button = |this: &Self, cx: &mut Context<Self>| {
            this.bar_menu_button(
                "bar-mode",
                Some(mode.icon()),
                None,
                t!("Mode").into(),
                editor_recording,
            )
            .when(!editor_recording, |button| {
                button.on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_mode_menu(event.position(), cx);
                }))
            })
        };
        match &body {
            BarBody::AreaEmpty => {
                let bar = bar.child(ratio(self, cx));
                return if controls.mode_menu {
                    bar.child(mode_button(self, cx))
                } else {
                    bar
                };
            }
            BarBody::WindowPending => {
                return bar.child(self.bar_info(t!("Click a window").into(), None));
            }
            BarBody::Area { valid } => {
                let locked = self.area_locked;
                bar = bar
                    .child(ratio(self, cx))
                    .child(
                        self.bar_button(
                            "bar-clear",
                            "icons/rotate-ccw.svg",
                            t!("Clear area").into(),
                            Some("R"),
                            false,
                            locked,
                        )
                        .when(!locked, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.reset_area(cx);
                            }))
                        }),
                    )
                    .child(
                        self.bar_button(
                            "bar-fill",
                            "icons/maximize.svg",
                            t!("Fill display").into(),
                            Some("F"),
                            false,
                            locked,
                        )
                        .when(!locked, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.fill_area(cx);
                            }))
                        }),
                    )
                    .child(
                        self.bar_button(
                            "bar-lock",
                            if locked {
                                "icons/lock.svg"
                            } else {
                                "icons/lock-open.svg"
                            },
                            if locked {
                                t!("Unlock area").into()
                            } else {
                                t!("Lock area").into()
                            },
                            Some("L"),
                            locked,
                            !locked && !valid,
                        )
                        .when(locked || *valid, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_area_lock(cx);
                            }))
                        }),
                    );
            }
            BarBody::Window { name, size } => {
                let focus = self.select.read(cx).focus_window;
                let arrangeable = crate::foreign_window::can_arrange();
                let app = self
                    .select
                    .read(cx)
                    .active_window()
                    .map(|window| window.app_name.clone())
                    .filter(|name| !name.is_empty());
                bar = bar
                    .child(self.bar_info(name.clone().into(), Some(size.clone())))
                    .when(!arrangeable && cfg!(target_os = "macos"), |bar| {
                        bar.child(
                            self.bar_menu_button(
                                "bar-window-size-permission",
                                None,
                                Some(tc!("window menu", "Size").into()),
                                t!("Click to see how to let FrameEver resize windows.").into(),
                                false,
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let app = app.clone();
                                cx.defer(move |cx| {
                                    crate::permission_help::show_from_picker(
                                        crate::permission_help::Need::WindowControl { app },
                                        cx,
                                    )
                                });
                            }),
                        )
                    })
                    .when(arrangeable, |bar| {
                        bar.child(
                            self.bar_menu_button(
                                "bar-window-size",
                                None,
                                Some(if focus {
                                    t!("Focus on").into()
                                } else {
                                    tc!("window menu", "Size").into()
                                }),
                                t!("Window size and focus").into(),
                                false,
                            )
                            .on_click(cx.listener(
                                |this, event: &gpui::ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_window_menu(event.position(), cx);
                                },
                            )),
                        )
                    });
            }
            BarBody::Display => {
                let detail = self
                    .physical_size
                    .map(|(width, height)| format!("{width} × {height}"));
                bar = bar.child(self.bar_info(self.display_name.clone().into(), detail));
            }
            BarBody::CameraOnly => {}
        }
        if body != BarBody::CameraOnly {
            bar = bar.child(self.bar_separator());
        }
        if controls.mode_menu {
            bar = bar.child(mode_button(self, cx));
        }
        if controls.devices {
            bar = bar.children(self.render_bar_devices(cx));
        }
        if controls.mode_menu || controls.devices {
            bar = bar.child(self.bar_separator());
        }
        if let Some(screenshot) = controls.screenshot {
            bar = bar.child(
                self.bar_button(
                    "bar-screenshot",
                    "icons/image.svg",
                    screenshot.tooltip.into(),
                    None,
                    false,
                    !screenshot.enabled,
                )
                .when(screenshot.enabled, |button| {
                    button.on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.take_target_screenshot(cx);
                    }))
                }),
            );
        }
        bar.child(self.render_bar_start(controls.start, !ready, cx))
    }
}

/// Area interaction: which part of the selection a point grabs.
enum AreaZone {
    Handle(AreaHandle),
    Inside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Resize(AreaHandle),
    Move,
    Draw { inside: bool },
}

fn press_kind(zone: Option<AreaZone>, area_restored: bool) -> Press {
    match zone {
        Some(AreaZone::Handle(handle)) => Press::Resize(handle),
        Some(AreaZone::Inside) if area_restored => Press::Draw { inside: true },
        Some(AreaZone::Inside) => Press::Move,
        None => Press::Draw { inside: false },
    }
}

impl OverlayWindow {
    fn area_zone_at(&self, point: (f32, f32)) -> Option<AreaZone> {
        let crop = self.crop?;
        let (x, y) = point;
        let near_left = (x - crop.x).abs() <= AREA_HANDLE_GRAB;
        let near_right = (x - crop.right()).abs() <= AREA_HANDLE_GRAB;
        let near_top = (y - crop.y).abs() <= AREA_HANDLE_GRAB;
        let near_bottom = (y - crop.bottom()).abs() <= AREA_HANDLE_GRAB;
        let within_x = x >= crop.x - AREA_HANDLE_GRAB && x <= crop.right() + AREA_HANDLE_GRAB;
        let within_y = y >= crop.y - AREA_HANDLE_GRAB && y <= crop.bottom() + AREA_HANDLE_GRAB;

        let handle = match (near_left, near_right, near_top, near_bottom) {
            (true, _, true, _) => Some(AreaHandle::NorthWest),
            (_, true, true, _) => Some(AreaHandle::NorthEast),
            (true, _, _, true) => Some(AreaHandle::SouthWest),
            (_, true, _, true) => Some(AreaHandle::SouthEast),
            (true, _, _, _) if within_y => Some(AreaHandle::West),
            (_, true, _, _) if within_y => Some(AreaHandle::East),
            (_, _, true, _) if within_x => Some(AreaHandle::North),
            (_, _, _, true) if within_x => Some(AreaHandle::South),
            _ => None,
        };

        if let Some(handle) = handle {
            return Some(AreaZone::Handle(handle));
        }
        (x > crop.x && x < crop.right() && y > crop.y && y < crop.bottom())
            .then_some(AreaZone::Inside)
    }

    fn area_mouse_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.recording_area {
            return;
        }
        self.area_snap_to_ratio = stored_area_snap_to_ratio();
        self.claim_foreign_span(cx);
        if self.area_locked {
            self.aspect_menu = None;
            cx.notify();
            return;
        }
        let point = (f32::from(position.x), f32::from(position.y));
        self.magnifier_cursor = Some(point);
        self.snap_guides.clear();
        self.fit_hover = None;
        if let (Some(crop), Some((from, started))) = (self.crop, self.reshape.take()) {
            self.crop = Some(area_between(
                from,
                crop,
                started.elapsed().as_secs_f32() / AREA_RESHAPE.as_secs_f32(),
            ));
        }
        self.aspect_menu = None;

        self.drag = match press_kind(self.area_zone_at(point), self.area_restored) {
            Press::Resize(handle) => Some(AreaDrag::Resize {
                handle,
                start: self.crop.unwrap_or(AreaRect {
                    x: point.0,
                    y: point.1,
                    width: 0.,
                    height: 0.,
                }),
            }),
            Press::Move => Some(AreaDrag::Move {
                grab: point,
                start: self.crop.unwrap(),
            }),
            Press::Draw { inside } => {
                let previous = self.crop.replace(AreaRect {
                    x: point.0,
                    y: point.1,
                    width: 0.,
                    height: 0.,
                });
                Some(AreaDrag::Draw {
                    anchor: point,
                    previous,
                    inside,
                })
            }
        };
        self.crop_changed(cx);
        cx.notify();
    }

    fn area_mouse_move(
        &mut self,
        position: Point<Pixels>,
        free: bool,
        keep: bool,
        cx: &mut Context<Self>,
    ) {
        if self.recording_area {
            return;
        }
        self.magnifier_cursor = Some((f32::from(position.x), f32::from(position.y)));
        let Some(drag) = &self.drag else {
            let hover = fit_candidate(
                &self.area_windows,
                (f32::from(position.x), f32::from(position.y)),
                self.crop,
            )
            .filter(|_| !self.area_locked);
            if hover != self.fit_hover {
                self.fit_hover = hover;
                cx.notify();
            }
            return;
        };
        let pointer = (f32::from(position.x), f32::from(position.y));
        let started = match drag {
            AreaDrag::Move { start, .. } | AreaDrag::Resize { start, .. } => Some(*start),
            AreaDrag::Draw { .. } => None,
        };
        let outside = pointer.0 < 0.
            || pointer.1 < 0.
            || pointer.0 > self.display_size.0
            || pointer.1 > self.display_size.1;
        let spanning = cfg!(windows) && (outside || self.spans(started));
        let space = if spanning {
            self.space
        } else {
            AreaRect::of_size(self.display_size)
        };
        let free = free || spanning;
        let size = (space.width, space.height);
        let (ox, oy) = (space.x, space.y);
        let x = (pointer.0 - ox).clamp(0., size.0);
        let y = (pointer.1 - oy).clamp(0., size.1);
        let translated = match *drag {
            AreaDrag::Draw {
                anchor,
                previous,
                inside,
            } => AreaDrag::Draw {
                anchor: (anchor.0 - ox, anchor.1 - oy),
                previous,
                inside,
            },
            AreaDrag::Move { grab, start } => AreaDrag::Move {
                grab: (grab.0 - ox, grab.1 - oy),
                start: start.offset(-ox, -oy),
            },
            AreaDrag::Resize { handle, start } => AreaDrag::Resize {
                handle,
                start: start.offset(-ox, -oy),
            },
        };
        let drag = &translated;

        let start = match drag {
            AreaDrag::Resize { start, .. } => Some(*start),
            _ => None,
        };
        let ratio = drag_ratio(self.area_ratio.map(ratio_value), keep, start);
        let snap_to_ratio = self.area_snap_to_ratio && !free && !keep;
        let (next, guides) = match (drag, ratio) {
            (AreaDrag::Draw { anchor, .. }, Some(ratio)) => (
                area_from_anchor_with_ratio(*anchor, (x, y), ratio, self.display_size),
                Vec::new(),
            ),
            (AreaDrag::Resize { handle, start }, Some(ratio)) => (
                area_resize_with_ratio(*handle, *start, (x, y), ratio, self.display_size),
                Vec::new(),
            ),
            (AreaDrag::Draw { anchor, .. }, None) => {
                let ((x, y), guides) = if free {
                    ((x, y), Vec::new())
                } else {
                    snap_area_point((x, y), self.display_size, &self.area_snap)
                };
                let drawn = AreaRect {
                    x: anchor.0.min(x),
                    y: anchor.1.min(y),
                    width: (x - anchor.0).abs(),
                    height: (y - anchor.1).abs(),
                };
                self.snap_free_area_to_ratio(drawn, *anchor, guides, snap_to_ratio)
            }
            (AreaDrag::Move { grab, start }, _) => {
                let moved = AreaRect {
                    x: start.x + (x - grab.0),
                    y: start.y + (y - grab.1),
                    ..*start
                };
                if free {
                    (moved.clamped(self.display_size), Vec::new())
                } else {
                    snap_area_rect(moved, self.display_size, &self.area_snap)
                }
            }
            (AreaDrag::Resize { handle, start }, None) => {
                let ((x, y), guides) = if free {
                    ((x, y), Vec::new())
                } else {
                    snap_resize_point(
                        (x, y),
                        self.display_size,
                        &self.area_snap,
                        handle.east() || handle.west(),
                        handle.north() || handle.south(),
                    )
                };
                let mut left = start.x;
                let mut top = start.y;
                let mut right = start.right();
                let mut bottom = start.bottom();
                if handle.west() {
                    left = x;
                }
                if handle.east() {
                    right = x;
                }
                if handle.north() {
                    top = y;
                }
                if handle.south() {
                    bottom = y;
                }
                let resized = AreaRect {
                    x: left.min(right),
                    y: top.min(bottom),
                    width: (right - left).abs(),
                    height: (bottom - top).abs(),
                };
                let corner = handle.east() != handle.west() && handle.north() != handle.south();
                if corner {
                    let anchor = (
                        if handle.west() {
                            start.right()
                        } else {
                            start.x
                        },
                        if handle.north() {
                            start.bottom()
                        } else {
                            start.y
                        },
                    );
                    self.snap_free_area_to_ratio(resized, anchor, guides, snap_to_ratio)
                } else {
                    (resized, guides)
                }
            }
        };

        self.crop = Some(next.offset(ox, oy));
        self.snap_guides = guides;
        self.crop_changed(cx);
        cx.notify();
    }

    fn snap_free_area_to_ratio(
        &self,
        area: AreaRect,
        anchor: (f32, f32),
        guides: Vec<SnapGuide>,
        enabled: bool,
    ) -> (AreaRect, Vec<SnapGuide>) {
        if !enabled {
            return (area, guides);
        }
        let held_x = guides
            .iter()
            .any(|guide| matches!(guide.axis, GuideAxis::V));
        let held_y = guides
            .iter()
            .any(|guide| matches!(guide.axis, GuideAxis::H));
        let area =
            snap_area_to_ratio(area, anchor, self.display_size, held_x, held_y).unwrap_or(area);
        (area, guides)
    }

    fn area_mouse_up(
        &mut self,
        position: Point<Pixels>,
        free: bool,
        keep: bool,
        cx: &mut Context<Self>,
    ) {
        if self.recording_area {
            return;
        }
        self.area_mouse_move(position, free, keep, cx);
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.snap_guides.clear();
        let clicked = match drag {
            AreaDrag::Draw { anchor, .. } => {
                (f32::from(position.x) - anchor.0).abs() < 3.
                    && (f32::from(position.y) - anchor.1).abs() < 3.
            }
            _ => false,
        };
        if let AreaDrag::Draw {
            previous,
            inside: true,
            ..
        } = drag
            && clicked
        {
            self.crop = previous;
            self.crop_changed(cx);
            cx.notify();
            return;
        }
        self.area_restored = false;
        if let Some(crop) = self.crop {
            if clicked || crop.width < 2. || crop.height < 2. {
                self.crop = None;
                if clicked {
                    self.fit_area_to_window_at((f32::from(position.x), f32::from(position.y)), cx);
                }
            } else {
                self.crop = Some(crop.clamped_within(self.space_for(Some(crop))));
                self.persist_area();
            }
        }
        self.crop_changed(cx);
        if matches!(drag, AreaDrag::Draw { .. })
            && !clicked
            && self.select.read(cx).purpose == PickerPurpose::Screenshot
            && let Some(target) = self.target(cx)
        {
            self.take_selected_screenshot(target, cx);
        }
        cx.notify();
    }

    pub fn cancel_area_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.crop = match drag {
            AreaDrag::Draw { previous, .. } => previous,
            AreaDrag::Move { start, .. } | AreaDrag::Resize { start, .. } => Some(start),
        };
        self.snap_guides.clear();
        self.crop_changed(cx);
        cx.notify();
        true
    }

    fn unlock_area(&mut self) {
        self.area_locked = false;
        if stored_locked_area().is_some_and(|locked| self.area_screen.owns(&locked)) {
            store_locked_area(None);
        }
    }

    fn toggle_area_lock(&mut self, cx: &mut Context<Self>) {
        if self.area_locked {
            self.unlock_area();
        } else {
            let min = area_min_size(self.select.read(cx).purpose);
            let Some(crop) = self.crop.filter(|crop| crop.is_valid_for(min)) else {
                return;
            };
            self.area_locked = true;
            self.drag = None;
            self.snap_guides.clear();
            store_locked_area(Some((&self.area_screen, crop)));
            let display = self.display_id.clone();
            cx.defer(move |cx| app_windows::release_other_area_locks(&display, cx));
        }
        cx.notify();
    }

    pub fn release_area_lock(&mut self, cx: &mut Context<Self>) {
        if self.area_locked {
            self.area_locked = false;
            cx.notify();
        }
    }

    fn persist_area(&self) {
        let Some(crop) = self.crop else {
            return;
        };
        store_last_area(&self.area_screen, crop);
        if self.area_locked
            && stored_locked_area().is_some_and(|locked| self.area_screen.owns(&locked))
        {
            store_locked_area(Some((&self.area_screen, crop)));
        }
    }

    fn load_area_windows(&mut self, cx: &mut Context<Self>) {
        self.area_windows_requested = true;
        let display = self.display_id.clone();
        cx.spawn(async move |this, cx| {
            let windows = cx
                .background_executor()
                .spawn(async move {
                    crate::devices::list_window_targets()
                        .into_iter()
                        .filter_map(|(_, window)| HoveredWindow::from_window(&window))
                        .filter(|window| window.display_id == display)
                        .map(|window| window.bounds)
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, _| {
                this.area_snap =
                    area_snap_rects(this.controls_work_area, &windows, this.display_size);
                this.area_windows = windows
                    .iter()
                    .filter_map(|window| window.intersected(this.display_size))
                    .collect();
            })
            .ok();
        })
        .detach();
    }

    fn fit_area_to_window_at(&mut self, point: (f32, f32), cx: &mut Context<Self>) {
        let Some(window) = crate::devices::topmost_foreign_window_at_cursor()
            .as_ref()
            .and_then(HoveredWindow::from_window)
            .filter(|window| window.display_id == self.display_id)
        else {
            return;
        };
        let Some(mut bounds) = window.bounds.intersected(self.display_size) else {
            return;
        };
        if let Some(ratio) = self.area_ratio {
            bounds = area_with_ratio(bounds, ratio_value(ratio), self.display_size);
        }
        if !bounds.is_valid_for(area_min_size(self.select.read(cx).purpose)) {
            return;
        }
        self.crop = Some(AreaRect {
            x: point.0,
            y: point.1,
            width: 0.,
            height: 0.,
        });
        self.reshape_area(bounds, cx);
    }

    fn area_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.recording_area || self.select.read(cx).mode != Some(TargetType::Area) {
            return false;
        }
        let key = keystroke.key.as_str();
        if key == "escape" && self.cancel_area_drag(cx) {
            return true;
        }
        if key == "enter" && self.drag.is_none() && self.target(cx).is_some() {
            self.start_recording(window, cx);
            return true;
        }
        let modifiers = &keystroke.modifiers;
        let command = modifiers.control || modifiers.platform;
        if self.drag.is_none() {
            match (key, command, modifiers.shift || modifiers.alt) {
                ("a", true, false) | ("f", false, false) => {
                    self.fill_area(cx);
                    return true;
                }
                ("r", false, false) => {
                    self.reset_area(cx);
                    return true;
                }
                ("l", false, false) => {
                    if self.crop.is_some() {
                        self.toggle_area_lock(cx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        let step = if modifiers.shift { 10. } else { 1. };
        let (dx, dy) = match key {
            "left" => (-step, 0.),
            "right" => (step, 0.),
            "up" => (0., -step),
            "down" => (0., step),
            _ => return false,
        };
        let Some(crop) = self
            .crop
            .filter(|_| !self.area_locked && self.drag.is_none())
        else {
            return false;
        };
        self.reshape = None;
        let min = area_min_size(self.select.read(cx).purpose);
        self.crop = Some(if command {
            self.in_space(crop, |crop, size| {
                area_resized_by(crop, (dx, dy), min, size)
            })
        } else {
            crop.offset(dx, dy)
                .clamped_within(self.space_for(Some(crop)))
        });
        self.crop_changed(cx);
        cx.notify();
        true
    }

    fn open_aspect_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.area_snap_to_ratio = stored_area_snap_to_ratio();
        let items = self.aspect_menu_items();
        self.mode_menu = None;
        self.countdown_menu = None;
        self.device_menu = None;
        self.aspect_menu = Some(crate::ui::MenuState::new(position, &items));
        cx.notify();
    }

    fn aspect_menu_items(&self) -> Vec<crate::ui::MenuItem> {
        let ratios = AREA_RATIOS.iter().map(|ratio| {
            let label = match ratio {
                Some((width, height)) => format!("{width}:{height}"),
                None => t!("Free").to_string(),
            };
            crate::ui::MenuItem::new(label, self.area_ratio == *ratio)
        });
        let scale = self.pixels_per_point();
        let recorded = self.crop.map(|crop| {
            (
                (crop.width * scale).round() as u32,
                (crop.height * scale).round() as u32,
            )
        });
        let sizes = self.area_sizes().map(|(name, width, height, _)| {
            crate::ui::MenuItem::new(
                format!("{name}  ·  {width} × {height}"),
                recorded == Some((width, height)),
            )
        });
        let snap = crate::ui::MenuItem::new(t!("Snap to ratios"), self.area_snap_to_ratio);
        ratios.chain(std::iter::once(snap)).chain(sizes).collect()
    }

    fn area_sizes(&self) -> impl Iterator<Item = (&'static str, u32, u32, AreaRect)> + '_ {
        let scale = self.pixels_per_point();
        crate::window_arrange::SIZES
            .into_iter()
            .filter_map(move |(name, width, height)| {
                let space = self.space_for(self.crop);
                area_exact_size(
                    self.crop.map(|crop| crop.offset(-space.x, -space.y)),
                    (width, height),
                    scale,
                    (space.width, space.height),
                )
                .map(|area| (name, width, height, area.offset(space.x, space.y)))
            })
    }

    fn render_aspect_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.aspect_menu.as_ref()?;
        Some(
            crate::ui::Menu::plain(
                &self.theme,
                "overlay-aspect-menu",
                self.aspect_menu_items(),
                state,
            )
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                this.choose_aspect(*index, cx);
            }))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.aspect_menu = None;
                cx.notify();
            }))
            .into_any_element(),
        )
    }

    fn choose_aspect(&mut self, index: usize, cx: &mut Context<Self>) {
        self.aspect_menu = None;
        if let Some(ratio) = AREA_RATIOS.get(index) {
            self.set_area_ratio(*ratio, cx);
            return;
        }
        if index == AREA_RATIOS.len() {
            self.area_snap_to_ratio = !self.area_snap_to_ratio;
            store_area_snap_to_ratio(self.area_snap_to_ratio);
            cx.notify();
            return;
        }
        let size = self.area_sizes().nth(index - AREA_RATIOS.len() - 1);
        match size.filter(|_| !self.area_locked) {
            Some((_, _, _, area)) => {
                self.area_ratio = None;
                store_area_ratio(None);
                self.reshape_area(area, cx);
            }
            None => cx.notify(),
        }
    }

    fn displayed_crop(&mut self, window: &Window) -> Option<AreaRect> {
        let crop = self.crop?;
        let Some((from, started)) = self.reshape else {
            return Some(crop);
        };
        let t = started.elapsed().as_secs_f32() / AREA_RESHAPE.as_secs_f32();
        if t >= 1. {
            self.reshape = None;
            return Some(crop);
        }
        window.request_animation_frame();
        Some(area_between(from, crop, t))
    }

    fn reshape_area(&mut self, to: AreaRect, cx: &mut Context<Self>) {
        let from = match (self.crop, self.reshape) {
            (Some(crop), Some((from, started))) => area_between(
                from,
                crop,
                started.elapsed().as_secs_f32() / AREA_RESHAPE.as_secs_f32(),
            ),
            (Some(crop), None) => crop,
            (None, _) => area_fill(self.display_size, None),
        };
        self.reshape = Some((from, Instant::now()));
        self.crop = Some(to.clamped_within(self.space_for(Some(to))));
        self.persist_area();
        self.crop_changed(cx);
        cx.notify();
    }

    fn fill_area(&mut self, cx: &mut Context<Self>) {
        if self.area_locked {
            return;
        }
        let to = area_fill(self.display_size, self.area_ratio.map(ratio_value));
        self.reshape_area(to, cx);
    }

    fn reset_area(&mut self, cx: &mut Context<Self>) {
        if self.area_locked {
            self.unlock_area();
        }
        self.reshape = None;
        self.crop = None;
        self.crop_changed(cx);
        cx.notify();
    }

    fn set_area_ratio(&mut self, ratio: Option<(u32, u32)>, cx: &mut Context<Self>) {
        if self.area_locked {
            return;
        }
        self.area_ratio = ratio;
        store_area_ratio(ratio);
        if let (Some(ratio), Some(crop)) = (ratio, self.crop) {
            let reshaped = self.in_space(crop, |crop, size| {
                area_with_ratio(crop, ratio_value(ratio), size)
            });
            self.reshape_area(reshaped, cx);
        } else {
            cx.notify();
        }
    }

    fn in_space(
        &self,
        crop: AreaRect,
        reshape: impl FnOnce(AreaRect, (f32, f32)) -> AreaRect,
    ) -> AreaRect {
        let space = self.space_for(Some(crop));
        reshape(crop.offset(-space.x, -space.y), (space.width, space.height))
            .offset(space.x, space.y)
    }

    fn pixels_per_point(&self) -> f32 {
        self.physical_size
            .map(|(width, _)| width as f32 / self.display_size.0.max(1.))
            .unwrap_or(1.)
    }

    fn area_readout(&self, crop: AreaRect) -> String {
        let scale = self.pixels_per_point();
        format!(
            "{} × {}",
            (crop.width * scale).round(),
            (crop.height * scale).round()
        )
    }

    fn render_locked_badge(&self, crop: AreaRect, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        overlay_badge(&theme)
            .id("area-locked-badge")
            .absolute()
            .left(px(self.visible_part(crop).x + 8.))
            .top(px(self.visible_part(crop).y + 8.))
            .cursor_pointer()
            .tooltip(move |_, cx| {
                crate::ui::Tooltip::new(&theme, SharedString::from(t!("Unlock area")))
                    .keys(["L"])
                    .view(cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_area_lock(cx)))
            .child(
                svg()
                    .path("icons/lock.svg")
                    .size(px(12.))
                    .text_color(theme.fixed_white),
            )
            .child(t!("Locked"))
    }

    fn render_size_tag(&self, crop: AreaRect, valid: bool, min: f32) -> impl IntoElement {
        let label = if valid {
            let mut label = self.area_readout(crop);
            if let Some((width, height)) = self.area_ratio.or_else(|| exact_common_ratio(crop)) {
                label.push_str(&format!(" · {width}:{height}"));
            }
            label
        } else {
            let least = (min * self.pixels_per_point()).round();
            t!(
                "Too small. At least {width} × {height}",
                width = least,
                height = least
            )
            .to_string()
        };
        let full = crop;
        let crop = self.visible_part(crop);
        let badge = overlay_badge(&self.theme).absolute().when(!valid, |this| {
            this.bg(self.theme.danger)
                .text_color(self.theme.danger_foreground)
        });
        if self.drag.is_some() {
            let below = crop.bottom() + 32. <= self.display_size.1;
            badge
                .right(px(self.display_size.0 - crop.right()))
                .top(px(if below {
                    crop.bottom() + 8.
                } else {
                    crop.bottom() - 32.
                }))
                .child(if valid {
                    self.area_readout(full)
                } else {
                    label
                })
        } else {
            let (x, y) = tag_position(crop);
            badge.left(px(x)).top(px(y)).child(label)
        }
    }
}

impl OverlayWindow {
    fn active_window_logical(&self, cx: &App) -> Option<AreaRect> {
        self.select
            .read(cx)
            .active_window()
            .filter(|window| window.display_id == self.display_id)
            .map(|window| window.bounds)
    }

    fn window_menu_entries(&self, window: AreaRect) -> Vec<(String, bool, AreaRect)> {
        use crate::window_arrange::{RATIOS, SIZES, fit_to_ratio, fit_to_size, matching_ratio};
        let work_area = self.controls_work_area;
        let scale = self.pixels_per_point();
        let current = matching_ratio(window);
        let recorded = (
            (window.width * scale).round() as u32,
            (window.height * scale).round() as u32,
        );
        let mut entries: Vec<(String, bool, AreaRect)> = RATIOS
            .into_iter()
            .map(|ratio| {
                (
                    format!("{}:{}", ratio.0, ratio.1),
                    current == Some(ratio),
                    fit_to_ratio(window, ratio, work_area),
                )
            })
            .collect();
        entries.extend(SIZES.into_iter().filter_map(|(name, width, height)| {
            fit_to_size(window, (width, height), scale, work_area).map(|frame| {
                (
                    format!("{name}  ·  {width} × {height}"),
                    recorded == (width, height),
                    frame,
                )
            })
        }));
        entries
    }

    fn window_menu_items(
        &self,
        window: AreaRect,
        cx: &App,
    ) -> (Vec<crate::ui::MenuItem>, Vec<WindowSwitch>) {
        let mut items = Vec::new();
        let mut switches = Vec::new();
        if FOCUS_SUPPORTED && crate::foreign_window::can_arrange() {
            let select = self.select.read(cx);
            items.push(crate::ui::MenuItem::new(
                t!("Record only this window"),
                select.focus_window,
            ));
            switches.push(WindowSwitch::Alone);
            if select.focus_window {
                items.push(crate::ui::MenuItem::new(
                    t!("Center on screen"),
                    select.focus_center,
                ));
                switches.push(WindowSwitch::Center);
            }
        }
        if cfg!(windows) {
            items.push(crate::ui::MenuItem::new(
                t!("App sound only"),
                self.select.read(cx).window_audio_only,
            ));
            switches.push(WindowSwitch::AppSound);
        }
        items.extend(
            self.window_menu_entries(window)
                .into_iter()
                .map(|(label, checked, _)| crate::ui::MenuItem::new(label, checked)),
        );
        (items, switches)
    }

    fn open_window_menu(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(window) = self.active_window_logical(cx) else {
            return;
        };
        if let Some(active) = self.select.read(cx).active_window().cloned() {
            self.select
                .update(cx, |select, cx| select.set_pinned(active, cx));
        }
        let (items, _) = self.window_menu_items(window, cx);
        self.mode_menu = None;
        self.countdown_menu = None;
        self.device_menu = None;
        self.aspect_menu = None;
        self.window_menu = Some(crate::ui::MenuState::new(position, &items));
        cx.notify();
    }

    fn render_window_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let state = self.window_menu.as_ref()?;
        let window = self.active_window_logical(cx)?;
        let (items, _) = self.window_menu_items(window, cx);
        Some(
            crate::ui::Menu::plain(&self.theme, "overlay-window-menu", items, state)
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    this.choose_window_size(*index, cx);
                }))
                .on_dismiss(cx.listener(|this, _, _, cx| {
                    this.window_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    fn choose_window_size(&mut self, index: usize, cx: &mut Context<Self>) {
        self.window_menu = None;
        let Some(window) = self.active_window_logical(cx) else {
            cx.notify();
            return;
        };
        let (_, switches) = self.window_menu_items(window, cx);
        if let Some(switch) = switches.get(index) {
            let select = self.select.read(cx);
            let (focus, center, app_sound) = (
                select.focus_window,
                select.focus_center,
                select.window_audio_only,
            );
            match switch {
                WindowSwitch::Alone => self.set_focus(!focus, cx),
                WindowSwitch::Center => self.set_focus_center(!center, cx),
                WindowSwitch::AppSound => self.set_window_audio_only(!app_sound, cx),
            }
            return;
        }
        let frame = self
            .window_menu_entries(window)
            .into_iter()
            .nth(index - switches.len())
            .map(|(_, _, frame)| frame);
        match frame {
            Some(frame) => self.arrange_active_window(Arrangement::Frame(frame), false, cx),
            None => cx.notify(),
        }
    }

    fn set_focus(&mut self, focus: bool, cx: &mut Context<Self>) {
        self.select.update(cx, |select, cx| {
            select.focus_window = focus;
            cx.notify();
        });
        let style = if focus {
            crate::store::WindowCaptureStyle::FocusedWindow
        } else {
            crate::store::WindowCaptureStyle::ScreenRegion
        };
        if !crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            "windowCaptureStyle",
            serde_json::Value::from(crate::store::SettingsEnum::as_json(style)),
        ) {
            tracing::warn!("could not save the window capture style");
        }
        let Some(window) = self.active_window_logical(cx) else {
            cx.notify();
            return;
        };
        if focus {
            if self.select.read(cx).focus_center {
                let centred = crate::window_arrange::centre(window, self.controls_work_area);
                self.arrange_active_window(Arrangement::Frame(centred), true, cx);
            } else {
                cx.notify();
            }
        } else {
            self.put_active_window_back(cx);
        }
    }

    fn set_window_audio_only(&mut self, only: bool, cx: &mut Context<Self>) {
        self.select.update(cx, |select, cx| {
            select.window_audio_only = only;
            cx.notify();
        });
        if !crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            "windowAudioOnly",
            serde_json::Value::Bool(only),
        ) {
            tracing::warn!("could not save the window sound choice");
        }
        cx.notify();
    }

    fn set_focus_center(&mut self, center: bool, cx: &mut Context<Self>) {
        self.select.update(cx, |select, cx| {
            select.focus_center = center;
            cx.notify();
        });
        if !crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            "focusCenter",
            serde_json::Value::Bool(center),
        ) {
            tracing::warn!("could not save Focus centering");
        }
        if !self.select.read(cx).focus_window {
            return;
        }
        let Some(window) = self.active_window_logical(cx) else {
            return;
        };
        if center {
            let centred = crate::window_arrange::centre(window, self.controls_work_area);
            self.arrange_active_window(Arrangement::Frame(centred), true, cx);
        } else {
            self.put_active_window_back(cx);
        }
    }

    fn put_active_window_back(&mut self, cx: &mut Context<Self>) {
        let original = self
            .select
            .read(cx)
            .active_window()
            .and_then(|active| self.select.read(cx).arranged_original(&active.id).cloned());
        match original {
            Some(original) => self.arrange_active_window(Arrangement::PutBack(original), false, cx),
            None => cx.notify(),
        }
    }

    fn arrange_active_window(
        &mut self,
        arrangement: Arrangement,
        raise: bool,
        cx: &mut Context<Self>,
    ) {
        self.arrange_active_window_after(arrangement, raise, false, cx);
    }

    fn arrange_active_window_after(
        &mut self,
        arrangement: Arrangement,
        raise: bool,
        after_prompt: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = self.select.read(cx).active_window().cloned() else {
            return;
        };
        let from = self.window_drawn.get().unwrap_or(window.bounds);
        self.select.update(cx, |select, cx| {
            select.remember_arranged(&window);
            select.set_pinned(window.clone(), cx);
        });
        let (id, display) = (window.id.clone(), window.display_id.clone());
        let before = window.bounds;
        let requested = id.clone();
        let select = self.select.clone();
        let needs_app_choice = resize_needs_app_choice(&arrangement);
        let retry_frame = match &arrangement {
            Arrangement::Frame(frame) => Some(*frame),
            Arrangement::PutBack(_) => None,
        };
        cx.spawn(async move |this, cx| {
            let moved = crate::foreign_window::in_order(move || {
                let arranged = match arrangement {
                    Arrangement::Frame(frame) => {
                        crate::foreign_window::arrange(&id, &display, frame)
                    }
                    Arrangement::PutBack(original) => crate::foreign_window::put_back(&original),
                };
                if raise {
                    crate::foreign_window::raise(&id);
                }
                let read = || {
                    scap_targets::Window::from_id(&id)
                        .as_ref()
                        .and_then(HoveredWindow::from_window)
                };
                let mut fresh = read();
                let deadline = Instant::now() + Duration::from_millis(500);
                while arranged
                    && fresh.as_ref().is_some_and(|fresh| fresh.bounds == before)
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(16));
                    fresh = read();
                }
                (arranged, fresh)
            })
            .await
            .unwrap_or((false, None));
            let (arranged, fresh) = moved;
            if !arranged {
                tracing::warn!("the picked window could not be arranged");
                if needs_app_choice {
                    if !after_prompt && let Some(frame) = retry_frame {
                        let asked = wait_for_app_control_prompt(cx).await;
                        cx.update(|cx| app_windows::lower_target_overlays(false, cx));
                        if asked {
                            let same = requested.clone();
                            this.update(cx, |this, cx| {
                                let still_picked = this
                                    .select
                                    .read(cx)
                                    .active_window()
                                    .is_some_and(|window| window.id == same);
                                if still_picked {
                                    this.arrange_active_window_after(
                                        Arrangement::Frame(frame),
                                        raise,
                                        true,
                                        cx,
                                    );
                                }
                            })
                            .ok();
                            return;
                        }
                    }
                    let still_picked = this
                        .update(cx, |_, cx| {
                            select
                                .read(cx)
                                .active_window()
                                .is_some_and(|window| window.id == requested)
                        })
                        .unwrap_or(false);
                    if !still_picked {
                        return;
                    }
                    let app = Some(window.app_name.clone()).filter(|name| !name.is_empty());
                    cx.update(|cx| {
                        crate::permission_help::show_from_picker(
                            crate::permission_help::Need::WindowControl { app },
                            cx,
                        )
                    });
                    return;
                }
            }
            let still_picked = this
                .update(cx, |_, cx| {
                    select
                        .read(cx)
                        .active_window()
                        .is_some_and(|window| window.id == requested)
                })
                .unwrap_or(false);
            if !still_picked {
                return;
            }
            if let Some(fresh) = fresh {
                select.update(cx, |select, cx| select.set_pinned(fresh, cx));
            }
            this.update(cx, |this, cx| {
                this.window_reshape = Some((from, Instant::now()));
                cx.notify();
            })
            .ok();
            cx.update(app_windows::refresh_target_overlays);
        })
        .detach();
    }
}

fn overlay_badge(theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(24.))
        .px(px(8.))
        .rounded(px(6.))
        .bg(theme.badge)
        .text_color(theme.fixed_white)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
}

fn tag_position(target: AreaRect) -> (f32, f32) {
    if target.y >= 32. {
        (target.x, target.y - 30.)
    } else {
        (target.x + 8., target.y + 8.)
    }
}

fn selection_frame(target: AreaRect, theme: &Theme) -> impl IntoElement {
    div()
        .absolute()
        .left(px(target.x - 1.))
        .top(px(target.y - 1.))
        .w(px(target.width + 2.))
        .h(px(target.height + 2.))
        .border_1()
        .border_color(edge_shade(theme))
        .child(div().size_full().border_2().border_color(theme.fixed_white))
}

fn edge_shade(theme: &Theme) -> Hsla {
    Theme::with_alpha(theme.badge, 0.55)
}

fn scrim(target: Option<AreaRect>, display: (f32, f32), color: Hsla) -> Vec<gpui::AnyElement> {
    let piece = |x: f32, y: f32, width: f32, height: f32| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width.max(0.)))
            .h(px(height.max(0.)))
            .bg(color)
            .into_any_element()
    };
    match target {
        None => vec![piece(0., 0., display.0, display.1)],
        Some(t) => vec![
            piece(0., 0., t.x, display.1),
            piece(t.right(), 0., display.0 - t.right(), display.1),
            piece(t.x, 0., t.width, t.y),
            piece(t.x, t.bottom(), t.width, display.1 - t.bottom()),
        ],
    }
}

const RECORDING_FRAME_WIDTH: f32 = 4.;
const RECORDING_SCRIM_SHARE: f32 = 0.5;

fn recording_scrim(theme: &Theme) -> Hsla {
    Theme::with_alpha(theme.overlay, theme.overlay.a * RECORDING_SCRIM_SHARE)
}

fn recording_frame_bounds(target: AreaRect) -> AreaRect {
    AreaRect {
        x: target.x - RECORDING_FRAME_WIDTH,
        y: target.y - RECORDING_FRAME_WIDTH,
        width: target.width + 2. * RECORDING_FRAME_WIDTH,
        height: target.height + 2. * RECORDING_FRAME_WIDTH,
    }
}

fn recording_frame(target: AreaRect, theme: &Theme) -> impl IntoElement {
    let bounds = recording_frame_bounds(target);
    let shade = edge_shade(theme);
    div()
        .absolute()
        .left(px(bounds.x))
        .top(px(bounds.y))
        .w(px(bounds.width))
        .h(px(bounds.height))
        .border_1()
        .border_color(shade)
        .child(
            div()
                .size_full()
                .border_2()
                .border_color(theme.fixed_white)
                .child(div().size_full().border_1().border_color(shade)),
        )
}

fn focus_ring(window: AreaRect, theme: &Theme) -> impl IntoElement {
    const OUTSET: f32 = 4.;
    const WIDTH: f32 = 2.;
    const RADIUS: f32 = if cfg!(target_os = "macos") { 16. } else { 8. };
    let color = Hsla::from(theme.primary);
    let band = |outset: f32, alpha: f32| {
        div()
            .absolute()
            .left(px(window.x - outset))
            .top(px(window.y - outset))
            .w(px(window.width + 2. * outset))
            .h(px(window.height + 2. * outset))
            .rounded(px(RADIUS + outset))
            .border(px(WIDTH))
            .border_color(color.opacity(alpha))
    };
    div()
        .absolute()
        .size_full()
        .child(band(OUTSET + 2. * WIDTH, 0.1))
        .child(band(OUTSET + WIDTH, 0.28))
        .child(band(OUTSET, 0.9))
}

/// Ask for camera/mic access from the overlay. The macOS prompt floats above
/// the overlays, but System Settings is an ordinary window they would cover,
/// so a denied permission steps the picker aside before opening the pane.
fn request_media_access(permission: crate::permissions::OSPermission, cx: &mut App) {
    let access = crate::media_access::MediaAccess::global(cx);
    if access.read(cx).allowed(permission) {
        return;
    }
    let denied =
        access.read(cx).status(permission) == crate::permissions::OSPermissionStatus::Denied;
    if denied {
        cx.defer(move |cx| {
            app_windows::dismiss_target_overlays(cx);
            crate::media_access::MediaAccess::global(cx)
                .update(cx, |access, cx| access.request(permission, cx));
        });
    } else {
        access.update(cx, |access, cx| access.request(permission, cx));
    }
}

#[cfg(test)]
mod span_tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> AreaRect {
        AreaRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn an_area_dragged_past_the_edge_maps_onto_a_neighbour_with_another_scale() {
        let left = DesktopFrame {
            origin: (0., 0.),
            scale: 1.,
        };
        let right = DesktopFrame {
            origin: (1920., 0.),
            scale: 1.5,
        };
        let drawn_on_left = rect(1720., 100., 600., 300.);
        let desktop = left.to_desktop(drawn_on_left);
        assert_eq!(desktop, [1720., 100., 600., 300.]);
        let on_right = right.to_local(desktop);
        assert!((on_right.x - -200. / 1.5).abs() < 1e-3);
        assert!((on_right.width - 400.).abs() < 1e-3);
        let back = left.to_local(right.to_desktop(on_right));
        assert!((back.x - drawn_on_left.x).abs() < 1e-3);
        assert!((back.right() - drawn_on_left.right()).abs() < 1e-3);
    }

    #[test]
    fn the_space_an_area_may_take_is_the_whole_desktop() {
        let union =
            desktop_union(&[[0., 0., 1920., 1080.], [-1280., -200., 1280., 1024.]]).unwrap();
        assert_eq!(union, [-1280., -200., 3200., 1280.]);
        let frame = DesktopFrame {
            origin: (0., 0.),
            scale: 1.25,
        };
        assert_eq!(frame.to_local(union), rect(-1024., -160., 2560., 1024.));
    }

    #[test]
    fn only_an_area_past_the_display_edge_spans() {
        let display = (1920., 1080.);
        assert!(!rect(0., 0., 1920., 1080.).extends_beyond(display));
        assert!(!rect(-0.3, 0., 1920.2, 1080.).extends_beyond(display));
        assert!(rect(1700., 0., 400., 300.).extends_beyond(display));
        assert!(rect(100., -20., 400., 300.).extends_beyond(display));
    }

    #[test]
    fn clamping_within_a_space_with_a_negative_origin_keeps_the_area_inside_it() {
        let space = rect(-1280., -200., 3200., 1280.);
        assert_eq!(
            rect(-1500., 900., 600., 500.).clamped_within(space),
            rect(-1280., 580., 600., 500.)
        );
        assert_eq!(
            rect(100., 100., 600., 500.).clamped_within(space),
            rect(100., 100., 600., 500.)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{AreaHandle, AreaZone, Press, press_kind};

    #[test]
    fn a_press_anywhere_on_a_remembered_area_draws_a_new_one() {
        assert_eq!(
            press_kind(Some(AreaZone::Inside), true),
            Press::Draw { inside: true }
        );
        assert_eq!(press_kind(None, true), Press::Draw { inside: false });
        assert_eq!(
            press_kind(Some(AreaZone::Handle(AreaHandle::East)), true),
            Press::Resize(AreaHandle::East)
        );
    }

    #[test]
    fn a_press_inside_an_area_drawn_this_time_moves_it() {
        assert_eq!(press_kind(Some(AreaZone::Inside), false), Press::Move);
        assert_eq!(press_kind(None, false), Press::Draw { inside: false });
        assert_eq!(
            press_kind(Some(AreaZone::Handle(AreaHandle::NorthWest)), false),
            Press::Resize(AreaHandle::NorthWest)
        );
    }

    #[test]
    fn the_recording_scrim_is_half_as_dark_as_the_picker_scrim() {
        for theme in [Theme::light(), Theme::dark()] {
            let picker: Hsla = theme.overlay.into();
            let recording = super::recording_scrim(&theme);

            assert!((recording.a - picker.a / 2.).abs() < 1e-4);
            assert!(recording.a > 0.25);
        }
    }

    #[test]
    fn the_recording_frame_runs_all_the_way_round_just_outside_the_area() {
        let area = super::AreaRect {
            x: 100.,
            y: 60.,
            width: 640.,
            height: 360.,
        };

        let frame = super::recording_frame_bounds(area);

        assert_eq!(
            (frame.x, frame.y, frame.width, frame.height),
            (96., 56., 648., 368.)
        );
    }

    use super::*;

    #[test]
    fn a_single_overlay_remains_interactive_without_a_global_cursor_probe() {
        let display = "1".parse::<DisplayId>().unwrap();
        let other = "2".parse::<DisplayId>().unwrap();
        assert!(overlay_display_is_active(None, &display, true));
        assert!(!overlay_display_is_active(None, &display, false));
        assert!(overlay_display_is_active(Some(&display), &display, false));
        assert!(!overlay_display_is_active(Some(&other), &display, true));
    }

    #[test]
    fn compositor_viewport_replaces_placeholder_size_and_clamps_the_selection() {
        let viewport = overlay_viewport_size((1024., 768.), (1920., 1080.));
        assert_eq!(viewport, (1024., 768.));
        let crop = rect(700., 400., 640., 480.).clamped(viewport);
        assert!(crop.x >= 0. && crop.y >= 0.);
        assert!(crop.right() <= 1024. && crop.bottom() <= 768.);
        assert_eq!(overlay_viewport_size((0., 0.), viewport), viewport);
        assert_eq!(overlay_viewport_size((f32::NAN, 768.), viewport), viewport);
        assert_eq!(
            overlay_viewport_size((1024., f32::INFINITY), viewport),
            viewport
        );
    }

    #[test]
    fn mode_menu_matches_menu_modes() {
        // `menuModes` order (`target-select-overlay.tsx:2064-2090`) with the
        // check on the current mode.
        let items = mode_menu_items(Mode::Instant);
        assert_eq!(
            items
                .iter()
                .map(|item| (item.label.to_string(), item.checked))
                .collect::<Vec<_>>(),
            vec![
                ("Studio Mode".to_string(), false),
                ("Instant Mode".to_string(), true),
            ],
        );
    }

    #[test]
    fn a_bar_opened_to_record_has_the_mode_menu_devices_and_a_screenshot_button() {
        let bar = BarControls::new(PickerPurpose::Record, TargetType::Area, true, false);
        assert!(bar.mode_menu);
        assert!(bar.devices);
        assert_eq!(bar.start, "Start recording");
        assert_eq!(
            bar.screenshot,
            Some(BarScreenshot {
                tooltip: "Screenshot this area",
                enabled: true,
            })
        );
    }

    #[test]
    fn a_bar_opened_for_a_screenshot_has_one_button_and_no_mode_menu_or_devices() {
        for target in [TargetType::Display, TargetType::Window, TargetType::Area] {
            for ready in [false, true] {
                let bar = BarControls::new(PickerPurpose::Screenshot, target, ready, false);
                assert!(!bar.mode_menu);
                assert!(!bar.devices);
                assert_eq!(bar.screenshot, None);
                assert_eq!(bar.start, "Take screenshot");
            }
        }
    }

    #[test]
    fn the_bar_screenshot_button_names_its_target_and_waits_for_a_valid_one() {
        let screenshot = |target, ready| {
            BarControls::new(PickerPurpose::Record, target, ready, false)
                .screenshot
                .map(|button| (button.tooltip, button.enabled))
        };
        assert_eq!(
            screenshot(TargetType::Display, true),
            Some(("Screenshot this display", true))
        );
        assert_eq!(
            screenshot(TargetType::Window, true),
            Some(("Screenshot this window", true))
        );
        assert_eq!(
            screenshot(TargetType::Window, false),
            Some(("Screenshot this window", false))
        );
        assert_eq!(
            screenshot(TargetType::Area, false),
            Some(("Screenshot this area", false))
        );
        assert_eq!(
            screenshot(TargetType::CameraOnly, true),
            Some(("Screenshots need a display, window or area", false))
        );
    }

    #[test]
    fn a_bar_is_ready_once_its_target_is_picked() {
        assert!(!BarBody::AreaEmpty.is_ready());
        assert!(!BarBody::WindowPending.is_ready());
        assert!(!BarBody::Area { valid: false }.is_ready());
        assert!(BarBody::Area { valid: true }.is_ready());
        assert!(
            BarBody::Window {
                name: "Notes".into(),
                size: "800x600".into(),
            }
            .is_ready()
        );
        assert!(BarBody::Display.is_ready());
        assert!(BarBody::CameraOnly.is_ready());
    }

    #[test]
    fn a_bar_recording_a_clip_for_the_editor_has_no_screenshot_button() {
        let bar = BarControls::new(PickerPurpose::Record, TargetType::Area, true, true);
        assert!(bar.mode_menu);
        assert!(bar.devices);
        assert_eq!(bar.screenshot, None);
        assert_eq!(bar.start, "Start recording");
    }

    #[test]
    fn required_window_titles_match_exactly_or_fail_closed() {
        assert!(required_window_title_matches(None, None));
        assert!(required_window_title_matches(None, Some("Other window")));
        assert!(required_window_title_matches(
            Some("Synthetic target"),
            Some("Synthetic target")
        ));
        assert!(!required_window_title_matches(
            Some("Synthetic target"),
            Some("Synthetic target - private window")
        ));
        assert!(!required_window_title_matches(
            Some("Synthetic target"),
            Some("Private window")
        ));
        assert!(!required_window_title_matches(
            Some("Synthetic target"),
            None
        ));
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> AreaRect {
        AreaRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn area_rects_clamp_into_the_display() {
        let display = (1000., 800.);
        // Dragged off the right edge: pushed back, size preserved.
        assert_eq!(
            rect(950., 10., 200., 100.).clamped(display),
            rect(800., 10., 200., 100.)
        );
        // Bigger than the display: capped, not offset.
        assert_eq!(
            rect(-50., -50., 2000., 2000.).clamped(display),
            rect(0., 0., 1000., 800.)
        );
    }

    /// `MIN_SIZE` is 150x150 for a recording; anything smaller is drawn but
    /// not recordable. A screenshot only needs `MIN_SCREENSHOT_SIZE` (1px).
    #[test]
    fn area_validity_matches_the_min_size() {
        let record = area_min_size(PickerPurpose::Record);
        let screenshot = area_min_size(PickerPurpose::Screenshot);
        assert!(rect(0., 0., 150., 150.).is_valid_for(record));
        assert!(!rect(0., 0., 149., 400.).is_valid_for(record));
        assert!(!rect(0., 0., 400., 149.).is_valid_for(record));
        assert!(rect(0., 0., 20., 20.).is_valid_for(screenshot));
        assert!(!rect(0., 0., 0.5, 20.).is_valid_for(screenshot));
    }

    /// The `ScreenCaptureTarget::Area` bounds are display-relative logical
    /// points -- the same space the overlay draws in, which is what makes the
    /// crop and the recording agree.
    #[test]
    fn area_bounds_are_display_relative_logical_points() {
        let bounds = rect(120., 64., 800., 600.).to_bounds();
        assert_eq!(bounds.position().x(), 120.);
        assert_eq!(bounds.position().y(), 64.);
        assert_eq!(bounds.size().width(), 800.);
        assert_eq!(bounds.size().height(), 600.);
    }

    #[test]
    fn moving_area_snaps_to_display_centres_and_edges() {
        let display = (1000., 800.);
        let (centered, center_guides) = snap_area_rect(rect(446., 180., 100., 120.), display, &[]);
        assert_eq!(centered, rect(450., 180., 100., 120.));
        assert!(
            center_guides
                .iter()
                .any(|guide| guide.axis == GuideAxis::V && guide.pos == 0.5)
        );

        let (edge, edge_guides) = snap_area_rect(rect(894., 180., 100., 120.), display, &[]);
        assert_eq!(edge, rect(900., 180., 100., 120.));
        assert!(
            edge_guides
                .iter()
                .any(|guide| guide.axis == GuideAxis::V && guide.pos == 1.)
        );
    }

    #[test]
    fn drawing_endpoint_snaps_per_axis_within_seven_pixels() {
        let display = (1000., 800.);
        let (snapped, guides) = snap_area_point((496., 404.), display, &[]);
        assert_eq!(snapped, (500., 400.));
        assert!(
            guides
                .iter()
                .any(|guide| guide.axis == GuideAxis::V && guide.pos == 0.5)
        );
        assert!(
            guides
                .iter()
                .any(|guide| guide.axis == GuideAxis::H && guide.pos == 0.5)
        );

        let (unsnapped, guides) = snap_area_point((490., 390.), display, &[]);
        assert_eq!(unsnapped, (490., 390.));
        assert!(guides.is_empty());
    }
}
