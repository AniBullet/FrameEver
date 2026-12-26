use std::ffi::c_void;
use std::path::{Path, PathBuf};

use gpui::{Bounds, ForegroundExecutor, Pixels, Window, WindowAppearance};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::i18n::t;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWL_EXSTYLE, GetForegroundWindow, GetWindowDisplayAffinity, GetWindowLongPtrW,
    GetWindowRect, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, IsIconic, IsWindowVisible, IsZoomed,
    LWA_ALPHA, PostMessageW, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindowAsync,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_CLOSE, WM_NCACTIVATE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use super::{ForcedAppearance, MaterialKind, PanelBehavior};

mod capture_exclusion;
mod controls_panel;
mod countdown_panel;
mod file_drag;
mod hidden_frame;
mod ink_overlay;
mod main_frame;
mod project_folders;
mod reduce_motion;
mod session_end;
mod url_scheme;

#[derive(Clone, Copy)]
pub struct NativeWindow(isize);

impl NativeWindow {
    fn hwnd(self) -> HWND {
        self.0 as HWND
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.
            && self.height > 0.
    }
}

#[derive(Clone, Copy, Debug)]
struct DisplayGeometry {
    physical: Rect,
    logical: Rect,
}

fn native_handle(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}

pub fn native_window(window: &Window) -> Option<NativeWindow> {
    native_handle(window).map(NativeWindow)
}

pub const TASKBAR_ICON_LOGICAL_SIZE: i32 = 24;

pub fn app_icon(size: i32) -> Option<isize> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LoadImageW};

    let handle = unsafe {
        LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            1 as _,
            IMAGE_ICON,
            size,
            size,
            0,
        )
    };
    (!handle.is_null()).then_some(handle as isize)
}

pub fn apply_app_icon(native: &NativeWindow) {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GCLP_HICON, GCLP_HICONSM, ICON_BIG, ICON_SMALL, SM_CXSMICON, SendMessageW,
        SetClassLongPtrW, WM_SETICON,
    };

    let hwnd = native.hwnd();
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let big_size = TASKBAR_ICON_LOGICAL_SIZE * dpi as i32 / 96;
    let small_size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
    let big = app_icon(big_size);
    let small = app_icon(small_size);
    tracing::info!(
        dpi,
        big_size,
        small_size,
        big_loaded = big.is_some(),
        small_loaded = small.is_some(),
        "applied the window icon"
    );
    unsafe {
        if let Some(big) = big {
            SetClassLongPtrW(hwnd, GCLP_HICON, big);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big);
        }
        if let Some(small) = small {
            SetClassLongPtrW(hwnd, GCLP_HICONSM, small);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small);
        }
    }
}

pub fn install_main_window_frame_policy(native: &NativeWindow) -> std::io::Result<()> {
    hidden_frame::install(native.hwnd())
}

pub use file_drag::drag_files_out;
pub use main_frame::{
    install as install_main_window_limits, keep_on_top as keep_shell_window_on_top,
    launch_screen as shell_launch_screen, place as place_shell_window,
    screen as shell_window_screen,
};

pub fn allow_as_capture_target(native: &NativeWindow) {
    scap_targets::platform::allow_own_window(native.0);
}

pub fn follow_system_reduce_motion(cx: &mut gpui::App) {
    reduce_motion::follow(cx);
}

pub fn install_session_end_handler(
    native: &NativeWindow,
    on_session_end: fn(),
) -> std::io::Result<()> {
    session_end::install(native.hwnd(), on_session_end)
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, attribute: u32, value: *const c_void, size: u32) -> i32;
}

pub fn apply_window_theme(
    window: &Window,
    appearance: ForcedAppearance,
    executor: &ForegroundExecutor,
) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let Some(native) = native_window(window) else {
        return;
    };
    let dark = i32::from(match appearance {
        ForcedAppearance::System => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        ForcedAppearance::Light => false,
        ForcedAppearance::Dark => true,
    });
    executor
        .spawn(async move {
            let result = unsafe {
                DwmSetWindowAttribute(
                    native.hwnd(),
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    std::ptr::addr_of!(dark).cast(),
                    std::mem::size_of_val(&dark) as u32,
                )
            };
            if result < 0 {
                tracing::debug!(result, "native window theme is not supported");
                return;
            }
            unsafe {
                // As in Tao, redraw the nonclient colors without changing OS focus.
                let active = GetForegroundWindow() == native.hwnd();
                DefWindowProcW(native.hwnd(), WM_NCACTIVATE, usize::from(!active), 0);
                DefWindowProcW(native.hwnd(), WM_NCACTIVATE, usize::from(active), 0);
            }
        })
        .detach();
}

pub fn window_is_dark(_window: &Window) -> Option<bool> {
    None
}

pub fn debug_titlebar_state(_window: &Window) -> Option<String> {
    None
}

pub fn install_window_material(_native: &NativeWindow, _radius: f64) -> Option<MaterialKind> {
    None
}

pub fn recording_controls_level() -> isize {
    1
}

pub fn target_overlay_level() -> isize {
    1
}

pub fn recording_area_level() -> isize {
    1
}

pub fn set_panel_level(_native: &NativeWindow, _level: isize) {}

pub fn raise_panel_native(native: &NativeWindow, _level: isize) {
    order_front_native(native);
}

pub fn teleprompter_level() -> isize {
    1
}

pub(crate) fn prepare_countdown_panel(
    native: &NativeWindow,
    interactive: bool,
) -> std::io::Result<()> {
    countdown_panel::prepare(native.hwnd(), interactive)
}

pub fn window_capture_hidden(native: &NativeWindow) -> bool {
    let mut current = WDA_NONE;
    let read = unsafe { GetWindowDisplayAffinity(native.hwnd(), &mut current) != 0 };
    read && current == WDA_EXCLUDEFROMCAPTURE
}

pub fn set_window_capture_hidden(native: &NativeWindow, hidden: bool) -> usize {
    let streamed = hidden
        .then(capture_exclusion::streamed_display_reason)
        .flatten();
    if let Some(reason) = &streamed {
        tracing::debug!(%reason, "keeping window visible on streamed desktop");
    }
    let affinity = if hidden && streamed.is_none() {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    unsafe {
        if SetWindowDisplayAffinity(native.hwnd(), affinity) == 0 {
            return 0;
        }
        let mut current = WDA_NONE;
        if GetWindowDisplayAffinity(native.hwnd(), &mut current) == 0 {
            return affinity as usize;
        }
        current as usize
    }
}

pub(crate) fn window_capture_exclusion_unavailable_reason() -> Option<String> {
    capture_exclusion::streamed_display_reason()
}

pub(crate) fn flush_camera_capture_frame() -> Result<(), String> {
    let result = unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
    if result < 0 {
        Err(crate::i18n::t!(
            "Camera capture compositor flush failed: HRESULT={result}",
            result = result
        ))
    } else {
        Ok(())
    }
}

pub fn set_window_click_through(native: &NativeWindow, click_through: bool) -> bool {
    let hwnd = native.hwnd();
    let bits = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let wanted = if click_through {
            style | bits
        } else {
            style & !bits
        };
        if wanted != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
            if click_through {
                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            }
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        (style & bits == bits) == click_through
    }
}

pub(crate) fn set_ink_overlay_interactive(
    native: &NativeWindow,
    interactive: bool,
) -> std::io::Result<()> {
    ink_overlay::set_interactive(native.hwnd(), interactive)
}

pub(crate) fn foreground_window() -> Option<isize> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_null()).then_some(hwnd as isize)
}

pub(crate) fn restore_foreground_window(hwnd: isize) {
    unsafe {
        if windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd as HWND) != 0 {
            SetForegroundWindow(hwnd as HWND);
        }
    }
}

pub fn restore_borderless_style(_native: &NativeWindow) {}

pub fn remove_popup_window_chrome(_native: &NativeWindow) {}

fn to_rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn display_geometries() -> Vec<DisplayGeometry> {
    scap_targets::Display::list()
        .into_iter()
        .filter_map(|display| {
            let physical = display.raw_handle().physical_bounds()?;
            let logical = display.raw_handle().logical_bounds()?;
            let geometry = DisplayGeometry {
                physical: to_rect(
                    physical.position().x(),
                    physical.position().y(),
                    physical.size().width(),
                    physical.size().height(),
                ),
                logical: to_rect(
                    logical.position().x(),
                    logical.position().y(),
                    logical.size().width(),
                    logical.size().height(),
                ),
            };
            (geometry.physical.is_valid() && geometry.logical.is_valid()).then_some(geometry)
        })
        .collect()
}

fn intersection_area(first: Rect, second: Rect) -> f64 {
    if !first.is_valid() || !second.is_valid() {
        return 0.;
    }
    let width = (first.x + first.width).min(second.x + second.width) - first.x.max(second.x);
    let height = (first.y + first.height).min(second.y + second.height) - first.y.max(second.y);
    if width > 0. && height > 0. {
        width * height
    } else {
        0.
    }
}

fn center_distance_squared(first: Rect, second: Rect) -> f64 {
    let dx = first.x + first.width / 2. - (second.x + second.width / 2.);
    let dy = first.y + first.height / 2. - (second.y + second.height / 2.);
    dx.mul_add(dx, dy * dy)
}

fn select_physical_display(rect: Rect, displays: &[DisplayGeometry]) -> Option<DisplayGeometry> {
    displays
        .iter()
        .max_by(|first, second| {
            intersection_area(rect, first.physical)
                .total_cmp(&intersection_area(rect, second.physical))
                .then_with(|| {
                    center_distance_squared(rect, second.physical)
                        .total_cmp(&center_distance_squared(rect, first.physical))
                })
        })
        .copied()
}

fn select_logical_display(
    rect: Rect,
    displays: &[DisplayGeometry],
    exact: bool,
) -> Option<DisplayGeometry> {
    if exact
        && let Some(display) = displays.iter().find(|display| {
            let bounds = display.logical;
            (rect.x - bounds.x).abs() <= 1.
                && (rect.y - bounds.y).abs() <= 1.
                && (rect.width - bounds.width).abs() <= 1.
                && (rect.height - bounds.height).abs() <= 1.
        })
    {
        return Some(*display);
    }
    displays
        .iter()
        .max_by(|first, second| {
            intersection_area(rect, first.logical)
                .total_cmp(&intersection_area(rect, second.logical))
                .then_with(|| {
                    center_distance_squared(rect, second.logical)
                        .total_cmp(&center_distance_squared(rect, first.logical))
                })
        })
        .copied()
}

fn physical_to_logical(rect: Rect, display: DisplayGeometry) -> Rect {
    let scale_x = display.logical.width / display.physical.width;
    let scale_y = display.logical.height / display.physical.height;
    Rect {
        x: display.logical.x + (rect.x - display.physical.x) * scale_x,
        y: display.logical.y + (rect.y - display.physical.y) * scale_y,
        width: rect.width * scale_x,
        height: rect.height * scale_y,
    }
}

fn logical_to_physical(rect: Rect, display: DisplayGeometry) -> Rect {
    let scale_x = display.physical.width / display.logical.width;
    let scale_y = display.physical.height / display.logical.height;
    Rect {
        x: display.physical.x + (rect.x - display.logical.x) * scale_x,
        y: display.physical.y + (rect.y - display.logical.y) * scale_y,
        width: rect.width * scale_x,
        height: rect.height * scale_y,
    }
}

fn window_physical_frame(native: &NativeWindow) -> Option<Rect> {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        (GetWindowRect(native.hwnd(), &mut rect) != 0).then(|| {
            to_rect(
                rect.left as f64,
                rect.top as f64,
                (rect.right - rect.left) as f64,
                (rect.bottom - rect.top) as f64,
            )
        })
    }
}

fn apply_physical_frame(hwnd: HWND, insert_after: HWND, rect: Rect, flags: u32) {
    if !rect.is_valid() {
        return;
    }
    let x = rect.x.round() as i32;
    let y = rect.y.round() as i32;
    let width = rect.width.round() as i32;
    let height = rect.height.round() as i32;
    unsafe {
        SetWindowPos(hwnd, insert_after, x, y, width, height, flags);
        let mut actual = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut actual) != 0
            && (actual.left != x
                || actual.top != y
                || actual.right - actual.left != width
                || actual.bottom - actual.top != height)
        {
            SetWindowPos(hwnd, insert_after, x, y, width, height, flags);
        }
    }
}

fn set_physical_frame(native: &NativeWindow, rect: Rect) {
    apply_physical_frame(native.hwnd(), HWND_TOP, rect, SWP_NOACTIVATE | SWP_NOZORDER);
}

pub fn window_frame(native: &NativeWindow) -> (f64, f64, f64, f64) {
    window_physical_frame(native)
        .map(|rect| (rect.x, rect.y, rect.width, rect.height))
        .unwrap_or_default()
}

pub fn set_window_frame(native: &NativeWindow, x: f64, y: f64, width: f64, height: f64) {
    set_physical_frame(native, to_rect(x, y, width, height));
}

pub fn window_logical_frame(native: &NativeWindow) -> (f64, f64, f64, f64) {
    let Some(physical) = window_physical_frame(native) else {
        return (0., 0., 0., 0.);
    };
    let displays = display_geometries();
    let logical = select_physical_display(physical, &displays)
        .map(|display| physical_to_logical(physical, display))
        .unwrap_or(physical);
    (logical.x, logical.y, logical.width, logical.height)
}

pub fn set_window_logical_frame(native: &NativeWindow, x: f64, y: f64, width: f64, height: f64) {
    let logical = to_rect(x, y, width, height);
    if !logical.is_valid() {
        return;
    }
    let displays = display_geometries();
    let physical = select_logical_display(logical, &displays, false)
        .map(|display| logical_to_physical(logical, display))
        .unwrap_or(logical);
    set_physical_frame(native, physical);
}

pub fn set_window_input_rects(native: &NativeWindow, rects: &[Bounds<Pixels>], scale: f32) {
    use windows_sys::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
    };
    let physical = |value: Pixels| (f32::from(value) * scale).round() as i32;
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.is_null() {
            return;
        }
        for rect in rects {
            let part = CreateRectRgn(
                physical(rect.origin.x),
                physical(rect.origin.y),
                physical(rect.right()),
                physical(rect.bottom()),
            );
            if !part.is_null() {
                CombineRgn(region, region, part, RGN_OR);
                DeleteObject(part);
            }
        }
        if SetWindowRgn(native.hwnd(), region, 1) == 0 {
            DeleteObject(region);
        }
    }
}

pub fn place_overlay_panel(
    native: &NativeWindow,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    _level: isize,
) {
    let logical = to_rect(x, y, width, height);
    if !logical.is_valid() {
        return;
    }
    let displays = display_geometries();
    let physical = select_logical_display(logical, &displays, true)
        .map(|display| logical_to_physical(logical, display))
        .unwrap_or(logical);
    apply_physical_frame(
        native.hwnd(),
        HWND_TOPMOST,
        physical,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

pub(crate) fn prepare_recording_panel(native: &NativeWindow) -> std::io::Result<()> {
    controls_panel::prepare(native.hwnd())
}

pub fn apply_panel_behavior(window: &Window, behavior: PanelBehavior) {
    let _ = (behavior.join_all_spaces, behavior.shadow);
    let Some(native) = native_window(window) else {
        return;
    };
    let insert_after = if behavior.level > 0 {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            native.hwnd(),
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

pub fn kick_display_link(_window: &Window) {}

pub fn hide_native(native: &NativeWindow) {
    unsafe {
        ShowWindowAsync(native.hwnd(), SW_HIDE);
    }
}

pub fn show_native(native: &NativeWindow) {
    unsafe {
        let command = if IsIconic(native.hwnd()) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        ShowWindowAsync(native.hwnd(), command);
    }
}

pub fn order_front_native(native: &NativeWindow) {
    unsafe {
        SetWindowPos(
            native.hwnd(),
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

fn overlap_is_visible(first: Rect, second: Rect) -> bool {
    const MIN_VISIBLE: f64 = 80.;
    if !first.is_valid() || !second.is_valid() {
        return false;
    }
    let overlap_width =
        (first.x + first.width).min(second.x + second.width) - first.x.max(second.x);
    let overlap_height =
        (first.y + first.height).min(second.y + second.height) - first.y.max(second.y);
    overlap_width >= MIN_VISIBLE.min(first.width) && overlap_height >= MIN_VISIBLE.min(first.height)
}

pub fn frame_is_on_screen(x: f64, y: f64, width: f64, height: f64) -> bool {
    let frame = to_rect(x, y, width, height);
    if !frame.is_valid() {
        return false;
    }
    let displays = display_geometries();
    if displays.is_empty() {
        return true;
    }
    displays
        .iter()
        .any(|display| overlap_is_visible(frame, display.physical))
}

pub fn close_native(native: &NativeWindow) {
    unsafe {
        PostMessageW(native.hwnd(), WM_CLOSE, 0, 0);
    }
}

pub fn minimize_native(native: &NativeWindow) {
    unsafe {
        ShowWindowAsync(native.hwnd(), SW_MINIMIZE);
    }
}

pub fn zoom_native(native: &NativeWindow) {
    unsafe {
        let command = if IsZoomed(native.hwnd()) != 0 {
            SW_RESTORE
        } else {
            SW_MAXIMIZE
        };
        ShowWindowAsync(native.hwnd(), command);
    }
}

pub fn maximize_if_larger_than_work_area(window: &Window, cx: &gpui::App) {
    let Some(native) = native_window(window) else {
        return;
    };
    let Some(display) = window.display(cx) else {
        return;
    };
    let (_, _, width, height) = window_logical_frame(&native);
    let work = display.visible_bounds().size;
    if width > f64::from(f32::from(work.width)) || height > f64::from(f32::from(work.height)) {
        unsafe {
            ShowWindowAsync(native.hwnd(), SW_MAXIMIZE);
        }
    }
}

pub fn window_is_visible(window: &Window) -> bool {
    native_handle(window).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd as HWND) != 0 })
}

pub fn show_window_without_focus(window: &Window) {
    let Some(native) = native_window(window) else {
        return;
    };
    unsafe {
        ShowWindowAsync(native.hwnd(), SW_SHOWNOACTIVATE);
        SetWindowPos(
            native.hwnd(),
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS,
        );
    }
}

pub fn window_number(window: &Window) -> Option<isize> {
    native_handle(window)
}

pub fn open_image_panel(extensions: &[&str]) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new();
    if !extensions.is_empty() {
        dialog = dialog.add_filter(t!("Images"), extensions);
    }
    dialog.pick_file()
}

pub fn open_audio_panel() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(t!("Audio"), &["mp3", "wav", "m4a", "ogg", "flac", "aac"])
        .pick_file()
}

pub fn confirm_dialog(
    title: &str,
    message: &str,
    accept: &str,
    cancel: &str,
    warning: bool,
) -> bool {
    #[cfg(test)]
    if let Some(answer) = super::test_dialogs::confirm() {
        return answer;
    }
    let level = if warning {
        rfd::MessageLevel::Warning
    } else {
        rfd::MessageLevel::Info
    };
    let result = rfd::MessageDialog::new()
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            accept.to_string(),
            cancel.to_string(),
        ))
        .set_level(level)
        .show();
    super::confirmation_accepted(result, accept)
}

pub fn alert_dialog(title: &str, message: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .set_level(rfd::MessageLevel::Info)
        .show();
}

pub fn focus_capture_target_window(id: &scap_targets::WindowId) -> bool {
    let Some(window) = scap_targets::Window::from_id(id) else {
        return false;
    };
    let hwnd = window.raw_handle().inner().0 as HWND;
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd) != 0
    }
}

pub use project_folders::dress as dress_project_folders;
#[cfg(test)]
pub use project_folders::give_test_folder_its_icon;

pub fn install_url_scheme_handler() {
    url_scheme::install();
}

pub fn save_file_panel(suggested: &str, extensions: &[&str]) -> Option<PathBuf> {
    save_file_dialog(rfd::FileDialog::new(), suggested, extensions)
}

pub fn save_file_panel_in(folder: &Path, suggested: &str, extensions: &[&str]) -> Option<PathBuf> {
    save_file_dialog(
        rfd::FileDialog::new().set_directory(folder),
        suggested,
        extensions,
    )
}

fn save_file_dialog(
    dialog: rfd::FileDialog,
    suggested: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    let mut dialog = dialog.set_file_name(suggested);
    if !extensions.is_empty() {
        dialog = dialog.add_filter(t!("Export"), extensions);
    }
    dialog.save_file()
}

pub fn copy_file_to_clipboard(path: &Path, cx: &gpui::App) -> Result<(), String> {
    copy_files_to_clipboard(&[path.to_path_buf()], cx)
}

pub fn copy_files_to_clipboard(paths: &[PathBuf], _cx: &gpui::App) -> Result<(), String> {
    use clipboard_rs::{Clipboard, ClipboardContext};

    let paths = paths
        .iter()
        .map(|path| {
            let path = super::clipboard_file_path(path)?;
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| t!("The clipboard file path is not valid Unicode").to_string())
        })
        .collect::<Result<Vec<_>, String>>()?;
    ClipboardContext::new()
        .map_err(|error| t!("Clipboard unavailable: {error}", error = error))?
        .set_files(paths)
        .map_err(|error| {
            t!(
                "Could not copy the file to the clipboard: {error}",
                error = error
            )
        })
}

pub struct ClipboardImage(clipboard_rs::RustImageData);

pub fn prepare_clipboard_image(bytes: Vec<u8>) -> Result<ClipboardImage, String> {
    use clipboard_rs::RustImageData;
    use clipboard_rs::common::RustImage;

    RustImageData::from_bytes(&bytes)
        .map(ClipboardImage)
        .map_err(|error| t!("Could not load the clipboard image: {error}", error = error))
}

pub fn write_clipboard_image(image: ClipboardImage, _cx: &gpui::App) -> Result<(), String> {
    use clipboard_rs::{Clipboard, ClipboardContext};

    ClipboardContext::new()
        .map_err(|error| t!("Clipboard unavailable: {error}", error = error))?
        .set_image(image.0)
        .map_err(|error| {
            t!(
                "Could not copy the image to the clipboard: {error}",
                error = error
            )
        })
}

pub fn desktop_picture_path() -> Option<PathBuf> {
    None
}

pub fn set_activation_policy(_regular: bool) -> bool {
    false
}

pub fn activation_policy() -> isize {
    -1
}

pub fn show_about_panel(_name: &str, _version: &str) {}

pub fn escape_hotkey_events() -> flume::Receiver<()> {
    flume::unbounded().1
}

pub fn register_escape_hotkey() {}

pub fn unregister_escape_hotkey() {}

#[cfg(test)]
mod tests {
    use super::{Rect, logical_to_physical, overlap_is_visible, physical_to_logical, to_rect};

    fn display(physical: Rect, logical: Rect) -> super::DisplayGeometry {
        super::DisplayGeometry { physical, logical }
    }

    #[test]
    fn converts_negative_mixed_dpi_monitor_coordinates() {
        let display = display(
            to_rect(-2560., -120., 2560., 1440.),
            to_rect(-1706.6666667, -80., 1706.6666667, 960.),
        );
        let logical = physical_to_logical(to_rect(-1280., 600., 1280., 720.), display);
        assert!((logical.x + 853.3333333).abs() < 0.01);
        assert!((logical.y - 400.).abs() < 0.01);
        assert!((logical.width - 853.3333333).abs() < 0.01);
        assert!((logical.height - 480.).abs() < 0.01);
        let physical = logical_to_physical(logical, display);
        assert!((physical.x + 1280.).abs() < 0.01);
        assert!((physical.y - 600.).abs() < 0.01);
        assert!((physical.width - 1280.).abs() < 0.01);
        assert!((physical.height - 720.).abs() < 0.01);
    }

    #[test]
    fn visible_frame_requires_grabbable_overlap() {
        let monitor = to_rect(-1920., 0., 1920., 1080.);
        assert!(overlap_is_visible(
            to_rect(-1910., 20., 100., 100.),
            monitor
        ));
        assert!(!overlap_is_visible(to_rect(-1990., 20., 70., 70.), monitor));
        assert!(!overlap_is_visible(
            to_rect(-1900., 1070., 500., 100.),
            monitor
        ));
        assert!(overlap_is_visible(
            to_rect(-1900., 1070., 500., 10.),
            monitor
        ));
        assert!(!overlap_is_visible(to_rect(0., 0., 0., 100.), monitor));
    }
}

pub fn begin_file_drag(_window: &Window, _path: &std::path::Path) -> bool {
    false
}

pub fn system_settings_frame() -> Option<(f64, f64, f64, f64)> {
    None
}

pub fn app_control_prompt_visible() -> bool {
    false
}

pub fn system_settings_frontmost() -> bool {
    false
}

pub fn window_is_closable(_window: &Window) -> bool {
    false
}

fn shell_item(
    path: &Path,
) -> Result<*mut windows_sys::Win32::UI::Shell::Common::ITEMIDLIST, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::SHParseDisplayName;

    let wide: Vec<u16> = dunce::simplified(path)
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut item = std::ptr::null_mut();
    let result = unsafe {
        SHParseDisplayName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &mut item,
            0,
            std::ptr::null_mut(),
        )
    };
    if result < 0 {
        return Err(format!("SHParseDisplayName failed with {result:#x}"));
    }
    Ok(item)
}

fn reveal_in_one_folder(folder: &Path, items: &[&Path]) -> Result<(), String> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{ILFindLastID, SHOpenFolderAndSelectItems};

    let folder = shell_item(folder)?;
    let items: Vec<_> = items
        .iter()
        .filter_map(|item| shell_item(item).ok())
        .collect();
    let children: Vec<_> = items
        .iter()
        .map(|item| unsafe { ILFindLastID(*item) }.cast_const())
        .collect();
    let result =
        unsafe { SHOpenFolderAndSelectItems(folder, children.len() as u32, children.as_ptr(), 0) };
    for item in items {
        unsafe { CoTaskMemFree(item.cast()) };
    }
    unsafe { CoTaskMemFree(folder.cast()) };
    if result < 0 {
        return Err(format!(
            "SHOpenFolderAndSelectItems failed with {result:#x}"
        ));
    }
    Ok(())
}

pub fn reveal_items(items: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };

    let mut folders: Vec<(&Path, Vec<&Path>)> = Vec::new();
    for item in items {
        let Some(parent) = item.parent() else {
            continue;
        };
        match folders.iter_mut().find(|(folder, _)| *folder == parent) {
            Some((_, children)) => children.push(item),
            None => folders.push((parent, vec![item])),
        }
    }
    let started = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let result = folders
        .iter()
        .try_for_each(|(folder, children)| reveal_in_one_folder(folder, children));
    if started >= 0 {
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(test)]
mod ink_overlay_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    #[test]
    fn ink_overlay_passes_input_through_until_draw_mode_takes_it() {
        let class: Vec<u16> = "STATIC ".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                64,
                64,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let native = NativeWindow(hwnd as isize);
        let style = || unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let passive = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE;

        set_ink_overlay_interactive(&native, false).unwrap();
        assert_eq!(style() & passive, passive);
        set_ink_overlay_interactive(&native, true).unwrap();
        assert_eq!(style() & (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE), 0);
        assert_eq!(
            style() & (WS_EX_TOOLWINDOW | WS_EX_TOPMOST),
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST
        );
        set_ink_overlay_interactive(&native, false).unwrap();
        assert_eq!(style() & passive, passive);
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
    }
}

#[cfg(test)]
mod recording_panel_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HTCLIENT, MA_NOACTIVATE, SendMessageW, WM_LBUTTONDOWN,
        WM_MOUSEACTIVATE, WS_POPUP,
    };

    #[test]
    fn recording_panel_mouse_activation_preserves_the_foreground_window() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let foreground = unsafe { GetForegroundWindow() };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                432,
                60,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let native = NativeWindow(hwnd as isize);
        prepare_recording_panel(&native).unwrap();
        let result = unsafe {
            SendMessageW(
                hwnd,
                WM_MOUSEACTIVATE,
                0,
                ((WM_LBUTTONDOWN as isize) << 16) | HTCLIENT as isize,
            )
        };
        assert_eq!(result, MA_NOACTIVATE as isize);
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
    }
}

#[cfg(test)]
mod input_rects_tests {
    use super::*;
    use gpui::{point, px, size};
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
    };

    #[test]
    fn a_popup_taller_than_the_screen_passes_clicks_outside_its_input_rects() {
        let class: Vec<u16> = "BUTTON\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                200,
                8000,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let native = NativeWindow(hwnd as isize);
        let hit = |y| unsafe { WindowFromPoint(POINT { x: 100, y }) } == hwnd;

        set_window_input_rects(
            &native,
            &[Bounds {
                origin: point(px(0.), px(75.)),
                size: size(px(100.), px(25.)),
            }],
            2.,
        );
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        assert_eq!(window_frame(&native).3, 8000.);
        assert!(hit(175));
        assert!(!hit(50));

        set_window_input_rects(
            &native,
            &[Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(100.), px(100.)),
            }],
            2.,
        );
        assert!(hit(50));
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
    }
}
