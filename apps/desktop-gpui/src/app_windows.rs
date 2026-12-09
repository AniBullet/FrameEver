//! Multi-window orchestration -- the `windows.rs` of the gpui app.
//!
//! The registry lives in a global; the recording flow is driven by observing
//! the [`RecordingSession`]: the caller opens the bar and hides the main
//! window *before* starting the engine (the bar's window number has to exist
//! to be excluded from capture, and the real app shows the bar in its
//! "Starting" state from t=0), and the observer closes the bar and reshows the
//! main window whenever the session comes back to rest.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

mod ink_overlays;
mod tray_actions;
pub(crate) use ink_overlays::*;
pub(crate) use tray_actions::*;

use frameever_recording::sources::screen_capture::ScreenCaptureTarget;
use gpui::{
    App, AppContext as _, Bounds, Entity, Global, Pixels, Size, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, point, px, size,
};
use scap_targets::DisplayId;

use crate::{
    brand::app_name,
    camera_window::{self, CameraWindow},
    controls_window::ControlsWindow,
    countdown_window::CountdownWindow,
    editor_timeline,
    editor_window::{self, EditorWindow},
    i18n::{n, t, tr},
    library_window::LibraryWindow,
    main_window::{
        MainWindow, Mode, TargetType,
        shell::{self, Action, Request, ShellWindow},
    },
    mode_select_window::{self, ModeSelectWindow},
    onboarding_window::{self, OnboardingWindow},
    platform,
    recording::{RecordingMode, StartConfig, StudioFinalization},
    screenshot_editor::{self, ScreenshotEditorWindow},
    session::{Phase, RecordingSession, StudioEditorPresentation},
    settings_window::{self, Page, SettingsWindow},
    target_overlay::{AreaRect, HoveredWindow, OverlayWindow, PickerPurpose, TargetSelect},
    teleprompter_window::{self, TeleprompterWindow},
};

/// Matches the Tauri `InProgressRecording` window and
/// `fake_window.rs` position math.
pub const CONTROLS_WIDTH: f32 = 384.;
pub const CONTROLS_HEIGHT: f32 = 150.;
pub const CONTROLS_BAR_HEIGHT: f32 = 60.;
pub const CONTROLS_OPTIONS_HEIGHT: f32 = 240.;
const CONTROLS_BOTTOM_OFFSET: f64 = 120.;
const TARGET_CONTROLS_OFFSET_Y: f64 = 48.;

#[cfg(any(target_os = "macos", test))]
mod editor_placement;

pub(crate) fn display_work_area(
    target: Option<&scap_targets::Display>,
    cx: &App,
) -> Option<Bounds<Pixels>> {
    #[cfg(target_os = "macos")]
    let display = target
        .and_then(|target| target.id().to_string().parse::<u64>().ok())
        .and_then(|id| cx.find_display(gpui::DisplayId::new(id)));
    #[cfg(not(target_os = "macos"))]
    let display = target.and_then(|target| platform_display_for_capture(target, cx));
    let display = display.or_else(|| cx.primary_display())?;
    let available = display.visible_bounds();
    #[cfg(target_os = "macos")]
    {
        let id = u64::from(display.id()).to_string().parse().ok()?;
        let bounds = scap_targets::Display::from_id(&id)
            .as_ref()
            .and_then(capture_display_bounds)?;
        let primary_height = cx.primary_display()?.bounds().size.height;
        Some(global_macos_work_area(available, bounds, primary_height))
    }
    #[cfg(not(target_os = "macos"))]
    Some(available)
}

pub(crate) fn display_uuid(target: &scap_targets::Display, cx: &App) -> Option<String> {
    #[cfg(target_os = "macos")]
    let display = target
        .id()
        .to_string()
        .parse::<u64>()
        .ok()
        .and_then(|id| cx.find_display(gpui::DisplayId::new(id)));
    #[cfg(not(target_os = "macos"))]
    let display = platform_display_for_capture(target, cx);
    display?.uuid().ok().map(|uuid| uuid.to_string())
}

#[cfg(not(target_os = "macos"))]
fn platform_display_for_capture(
    target: &scap_targets::Display,
    cx: &App,
) -> Option<std::rc::Rc<dyn gpui::PlatformDisplay>> {
    #[cfg(target_os = "windows")]
    if let Ok(id) = target.id().to_string().parse::<u64>()
        && let Some(display) = cx.find_display(gpui::DisplayId::new(id))
    {
        return Some(display);
    }
    let bounds = capture_display_bounds(target)?;
    let mut matching = cx
        .displays()
        .into_iter()
        .filter(|display| display.bounds().contains(&bounds.center()));
    let display = matching.next()?;
    Some(display)
}

pub(crate) fn gpui_display_id(
    target: Option<&scap_targets::Display>,
    cx: &App,
) -> Option<gpui::DisplayId> {
    #[cfg(target_os = "windows")]
    {
        target
            .and_then(|target| platform_display_for_capture(target, cx))
            .map(|display| display.id())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (target, cx);
        None
    }
}

fn capture_display_bounds(display: &scap_targets::Display) -> Option<Bounds<Pixels>> {
    let bounds = display.raw_handle().logical_bounds()?;
    Some(Bounds {
        origin: point(
            px(bounds.position().x() as f32),
            px(bounds.position().y() as f32),
        ),
        size: size(
            px(bounds.size().width() as f32),
            px(bounds.size().height() as f32),
        ),
    })
}

#[cfg(target_os = "macos")]
fn global_macos_work_area(
    mut available: Bounds<Pixels>,
    display: Bounds<Pixels>,
    primary_height: Pixels,
) -> Bounds<Pixels> {
    // GPUI's macOS work area uses local x but includes the AppKit screen y.
    // Windows opened without a display ID need primary-display coordinates.
    let appkit_origin_y = primary_height - display.origin.y - display.size.height;
    available.origin.x += display.origin.x;
    available.origin.y += display.origin.y - appkit_origin_y;
    available
}

fn inset_work_area(available: Bounds<Pixels>) -> Bounds<Pixels> {
    let inset = point(
        px(16.).min((available.size.width - px(1.)).max(px(0.)) / 2.),
        px(16.).min((available.size.height - px(1.)).max(px(0.)) / 2.),
    );
    Bounds {
        origin: available.origin + inset,
        size: size(
            (available.size.width - inset.x * 2.).max(px(1.)),
            (available.size.height - inset.y * 2.).max(px(1.)),
        ),
    }
}

fn fit_window_bounds(bounds: Bounds<Pixels>, available: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = size(
        bounds.size.width.min(available.size.width).max(px(1.)),
        bounds.size.height.min(available.size.height).max(px(1.)),
    );
    Bounds {
        origin: point(
            bounds.origin.x.clamp(
                available.origin.x,
                available.origin.x + (available.size.width - size.width).max(px(0.)),
            ),
            bounds.origin.y.clamp(
                available.origin.y,
                available.origin.y + (available.size.height - size.height).max(px(0.)),
            ),
        ),
        size,
    }
}

fn opening_window_placement(
    preferred: Size<Pixels>,
    cx: &App,
) -> (Bounds<Pixels>, Option<gpui::DisplayId>) {
    let target = scap_targets::Display::get_containing_cursor();
    let display_id = gpui_display_id(target.as_ref(), cx);
    let bounds = match display_work_area(target.as_ref(), cx) {
        Some(available) => {
            let available = inset_work_area(available);
            fit_window_bounds(
                Bounds::centered_at(available.center(), preferred),
                available,
            )
        }
        None => Bounds::centered(display_id, preferred, cx),
    };
    (bounds, display_id)
}

fn fitted_window_min_size(preferred: Size<Pixels>, bounds: Bounds<Pixels>) -> Size<Pixels> {
    size(
        preferred.width.min(bounds.size.width),
        preferred.height.min(bounds.size.height),
    )
}

#[derive(Clone, Copy, Default)]
enum CountdownFocus {
    #[default]
    Automatic,
    Passive,
    Interactive,
}

impl CountdownFocus {
    fn remember_app_focus(&mut self, app_active: bool) {
        if matches!(self, Self::Automatic) {
            *self = if app_active {
                Self::Interactive
            } else {
                Self::Passive
            };
        }
    }

    fn consume(&mut self) -> bool {
        matches!(std::mem::take(self), Self::Interactive)
    }
}

pub struct AppWindows {
    pub main: WindowHandle<MainWindow>,
    pub library: Option<WindowHandle<LibraryWindow>>,
    pub controls: Option<WindowHandle<ControlsWindow>>,
    pub countdown: Option<WindowHandle<CountdownWindow>>,
    countdown_focus: CountdownFocus,
    pub camera: Option<WindowHandle<CameraWindow>>,
    pub settings: Option<WindowHandle<SettingsWindow>>,
    pub onboarding: Option<WindowHandle<OnboardingWindow>>,
    onboarding_again: bool,
    pub mode_select: Option<WindowHandle<ModeSelectWindow>>,
    pub teleprompter: Option<WindowHandle<TeleprompterWindow>>,
    /// One target-select overlay per display, keyed by display so a mode
    /// switch can keep the ones it still wants.
    pub overlays: Vec<(DisplayId, WindowHandle<OverlayWindow>)>,
    /// One editor per `.cap` path, reused on re-open -- the gpui spelling of
    /// `EditorWindowIds { ids: Arc<Mutex<Vec<(PathBuf, u32)>>> }`
    /// (`windows.rs:3656-3659`). The Tauri app keys its label off an
    /// incrementing id; the path is the identity in both.
    pub editors: Vec<(PathBuf, WindowHandle<EditorWindow>)>,
    deleting_editors: DeletingProjects,
    preparing_cleanup: crate::editor_preparing::PreparingCleanupRegistry,
    /// One screenshot editor per `.cap` bundle -- the gpui spelling of
    /// `ScreenshotEditorWindowIds`, keyed by the bundle directory.
    pub screenshot_editors: Vec<(PathBuf, WindowHandle<ScreenshotEditorWindow>)>,
    /// `hasHiddenMainWindowForPicker` (`new-main/index.tsx:2016-2059`): the
    /// main window hides while the target picker is up, and comes back only on
    /// a dismissal that reveals ("cancelled" -- Escape, the overlay's close
    /// button, the tile toggled off). A recording start hands the foreground
    /// to the bar instead. Set even when the window was already hidden (the
    /// tray path): the Tauri effect does the same, which is why cancelling a
    /// tray-opened picker reveals the main window.
    pub main_hidden_for_picker: bool,
    /// Whether the main window was on screen when the picker hid it. Only the
    /// copy/save screenshot finish reads it; the cancel reveal keeps the
    /// Tauri behaviour above.
    pub main_visible_before_picker: bool,
    main_closed_by_user: bool,
    /// `hiddenForPicker` in the editor's record modal
    /// (`ClipsSidebar.tsx:311-341, 413-426`): the editor window that hid
    /// itself for an editor-owned target picker ("Record a new clip"). A
    /// cancelled dismissal reveals *that* editor -- never the main window --
    /// and clears the session's editor recording target; a recording start
    /// clears the flag without revealing, because the editor stays hidden
    /// until the finish path hands it the foreground.
    pub editor_hidden_for_picker: Option<PathBuf>,
    /// Where the camera bubble sat before a window picker parked it inside the
    /// highlighted window -- see [`CameraPark`].
    pub camera_park: CameraPark,
}

#[derive(Default)]
pub struct CameraPark {
    original: Option<CameraSnapshot>,
    mode: Option<TargetType>,
    last_window: Option<scap_targets::WindowId>,
    last_area: Option<AreaRect>,
    area_target: Option<(DisplayId, AreaRect)>,
    released: bool,
    epoch: u64,
    generation: u64,
    pending: Option<CameraPlacement>,
}

#[derive(Clone, Copy)]
struct CameraSnapshot {
    handle: WindowHandle<CameraWindow>,
    bounds: AreaRect,
    picker_size: Option<(f32, f32)>,
}

#[derive(Clone, Copy)]
enum CameraSizeOverride {
    Preserve,
    Set(Option<(f32, f32)>),
}

#[derive(Clone, Copy)]
struct CameraPlacement {
    camera: WindowHandle<CameraWindow>,
    bounds: AreaRect,
    size_override: CameraSizeOverride,
}

impl CameraPark {
    fn invalidate_pending(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
    }

    fn reset_selection(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.original = None;
        self.mode = None;
        self.last_window = None;
        self.last_area = None;
        self.area_target = None;
        self.released = false;
    }

    fn release(&mut self) {
        self.original = None;
        self.released = true;
    }

    fn release_for_screenshot(&mut self, purpose: PickerPurpose) {
        if purpose == PickerPurpose::Screenshot {
            self.release();
        }
    }

    fn close_picker(&mut self) -> Option<(CameraSnapshot, Option<TargetType>)> {
        let original = self.original;
        let mode = self.mode;
        if !self.released {
            self.invalidate_pending();
        }
        self.reset_selection();
        original.map(|original| (original, mode))
    }
}

impl Global for AppWindows {}

fn remove_popup_window_chrome(native: Option<platform::NativeWindow>, cx: &mut App) {
    let Some(native) = native else {
        return;
    };

    cx.spawn(async move |_| platform::remove_popup_window_chrome(&native))
        .detach();
}

pub(crate) fn export_in_flight(cx: &App) -> bool {
    if !cx.has_global::<AppWindows>() {
        return false;
    }

    let windows = cx.global::<AppWindows>();
    windows.editors.iter().any(|(_, handle)| {
        handle
            .read(cx)
            .ok()
            .and_then(|editor| editor.export.as_ref())
            .is_some_and(|export| export.phase.is_busy())
    }) || windows.screenshot_editors.iter().any(|(_, handle)| {
        handle
            .read(cx)
            .is_ok_and(ScreenshotEditorWindow::export_in_flight)
    }) || crate::result_card::export_in_flight(cx)
}

pub(crate) fn flush_pending_editor_saves(cx: &mut App) -> Result<(), String> {
    if !cx.has_global::<AppWindows>() {
        return Ok(());
    }

    let windows = cx.global::<AppWindows>();
    let editors: Vec<_> = windows.editors.iter().map(|(_, handle)| *handle).collect();
    let screenshot_editors: Vec<_> = windows
        .screenshot_editors
        .iter()
        .map(|(_, handle)| *handle)
        .collect();

    for handle in editors {
        if let Ok(result) = handle.update(cx, |editor, _, cx| editor.flush_pending_saves(cx)) {
            result?;
        }
    }

    for handle in screenshot_editors {
        if let Ok(pending) = handle.update(cx, |editor, _, _| editor.pending_save()) {
            pending.borrow_mut().flush();
        }
    }
    Ok(())
}

/// Install the registry and wire the session observer that tears the bar down
/// when a recording ends (stop, delete, or a failed start).
pub fn init(main: WindowHandle<MainWindow>, session: Entity<RecordingSession>, cx: &mut App) {
    cx.set_global(AppWindows {
        main,
        library: None,
        controls: None,
        countdown: None,
        countdown_focus: CountdownFocus::default(),
        camera: None,
        settings: None,
        onboarding: None,
        onboarding_again: false,
        mode_select: None,
        teleprompter: None,
        overlays: Vec::new(),
        editors: Vec::new(),
        deleting_editors: DeletingProjects::default(),
        preparing_cleanup: crate::editor_preparing::PreparingCleanupRegistry::default(),
        screenshot_editors: Vec::new(),
        main_hidden_for_picker: false,
        main_visible_before_picker: false,
        main_closed_by_user: false,
        editor_hidden_for_picker: None,
        camera_park: CameraPark::default(),
    });

    // The global-Escape drain: the Carbon hotkey (registered only while the
    // target picker is up -- `open_target_overlays`) posts here, and the
    // dismissal runs with a clean borrow. One task for the life of the
    // process, the tray-channel shape.
    let escape = platform::escape_hotkey_events();
    cx.spawn(async move |cx| {
        while escape.recv_async().await.is_ok() {
            cx.update(|cx| {
                if TargetSelect::global(cx).read(cx).mode.is_some() {
                    dismiss_target_overlays(cx);
                }
            });
        }
    })
    .detach();

    let mut last_phase = Phase::Idle;
    cx.observe(&session, move |session, cx| {
        let phase = session.read(cx).phase;
        match arranged_windows_step(last_phase, phase) {
            Some(ArrangedWindowsStep::Keep) => keep_arranged_windows(cx),
            Some(ArrangedWindowsStep::Restore) => restore_arranged_windows(cx),
            None => {}
        }
        let recording = matches!(phase, Phase::Recording { .. });
        if recording != matches!(last_phase, Phase::Recording { .. }) {
            // `RecordingStarted` / `RecordingStopped` in `create_tray`: the
            // status item becomes a stop button while a capture runs.
            crate::tray::set_recording(recording, cx);
        }
        if phase == Phase::Stopping {
            open_preparing_studio_editor(&session, cx);
        }
        if phase == Phase::Idle && last_phase != Phase::Idle {
            close_controls(&session, cx);
            close_target_overlays(cx);
            let (
                finished_studio,
                studio_behaviour,
                finished_instant,
                instant_behaviour,
                preparing_editor,
                deleted,
            ) = session.update(cx, |session, _| {
                (
                    session.finished_studio.take(),
                    session.studio_behaviour.take(),
                    session.finished_instant.take(),
                    session.instant_behaviour.take(),
                    session.take_preparing_studio_editor(),
                    std::mem::take(&mut session.deleted_recording),
                )
            });
            // The in-editor re-record target is consumed first, before
            // `postStudioRecordingBehaviour` is even consulted -- the order
            // `apply_post_studio_editor_behaviour` checks them
            // (`src-tauri/src/recording.rs:3268-3287`). `take` on every path,
            // clean or not: the fallback at `recording.rs:3225-3237` does the
            // same so a cancelled or failed recording still restores the
            // editor and cannot leak its target into the next session.
            let main = cx.global::<AppWindows>().main;
            main.update(cx, |view, _, _| {
                view.cancel_deep_link_start();
            })
            .ok();
            let editor_target =
                session.update(cx, |session, _| session.take_editor_recording_target());
            if let Some(editor_path) = editor_target {
                editor_recording_finished(editor_path, finished_studio, cx);
            } else if let Some(preparing) =
                preparing_editor.filter(|pending| pending.presentation.suppresses_completion_open())
            {
                let key = editor_key(&preparing.project_path);
                if !cx
                    .global::<AppWindows>()
                    .editors
                    .iter()
                    .any(|(path, _)| path == &key)
                {
                    restore_after_editor_close(&key, cx);
                } else {
                    park_idle_camera_preview(cx);
                }
            } else {
                let settings = crate::store::GeneralSettings::load();
                let finish = recording_finish(
                    finished_studio.as_ref().map(|_| {
                        studio_behaviour.unwrap_or(settings.post_studio_recording_behaviour)
                    }),
                    finished_instant.as_ref().map(|_| {
                        instant_behaviour.unwrap_or(settings.post_instant_recording_behaviour)
                    }),
                    deleted.then_some(settings.post_deletion_behaviour),
                );
                if let Some(project) = finished_instant.as_ref().filter(|_| finish.copy_instant) {
                    copy_instant_recording(project, cx);
                }
                let finished = finished_studio.clone().or_else(|| finished_instant.clone());
                if let Some(project) = finished.clone() {
                    note_new_recording(project, cx);
                }
                match (finish.next, finished_studio) {
                    (AfterRecording::OpenEditor, Some(project_dir)) => open_editor(project_dir, cx),
                    (AfterRecording::ShowCard, _) => {
                        park_idle_camera_preview(cx);
                        crate::menus::schedule_dock_sync(cx);
                        if let Some(project) = finished {
                            let display = session.read(cx).last_display();
                            crate::result_card::show(project, display, cx);
                        }
                    }
                    (AfterRecording::StayHidden, _) => {
                        park_idle_camera_preview(cx);
                        crate::menus::schedule_dock_sync(cx);
                    }
                    (AfterRecording::ShowLibrary, _) => {
                        park_idle_camera_preview(cx);
                        show_library(cx);
                    }
                    _ => show_main_window(cx),
                }
            }
            // `NewStudioRecordingAdded` -> `add_new_item_to_cache` +
            // `refresh_tray_menu`. The reshow is where the main window's own
            // Recents is rescanned, so the tray's Previous rides the same seam.
            crate::tray::refresh_previous(cx);
            // `apply_content_protection(app, false)` in `clear_recording_state`
            // (`lib.rs:896-912`) when the recording ends: an always-excluded
            // window is invisible on capture-based displays, so the protection
            // only holds while a capture is running. This is the one seam every
            // ending passes through -- a clean stop, the bar's delete, and a
            // start that failed all land on `Phase::Idle`. (A *restart* does
            // not: it goes `Recording -> Starting -> Idle -> Starting` inside a
            // single entity update, so the observer never sees `Idle` and the
            // protection carries into the new recording -- which is the Tauri
            // net effect too, where `restart_recording` clears it and the
            // immediately-following `start_recording` puts it straight back.)
            restore_content_protection(cx);
        }
        last_phase = phase;
    })
    .detach();

    // The `cap-desktop://action` executor (see `crate::deeplink`): started
    // here because the actions dispatch into this registry, which now exists.
    // The Tauri app orders it the same way -- `DeepLinkActionExecutor::new` in
    // `setup`, before `on_open_url` is wired (`lib.rs:5449`).
    crate::deeplink::init(cx);
    #[cfg(any(windows, target_os = "macos"))]
    crate::installer_control::init(cx);
}

fn open_preparing_studio_editor(session: &Entity<RecordingSession>, cx: &mut App) {
    let Some(pending) = session.read(cx).preparing_studio_editor().cloned() else {
        return;
    };
    if !pending.capture_stopped
        || pending.presentation != StudioEditorPresentation::Pending
        || !pending.finalization.is_finalizing()
        || session.read(cx).studio_behaviour != Some(crate::store::PostStudioBehaviour::OpenEditor)
    {
        return;
    }
    session.update(cx, |session, _| {
        if let Some(current) = session.preparing_studio_editor_mut() {
            current.presentation = StudioEditorPresentation::Attempted;
        }
    });
    open_editor(pending.project_path, cx);
    if session
        .read(cx)
        .preparing_studio_editor()
        .is_some_and(|pending| matches!(pending.presentation, StudioEditorPresentation::Opened(_)))
    {
        close_controls(session, cx);
        close_target_overlays(cx);
        close_camera_window(cx);
        restore_content_protection(cx);
    }
}

/// `createThemeListener` + `commands.setTheme`: persist is already done; this
/// forces native appearance on every open window and invalidates so each
/// `sync_appearance` rebuilds the palette.
pub fn broadcast_theme(cx: &mut App) {
    if !cx.has_global::<AppWindows>() {
        return;
    }
    let windows = cx.global::<AppWindows>();
    let main = windows.main;
    let settings = windows.settings;
    let onboarding = windows.onboarding;
    let mode_select = windows.mode_select;
    let teleprompter = windows.teleprompter;
    let controls = windows.controls;
    let camera = windows.camera;
    let overlays: Vec<_> = windows.overlays.iter().map(|(_, handle)| *handle).collect();
    let editors: Vec<_> = windows.editors.iter().map(|(_, handle)| *handle).collect();
    let screenshot_editors: Vec<_> = windows
        .screenshot_editors
        .iter()
        .map(|(_, handle)| *handle)
        .collect();

    let refresh = |window: &mut gpui::Window, cx: &mut gpui::App| {
        crate::theme::apply_native(window, cx);
    };

    let _ = main.update(cx, |_, window, cx| {
        refresh(window, cx);
        cx.notify();
    });
    if let Some(handle) = settings {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    if let Some(handle) = onboarding {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    if let Some(handle) = mode_select {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    if let Some(handle) = teleprompter {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    if let Some(handle) = controls {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    if let Some(handle) = camera {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    for handle in overlays {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    for handle in editors {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
    for handle in screenshot_editors {
        let _ = handle.update(cx, |_, window, cx| {
            refresh(window, cx);
            cx.notify();
        });
    }
}

/// `makeKeyAndOrderFront:` re-enters gpui's window callbacks, so it runs from
/// a task, never inside the borrow that decided to call it (the
/// `place_overlay_panel` rule).
///
/// Public because the tray's "Open Main Window" is exactly this
/// (`ShowCapWindow::Main { init_target_mode: None }`).
pub fn show_main_window(cx: &mut App) {
    show_main_window_after_capture_pause(cx);
}

pub(crate) fn show_main_window_after_capture_pause(cx: &mut App) {
    if crate::store::should_show_onboarding() {
        open_onboarding(cx);
        return;
    }
    cx.global_mut::<AppWindows>().main_closed_by_user = false;
    let resume_inputs = RecordingSession::global(cx).read(cx).phase == Phase::Idle;
    if resume_inputs {
        crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| feeds.resume_camera_preview(cx));
    }
    let reset_target = RecordingSession::global(cx).read(cx).phase == Phase::Idle
        && cx.global::<AppWindows>().editor_hidden_for_picker.is_none();
    if reset_target {
        let picker_open = {
            let windows = cx.global::<AppWindows>();
            windows.main_hidden_for_picker || !windows.overlays.is_empty()
        };
        if picker_open {
            restore_arranged_windows(cx);
            close_target_overlays(cx);
        }
        cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    }
    let main = cx.global::<AppWindows>().main;
    let native = main
        .update(cx, |view, window, cx| {
            if resume_inputs {
                view.resume_device_restore(cx);
            }
            if reset_target {
                view.show_recorder(cx);
                view.clear_target(cx);
            }
            platform::native_window(window)
        })
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            // The recording flow leaves foreign titlebar buttons on the
            // hidden window (see `restore_borderless_style`); strip them
            // before the window is visible again.
            platform::restore_borderless_style(native);
            platform::show_native(native);
        }
        // The unit-3 macOS 26 display-link repair, and the reason a window
        // hidden before its FIRST paint reshows as nothing at all: AppKit
        // reports it visible (alpha 1, on the active Space) but it has no
        // backing surface and the frozen link never delivers one. Kick it and
        // ask for a frame, the `open_settings` recipe.
        cx.update(|cx| {
            main.update(cx, |_, window, cx| {
                platform::kick_display_link(window);
                cx.notify();
                window.refresh();
            })
            .ok();
        });
        // `ShowCapWindow::show` ends with `sync_macos_dock_visibility` for
        // every window that `activates_dock()`, and Main is one. Scheduled
        // *after* the window is on screen, or the policy would be computed
        // from a still-hidden window. An Accessory app also has no menu bar,
        // so the sync's `cx.activate(true)` is what brings both back.
        cx.update(crate::menus::schedule_dock_sync);
    })
    .detach();
}

fn open_library_handle(cx: &App) -> Option<WindowHandle<LibraryWindow>> {
    cx.global::<AppWindows>()
        .library
        .filter(|handle| handle.read(cx).is_ok_and(LibraryWindow::is_shown))
}

fn shell_request(request: Request, cx: &mut App) {
    let action = shell::route(request, open_library_handle(cx).is_some());
    tracing::info!(?request, ?action, "shell window request");
    match action {
        Action::OpenLibrary => open_library_window(cx),
        Action::FrontLibrary => front_library_window(cx),
        Action::CloseLibrary => close_library_window(cx),
        Action::ShowRecorder => {
            let main = cx.global::<AppWindows>().main;
            let visible = main
                .update(cx, |_, window, _| platform::window_is_visible(window))
                .unwrap_or(false);
            if !visible {
                show_main_window(cx);
            }
            activate_main_window(cx);
        }
        Action::HideRecorder => hide_main_window(cx),
        Action::MinimiseRecorder => minimize_main_window(cx),
        Action::LowerRecorder => keep_main_window_on_top(false, cx),
        Action::RaiseRecorder => keep_main_window_on_top(true, cx),
    }
}

fn keep_main_window_on_top(on_top: bool, cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    let native = main
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |_| {
        if let Some(native) = &native {
            platform::keep_shell_window_on_top(native, on_top);
        }
    })
    .detach();
}

pub fn show_library(cx: &mut App) {
    open_library(None, cx);
}

pub fn open_library(select: Option<PathBuf>, cx: &mut App) {
    open_library_at(select, false, cx);
}

pub fn play_in_library(project: PathBuf, cx: &mut App) {
    open_library_at(Some(project), true, cx);
}

fn open_library_at(select: Option<PathBuf>, play: bool, cx: &mut App) {
    if crate::store::should_show_onboarding() {
        show_main_window(cx);
        return;
    }
    shell_request(Request::OpenLibrary, cx);
    if let Some(path) = select
        && let Some(library) = cx.global::<AppWindows>().library
    {
        library
            .update(cx, |view, window, cx| {
                view.select_library_project(path, play, window, cx);
            })
            .ok();
    }
}

pub fn close_library(cx: &mut App) {
    shell_request(Request::CloseLibrary, cx);
}

pub fn switch_shell_window(from: ShellWindow, cx: &mut App) {
    let blocked = match from {
        ShellWindow::Recorder => crate::store::should_show_onboarding(),
        ShellWindow::Library => RecordingSession::global(cx).read(cx).phase != Phase::Idle,
    };
    if blocked {
        return;
    }
    shell_request(Request::Switch { from }, cx);
}

pub fn show_recorder_from_library(cx: &mut App) {
    switch_shell_window(ShellWindow::Library, cx);
}

pub fn start_recording_from_library(cx: &mut App) {
    if RecordingSession::global(cx).read(cx).phase != Phase::Idle {
        return;
    }
    shell_request(Request::ShowRecorder, cx);
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, cx| view.start_from_chosen_target(cx))
        .ok();
}

fn activate_main_window(cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            main.update(cx, |_, window, _| window.activate_window())
                .ok();
            cx.activate(true);
        });
    })
    .detach();
}

fn create_library_window(cx: &mut App) -> Option<WindowHandle<LibraryWindow>> {
    let preferred = size(
        px(shell::FIRST_LIBRARY_WIDTH as f32),
        px(shell::FIRST_LIBRARY_HEIGHT as f32),
    );
    let (bounds, display_id) = opening_window_placement(preferred, cx);
    let session = RecordingSession::global(cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(concat!(app_name!(), " Library").into()),
                appears_transparent: true,
                ..Default::default()
            }),
            kind: WindowKind::Normal,
            focus: true,
            show: !cfg!(target_os = "windows"),
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(fitted_window_min_size(
                size(
                    px(shell::MIN_LIBRARY_WIDTH as f32),
                    px(shell::MIN_LIBRARY_HEIGHT as f32),
                ),
                bounds,
            )),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| LibraryWindow::new(session, window, cx)),
    );
    match handle {
        Ok(handle) => {
            cx.global_mut::<AppWindows>().library = Some(handle);
            Some(handle)
        }
        Err(error) => {
            tracing::error!("library window failed to open: {error:#}");
            None
        }
    }
}

fn open_library_window(cx: &mut App) {
    let existing = cx
        .global::<AppWindows>()
        .library
        .filter(|handle| handle.read(cx).is_ok());
    let created = existing.is_none();
    let Some(handle) = existing.or_else(|| create_library_window(cx)) else {
        return;
    };
    let main = cx.global::<AppWindows>().main;
    let unseen = main
        .update(cx, |view, _, cx| view.library_opened(cx))
        .unwrap_or_default();
    let native = handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            view.open_library_page(unseen, window, cx);
            platform::native_window(window)
        })
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            if created {
                platform::allow_as_capture_target(native);
                place_new_library_window(native);
            }
            platform::show_native(native);
        }
        cx.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    window.activate_window();
                    cx.notify();
                })
                .ok();
            crate::menus::schedule_dock_sync(cx);
        });
    })
    .detach();
}

#[cfg(target_os = "windows")]
fn place_new_library_window(native: &platform::NativeWindow) {
    let memory = crate::store::load().main_window;
    if let Some(screen) = platform::shell_launch_screen(shell::library_anchor(&memory)) {
        platform::place_shell_window(native, shell::library_placement(&memory, screen), false);
    }
}

#[cfg(not(target_os = "windows"))]
fn place_new_library_window(_native: &platform::NativeWindow) {}

fn front_library_window(cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().library else {
        return;
    };
    let native = handle
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::show_native(native);
        }
        cx.update(|cx| {
            handle
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        });
    })
    .detach();
}

fn close_library_window(cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().library else {
        return;
    };
    let native = handle
        .update(cx, |view, window, cx| {
            view.close_library_page(window, cx);
            platform::native_window(window)
        })
        .ok()
        .flatten();
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, window, cx| {
        view.refresh_project_count(window, cx)
    })
    .ok();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::hide_native(native);
            tracing::info!("library window closed");
        }
        cx.update(crate::menus::schedule_dock_sync);
    })
    .detach();
}

fn note_new_recording(project: PathBuf, cx: &mut App) {
    if let Some(library) = open_library_handle(cx) {
        library
            .update(cx, |view, window, cx| {
                view.note_new_recording(project, window, cx);
            })
            .ok();
        return;
    }
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, cx| view.note_new_recording(project, cx))
        .ok();
}

pub(crate) fn refresh_open_library(cx: &mut App) {
    if let Some(library) = cx.global::<AppWindows>().library {
        library
            .update(cx, |view, window, cx| view.refresh_open_library(window, cx))
            .ok();
    }
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, window, cx| {
        view.refresh_project_count(window, cx)
    })
    .ok();
}

/// Re-assert the main window's borderless style mask after an operation that
/// can provoke the macOS 26 mutation (`platform::restore_borderless_style`:
/// AppKit adds `NSMiniaturizableWindowMask` on its own, materializing native
/// buttons over the hand-drawn lights). The reveal path heals in
/// [`show_main_window`], but two flows can re-trigger the mutation while the
/// window is already visible or after that heal ran: the content-protection
/// sharing-type flips around a recording, and the in-process ScreenCaptureKit
/// screenshot sweeps behind the target-picker thumbnails. Idempotent (a read
/// plus a conditional write), so calling it on every such seam is free.
///
/// Deferred, then spawned: callers include the main window's own entity
/// updates, and both the handle probe and the AppKit write must run outside
/// that lease.
pub fn heal_main_window_style(cx: &mut App) {
    if !cx.has_global::<AppWindows>() {
        return;
    }
    let main = cx.global::<AppWindows>().main;
    cx.defer(move |cx| {
        let native = main
            .update(cx, |_, window, _| platform::native_window(window))
            .ok()
            .flatten();
        cx.spawn(async move |_| {
            if let Some(native) = &native {
                platform::restore_borderless_style(native);
            }
        })
        .detach();
    });
}

/// `getCurrentWindow().hide()` -- same rule, same reason.
pub fn hide_main_window(cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    let native = main
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::hide_native(native);
            tracing::info!("main window hidden");
        }
        cx.update(crate::menus::schedule_dock_sync);
    })
    .detach();
}

fn put_main_window_away_for_recording(cx: &mut App) {
    let behaviour = crate::store::GeneralSettings::load().main_window_recording_start_behaviour;
    shell_request(Request::StartRecording(behaviour), cx);
}

fn minimize_main_window(cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    let native = main
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::minimize_native(native);
            tracing::info!("main window minimised");
        }
        cx.update(crate::menus::schedule_dock_sync);
    })
    .detach();
}

fn hide_main_and_park_camera_preview(cx: &mut App) {
    hide_main_window(cx);
    park_idle_camera_preview(cx);
}

fn park_idle_camera_preview(cx: &mut App) {
    if !camera_preview_can_be_parked(RecordingSession::global(cx).read(cx).phase) {
        return;
    }

    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, _| {
        view.suspend_device_restore();
    })
    .ok();
    if let Some(handle) = cx.global::<AppWindows>().camera {
        handle
            .update(cx, |view, _, cx| view.retain_preview(cx))
            .ok();
    }
    close_camera_window(cx);
    crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| feeds.release_inputs(cx));
}

fn camera_preview_can_be_parked(phase: Phase) -> bool {
    matches!(phase, Phase::Idle)
}

pub fn request_close_main(cx: &mut App) {
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle
        && RecordingSession::global(cx)
            .read(cx)
            .editor_recording_target()
            .is_some()
    {
        abort_editor_recording_flow(cx);
        return;
    }
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle {
        let main = cx.global::<AppWindows>().main;
        main.update(cx, |view, _, _| {
            view.cancel_deep_link_start();
            view.suspend_device_restore();
        })
        .ok();
    }
    cx.global_mut::<AppWindows>().main_closed_by_user = true;
    shell_request(Request::CloseRecorder, cx);

    // `state.is_recording_active_or_pending()`: everything but Idle.
    if RecordingSession::global(cx).read(cx).phase != Phase::Idle {
        return;
    }

    close_camera_window(cx);
    restore_arranged_windows(cx);
    close_target_overlays(cx);
    // Closing the main window explicitly is not a picker dismissal; a stale
    // flag here would reveal the window the user just closed.
    cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    crate::feeds::Feeds::global(cx).update(cx, |feeds, cx| feeds.release_inputs(cx));
}

/// `RunEvent::Reopen` (`lib.rs:6089-6133`) -- the dock icon clicked while the
/// app runs: focus an editor or the settings window when one is open,
/// otherwise show the main window. (The onboarding arm has no counterpart
/// here, and mode-select is deliberately absent from the focus list over
/// there too.) Registered on the `Application` builder in `main`, with a
/// global guard: the callback can in principle fire before `init` has run.
pub fn handle_dock_reopen(cx: &mut App) {
    if !cx.has_global::<AppWindows>() {
        return;
    }
    let live = cx
        .windows()
        .into_iter()
        .map(|handle| handle.window_id())
        .collect::<HashSet<_>>();
    {
        let windows = cx.global_mut::<AppWindows>();
        windows
            .editors
            .retain(|(_, handle)| live.contains(&handle.window_id()));
        windows
            .screenshot_editors
            .retain(|(_, handle)| live.contains(&handle.window_id()));
        windows.settings = windows
            .settings
            .filter(|handle| live.contains(&handle.window_id()));
    }
    let windows = cx.global::<AppWindows>();
    if crate::store::should_show_onboarding() {
        if windows.onboarding.is_some() {
            open_onboarding(cx);
            cx.activate(true);
            return;
        }
        open_onboarding(cx);
        cx.activate(true);
        return;
    }
    let candidates = windows
        .editors
        .iter()
        .map(|(_, handle)| gpui::AnyWindowHandle::from(*handle))
        .chain(
            windows
                .screenshot_editors
                .iter()
                .map(|(_, handle)| (*handle).into()),
        )
        .chain(windows.settings.map(Into::into))
        .collect::<Vec<_>>();
    let focus = first_registered_reopen_target(candidates, &live);
    tracing::info!(focus_existing = focus.is_some(), "dock reopen");
    match focus {
        Some(handle) => {
            cx.defer(move |cx| {
                if !cx
                    .windows()
                    .iter()
                    .any(|current| current.window_id() == handle.window_id())
                {
                    handle_dock_reopen(cx);
                    return;
                }
                let native = match handle.update(cx, |_, window, _| platform::native_window(window))
                {
                    Ok(native) => native,
                    Err(error) => {
                        tracing::warn!(%error, "could not focus the registered editor window");
                        return;
                    }
                };
                cx.spawn(async move |_| {
                    if let Some(native) = &native {
                        platform::show_native(native);
                    }
                })
                .detach();
            });
        }
        None => show_main_window(cx),
    }
    cx.activate(true);
}

fn first_registered_reopen_target(
    candidates: impl IntoIterator<Item = gpui::AnyWindowHandle>,
    live: &HashSet<gpui::WindowId>,
) -> Option<gpui::AnyWindowHandle> {
    candidates
        .into_iter()
        .find(|candidate| live.contains(&candidate.window_id()))
}

pub fn open_settings_row(row: crate::settings_window::catalog::Row, cx: &mut App) {
    let Some(place) = crate::settings_window::catalog::place_of(row) else {
        return;
    };
    open_settings(place.page, cx);
    if let Some(handle) = cx.global::<AppWindows>().settings {
        handle
            .update(cx, |view, window, cx| view.show_row(row, window, cx))
            .ok();
    }
    cx.activate(true);
}

pub(crate) fn display_to_record(cx: &App) -> scap_targets::Display {
    cx.try_global::<AppWindows>()
        .and_then(|windows| windows.main.read(cx).ok())
        .and_then(MainWindow::chosen_display)
        .unwrap_or_else(scap_targets::Display::primary)
}

pub(crate) fn camera_selected(cx: &App) -> bool {
    cx.try_global::<AppWindows>()
        .and_then(|windows| windows.main.read(cx).ok())
        .is_some_and(MainWindow::camera_selected)
}

pub fn open_quality_settings(mode: Mode, cx: &mut App) {
    open_settings(Page::Recording, cx);
    if let Some(handle) = cx.global::<AppWindows>().settings {
        handle
            .update(cx, |view, window, cx| {
                view.show_quality_settings(mode, window, cx);
            })
            .ok();
    }
}

/// Open the settings window on a page. The recording window stays where it
/// is and only stops being on top until settings closes. Must be reached
/// through `cx.defer` from anything inside an entity update: opening a window
/// paints it synchronously and would double-lease the caller.
pub(crate) fn refresh_update_surfaces(cx: &mut App) {
    if !cx.has_global::<AppWindows>() {
        return;
    }
    let windows = cx.global::<AppWindows>();
    let (main, library, settings) = (windows.main, windows.library, windows.settings);
    main.update(cx, |_, _, cx| cx.notify()).ok();
    if let Some(library) = library {
        library.update(cx, |_, _, cx| cx.notify()).ok();
    }
    if let Some(settings) = settings {
        settings.update(cx, |_, _, cx| cx.notify()).ok();
    }
}

pub fn open_settings(page: Page, cx: &mut App) {
    if let Some(handle) = cx.global::<AppWindows>().settings {
        // `ShowCapWindow::show` reuses a live window: show, focus, and let
        // the page argument re-target it.
        let native = handle
            .update(cx, |view, window, cx| {
                view.set_page(page, window, cx);
                platform::native_window(window)
            })
            .ok()
            .flatten();
        cx.spawn(async move |_| {
            if let Some(native) = &native {
                platform::show_native(native);
            }
        })
        .detach();
        shell_request(Request::OpenSettings, cx);
        return;
    }

    let (bounds, display_id) = opening_window_placement(
        size(
            px(settings_window::SETTINGS_WIDTH),
            px(settings_window::SETTINGS_HEIGHT),
        ),
        cx,
    );

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            // A real titlebar this time, transparent with the buttons moved
            // to (22, 22): `CapWindowId::Settings::traffic_lights_position` is
            // `Some(Some(...))`, which is what keeps the native lights and
            // repositions them. (The main window returns `None` there and
            // hand-draws its own.)
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("FrameEver Settings".into()),
                appears_transparent: true,
                traffic_light_position: Some(settings_window::TRAFFIC_LIGHTS),
            }),
            // A normal window, not a panel: the Tauri Settings window is an
            // ordinary window that activates the dock icon
            // (`activates_dock()`), with no level or Spaces treatment.
            // `WindowKind::Floating` would hide it whenever the app
            // deactivates.
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            // `.resizable(true).maximized(false)`, and `min_inner_size`.
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(fitted_window_min_size(
                size(
                    px(settings_window::SETTINGS_MIN_WIDTH),
                    px(settings_window::SETTINGS_MIN_HEIGHT),
                ),
                bounds,
            )),
            // `builder.transparent(true)` on macOS -- the panes paint, the
            // material shows through the gap.
            window_background: crate::theme::chrome_window_background(),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| SettingsWindow::new(page, window, cx)),
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("settings window failed to open: {error:#}");
            return;
        }
    };

    cx.global_mut::<AppWindows>().settings = Some(handle);

    // Read the native handle inside the update; act on it outside.
    let native = handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            view.start_enumeration(window, cx);
            // Whatever the page it opened on has to fetch -- the Recordings
            // page's library scan. Started here rather than in
            // `SettingsWindow::new` for the `start_enumeration` reason: a task
            // spawned inside the builder closure never schedules a frame.
            view.page_shown(window, cx);
            view.focus_root(window, cx);
            tracing::info!(
                number = platform::window_number(window),
                "settings window opened"
            );
            platform::native_window(window)
        })
        .ok()
        .flatten();

    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            let kind = platform::install_window_material(
                native,
                settings_window::SETTINGS_MATERIAL_RADIUS,
            );
            match kind {
                Some(kind) => tracing::info!(
                    ?kind,
                    radius = settings_window::SETTINGS_MATERIAL_RADIUS,
                    "installed settings window material"
                ),
                None => tracing::info!("no native window material available for settings"),
            }
            cx.update(|cx| {
                // The main window's install normally gets here first and both
                // windows resolve the same kind; this only fills the global in
                // if the settings window won the race.
                if platform::active_material(cx).is_none() {
                    cx.set_global(platform::WindowMaterial(kind));
                }
            });
        }
        handle
            .update(cx, |_, window, cx| {
                // The unit-3 macOS 26 display-link repair, once the window is
                // actually on screen.
                platform::kick_display_link(window);
                cx.notify();
                window.refresh();
            })
            .ok();
    })
    .detach();

    shell_request(Request::OpenSettings, cx);
}

/// Close the settings window from our side (Cmd-W). The close button goes
/// through `on_window_should_close` -> [`settings_closed`] instead.
pub fn close_settings(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<AppWindows>().settings.take() {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    restore_after_settings(cx);
}

/// The settings window is going away on its own. `CapWindowId::Settings`'s
/// `Destroyed` arm calls `restore_main_and_target_select_windows`, so the main
/// window comes back -- otherwise closing settings from the gear flow would
/// leave the app with no visible window at all.
pub fn settings_closed(cx: &mut App) {
    tracing::info!("settings window closed");
    cx.global_mut::<AppWindows>().settings.take();
    restore_after_settings(cx);
}

pub fn open_onboarding(cx: &mut App) {
    if let Some(handle) = cx.global::<AppWindows>().onboarding {
        let native = handle
            .update(cx, |_, window, _| platform::native_window(window))
            .ok()
            .flatten();
        cx.spawn(async move |_| {
            if let Some(native) = &native {
                platform::show_native(native);
            }
        })
        .detach();
        hide_main_and_park_camera_preview(cx);
        return;
    }

    let display = scap_targets::Display::get_containing_cursor();
    let display_id = gpui_display_id(display.as_ref(), cx);
    let bounds = match display_work_area(display.as_ref(), cx) {
        Some(available) => {
            let display_width = display
                .as_ref()
                .and_then(capture_display_bounds)
                .map(|bounds| bounds.size.width)
                .unwrap_or(available.size.width);
            let width = (f32::from(display_width) * 0.58)
                .clamp(onboarding_window::ONBOARDING_WIDTH, 1080.)
                .min((f32::from(available.size.width) - 32.).max(1.));
            let height = (width * 0.72)
                .clamp(onboarding_window::ONBOARDING_HEIGHT, 780.)
                .min((f32::from(available.size.height) - 32.).max(1.));
            Bounds {
                origin: available.center() - point(px(width / 2.), px(height / 2.)),
                size: size(px(width), px(height)),
            }
        }
        None => Bounds::centered(
            display_id,
            size(
                px(onboarding_window::ONBOARDING_WIDTH),
                px(onboarding_window::ONBOARDING_HEIGHT),
            ),
            cx,
        ),
    };

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: None,
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_resizable: false,
            is_minimizable: true,
            window_min_size: Some(bounds.size),
            window_background: crate::theme::chrome_window_background(),
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title("Welcome to FrameEver");
            cx.new(|cx| OnboardingWindow::new(window, cx))
        },
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("onboarding window failed to open: {error:#}");
            return;
        }
    };

    cx.global_mut::<AppWindows>().onboarding = Some(handle);
    let native = handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            view.focus_root(window, cx);
            platform::native_window(window)
        })
        .ok()
        .flatten();
    cx.spawn(async move |_| {
        if let Some(native) = &native {
            let _ = platform::install_window_material(native, 16.);
            platform::show_native(native);
        }
    })
    .detach();
    hide_main_and_park_camera_preview(cx);
    crate::tray::refresh_menu(cx);
}

pub fn show_onboarding_again(cx: &mut App) {
    if cx.global::<AppWindows>().onboarding.is_none() {
        cx.global_mut::<AppWindows>().onboarding_again = true;
    }
    open_onboarding(cx);
    cx.activate(true);
}

pub fn take_onboarding_again(cx: &mut App) -> bool {
    cx.has_global::<AppWindows>()
        && std::mem::take(&mut cx.global_mut::<AppWindows>().onboarding_again)
}

pub fn onboarding_finished(cx: &mut App) {
    crate::permission_guide::stop(cx);
    if let Some(handle) = cx.global_mut::<AppWindows>().onboarding.take() {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    crate::tray::refresh_menu(cx);
    show_main_window(cx);
}

pub fn close_onboarding(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<AppWindows>().onboarding.take() {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    onboarding_closed(cx);
}

pub fn onboarding_closed(cx: &mut App) {
    crate::permission_guide::stop(cx);
    cx.global_mut::<AppWindows>().onboarding.take();
    crate::tray::refresh_menu(cx);
    if !crate::store::should_show_onboarding() {
        show_main_window(cx);
    }
}

pub fn onboarding_is_open(cx: &App) -> bool {
    cx.has_global::<AppWindows>() && cx.global::<AppWindows>().onboarding.is_some()
}

fn restore_after_settings(cx: &mut App) {
    // A Shortcuts row may have been recording when the window went away.
    crate::hotkeys::resume(cx);
    shell_request(Request::CloseSettings, cx);
    // Not while recording: the main window is deliberately hidden then, and
    // the session observer brings it back when the recording ends.
    let main = cx.global::<AppWindows>().main;
    let main_visible = main
        .update(cx, |_, window, _| platform::window_is_visible(window))
        .unwrap_or(false);
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle
        && !cx.global::<AppWindows>().main_closed_by_user
        && !main_visible
    {
        show_main_window(cx);
        return;
    }
    // `sync_macos_dock_visibility` still has to run: a dock-activating window
    // just went away and nothing else scheduled the sync.
    crate::menus::schedule_dock_sync(cx);
}

// -- Mode select ------------------------------------------------------------

/// Open the 580x340 mode picker, and hide the main window.
///
/// `ShowCapWindow::ModeSelect` hides Main first (`windows.rs:2083-2085`) and
/// its `Destroyed` arm brings it back, exactly like Settings. Returns false if
/// the window could not be opened, which is the main window's cue to fall back
/// to its in-body mode-info panel.
///
/// Must be reached through `cx.defer` from inside an entity update: opening a
/// window paints it synchronously and would double-lease the caller.
pub fn open_mode_select(cx: &mut App) -> bool {
    if RecordingSession::global(cx)
        .read(cx)
        .editor_recording_target()
        .is_some()
    {
        return false;
    }
    let main = cx.global::<AppWindows>().main;
    let mode = main
        .update(cx, |view, _window, cx| view.effective_mode(cx))
        .unwrap_or(Mode::Instant);

    if let Some(handle) = cx.global::<AppWindows>().mode_select {
        // A live window is reused, re-reading the mode the way a re-shown
        // webview re-reads the options store.
        let native = handle
            .update(cx, |view, window, cx| {
                view.set_mode(mode, cx);
                platform::native_window(window)
            })
            .ok()
            .flatten();
        cx.spawn(async move |_| {
            if let Some(native) = &native {
                platform::show_native(native);
            }
        })
        .detach();
        hide_main_window(cx);
        return true;
    }

    let (bounds, display_id) = opening_window_placement(
        size(
            px(mode_select_window::MODE_SELECT_WIDTH),
            px(mode_select_window::MODE_SELECT_HEIGHT),
        ),
        cx,
    );

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            // `traffic_lights_position` has no ModeSelect arm, so it takes the
            // `_ => Some(None)` catch-all: the native buttons stay where AppKit
            // puts them and only the title is hidden (`hidden_title(true)` +
            // `TitleBarStyle::Overlay`).
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("FrameEver Mode Selection".into()),
                appears_transparent: true,
                traffic_light_position: mode_select_window::TRAFFIC_LIGHTS,
            }),
            // An ordinary window that activates the dock icon
            // (`activates_dock()` lists ModeSelect); no level or Spaces
            // treatment, and no always-on-top (that is Upgrade's).
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            // `.resizable(false).maximized(false).maximizable(false)`, with
            // `min_inner_size == inner_size`.
            is_resizable: false,
            is_minimizable: true,
            // Not in `is_transparent()`'s list: this window is opaque and
            // paints its own `bg-gray-1`, with no native material behind it
            // (`applyMacOSWindowMaterial` runs in the `(window-chrome)` layout,
            // which this route is not part of).
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| ModeSelectWindow::new(mode, window, cx)),
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("mode select window failed to open: {error:#}");
            return false;
        }
    };

    cx.global_mut::<AppWindows>().mode_select = Some(handle);
    handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            view.focus_root(window, cx);
            tracing::info!(
                number = platform::window_number(window),
                "mode select window opened"
            );
        })
        .ok();

    hide_main_window(cx);
    true
}

pub fn open_input_preset_maker(
    open: Option<WindowHandle<crate::input_preset_maker::InputPresetMaker>>,
    seed: crate::input_preset_maker::MakerSeed,
    on_saved: crate::input_preset_maker::PresetSaved,
    cx: &mut App,
) -> Option<WindowHandle<crate::input_preset_maker::InputPresetMaker>> {
    use crate::input_preset_maker::{
        InputPresetMaker, MAKER_WINDOW_HEIGHT, MAKER_WINDOW_TITLE, MAKER_WINDOW_WIDTH,
    };

    if let Some(open) = open
        && open
            .update(cx, |view, window, cx| {
                view.focus_root(window, cx);
                window.activate_window();
            })
            .is_ok()
    {
        return Some(open);
    }

    let (bounds, display_id) =
        opening_window_placement(size(px(MAKER_WINDOW_WIDTH), px(MAKER_WINDOW_HEIGHT)), cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(MAKER_WINDOW_TITLE.into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_resizable: false,
            is_minimizable: true,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| InputPresetMaker::new(seed, on_saved, window, cx)),
    );
    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("preset maker window failed to open: {error:#}");
            return None;
        }
    };
    handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            view.focus_root(window, cx);
        })
        .ok();
    Some(handle)
}

/// The mode select window is going away: same `Destroyed` arm as Upgrade,
/// which calls `restore_main_and_target_select_windows`.
pub fn mode_select_closed(cx: &mut App) {
    cx.global_mut::<AppWindows>().mode_select.take();
    restore_after_settings(cx);
}

/// Click a mode card in the open mode select window (harness path for
/// `FRAMEEVER_GPUI_AUTO_MODE_SELECT=<mode>`; synthetic clicks are dropped).
pub fn choose_mode_in_mode_select(mode: Mode, cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().mode_select else {
        return;
    };
    handle
        .update(cx, |view, window, cx| {
            view.choose(mode, cx);
            window.refresh();
        })
        .ok();
}

/// `handleModeChange`: the recording option, then `setRecordingMode`. Every
/// mode affordance -- the main window's pill, its info panel, and the mode
/// select window -- lands here.
pub fn set_recording_mode(mode: Mode, cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _window, cx| view.set_mode(mode, cx))
        .ok();
    // Open overlays label their start button with the mode.
    refresh_target_overlays(cx);
}

// -- Teleprompter -----------------------------------------------------------

pub fn open_teleprompter(cx: &mut App) {
    if let Some(handle) = cx.global::<AppWindows>().teleprompter {
        let native = handle
            .update(cx, |view, window, cx| {
                view.focus_root(window, cx);
                platform::native_window(window)
            })
            .ok()
            .flatten();
        cx.spawn(async move |cx| {
            if let Some(native) = &native {
                platform::show_native(native);
            }
            handle
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        })
        .detach();
        return;
    }

    let state = crate::store::TeleprompterState::load();
    let target = scap_targets::Display::get_containing_cursor();
    let display_id = gpui_display_id(target.as_ref(), cx);
    let Some(work) = display_work_area(target.as_ref(), cx) else {
        tracing::error!("teleprompter window not opened: no display work area");
        return;
    };
    let work = [
        f32::from(work.origin.x),
        f32::from(work.origin.y),
        f32::from(work.size.width),
        f32::from(work.size.height),
    ];
    let read = teleprompter_window::opening_frame(state.frame, work);
    let [x, y, width, height] = if state.script.trim().is_empty() {
        teleprompter_window::edit_frame(read, work)
    } else {
        read
    };

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(x), px(y)),
                size: size(px(width), px(height)),
            })),
            display_id,
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            show: true,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| TeleprompterWindow::new(read, window, cx)),
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("teleprompter window failed to open: {error:#}");
            return;
        }
    };

    cx.global_mut::<AppWindows>().teleprompter = Some(handle);
    let recording = RecordingSession::global(cx).read(cx).phase != Phase::Idle;

    let native = handle
        .update(cx, |view, window, cx| {
            window.set_window_title(teleprompter_window::WINDOW_TITLE);
            platform::apply_panel_behavior(
                window,
                platform::PanelBehavior {
                    level: platform::teleprompter_level(),
                    join_all_spaces: true,
                    shadow: false,
                },
            );
            view.sync_capture_protection(recording, window, cx);
            view.focus_root(window, cx);
            window.activate_window();
            tracing::info!(
                number = platform::window_number(window),
                "teleprompter window opened"
            );
            platform::native_window(window)
        })
        .ok()
        .flatten();
    remove_popup_window_chrome(native, cx);
    crate::hotkeys::reload(cx);
}

pub fn type_into_teleprompter(text: String, cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().teleprompter else {
        return;
    };
    handle
        .update(cx, |view, window, cx| {
            view.type_script(&text, window, cx);
            window.refresh();
        })
        .ok();
}

pub fn toggle_teleprompter_playback(cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().teleprompter else {
        return;
    };
    handle
        .update(cx, |view, window, cx| {
            view.toggle_playback(window, cx);
            tracing::info!(playing = view.is_playing(), "teleprompter playback toggled");
            window.refresh();
        })
        .ok();
}

pub fn teleprompter_is_open(cx: &App) -> bool {
    cx.try_global::<AppWindows>()
        .is_some_and(|windows| windows.teleprompter.is_some())
}

pub fn teleprompter_closed(cx: &mut App) {
    if cx.global_mut::<AppWindows>().teleprompter.take().is_some() {
        crate::hotkeys::reload(cx);
    }
}

fn teleprompter_hides_from_sharing(cx: &mut App) -> bool {
    cx.global::<AppWindows>()
        .teleprompter
        .is_some_and(|handle| {
            handle
                .read(cx)
                .is_ok_and(TeleprompterWindow::hides_from_sharing)
        })
}

fn set_teleprompter_content_protection(hidden: bool, cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().teleprompter else {
        return;
    };
    handle
        .update(cx, |view, window, cx| {
            view.sync_capture_protection(hidden, window, cx)
        })
        .ok();
}

/// The teleprompter's native window number, for capture exclusion.
fn teleprompter_window_number(cx: &mut App) -> Option<isize> {
    let handle = cx.global::<AppWindows>().teleprompter?;
    handle
        .update(cx, |_, window, _| platform::window_number(window))
        .ok()
        .flatten()
}

/// What the main window is asking the overlays to show.
#[derive(Clone)]
pub struct OverlayRequest {
    pub mode: TargetType,
    pub recording_mode: Mode,
    pub purpose: PickerPurpose,
    /// Restrict the overlays to one display. The Tauri command takes the same
    /// two narrowing inputs (`focused_target`, `specific_display_id`): a
    /// display picked from the main window's dropdown, or the display the
    /// picked window lives on.
    pub display: Option<DisplayId>,
    /// A window picked in the main window: the overlay pins its highlight to
    /// that window instead of following the cursor, the way the Tauri poll
    /// substitutes `focused_target`'s window for `get_topmost_at_cursor`.
    pub pinned_window: Option<scap_targets::WindowId>,
}

/// Everything the overlay needs about a pinned window, resolved once when the
/// overlays open. Cheap enough for the main thread (one window-list walk); the
/// cursor probe does the same work on the background executor because it does
/// it every 80ms.
fn resolve_window(id: &scap_targets::WindowId) -> Option<HoveredWindow> {
    HoveredWindow::from_window(&scap_targets::Window::from_id(id)?)
}

fn pinned_window_resolution_matches(
    requested: Option<&scap_targets::WindowId>,
    resolved: Option<&scap_targets::WindowId>,
) -> bool {
    requested.is_none_or(|requested| resolved.is_some_and(|resolved| requested == resolved))
}

pub(crate) fn reject_unavailable_window(cx: &mut App) {
    dismiss_target_overlays(cx);
    RecordingSession::global(cx).update(cx, |session, cx| {
        session.error =
            Some(t!("The selected window is no longer available. Select it again.").into());
        cx.notify();
    });
}

/// Open (or re-target) the fullscreen overlays.
///
/// A mode change tears the old windows down first: the overlay carries
/// per-mode state -- an area selection above all -- and re-opening is both
/// cheaper to reason about and what the Tauri flow does (the webviews are
/// recreated with a new `targetMode` query parameter).
pub fn open_target_overlays(request: OverlayRequest, cx: &mut App) {
    if !open_overlays_core(request, cx) {
        reject_unavailable_window(cx);
        return;
    }

    // `pickerActive && !hasHidden && !recording` -> `getCurrentWindow().hide()`
    // (`new-main/index.tsx:2024-2028`): the picker owns the screen; the main
    // window would otherwise float above the overlays at level 100.
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle {
        let main = cx.global::<AppWindows>().main;
        let visible = main
            .update(cx, |_, window, _| platform::window_is_visible(window))
            .unwrap_or(true);
        let windows = cx.global_mut::<AppWindows>();
        windows.main_visible_before_picker = picker_start_visibility(
            windows.main_hidden_for_picker,
            windows.main_visible_before_picker,
            visible,
        );
        windows.main_hidden_for_picker = true;
        hide_main_window(cx);
    }
}

/// The editor's record modal opening the same picker
/// (`openTargetMode` / `selectDisplayTarget` / `selectWindowTarget`,
/// `ClipsSidebar.tsx:447-501`): identical overlays, but the window that hides
/// for them is the *editor* -- `hideEditorForPicker` -- and the dismissal
/// bookkeeping runs against [`AppWindows::editor_hidden_for_picker`] instead
/// of the main window's flag, so cancelling reveals the editor and starting
/// hands the foreground to the bar.
///
/// Must be reached through `cx.defer` from anything inside an entity update,
/// same as [`open_target_overlays`].
pub fn open_editor_target_overlays(editor_path: PathBuf, request: OverlayRequest, cx: &mut App) {
    // A live recording keeps its own picker semantics; the modal's actions
    // are guarded on Idle already, so this is the belt-and-braces the Tauri
    // backend has in `set_pending_recording`.
    if RecordingSession::global(cx).read(cx).phase != Phase::Idle {
        return;
    }

    if !open_overlays_core(request, cx) {
        reject_unavailable_window(cx);
        return;
    }

    let key = editor_key(&editor_path);
    if cx.global::<AppWindows>().editor_hidden_for_picker.as_ref() != Some(&key) {
        cx.global_mut::<AppWindows>().editor_hidden_for_picker = Some(key.clone());
        hide_editor_window(&key, cx);
    }
    hide_main_window(cx);
}

pub fn open_editor_recording_main(editor_path: PathBuf, cx: &mut App) {
    let session = RecordingSession::global(cx);
    if session.read(cx).phase != Phase::Idle
        || session.read(cx).editor_recording_target().as_ref() != Some(&editor_path)
    {
        return;
    }
    let key = editor_key(&editor_path);
    if editor_window_handle(&key, cx).is_none() {
        abort_editor_recording_flow(cx);
        return;
    }
    close_target_overlays(cx);
    cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    cx.global_mut::<AppWindows>().editor_hidden_for_picker = Some(key.clone());
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, cx| {
        view.cancel_deep_link_start();
        view.show_recorder(cx);
        view.clear_target(cx);
        cx.notify();
    })
    .ok();
    hide_editor_window(&key, cx);
    show_main_window(cx);
}

fn open_overlays_core(request: OverlayRequest, cx: &mut App) -> bool {
    let pinned = request.pinned_window.as_ref().and_then(resolve_window);
    if request.mode == TargetType::Window
        && !pinned_window_resolution_matches(
            request.pinned_window.as_ref(),
            pinned.as_ref().map(|window| &window.id),
        )
    {
        tracing::warn!(window = ?request.pinned_window, "selected window could not be resolved");
        return false;
    }

    let select = TargetSelect::global(cx);
    let mode_changed = select.read(cx).mode != Some(request.mode);
    if mode_changed {
        close_overlay_windows(cx);
    }

    let display = request
        .display
        .clone()
        .or_else(|| pinned.as_ref().map(|window| window.display_id.clone()));

    select.update(cx, |select, cx| {
        select.arm(
            Some(request.mode),
            request.recording_mode,
            request.purpose,
            pinned,
            cx,
        )
    });
    sync_camera_presentation(cx);

    if request.mode == TargetType::Window
        || (request.mode == TargetType::Area && request.purpose != PickerPurpose::Screenshot)
    {
        arm_camera_park(request.mode, cx);
    }

    let displays = match &display {
        Some(id) => scap_targets::Display::from_id(id)
            .map(|display| vec![display])
            .unwrap_or_default(),
        None => scap_targets::Display::list(),
    };
    let displays = if displays.is_empty() {
        vec![scap_targets::Display::primary()]
    } else {
        displays
    };
    let wanted: Vec<DisplayId> = displays.iter().map(|display| display.id()).collect();

    // Drop overlays for displays this request no longer covers.
    let stale: Vec<_> = cx
        .global::<AppWindows>()
        .overlays
        .iter()
        .filter(|(id, _)| !wanted.contains(id))
        .map(|(id, _)| id.clone())
        .collect();
    for id in stale {
        close_overlay(&id, cx);
    }

    let focus_display = scap_targets::Display::get_containing_cursor()
        .map(|display| display.id())
        .filter(|id| wanted.contains(id))
        .or_else(|| wanted.first().cloned());

    for display in displays {
        let id = display.id();
        if cx
            .global::<AppWindows>()
            .overlays
            .iter()
            .any(|(existing, _)| existing == &id)
        {
            continue;
        }
        open_overlay(
            &display,
            select.clone(),
            Some(&id) == focus_display.as_ref(),
            cx,
        );
    }

    // `global_shortcut.register("Escape")` while the overlays are up
    // (`target_select_overlay.rs:595-617`): with the main window hidden below
    // and the overlays non-activating, a plain key handler has nothing to be
    // delivered to.
    if cx.global::<AppWindows>().overlays.is_empty() {
        disarm_target_selection(cx);
        return false;
    }
    platform::register_escape_hotkey();
    true
}

/// Close the overlays and clear the main window's armed target -- Escape, the
/// overlay's own close button, or the main window toggling the mode off.
///
/// A "cancelled" dismissal in the Tauri vocabulary, which is the kind that
/// reveals the main window again (`dismissalReveals`,
/// `new-main/index.tsx:2047-2058`).
pub fn dismiss_target_overlays(cx: &mut App) {
    cx.global_mut::<AppWindows>().countdown_focus = CountdownFocus::Automatic;
    restore_arranged_windows(cx);
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle
        && RecordingSession::global(cx)
            .read(cx)
            .editor_recording_target()
            .is_some()
    {
        abort_editor_recording_flow(cx);
        return;
    }
    close_target_overlays(cx);
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _window, cx| {
        view.cancel_deep_link_start();
        view.clear_target(cx);
    })
    .ok();

    // An editor-owned picker cancelled: clear the editor recording target and
    // reveal that editor with focus, record modal closed -- the non-
    // "editorRecording" branch of the `targetMode == null && hiddenForPicker`
    // effect (`ClipsSidebar.tsx:413-426`). The main window stays wherever it
    // was; the editor owns the foreground again.
    if let Some(editor_path) = cx
        .global_mut::<AppWindows>()
        .editor_hidden_for_picker
        .take()
    {
        RecordingSession::global(cx)
            .update(cx, |session, _| session.set_editor_recording_target(None));
        tracing::info!(path = %editor_path.display(), "editor picker dismissed");
        if let Some(handle) = editor_window_handle(&editor_path, cx) {
            handle
                .update(cx, |view, _window, cx| view.editor_picker_dismissed(cx))
                .ok();
            reveal_editor_window(&editor_path, cx);
            return;
        }
        // The editor went away under the picker; reveal the main window so
        // the app is not left with no visible window at all.
        show_main_window(cx);
        return;
    }

    let windows = cx.global_mut::<AppWindows>();
    let hidden = std::mem::take(&mut windows.main_hidden_for_picker);
    let was_visible = std::mem::take(&mut windows.main_visible_before_picker);
    let idle = RecordingSession::global(cx).read(cx).phase == Phase::Idle;
    let keep_hidden = crate::store::GeneralSettings::load().keep_main_hidden_on_cancel;
    tracing::info!(hidden, was_visible, idle, keep_hidden, "picker dismissed");
    if reveal_main_after_picker_cancel(hidden, was_visible, idle, keep_hidden) {
        show_main_window(cx);
    }
}

fn reveal_main_after_picker_cancel(
    hidden_for_picker: bool,
    was_visible: bool,
    idle: bool,
    keep_hidden: bool,
) -> bool {
    hidden_for_picker && idle && (was_visible || !keep_hidden)
}

fn picker_start_visibility(
    already_hidden_for_picker: bool,
    saved: bool,
    visible_now: bool,
) -> bool {
    if already_hidden_for_picker {
        saved
    } else {
        visible_now
    }
}

pub fn lower_target_overlays(lowered: bool, cx: &mut App) {
    let overlays: Vec<_> = cx
        .global::<AppWindows>()
        .overlays
        .iter()
        .map(|(_, handle)| *handle)
        .collect();
    let level = if lowered {
        0
    } else {
        platform::target_overlay_level()
    };
    for handle in overlays {
        let native = handle
            .update(cx, |_, window, _| platform::native_window(window))
            .ok()
            .flatten();
        if let Some(native) = native {
            platform::set_panel_level(&native, level);
        }
    }
}

/// Close the overlays and disarm the cursor probe, leaving the main window's
/// selection alone.
pub fn close_target_overlays(cx: &mut App) {
    close_overlay_windows(cx);
    disarm_target_selection(cx);
}

fn disarm_target_selection(cx: &mut App) {
    let select = TargetSelect::global(cx);
    select.update(cx, |select, cx| {
        let recording_mode = select.recording_mode;
        select.arm(None, recording_mode, PickerPurpose::Record, None, cx);
    });
    sync_camera_presentation(cx);
    settle_camera_level(cx);
}

fn area_overlay_matches(
    target: &ScreenCaptureTarget,
    candidate: &ScreenCaptureTarget,
    capture_excluded: bool,
) -> bool {
    let (
        ScreenCaptureTarget::Area { screen, bounds },
        ScreenCaptureTarget::Area {
            screen: candidate_screen,
            bounds: candidate_bounds,
        },
    ) = (target, candidate)
    else {
        return false;
    };
    capture_excluded
        && screen == candidate_screen
        && bounds.position() == candidate_bounds.position()
        && bounds.size() == candidate_bounds.size()
}

fn area_overlay_for_recording(
    target: &ScreenCaptureTarget,
    cx: &mut App,
) -> Option<WindowHandle<OverlayWindow>> {
    let ScreenCaptureTarget::Area { screen, .. } = target else {
        return None;
    };
    let handle = overlay_handle(Some(screen.clone()), cx)?;
    let (candidate, capture_excluded) = handle
        .update(cx, |view, window, cx| {
            let candidate = view.target(cx)?;
            #[cfg(target_os = "macos")]
            let capture_excluded = platform::window_is_visible(window)
                && platform::window_number(window).is_some_and(|number| number > 0);
            #[cfg(windows)]
            let capture_excluded = platform::window_is_visible(window)
                .then(|| platform::native_window(window))
                .flatten();
            Some((candidate, capture_excluded))
        })
        .ok()
        .flatten()?;
    #[cfg(windows)]
    let capture_excluded = capture_excluded.is_some_and(|native| {
        platform::set_window_capture_hidden(&native, true);
        platform::window_capture_hidden(&native)
    });
    area_overlay_matches(target, &candidate, capture_excluded).then_some(handle)
}

fn close_other_overlays(retained: WindowHandle<OverlayWindow>, cx: &mut App) {
    let closing: Vec<_> = cx
        .global::<AppWindows>()
        .overlays
        .iter()
        .filter(|(_, handle)| *handle != retained)
        .map(|(display, _)| display.clone())
        .collect();
    for display in closing {
        close_overlay(&display, cx);
    }
}

fn retain_recording_area(
    target: &ScreenCaptureTarget,
    cx: &mut App,
) -> Option<WindowHandle<OverlayWindow>> {
    let Some(handle) = area_overlay_for_recording(target, cx) else {
        close_target_overlays(cx);
        return None;
    };
    let committed = handle
        .update(cx, |view, _, cx| {
            view.is_recording_area() || view.commit_area_for_recording(cx)
        })
        .unwrap_or(false);
    if !committed {
        close_target_overlays(cx);
        return None;
    }
    release_camera_park(cx);
    close_other_overlays(handle, cx);
    platform::unregister_escape_hotkey();
    disarm_target_selection(cx);
    Some(handle)
}

fn make_recording_area_passive(handle: WindowHandle<OverlayWindow>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let native = cx.update(|cx| {
            if RecordingSession::global(cx).read(cx).phase == Phase::Idle
                || !cx
                    .global::<AppWindows>()
                    .overlays
                    .iter()
                    .any(|(_, current)| *current == handle)
            {
                return None;
            }
            Some(
                handle
                    .update(cx, |view, window, _| {
                        view.is_recording_area()
                            .then(|| platform::native_window(window))
                            .flatten()
                    })
                    .ok()
                    .flatten(),
            )
        });
        let Some(native) = native else {
            return;
        };
        let passive = native.is_some_and(|native| {
            let passive = platform::set_window_click_through(&native, true);
            if passive {
                platform::set_panel_level(&native, platform::recording_area_level());
            }
            passive
        });
        if !passive {
            tracing::warn!("recording area click-through failed; removing the outline");
            cx.update(|cx| {
                let display = cx
                    .global::<AppWindows>()
                    .overlays
                    .iter()
                    .find(|(_, current)| *current == handle)
                    .map(|(display, _)| display.clone());
                if let Some(display) = display {
                    close_overlay(&display, cx);
                }
            });
        }
    })
    .detach();
}

/// Repaint every overlay. The cursor probe runs while none of them is the
/// active window, and an inactive window only repaints when told to.
pub fn refresh_target_overlays(cx: &mut App) {
    let handles: Vec<_> = cx
        .global::<AppWindows>()
        .overlays
        .iter()
        .map(|(_, handle)| *handle)
        .collect();
    for handle in handles {
        handle
            .update(cx, |_, window, cx| {
                cx.notify();
                window.refresh();
            })
            .ok();
    }
}

/// The overlays' native window numbers, for capture exclusion.
fn overlay_window_ids(cx: &mut App) -> Vec<scap_targets::WindowId> {
    let handles: Vec<_> = cx
        .global::<AppWindows>()
        .overlays
        .iter()
        .map(|(_, handle)| *handle)
        .collect();
    handles
        .into_iter()
        .filter_map(|handle| {
            handle
                .update(cx, |_, window, _| platform::window_number(window))
                .ok()
                .flatten()
        })
        .filter_map(|number| number.to_string().parse().ok())
        .collect()
}

fn restore_arranged_windows(cx: &mut App) {
    let arranged = TargetSelect::global(cx).update(cx, |select, _| select.take_arranged());
    crate::foreign_window::put_back_all(arranged, cx.background_executor());
}

pub(crate) fn restore_arranged_windows_if_idle(cx: &mut App) {
    if RecordingSession::global(cx).read(cx).phase == Phase::Idle {
        restore_arranged_windows(cx);
    }
}

fn keep_arranged_windows(cx: &mut App) {
    TargetSelect::global(cx).update(cx, |select, _| {
        select.take_arranged();
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterRecording {
    OpenEditor,
    StayHidden,
    ShowLibrary,
    ShowMain,
    ShowCard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RecordingFinish {
    copy_instant: bool,
    next: AfterRecording,
}

fn recording_finish(
    studio: Option<crate::store::PostStudioBehaviour>,
    instant: Option<crate::store::PostInstantBehaviour>,
    deleted: Option<crate::store::PostDeletionBehaviour>,
) -> RecordingFinish {
    use crate::store::{PostDeletionBehaviour, PostInstantBehaviour, PostStudioBehaviour};
    let copy_instant = instant.is_some_and(|instant| instant.finish().copy_file);
    let next = match (studio, instant) {
        (Some(PostStudioBehaviour::OpenEditor), _) => AfterRecording::OpenEditor,
        (Some(PostStudioBehaviour::ShowCard), _) | (None, Some(PostInstantBehaviour::ShowCard)) => {
            AfterRecording::ShowCard
        }
        (Some(PostStudioBehaviour::DoNothing), _) => AfterRecording::StayHidden,
        (None, None) if deleted == Some(PostDeletionBehaviour::DoNothing) => {
            AfterRecording::StayHidden
        }
        (Some(PostStudioBehaviour::ShowOverlay), _) | (None, None) => AfterRecording::ShowMain,
        (None, Some(instant)) if instant.keeps_main_window_hidden() => AfterRecording::StayHidden,
        (None, Some(_)) => AfterRecording::ShowLibrary,
    };
    RecordingFinish { copy_instant, next }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrangedWindowsStep {
    Keep,
    Restore,
}

fn arranged_windows_step(last: Phase, phase: Phase) -> Option<ArrangedWindowsStep> {
    match (last, phase) {
        (Phase::Recording { .. }, Phase::Recording { .. }) => None,
        (_, Phase::Recording { .. }) => Some(ArrangedWindowsStep::Keep),
        (Phase::Idle, Phase::Idle) => None,
        (_, Phase::Idle) => Some(ArrangedWindowsStep::Restore),
        _ => None,
    }
}

const ARRANGE_SETTLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

pub fn start_recording_from_overlay(target: ScreenCaptureTarget, cx: &mut App) {
    if !TargetSelect::global(cx).read(cx).has_arranged() {
        start_recording_from_overlay_now(target, cx);
        return;
    }
    let overlays = overlay_handles(cx);
    let settled = crate::foreign_window::in_order(|| ());
    cx.spawn(async move |cx| {
        let limit = cx.background_executor().timer(ARRANGE_SETTLE_LIMIT);
        let settled = matches!(
            futures_util::future::select(std::pin::pin!(settled), std::pin::pin!(limit)).await,
            futures_util::future::Either::Left(_)
        );
        cx.update(|cx| {
            let current = overlay_handles(cx);
            if current.is_empty() || current != overlays {
                return;
            }
            if !settled {
                tracing::warn!("a picked window is still moving; recording not started");
                dismiss_target_overlays(cx);
                show_main_window(cx);
                RecordingSession::global(cx).update(cx, |session, cx| {
                    session.error =
                        Some(t!("The window is still being resized. Try starting again.").into());
                    cx.notify();
                });
                return;
            }
            start_recording_from_overlay_now(target, cx);
        });
    })
    .detach();
}

fn overlay_handles(cx: &App) -> Vec<gpui::AnyWindowHandle> {
    cx.global::<AppWindows>()
        .overlays
        .iter()
        .map(|(_, handle)| (*handle).into())
        .collect()
}

fn start_recording_from_overlay_now(target: ScreenCaptureTarget, cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    if RecordingSession::global(cx).read(cx).phase != Phase::Idle
        || main
            .update(cx, |view, _, _| view.is_preparing_recording())
            .unwrap_or(true)
    {
        return;
    }
    // Collected before the windows go away: the capture starts a beat after
    // this, and an overlay that has not finished closing must not end up in
    // the recording.
    let app_active = cx.active_window().is_some();
    let focus = &mut cx.global_mut::<AppWindows>().countdown_focus;
    *focus = CountdownFocus::Automatic;
    focus.remember_app_focus(app_active);
    let excluded = overlay_window_ids(cx);
    let area = matches!(&target, ScreenCaptureTarget::Area { .. });
    let retained = if area {
        area_overlay_for_recording(&target, cx).filter(|handle| {
            handle
                .update(cx, |view, _, cx| view.commit_area_for_recording(cx))
                .unwrap_or(false)
        })
    } else {
        None
    };
    let retained_area = retained.is_some();
    match retained {
        Some(handle) => close_other_overlays(handle, cx),
        None if area && cfg!(target_os = "macos") => {
            dismiss_target_overlays(cx);
            RecordingSession::global(cx).update(cx, |session, cx| {
                session.error = Some(
                    t!("The selected area changed or is no longer available. Select it again.")
                        .into(),
                );
                cx.notify();
            });
            return;
        }
        None => {
            release_camera_park(cx);
            close_target_overlays(cx);
        }
    }

    let preparing = main
        .update(cx, |view, window, cx| {
            view.start_recording_with_target(target, excluded, window, cx);
            view.is_preparing_recording()
        })
        .unwrap_or(false);
    if !preparing && RecordingSession::global(cx).read(cx).phase == Phase::Idle {
        dismiss_target_overlays(cx);
    } else if !retained_area {
        cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
        cx.global_mut::<AppWindows>().editor_hidden_for_picker = None;
    }
}

pub fn release_other_area_locks(display: &DisplayId, cx: &mut App) {
    let overlays = cx.global::<AppWindows>().overlays.clone();
    for (id, overlay) in overlays {
        if &id != display {
            overlay
                .update(cx, |view, _, cx| view.release_area_lock(cx))
                .ok();
        }
    }
}

/// Seed an area selection on the overlay for a display (harness path -- the
/// real one is a mouse drag, and unprivileged synthetic drags are dropped).
pub fn seed_area_selection(display: Option<DisplayId>, crop: AreaRect, cx: &mut App) -> bool {
    let Some(handle) = overlay_handle(display, cx) else {
        return false;
    };
    handle
        .update(cx, |view, _window, cx| view.set_crop(crop, cx))
        .is_ok()
}

/// Drive an overlay's Start button (harness path).
pub fn start_from_overlay(display: Option<DisplayId>, cx: &mut App) -> bool {
    let Some(handle) = overlay_handle(display, cx) else {
        return false;
    };
    handle
        .update(cx, |view, window, cx| view.start_recording(window, cx))
        .is_ok()
}

fn overlay_handle(display: Option<DisplayId>, cx: &App) -> Option<WindowHandle<OverlayWindow>> {
    let overlays = &cx.global::<AppWindows>().overlays;
    match display {
        Some(id) => overlays
            .iter()
            .find(|(existing, _)| existing == &id)
            .map(|(_, handle)| *handle),
        None => overlays.first().map(|(_, handle)| *handle),
    }
}

fn open_overlay(
    display: &scap_targets::Display,
    select: Entity<TargetSelect>,
    focus: bool,
    cx: &mut App,
) {
    let Some(bounds) = display.raw_handle().logical_bounds() else {
        tracing::error!("display has no logical bounds; overlay not opened");
        return;
    };
    let width = bounds.size().width();
    let height = bounds.size().height();
    #[cfg(target_os = "windows")]
    let origin = point(
        px(bounds.position().x() as f32),
        px(bounds.position().y() as f32),
    );
    #[cfg(not(target_os = "windows"))]
    let origin = point(px(0.), px(0.));
    let window_bounds = WindowBounds::Windowed(Bounds {
        origin,
        size: size(px(width as f32), px(height as f32)),
    });

    let handle = cx.open_window(
        WindowOptions {
            // The origin is corrected right after opening -- gpui's own
            // window-origin math cannot express "cover this display" (see
            // `platform::set_window_frame_cg`). The size is honoured, and it is
            // the size the renderer is built for.
            window_bounds: Some(window_bounds),
            #[cfg(target_os = "windows")]
            display_id: gpui_display_id(Some(display), cx),
            titlebar: None,
            // `NSWindowStyleMaskNonActivatingPanel` in windows.rs: the overlay
            // takes clicks without activating the app over the one being
            // recorded.
            kind: WindowKind::PopUp,
            focus: false,
            // Shown once it has been moved onto its display, so it never
            // paints a frame in the wrong place.
            show: false,
            is_resizable: false,
            is_minimizable: false,
            #[cfg(target_os = "macos")]
            app_owns_titlebar_drag: true,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        {
            let display = *display;
            move |window, cx| cx.new(|cx| OverlayWindow::new(&display, select, window, cx))
        },
    );

    match handle {
        Ok(handle) => {
            cx.global_mut::<AppWindows>()
                .overlays
                .push((display.id(), handle));
            // Only *read* the native handle while the App is borrowed; the
            // AppKit calls that move, raise and show the panel synchronously
            // re-enter gpui's own window callbacks, so they run from a fresh
            // runloop turn where nothing is borrowed (see
            // `platform::place_overlay_panel`).
            let native = handle
                .update(cx, |_, window, _| platform::native_window(window))
                .ok()
                .flatten();
            let (x, y) = (bounds.position().x(), bounds.position().y());
            cx.spawn(async move |cx| {
                if !cx.update(|cx| {
                    cx.global::<AppWindows>()
                        .overlays
                        .iter()
                        .any(|(_, current)| *current == handle)
                }) {
                    return;
                }
                if let Some(native) = &native {
                    platform::place_overlay_panel(
                        native,
                        x,
                        y,
                        width,
                        height,
                        platform::target_overlay_level(),
                    );
                }
                handle
                    .update(cx, |view, window, cx| {
                        // Restart the macOS 26 display link now that the
                        // window is visible (the unit-3 finding).
                        platform::kick_display_link(window);
                        if focus {
                            // Escape is a key handler on the overlay here
                            // rather than the Tauri app's global shortcut, so
                            // one overlay has to hold focus for it to arrive.
                            let focus_handle = view.focus_handle();
                            window.focus(&focus_handle, cx);
                            #[cfg(target_os = "windows")]
                            window.activate_window();
                        }
                        window.refresh();
                    })
                    .ok();
                if let Some((camera, level)) =
                    cx.update(|cx| Some((visible_camera_frame(cx)?, camera_level(cx))))
                    && let Err(error) = camera.raise(level)
                {
                    tracing::warn!(%error, "could not raise the camera above the target picker");
                }
            })
            .detach();
        }
        Err(error) => tracing::error!("target select overlay failed to open: {error:#}"),
    }
}

fn close_overlay(id: &DisplayId, cx: &mut App) {
    let overlays = &mut cx.global_mut::<AppWindows>().overlays;
    let Some(index) = overlays.iter().position(|(existing, _)| existing == id) else {
        return;
    };
    let (_, handle) = overlays.remove(index);
    handle
        .update(cx, |_, window, _| window.remove_window())
        .ok();
}

fn close_overlay_windows(cx: &mut App) {
    // The Tauri unregister lives next to the close for the same reason: a
    // global Escape may only be swallowed while a picker is actually up.
    platform::unregister_escape_hotkey();
    // The window-variant overlay's `onCleanup`: the camera bubble goes back
    // where the picker found it, unless the pick was committed first.
    revert_camera_park(cx);
    let overlays = std::mem::take(&mut cx.global_mut::<AppWindows>().overlays);
    for (_, handle) in overlays {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
}

// -- Our own windows, for capture exclusion and content protection ----------
//
// Window recording on macOS is *display* capture cropped to the target
// window's bounds, with `excluded_windows` removed from the `SCContentFilter`:
// anything overlapping the recorded window is in the frame unless it is
// excluded by id or content-protected. The Tauri app keeps Cap's own windows
// out with two mechanisms, ported below -- ids into the filter
// (`window_exclusion::append_matching_webview_window_ids`) and
// `NSWindowSharingType.None` on the windows themselves
// (`windows::apply_content_protection`).

/// `CapWindowId::title()` (`src-tauri/src/windows.rs:1030-1046`) for the
/// windows this app owns.
///
/// The exclusion rules the user edits in Settings match on *window titles*, and
/// gpui windows are created with `titlebar: None` and never get an `NSWindow`
/// title at all -- so a `CGWindowList` walk (`resolve_excluded_window_ids`)
/// cannot see one of our windows by name, and the rules could never match them.
/// The Tauri app has the same gap and closes it the same way: it never asks the
/// window list about its own windows, it asks `CapWindowId::title()` and takes
/// the `NSWindow.windowNumber()` directly (`window_exclusion.rs:120-193`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnWindow {
    Main,
    Settings,
    Controls,
    Camera,
    ModeSelect,
    Teleprompter,
    TargetSelect,
    Editor,
    ScreenshotEditor,
    Onboarding,
}

impl OwnWindow {
    /// Every kind [`own_windows`] can produce. `CapWindowId`'s other variants
    /// (`WindowCaptureOccluder`, `CaptureArea`, `RecordingsOverlay`, `Upgrade`,
    /// `Debug`) have no counterpart in this app; their default rules are still
    /// honoured for *other* processes by `resolve_excluded_window_ids`.
    pub const ALL: [Self; 10] = [
        Self::Main,
        Self::Settings,
        Self::Controls,
        Self::Camera,
        Self::ModeSelect,
        Self::Teleprompter,
        Self::TargetSelect,
        Self::Editor,
        Self::ScreenshotEditor,
        Self::Onboarding,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Main => app_name!(),
            Self::Settings => concat!(app_name!(), " Settings"),
            Self::Controls => concat!(app_name!(), " Recording Controls"),
            Self::Camera => concat!(app_name!(), " Camera"),
            Self::ModeSelect => concat!(app_name!(), " Mode Selection"),
            Self::Teleprompter => concat!(app_name!(), " Teleprompter"),
            Self::TargetSelect => concat!(app_name!(), " Target Select"),
            Self::Editor => concat!(app_name!(), " Editor"),
            Self::ScreenshotEditor => concat!(app_name!(), " Screenshot Editor"),
            Self::Onboarding => concat!("Welcome to ", app_name!()),
        }
    }
}

/// The rule list a recording matches our own windows against
/// (`src-tauri/src/recording.rs:1879-1904`): the configured -- or default --
/// exclusions, minus the camera rule in Instant mode (`filter_for_instant_mode`,
/// `window_exclusion.rs:104-111`: instant has no compositing step, so the
/// bubble belongs in the picture), plus a teleprompter rule that is always
/// present whatever the settings say.
fn own_window_exclusion_rules(
    configured: Vec<crate::store::WindowExclusion>,
    mode: RecordingMode,
) -> Vec<crate::store::WindowExclusion> {
    let mut rules = configured;
    if mode == RecordingMode::Instant {
        rules.retain(|rule| rule.window_title.as_deref() != Some(OwnWindow::Camera.title()));
    }
    let teleprompter = crate::store::WindowExclusion {
        bundle_identifier: None,
        owner_name: None,
        window_title: Some(OwnWindow::Teleprompter.title().to_string()),
    };
    if !rules.contains(&teleprompter) {
        rules.push(teleprompter);
    }
    rules
}

/// `matches_window_title` (`window_exclusion.rs:175-181`): `WindowExclusion::
/// matches` with only a title to offer, so a bundle-id rule or an owner-name
/// rule cannot match one of our windows -- exactly the Tauri behaviour, since
/// it feeds the same `None, None, Some(title)`.
fn matches_own_title(rules: &[crate::store::WindowExclusion], title: &str) -> bool {
    rules
        .iter()
        .any(|rule| rule.matches(None, None, Some(title)))
}

/// Which of our own windows a rule list covers.
fn excluded_own_windows(rules: &[crate::store::WindowExclusion]) -> Vec<OwnWindow> {
    OwnWindow::ALL
        .into_iter()
        .filter(|kind| matches_own_title(rules, kind.title()))
        .collect()
}

fn content_protection_targets(rules: &[crate::store::WindowExclusion]) -> Vec<OwnWindow> {
    excluded_own_windows(rules)
        .into_iter()
        .filter(|kind| *kind != OwnWindow::Camera)
        // SCK excludes the controls by window ID. NSWindowSharingNone also hides
        // them from Screen Sharing, leaving remote users without recording controls.
        .filter(|kind| !cfg!(target_os = "macos") || *kind != OwnWindow::Controls)
        .collect()
}

/// `window.set_content_protected(matches!(inputs.mode, RecordingMode::Studio))`
/// on the camera window at `recording.rs:1617-1624` -- the one window whose
/// protection is decided by the mode and not by the rules.
fn camera_content_protected(mode: RecordingMode) -> bool {
    mode == RecordingMode::Studio
}

/// One of our windows, with everything the two mechanisms need: the canonical
/// title's kind, the `CGWindowID` to exclude, whether it is on screen, and a
/// retained `NSWindow` for the sharing-type flip.
struct OwnWindowHandle {
    kind: OwnWindow,
    number: Option<isize>,
    visible: bool,
    native: Option<platform::NativeWindow>,
}

fn probe_own_window<V: 'static + gpui::Render>(
    kind: OwnWindow,
    handle: WindowHandle<V>,
    cx: &mut App,
) -> Option<OwnWindowHandle> {
    handle
        .update(cx, |_, window, _| OwnWindowHandle {
            kind,
            number: platform::window_number(window),
            visible: platform::window_is_visible(window),
            native: platform::native_window(window),
        })
        .ok()
}

/// Every window this app owns -- `app.webview_windows()` in both Tauri
/// mechanisms.
///
/// The destructure is deliberate: a new `AppWindows` field stops compiling here
/// until it is either walked or explicitly skipped, which is what keeps the
/// canonical-title table exhaustive as windows are added.
fn own_windows(cx: &mut App) -> Vec<OwnWindowHandle> {
    let AppWindows {
        main,
        library: _,
        controls,
        countdown: _,
        countdown_focus: _,
        camera,
        settings,
        onboarding,
        onboarding_again: _,
        mode_select,
        teleprompter,
        overlays,
        editors,
        deleting_editors: _,
        preparing_cleanup: _,
        screenshot_editors,
        main_hidden_for_picker: _,
        main_visible_before_picker: _,
        main_closed_by_user: _,
        editor_hidden_for_picker: _,
        camera_park: _,
    } = cx.global::<AppWindows>();
    let main = *main;
    let controls = *controls;
    let camera = *camera;
    let settings = *settings;
    let onboarding = *onboarding;
    let mode_select = *mode_select;
    let teleprompter = *teleprompter;
    let overlays: Vec<_> = overlays.iter().map(|(_, handle)| *handle).collect();
    let editors: Vec<_> = editors.iter().map(|(_, handle)| *handle).collect();
    let screenshot_editors: Vec<_> = screenshot_editors
        .iter()
        .map(|(_, handle)| *handle)
        .collect();

    let mut windows = Vec::new();
    windows.extend(probe_own_window(OwnWindow::Main, main, cx));
    windows.extend(controls.and_then(|handle| probe_own_window(OwnWindow::Controls, handle, cx)));
    windows.extend(camera.and_then(|handle| probe_own_window(OwnWindow::Camera, handle, cx)));
    windows.extend(settings.and_then(|handle| probe_own_window(OwnWindow::Settings, handle, cx)));
    windows
        .extend(onboarding.and_then(|handle| probe_own_window(OwnWindow::Onboarding, handle, cx)));
    windows
        .extend(mode_select.and_then(|handle| probe_own_window(OwnWindow::ModeSelect, handle, cx)));
    windows.extend(
        teleprompter.and_then(|handle| probe_own_window(OwnWindow::Teleprompter, handle, cx)),
    );
    for handle in overlays {
        windows.extend(probe_own_window(OwnWindow::TargetSelect, handle, cx));
    }
    for handle in editors {
        windows.extend(probe_own_window(OwnWindow::Editor, handle, cx));
    }
    for handle in screenshot_editors {
        windows.extend(probe_own_window(OwnWindow::ScreenshotEditor, handle, cx));
    }
    windows
}

/// `append_matching_webview_window_ids` (`window_exclusion.rs:120-193`), step
/// for step: our own windows whose canonical title a rule covers, by native
/// window number, the ones `CGWindowList` cannot see skipped (an id the capture
/// filter would not recognise anyway) and duplicates dropped.
fn append_own_excluded_window_ids(
    excluded: &mut Vec<scap_targets::WindowId>,
    windows: &[OwnWindowHandle],
    rules: &[crate::store::WindowExclusion],
) {
    for window in windows {
        let title = window.kind.title();
        if !matches_own_title(rules, title) {
            continue;
        }
        let Some(number) = window.number else {
            tracing::warn!(title, "excluded FrameEver window has no native window id");
            continue;
        };
        let Ok(id) = number.to_string().parse::<scap_targets::WindowId>() else {
            tracing::warn!(
                title,
                number,
                "excluded FrameEver window has no usable window id"
            );
            continue;
        };
        // `Window::from_id(&native_id).is_none()` (`:144-166`): a window that is
        // not in the window list has nothing for the content filter to exclude.
        // Loud when the window believes it is on screen, quiet when it is
        // merely hidden -- the same two log levels. Windows never lists this
        // process's own windows; display affinity excludes them instead.
        if scap_targets::Window::from_id(&id).is_none() {
            if window.visible && !cfg!(windows) {
                tracing::warn!(
                    title,
                    number,
                    "excluded FrameEver window is not visible to CGWindowList"
                );
            } else {
                tracing::debug!(title, number, "skipping a hidden excluded FrameEver window");
            }
            continue;
        }
        if excluded.contains(&id) {
            tracing::debug!(
                title,
                number,
                "excluded FrameEver window id already resolved"
            );
            continue;
        }
        tracing::info!(
            title,
            number,
            "excluding a FrameEver window from the capture"
        );
        excluded.push(id);
    }
}

/// `set_content_protected(..)` on a batch of our windows.
///
/// AppKit mutations re-enter gpui's own window callbacks, so the sharing-type
/// flips run from a spawned task on the retained handles -- the
/// [`platform::place_overlay_panel`] rule that
/// [`set_teleprompter_content_protection`] already follows.
fn apply_content_protection(
    windows: Vec<OwnWindowHandle>,
    hidden_for: impl Fn(OwnWindow) -> bool,
    cx: &mut App,
) {
    let work: Vec<_> = windows
        .into_iter()
        .filter_map(|window| {
            let hidden = hidden_for(window.kind);
            Some((window.kind, window.native?, hidden))
        })
        .collect();
    if work.is_empty() {
        return;
    }
    cx.spawn(async move |_| {
        for (kind, native, hidden) in &work {
            let sharing = platform::set_window_capture_hidden(native, *hidden);
            tracing::info!(?kind, hidden, sharing, "content protection");
        }
        // The sharing-type flips are one of the operations that provoke the
        // macOS 26 style-mask mutation on the main window (native buttons
        // materialize over the hand-drawn lights), and on the recording-end
        // path they race `show_main_window`'s own heal -- so heal again after
        // the flips, in the same task, where the ordering is certain.
        if let Some((_, native, _)) = work.iter().find(|(kind, _, _)| *kind == OwnWindow::Main) {
            platform::restore_borderless_style(native);
        }
    })
    .detach();
}

/// `apply_content_protection(&app, false)` in `clear_recording_state`
/// (`src-tauri/src/lib.rs:896-912`): every window back to
/// `NSWindowSharingType.ReadOnly` when the recording ends, the camera included
/// (that loop only ever *clears* the camera, `windows.rs:3393-3398`).
///
/// A permanently protected window is invisible on capture-based displays, which
/// is why the protection is scoped to a live recording in the first place.
/// Idempotent: a second call re-writes the same sharing type, so the overlap
/// with [`set_teleprompter_content_protection`] and
/// [`set_editor_content_protection`] is harmless.
pub fn restore_content_protection(cx: &mut App) {
    let windows = own_windows(cx);
    let teleprompter_hidden = teleprompter_hides_from_sharing(cx);
    apply_content_protection(
        windows,
        move |kind| kind == OwnWindow::Teleprompter && teleprompter_hidden,
        cx,
    );
}

/// The whole start flow: bar up (in its Starting state), main window hidden,
/// engine started with the bar excluded from capture.
pub fn begin_recording(mut config: StartConfig, cx: &mut App) {
    let session = RecordingSession::global(cx);
    if session.read(cx).phase != Phase::Idle {
        return;
    }
    if session.read(cx).editor_recording_target().is_some() {
        config.mode = RecordingMode::Studio;
    }
    begin_recording_after_preflight(config, cx);
}

fn begin_recording_after_preflight(config: StartConfig, cx: &mut App) {
    let session = RecordingSession::global(cx);
    if session.read(cx).phase != Phase::Idle {
        return;
    }

    // `start_recording`'s first act (`src-tauri/src/recording.rs:1492-1494`):
    // an armed editor recording target forces Studio, whatever mode the main
    // window is in -- the finished capture has to append as an editable clip.
    let mut config = config;
    let editor_target = session.read(cx).editor_recording_target();
    if editor_target.is_some() {
        config.mode = RecordingMode::Studio;
    }
    // `recording.rs:1775-1780`: the target editor gets content protection for
    // the recording's duration (it is hidden-for-picker already, but a dock
    // click can bring it back mid-capture, and a protected window stays out of
    // the frame when it does). The Tauri arm also `minimize()`s it; here the
    // picker's hide already took it off screen, and the finish path's reveal
    // is the same un-hiding either way.
    if let Some(editor_path) = &editor_target {
        set_editor_content_protection(editor_path, true, cx);
    }

    let app_active = cx.active_window().is_some();
    cx.global_mut::<AppWindows>()
        .countdown_focus
        .remember_app_focus(app_active);
    let mut excluded: Vec<scap_targets::WindowId> = config.excluded_windows.clone();
    let controls_id = match open_controls(&config, session.clone(), cx) {
        Ok(id) => id,
        Err(error) => {
            tracing::error!(error = %error, "recording controls preparation failed; recording was not started");
            close_controls(&session, cx);
            restore_content_protection(cx);
            dismiss_target_overlays(cx);
            session.update(cx, |session, cx| {
                session.error = Some(t!("Couldn't open recording controls. Recording hasn't started. Try again, or export logs from Settings.").to_owned());
                cx.notify();
            });
            show_main_window(cx);
            return;
        }
    };
    excluded.push(controls_id);
    // The camera bubble is excluded from studio captures (the camera is its own
    // track, composited in the editor) but *included* in instant captures --
    // `filter_for_instant_mode` in the Tauri app strips the camera exclusion
    // there because instant has no compositing step.
    if config.mode == RecordingMode::Studio
        && let Some(number) = camera_window_number(cx)
        && let Ok(id) = number.to_string().parse()
    {
        excluded.push(id);
    }
    // `recording.rs:1897-1904` adds a `teleprompter_exclusion` to every active
    // recording, in both modes -- the script is for the presenter, never for
    // the audience. The window number is the exclusion; the content protection
    // below is the second half, for captures that are not ours.
    if let Some(number) = teleprompter_window_number(cx)
        && let Ok(id) = number.to_string().parse()
    {
        tracing::info!(number, "excluding the teleprompter window from the capture");
        excluded.push(id);
    }
    set_teleprompter_content_protection(true, cx);

    for id in overlay_window_ids(cx) {
        if !excluded.contains(&id) {
            excluded.push(id);
        }
    }
    #[cfg(windows)]
    if let Some(id) = crate::tray::popup_window_id(cx)
        && !excluded.contains(&id)
    {
        excluded.push(id);
    }
    let recording_area = retain_recording_area(&config.target, cx);
    cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    cx.global_mut::<AppWindows>().editor_hidden_for_picker = None;

    // The user-configurable half. `resolve_excluded_window_ids` (in
    // `recording::start`) walks `CGWindowList` for *other* processes' windows;
    // our own carry no native title for it to match, so they are resolved from
    // the canonical-title table here -- `append_matching_webview_window_ids`
    // (`recording.rs:1905-1910`). The hard number-gates above are the same
    // defaults spelled out twice on purpose: they hold even if the user has
    // emptied the rule list.
    let rules = own_window_exclusion_rules(
        crate::store::GeneralSettings::load().excluded_windows,
        config.mode,
    );
    let own = own_windows(cx);
    append_own_excluded_window_ids(&mut excluded, &own, &rules);
    // `crate::windows::apply_content_protection(&app, true)` at
    // `recording.rs:1773`, camera at `:1617-1624`. The second half of the same
    // job: an excluded id keeps a window out of *our* capture, the sharing type
    // keeps it out of everyone else's.
    let camera_hidden = camera_content_protected(config.mode);
    let protected = content_protection_targets(&rules);
    apply_content_protection(
        own,
        move |kind| match kind {
            OwnWindow::Camera => camera_hidden,
            OwnWindow::TargetSelect => true,
            kind => protected.contains(&kind),
        },
        cx,
    );

    let bar_open = cx.global::<AppWindows>().controls.is_some();
    session.update(cx, |session, cx| {
        session.set_controls_open(bar_open, cx);
    });
    // `general_settings.main_window_recording_start_behaviour.perform(&window)`
    // at `recording.rs:1766-1771`, whose default (`Close`) is `window.hide()`
    // on macOS: the main window goes away at every recording start, whatever
    // else happened. Gating this on the bar having opened left the window in
    // the frame on any start that never got a bar.
    put_main_window_away_for_recording(cx);

    let config = StartConfig {
        excluded_windows: excluded,
        ..config
    };
    session.update(cx, |session, cx| session.start(config, cx));
    if let Some(handle) = recording_area {
        if session.read(cx).phase == Phase::Idle {
            close_target_overlays(cx);
        } else {
            make_recording_area_passive(handle, cx);
        }
    }
}

/// Open the camera preview bubble (idempotent). Placement is the Tauri
/// decision (`windows.rs:2278-2345`): the persisted position from the shared
/// store's `cameraWindowPosition` keys when it is still on the preferred
/// monitor -- the main window's, falling back to the cursor's, like
/// `CursorMonitorInfo::from_window(main)` over there -- else the default
/// bottom-right slot (see `camera_window::opening_position`).
pub fn open_camera_window(cx: &mut App) {
    if cx.global::<AppWindows>().camera.is_some() {
        return;
    }

    let state = crate::store::load().camera_window.unwrap_or_default();
    let (width, height) = camera_window::opening_window_size(&state, cx);

    let main = cx.global::<AppWindows>().main;
    let display = main
        .update(cx, |_, window, _| window.bounds())
        .ok()
        .and_then(|bounds| {
            camera_window::display_for_point(
                f64::from(f32::from(bounds.origin.x + bounds.size.width / 2.)),
                f64::from(f32::from(bounds.origin.y + bounds.size.height / 2.)),
            )
        })
        .or_else(scap_targets::Display::get_containing_cursor)
        .unwrap_or_else(scap_targets::Display::primary);
    let (x, y) = camera_window::opening_position(&display, (width, height));
    let display_id = gpui_display_id(Some(&display), cx);

    let inline = camera_preview_is_inline(cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(x), px(y)),
                size: size(px(width), px(height)),
            })),
            display_id,
            titlebar: None,
            // Non-activating panel, same as the bar: the bubble is clickable
            // without stealing focus from what is being recorded.
            kind: WindowKind::PopUp,
            focus: false,
            show: !inline,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| CameraWindow::new(window, cx)),
    );

    match handle {
        Ok(handle) => {
            cx.global_mut::<AppWindows>().camera = Some(handle);
            let native = handle
                .update(cx, |_, window, _| {
                    platform::apply_panel_behavior(
                        window,
                        platform::PanelBehavior {
                            // `set_level(max_level)` in windows.rs -- the same
                            // `CGWindowLevelForKey(10)` the bar uses.
                            level: platform::recording_controls_level(),
                            join_all_spaces: true,
                            // `.shadow(false)` in the Tauri builder; the shape
                            // container draws its own look.
                            shadow: false,
                        },
                    );
                    #[cfg(not(target_os = "macos"))]
                    if !inline {
                        platform::show_window_without_focus(window);
                    }
                    platform::native_window(window)
                })
                .ok()
                .flatten();
            remove_popup_window_chrome(native, cx);
            #[cfg(target_os = "macos")]
            update_camera_presentation(!inline, cx);
            #[cfg(not(target_os = "macos"))]
            sync_camera_presentation(cx);
            sync_opened_camera_with_picker(cx);
            refresh_target_overlays(cx);
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                if let Some((camera, level)) =
                    cx.update(|cx| Some((visible_camera_frame(cx)?, camera_level(cx))))
                    && let Err(error) = camera.raise(level)
                {
                    tracing::warn!(%error, "could not raise the camera above the target picker");
                }
            })
            .detach();
        }
        Err(error) => tracing::error!("camera window failed to open: {error:#}"),
    }
}

pub fn close_camera_window(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<AppWindows>().camera.take() {
        #[cfg(not(target_os = "macos"))]
        if let Some(previous) = handle
            .update(cx, |view, _, cx| view.preview_image(cx))
            .ok()
            .flatten()
        {
            evict_overlay_camera_image(previous, cx);
        }
        let park = &mut cx.global_mut::<AppWindows>().camera_park;
        park.invalidate_pending();
        park.original = None;
        park.last_window = None;
        park.last_area = None;
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
        refresh_target_overlays(cx);
    }
}

fn camera_preview_is_inline(cx: &App) -> bool {
    TargetSelect::global(cx).read(cx).mode == Some(TargetType::CameraOnly)
}

pub fn camera_preview_entity(cx: &mut App) -> Option<Entity<CameraWindow>> {
    cx.global::<AppWindows>()
        .camera?
        .update(cx, |_, _, cx| cx.entity())
        .ok()
}

fn sync_camera_presentation(cx: &mut App) {
    update_camera_presentation(false, cx);
}

fn update_camera_presentation(force: bool, cx: &mut App) {
    let Some(handle) = cx.global::<AppWindows>().camera else {
        return;
    };
    let inline = camera_preview_is_inline(cx);
    let changed = handle
        .update(cx, |view, window, cx| {
            let changed = view.is_inline() != inline;
            view.set_inline(inline, window, cx);
            changed
        })
        .unwrap_or(false);
    if !changed && !force {
        return;
    }
    cx.spawn(async move |cx| {
        let native = cx.update(|cx| {
            if cx.global::<AppWindows>().camera != Some(handle)
                || camera_preview_is_inline(cx) != inline
            {
                return None;
            }
            handle
                .update(cx, |_, window, _| {
                    #[cfg(target_os = "windows")]
                    if !inline {
                        platform::show_window_without_focus(window);
                        return None;
                    }
                    platform::native_window(window)
                })
                .ok()
                .flatten()
        });
        if let Some(native) = native {
            if inline {
                platform::hide_native(&native);
            } else {
                platform::order_front_native(&native);
            }
        }
    })
    .detach();
}

const CAMERA_PARK_PADDING: f32 = 16.;

struct CameraFrame {
    native: CameraNativeFrame,
    snapshot: CameraSnapshot,
    visible: bool,
}

enum CameraNativeFrame {
    #[cfg(target_os = "macos")]
    Mac {
        native: platform::NativeWindow,
        frame: (f64, f64, f64, f64),
    },
    #[cfg(target_os = "windows")]
    Windows(platform::NativeWindow),
}

#[cfg(target_os = "macos")]
fn camera_native_frame(window: &gpui::Window) -> Option<(CameraNativeFrame, AreaRect)> {
    let native = platform::native_window(window)?;
    let frame = platform::window_frame(&native);
    let origin = window.bounds().origin;
    Some((
        CameraNativeFrame::Mac { native, frame },
        AreaRect {
            x: f32::from(origin.x),
            y: f32::from(origin.y),
            width: frame.2 as f32,
            height: frame.3 as f32,
        },
    ))
}

#[cfg(target_os = "windows")]
fn camera_native_frame(window: &gpui::Window) -> Option<(CameraNativeFrame, AreaRect)> {
    let native = platform::native_window(window)?;
    let (x, y, width, height) = platform::window_logical_frame(&native);
    Some((
        CameraNativeFrame::Windows(native),
        AreaRect {
            x: x as f32,
            y: y as f32,
            width: width as f32,
            height: height as f32,
        },
    ))
}

fn camera_frame(cx: &mut App) -> Option<CameraFrame> {
    let handle = cx.global::<AppWindows>().camera?;
    handle
        .update(cx, |view, window, _| {
            let (native, bounds) = camera_native_frame(window)?;
            Some(CameraFrame {
                native,
                visible: platform::window_is_visible(window),
                snapshot: CameraSnapshot {
                    handle,
                    bounds,
                    picker_size: view.picker_size(),
                },
            })
        })
        .ok()
        .flatten()
        .filter(|camera| camera.snapshot.bounds.width > 0. && camera.snapshot.bounds.height > 0.)
}

pub(crate) fn studio_camera_snapshot(
    target: &ScreenCaptureTarget,
    cx: &mut App,
) -> Option<crate::recording::StudioCameraSnapshot> {
    let handle = cx.global::<AppWindows>().camera?;
    handle
        .update(cx, |view, window, _| view.studio_snapshot(window, target))
        .ok()
}

fn camera_level(cx: &App) -> isize {
    let picking = TargetSelect::global(cx).read(cx).mode.is_some()
        && !cx.global::<AppWindows>().overlays.is_empty();
    if picking {
        platform::target_overlay_level() + 1
    } else {
        platform::recording_controls_level()
    }
}

fn settle_camera_level(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let Some(handle) = cx.global::<AppWindows>().camera else {
        return;
    };
    cx.spawn(async move |cx| {
        let native = cx.update(|cx| {
            if cx.global::<AppWindows>().camera != Some(handle) {
                return None;
            }
            let level = camera_level(cx);
            handle
                .update(cx, |_, window, _| platform::native_window(window))
                .ok()
                .flatten()
                .map(|native| (native, level))
        });
        if let Some((native, level)) = native {
            platform::set_panel_level(&native, level);
        }
    })
    .detach();
}

fn visible_camera_frame(cx: &mut App) -> Option<CameraFrame> {
    if camera_preview_is_inline(cx) {
        return None;
    }
    camera_frame(cx).filter(|camera| camera.visible)
}

fn camera_snapshot(cx: &mut App) -> Option<CameraSnapshot> {
    let mut snapshot = camera_frame(cx)?.snapshot;
    if let Some(pending) = cx.global::<AppWindows>().camera_park.pending
        && pending.camera == snapshot.handle
    {
        snapshot.bounds = pending.bounds;
        if let CameraSizeOverride::Set(picker_size) = pending.size_override {
            snapshot.picker_size = picker_size;
        }
    }
    Some(snapshot)
}

impl CameraFrame {
    fn raise(&self, level: isize) -> anyhow::Result<()> {
        match &self.native {
            #[cfg(target_os = "macos")]
            CameraNativeFrame::Mac { native, .. } => platform::raise_panel_native(native, level),
            #[cfg(target_os = "windows")]
            CameraNativeFrame::Windows(native) => platform::raise_panel_native(native, level),
        }
        Ok(())
    }

    fn apply(self, bounds: AreaRect) -> anyhow::Result<()> {
        match self.native {
            #[cfg(target_os = "macos")]
            CameraNativeFrame::Mac { native, frame } => {
                let dx = f64::from(bounds.x - self.snapshot.bounds.x);
                let dy = f64::from(bounds.y - self.snapshot.bounds.y);
                platform::set_window_frame(
                    &native,
                    frame.0 + dx,
                    frame.1 + frame.3 - dy - f64::from(bounds.height),
                    f64::from(bounds.width),
                    f64::from(bounds.height),
                );
                if self.visible {
                    platform::order_front_native(&native);
                }
            }
            #[cfg(target_os = "windows")]
            CameraNativeFrame::Windows(native) => {
                platform::set_window_logical_frame(
                    &native,
                    f64::from(bounds.x),
                    f64::from(bounds.y),
                    f64::from(bounds.width),
                    f64::from(bounds.height),
                );
                if self.visible {
                    platform::order_front_native(&native);
                }
            }
        }
        Ok(())
    }
}

fn queue_camera_placement(placement: CameraPlacement, cx: &mut App) {
    let park = &mut cx.global_mut::<AppWindows>().camera_park;
    park.invalidate_pending();
    park.pending = Some(placement);
    let generation = park.generation;
    cx.spawn(async move |cx| {
        let camera = cx.update(|cx| {
            let windows = cx.global::<AppWindows>();
            if windows.camera_park.generation != generation
                || windows.camera != Some(placement.camera)
            {
                return None;
            }
            let Some(frame) = camera_frame(cx) else {
                let park = &mut cx.global_mut::<AppWindows>().camera_park;
                park.invalidate_pending();
                park.last_window = None;
                park.last_area = None;
                return None;
            };
            placement
                .camera
                .update(cx, |view, window, cx| {
                    view.invalidate_pending_resize();
                    if let CameraSizeOverride::Set(picker_size) = placement.size_override {
                        view.set_picker_size(picker_size, window, cx);
                    }
                })
                .ok()?;
            cx.global_mut::<AppWindows>().camera_park.pending = None;
            Some(frame)
        });
        // Native setters re-enter GPUI; no App or camera entity borrow may survive this call.
        if let Some(camera) = camera
            && let Err(error) = camera.apply(placement.bounds)
        {
            tracing::warn!(%error, "could not move the camera preview into the capture target");
            cx.update(|cx| {
                let park = &mut cx.global_mut::<AppWindows>().camera_park;
                if park.generation == generation {
                    park.last_window = None;
                    park.last_area = None;
                }
            });
        }
    })
    .detach();
}

fn arm_camera_park(mode: TargetType, cx: &mut App) {
    if cx.global::<AppWindows>().camera_park.mode == Some(mode) {
        return;
    }
    let original = (mode == TargetType::Window)
        .then(|| camera_snapshot(cx))
        .flatten();
    let park = &mut cx.global_mut::<AppWindows>().camera_park;
    let pending = park.pending;
    park.invalidate_pending();
    park.reset_selection();
    park.mode = Some(mode);
    park.original = original;
    if let Some(pending) = pending {
        queue_camera_placement(pending, cx);
    }
}

fn sync_opened_camera_with_picker(cx: &mut App) {
    let select = TargetSelect::global(cx);
    match select.read(cx).mode {
        Some(TargetType::Window) => {
            let target = select.read(cx).active_window().cloned();
            sync_camera_park(target, cx);
        }
        Some(TargetType::Area) => {
            if let Some((display, crop)) = cx.global::<AppWindows>().camera_park.area_target.clone()
            {
                sync_camera_area(display, Some(crop), cx);
            }
        }
        _ => {}
    }
}

pub fn camera_picker_epoch(cx: &App) -> u64 {
    cx.global::<AppWindows>().camera_park.epoch
}

pub fn sync_camera_park(active: Option<HoveredWindow>, cx: &mut App) {
    if !cx.has_global::<AppWindows>()
        || TargetSelect::global(cx).read(cx).mode != Some(TargetType::Window)
    {
        return;
    }
    let Some(target) = active else {
        cx.global_mut::<AppWindows>().camera_park.last_window = None;
        return;
    };
    let park = &cx.global::<AppWindows>().camera_park;
    if park.released || park.last_window.as_ref() == Some(&target.id) {
        return;
    }
    if park_camera_in_window(&target, cx) {
        cx.global_mut::<AppWindows>().camera_park.last_window = Some(target.id);
    }
}

fn camera_park_position(
    display_origin: (f32, f32),
    window: AreaRect,
    camera: (f32, f32),
) -> Option<(f32, f32)> {
    let (camera_width, camera_height) = camera;
    if camera_width + CAMERA_PARK_PADDING * 2. > window.width
        || camera_height + CAMERA_PARK_PADDING * 2. > window.height
    {
        return None;
    }
    let absolute_x = window.x + display_origin.0;
    let absolute_y = window.y + display_origin.1;
    Some((
        (absolute_x + window.width - camera_width - CAMERA_PARK_PADDING + 0.5).floor(),
        (absolute_y + window.height - camera_height - CAMERA_PARK_PADDING + 0.5).floor(),
    ))
}

fn park_camera_in_window(target: &HoveredWindow, cx: &mut App) -> bool {
    let Some(display) = scap_targets::Display::from_id(&target.display_id) else {
        return false;
    };
    let Some(display_bounds) = display.raw_handle().logical_bounds() else {
        return false;
    };
    let Some(camera) = camera_snapshot(cx) else {
        return false;
    };

    let display_origin = (
        display_bounds.position().x() as f32,
        display_bounds.position().y() as f32,
    );
    let Some((x, y)) = camera_park_position(
        display_origin,
        target.bounds,
        (camera.bounds.width, camera.bounds.height),
    ) else {
        return false;
    };

    let park = &mut cx.global_mut::<AppWindows>().camera_park;
    if park
        .original
        .is_none_or(|original| original.handle != camera.handle)
    {
        park.original = Some(camera);
    }
    queue_camera_placement(
        CameraPlacement {
            camera: camera.handle,
            bounds: AreaRect {
                x,
                y,
                ..camera.bounds
            },
            size_override: CameraSizeOverride::Preserve,
        },
        cx,
    );
    true
}

fn camera_area_bounds(
    display_origin: (f32, f32),
    crop: AreaRect,
    original_size: (f32, f32),
) -> Option<AreaRect> {
    let (original_width, original_height) = original_size;
    let toolbar = camera_window::CAMERA_TOOLBAR_HEIGHT;
    let content_height = (original_height - toolbar).max(0.);
    let content_max = original_width.max(content_height);
    let target_max = 100_f32.max(content_max.min(crop.width.min(crop.height) * 0.5 - toolbar));
    let scale = if content_max > 0. {
        target_max / content_max
    } else {
        1.
    };
    let width = (original_width * scale).round();
    let height = (content_height * scale).round() + toolbar;
    if crop.width <= width + CAMERA_PARK_PADDING * 2.
        || crop.height <= height + CAMERA_PARK_PADDING * 2.
    {
        return None;
    }
    Some(AreaRect {
        x: (crop.x + crop.width - width - CAMERA_PARK_PADDING).round() + display_origin.0,
        y: (crop.y + crop.height - height - CAMERA_PARK_PADDING).round() + display_origin.1,
        width,
        height,
    })
}

fn camera_area_bounds_changed(previous: AreaRect, next: AreaRect) -> bool {
    (previous.x - next.x).abs() > 1.
        || (previous.y - next.y).abs() > 1.
        || (previous.width - next.width).abs() > 1.
        || (previous.height - next.height).abs() > 1.
}

pub fn sync_camera_area(display_id: DisplayId, crop: Option<AreaRect>, cx: &mut App) {
    if !cx.has_global::<AppWindows>()
        || !cx
            .global::<AppWindows>()
            .overlays
            .iter()
            .any(|(display, _)| *display == display_id)
    {
        return;
    }
    let select = TargetSelect::global(cx);
    if select.read(cx).mode != Some(TargetType::Area)
        || select.read(cx).purpose == PickerPurpose::Screenshot
        || cx.global::<AppWindows>().camera_park.released
    {
        return;
    }
    let Some(crop) = crop else {
        if cx
            .global::<AppWindows>()
            .camera_park
            .area_target
            .as_ref()
            .is_none_or(|(display, _)| *display == display_id)
        {
            revert_camera_park(cx);
            arm_camera_park(TargetType::Area, cx);
        }
        return;
    };
    cx.global_mut::<AppWindows>().camera_park.area_target = Some((display_id.clone(), crop));
    let Some(display) = scap_targets::Display::from_id(&display_id) else {
        return;
    };
    let Some(display_bounds) = display.raw_handle().logical_bounds() else {
        return;
    };
    let Some(camera) = camera_snapshot(cx) else {
        return;
    };
    let park = &mut cx.global_mut::<AppWindows>().camera_park;
    let original = match park.original {
        Some(original) if original.handle == camera.handle => original,
        _ => {
            park.original = Some(camera);
            camera
        }
    };
    let Some(bounds) = camera_area_bounds(
        (
            display_bounds.position().x() as f32,
            display_bounds.position().y() as f32,
        ),
        crop,
        (original.bounds.width, original.bounds.height),
    ) else {
        return;
    };
    if park
        .last_area
        .is_some_and(|last| !camera_area_bounds_changed(last, bounds))
    {
        return;
    }
    park.last_area = Some(bounds);
    queue_camera_placement(
        CameraPlacement {
            camera: camera.handle,
            bounds,
            size_override: CameraSizeOverride::Set(Some((bounds.width, bounds.height))),
        },
        cx,
    );
}

pub fn release_camera_park(cx: &mut App) {
    if !cx.has_global::<AppWindows>() {
        return;
    }
    cx.global_mut::<AppWindows>().camera_park.release();
}

fn revert_camera_park(cx: &mut App) {
    let Some((original, mode)) = cx.global_mut::<AppWindows>().camera_park.close_picker() else {
        return;
    };
    let Some(camera) = camera_snapshot(cx).filter(|camera| camera.handle == original.handle) else {
        return;
    };
    let (bounds, size_override) = if mode == Some(TargetType::Area) {
        (
            original.bounds,
            CameraSizeOverride::Set(original.picker_size),
        )
    } else {
        (
            AreaRect {
                x: original.bounds.x,
                y: original.bounds.y,
                ..camera.bounds
            },
            CameraSizeOverride::Preserve,
        )
    };
    queue_camera_placement(
        CameraPlacement {
            camera: original.handle,
            bounds,
            size_override,
        },
        cx,
    );
}

/// Hand a camera frame to the preview window. Returns false when no window is
/// open (the pump drops the frame and keeps draining).
pub fn deliver_camera_frame(
    #[cfg(target_os = "macos")] frame: frameever_recording::NativeCameraFrame,
    #[cfg(not(target_os = "macos"))] frame: crate::camera_window::CameraPreviewFrame,
    cx: &mut App,
) -> bool {
    if !crate::feeds::Feeds::global(cx)
        .read(cx)
        .accepts_camera_preview(frame.timestamp)
    {
        return false;
    }
    let Some(handle) = cx.global::<AppWindows>().camera else {
        return false;
    };
    #[cfg(not(target_os = "macos"))]
    let previous = camera_preview_is_inline(cx)
        .then(|| {
            handle
                .update(cx, |view, _, cx| view.preview_image(cx))
                .ok()
                .flatten()
        })
        .flatten();
    let delivered = handle
        .update(cx, |view, window, cx| view.frame_arrived(frame, window, cx))
        .is_ok();
    #[cfg(not(target_os = "macos"))]
    if let Some(previous) = previous {
        evict_overlay_camera_image(previous, cx);
    }
    delivered
}

#[cfg(not(target_os = "macos"))]
fn evict_overlay_camera_image(image: Arc<gpui::RenderImage>, cx: &mut App) {
    let overlays = cx.global::<AppWindows>().overlays.clone();
    for (_, overlay) in overlays {
        overlay
            .update(cx, |_, window, _| {
                let _ = window.drop_image(image.clone());
            })
            .ok();
    }
}

// -- Editor -----------------------------------------------------------------

/// The canonical form of a `.cap` path, so the same bundle reached by two
/// spellings is one window. `EditorWindowIds` compares `PathBuf`s directly;
/// canonicalising is strictly the safer version of the same rule.
fn editor_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Open (or focus) the editor for a `.cap` bundle.
///
/// `ShowCapWindow::Editor` looks the path up in `EditorWindowIds` and reuses
/// the window it finds (`windows.rs:1164-1181`), so opening the same project
/// twice focuses the first one. It also calls `hide_recording_windows(app,
/// false)` first (`windows.rs:1930`), which hides Main among others, and
/// `openRecording` in the frontend hides the main window again explicitly
/// (`new-main/index.tsx:2925`) -- so the main window going away is both halves
/// of the shipping behaviour, not an invention here.
///
/// Must be reached through `cx.defer` from anything inside an entity update:
/// opening a window paints it synchronously and would double-lease the caller.
pub fn open_editor(project_path: PathBuf, cx: &mut App) {
    if refuse_older_project(&project_path, cx) {
        return;
    }
    let key = editor_key(&project_path);
    let session = RecordingSession::global(cx);
    let preparing = session
        .read(cx)
        .preparing_studio_editor()
        .filter(|pending| editor_key(&pending.project_path) == key)
        .cloned();
    if preparing
        .as_ref()
        .is_some_and(|pending| !pending.capture_stopped)
    {
        return;
    }
    let finalization = preparing.map(|pending| pending.finalization);
    if let Some(window_id) = open_editor_window(project_path, finalization, cx) {
        session.update(cx, |session, _| {
            if let Some(pending) = session.preparing_studio_editor_mut()
                && editor_key(&pending.project_path) == key
            {
                pending.presentation = StudioEditorPresentation::Opened(window_id);
            }
        });
    }
}

pub fn open_editor_at_export(project_path: PathBuf, cx: &mut App) {
    open_editor(project_path.clone(), cx);
    let key = editor_key(&project_path);
    let handle = cx
        .global::<AppWindows>()
        .editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| *handle);
    if let Some(handle) = handle
        && let Err(error) = handle.update(cx, |view, window, cx| view.open_export(window, cx))
    {
        tracing::warn!("Could not open the export page: {error}");
    }
}

const CONVERTER_TITLE: &str = n!("Project from an older app");
const CONVERTER_MESSAGE: &str = n!(
    "This is a Cap or Cap-aniBullet project. FrameEver opens only .ever projects. Bring it in with FrameEver Converter, available on the FrameEver Releases page."
);

fn converter_message(path: &Path) -> Option<(&'static str, &'static str)> {
    frameever_utils::storage::needs_converter(path).then_some((CONVERTER_TITLE, CONVERTER_MESSAGE))
}

pub fn refuse_older_project(path: &Path, cx: &mut App) -> bool {
    let Some((title, message)) = converter_message(path) else {
        return false;
    };
    tracing::info!(path = %path.display(), "older project needs FrameEver Converter; not opening");
    cx.spawn(async move |_| platform::alert_dialog(tr(title), tr(message)))
        .detach();
    true
}

fn open_editor_window(
    project_path: PathBuf,
    finalization: Option<StudioFinalization>,
    cx: &mut App,
) -> Option<gpui::WindowId> {
    let key = editor_key(&project_path);
    if cx.global::<AppWindows>().deleting_editors.contains(&key) {
        tracing::info!(path = %key.display(), "recording deletion is still settling; editor remains closed");
        return None;
    }
    if crate::library::saving::is_saving(&key) {
        tracing::info!(path = %key.display(), "recording is still saving; editor remains closed");
        return None;
    }

    if let Some(window_id) = cx
        .global::<AppWindows>()
        .editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| handle.window_id())
    {
        tracing::info!(
            path = %key.display(),
            "editor already open for this project; focusing it"
        );
        hide_main_and_park_camera_preview(cx);
        reveal_editor_window(&key, cx);
        return Some(window_id);
    }

    let preferred = size(
        px(editor_window::EDITOR_WIDTH),
        px(editor_window::EDITOR_HEIGHT),
    );
    #[cfg(target_os = "macos")]
    let (bounds, display_id) = match editor_placement::opening_bounds(cx) {
        Some(bounds) => (bounds, None),
        None => opening_window_placement(preferred, cx),
    };
    #[cfg(not(target_os = "macos"))]
    let (bounds, display_id) = opening_window_placement(preferred, cx);

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            // Native traffic lights, inset to (20, 32):
            // `CapWindowId::Editor::traffic_lights_position` is
            // `Some(Some(LogicalPosition::new(20.0, 32.0)))`, and the header's
            // left group reserves an `h-full w-16` spacer for them.
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("FrameEver Editor".into()),
                appears_transparent: true,
                traffic_light_position: editor_window::TRAFFIC_LIGHTS,
            }),
            app_owns_titlebar_drag: true,
            // An ordinary window that activates the dock icon
            // (`activates_dock()` lists Editor); no level or Spaces treatment.
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(fitted_window_min_size(preferred, bounds)),
            // Opaque, and no native material: `is_transparent()`
            // (`windows.rs:1069-1082`) does not list Editor, and
            // `applyMacOSWindowMaterial` runs only in the `(window-chrome)`
            // layout -- `/editor` is a sibling route, not one of its children.
            ..Default::default()
        },
        {
            let key = key.clone();
            move |window, cx| cx.new(|cx| EditorWindow::new(key, window, cx))
        },
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("editor window failed to open: {error:#}");
            return None;
        }
    };

    cx.global_mut::<AppWindows>()
        .editors
        .push((key.clone(), handle));

    handle
        .update(cx, |view, window, cx| {
            platform::kick_display_link(window);
            #[cfg(target_os = "windows")]
            platform::maximize_if_larger_than_work_area(window, cx);
            #[cfg(target_os = "macos")]
            editor_placement::track(window, cx);
            view.focus_root(window, cx);
            tracing::info!(
                number = platform::window_number(window),
                path = %key.display(),
                "editor window opened"
            );
        })
        .ok();

    hide_main_and_park_camera_preview(cx);
    reveal_editor_window(&key, cx);
    prewarm_shared_wgpu_device(cx);
    if finalization.is_some() {
        tracing::info!(path = %key.display(), "preparing editor shell created");
        let frame_path = key.clone();
        handle.update(cx, |_, window, _| {
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| {
                    tracing::info!(path = %frame_path.display(), "preparing editor first frame cycle completed");
                });
            });
            window.refresh();
        }).ok();
    }
    load_editor_project(key, handle, finalization, cx);
    Some(handle.window_id())
}

struct CachedWgpuDevice {
    shared: frameever_rendering::SharedWgpuDevice,
    lost: Arc<std::sync::atomic::AtomicBool>,
}

static SHARED_WGPU_DEVICE: std::sync::LazyLock<tokio::sync::Mutex<Option<CachedWgpuDevice>>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(None));

fn clone_shared_wgpu_device(
    shared: &frameever_rendering::SharedWgpuDevice,
) -> frameever_rendering::SharedWgpuDevice {
    frameever_rendering::SharedWgpuDevice {
        instance: shared.instance.clone(),
        adapter: shared.adapter.clone(),
        device: shared.device.clone(),
        queue: shared.queue.clone(),
        is_software_adapter: shared.is_software_adapter,
    }
}

pub(crate) async fn shared_wgpu_device() -> Option<frameever_rendering::SharedWgpuDevice> {
    let mut guard = SHARED_WGPU_DEVICE.lock().await;
    if let Some(cached) = guard.as_ref() {
        if !cached.lost.load(std::sync::atomic::Ordering::Acquire) {
            return Some(clone_shared_wgpu_device(&cached.shared));
        }
        tracing::warn!("shared wgpu device was lost; recreating");
        *guard = None;
    }
    let started = std::time::Instant::now();
    match frameever_rendering::create_shared_device().await {
        Ok(shared) => {
            let lost = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let lost_flag = lost.clone();
            shared
                .device
                .set_device_lost_callback(move |reason, message| {
                    tracing::warn!(?reason, %message, "shared wgpu device lost");
                    lost_flag.store(true, std::sync::atomic::Ordering::Release);
                });
            tracing::info!(
                elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                software = shared.is_software_adapter,
                "shared wgpu device ready"
            );
            crate::store::EditorPreviewQuality::note_rendering_adapter(shared.is_software_adapter);
            let cloned = clone_shared_wgpu_device(&shared);
            *guard = Some(CachedWgpuDevice { shared, lost });
            Some(cloned)
        }
        Err(error) => {
            tracing::warn!(%error, "could not precreate shared wgpu device");
            crate::store::EditorPreviewQuality::note_rendering_adapter(true);
            None
        }
    }
}

pub(crate) fn prewarm_shared_wgpu_device(cx: &App) {
    gpui_tokio::Tokio::spawn(cx, async {
        let _ = shared_wgpu_device().await;
    })
    .detach();
}

const LAUNCH_FONT_WARMUP_DELAY: std::time::Duration = std::time::Duration::from_secs(3);

pub(crate) fn schedule_launch_font_warmup(cx: &App) {
    gpui_tokio::Tokio::spawn(cx, async {
        tokio::time::sleep(LAUNCH_FONT_WARMUP_DELAY).await;
        let started = std::time::Instant::now();
        if tokio::task::spawn_blocking(frameever_rendering::prewarm_fonts)
            .await
            .is_ok()
        {
            tracing::info!(
                fonts_ms = started.elapsed().as_secs_f64() * 1000.0,
                "launch font warmup finished"
            );
        }
    })
    .detach();
}

fn editor_audio_output() -> Arc<frameever_editor::AudioOutput> {
    if std::env::var("FRAMEEVER_GPUI_MUTE_AUDIO").is_ok_and(|value| value == "1") {
        Arc::new(frameever_editor::AudioOutput::new_headless(Box::new(
            |_, _| {},
        )))
    } else {
        Arc::new(frameever_editor::AudioOutput::new())
    }
}

fn start_preparing_editor(
    path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    finalization: StudioFinalization,
    audio_output: Arc<frameever_editor::AudioOutput>,
    cx: &mut App,
) -> crate::editor_preparing::PreparingJoin {
    let resolution = editor_window::preview_resolution(
        crate::store::GeneralSettings::load().editor_preview_quality,
    );
    let (consumer, joined, frames) = crate::editor_preparing::spawn(
        finalization,
        resolution,
        audio_output,
        &gpui_tokio::Tokio::handle(cx),
    );
    cx.global_mut::<AppWindows>()
        .preparing_cleanup
        .register(path.clone(), joined.clone());
    let mut updates = consumer.updates();
    handle
        .update(cx, |view, window, cx| {
            view.begin_preparing(consumer);
            cx.notify();
            window.refresh();
        })
        .ok();
    cx.spawn({
        let path = path.clone();
        async move |cx| {
            loop {
                let update = updates.borrow_and_update().clone();
                if let Some(update) = update {
                    let current_window = cx.update(|cx| {
                        cx.global::<AppWindows>()
                            .editors
                            .iter()
                            .any(|(key, current)| {
                                key == &path && current.window_id() == handle.window_id()
                            })
                    });
                    if !current_window
                        || handle
                            .update(cx, |view, window, cx| {
                                view.preparing_progress_arrived(update, window, cx)
                            })
                            .is_err()
                    {
                        return;
                    }
                }
                if updates.changed().await.is_err() {
                    return;
                }
            }
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Ok(preparing) = frames.recv_async().await {
            let frame = match preparing.output {
                frameever_editor::EditorFrameOutput::Rgba(frame) => {
                    let image = cx
                        .background_executor()
                        .spawn(async move { editor_window::frame_image(&frame) })
                        .await;
                    let Some(image) = image else { continue };
                    editor_window::EditorPreviewFrame::Image(image)
                }
                #[cfg(target_os = "macos")]
                frameever_editor::EditorFrameOutput::Surface(surface) => {
                    editor_window::surface_preview_frame(surface)
                }
                frameever_editor::EditorFrameOutput::Nv12(_) => continue,
            };
            let current_window = cx.update(|cx| {
                cx.global::<AppWindows>()
                    .editors
                    .iter()
                    .any(|(key, current)| key == &path && current.window_id() == handle.window_id())
            });
            if !current_window {
                return;
            }
            if handle
                .update(cx, |view, window, cx| {
                    view.preparing_frame_arrived(
                        &preparing.epoch,
                        &preparing.identity,
                        preparing.request.sequence,
                        editor_window::EditorFrame {
                            frame: editor_window::ArrivingFrame::Ready(frame),
                            layout: preparing.layout,
                            number: preparing.request.frame_number,
                        },
                        window,
                        cx,
                    );
                })
                .is_err()
            {
                return;
            }
        }
    })
    .detach();
    joined
}

/// Build the `EditorInstance` and get frame 0 on screen.
///
/// Everything expensive is off the UI thread: the pre-flight validation runs
/// on gpui's background executor, and the instance -- decoders, renderer,
/// preview renderer, all of which are tokio-spawned -- is constructed on the
/// `gpui_tokio` runtime. `EditorInstance::new` on the main thread would block
/// it for however long the first segment takes to open.
fn load_editor_project(
    path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    finalization: Option<StudioFinalization>,
    cx: &mut App,
) {
    load_editor_project_candidate(path, handle, finalization, None, cx);
}

pub(crate) fn retry_preparing_editor(
    path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    previous: Arc<frameever_editor::EditorInstance>,
    cx: &mut App,
) {
    load_editor_project_candidate(path, handle, None, Some(previous), cx);
}

fn load_editor_project_candidate(
    path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    finalization: Option<StudioFinalization>,
    previous: Option<Arc<frameever_editor::EditorInstance>>,
    cx: &mut App,
) {
    let ordinary_open = finalization.is_none() && previous.is_none();
    let preparing_output = finalization.as_ref().map(|_| editor_audio_output());
    let current_join =
        finalization
            .as_ref()
            .zip(preparing_output.as_ref())
            .map(|(finalization, output)| {
                start_preparing_editor(
                    path.clone(),
                    handle,
                    finalization.clone(),
                    output.clone(),
                    cx,
                )
            });
    let continuing_join = current_join.clone();
    let mut preparing_joins = if previous.is_some() {
        Vec::new()
    } else {
        cx.global_mut::<AppWindows>()
            .preparing_cleanup
            .pending(&path)
    };
    if let Some(joined) = current_join
        && !preparing_joins.iter().any(|pending| pending.same(&joined))
    {
        preparing_joins.push(joined);
    }
    cx.spawn(async move |cx| {
        let finalized = match finalization {
            Some(finalization) => finalization.wait().await,
            None => Ok(()),
        };
        let mut completed_audio = None;
        let mut live_handoff = None;
        for joined in &preparing_joins {
            if finalized.is_ok()
                && continuing_join
                    .as_ref()
                    .is_some_and(|current| current.same(joined))
                && let Some(handoff) = joined.continuing_handoff().await
            {
                match handoff.take_completed_audio().await {
                    Ok(audio) => {
                        completed_audio = Some(audio);
                        live_handoff = Some(handoff);
                        continue;
                    }
                    Err(_) => {
                        handoff.cancel();
                    }
                }
            }
            let completed = match joined.wait().await {
                Ok(completed) => completed,
                Err(message) => {
                    handle
                        .update(cx, |view, window, cx| view.set_error(message, window, cx))
                        .ok();
                    return;
                }
            };
            let audio = completed.take_audio();
            let accepted = handle
                .update(cx, |view, window, cx| {
                    let accepted = view.finish_preparing(&completed);
                    cx.notify();
                    window.refresh();
                    accepted
                })
                .unwrap_or(false);
            if accepted && finalized.is_ok() {
                completed_audio = audio;
            }
        }
        cx.update(|cx| {
            cx.global_mut::<AppWindows>()
                .preparing_cleanup
                .prune_completed()
        });
        if let Err(message) = finalized {
            handle
                .update(cx, |view, window, cx| view.set_error(message, window, cx))
                .ok();
            return;
        }
        if handle.update(cx, |_, _, _| ()).is_err() {
            return;
        }
        if ordinary_open {
            let active =
                cx.update(|cx| crate::session::RecordingSession::active_project_dir_in(cx));
            let recover_path = path.clone();
            let recovered = cx
                .background_executor()
                .spawn(async move {
                    crate::library::recover_interrupted_for_editing(
                        &recover_path,
                        active.as_deref(),
                        |path| editor_window::preflight(path).is_ok(),
                    )
                })
                .await;
            if let Err(message) = recovered {
                handle
                    .update(cx, |view, window, cx| view.set_error(message, window, cx))
                    .ok();
                return;
            }
        }
        let preflight_path = path.clone();
        let summary = cx
            .background_executor()
            .spawn(async move { editor_window::preflight(&preflight_path) })
            .await;

        let summary = match summary {
            Ok(summary) => summary,
            Err(message) => {
                handle
                    .update(cx, |view, window, cx| view.set_error(message, window, cx))
                    .ok();
                return;
            }
        };
        tracing::info!(
            path = %path.display(),
            clips = summary.timeline.clips.len(),
            duration = format!("{:.3}", summary.duration),
            camera = summary.has_camera,
            cursor = summary.has_cursor_data,
            "editor project validated"
        );
        log_timeline_model(&summary.timeline);
        let recordings = summary.recordings.clone();
        if handle.update(cx, |_, _, _| ()).is_err() {
            return;
        }

        // The frame seam. Bounded and try_send-only: the renderer is already
        // latest-wins (`editor.rs:242-312`), so a full queue means the UI is
        // behind and the newest frame is the one that matters.
        let (frame_tx, frame_rx) = flume::bounded(4);
        let stats = Arc::new(editor_window::PumpStats::default());
        // The playhead seam. `on_state_change` is called from the
        // `cap-playback` OS thread and from tokio workers, so it may only
        // store and poke; the drain below is what touches the entity.
        let (playhead, playhead_rx) = editor_window::PlayheadSignal::new();
        let instance_path = path.clone();
        let task = cx.update(|cx| {
            let frame_stats = stats.clone();
            let playhead = playhead.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                // `EditorInstance::new`: the real constructor, exactly as the
                // Tauri app calls it (`lib.rs:6592`) -- except under
                // `FRAMEEVER_GPUI_MUTE_AUDIO=1`, which swaps in the headless audio
                // output (the integration test's constructor) so playback
                // stays silent: verification probes must be able to run while
                // the user is on a call, and the editor otherwise plays the
                // recording's audio through the default output the moment
                // Play is pressed (the stream prewarms at load,
                // `editor_instance.rs:305`). The video pump is identical on
                // both paths.
                //
                let state_cb = editor_window::make_state_callback(playhead);
                let frame_cb = editor_window::make_frame_callback(frame_tx, frame_stats);
                #[cfg(target_os = "macos")]
                let frame_format = frameever_editor::EditorFrameFormat::BgraSurface;
                #[cfg(not(target_os = "macos"))]
                let frame_format = frameever_editor::EditorFrameFormat::Rgba;
                if let Some(previous) = previous {
                    return previous
                        .recreate_preparing_candidate(state_cb, frame_cb, frame_format)
                        .await;
                }
                let shared_device = shared_wgpu_device().await;
                let instance = frameever_editor::EditorInstance::new_with_startup_inputs(
                    instance_path,
                    state_cb,
                    frame_cb,
                    shared_device,
                    frame_format,
                    preparing_output.unwrap_or_else(editor_audio_output),
                    frameever_editor::EditorStartupInputs {
                        recordings: Some(recordings),
                        completed_audio,
                    },
                )
                .await?;
                if let Some(handoff) = live_handoff {
                    instance.install_preparing_handoff(&handoff).await?;
                }
                Ok::<_, String>(instance)
            })
        });

        let instance = match task.await {
            Ok(Ok(instance)) => instance,
            Ok(Err(error)) => {
                handle
                    .update(cx, |view, window, cx| view.set_error(error, window, cx))
                    .ok();
                return;
            }
            Err(join_error) => {
                handle
                    .update(cx, |view, window, cx| {
                        view.set_error(
                            t!("Opening this recording failed: {error}", error = join_error),
                            window,
                            cx,
                        )
                    })
                    .ok();
                return;
            }
        };

        tracing::info!(path = %path.display(), "editor instance ready");
        let (total, config) = {
            let config = instance.project_config.1.borrow().clone();
            let total = config
                .timeline
                .as_ref()
                .map_or(0.0, |timeline| timeline.duration());
            (total, config)
        };
        let has_camera = instance
            .recordings
            .segments
            .iter()
            .any(|segment| segment.camera.is_some());
        let multiple_clips = instance.recordings.segments.len() > 1;
        log_timeline_model(&editor_timeline::TimelineModel::build(
            &config,
            has_camera,
            multiple_clips,
        ));
        if handle
            .update(cx, |view, window, cx| {
                // Loading controls can queue a save before the engine is ready.
                // Publish the loaded config and instance together so those edits
                // cannot replace the saved project with the initial defaults.
                view.pending_save().borrow_mut().discard();
                view.set_summary(summary, window, cx);
                view.set_project(config, window, cx);
                view.set_instance(instance.clone());
                view.apply_pending_auto_zoom(window, cx);
            })
            .is_err()
        {
            instance.dispose().await;
            return;
        }

        cx.spawn({
            #[cfg(target_os = "macos")]
            let stats = stats.clone();
            let pump_instance = Arc::downgrade(&instance);
            async move |cx| {
                while let Ok((output, layout)) = frame_rx.recv_async().await {
                    let (frame, number) = match output {
                        #[cfg(not(target_os = "macos"))]
                        frameever_editor::EditorFrameOutput::Rgba(rgba) => {
                            if !editor_window::frame_can_stream(&rgba) {
                                tracing::warn!(
                                    "a rendered frame could not be converted for display"
                                );
                                continue;
                            }
                            let number = rgba.frame_number;
                            (editor_window::ArrivingFrame::Rgba(rgba), number)
                        }
                        #[cfg(target_os = "macos")]
                        frameever_editor::EditorFrameOutput::Rgba(rgba) => {
                            let stats = stats.clone();
                            let number = rgba.frame_number;
                            let image = cx
                                .background_executor()
                                .spawn(
                                    async move { editor_window::frame_image_timed(&rgba, &stats) },
                                )
                                .await;
                            let Some(image) = image else {
                                tracing::warn!(
                                    "a rendered frame could not be converted for display"
                                );
                                continue;
                            };
                            (
                                editor_window::ArrivingFrame::Ready(
                                    editor_window::EditorPreviewFrame::Image(image),
                                ),
                                number,
                            )
                        }
                        frameever_editor::EditorFrameOutput::Nv12(frame) => {
                            tracing::warn!(
                                number = frame.frame_number,
                                "buffer-backed NV12 preview is unsupported"
                            );
                            continue;
                        }
                        #[cfg(target_os = "macos")]
                        frameever_editor::EditorFrameOutput::Surface(surface) => {
                            let number = surface.frame_number;
                            (
                                editor_window::ArrivingFrame::Ready(
                                    editor_window::surface_preview_frame(surface),
                                ),
                                number,
                            )
                        }
                    };
                    if handle
                        .update(cx, |view, window, cx| {
                            if !view.holds_instance(&pump_instance) {
                                return;
                            }
                            view.frame_arrived(
                                editor_window::EditorFrame {
                                    frame,
                                    layout,
                                    number,
                                },
                                window,
                                cx,
                            )
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        })
        .detach();

        // The playhead drain. The signal is latest-wins, so this reads the
        // atomic rather than a queue: at 60Hz a backlog would only ever
        // describe the past.
        let playhead_instance = Arc::downgrade(&instance);
        let playhead = Arc::downgrade(&playhead);
        cx.spawn(async move |cx| {
            while playhead_rx.recv_async().await.is_ok() {
                let Some(frame) = playhead.upgrade().map(|signal| signal.position()) else {
                    return;
                };
                if handle
                    .update(cx, |view, window, cx| {
                        if view.holds_instance(&playhead_instance) {
                            view.playhead_changed(frame, window, cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();

        // The transport driver: one task, applying the window's desired
        // transport state to the instance. Everything it calls locks
        // `instance.state`, so none of it may run on the UI thread.
        let (transport, driver, engine_stopped_rx) = editor_window::transport();
        let driver_instance = instance.clone();
        cx.update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                editor_window::run_transport(driver_instance, driver).await;
            })
            .detach();
        });

        // The engine-stop drain: the driver's message that the engine died on
        // its own (end of timeline under a live seek, warmup abort, error),
        // delivered on the main thread like every other foreign-thread seam.
        let stopped_instance = instance.clone();
        cx.spawn(async move |cx| {
            while engine_stopped_rx.recv_async().await.is_ok() {
                if handle
                    .update(cx, |view, window, cx| {
                        if view.is_instance(&stopped_instance) {
                            view.engine_stopped(window, cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();

        load_editor_waveforms(instance.clone(), handle, cx);
        if !instance.render_constants.is_audio_only() {
            load_editor_filmstrips(instance.clone(), handle, cx);
        }

        if handle
            .update(cx, |view, window, cx| {
                view.set_transport(transport, stats, total, window, cx)
            })
            .is_err()
        {
            return;
        }

        drive_auto_sidebar(handle, cx).await;
        drive_auto_playback(path, handle, cx).await;
        crate::editor_bench::run(handle, cx).await;
        drive_auto_export(handle, cx).await;
        crate::editor_hover_bench::run(handle, cx).await;
        crate::editor_latency_bench::run(handle, cx).await;
    })
    .detach();
}

async fn drive_auto_export(handle: WindowHandle<EditorWindow>, cx: &mut gpui::AsyncApp) {
    if let Ok(page) = std::env::var("FRAMEEVER_GPUI_AUTO_EXPORT_PAGE") {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(300))
            .await;
        let _ = handle.update(cx, |view, window, cx| {
            view.open_export(window, cx);
            if let Some(export) = view.export.as_mut() {
                let flags: Vec<&str> = page.split(',').collect();
                export.advanced_open = flags.contains(&"advanced");
            }
            cx.notify();
        });
        return;
    }
    let Some(path) = std::env::var_os("FRAMEEVER_GPUI_AUTO_EXPORT").map(PathBuf::from) else {
        return;
    };

    cx.background_executor()
        .timer(std::time::Duration::from_millis(300))
        .await;
    let _ = handle.update(cx, |view, window, cx| {
        view.open_export(window, cx);
        let tracks = std::env::var("FRAMEEVER_GPUI_AUTO_EXPORT_TRACKS").ok();
        if let Some(export) = view.export.as_mut()
            && let Some(tracks) = tracks.as_deref()
        {
            export.use_tracks(Some(tracks));
        } else if let Some(export) = view.export.as_mut() {
            export.destination = crate::editor_export::ExportDestination::File;
            export.format = if path.extension().is_some_and(|extension| extension == "gif") {
                crate::editor_export::ExportFormatKind::Gif
            } else {
                crate::editor_export::ExportFormatKind::Mp4
            };
            if export.format == crate::editor_export::ExportFormatKind::Gif {
                if export.resolution == crate::editor_export::ExportResolution::P4k {
                    export.resolution = crate::editor_export::ExportResolution::P1080;
                }
                if export.fps > 30 {
                    export.fps = 30;
                }
            }
        }
        tracing::info!(path = %path.display(), "auto editor export requested");
        view.start_export(window, cx);
    });
}

/// One line per timeline load naming every row and its segment count. The
/// track set is derived from the project's own content, so this is how a
/// fixture is checked to have actually deserialised rather than falling back
/// to the default config.
fn log_timeline_model(model: &editor_timeline::TimelineModel) {
    tracing::info!(
        rows = model.rows.len(),
        rows_height = editor_timeline::rows_height(&model.rows),
        total = format!("{:.3}", model.total_duration),
        clip = model.clips.len(),
        zoom = model.zoom.len(),
        scene = model.scene.len(),
        three_d = model.three_d.len(),
        text = model.text.len(),
        mask = model.mask.len(),
        audio = model.audio.len(),
        caption = model.caption.len(),
        keyboard = model.keyboard.len(),
        "editor timeline model"
    );
}

/// The clip track's waveforms (`get_mic_waveforms` / `get_system_audio_waveforms`,
/// Tauri `src-tauri/src/lib.rs:4392-4434`).
///
/// Deliberately fire-and-forget, exactly as the frontend's own
/// `commands.getMicWaveforms().then(setMicWaveforms)` is
/// (`ED/context.ts:1526-1539`): the decode runs in the background after the
/// editor opens and may resolve well after the first frame, so nothing waits on
/// it and a failed track simply renders as an empty waveform. `AudioLoader::get`
/// awaits a tokio watch channel, so it runs on the tokio runtime; the peak
/// extraction itself is a per-sample loop over a whole track, which goes to the
/// background executor rather than the UI thread.
fn load_editor_waveforms(
    instance: Arc<frameever_editor::EditorInstance>,
    handle: WindowHandle<EditorWindow>,
    cx: &mut gpui::AsyncApp,
) {
    cx.spawn(async move |cx| {
        let task = cx.update(|cx| {
            gpui_tokio::Tokio::spawn(cx, async move {
                let mut mic = Vec::with_capacity(instance.segment_medias.len());
                let mut system = Vec::with_capacity(instance.segment_medias.len());
                for segment in instance.segment_medias.iter() {
                    for (loader, out) in [
                        (&segment.audio, &mut mic),
                        (&segment.system_audio, &mut system),
                    ] {
                        out.push(loader.get().await.ok().flatten());
                    }
                }
                (mic, system)
            })
        });
        let Ok((mic, system)) = task.await else {
            return;
        };
        let transcript_audio = crate::transcript::TranscriptAudio {
            mic: mic.clone(),
            system: system.clone(),
        };
        let peaks = cx
            .background_executor()
            .spawn(async move {
                let [mic, system] = [mic, system].map(|tracks| {
                    tracks
                        .into_iter()
                        .map(|audio| {
                            Arc::new(match audio {
                                Some(audio) => editor_timeline::waveform_peaks(
                                    &audio.sample_slices().collect::<Vec<_>>(),
                                    audio.channels(),
                                ),
                                None => Vec::new(),
                            })
                        })
                        .collect::<Vec<_>>()
                });
                (mic, system)
            })
            .await;
        let _ = handle.update(cx, |view, window, cx| {
            tracing::info!(
                mic = peaks.0.iter().filter(|peaks| !peaks.is_empty()).count(),
                system = peaks.1.iter().filter(|peaks| !peaks.is_empty()).count(),
                "editor waveforms ready"
            );
            view.set_waveforms(peaks.0, peaks.1, window, cx);
            view.set_transcript_audio(transcript_audio, cx);
        });
    })
    .detach();
}

fn load_editor_filmstrips(
    instance: Arc<frameever_editor::EditorInstance>,
    handle: WindowHandle<EditorWindow>,
    cx: &mut gpui::AsyncApp,
) {
    let project_path = instance.project_path.clone();
    let durations: Vec<f64> = instance
        .recordings
        .segments
        .iter()
        .map(|segment| segment.display.duration)
        .collect();
    let paths = crate::editor_clips::recording_display_paths(&project_path).unwrap_or_default();
    let sources: Vec<(PathBuf, f64)> = paths.iter().cloned().zip(durations).collect();
    let Ok((stop, wanted)) = handle.update(cx, |view, _window, _cx| {
        view.set_clip_paths(paths);
        (
            view.filmstrip_decode_stop(),
            editor_timeline::filmstrip::missing(&sources, |path| view.has_filmstrip(path)),
        )
    }) else {
        return;
    };
    if wanted.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        let started = std::time::Instant::now();
        let strips = cx
            .background_executor()
            .spawn(async move {
                wanted
                    .into_iter()
                    .filter(|(path, _)| path.is_file())
                    .filter_map(|(path, duration)| {
                        editor_timeline::filmstrip::decode(&path, duration, &stop)
                            .map(|frames| (path, Arc::new(frames)))
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            frames = strips.iter().map(|(_, strip)| strip.len()).sum::<usize>(),
            "editor filmstrips ready"
        );
        handle
            .update(cx, |view, _window, cx| view.add_filmstrips(strips, cx))
            .ok();
    })
    .detach();
}

/// `FRAMEEVER_GPUI_AUTO_SIDEBAR=<tab>[:<scroll>]` selects a config-sidebar tab and
/// optionally scrolls its body, `FRAMEEVER_GPUI_AUTO_CAMERA3D=add[:<time>]|auto`
/// makes a 3D shot, and `FRAMEEVER_GPUI_AUTO_SELECT=<track>:<i>[,<i>]` selects
/// timeline segments so their panel opens.
///
/// They exist for the same reason as every other `FRAMEEVER_GPUI_AUTO_*` hook, plus
/// one specific to this pane: **a synthetic wheel does not scroll the sidebar's
/// body.** A `CGEvent` scroll delivered over the sidebar reaches the app (the
/// timeline's own wheel handler logs one when the pointer is over the strip)
/// but moves nothing when it lands on the scroll body, so a tab taller than
/// 470px cannot be photographed below the fold without this.
async fn drive_auto_sidebar(handle: WindowHandle<EditorWindow>, cx: &mut gpui::AsyncApp) {
    let tab = std::env::var("FRAMEEVER_GPUI_AUTO_SIDEBAR").ok();
    let select = std::env::var("FRAMEEVER_GPUI_AUTO_SELECT").ok();
    let canvas = std::env::var("FRAMEEVER_GPUI_AUTO_CANVAS").ok();
    let crop = std::env::var("FRAMEEVER_GPUI_AUTO_CROP").ok();
    let clip_menu = std::env::var("FRAMEEVER_GPUI_AUTO_CLIP_MENU").ok();
    let camera3d = std::env::var("FRAMEEVER_GPUI_AUTO_CAMERA3D").ok();
    let add_track = std::env::var("FRAMEEVER_GPUI_AUTO_ADD_TRACK").ok();
    let generate_zoom =
        std::env::var("FRAMEEVER_GPUI_AUTO_GENERATE_ZOOM").is_ok_and(|value| value == "1");
    if tab.is_none()
        && select.is_none()
        && canvas.is_none()
        && crop.is_none()
        && clip_menu.is_none()
        && camera3d.is_none()
        && add_track.is_none()
        && !generate_zoom
    {
        return;
    }
    cx.background_executor()
        .timer(std::time::Duration::from_millis(1200))
        .await;

    if let Some(spec) = tab {
        let (name, scroll) = match spec.split_once(':') {
            Some((name, scroll)) => (name.to_string(), scroll.parse::<f32>().ok()),
            None => (spec, None),
        };
        handle
            .update(cx, |view, window, cx| {
                view.auto_select_sidebar_tab(&name, scroll, window, cx)
            })
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_CAMERA3D=add[:<time>]|auto`: make a 3D shot the way the
    // lane's own chips make one. Before the selection hook, so a probe can
    // create a shot and then photograph its panel.
    if let Some(spec) = camera3d {
        handle
            .update(cx, |view, window, cx| view.auto_camera3d(&spec, window, cx))
            .ok();
    }

    if generate_zoom {
        handle
            .update(cx, |view, window, cx| view.generate_auto_zoom(window, cx))
            .ok();
    }

    if let Some(spec) = select {
        handle
            .update(cx, |view, _window, cx| view.auto_select_segments(&spec, cx))
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_CANVAS=1`: select the on-canvas display box, which a
    // click on it does. Before the crop hook, because opening the crop dialog
    // hides the overlay.
    if std::env::var("FRAMEEVER_GPUI_AUTO_CANVAS").is_ok_and(|value| value == "1") {
        handle
            .update(cx, |view, window, cx| view.auto_canvas_select(window, cx))
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_CROP=1[:16x9][:nosnap]`: open the crop dialog through the
    // toolbar's own handler.
    if let Ok(spec) = std::env::var("FRAMEEVER_GPUI_AUTO_CROP")
        && !spec.is_empty()
    {
        handle
            .update(cx, |view, window, cx| view.auto_crop(&spec, window, cx))
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_CLIP_MENU=<index>[:split]`: open clip `<index>`'s settings
    // menu the way a right-click on it does, optionally splitting the first
    // clip at 40% first so the merge rows have a neighbour to act on.
    if let Some(spec) = clip_menu {
        handle
            .update(cx, |view, window, cx| {
                view.auto_clip_menu(&spec, window, cx)
            })
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_ADD_TRACK=1` opens the add-track tray;
    // `FRAMEEVER_GPUI_AUTO_ADD_TRACK=<text|mask|style|audio|...>` opens it and picks
    // that tile, then treats the player as hovered so its overlay draws.
    if let Some(spec) = add_track {
        handle
            .update(cx, |view, window, cx| {
                view.auto_add_track(&spec, window, cx)
            })
            .ok();
    }
}

/// `FRAMEEVER_GPUI_AUTO_PLAYBACK=<seconds>` presses play once the project is up and
/// pauses N seconds later; `FRAMEEVER_GPUI_AUTO_PLAYBACK_TORTURE=<cycles>` runs
/// play/pause/seek cycles instead. Both exist for the same reason as every
/// other `FRAMEEVER_GPUI_AUTO_*` hook: unprivileged synthetic clicks are dropped, so
/// a verification run needs a way to press the button.
async fn drive_auto_playback(
    project_path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    cx: &mut gpui::AsyncApp,
) {
    let play_secs = std::env::var("FRAMEEVER_GPUI_AUTO_PLAYBACK")
        .ok()
        .and_then(|value| value.parse::<f64>().ok());
    let torture = std::env::var("FRAMEEVER_GPUI_AUTO_PLAYBACK_TORTURE")
        .ok()
        .and_then(|value| value.parse::<u32>().ok());
    // `FRAMEEVER_GPUI_AUTO_SEEK=0.6`: a paused seek to 60% along the timeline, the
    // way a click on the ruler there does it.
    let seek = std::env::var("FRAMEEVER_GPUI_AUTO_SEEK")
        .ok()
        .and_then(|value| value.parse::<f64>().ok());
    let seek_time = std::env::var("FRAMEEVER_GPUI_AUTO_SEEK_TIME")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0);
    // `FRAMEEVER_GPUI_AUTO_SCRUB_PLAYING=<n>`: a synthetic ruler drag during
    // playback -- n seeks at 33ms intervals sweeping 20% to 70% of the
    // timeline. This is the live-seek path's perf gate: every seek lands on a
    // RUNNING engine through `seek_to_time`, exactly as a real drag does.
    let scrub_playing = std::env::var("FRAMEEVER_GPUI_AUTO_SCRUB_PLAYING")
        .ok()
        .and_then(|value| value.parse::<u32>().ok());
    if play_secs.is_none()
        && torture.is_none()
        && seek.is_none()
        && seek_time.is_none()
        && scrub_playing.is_none()
    {
        return;
    }

    let sleep = |cx: &gpui::AsyncApp, millis: u64| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(millis))
    };
    // Let the first frame land and the decoders warm before the stopwatch
    // starts, the way a human would.
    sleep(cx, 1500).await;

    if let Some(cycles) = torture {
        tracing::info!(cycles, "auto playback torture: start");
        for cycle in 0..cycles {
            if handle
                .update(cx, |view, window, cx| view.toggle_play(window, cx))
                .is_err()
            {
                return;
            }
            sleep(cx, 320).await;
            if handle
                .update(cx, |view, window, cx| view.toggle_play(window, cx))
                .is_err()
            {
                return;
            }
            sleep(cx, 80).await;
            // A deterministic walk over the timeline rather than a random one,
            // so a failure is reproducible.
            let fraction = (cycle % 7) as f64 / 7.0;
            if handle
                .update(cx, |view, window, cx| {
                    view.seek_fraction(fraction, window, cx)
                })
                .is_err()
            {
                return;
            }
            sleep(cx, 120).await;
            tracing::info!(cycle = cycle + 1, "auto playback torture: cycle done");
        }
        tracing::info!(cycles, "auto playback torture: complete");
    }

    if let Some(fraction) = seek {
        handle
            .update(cx, |view, window, cx| {
                view.seek_fraction(fraction, window, cx)
            })
            .ok();
        tracing::info!(fraction, "auto seek");
    }

    if let Some(seconds) = seek_time {
        handle
            .update(cx, |view, _window, cx| {
                let seconds = seconds.min(view.total_duration());
                view.seek_to_time(seconds, cx);
                tracing::info!(seconds, "auto seek to recording time");
            })
            .ok();
    }

    if let Some(n) = scrub_playing {
        if handle
            .update(cx, |view, window, cx| view.toggle_play(window, cx))
            .is_err()
        {
            return;
        }
        sleep(cx, 800).await;
        tracing::info!(n, "auto scrub-while-playing: start");
        for i in 0..n {
            let fraction = 0.2 + 0.5 * (i as f64 / n.max(1) as f64);
            if handle
                .update(cx, |view, window, cx| {
                    view.seek_fraction(fraction, window, cx)
                })
                .is_err()
            {
                return;
            }
            sleep(cx, 33).await;
        }
        tracing::info!("auto scrub-while-playing: drag done");
        sleep(cx, 2000).await;
        handle
            .update(cx, |view, _window, cx| view.stop_for_measurement(cx))
            .ok();
    }

    // `FRAMEEVER_GPUI_AUTO_EDITOR_CLOSE=<secs>`: close the editor that many seconds
    // into playback, through `performClose:` -- the traffic light's own path,
    // so the window's `on_window_should_close` handler and `editor_closed`
    // both run. Proof that a playing editor tears down cleanly.
    // Once only: the reopened editor runs the same code with the same
    // environment, and a second close would be an infinite loop rather than a
    // test.
    static CLOSE_SCENARIO_DONE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    let close_after = std::env::var("FRAMEEVER_GPUI_AUTO_EDITOR_CLOSE")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|_| !CLOSE_SCENARIO_DONE.swap(true, std::sync::atomic::Ordering::SeqCst));

    if let Some(secs) = play_secs {
        cx.update(|cx| cx.activate(true));
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_err()
        {
            return;
        }
        sleep(cx, 200).await;
        if handle
            .update(cx, |view, window, cx| {
                tracing::info!(active = window.is_window_active(), "auto playback focus");
                view.toggle_play(window, cx)
            })
            .is_err()
        {
            return;
        }
        tracing::info!(secs, "auto playback: playing");
        if let Some(close_after) = close_after {
            sleep(cx, (close_after * 1000.0) as u64).await;
            let native = handle
                .update(cx, |_, window, _| platform::native_window(window))
                .ok()
                .flatten();
            tracing::info!(
                close_after,
                "auto playback: closing the editor mid-playback"
            );
            if let Some(native) = &native {
                platform::close_native(native);
            }
            // ...and open it again, to prove the teardown left nothing
            // behind. The second window takes the ordinary path: its own
            // instance, its own pump, its own transport.
            sleep(cx, 2000).await;
            tracing::info!("auto playback: reopening the editor");
            cx.update(|cx| open_editor(project_path, cx));
            return;
        }
        sleep(cx, (secs * 1000.0) as u64).await;
        handle
            .update(cx, |view, _window, cx| view.stop_for_measurement(cx))
            .ok();
    }
}

/// Whether closing an editor window should bring the main window back.
///
/// `restore_main_windows_if_no_editors` (`lib.rs:6242-6262`), transcribed:
/// the main window is reshown only once the last editor of either kind is
/// gone **and no Settings window exists** -- the Tauri arm is
/// `if CapWindowId::Settings.get(app).is_none() { main.show() }`. Closing an
/// editor opened from the Settings recordings page therefore leaves Settings
/// as the frontmost surface (AppKit hands it key status as the editor goes
/// away) rather than revealing main over it. The idle gate is this port's
/// own: during a recording the main window is deliberately hidden and the
/// session observer restores it when the recording ends.
fn reveal_main_after_editor_close(
    editors_left: usize,
    settings_open: bool,
    idle: bool,
    main_closed_by_user: bool,
    keep_hidden: bool,
) -> bool {
    editors_left == 0 && !settings_open && idle && !main_closed_by_user && !keep_hidden
}

fn main_kept_hidden_after_editor_close(
    editors_left: usize,
    settings_open: bool,
    idle: bool,
    main_closed_by_user: bool,
    keep_hidden: bool,
    main_hidden: bool,
) -> bool {
    keep_hidden
        && main_hidden
        && reveal_main_after_editor_close(
            editors_left,
            settings_open,
            idle,
            main_closed_by_user,
            false,
        )
}

fn finish_editor_close(editors_left: usize, settings_open: bool, idle: bool, cx: &mut App) {
    let main_closed_by_user = cx.global::<AppWindows>().main_closed_by_user;
    let keep_hidden = crate::store::GeneralSettings::load().keep_main_hidden_after_editor;
    let main = cx.global::<AppWindows>().main;
    let main_hidden = !main
        .update(cx, |_, window, _| platform::window_is_visible(window))
        .unwrap_or(true);
    tracing::info!(
        main_closed_by_user,
        keep_hidden,
        main_hidden,
        "after the editor closed"
    );
    if reveal_main_after_editor_close(
        editors_left,
        settings_open,
        idle,
        main_closed_by_user,
        keep_hidden,
    ) {
        show_main_window(cx);
        return;
    }
    if main_kept_hidden_after_editor_close(
        editors_left,
        settings_open,
        idle,
        main_closed_by_user,
        keep_hidden,
        main_hidden,
    ) {
        park_idle_camera_preview(cx);
    }
    crate::menus::schedule_dock_sync(cx);
}

/// An editor window is going away. `CapWindowId::Editor`'s `Destroyed` arm
/// drops it from `EditorWindowIds`, disposes the instance, and calls
/// `restore_main_windows_if_no_editors` (`lib.rs:5777-5792`) -- so the main
/// window comes back only once the last editor has closed, and never over an
/// open Settings window ([`reveal_main_after_editor_close`]).
pub fn editor_closed(project_path: &Path, window_id: gpui::WindowId, cx: &mut App) {
    let key = editor_key(project_path);
    let Some(handle) =
        take_editor_window(&mut cx.global_mut::<AppWindows>().editors, &key, window_id)
    else {
        return;
    };

    RecordingSession::global(cx).update(cx, |session, _| {
        if let Some(pending) = session.preparing_studio_editor_mut()
            && editor_key(&pending.project_path) == key
        {
            pending.presentation.closed(window_id);
        }
    });

    handle.update(cx, |view, _, _| view.cancel_preparing()).ok();
    let preparing_joins = cx
        .global_mut::<AppWindows>()
        .preparing_cleanup
        .pending(&key);
    cx.spawn(async move |cx| {
        for joined in preparing_joins {
            if let Err(error) = joined.wait().await {
                tracing::warn!(%error, "Closed preparing editor cleanup failed");
                return;
            }
        }
        cx.update(|cx| {
            cx.global_mut::<AppWindows>()
                .preparing_cleanup
                .prune_completed()
        });
    })
    .detach();

    // `onCleanup(() => { clearTimeout(saveTimer); flushProjectConfig() })`
    // (`ED/context.ts:1246-1252`): a `.cap` closed inside the 250ms save
    // debounce still gets its last edit written.
    if let Ok(pending) = handle.update(cx, |view, _window, _cx| view.pending_save()) {
        pending.borrow_mut().flush();
    }
    let unused_media = handle
        .update(cx, |view, _window, _cx| view.unused_media_request())
        .ok()
        .flatten();
    let instance = handle
        .update(cx, |view, _window, _cx| view.take_instance())
        .ok()
        .flatten();
    if let Some(instance) = instance {
        let refresh =
            gpui_tokio::Tokio::spawn(cx, async move { instance.dispose_with_thumbnail().await });
        let closed = key.clone();
        cx.spawn(async move |cx| {
            let refreshed = refresh.await.unwrap_or(false);
            cx.update(|cx| {
                if refreshed {
                    refresh_library_everywhere(cx);
                }
                clean_unused_media(closed, unused_media, cx);
            });
        })
        .detach();
    }

    restore_after_editor_close(&key, cx);
}

fn clean_unused_media(key: PathBuf, request: Option<crate::unused_media::Request>, cx: &mut App) {
    let Some(request) = request else {
        crate::unused_media::trash_leftovers(key);
        return;
    };
    if let Some(reason) = unused_media_busy(&key, cx) {
        tracing::info!(path = %key.display(), reason, "Kept unused clip media");
        return;
    }
    let (ready_tx, ready_rx) = flume::bounded(1);
    let project = key.clone();
    let spawned = std::thread::Builder::new()
        .name("unused-media".into())
        .spawn(move || {
            let free = crate::unused_media::wait_until_free(&project, &request);
            ready_tx.send((free, request)).ok();
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "Could not start the unused clip media cleanup");
        return;
    }
    cx.spawn(async move |cx| {
        if let Ok((free, request)) = ready_rx.recv_async().await {
            cx.update(|cx| start_unused_media_cleanup(key, request, free, cx));
        }
    })
    .detach();
}

fn unused_media_busy(key: &Path, cx: &App) -> Option<&'static str> {
    let session = RecordingSession::global(cx);
    let session = session.read(cx);
    let windows = cx.global::<AppWindows>();
    crate::unused_media::Busy {
        open_in_editor: windows.editors.iter().any(|(path, _)| path == key),
        deleting: windows.deleting_editors.contains(key),
        recording: session
            .active_project_dir()
            .is_some_and(|path| editor_key(path) == key)
            || session
                .preparing_studio_editor()
                .is_some_and(|pending| editor_key(&pending.project_path) == key),
        exporting: export_in_flight(cx),
    }
    .reason()
}

fn start_unused_media_cleanup(
    key: PathBuf,
    request: crate::unused_media::Request,
    free: bool,
    cx: &mut App,
) {
    if !free {
        tracing::info!(path = %key.display(), reason = "media still in use", "Kept unused clip media");
        return;
    }
    if let Some(reason) = unused_media_busy(&key, cx) {
        tracing::info!(path = %key.display(), reason, "Kept unused clip media");
        return;
    }
    let Some(claim) = crate::unused_media::Claim::take(&key) else {
        return;
    };
    let (done_tx, done_rx) = flume::bounded(1);
    let project = key.clone();
    let spawned = std::thread::Builder::new()
        .name("unused-media".into())
        .spawn(move || {
            let started = std::time::Instant::now();
            let outcome = match frameever_recording::project_lock::ProjectLock::acquire(&project) {
                Ok(_lock) => crate::unused_media::run(&project, &request),
                Err(error) => Err(format!("project in use: {error}")),
            };
            drop(claim);
            let elapsed_ms = started.elapsed().as_millis() as u64;
            match &outcome {
                Ok(outcome) => {
                    let trashed = crate::unused_media::trash_staged(
                        &project,
                        &crate::unused_media::move_to_trash,
                    );
                    tracing::info!(path = %project.display(), ?outcome, ?trashed, elapsed_ms, "Unused clip media cleanup finished");
                }
                Err(error) => {
                    tracing::warn!(path = %project.display(), %error, elapsed_ms, "Unused clip media cleanup failed");
                }
            }
            done_tx
                .send(matches!(
                    outcome,
                    Ok(crate::unused_media::Outcome::Cleaned { .. })
                ))
                .ok();
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "Could not start the unused clip media cleanup");
        return;
    }
    cx.spawn(async move |cx| {
        if done_rx.recv_async().await.unwrap_or(false) {
            cx.update(refresh_library_everywhere);
        }
    })
    .detach();
}

fn take_editor_window(
    editors: &mut Vec<(PathBuf, WindowHandle<EditorWindow>)>,
    key: &Path,
    window_id: gpui::WindowId,
) -> Option<WindowHandle<EditorWindow>> {
    let index = editors
        .iter()
        .position(|(path, handle)| path == key && handle.window_id() == window_id)?;
    Some(editors.remove(index).1)
}

fn restore_after_editor_close(key: &Path, cx: &mut App) {
    let session = RecordingSession::global(cx);
    if session.read(cx).phase == Phase::Idle
        && session
            .read(cx)
            .editor_recording_target()
            .is_some_and(|path| editor_key(&path) == key)
    {
        abort_editor_recording_flow(cx);
    }

    let windows = cx.global::<AppWindows>();
    let editors_left = windows.editors.len() + windows.screenshot_editors.len();
    let settings_open = windows.settings.is_some();
    tracing::info!(
        path = %key.display(),
        editors_left,
        settings_open,
        "editor window closed"
    );
    let session = session.read(cx);
    let capture_safe = session.phase == Phase::Idle || session.capture_stopped_for_editor();
    finish_editor_close(editors_left, settings_open, capture_safe, cx);
}

fn editor_deletion_allowed(
    project_path: &Path,
    handle: WindowHandle<EditorWindow>,
    cx: &App,
) -> Result<(), String> {
    if !crate::library::known_recordings_dirs().iter().any(|root| {
        root.canonicalize()
            .is_ok_and(|root| project_path != root && project_path.starts_with(root))
    }) {
        return Err(t!(
            "This recording is outside the recordings library. Its files were not changed."
        )
        .into());
    }
    let windows = cx.global::<AppWindows>();
    if windows.deleting_editors.contains(project_path) {
        return Err(t!("This recording is already being deleted.").into());
    }
    if !windows
        .editors
        .iter()
        .any(|(path, current)| path == project_path && *current == handle)
    {
        return Err(t!(
            "The editor changed while deletion was being confirmed. The recording was not deleted."
        )
        .into());
    }
    let session = RecordingSession::global(cx);
    if session.read(cx).phase != Phase::Idle || session.read(cx).editor_recording_target().is_some()
    {
        return Err(t!("Finish or cancel the recording before deleting this project.").into());
    }
    let editor = handle
        .read(cx)
        .map_err(|_| t!("The editor has already closed. The recording was not deleted."))?;
    if let Some(reason) = editor.deletion_blocked_reason() {
        return Err(reason.into());
    }
    Ok(())
}

pub(crate) fn request_editor_deletion(
    project_path: PathBuf,
    handle: WindowHandle<EditorWindow>,
    cx: &mut App,
) {
    let key = editor_key(&project_path);
    cx.spawn(async move |cx| {
        if let Err(error) = cx.update(|cx| editor_deletion_allowed(&key, handle, cx)) {
            platform::alert_dialog(t!("Recording retained"), &error);
            return;
        }
        if !platform::confirm_dialog("FrameEver", t!("Are you sure you want to delete this recording?"), t!("Yes"), t!("No"), false) {
            return;
        }
        let prepared = cx.update(|cx| {
            editor_deletion_allowed(&key, handle, cx)?;
            let ownership = frameever_recording::project_lock::ProjectLock::acquire(&key)
                .map_err(|error| t!("This recording is still in use. Finish or cancel what is using it and try again: {error}", error = error))?;
            let windows = cx.global_mut::<AppWindows>();
            windows.deleting_editors.begin(key.clone());
            windows.editors.retain(|(_, current)| *current != handle);
            let result = handle.update(cx, |view, window, cx| {
                let instance = view.prepare_for_deletion(cx)?;
                window.remove_window();
                Ok::<_, String>(instance)
            });
            match result {
                Ok(Ok(instance)) => {
                    restore_after_editor_close(&key, cx);
                    Ok((instance, ownership))
                }
                Ok(Err(error)) => {
                    let windows = cx.global_mut::<AppWindows>();
                    windows.deleting_editors.finish(&key, Err(error.clone()));
                    windows.editors.push((key.clone(), handle));
                    Err(error)
                }
                Err(error) => {
                    let error = t!("Could not close the editor: {error}", error = error);
                    cx.global_mut::<AppWindows>().deleting_editors.finish(&key, Err(error.clone()));
                    Err(error)
                }
            }
        });
        let (instance, ownership) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                platform::alert_dialog(t!("Recording retained"), &error);
                return;
            }
        };
        let deleting = key.clone();
        let task = cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move {
            delete_after_editor_cleanup(
                async move {
                    let held = instance.as_ref().map(Arc::downgrade);
                    release_editor_media(instance).await;
                    if let Some(held) = held {
                        until_let_go(held).await;
                    }
                    drop(ownership);
                    Ok(())
                },
                delete_with_retries(move || crate::library::delete_recording(deleting.clone())),
            ).await
        }));
        let notice = cx.background_executor().timer(std::time::Duration::from_secs(10));
        futures_util::pin_mut!(task, notice);
        let result = match futures_util::future::select(&mut task, &mut notice).await {
            futures_util::future::Either::Left((result, _)) => result,
            futures_util::future::Either::Right(_) => {
                platform::alert_dialog(t!("Deletion is still finishing"), t!("FrameEver is waiting for recording cleanup to finish before completing this deletion."));
                task.await
            }
        }.unwrap_or_else(|error| Err(t!("Recording deletion failed: {error}", error = error)));
        cx.update(|cx| {
            cx.global_mut::<AppWindows>().deleting_editors.finish(&key, result.clone());
            refresh_library_everywhere(cx);
        });
        if result.is_ok() {
            crate::automation::recording_deleted(key.clone());
        }
        if let Err(error) = result {
            tracing::error!(path = %key.display(), %error, "recording deletion failed");
            platform::alert_dialog(t!("Could not delete recording"), &error);
        }
    }).detach();
}

async fn release_editor_media(instance: Option<Arc<frameever_editor::EditorInstance>>) {
    let Some(instance) = instance else {
        return;
    };
    for segment in instance.segment_medias.iter() {
        for audio in [&segment.audio, &segment.system_audio] {
            if let Err(error) = audio.get().await {
                tracing::debug!(%error, "audio reader settled with an error before deletion");
            }
        }
    }
    instance.dispose().await;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryDeleteStep {
    Proceed,
    RefuseInProgress,
    RefuseStillSaving,
    JoinRunningDelete,
}

fn library_delete_step(
    key: &Path,
    active: Option<&Path>,
    deleting: &DeletingProjects,
) -> LibraryDeleteStep {
    if active.is_some_and(|active| editor_key(active) == key)
        || frameever_recording::recovery::is_recording_elsewhere(key)
    {
        return LibraryDeleteStep::RefuseInProgress;
    }
    if crate::library::saving::is_saving(key) {
        return LibraryDeleteStep::RefuseStillSaving;
    }
    if deleting.contains(key) {
        return LibraryDeleteStep::JoinRunningDelete;
    }
    LibraryDeleteStep::Proceed
}

type DeleteOutcome = Result<(), String>;

#[derive(Default)]
pub(crate) struct DeletingProjects {
    running: HashMap<PathBuf, Vec<tokio::sync::oneshot::Sender<DeleteOutcome>>>,
}

impl DeletingProjects {
    fn begin(&mut self, key: PathBuf) {
        self.running.entry(key).or_default();
    }

    fn contains(&self, key: &Path) -> bool {
        self.running.contains_key(key)
    }

    fn join(&mut self, key: &Path) -> Option<tokio::sync::oneshot::Receiver<DeleteOutcome>> {
        let waiters = self.running.get_mut(key)?;
        let (send, receive) = tokio::sync::oneshot::channel();
        waiters.push(send);
        Some(receive)
    }

    fn finish(&mut self, key: &Path, outcome: DeleteOutcome) {
        for waiter in self.running.remove(key).into_iter().flatten() {
            if waiter.send(outcome.clone()).is_err() {
                tracing::debug!(path = %key.display(), "a joined delete stopped waiting");
            }
        }
    }
}

pub(crate) enum LibraryDeleteHold {
    Held {
        key: PathBuf,
        release: Option<gpui::Task<()>>,
    },
    Joined(tokio::sync::oneshot::Receiver<DeleteOutcome>),
}

pub(crate) fn hold_for_library_delete(
    path: &Path,
    cx: &mut App,
) -> Result<LibraryDeleteHold, String> {
    let key = editor_key(path);
    let active = RecordingSession::active_project_dir_in(cx);
    match library_delete_step(
        &key,
        active.as_deref(),
        &cx.global::<AppWindows>().deleting_editors,
    ) {
        LibraryDeleteStep::RefuseInProgress => {
            return Err(t!("This recording is in progress. Stop it before deleting it.").into());
        }
        LibraryDeleteStep::RefuseStillSaving => {
            return Err(t!("This recording is still saving. Delete it once it is saved.").into());
        }
        LibraryDeleteStep::JoinRunningDelete => {
            return cx
                .global_mut::<AppWindows>()
                .deleting_editors
                .join(&key)
                .map(LibraryDeleteHold::Joined)
                .ok_or_else(|| {
                    t!("Its files may be in use. Close what is using them and try again.").into()
                });
        }
        LibraryDeleteStep::Proceed => {}
    }
    let editor = cx
        .global::<AppWindows>()
        .editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| *handle);
    let screenshot_editor = cx
        .global::<AppWindows>()
        .screenshot_editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| *handle);
    let mut release = None;
    if let Some(handle) = editor {
        if let Some(reason) = handle
            .read(cx)
            .ok()
            .and_then(|editor| editor.deletion_blocked_reason())
        {
            return Err(reason.into());
        }
        let windows = cx.global_mut::<AppWindows>();
        windows.deleting_editors.begin(key.clone());
        windows.editors.retain(|(_, current)| *current != handle);
        let closed = handle.update(cx, |view, window, cx| {
            let instance = view.prepare_for_deletion(cx)?;
            window.remove_window();
            Ok::<_, String>(instance)
        });
        match closed {
            Ok(Ok(instance)) => {
                restore_after_editor_close(&key, cx);
                let disposing = gpui_tokio::Tokio::spawn(cx, release_editor_media(instance));
                release = Some(cx.background_executor().spawn(async move {
                    if disposing.await.is_err() {
                        tracing::warn!("the editor's media release ended early");
                    }
                }));
            }
            Ok(Err(error)) => {
                let windows = cx.global_mut::<AppWindows>();
                windows.deleting_editors.finish(&key, Err(error.clone()));
                windows.editors.push((key.clone(), handle));
                return Err(error);
            }
            Err(error) => {
                let error = t!("Could not close the editor: {error}", error = error);
                cx.global_mut::<AppWindows>()
                    .deleting_editors
                    .finish(&key, Err(error.clone()));
                return Err(error);
            }
        }
    } else {
        cx.global_mut::<AppWindows>()
            .deleting_editors
            .begin(key.clone());
        if let Some(handle) = screenshot_editor {
            release = handle
                .update(cx, |view, window, _| {
                    let renderer = view.prepare_for_deletion();
                    window.remove_window();
                    renderer
                })
                .ok()
                .flatten();
            screenshot_editor_closed(&key, cx);
        }
    }
    Ok(LibraryDeleteHold::Held { key, release })
}

pub(crate) fn finish_library_delete(key: &Path, outcome: Result<(), String>, cx: &mut App) {
    cx.global_mut::<AppWindows>()
        .deleting_editors
        .finish(key, outcome);
}

const MEDIA_RELEASE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
const MEDIA_RELEASE_POLL: std::time::Duration = std::time::Duration::from_millis(25);
const DELETE_RETRIES: u32 = 3;
const DELETE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(250);

async fn until_let_go<T>(held: std::sync::Weak<T>) {
    let deadline = std::time::Instant::now() + MEDIA_RELEASE_WAIT;
    while held.strong_count() > 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(MEDIA_RELEASE_POLL).await;
    }
    if held.strong_count() > 0 {
        tracing::warn!("the editor media is still held; deleting anyway");
    }
}

async fn delete_with_retries<F>(mut delete: impl FnMut() -> F) -> Result<(), String>
where
    F: Future<Output = Result<(), String>>,
{
    let mut attempt = 0;
    loop {
        match delete().await {
            Err(error) if attempt < DELETE_RETRIES => {
                attempt += 1;
                tracing::info!(%error, attempt, "recording deletion refused; trying again");
                tokio::time::sleep(DELETE_RETRY_DELAY).await;
            }
            result => return result,
        }
    }
}

async fn delete_after_editor_cleanup(
    cleanup: impl Future<Output = Result<(), String>>,
    delete: impl Future<Output = Result<(), String>>,
) -> Result<(), String> {
    cleanup.await?;
    delete.await
}

/// `addExistingRecordingToEditor` ends with `EditorInstances::remove(window)`
/// and the sidebar reloads the webview (`ClipsSidebar.tsx:513-517`,
/// `import.rs:1892`): the same bundle, re-read from disk. The native
/// spelling: tear this editor window down -- discarding its pending config
/// write, which is older than what the import just wrote -- and open a fresh
/// one on the same path. The registry entry goes first so `open_editor` does
/// not just refocus the dying window, and the main window never flashes in
/// between.
pub fn reload_editor(project_path: &Path, cx: &mut App) {
    let key = editor_key(project_path);
    if cx.global::<AppWindows>().deleting_editors.contains(&key) {
        return;
    }
    let handle = {
        let editors = &mut cx.global_mut::<AppWindows>().editors;
        let index = editors.iter().position(|(path, _)| path == &key);
        index.map(|index| editors.remove(index).1)
    };
    let transform = handle.and_then(|handle| {
        handle
            .update(cx, |view, _window, _cx| view.timeline_transform())
            .ok()
    });
    let media = handle.and_then(|handle| {
        handle
            .update(cx, |view, _window, _cx| view.timeline_media())
            .ok()
    });

    if let Some(handle) = handle {
        if let Ok(pending) = handle.update(cx, |view, _window, _cx| view.pending_save()) {
            pending.borrow_mut().discard();
        }
        let instance = handle
            .update(cx, |view, _window, _cx| view.take_instance())
            .ok()
            .flatten();
        if let Some(instance) = instance {
            gpui_tokio::Tokio::spawn(cx, async move { instance.dispose().await }).detach();
        }
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }

    tracing::info!(path = %key.display(), "reloading editor after import");
    open_editor(key.clone(), cx);
    if let Some(handle) = editor_window_handle(&key, cx) {
        handle
            .update(cx, |view, _window, _cx| {
                if let Some(transform) = transform {
                    view.restore_timeline_transform(transform);
                }
                if let Some(media) = media {
                    view.adopt_timeline_media(media);
                }
            })
            .ok();
    }
}

/// `editor_window_for_path` (`src-tauri/src/windows.rs:3699-3706`): the live
/// editor window for a `.cap` bundle, by the same path identity the registry
/// keys on.
fn editor_window_handle(project_path: &Path, cx: &App) -> Option<WindowHandle<EditorWindow>> {
    let key = editor_key(project_path);
    cx.global::<AppWindows>()
        .editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| *handle)
}

/// `hideEditorForPicker` (`ClipsSidebar.tsx:337-341`) --
/// `getCurrentWindow().hide()` on the editor, with the same detached-task rule
/// every other native show/hide in this file follows.
fn hide_editor_window(project_path: &Path, cx: &mut App) {
    let Some(handle) = editor_window_handle(project_path, cx) else {
        return;
    };
    let native = handle
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::hide_native(native);
            tracing::info!("editor window hidden for picker");
        }
        cx.update(crate::menus::schedule_dock_sync);
    })
    .detach();
}

/// The `unminimize()/show()/set_focus()` triple both Tauri finish paths run on
/// the target editor (`src-tauri/src/recording.rs:3231-3237, 3268-3274`) --
/// `makeKeyAndOrderFront:` covers all three here, plus the display-link kick
/// every reshow in this app needs.
fn reveal_editor_window(project_path: &Path, cx: &mut App) {
    let Some(handle) = editor_window_handle(project_path, cx) else {
        return;
    };
    let native = handle
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |cx| {
        if let Some(native) = &native {
            platform::show_native(native);
        }
        cx.update(|cx| {
            cx.activate(true);
            handle
                .update(cx, |_, window, cx| {
                    window.activate_window();
                    platform::kick_display_link(window);
                    cx.notify();
                    window.refresh();
                })
                .ok();
            crate::menus::schedule_dock_sync(cx);
        });
    })
    .detach();
}

/// `editor_window.set_content_protected(...)` around a recording
/// (`src-tauri/src/recording.rs:1775-1780`), released with the same
/// end-of-recording timing as [`set_teleprompter_content_protection`] and for
/// the same reason: a permanently excluded window is invisible on
/// capture-based displays.
fn set_editor_content_protection(project_path: &Path, hidden: bool, cx: &mut App) {
    let Some(handle) = editor_window_handle(project_path, cx) else {
        return;
    };
    let native = handle
        .update(cx, |_, window, _| platform::native_window(window))
        .ok()
        .flatten();
    cx.spawn(async move |_| {
        if let Some(native) = &native {
            let sharing = platform::set_window_capture_hidden(native, hidden);
            tracing::info!(hidden, sharing, "editor content protection");
        }
    })
    .detach();
}

/// A recording that carried an editor target came to rest --
/// `apply_post_studio_editor_behaviour`'s editor arm plus the cancelled/failed
/// fallback (`src-tauri/src/recording.rs:3225-3287`), fused because the gpui
/// session observer is the one place both outcomes land.
///
/// * Clean studio stop (`recording` is `Some`): reveal the target editor and
///   hand it the finished bundle -- the native spelling of the
///   `EditorRecordingAdded` event whose editor-side listener runs
///   `addExistingRecordingToEditor` + `deleteRecordingDirectory` + reload
///   (`Editor.tsx:312-335`).
/// * Cancelled, deleted or failed (`None`): just reveal the editor, exactly
///   what the stop-cleanup fallback does.
/// * Editor window already closed: the Tauri event fires into a torn-down
///   webview and the capture stays in the library as its own project; same
///   here, except the main window is reshown (rescanning Recents on the way,
///   so the orphaned capture is visible) rather than left suppressed -- over
///   there the window merely stays minimized, here it was hidden outright and
///   leaving it hidden would leave the app with no window at all.
fn editor_recording_finished(editor_path: PathBuf, recording: Option<PathBuf>, cx: &mut App) {
    cx.global_mut::<AppWindows>().editor_hidden_for_picker = None;
    cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, cx| {
        view.cancel_deep_link_start();
        view.clear_target(cx);
        cx.notify();
    })
    .ok();
    set_editor_content_protection(&editor_path, false, cx);

    let Some(handle) = editor_window_handle(&editor_path, cx) else {
        tracing::warn!(
            editor = %editor_path.display(),
            recording = ?recording.as_ref().map(|path| path.display().to_string()),
            "editor recording finished but its editor window is gone; \
             the capture stays in the library"
        );
        show_main_window(cx);
        return;
    };

    reveal_editor_window(&editor_path, cx);

    if let Some(recording_dir) = recording {
        handle
            .update(cx, |view, window, cx| {
                view.append_recorded_clip(recording_dir, window, cx)
            })
            .ok();
    }
}

/// An editor-flow start that never reached the session (the pre-flight bails
/// in `start_recording_with_target`): put everything back the way a cancelled
/// picker would -- target cleared, editor revealed. Without this the editor
/// would stay hidden forever, since no phase transition is coming.
pub fn abort_editor_recording_flow(cx: &mut App) {
    let session = RecordingSession::global(cx);
    if session.read(cx).phase != Phase::Idle || session.read(cx).editor_recording_target().is_none()
    {
        return;
    }
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, _| view.cancel_deep_link_start())
        .ok();
    let Some(editor_path) = session.update(cx, |session, cx| {
        let target = session.take_editor_recording_target();
        cx.notify();
        target
    }) else {
        return;
    };
    restore_arranged_windows(cx);
    close_target_overlays(cx);
    cx.global_mut::<AppWindows>().editor_hidden_for_picker = None;
    cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _, cx| {
        view.cancel_deep_link_start();
        view.clear_target(cx);
        cx.notify();
    })
    .ok();
    hide_main_window(cx);
    tracing::info!(path = %editor_path.display(), "editor recording flow aborted before start");
    if let Some(handle) = editor_window_handle(&editor_path, cx) {
        hide_main_and_park_camera_preview(cx);
        handle
            .update(cx, |view, _, cx| view.editor_picker_dismissed(cx))
            .ok();
        reveal_editor_window(&editor_path, cx);
    } else {
        show_main_window(cx);
    }
}

/// The tray's Record Display / Record Window / Record Area.
///
/// `crate::open_target_picker(&app, RecordingTargetMode::*)` over there, which
/// sets the target mode on the main window and opens the overlays; here the
/// main window owns that state, and the window is picked by hovering.
pub fn arm_target_mode(kind: crate::main_window::TargetType, purpose: PickerPurpose, cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, _window, cx| view.arm_picker(kind, purpose, cx))
        .ok();
}

pub fn switch_overlay_target(kind: crate::main_window::TargetType, cx: &mut App) {
    let main = cx.global::<AppWindows>().main;
    if let Err(error) = main.update(cx, |view, _window, cx| view.switch_overlay_target(kind, cx)) {
        tracing::warn!(%error, "could not switch the capture target");
    }
}

fn camera_window_number(cx: &mut App) -> Option<isize> {
    let handle = cx.global::<AppWindows>().camera?;
    handle
        .update(cx, |_, window, _| platform::window_number(window))
        .ok()
        .flatten()
}

fn window_logical_bounds_on_display(
    window: &scap_targets::Window,
) -> Option<scap_targets::bounds::LogicalBounds> {
    if let Some(display) = window.display()
        && let Some(display_bounds) = display.raw_handle().logical_bounds()
        && let Some(relative) = window.display_relative_logical_bounds()
    {
        return Some(scap_targets::bounds::LogicalBounds::new(
            scap_targets::bounds::LogicalPosition::new(
                display_bounds.position().x() + relative.position().x(),
                display_bounds.position().y() + relative.position().y(),
            ),
            relative.size(),
        ));
    }
    window.raw_handle().logical_bounds()
}

/// Where the bar goes, from `fake_window.rs`: centered under a window target
/// (48px up from its bottom edge), bottom-center of the recorded display
/// otherwise (120px up).
fn controls_origin(config: &StartConfig) -> (f64, f64) {
    use frameever_recording::sources::screen_capture::ScreenCaptureTarget;

    let width = CONTROLS_WIDTH as f64;
    let height = CONTROLS_HEIGHT as f64;

    if let ScreenCaptureTarget::Window { id } = &config.target
        && let Some(window) = scap_targets::Window::from_id(id)
        && let Some(bounds) = window_logical_bounds_on_display(&window)
    {
        let x = bounds.position().x() + (bounds.size().width() - width) / 2.;
        let y = bounds.position().y() + bounds.size().height() - height - TARGET_CONTROLS_OFFSET_Y;
        return (x, y);
    }

    let display = config
        .target
        .display()
        .or_else(scap_targets::Display::get_containing_cursor)
        .unwrap_or_else(scap_targets::Display::primary);

    match display.raw_handle().logical_bounds() {
        Some(bounds) => (
            bounds.position().x() + (bounds.size().width() - width) / 2.,
            bounds.position().y() + bounds.size().height() - height - CONTROLS_BOTTOM_OFFSET,
        ),
        None => (0., 0.),
    }
}

pub fn controls_window_height(issue: bool, options: bool) -> f32 {
    let issue_room = if issue {
        CONTROLS_HEIGHT - CONTROLS_BAR_HEIGHT
    } else {
        0.
    };
    let options_room = if options { CONTROLS_OPTIONS_HEIGHT } else { 0. };
    CONTROLS_BAR_HEIGHT + issue_room + options_room
}

const AREA_CONTROLS_GAP: f32 = 12.;

fn area_bar_bounds(area: Bounds<Pixels>, work: Bounds<Pixels>) -> Bounds<Pixels> {
    let bar = px(CONTROLS_BAR_HEIGHT);
    let gap = px(AREA_CONTROLS_GAP);
    let below = area.bottom() + gap;
    let above = area.origin.y - gap - bar;
    let y = if below + bar <= work.bottom() {
        below
    } else if above >= work.origin.y {
        above
    } else {
        area.bottom() - px(TARGET_CONTROLS_OFFSET_Y as f32) - bar
    };
    let x = area.origin.x + (area.size.width - px(CONTROLS_WIDTH)) / 2.;
    fit_window_bounds(
        Bounds {
            origin: point(x, y),
            size: size(px(CONTROLS_WIDTH), bar),
        },
        work,
    )
}

fn area_bounds_on_screen(config: &StartConfig) -> Option<Bounds<Pixels>> {
    use frameever_recording::sources::screen_capture::ScreenCaptureTarget;
    let ScreenCaptureTarget::Area { bounds, .. } = &config.target else {
        return None;
    };
    let display = capture_display_bounds(&config.target.display()?)?;
    Some(Bounds {
        origin: point(
            display.origin.x + px(bounds.position().x() as f32),
            display.origin.y + px(bounds.position().y() as f32),
        ),
        size: size(
            px(bounds.size().width() as f32),
            px(bounds.size().height() as f32),
        ),
    })
}

fn remembered_controls_bounds(
    remembered: Option<(f64, f64)>,
    mut preferred: Bounds<Pixels>,
    available: Bounds<Pixels>,
) -> Bounds<Pixels> {
    if let Some((x, y)) = remembered.filter(|(x, y)| x.is_finite() && y.is_finite()) {
        preferred.origin = point(px(x as f32), px(y as f32));
    }
    fit_window_bounds(preferred, inset_work_area(available))
}

fn resized_controls_bounds(
    current: Bounds<Pixels>,
    height: f32,
    available: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let height = px(height).min(available.size.height);
    Bounds {
        origin: point(
            current.origin.x,
            (current.bottom() - height).max(available.origin.y),
        ),
        size: size(current.size.width, height),
    }
}

pub(crate) fn fit_controls_height(
    native: &platform::NativeWindow,
    height: f32,
    available: Option<Bounds<Pixels>>,
) {
    #[cfg(target_os = "macos")]
    {
        let _ = available;
        let (x, y, width, _) = platform::window_frame(native);
        if width > 0. {
            platform::set_window_frame(native, x, y, width, f64::from(height));
        }
    }
    #[cfg(windows)]
    {
        let (x, y, width, current) = platform::window_logical_frame(native);
        if width <= 0. {
            return;
        }
        let current = Bounds {
            origin: point(px(x as f32), px(y as f32)),
            size: size(px(width as f32), px(current as f32)),
        };
        let fallback = Bounds {
            origin: point(current.origin.x, current.bottom() - px(height)),
            size: size(current.size.width, px(height)),
        };
        let bounds = available
            .map(|available| resized_controls_bounds(current, height, available))
            .unwrap_or(fallback);
        platform::set_window_logical_frame(
            native,
            f32::from(bounds.origin.x).into(),
            f32::from(bounds.origin.y).into(),
            f32::from(bounds.size.width).into(),
            f32::from(bounds.size.height).into(),
        );
    }
}

#[cfg(test)]
thread_local! {
    static TEST_CONTROLS_OPEN_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Open the bar. Returns the native window number for capture exclusion.
fn open_controls(
    config: &StartConfig,
    session: Entity<RecordingSession>,
    cx: &mut App,
) -> anyhow::Result<scap_targets::WindowId> {
    #[cfg(test)]
    if TEST_CONTROLS_OPEN_FAILURE.with(|failure| failure.replace(false)) {
        anyhow::bail!("injected native failure");
    }
    let (x, y) = controls_origin(config);
    let bounds = Bounds {
        origin: point(
            px(x as f32),
            px(y as f32 + CONTROLS_HEIGHT - CONTROLS_BAR_HEIGHT),
        ),
        size: size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)),
    };
    let display = config
        .target
        .display()
        .or_else(scap_targets::Display::get_containing_cursor)
        .or_else(|| Some(scap_targets::Display::primary()));
    let area = area_bounds_on_screen(config);
    let remembered = crate::store::load()
        .controls_position
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .filter(|_| area.is_none());
    let remembered_display = remembered.and_then(|(x, y)| {
        cx.displays().into_iter().find(|display| {
            display
                .visible_bounds()
                .contains(&point(px(x as f32), px(y as f32)))
        })
    });
    let display_id = remembered_display
        .as_ref()
        .map(|display| display.id())
        .or_else(|| gpui_display_id(display.as_ref(), cx));
    let available = remembered_display
        .as_ref()
        .map(|display| display.visible_bounds())
        .or_else(|| display_work_area(display.as_ref(), cx));
    let bounds = match (area, available) {
        (Some(area), Some(available)) => area_bar_bounds(area, inset_work_area(available)),
        (None, Some(available)) => remembered_controls_bounds(remembered, bounds, available),
        (_, None) => bounds,
    };
    let has_microphone = config.microphone.is_some();

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            // No titlebar at all: with one, the panel still draws standard
            // window buttons floating in the transparent top of the window.
            titlebar: None,
            // Non-activating panel: clickable without pulling focus from the
            // app being recorded -- the tauri_nspanel behavior.
            kind: WindowKind::PopUp,
            focus: false,
            show: true,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| ControlsWindow::new(session, has_microphone, window, cx)),
    );

    match handle {
        Ok(handle) => {
            cx.global_mut::<AppWindows>().controls = Some(handle);
            // Panel treatment AFTER open_window returns: inside the builder
            // closure the platform window is not finished and gpui's own
            // PopUp setup would override the level.
            let (number, native) = handle
                .update(cx, |_, window, _| {
                    platform::apply_panel_behavior(
                        window,
                        platform::PanelBehavior {
                            level: platform::recording_controls_level(),
                            join_all_spaces: true,
                            // `.shadow(false)` in the Tauri builder: the bar
                            // draws its own shadow-free card.
                            shadow: false,
                        },
                    );
                    // `order_front_regardless` in the Tauri flow: front without
                    // taking key status from the app being recorded.
                    platform::show_window_without_focus(window);
                    (
                        platform::window_number(window),
                        platform::native_window(window),
                    )
                })
                .map_err(|error| {
                    anyhow::anyhow!("could not configure recording controls: {error}")
                })?;
            #[cfg(windows)]
            if let Some(native) = native.as_ref()
                && let Err(error) = platform::prepare_recording_panel(native)
            {
                tracing::error!(%error, "recording controls could not stay non-activating");
                return Err(error.into());
            }
            remove_popup_window_chrome(native, cx);
            let number = number.ok_or_else(|| {
                anyhow::anyhow!("recording controls have no capture-exclusion window id")
            })?;
            number
                .to_string()
                .parse()
                .map_err(|error| anyhow::anyhow!("invalid recording controls window id: {error}"))
        }
        Err(error) => {
            tracing::error!("recording controls window failed to open: {error:#}");
            Err(error)
        }
    }
}

/// Hide the pickers before a screenshot grab, the way `take_screenshot` hides
/// TargetSelectOverlay / CaptureArea / ModeSelect (`recording.rs:2876-2895`):
/// an overlay still on screen would be in the shot. Returns whether anything
/// was up -- the caller's cue to wait the same 150ms the Tauri command waits.
pub fn prepare_for_screenshot_capture(cx: &mut App) -> bool {
    if cx.global::<AppWindows>().overlays.is_empty() {
        return false;
    }
    let purpose = TargetSelect::global(cx).read(cx).purpose;
    cx.global_mut::<AppWindows>()
        .camera_park
        .release_for_screenshot(purpose);
    keep_arranged_windows(cx);
    close_target_overlays(cx);
    true
}

pub fn screenshot_saved(cx: &mut App) {
    crate::tray::refresh_previous(cx);
    refresh_open_library(cx);
}

/// A screenshot finished (`Some` PNG path) or failed (`None`): refresh every
/// surface that lists screenshots -- the `NewScreenshotAdded` listeners in
/// the Tauri app -- and open the screenshot editor on the new bundle, the
/// `automationShouldOpenScreenshotEditor` default. A failure reveals the main
/// window if the picker had hidden it, since nothing else will.
pub fn screenshot_finished(
    captured: Option<PathBuf>,
    rules: crate::automation::ScreenshotRules,
    cx: &mut App,
) {
    let Some(png) = captured else {
        let hidden = std::mem::take(&mut cx.global_mut::<AppWindows>().main_hidden_for_picker);
        if hidden && RecordingSession::global(cx).read(cx).phase == Phase::Idle {
            show_main_window(cx);
        }
        return;
    };

    screenshot_saved(cx);

    let behaviour = crate::store::GeneralSettings::load().post_screenshot_behaviour;
    if behaviour == crate::store::PostScreenshotBehaviour::ShowCard
        && !rules.deletes
        && let Some(bundle) = screenshot_editor::resolve_bundle(&png)
    {
        crate::result_card::show(bundle, None, cx);
    }
    if behaviour.copies() {
        platform::copy_image_to_clipboard(png.clone(), None, cx);
    }

    if rules
        .editor_choice
        .unwrap_or_else(|| behaviour.opens_editor())
    {
        // The editor owns the foreground now, the way a stopped studio
        // recording hands off to the video editor; `screenshot_editor_closed`
        // brings the main window back.
        cx.global_mut::<AppWindows>().main_hidden_for_picker = false;
        open_screenshot_editor(png, cx);
        return;
    }

    // Copy or save only: put the main window back only if it was actually on
    // screen before the picker hid it, so a shortcut pressed from another app
    // leaves that app in front.
    let windows = cx.global_mut::<AppWindows>();
    let hidden = std::mem::take(&mut windows.main_hidden_for_picker);
    let was_visible = std::mem::take(&mut windows.main_visible_before_picker);
    if hidden && was_visible && RecordingSession::global(cx).read(cx).phase == Phase::Idle {
        show_main_window(cx);
    }
}

pub fn delete_screenshot_for_automation(bundle: &Path, cx: &mut App) -> Result<(), String> {
    let key = editor_key(bundle);
    if cx
        .global::<AppWindows>()
        .screenshot_editors
        .iter()
        .any(|(path, _)| editor_key(path) == key)
    {
        return Err("The screenshot is open in an editor".to_string());
    }
    crate::library::delete_screenshot(bundle)?;
    refresh_library_everywhere(cx);
    Ok(())
}

fn automation_delete_refusal(
    key: &Path,
    recording: &[PathBuf],
    editor_open: bool,
    deleting: &DeletingProjects,
) -> Option<&'static str> {
    if recording.iter().any(|path| editor_key(path) == key)
        || frameever_recording::recovery::is_recording_elsewhere(key)
    {
        Some("The recording is still being recorded")
    } else if crate::library::saving::is_saving(key) {
        Some("The recording is still saving")
    } else if editor_open {
        Some("The recording is open in an editor")
    } else if deleting.contains(key) {
        Some("The recording is already being deleted")
    } else {
        None
    }
}

pub fn delete_recording_for_automation(
    project: &Path,
    cx: &mut App,
) -> gpui::Task<Result<(), String>> {
    let key = editor_key(project);
    let session = RecordingSession::global(cx).read(cx);
    let recording: Vec<PathBuf> = [
        session.active_project_dir().map(Path::to_path_buf),
        session
            .preparing_studio_editor()
            .map(|pending| pending.project_path.clone()),
        session.editor_recording_target(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let windows = cx.global::<AppWindows>();
    let editor_open = windows.editors.iter().any(|(path, _)| *path == key);
    if let Some(reason) =
        automation_delete_refusal(&key, &recording, editor_open, &windows.deleting_editors)
    {
        return gpui::Task::ready(Err(reason.to_string()));
    }
    cx.global_mut::<AppWindows>()
        .deleting_editors
        .begin(key.clone());
    let doomed = key.clone();
    let deletion = gpui_tokio::Tokio::spawn(
        cx,
        delete_with_retries(move || crate::library::delete_recording(doomed.clone())),
    );
    cx.spawn(async move |cx| {
        let outcome = deletion
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
        cx.update(|cx| {
            finish_library_delete(&key, outcome.clone(), cx);
            refresh_library_everywhere(cx);
        });
        outcome
    })
}

pub fn apply_preset_for_automation(
    project: &Path,
    config: &serde_json::Value,
    cx: &mut App,
) -> Result<(), String> {
    let Some(handle) = editor_window_handle(project, cx) else {
        return crate::automation::write_preset(project, config);
    };
    handle
        .update(cx, |editor, window, cx| {
            editor.apply_preset_config(config, window, cx)
        })
        .map_err(|_| "The editor window closed before the preset was applied".to_string())?
}

/// Open (or focus) the screenshot editor for a bundle -- the
/// `ShowCapWindow::ScreenshotEditor` arm: 1240x800, min 800x600, centered,
/// reused per path. Accepts the PNG or the `.cap` directory.
///
/// Must be reached through `cx.defer` from anything inside an entity update:
/// opening a window paints it synchronously and would double-lease the caller.
pub fn open_screenshot_editor(path: PathBuf, cx: &mut App) {
    if refuse_older_project(&path, cx) {
        return;
    }
    let Some(bundle) = screenshot_editor::resolve_bundle(&path) else {
        tracing::error!(path = %path.display(), "not a screenshot bundle; not opening the editor");
        return;
    };
    let key = editor_key(&bundle);

    if let Some(handle) = cx
        .global::<AppWindows>()
        .screenshot_editors
        .iter()
        .find(|(existing, _)| existing == &key)
        .map(|(_, handle)| *handle)
    {
        tracing::info!(
            path = %key.display(),
            "screenshot editor already open for this bundle; focusing it"
        );
        let native = handle
            .update(cx, |_, window, _| platform::native_window(window))
            .ok()
            .flatten();
        cx.spawn(async move |cx| {
            if let Some(native) = &native {
                platform::show_native(native);
            }
            cx.update(|cx| bring_screenshot_editor_forward(handle, cx));
        })
        .detach();
        hide_main_window(cx);
        return;
    }

    let (bounds, display_id) = opening_window_placement(
        size(
            px(screenshot_editor::SCREENSHOT_EDITOR_WIDTH),
            px(screenshot_editor::SCREENSHOT_EDITOR_HEIGHT),
        ),
        cx,
    );

    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("FrameEver Screenshot Editor".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(fitted_window_min_size(
                size(
                    px(screenshot_editor::SCREENSHOT_EDITOR_MIN_WIDTH),
                    px(screenshot_editor::SCREENSHOT_EDITOR_MIN_HEIGHT),
                ),
                bounds,
            )),
            ..Default::default()
        },
        {
            let key = key.clone();
            move |window, cx| cx.new(|cx| ScreenshotEditorWindow::new(key, window, cx))
        },
    );

    let handle = match handle {
        Ok(handle) => handle,
        Err(error) => {
            tracing::error!("screenshot editor window failed to open: {error:#}");
            return;
        }
    };

    cx.global_mut::<AppWindows>()
        .screenshot_editors
        .push((key.clone(), handle));
    handle
        .update(cx, |_, window, _| {
            platform::kick_display_link(window);
            tracing::info!(
                number = platform::window_number(window),
                path = %key.display(),
                "screenshot editor window opened"
            );
        })
        .ok();

    hide_main_window(cx);
    // A global shortcut fires while another app is frontmost, and a window
    // opened by an inactive app lands behind that app's windows: the editor
    // only showed up once Cap was clicked.
    cx.defer(move |cx| bring_screenshot_editor_forward(handle, cx));
    prewarm_shared_wgpu_device(cx);
    screenshot_editor::load_screenshot_project(key, handle, cx);
}

fn bring_screenshot_editor_forward(handle: WindowHandle<ScreenshotEditorWindow>, cx: &mut App) {
    cx.activate(true);
    handle
        .update(cx, |_, window, cx| {
            window.activate_window();
            platform::kick_display_link(window);
            cx.notify();
        })
        .ok();
}

/// The screenshot editor's Delete finished: drop the window (its pending
/// write is for a bundle that no longer exists), refresh every surface that
/// lists screenshots, and run the ordinary closed bookkeeping.
pub fn close_screenshot_editor_after_delete(bundle: &Path, cx: &mut App) {
    let key = editor_key(bundle);
    let handle = cx
        .global::<AppWindows>()
        .screenshot_editors
        .iter()
        .find(|(path, _)| path == &key)
        .map(|(_, handle)| *handle);
    if let Some(handle) = handle {
        if let Ok(pending) = handle.update(cx, |view, _window, _cx| view.pending_save()) {
            pending.borrow_mut().discard();
        }
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    screenshot_editor_closed(&key, cx);
    refresh_screenshot_surfaces(cx);
}

pub fn refresh_screenshot_surfaces(cx: &mut App) {
    crate::tray::refresh_previous(cx);
    refresh_open_library(cx);
}

/// A screenshot editor window is going away: flush its pending config write
/// and bring the main window back once the last editor of either kind closes
/// -- the same `Destroyed` arm `editor_closed` mirrors.
pub fn screenshot_editor_closed(bundle: &Path, cx: &mut App) {
    let key = editor_key(bundle);
    let handle = {
        let editors = &mut cx.global_mut::<AppWindows>().screenshot_editors;
        let index = editors.iter().position(|(path, _)| path == &key);
        index.map(|index| editors.remove(index).1)
    };

    if let Some(handle) = handle
        && let Ok(pending) = handle.update(cx, |view, _window, _cx| view.pending_save())
    {
        pending.borrow_mut().flush();
    }

    let windows = cx.global::<AppWindows>();
    let editors_left = windows.editors.len() + windows.screenshot_editors.len();
    let settings_open = windows.settings.is_some();
    tracing::info!(
        path = %key.display(),
        editors_left,
        settings_open,
        "screenshot editor window closed"
    );
    let idle = RecordingSession::global(cx).read(cx).phase == Phase::Idle;
    finish_editor_close(editors_left, settings_open, idle, cx);
}

fn copy_instant_recording(project: &Path, cx: &mut App) {
    let output = crate::library::instant_output_path(project);
    if let Err(error) = platform::copy_file_to_clipboard(&output, cx) {
        tracing::error!(path = %output.display(), "copying the Instant recording failed: {error}");
    }
}

pub fn auto_library_play(spec: String, cx: &mut App) {
    show_library(cx);
    if let Some(library) = cx.global::<AppWindows>().library {
        library
            .update(cx, |view, window, cx| {
                view.auto_library_play(spec, window, cx);
            })
            .ok();
    }
}

pub fn refresh_library_everywhere(cx: &mut App) {
    refresh_open_library(cx);
    crate::tray::refresh_previous(cx);
}

#[cfg(windows)]
pub fn refresh_after_background_save(cx: &mut App) {
    refresh_library_everywhere(cx);
    let main = cx.global::<AppWindows>().main;
    main.update(cx, |view, window, cx| {
        view.refresh_recovery_prompt(window, cx)
    })
    .ok();
}

fn close_controls(session: &Entity<RecordingSession>, cx: &mut App) {
    if let Some(handle) = cx.global_mut::<AppWindows>().controls.take() {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    session.update(cx, |session, cx| session.set_controls_open(false, cx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{DEFAULT_EXCLUDED_WINDOW_TITLES, WindowExclusion, default_excluded_windows};

    #[test]
    fn each_instant_outcome_decides_the_copy_and_the_window() {
        use crate::store::PostInstantBehaviour;
        let after = |instant| recording_finish(None, Some(instant), None);
        assert_eq!(
            after(PostInstantBehaviour::ShowLibrary),
            RecordingFinish {
                copy_instant: false,
                next: AfterRecording::ShowLibrary
            }
        );
        assert_eq!(
            after(PostInstantBehaviour::CopyFile),
            RecordingFinish {
                copy_instant: true,
                next: AfterRecording::StayHidden
            }
        );
        assert_eq!(
            after(PostInstantBehaviour::DoNothing),
            RecordingFinish {
                copy_instant: false,
                next: AfterRecording::StayHidden
            }
        );
    }

    #[test]
    fn studio_outcomes_ignore_the_instant_setting() {
        use crate::store::PostStudioBehaviour;
        let after = |studio| recording_finish(Some(studio), None, None).next;
        assert_eq!(
            after(PostStudioBehaviour::OpenEditor),
            AfterRecording::OpenEditor
        );
        assert_eq!(
            after(PostStudioBehaviour::ShowOverlay),
            AfterRecording::ShowMain
        );
        assert_eq!(
            after(PostStudioBehaviour::DoNothing),
            AfterRecording::StayHidden
        );
        assert_eq!(
            recording_finish(None, None, None).next,
            AfterRecording::ShowMain
        );
        assert!(!recording_finish(Some(PostStudioBehaviour::OpenEditor), None, None).copy_instant);
    }

    #[test]
    fn show_card_shows_the_result_card_and_nothing_else() {
        use crate::store::{PostInstantBehaviour, PostStudioBehaviour};
        assert_eq!(
            recording_finish(Some(PostStudioBehaviour::ShowCard), None, None).next,
            AfterRecording::ShowCard
        );
        assert_eq!(
            recording_finish(None, Some(PostInstantBehaviour::ShowCard), None),
            RecordingFinish {
                copy_instant: false,
                next: AfterRecording::ShowCard
            }
        );
    }

    #[test]
    fn a_deleted_recording_reopens_the_main_window_only_when_asked() {
        use crate::store::{PostDeletionBehaviour, PostStudioBehaviour};
        assert_eq!(
            recording_finish(None, None, Some(PostDeletionBehaviour::DoNothing)).next,
            AfterRecording::StayHidden
        );
        assert_eq!(
            recording_finish(
                None,
                None,
                Some(PostDeletionBehaviour::ReopenRecordingWindow)
            )
            .next,
            AfterRecording::ShowMain
        );
        assert_eq!(
            recording_finish(
                Some(PostStudioBehaviour::OpenEditor),
                None,
                Some(PostDeletionBehaviour::DoNothing)
            )
            .next,
            AfterRecording::OpenEditor
        );
    }

    #[test]
    fn a_studio_and_an_instant_recording_finishing_together_follow_studio_and_still_copy() {
        use crate::store::{PostInstantBehaviour, PostStudioBehaviour};
        assert_eq!(
            recording_finish(
                Some(PostStudioBehaviour::OpenEditor),
                Some(PostInstantBehaviour::CopyFile),
                None
            ),
            RecordingFinish {
                copy_instant: true,
                next: AfterRecording::OpenEditor
            }
        );
        assert_eq!(
            recording_finish(
                Some(PostStudioBehaviour::DoNothing),
                Some(PostInstantBehaviour::ShowLibrary),
                None
            ),
            RecordingFinish {
                copy_instant: false,
                next: AfterRecording::StayHidden
            }
        );
        assert_eq!(
            recording_finish(
                Some(PostStudioBehaviour::ShowOverlay),
                Some(PostInstantBehaviour::DoNothing),
                None
            ),
            RecordingFinish {
                copy_instant: false,
                next: AfterRecording::ShowMain
            }
        );
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn the_bar_sits_centred_just_below_a_recorded_area() {
        let work = rect(0., 0., 1920., 1040.);
        let bar = area_bar_bounds(rect(400., 200., 800., 400.), work);
        assert_eq!(bar.size, size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)));
        assert_eq!(bar.origin.x, px(800. - CONTROLS_WIDTH / 2.));
        assert_eq!(bar.origin.y, px(612.));
    }

    #[test]
    fn an_area_on_the_bottom_edge_gets_the_bar_above_it() {
        let work = rect(0., 0., 1920., 1040.);
        let bar = area_bar_bounds(rect(400., 600., 800., 440.), work);
        assert_eq!(bar.origin.y, px(600. - 12. - CONTROLS_BAR_HEIGHT));
    }

    #[test]
    fn a_whole_screen_area_keeps_the_bar_inside_near_its_bottom() {
        let work = rect(0., 0., 1920., 1040.);
        let bar = area_bar_bounds(rect(0., 0., 1920., 1080.), work);
        assert_eq!(bar.bottom(), px(1080. - 48.).min(work.bottom()));
        assert!(bar.origin.y >= work.origin.y);
    }

    #[test]
    fn an_area_against_a_side_edge_keeps_the_bar_on_its_own_display() {
        let work = rect(-1920., 0., 1920., 1040.);
        let bar = area_bar_bounds(rect(-1920., 100., 200., 200.), work);
        assert_eq!(bar.origin.x, work.origin.x);
        let bar = area_bar_bounds(rect(-150., 100., 150., 200.), work);
        assert_eq!(bar.right(), work.right());
    }

    #[test]
    fn remembered_controls_position_survives_reopen_and_fits_a_changed_work_area() {
        let state = crate::store::PersistedState {
            controls_position: Some((-2000., 900.)),
            ..Default::default()
        };
        let state: crate::store::PersistedState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        let available = Bounds {
            origin: point(px(-1440.), px(-180.)),
            size: size(px(1440.), px(850.)),
        };
        let preferred = Bounds {
            origin: point(px(-1000.), px(300.)),
            size: size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)),
        };
        let restored = remembered_controls_bounds(state.controls_position, preferred, available);
        assert_eq!(restored.origin, point(px(-1424.), px(594.)));
        let old: crate::store::PersistedState = serde_json::from_str("{}").unwrap();
        assert_eq!(old.controls_position, None);
        assert_eq!(
            remembered_controls_bounds(Some((f64::NAN, 2.)), preferred, available),
            preferred
        );
        let expanded = resized_controls_bounds(restored, 212., available);
        assert_eq!(expanded.bottom(), restored.bottom());
        assert_eq!(expanded.size.height, px(212.));
    }

    #[test]
    fn a_card_opening_above_the_bar_never_moves_the_bar() {
        let available = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(1920.), px(1040.)),
        };
        for bar in [
            Bounds {
                origin: point(px(768.), px(980.)),
                size: size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)),
            },
            Bounds {
                origin: point(px(0.), px(600.)),
                size: size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)),
            },
            Bounds {
                origin: point(px(1920. - CONTROLS_WIDTH), px(4.)),
                size: size(px(CONTROLS_WIDTH), px(CONTROLS_BAR_HEIGHT)),
            },
        ] {
            let grown = resized_controls_bounds(bar, 196., available);
            assert_eq!(grown.size.height, px(196.));
            assert_eq!(grown.origin.x, bar.origin.x);
            if bar.bottom() - px(196.) >= available.origin.y {
                assert_eq!(grown.bottom(), bar.bottom());
            }
            let shrunk = resized_controls_bounds(grown, CONTROLS_BAR_HEIGHT, available);
            assert_eq!(shrunk.origin.x, bar.origin.x);
            assert_eq!(shrunk.bottom(), grown.bottom());
        }
    }

    #[test]
    fn arranged_windows_are_kept_only_once_capture_starts() {
        let recording = Phase::Recording { paused: false };
        assert_eq!(arranged_windows_step(Phase::Idle, Phase::Starting), None);
        assert_eq!(
            arranged_windows_step(Phase::Starting, recording),
            Some(ArrangedWindowsStep::Keep)
        );
        assert_eq!(
            arranged_windows_step(Phase::Starting, Phase::Idle),
            Some(ArrangedWindowsStep::Restore)
        );
        assert_eq!(
            arranged_windows_step(Phase::Starting, Phase::Stopping),
            None
        );
        assert_eq!(
            arranged_windows_step(Phase::Stopping, Phase::Idle),
            Some(ArrangedWindowsStep::Restore)
        );
        assert_eq!(
            arranged_windows_step(recording, Phase::Recording { paused: true }),
            None
        );
    }

    #[test]
    fn opening_a_cap_folder_points_to_the_converter_in_both_languages() {
        use crate::i18n::{Language, translate};

        let root = tempfile::tempdir().unwrap();
        let older = root.path().join("Old.cap");
        let project = root.path().join("New.ever");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&project).unwrap();

        assert_eq!(converter_message(&project), None);
        let (title, message) = converter_message(&older).unwrap();
        assert_eq!(
            converter_message(&older.join("original.png")),
            Some((title, message))
        );

        let english = translate(message, Language::English);
        let chinese = translate(message, Language::SimplifiedChinese);
        assert!(english.contains("FrameEver Converter"), "{english}");
        assert!(chinese.contains("FrameEver Converter"), "{chinese}");
        assert!(chinese.contains(".ever"), "{chinese}");
        assert_ne!(english, chinese);
        assert_ne!(
            translate(title, Language::English),
            translate(title, Language::SimplifiedChinese)
        );
    }

    #[test]
    fn small_display_keeps_editor_and_minimum_size_inside_the_work_area() {
        let available = inset_work_area(Bounds {
            origin: point(px(0.), px(25.)),
            size: size(px(1024.), px(684.)),
        });
        let preferred = size(px(1275.), px(800.));
        let bounds = fit_window_bounds(
            Bounds::centered_at(available.center(), preferred),
            available,
        );
        assert_eq!(bounds.origin, point(px(16.), px(41.)));
        assert_eq!(bounds.size, size(px(992.), px(652.)));
        assert_eq!(fitted_window_min_size(preferred, bounds), bounds.size);
    }

    #[test]
    fn spacious_display_preserves_preferred_editor_size() {
        let available = inset_work_area(Bounds {
            origin: point(px(0.), px(25.)),
            size: size(px(1920.), px(995.)),
        });
        let preferred = size(px(1275.), px(800.));
        let centered = Bounds::centered_at(available.center(), preferred);
        assert_eq!(fit_window_bounds(centered, available), centered);
        assert_eq!(fitted_window_min_size(preferred, centered), preferred);
    }

    #[test]
    fn the_bar_window_only_grows_for_an_issue_card_or_the_options_card() {
        assert_eq!(controls_window_height(false, false), CONTROLS_BAR_HEIGHT);
        assert_eq!(controls_window_height(true, false), CONTROLS_HEIGHT);
        assert_eq!(
            controls_window_height(false, true),
            CONTROLS_BAR_HEIGHT + CONTROLS_OPTIONS_HEIGHT
        );
        assert_eq!(
            controls_window_height(true, true),
            CONTROLS_HEIGHT + CONTROLS_OPTIONS_HEIGHT
        );
    }

    #[test]
    fn controls_for_an_offscreen_target_stay_on_its_negative_origin_display() {
        let available = inset_work_area(Bounds {
            origin: point(px(-1440.), px(-180.)),
            size: size(px(1440.), px(850.)),
        });
        for origin in [point(px(-2200.), px(-500.)), point(px(20.), px(800.))] {
            let bounds = fit_window_bounds(
                Bounds {
                    origin,
                    size: size(px(CONTROLS_WIDTH), px(CONTROLS_HEIGHT)),
                },
                available,
            );
            assert_eq!(bounds.size, size(px(CONTROLS_WIDTH), px(CONTROLS_HEIGHT)));
            assert!(bounds.origin.x >= available.origin.x);
            assert!(bounds.origin.y >= available.origin.y);
            assert!(bounds.right() <= available.right());
            assert!(bounds.bottom() <= available.bottom());
        }
    }

    #[test]
    fn scaled_work_areas_fit_without_changing_logical_pixel_sizes() {
        for logical_size in [size(px(1280.), px(650.)), size(px(853.), px(455.))] {
            let available = inset_work_area(Bounds {
                origin: point(px(0.), px(0.)),
                size: logical_size,
            });
            let bounds = fit_window_bounds(
                Bounds::centered_at(available.center(), size(px(782.), px(775.))),
                available,
            );
            assert_eq!(bounds.size.width, px(782.));
            assert_eq!(bounds.size.height, logical_size.height - px(32.));
            let minimum = fitted_window_min_size(size(px(780.), px(560.)), bounds);
            assert!(minimum.width <= bounds.size.width);
            assert!(minimum.height <= bounds.size.height);
        }
    }

    #[test]
    fn tiny_work_area_cannot_produce_an_inverted_clamp_range() {
        let available = inset_work_area(Bounds {
            origin: point(px(10.), px(20.)),
            size: size(px(1.), px(1.)),
        });
        let bounds = fit_window_bounds(
            Bounds::centered_at(available.center(), size(px(782.), px(775.))),
            available,
        );
        assert_eq!(bounds, available);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_work_area_preserves_horizontal_and_vertical_display_origins() {
        for (display_origin, appkit_y) in [
            (point(px(-1440.), px(0.)), 180.),
            (point(px(1920.), px(0.)), 180.),
            (point(px(0.), px(-900.)), 1080.),
            (point(px(0.), px(1080.)), -900.),
        ] {
            let display = Bounds {
                origin: display_origin,
                size: size(px(1440.), px(900.)),
            };
            let available = global_macos_work_area(
                Bounds {
                    origin: point(px(0.), px(appkit_y + 25.)),
                    size: size(px(1440.), px(825.)),
                },
                display,
                px(1080.),
            );
            assert_eq!(available.origin, display_origin + point(px(0.), px(25.)));
            assert_eq!(available.size, size(px(1440.), px(825.)));
        }
    }

    fn area_target(display: &str, x: f64, y: f64, width: f64, height: f64) -> ScreenCaptureTarget {
        ScreenCaptureTarget::Area {
            screen: display.parse().unwrap(),
            bounds: scap_targets::bounds::LogicalBounds::new(
                scap_targets::bounds::LogicalPosition::new(x, y),
                scap_targets::bounds::LogicalSize::new(width, height),
            ),
        }
    }

    #[test]
    fn recording_outline_rejects_a_crop_changed_during_start_preflight() {
        let admitted = area_target("1", -120., 80., 640., 480.);
        let same = area_target("1", -120., 80., 640., 480.);
        assert!(area_overlay_matches(&admitted, &same, true));
        for changed in [
            area_target("1", -119., 80., 640., 480.),
            area_target("1", -120., 81., 640., 480.),
            area_target("1", -120., 80., 641., 480.),
            area_target("1", -120., 80., 640., 481.),
            area_target("2", -120., 80., 640., 480.),
        ] {
            assert!(!area_overlay_matches(&admitted, &changed, true));
        }
    }

    #[test]
    fn recording_outline_requires_an_area_and_confirmed_capture_exclusion() {
        let area = area_target("1", 0., 0., 640., 480.);
        assert!(!area_overlay_matches(&area, &area, false));
        for other in [
            ScreenCaptureTarget::Display {
                id: "1".parse().unwrap(),
            },
            ScreenCaptureTarget::Window {
                id: "1".parse().unwrap(),
            },
            ScreenCaptureTarget::CameraOnly,
        ] {
            assert!(!area_overlay_matches(&area, &other, true));
            assert!(!area_overlay_matches(&other, &area, true));
        }
    }

    #[test]
    fn dock_reopen_uses_registered_windows_and_falls_back_after_delete() {
        let editor = WindowHandle::<EditorWindow>::new(1_u64.into());
        let screenshot = WindowHandle::<ScreenshotEditorWindow>::new(2_u64.into());
        let settings = WindowHandle::<SettingsWindow>::new(3_u64.into());
        let candidates = [editor.into(), screenshot.into(), settings.into()];
        let mut live = HashSet::from([editor.window_id(), settings.window_id()]);
        assert_eq!(
            first_registered_reopen_target(candidates, &live),
            Some(editor.into())
        );
        live.remove(&editor.window_id());
        assert_eq!(
            first_registered_reopen_target(candidates, &live),
            Some(settings.into())
        );
        live.clear();
        assert_eq!(first_registered_reopen_target(candidates, &live), None);
    }

    #[test]
    fn old_editor_close_preserves_a_reopened_window_for_the_same_project() {
        let path = PathBuf::from("recording.cap");
        let old = WindowHandle::<EditorWindow>::new(1_u64.into());
        let current = WindowHandle::<EditorWindow>::new(2_u64.into());
        let other = WindowHandle::<EditorWindow>::new(3_u64.into());
        let mut editors = vec![(path.clone(), current), (PathBuf::from("other.cap"), other)];
        assert_eq!(
            take_editor_window(&mut editors, &path, old.window_id()),
            None
        );
        assert_eq!(editors.len(), 2);
        assert_eq!(
            take_editor_window(&mut editors, &path, current.window_id()),
            Some(current)
        );
        assert_eq!(editors, vec![(PathBuf::from("other.cap"), other)]);
    }

    struct DeleteFixture(PathBuf);

    impl DeleteFixture {
        fn new() -> Self {
            let directory = std::env::temp_dir()
                .join(format!("cap-editor-delete-{}", crate::store::new_uuid_v4()));
            std::fs::create_dir(&directory).unwrap();
            std::fs::write(directory.join("source.mp4"), b"retained recording bytes").unwrap();
            Self(directory)
        }
    }

    impl Drop for DeleteFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn recording_files_are_not_deleted_before_editor_cleanup_finishes() {
        let fixture = DeleteFixture::new();
        let source = fixture.0.join("source.mp4");
        let (complete, completed) = tokio::sync::oneshot::channel();
        let deletion = delete_after_editor_cleanup(
            async { completed.await.map_err(|error| error.to_string()) },
            async { std::fs::remove_file(&source).map_err(|error| error.to_string()) },
        );
        tokio::pin!(deletion);
        tokio::select! {
            biased;
            _ = &mut deletion => panic!("deletion ran before cleanup completed"),
            _ = tokio::task::yield_now() => {}
        }
        assert_eq!(std::fs::read(&source).unwrap(), b"retained recording bytes");
        complete.send(()).unwrap();
        deletion.await.unwrap();
        assert!(!source.exists());
    }

    #[tokio::test]
    async fn deletion_waits_until_nothing_holds_the_editor_media() {
        let media = Arc::new(());
        let held = Arc::downgrade(&media);
        let holder = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            drop(media);
        });
        until_let_go(held.clone()).await;
        assert_eq!(held.strong_count(), 0);
        holder.await.unwrap();
    }

    #[tokio::test]
    async fn a_delete_refused_while_files_close_is_tried_again() {
        let calls = std::cell::Cell::new(0);
        let result = delete_with_retries(|| {
            calls.set(calls.get() + 1);
            let refused = calls.get() < 3;
            async move {
                if refused {
                    Err("access denied".to_string())
                } else {
                    Ok(())
                }
            }
        })
        .await;
        assert_eq!((result, calls.get()), (Ok(()), 3));

        let calls = std::cell::Cell::new(0);
        let result = delete_with_retries(|| {
            calls.set(calls.get() + 1);
            async { Err("access denied".to_string()) }
        })
        .await;
        assert_eq!(
            (result, calls.get()),
            (Err("access denied".to_string()), DELETE_RETRIES + 1)
        );
    }

    #[tokio::test]
    async fn failed_editor_cleanup_leaves_original_recording_bytes_untouched() {
        let fixture = DeleteFixture::new();
        let source = fixture.0.join("source.mp4");
        let result = delete_after_editor_cleanup(async { Err("cleanup failed".into()) }, async {
            std::fs::remove_file(&source).map_err(|error| error.to_string())
        })
        .await;
        assert_eq!(result, Err("cleanup failed".into()));
        assert_eq!(std::fs::read(source).unwrap(), b"retained recording bytes");
    }

    /// `restore_main_windows_if_no_editors` (`lib.rs:6242-6262`): the main
    /// window comes back only when the closing editor was the last one of
    /// either kind *and* no Settings window exists. Settings -> Recordings ->
    /// open studio editor -> close must land back on Settings, not main.
    #[test]
    fn main_window_never_returns_over_an_open_settings_window() {
        // The reported flow: last editor closes while Settings is open.
        assert!(!reveal_main_after_editor_close(0, true, true, false, false));
        // No Settings: the last editor closing reveals main.
        assert!(reveal_main_after_editor_close(0, false, true, false, false));
        // Other editors still open keep main hidden either way.
        assert!(!reveal_main_after_editor_close(
            1, false, true, false, false
        ));
        assert!(!reveal_main_after_editor_close(1, true, true, false, false));
        // Mid-recording the session observer owns the reveal, not this path.
        assert!(!reveal_main_after_editor_close(
            0, false, false, false, false
        ));
    }

    #[test]
    fn an_automation_delete_leaves_a_recording_that_is_live_open_or_already_going() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Live.ever");
        std::fs::create_dir_all(project.join("content")).unwrap();
        let other = root.path().join("Other.ever");
        std::fs::create_dir_all(&other).unwrap();
        let key = editor_key(&project);
        let spelled = project.join("content").join("..");
        let idle = DeletingProjects::default();

        assert_eq!(automation_delete_refusal(&key, &[], false, &idle), None);
        assert_eq!(
            automation_delete_refusal(&key, &[other.clone()], false, &idle),
            None
        );
        assert_eq!(
            automation_delete_refusal(&key, &[spelled], false, &idle),
            Some("The recording is still being recorded")
        );
        assert_eq!(
            automation_delete_refusal(&key, &[], true, &idle),
            Some("The recording is open in an editor")
        );
        let mut deleting = DeletingProjects::default();
        deleting.begin(key.clone());
        assert_eq!(
            automation_delete_refusal(&key, &[], false, &deleting),
            Some("The recording is already being deleted")
        );
    }

    #[test]
    fn a_library_delete_refuses_the_recording_in_progress_under_any_spelling_and_joins_a_running_delete()
     {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Live.ever");
        std::fs::create_dir_all(project.join("content")).unwrap();
        let other = root.path().join("Other.ever");
        std::fs::create_dir_all(&other).unwrap();
        let key = editor_key(&project);
        let spelled = project.join("content").join("..");
        let none = DeletingProjects::default();
        assert_eq!(
            library_delete_step(&key, Some(&spelled), &none),
            LibraryDeleteStep::RefuseInProgress
        );
        assert_eq!(
            library_delete_step(&key, Some(&other), &none),
            LibraryDeleteStep::Proceed
        );
        assert_eq!(
            library_delete_step(&key, None, &none),
            LibraryDeleteStep::Proceed
        );
        let mut deleting = DeletingProjects::default();
        deleting.begin(key.clone());
        assert_eq!(
            library_delete_step(&key, None, &deleting),
            LibraryDeleteStep::JoinRunningDelete
        );
    }

    #[test]
    fn a_library_or_automation_delete_refuses_a_recording_still_saving() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Late.ever");
        std::fs::create_dir_all(&project).unwrap();
        let key = editor_key(&project);
        let none = DeletingProjects::default();

        let saving = crate::library::saving::Saving::begin(&project);
        assert_eq!(
            library_delete_step(&key, None, &none),
            LibraryDeleteStep::RefuseStillSaving
        );
        assert_eq!(
            automation_delete_refusal(&key, &[], false, &none),
            Some("The recording is still saving")
        );

        drop(saving);
        assert_eq!(
            library_delete_step(&key, None, &none),
            LibraryDeleteStep::Proceed
        );
        assert_eq!(automation_delete_refusal(&key, &[], false, &none), None);
    }

    #[test]
    fn a_library_or_automation_delete_refuses_a_recording_another_process_holds() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Elsewhere.ever");
        std::fs::create_dir_all(&project).unwrap();
        let key = editor_key(&project);
        let none = DeletingProjects::default();

        let recorder = crate::library::recorded_elsewhere::record_in_another_process(&project);
        assert_eq!(
            library_delete_step(&key, None, &none),
            LibraryDeleteStep::RefuseInProgress
        );
        assert_eq!(
            automation_delete_refusal(&key, &[], false, &none),
            Some("The recording is still being recorded")
        );

        drop(recorder);
        assert_eq!(
            library_delete_step(&key, None, &none),
            LibraryDeleteStep::Proceed
        );
        assert_eq!(automation_delete_refusal(&key, &[], false, &none), None);
    }

    #[test]
    fn a_delete_that_joins_a_running_one_reports_its_outcome() {
        let mut deleting = DeletingProjects::default();
        let key = PathBuf::from("Joined.ever");
        assert!(deleting.join(&key).is_none());
        deleting.begin(key.clone());
        let mut first = deleting.join(&key).unwrap();
        let mut second = deleting.join(&key).unwrap();
        assert!(first.try_recv().is_err());
        deleting.finish(&key, Err("in use".into()));
        assert!(!deleting.contains(&key));
        assert_eq!(first.try_recv().unwrap(), Err("in use".to_string()));
        assert_eq!(second.try_recv().unwrap(), Err("in use".to_string()));

        deleting.begin(key.clone());
        let mut succeeded = deleting.join(&key).unwrap();
        deleting.finish(&key, Ok(()));
        assert_eq!(succeeded.try_recv().unwrap(), Ok(()));
    }

    #[test]
    fn a_main_window_the_user_closed_stays_closed_after_the_last_editor() {
        assert!(!reveal_main_after_editor_close(0, false, true, true, false));
    }

    #[test]
    fn closing_the_last_editor_keeps_main_hidden_only_when_asked() {
        assert!(reveal_main_after_editor_close(0, false, true, false, false));
        assert!(!reveal_main_after_editor_close(0, false, true, false, true));
        assert!(!reveal_main_after_editor_close(1, false, true, false, true));
        assert!(!reveal_main_after_editor_close(0, true, true, false, true));
    }

    #[test]
    fn inputs_are_released_only_when_the_setting_is_what_hides_main() {
        assert!(main_kept_hidden_after_editor_close(
            0, false, true, false, true, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            0, false, true, false, false, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            1, false, true, false, true, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            0, true, true, false, true, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            0, false, false, false, true, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            0, false, true, true, true, true
        ));
        assert!(!main_kept_hidden_after_editor_close(
            0, false, true, false, true, false
        ));
    }

    #[test]
    fn cancelling_a_picker_keeps_main_hidden_only_when_asked() {
        assert!(reveal_main_after_picker_cancel(true, false, true, false));
        assert!(reveal_main_after_picker_cancel(true, true, true, false));
        assert!(!reveal_main_after_picker_cancel(true, false, true, true));
        assert!(reveal_main_after_picker_cancel(true, true, true, true));
        assert!(!reveal_main_after_picker_cancel(false, true, true, false));
        assert!(!reveal_main_after_picker_cancel(true, true, false, false));
    }

    #[test]
    fn reopening_a_picker_keeps_the_visibility_from_before_the_first() {
        assert!(picker_start_visibility(false, false, true));
        assert!(!picker_start_visibility(false, true, false));
        assert!(picker_start_visibility(true, true, false));
        assert!(!picker_start_visibility(true, false, true));
    }

    #[test]
    fn active_or_pending_recordings_never_park_the_camera_preview() {
        assert!(camera_preview_can_be_parked(Phase::Idle));
        assert!(!camera_preview_can_be_parked(Phase::Starting));
        assert!(!camera_preview_can_be_parked(Phase::Recording {
            paused: false,
        }));
        assert!(!camera_preview_can_be_parked(Phase::Recording {
            paused: true,
        }));
        assert!(!camera_preview_can_be_parked(Phase::Stopping));
    }

    #[test]
    fn pinned_window_never_falls_back_to_another_target() {
        let selected = "41".parse::<scap_targets::WindowId>().unwrap();
        let other = "42".parse::<scap_targets::WindowId>().unwrap();

        assert!(pinned_window_resolution_matches(None, None));
        assert!(pinned_window_resolution_matches(None, Some(&other)));
        assert!(pinned_window_resolution_matches(
            Some(&selected),
            Some(&selected)
        ));
        assert!(!pinned_window_resolution_matches(Some(&selected), None));
        assert!(!pinned_window_resolution_matches(
            Some(&selected),
            Some(&other)
        ));
    }

    fn title_rule(title: &str) -> WindowExclusion {
        WindowExclusion {
            window_title: Some(title.to_string()),
            ..Default::default()
        }
    }

    /// The canonical titles are `CapWindowId::title()`
    /// (`src-tauri/src/windows.rs:1030-1046`), verbatim. Getting one wrong is
    /// silent: the rule simply never matches and the window lands in the
    /// recording.
    ///
    /// The table's *coverage* of every `AppWindows` handle is enforced by the
    /// compiler instead -- [`own_windows`] destructures the struct, so a new
    /// window field does not compile until it is walked or explicitly skipped.
    #[test]
    fn own_window_titles_match_cap_window_id() {
        let expected = [
            (OwnWindow::Main, "FrameEver"),
            (OwnWindow::Settings, "FrameEver Settings"),
            (OwnWindow::Controls, "FrameEver Recording Controls"),
            (OwnWindow::Camera, "FrameEver Camera"),
            (OwnWindow::ModeSelect, "FrameEver Mode Selection"),
            (OwnWindow::Teleprompter, "FrameEver Teleprompter"),
            (OwnWindow::TargetSelect, "FrameEver Target Select"),
            (OwnWindow::Editor, "FrameEver Editor"),
            (OwnWindow::ScreenshotEditor, "FrameEver Screenshot Editor"),
            (OwnWindow::Onboarding, "Welcome to FrameEver"),
        ];
        assert_eq!(OwnWindow::ALL.len(), expected.len());
        for (kind, title) in expected {
            assert_eq!(kind.title(), title, "{kind:?}");
            assert!(OwnWindow::ALL.contains(&kind), "{kind:?} missing from ALL");
        }
    }

    /// How the table lines up with `DEFAULT_EXCLUDED_WINDOW_TITLES`
    /// (`general_settings.rs:104-114`): the defaults name three windows this
    /// app does not have, and four of ours are deliberately not in the defaults
    /// -- "Cap Target Select" carries a comment over there explaining why it
    /// must not be added (a Windows ghost-overlay bug), and the editors and
    /// onboarding are simply not excluded by default.
    #[test]
    fn default_exclusion_titles_line_up_with_the_table() {
        let ours: Vec<&str> = OwnWindow::ALL.iter().map(|kind| kind.title()).collect();

        let shared: Vec<&&str> = DEFAULT_EXCLUDED_WINDOW_TITLES
            .iter()
            .filter(|title| ours.contains(title))
            .collect();
        assert_eq!(
            shared,
            vec![
                &"FrameEver",
                &"FrameEver Settings",
                &"FrameEver Recording Controls",
                &"FrameEver Camera",
                &"FrameEver Mode Selection",
                &"FrameEver Teleprompter",
            ]
        );

        assert!(
            DEFAULT_EXCLUDED_WINDOW_TITLES
                .iter()
                .all(|title| ours.contains(title))
        );

        let windows_without_a_default: Vec<OwnWindow> = OwnWindow::ALL
            .into_iter()
            .filter(|kind| !DEFAULT_EXCLUDED_WINDOW_TITLES.contains(&kind.title()))
            .collect();
        assert_eq!(
            windows_without_a_default,
            vec![
                OwnWindow::TargetSelect,
                OwnWindow::Editor,
                OwnWindow::ScreenshotEditor,
                OwnWindow::Onboarding,
            ]
        );
    }

    /// The rule list a start builds (`recording.rs:1879-1904`) resolved against
    /// our own windows: the defaults cover main, settings, the bar, mode select
    /// and the teleprompter in both modes, and the camera bubble in Studio only
    /// -- `filter_for_instant_mode` drops that rule for Instant, where the
    /// bubble has to be burned into the capture.
    #[test]
    fn defaults_exclude_our_windows_with_the_instant_camera_carve_out() {
        let studio = own_window_exclusion_rules(default_excluded_windows(), RecordingMode::Studio);
        assert_eq!(
            excluded_own_windows(&studio),
            vec![
                OwnWindow::Main,
                OwnWindow::Settings,
                OwnWindow::Controls,
                OwnWindow::Camera,
                OwnWindow::ModeSelect,
                OwnWindow::Teleprompter,
            ]
        );

        let instant =
            own_window_exclusion_rules(default_excluded_windows(), RecordingMode::Instant);
        assert_eq!(
            excluded_own_windows(&instant),
            vec![
                OwnWindow::Main,
                OwnWindow::Settings,
                OwnWindow::Controls,
                OwnWindow::ModeSelect,
                OwnWindow::Teleprompter,
            ]
        );
    }

    /// `teleprompter_exclusion` is appended whatever the settings say
    /// (`recording.rs:1891-1900`), and never twice.
    #[test]
    fn the_teleprompter_rule_is_always_present_and_never_duplicated() {
        let from_nothing = own_window_exclusion_rules(Vec::new(), RecordingMode::Instant);
        assert_eq!(from_nothing, vec![title_rule("FrameEver Teleprompter")]);
        assert_eq!(
            excluded_own_windows(&from_nothing),
            vec![OwnWindow::Teleprompter]
        );

        let already_configured = own_window_exclusion_rules(
            vec![title_rule("FrameEver Teleprompter")],
            RecordingMode::Studio,
        );
        assert_eq!(
            already_configured,
            vec![title_rule("FrameEver Teleprompter")]
        );
    }

    /// Our own windows are matched on title *alone*
    /// (`matches_window_title` feeds `None, None, Some(title)`), so rules that
    /// need a bundle id or an owner name can only ever match another process's
    /// windows -- including the owner+title pairing, which requires both halves.
    #[test]
    fn rules_that_need_more_than_a_title_never_match_our_windows() {
        let by_identity = vec![
            WindowExclusion {
                bundle_identifier: Some(crate::brand::APP_ID.to_string()),
                ..Default::default()
            },
            WindowExclusion {
                owner_name: Some("FrameEver".to_string()),
                ..Default::default()
            },
            WindowExclusion {
                owner_name: Some("FrameEver".to_string()),
                window_title: Some("FrameEver".to_string()),
                ..Default::default()
            },
        ];
        assert!(excluded_own_windows(&by_identity).is_empty());
    }

    #[test]
    fn content_protection_skips_the_camera_and_follows_the_mode() {
        let studio = own_window_exclusion_rules(default_excluded_windows(), RecordingMode::Studio);
        assert_eq!(
            content_protection_targets(&studio),
            vec![
                OwnWindow::Main,
                OwnWindow::Settings,
                #[cfg(not(target_os = "macos"))]
                OwnWindow::Controls,
                OwnWindow::ModeSelect,
                OwnWindow::Teleprompter,
            ]
        );

        let instant =
            own_window_exclusion_rules(default_excluded_windows(), RecordingMode::Instant);
        assert_eq!(
            content_protection_targets(&instant),
            content_protection_targets(&studio),
            "the instant carve-out only ever concerns the camera window"
        );

        assert!(camera_content_protected(RecordingMode::Studio));
        assert!(!camera_content_protected(RecordingMode::Instant));

        // A user who empties the list still gets the teleprompter protected,
        // the way `window_capture_excluded` short-circuits on its title.
        let emptied = own_window_exclusion_rules(Vec::new(), RecordingMode::Studio);
        assert_eq!(
            content_protection_targets(&emptied),
            vec![OwnWindow::Teleprompter]
        );
    }

    /// `repositionCameraForWindow` (`target-select-overlay.tsx:125-162`): the
    /// bubble lands one 16px padding in from the window's bottom-right corner,
    /// in global coordinates, and a window that cannot hold it plus a padding
    /// on each side is left alone.
    #[test]
    fn the_camera_parks_in_the_window_corner() {
        let window = AreaRect {
            x: 100.,
            y: 50.,
            width: 800.,
            height: 600.,
        };

        // Primary display (origin 0,0): 100+800-320-16, 50+600-240-16.
        assert_eq!(
            camera_park_position((0., 0.), window, (320., 240.)),
            Some((564., 394.))
        );

        // A window on a display to the right carries that display's origin.
        assert_eq!(
            camera_park_position((1920., 0.), window, (320., 240.)),
            Some((2484., 394.))
        );

        // Fractional geometry is rounded, the way `Math.round` rounds it.
        assert_eq!(
            camera_park_position((0.4, 0.), window, (320.3, 240.)),
            Some((564., 394.))
        );
        assert_eq!(
            camera_park_position((-1920.5, 0.), window, (320., 240.)),
            Some((-1356., 394.))
        );

        // Exactly one padding on each side still fits; one point more does not.
        let snug = AreaRect {
            x: 0.,
            y: 0.,
            width: 352.,
            height: 272.,
        };
        assert_eq!(
            camera_park_position((0., 0.), snug, (320., 240.)),
            Some((16., 16.))
        );
        assert_eq!(camera_park_position((0., 0.), snug, (321., 240.)), None);
        assert_eq!(camera_park_position((0., 0.), snug, (320., 241.)), None);
    }

    #[test]
    fn area_camera_keeps_toolbar_height_and_restores_the_original_scale() {
        let crop = AreaRect {
            x: 100.,
            y: 50.,
            width: 800.,
            height: 600.,
        };
        assert_eq!(
            camera_area_bounds((0., 0.), crop, (320., 364.)),
            Some(AreaRect {
                x: 628.,
                y: 334.,
                width: 256.,
                height: 300.,
            })
        );
        assert_eq!(
            camera_area_bounds(
                (0., 0.),
                AreaRect {
                    width: 1200.,
                    height: 1000.,
                    ..crop
                },
                (320., 364.)
            ),
            Some(AreaRect {
                x: 964.,
                y: 670.,
                width: 320.,
                height: 364.,
            })
        );
    }

    #[test]
    fn area_camera_preserves_landscape_and_portrait_content_aspects() {
        let crop = AreaRect {
            x: 100.,
            y: 50.,
            width: 600.,
            height: 400.,
        };
        assert_eq!(
            camera_area_bounds((0., 0.), crop, (320., 224.)),
            Some(AreaRect {
                x: 528.,
                y: 302.,
                width: 156.,
                height: 132.,
            })
        );
        assert_eq!(
            camera_area_bounds((0., 0.), crop, (180., 364.)),
            Some(AreaRect {
                x: 596.,
                y: 234.,
                width: 88.,
                height: 200.,
            })
        );
    }

    #[test]
    fn area_camera_uses_the_minimum_size_and_requires_room_beyond_both_insets() {
        let crop = AreaRect {
            x: 0.,
            y: 0.,
            width: 200.,
            height: 200.,
        };
        assert_eq!(
            camera_area_bounds((0., 0.), crop, (320., 364.)),
            Some(AreaRect {
                x: 84.,
                y: 40.,
                width: 100.,
                height: 144.,
            })
        );
        assert_eq!(
            camera_area_bounds(
                (0., 0.),
                AreaRect {
                    width: 132.,
                    ..crop
                },
                (320., 364.)
            ),
            None
        );
        assert_eq!(
            camera_area_bounds(
                (0., 0.),
                AreaRect {
                    height: 176.,
                    ..crop
                },
                (320., 364.)
            ),
            None
        );
    }

    #[test]
    fn area_camera_position_preserves_the_display_origin() {
        let crop = AreaRect {
            x: 100.,
            y: 50.,
            width: 800.,
            height: 600.,
        };
        assert_eq!(
            camera_area_bounds((-1920.5, -1080.25), crop, (320., 364.)),
            Some(AreaRect {
                x: -1292.5,
                y: -746.25,
                width: 256.,
                height: 300.,
            })
        );
    }
}

pub(crate) fn keep_countdown_passive(cx: &mut App) {
    cx.global_mut::<AppWindows>().countdown_focus = CountdownFocus::Passive;
}

pub(crate) fn open_countdown(
    config: &StartConfig,
    session: Entity<RecordingSession>,
    seconds: u32,
    cx: &mut App,
) -> Option<scap_targets::WindowId> {
    if !cx.has_global::<AppWindows>() {
        return None;
    }
    let previous = cx.global_mut::<AppWindows>().countdown.take();
    if let Some(previous) = previous {
        previous
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
    let interactive = cx.global_mut::<AppWindows>().countdown_focus.consume();
    if seconds == 0 {
        return None;
    }
    let display = config
        .target
        .display()
        .or_else(scap_targets::Display::get_containing_cursor)
        .unwrap_or_else(scap_targets::Display::primary);
    let bounds = capture_display_bounds(&display)?;
    let target = match &config.target {
        ScreenCaptureTarget::Area { bounds: area, .. } => Bounds {
            origin: point(
                px(area.position().x() as f32),
                px(area.position().y() as f32),
            ),
            size: size(
                px(area.size().width() as f32),
                px(area.size().height() as f32),
            ),
        },
        ScreenCaptureTarget::Window { id } => {
            let window = scap_targets::Window::from_id(id)?;
            let target = window_logical_bounds_on_display(&window)?;
            Bounds {
                origin: point(
                    px(target.position().x() as f32),
                    px(target.position().y() as f32),
                ) - bounds.origin,
                size: size(
                    px(target.size().width() as f32),
                    px(target.size().height() as f32),
                ),
            }
        }
        _ => Bounds {
            origin: point(px(0.), px(0.)),
            size: bounds.size,
        },
    };
    let work_bottom = display_work_area(Some(&display), cx)
        .map(|work| work.bottom() - bounds.origin.y)
        .unwrap_or(bounds.size.height);
    let observed_session = session.clone();
    let handle = match cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: gpui_display_id(Some(&display), cx),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            show: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| {
            cx.new(|cx| {
                CountdownWindow::new(
                    session,
                    seconds,
                    target,
                    work_bottom,
                    interactive,
                    window,
                    cx,
                )
            })
        },
    ) {
        Ok(handle) => handle,
        Err(error) => {
            tracing::warn!(%error, "full-screen countdown could not open; using the recording bar");
            return None;
        }
    };
    let prepared = handle
        .update(cx, |_, window, _| {
            let native = platform::native_window(window)
                .ok_or_else(|| std::io::Error::other("countdown has no native window"))?;
            let id = platform::window_number(window)
                .and_then(|number| number.to_string().parse::<scap_targets::WindowId>().ok())
                .ok_or_else(|| std::io::Error::other("countdown has no capture window id"))?;
            #[cfg(target_os = "windows")]
            platform::prepare_countdown_panel(&native, interactive)?;
            if !platform::set_window_click_through(&native, true) {
                tracing::warn!("countdown stays in the way of clicks");
            }
            #[cfg(target_os = "macos")]
            if platform::set_window_capture_hidden(&native, true) != 0 {
                return Err(std::io::Error::other(
                    "countdown sharing exclusion was not confirmed",
                ));
            }
            Ok::<_, std::io::Error>((native, id))
        })
        .and_then(|prepared| prepared.map_err(anyhow::Error::from));
    let (native, id) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::warn!(
                %error,
                "full-screen countdown could not be excluded; using the recording bar"
            );
            handle
                .update(cx, |_, window, _| window.remove_window())
                .ok();
            return None;
        }
    };
    cx.global_mut::<AppWindows>().countdown = Some(handle);
    cx.spawn(async move |cx| {
        if !cx.update(|cx| {
            let session = observed_session.read(cx);
            cx.global::<AppWindows>().countdown == Some(handle)
                && session.phase == Phase::Starting
                && session.countdown_remaining().is_some()
        }) {
            return;
        }
        platform::place_overlay_panel(
            &native,
            f64::from(f32::from(bounds.origin.x)),
            f64::from(f32::from(bounds.origin.y)),
            f64::from(f32::from(bounds.size.width)),
            f64::from(f32::from(bounds.size.height)),
            platform::recording_area_level(),
        );
        handle
            .update(cx, |_, window, _| {
                platform::kick_display_link(window);
                if interactive {
                    window.activate_window();
                }
                window.refresh();
            })
            .ok();
        if let Some(controls) = cx.update(|cx| cx.global::<AppWindows>().controls) {
            controls
                .update(cx, |_, window, _| {
                    platform::show_window_without_focus(window)
                })
                .ok();
        }
    })
    .detach();
    Some(id)
}

#[cfg(test)]
mod camera_park_tests {
    use super::*;

    const ORIGINAL: AreaRect = AreaRect {
        x: 1200.,
        y: 700.,
        width: 320.,
        height: 240.,
    };

    fn parked(mode: TargetType) -> CameraPark {
        CameraPark {
            original: Some(CameraSnapshot {
                handle: WindowHandle::new(gpui::WindowId::from(1)),
                bounds: ORIGINAL,
                picker_size: None,
            }),
            mode: Some(mode),
            ..CameraPark::default()
        }
    }

    fn restored(park: &mut CameraPark) -> Option<(AreaRect, Option<TargetType>)> {
        park.close_picker()
            .map(|(original, mode)| (original.bounds, mode))
    }

    #[test]
    fn cancelling_the_picker_puts_the_camera_back() {
        let mut park = parked(TargetType::Area);
        assert_eq!(
            restored(&mut park),
            Some((ORIGINAL, Some(TargetType::Area)))
        );
    }

    #[test]
    fn a_screenshot_from_a_picker_opened_to_record_puts_the_camera_back() {
        for mode in [TargetType::Area, TargetType::Window] {
            let mut park = parked(mode);
            park.release_for_screenshot(PickerPurpose::Record);
            assert_eq!(restored(&mut park), Some((ORIGINAL, Some(mode))));
        }
    }

    #[test]
    fn a_screenshot_from_a_picker_opened_for_a_screenshot_leaves_the_camera_parked() {
        let mut park = parked(TargetType::Window);
        park.release_for_screenshot(PickerPurpose::Screenshot);
        assert_eq!(restored(&mut park), None);
    }

    #[test]
    fn starting_a_recording_leaves_the_camera_parked() {
        let mut park = parked(TargetType::Area);
        park.release();
        assert_eq!(restored(&mut park), None);
    }

    #[test]
    fn closing_the_picker_clears_the_park_for_the_next_one() {
        let mut park = parked(TargetType::Area);
        park.release();
        let epoch = park.epoch;
        assert_eq!(restored(&mut park), None);
        assert!(!park.released);
        assert_eq!(park.mode, None);
        assert_ne!(park.epoch, epoch);
    }
}

#[cfg(test)]
mod countdown_focus_tests {
    use super::*;

    #[test]
    fn countdown_focus_unresolved_starts_and_restarts_stay_passive() {
        let mut focus = CountdownFocus::default();
        assert!(!focus.consume());
        focus.remember_app_focus(true);
        assert!(focus.consume());
        assert!(!focus.consume());
    }

    #[test]
    fn countdown_focus_explicit_passive_wins_and_is_consumed() {
        let mut focus = CountdownFocus::Passive;
        focus.remember_app_focus(true);
        assert!(!focus.consume());
        focus.remember_app_focus(true);
        assert!(focus.consume());
        assert!(!focus.consume());
    }

    #[test]
    fn countdown_focus_automatic_remembers_focus_before_the_main_window_hides() {
        let mut focus = CountdownFocus::default();
        focus.remember_app_focus(true);
        assert!(focus.consume());
        assert!(!focus.consume());
        focus.remember_app_focus(false);
        assert!(!focus.consume());
        focus.remember_app_focus(true);
        assert!(focus.consume());
    }
}

#[cfg(test)]
mod countdown_hotkey_tests {
    use super::*;

    #[gpui::test]
    fn countdown_focus_rejected_hotkey_keeps_the_preparing_request(cx: &mut gpui::TestAppContext) {
        struct ResetStore;
        impl Drop for ResetStore {
            fn drop(&mut self) {
                crate::store::set_test_tauri_store_path(None);
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let storage = directory.path().join("storage");
        std::fs::create_dir_all(&storage).unwrap();
        crate::store::set_test_tauri_store_path(Some(directory.path().join("store")));
        let _reset = ResetStore;
        assert!(crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            "storagePath",
            serde_json::json!(storage),
        ));
        let session = cx.update(|cx| {
            crate::feeds::Feeds::init(cx);
            crate::media_access::MediaAccess::init(cx);
            crate::target_overlay::TargetSelect::init(cx);
            RecordingSession::init(cx)
        });
        let observed_session = session.clone();
        let main = cx.add_window(move |window, cx| MainWindow::new(observed_session, window, cx));
        cx.update(|cx| {
            cx.set_global(AppWindows {
                main,
                library: None,
                controls: None,
                countdown: None,
                countdown_focus: CountdownFocus::default(),
                camera: None,
                settings: None,
                onboarding: None,
                onboarding_again: false,
                mode_select: None,
                teleprompter: None,
                overlays: Vec::new(),
                editors: Vec::new(),
                deleting_editors: DeletingProjects::default(),
                preparing_cleanup: crate::editor_preparing::PreparingCleanupRegistry::default(),
                screenshot_editors: Vec::new(),
                main_hidden_for_picker: false,
                main_visible_before_picker: false,
                main_closed_by_user: false,
                editor_hidden_for_picker: None,
                camera_park: CameraPark::default(),
            });
            let permit = main
                .update(cx, |main, _, cx| main.prepare_deep_link_start(cx))
                .unwrap()
                .unwrap();
            cx.global_mut::<AppWindows>().countdown_focus = CountdownFocus::Interactive;
            let mode = Mode::from_store();
            let requested_mode = if mode == Mode::Instant {
                Mode::Studio
            } else {
                Mode::Instant
            };
            crate::hotkeys::start_now(main, requested_mode, ScreenCaptureTarget::CameraOnly, cx);
            assert!(cx.global_mut::<AppWindows>().countdown_focus.consume());
            assert!(permit.is_current(cx));
            assert!(main.read(cx).unwrap().is_preparing_recording());
            assert!(Mode::from_store() == mode);
            main.update(cx, |main, _, _| main.cancel_deep_link_start())
                .unwrap();
        });
    }
}

#[cfg(test)]
mod controls_preflight_tests {
    use super::*;

    #[gpui::test]
    fn controls_preparation_failure_stops_before_capture_and_restores_the_picker(
        cx: &mut gpui::TestAppContext,
    ) {
        struct ResetStore;
        impl Drop for ResetStore {
            fn drop(&mut self) {
                crate::store::set_test_tauri_store_path(None);
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let storage = directory.path().join("storage");
        std::fs::create_dir_all(&storage).unwrap();
        crate::store::set_test_tauri_store_path(Some(directory.path().join("store")));
        let _reset = ResetStore;
        assert!(crate::store::set_store_setting(
            crate::store::GENERAL_SETTINGS,
            "storagePath",
            serde_json::json!(storage)
        ));
        assert!(crate::store::set_has_completed_startup(true));
        assert!(crate::store::set_has_completed_onboarding(true));
        let session = cx.update(|cx| {
            crate::feeds::Feeds::init(cx);
            crate::media_access::MediaAccess::init(cx);
            crate::target_overlay::TargetSelect::init(cx);
            RecordingSession::init(cx)
        });
        let observed_session = session.clone();
        let main = cx.add_window(move |window, cx| MainWindow::new(observed_session, window, cx));
        cx.update(|cx| {
            cx.set_global(AppWindows {
                main,
                library: None,
                controls: None,
                countdown: None,
                countdown_focus: CountdownFocus::default(),
                camera: None,
                settings: None,
                onboarding: None,
                onboarding_again: false,
                mode_select: None,
                teleprompter: None,
                overlays: Vec::new(),
                editors: Vec::new(),
                deleting_editors: DeletingProjects::default(),
                preparing_cleanup: crate::editor_preparing::PreparingCleanupRegistry::default(),
                screenshot_editors: Vec::new(),
                main_hidden_for_picker: true,
                main_visible_before_picker: true,
                main_closed_by_user: false,
                editor_hidden_for_picker: None,
                camera_park: CameraPark::default(),
            });
            TEST_CONTROLS_OPEN_FAILURE.with(|failure| failure.set(true));
            begin_recording_after_preflight(
                StartConfig {
                    mode: RecordingMode::Studio,
                    target: ScreenCaptureTarget::CameraOnly,
                    microphone: None,
                    camera: None,
                    camera_picture: None,
                    device_settings: Default::default(),
                    input_readiness: Default::default(),
                    system_audio: false,
                    excluded_windows: Vec::new(),
                    camera_feed: None,
                    mic_feed: None,
                    mic_meter: None,
                    start_gate: None,
                },
                cx,
            );
            assert_eq!(session.read(cx).phase, Phase::Idle);
            assert!(!session.read(cx).controls_open);
            let error = session.read(cx).error.as_deref().unwrap();
            assert!(error.contains("Couldn't open recording controls"));
            assert!(!error.contains("injected native failure"));
            assert!(!cx.global::<AppWindows>().main_hidden_for_picker);
            assert!(cx.global::<AppWindows>().controls.is_none());
        });
    }
}
