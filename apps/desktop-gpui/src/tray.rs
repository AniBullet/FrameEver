//! The macOS status-bar item -- Tauri `src-tauri/src/tray.rs`.
//!
//! The pinned gpui exposes no status-item API at all (nothing in
//! `crates/gpui/src` mentions `NSStatusBar`, `NSStatusItem` or a tray of any
//! kind), so this is built directly on AppKit, the way `platform.rs` builds
//! the colour panel and the open panel.
//!
//! **The threading rule is the whole design.** An NSMenu item's action fires
//! from inside AppKit's *menu-tracking* run loop, a nested loop that runs while
//! the menu is open. Nothing there may touch gpui state: the App RefCell is
//! whatever the interrupted turn left it as. So the ObjC target does exactly
//! one thing -- push the clicked item's tag into a channel -- and a gpui
//! foreground task drains that channel and dispatches with a clean borrow.
//! Same seam the editor's overlay panels use for AppKit callbacks.
//!
//! Menu strings, order and separators are byte-identical to `build_tray_menu`.

use std::path::{Path, PathBuf};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use gpui::{App, Global};

use crate::{
    app_windows,
    hotkeys::{self, HotkeyAction},
    i18n::t,
    library::{self, MediaKind},
    main_window::{Mode, TargetType},
    menus,
    target_overlay::PickerPurpose,
};

/// `MAX_PREVIOUS_ITEMS`.
const MAX_PREVIOUS_ITEMS: usize = 6;
/// `MAX_TITLE_LENGTH`.
const MAX_TITLE_LENGTH: usize = 30;
/// `THUMBNAIL_SIZE`.
const THUMBNAIL_SIZE: u32 = 32;
const ROW_ICON_SIZE: u32 = 32;

fn svg_icon_png(source: &[u8], size: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_data(source, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let bounds = tree.size();
    let scale = (size as f32 / bounds.width()).min(size as f32 / bounds.height());
    let transform = resvg::tiny_skia::Transform::from_translate(
        (size as f32 - bounds.width() * scale) / 2.0,
        (size as f32 - bounds.height() * scale) / 2.0,
    )
    .pre_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

const ROW_ICONS: [&str; 7] = [
    DISPLAY_ICON,
    WINDOW_ICON,
    AREA_ICON,
    SCREENSHOT_ICON,
    IMPORT_ICON,
    SETTINGS_ICON,
    PREVIOUS_ICON,
];
const DISPLAY_ICON: &str = "icons/monitor.svg";
const WINDOW_ICON: &str = "icons/app-window.svg";
const AREA_ICON: &str = "icons/scan.svg";
const SCREENSHOT_ICON: &str = "icons/image.svg";
const IMPORT_ICON: &str = "icons/download.svg";
const SETTINGS_ICON: &str = "icons/settings.svg";
const PREVIOUS_ICON: &str = "icons/film.svg";

fn menu_icon(path: &str) -> Option<Vec<u8>> {
    use gpui::AssetSource as _;
    use std::{collections::HashMap, sync::LazyLock};

    static ICONS: LazyLock<HashMap<&str, Vec<u8>>> = LazyLock::new(|| {
        ROW_ICONS
            .into_iter()
            .filter_map(|path| {
                let source = crate::assets::Assets.load(path).ok()??;
                Some((path, svg_icon_png(&source, ROW_ICON_SIZE)?))
            })
            .collect()
    });
    ICONS.get(path).cloned()
}

/// `get_mode_icon(mode)`. Template images (`icon_as_template(true)`), so macOS
/// tints them for the current menu-bar appearance.
#[cfg(target_os = "macos")]
fn mode_icon(mode: Mode) -> &'static [u8] {
    match mode {
        Mode::Studio => include_bytes!("../assets/tray/tray-default-icon-studio.png"),
        Mode::Instant => include_bytes!("../assets/tray/tray-default-icon-instant.png"),
    }
}

/// `set_tray_stop_icon`.
#[cfg(target_os = "macos")]
const STOP_ICON: &[u8] = include_bytes!("../assets/tray/tray-stop-icon.png");

// ---------------------------------------------------------------------------
// The menu model -- pure, so it can be built and asserted without AppKit
// ---------------------------------------------------------------------------

/// `TrayItem`, minus the four ids this app has no handler for (those items are
/// rendered disabled rather than given an id that would do nothing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayItem {
    OpenCap,
    RecordDisplay,
    RecordWindow,
    RecordArea,
    ScreenshotDisplay,
    ScreenshotWindow,
    ScreenshotArea,
    ImportMedia,
    OpenLibrary,
    OpenSettings,
    RequestPermissions,
    Quit,
    PreviousItem(PathBuf),
    ModeStudio,
    ModeInstant,
    RecordLastArea,
    ScreenshotLastArea,
    StopRecording,
    CancelCountdown,
    PauseRecording,
    ResumeRecording,
    RestartRecording,
    ToggleControls,
    ShowExport,
    ShowCompressions,
    OpenUpdate,
    RestartToUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accelerator {
    pub modifiers: Modifiers,
    pub code: Code,
}

impl From<HotKey> for Accelerator {
    fn from(hotkey: HotKey) -> Self {
        Self {
            modifiers: hotkey.mods,
            code: hotkey.key,
        }
    }
}

/// One row of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Separator,
    Item {
        title: String,
        item: Option<TrayItem>,
        enabled: bool,
        /// A 32x32 PNG, already cover-cropped. `IconMenuItem`'s image.
        icon: Option<Vec<u8>>,
        accelerator: Option<Accelerator>,
    },
    Submenu {
        title: String,
        enabled: bool,
        items: Vec<Entry>,
        icon: Option<Vec<u8>>,
    },
}

impl Entry {
    fn item(title: impl Into<String>, item: TrayItem) -> Self {
        Self::Item {
            title: title.into(),
            item: Some(item),
            enabled: true,
            icon: None,
            accelerator: None,
        }
    }

    fn icon_item(title: impl Into<String>, item: TrayItem, icon: &str) -> Self {
        Self::Item {
            title: title.into(),
            item: Some(item),
            enabled: true,
            icon: menu_icon(icon),
            accelerator: None,
        }
    }

    /// An item with no handler: present, greyed out. `MenuItem::with_id(..,
    /// false, ..)` is how `build_tray_menu` spells the version row.
    fn disabled(title: impl Into<String>) -> Self {
        Self::Item {
            title: title.into(),
            item: None,
            enabled: false,
            icon: None,
            accelerator: None,
        }
    }
}

/// One entry of the Previous submenu.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviousItem {
    pub path: PathBuf,
    pub kind: MediaKind,
    pub pretty_name: String,
    /// The cover-cropped 32x32 thumbnail, PNG-encoded so the AppKit side is a
    /// single `NSImage initWithData:`.
    pub thumbnail: Option<Vec<u8>>,
}

/// `truncate_title`: at most 30 *characters*, with the 30th replaced by an
/// ellipsis. The byte index is taken through `char_indices` because the title
/// is arbitrary user text -- slicing at byte 29 of a Japanese file name would
/// panic.
pub fn truncate_title(title: &str) -> String {
    if title.chars().count() <= MAX_TITLE_LENGTH {
        return title.to_string();
    }
    let truncate_at = MAX_TITLE_LENGTH - 1;
    let byte_index = title
        .char_indices()
        .nth(truncate_at)
        .map(|(index, _)| index)
        .unwrap_or(title.len());
    format!("{}\u{2026}", &title[..byte_index])
}

/// The `🎬 ` / `⚡ ` / `📷 ` prefix `create_previous_submenu` puts in front of
/// every Previous title (trailing space included).
pub fn type_indicator(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Studio => "\u{1f3ac} ",
        MediaKind::Instant => "\u{26a1} ",
        MediaKind::Screenshot => "\u{1f4f7} ",
        MediaKind::Export => "\u{1f4e4} ",
    }
}

/// `load_thumbnail_data`'s geometry: scale so the *smaller* side reaches
/// `size` (cover, not contain), then centre-crop to `size` x `size`.
///
/// Returned as `(scaled_w, scaled_h, x_offset, y_offset)` so the arithmetic can
/// be checked without decoding an image.
pub fn cover_crop_geometry(orig_w: u32, orig_h: u32, size: u32) -> (u32, u32, u32, u32) {
    let scale = (size as f32 / orig_w as f32).max(size as f32 / orig_h as f32);
    let scaled_w = (orig_w as f32 * scale).round() as u32;
    let scaled_h = (orig_h as f32 * scale).round() as u32;
    (
        scaled_w,
        scaled_h,
        scaled_w.saturating_sub(size) / 2,
        scaled_h.saturating_sub(size) / 2,
    )
}

fn load_thumbnail_png(path: &Path) -> Option<Vec<u8>> {
    use image::{GenericImageView, ImageEncoder, RgbaImage, imageops::FilterType};

    let cached = (library::instant_file::is_loose(path) || !source_may_have_alpha(path))
        .then(|| library::thumbnail_rgba(path))
        .flatten();
    let img = match cached {
        Some(rgba) => image::DynamicImage::ImageRgba8(rgba),
        None => image::load_from_memory(&std::fs::read(path).ok()?).ok()?,
    };
    let (orig_w, orig_h) = img.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return None;
    }
    let size = THUMBNAIL_SIZE;
    let (scaled_w, scaled_h, x_offset, y_offset) = cover_crop_geometry(orig_w, orig_h, size);

    let scaled = img.resize_exact(scaled_w, scaled_h, FilterType::Triangle);
    let mut result = RgbaImage::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let src_x = x + x_offset;
            let src_y = y + y_offset;
            if src_x < scaled_w && src_y < scaled_h {
                result.put_pixel(x, y, scaled.get_pixel(src_x, src_y));
            }
        }
    }

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(result.as_raw(), size, size, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(png)
}

fn source_may_have_alpha(path: &Path) -> bool {
    use image::{ImageDecoder, ImageFormat, ImageReader};

    let Ok(reader) = ImageReader::open(path).and_then(ImageReader::with_guessed_format) else {
        return true;
    };
    match reader.format() {
        Some(ImageFormat::Jpeg) => false,
        Some(ImageFormat::Png) => reader
            .into_decoder()
            .ok()
            .is_none_or(|decoder| decoder.color_type().has_alpha()),
        _ => true,
    }
}

/// `load_all_previous_items` + the background thumbnail pass, in one call.
///
/// Reuses the library scan the main window's Recents runs on, so the two lists
/// can never disagree about what is in the library (and `FRAMEEVER_GPUI_STORAGE_DIR`
/// redirects both). Two nuances inherited from that scan rather than from
/// `load_all_previous_items`: each kind is capped at `RECENT_MEDIA_LIMIT`
/// before the merge, and a screenshot sorts by its PNG's timestamp rather than
/// its directory's -- both only observable in a library with more than nine
/// items of one kind created out of order.
pub fn scan_previous(load_thumbnails: bool) -> Vec<PreviousItem> {
    library::recent_media()
        .into_iter()
        .take(MAX_PREVIOUS_ITEMS)
        .map(|item| PreviousItem {
            kind: item.kind,
            pretty_name: item.pretty_name,
            thumbnail: item
                .thumbnail
                .as_deref()
                .filter(|_| load_thumbnails)
                .and_then(load_thumbnail_png),
            path: item.bundle,
        })
        .collect()
}

/// `create_previous_submenu`.
fn previous_submenu(previous: &[PreviousItem]) -> Entry {
    if previous.is_empty() {
        return Entry::Submenu {
            title: t!("Previous").into(),
            enabled: false,
            icon: menu_icon(PREVIOUS_ICON),
            items: vec![Entry::disabled(t!("No recent items"))],
        };
    }
    Entry::Submenu {
        title: t!("Previous").into(),
        enabled: true,
        icon: menu_icon(PREVIOUS_ICON),
        items: previous
            .iter()
            .map(|item| Entry::Item {
                title: format!(
                    "{}{}",
                    type_indicator(item.kind),
                    truncate_title(&item.pretty_name)
                ),
                item: Some(TrayItem::PreviousItem(item.path.clone())),
                enabled: true,
                icon: item.thumbnail.clone(),
                accelerator: None,
            })
            .collect(),
    }
}

/// `create_mode_submenu`: a `✓ ` prefix on the current mode and three spaces on
/// the others, so the labels stay aligned without a real check mark.
fn mode_submenu(mode: Mode) -> Entry {
    let label = |target: Mode, text: &str| {
        Entry::item(
            if mode == target {
                format!("\u{2713} {text}")
            } else {
                format!("   {text}")
            },
            match target {
                Mode::Studio => TrayItem::ModeStudio,
                Mode::Instant => TrayItem::ModeInstant,
            },
        )
    };
    Entry::Submenu {
        title: t!("Select Mode").into(),
        enabled: true,
        icon: None,
        items: vec![
            label(Mode::Studio, t!("Studio")),
            label(Mode::Instant, t!("Instant")),
        ],
    }
}

fn screenshot_submenu(items: Vec<Entry>) -> Entry {
    Entry::Submenu {
        title: t!("Screenshot").into(),
        enabled: true,
        icon: menu_icon(SCREENSHOT_ICON),
        items,
    }
}

/// `build_tray_menu`, minus the onboarding-minimal branch.
#[cfg(any(test, target_os = "macos"))]
pub fn build_menu(mode: Mode, previous: &[PreviousItem], version: &str) -> Vec<Entry> {
    let mut entries = vec![Entry::item(t!("Open Main Window"), TrayItem::OpenCap)];

    entries.push(Entry::icon_item(
        t!("Record Display"),
        TrayItem::RecordDisplay,
        DISPLAY_ICON,
    ));
    entries.push(Entry::icon_item(
        t!("Record Window"),
        TrayItem::RecordWindow,
        WINDOW_ICON,
    ));
    entries.push(Entry::icon_item(
        t!("Record Area"),
        TrayItem::RecordArea,
        AREA_ICON,
    ));
    entries.push(screenshot_submenu(vec![
        Entry::icon_item(
            t!("Screenshot Display"),
            TrayItem::ScreenshotDisplay,
            DISPLAY_ICON,
        ),
        Entry::icon_item(
            t!("Screenshot Window"),
            TrayItem::ScreenshotWindow,
            WINDOW_ICON,
        ),
        Entry::icon_item(t!("Screenshot Area"), TrayItem::ScreenshotArea, AREA_ICON),
    ]));

    entries.push(Entry::icon_item(
        t!("Import Media..."),
        TrayItem::ImportMedia,
        IMPORT_ICON,
    ));

    entries.push(Entry::Separator);
    entries.push(mode_submenu(mode));
    entries.push(previous_submenu(previous));
    entries.push(Entry::Separator);

    entries.push(Entry::item(t!("Open library"), TrayItem::OpenLibrary));
    entries.push(Entry::icon_item(
        t!("Settings"),
        TrayItem::OpenSettings,
        SETTINGS_ICON,
    ));

    entries.push(Entry::Separator);
    entries.push(Entry::disabled(format!("FrameEver v{version}")));
    entries.push(Entry::item(t!("Quit FrameEver"), TrayItem::Quit));

    entries
}

#[cfg(any(target_os = "macos", test))]
pub fn build_onboarding_menu(version: &str) -> Vec<Entry> {
    vec![
        Entry::item(t!("Request Permissions"), TrayItem::RequestPermissions),
        Entry::Separator,
        Entry::disabled(format!("FrameEver v{version}")),
        Entry::item(t!("Quit FrameEver"), TrayItem::Quit),
    ]
}

fn hotkey_action(item: &TrayItem) -> Option<HotkeyAction> {
    match item {
        TrayItem::RecordDisplay => Some(HotkeyAction::OpenRecordingPickerDisplay),
        TrayItem::RecordWindow => Some(HotkeyAction::OpenRecordingPickerWindow),
        TrayItem::RecordArea => Some(HotkeyAction::OpenRecordingPickerArea),
        TrayItem::ScreenshotDisplay => Some(HotkeyAction::ScreenshotDisplay),
        TrayItem::ScreenshotWindow => Some(HotkeyAction::ScreenshotWindow),
        TrayItem::ScreenshotArea => Some(HotkeyAction::ScreenshotArea),
        _ => None,
    }
}

fn decorate_accelerators(entries: &mut [Entry], bound: &dyn Fn(HotkeyAction) -> Option<HotKey>) {
    for entry in entries {
        match entry {
            Entry::Item {
                item: Some(item),
                accelerator,
                ..
            } => {
                *accelerator = hotkey_action(item).and_then(bound).map(Accelerator::from);
            }
            Entry::Submenu { items, .. } => decorate_accelerators(items, bound),
            _ => {}
        }
    }
}

#[cfg(target_os = "macos")]
fn current_menu_entries(cx: &App, mode: Mode, previous: &[PreviousItem]) -> Vec<Entry> {
    if crate::app_windows::onboarding_is_open(cx) && !crate::permissions::necessary_granted() {
        return build_onboarding_menu(crate::menus::app_version());
    }
    let mut entries = build_menu(mode, previous, crate::menus::app_version());
    decorate_accelerators(&mut entries, &|action| hotkeys::accelerator(action, cx));
    entries
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

/// Act on a tray item, with a clean gpui borrow. Public so the harness hook can
/// reach exactly the path a click reaches.
pub fn handle_item(item: TrayItem, cx: &mut App) {
    #[cfg(target_os = "windows")]
    if !windows::action_available(&item, cx) {
        tracing::debug!(?item, "stale tray action is no longer available");
        return;
    }
    tracing::info!(?item, "tray item activated");
    match item {
        TrayItem::OpenCap => {
            app_windows::show_main_window(cx);
            // The status item is clickable while the app is inactive; an
            // Accessory app that just went Regular still needs activating for
            // the window (and the menu bar) to come forward.
            cx.activate(true);
        }
        TrayItem::ScreenshotWindow => {
            app_windows::arm_target_mode(TargetType::Window, PickerPurpose::Screenshot, cx);
        }
        TrayItem::RecordDisplay
        | TrayItem::RecordWindow
        | TrayItem::RecordArea
        | TrayItem::ScreenshotDisplay
        | TrayItem::ScreenshotArea => {
            if let Some(action) = hotkey_action(&item) {
                hotkeys::dispatch(action, cx);
            }
        }
        // `TrayItem::ImportVideo` (`src-tauri/src/tray.rs:839-911`): one
        // picker over both media filters, routed by extension.
        TrayItem::ImportMedia => crate::import::pick_and_import_media(cx),
        TrayItem::OpenLibrary => {
            app_windows::show_library(cx);
            cx.activate(true);
        }
        TrayItem::OpenSettings => {
            app_windows::open_settings(crate::settings_window::last_page(), cx);
            cx.activate(true);
        }
        TrayItem::RequestPermissions => {
            app_windows::open_onboarding(cx);
            cx.activate(true);
        }
        TrayItem::Quit => menus::quit(menus::QuitSource::Tray, cx),
        TrayItem::PreviousItem(path) => {
            #[cfg(target_os = "windows")]
            app_windows::tray_open_library_item(path, cx);
            #[cfg(target_os = "macos")]
            open_previous_item(path, cx);
        }
        TrayItem::ModeStudio => set_mode(Mode::Studio, cx),
        TrayItem::ModeInstant => set_mode(Mode::Instant, cx),
        TrayItem::RecordLastArea => app_windows::tray_capture_last_area(false, cx),
        TrayItem::ScreenshotLastArea => app_windows::tray_capture_last_area(true, cx),
        TrayItem::StopRecording | TrayItem::CancelCountdown => stop_recording(cx),
        TrayItem::PauseRecording | TrayItem::ResumeRecording => {
            let session = crate::session::RecordingSession::global(cx);
            session.update(cx, |session, cx| session.toggle_pause(cx));
        }
        TrayItem::RestartRecording => app_windows::tray_restart_recording(cx),
        TrayItem::ToggleControls => app_windows::tray_toggle_controls(cx),
        TrayItem::ShowExport => app_windows::tray_show_export(cx),
        TrayItem::ShowCompressions => {
            app_windows::show_library(cx);
            cx.activate(true);
        }
        TrayItem::OpenUpdate => crate::updates::open_panel(cx),
        TrayItem::RestartToUpdate => crate::updates::install_and_relaunch(cx),
    }
}

pub fn update_entry(indicator: &crate::updates::Indicator) -> Entry {
    use crate::updates::Indicator;
    match indicator {
        Indicator::Available(version) => Entry::item(
            t!("Update to {version}…", version = version),
            TrayItem::OpenUpdate,
        ),
        Indicator::Downloading {
            version,
            percent: Some(percent),
        } => Entry::item(
            t!(
                "Downloading {version} · {percent}%",
                version = version,
                percent = percent
            ),
            TrayItem::OpenUpdate,
        ),
        Indicator::Downloading { version, .. } => Entry::item(
            t!("Downloading {version}…", version = version),
            TrayItem::OpenUpdate,
        ),
        Indicator::Ready(version) => Entry::item(
            t!("Restart to update to {version}", version = version),
            TrayItem::RestartToUpdate,
        ),
        Indicator::Installing(version) => {
            Entry::disabled(t!("Installing {version}…", version = version))
        }
        Indicator::Failed => Entry::item(t!("Update failed · Try again"), TrayItem::OpenUpdate),
    }
}

/// `handle_mode_selection`: persist, swap the icon, rebuild the menu. All three
/// live in `MainWindow::set_mode` here, which every mode affordance funnels
/// through, so this is `app_windows::set_recording_mode` and nothing else.
fn set_mode(mode: Mode, cx: &mut App) {
    app_windows::set_recording_mode(mode, cx);
    // `MainWindow::set_mode` short-circuits when the mode is unchanged, so
    // refresh here too: the tray must end up consistent whichever way it got
    // there.
    mode_changed(mode, cx);
}

/// `handle_previous_item_click`.
#[cfg(target_os = "macos")]
fn open_previous_item(path: PathBuf, cx: &mut App) {
    use frameever_project::{RecordingMeta, RecordingMetaInner};

    let is_screenshot = frameever_utils::storage::is_project(&path)
        && path.parent().is_some_and(|parent| {
            library::storage()
                .known_dirs(frameever_utils::storage::ProjectKind::Screenshot)
                .iter()
                .any(|dir| dir == parent)
        });

    if is_screenshot {
        app_windows::open_screenshot_editor(path, cx);
        cx.activate(true);
        return;
    }

    if library::instant_file::is_loose(&path) {
        if path.is_file() {
            open_with_finder(&path.to_string_lossy());
        }
        return;
    }

    let meta = match RecordingMeta::load_for_project(&path) {
        Ok(meta) => meta,
        Err(error) => {
            tracing::error!("Failed to load recording meta for previous item: {error}");
            return;
        }
    };

    match &meta.inner {
        RecordingMetaInner::Studio(_) => {
            app_windows::open_editor(path, cx);
            cx.activate(true);
        }
        RecordingMetaInner::Instant(_) => {
            let mp4 = path.join("content/output.mp4");
            if mp4.exists() {
                #[cfg(target_os = "windows")]
                cx.open_with_system(&mp4);
                #[cfg(not(target_os = "windows"))]
                open_with_finder(&mp4.to_string_lossy());
            }
        }
    }
}

/// `tauri_plugin_opener`'s `open_url` / `open_path`, which on macOS are both
/// `open <thing>` -- the same spawn `library::open_recording_folder` uses.
#[cfg(not(target_os = "windows"))]
fn open_with_finder(target: &str) {
    #[cfg(target_os = "macos")]
    if let Err(error) = std::process::Command::new("open").arg(target).spawn() {
        tracing::warn!(target, "opening from the tray failed: {error}");
    }
    #[cfg(not(target_os = "macos"))]
    let _ = target;
}

/// The status item was clicked while a recording is running: stop it, exactly
/// as `on_tray_icon_event` does.
fn stop_recording(cx: &mut App) {
    let session = crate::session::RecordingSession::global(cx);
    session.update(cx, |session, cx| session.stop(cx));
}

// ---------------------------------------------------------------------------
// Verification hooks
// ---------------------------------------------------------------------------

/// A flat, greppable rendering of the menu -- what the verification run diffs
/// against `build_tray_menu`. Submenu rows are indented two spaces; a disabled
/// row is suffixed with ` [disabled]`; a row with a thumbnail with ` [icon]`.
pub fn describe_menu(entries: &[Entry]) -> String {
    fn walk(entries: &[Entry], depth: usize, out: &mut String) {
        for entry in entries {
            let pad = "  ".repeat(depth);
            match entry {
                Entry::Separator => out.push_str(&format!("{pad}---\n")),
                Entry::Item {
                    title,
                    enabled,
                    icon,
                    ..
                } => out.push_str(&format!(
                    "{pad}{title}{}{}\n",
                    if *enabled { "" } else { " [disabled]" },
                    if icon.is_some() { " [icon]" } else { "" }
                )),
                Entry::Submenu {
                    title,
                    enabled,
                    items,
                    ..
                } => {
                    out.push_str(&format!(
                        "{pad}{title}{}\n",
                        if *enabled { "" } else { " [disabled]" }
                    ));
                    walk(items, depth + 1, out);
                }
            }
        }
    }
    let mut out = String::new();
    walk(entries, 0, &mut out);
    out
}

/// `FRAMEEVER_GPUI_AUTO_TRAY=<spec>` picks a menu row and activates it through
/// [`handle_item`] -- the exact function the ObjC action's channel drain calls,
/// so the harness path and the click path are one path. It exists for the same
/// reason as every other `FRAMEEVER_GPUI_AUTO_*` hook: unprivileged synthetic clicks
/// are dropped, and a status-item menu is a nested tracking run loop on top of
/// that.
///
/// `FRAMEEVER_GPUI_TRAY_DUMP=<path>` writes [`describe_menu`] of the live menu.
pub fn drive_from_env(cx: &mut App) {
    let spec = std::env::var("FRAMEEVER_GPUI_AUTO_TRAY")
        .ok()
        .filter(|s| !s.is_empty());
    let dump = std::env::var("FRAMEEVER_GPUI_TRAY_DUMP")
        .ok()
        .filter(|s| !s.is_empty());
    let delay_ms = std::env::var("FRAMEEVER_GPUI_AUTO_TRAY_DELAY")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(3000);
    if spec.is_none() && dump.is_none() {
        return;
    }

    cx.spawn(async move |cx| {
        // The Previous submenu is filled by a background scan; wait for it or
        // the dump would show an empty one and `previous:N` would find nothing.
        cx.background_executor()
            .timer(std::time::Duration::from_millis(delay_ms))
            .await;
        cx.update(|cx| {
            if let Some(path) = dump {
                let text = describe_menu(&menu_snapshot(cx));
                tracing::info!(path, "writing the tray menu dump");
                if let Err(error) = std::fs::write(&path, text) {
                    tracing::error!("tray menu dump failed: {error}");
                }
            }
            let Some(spec) = spec else { return };
            for spec in spec.split(';').filter(|spec| !spec.is_empty()) {
                match harness_item(spec, cx) {
                    Some(item) => handle_item(item, cx),
                    None if spec == "stop" => stop_recording(cx),
                    None => tracing::error!(spec, "FRAMEEVER_GPUI_AUTO_TRAY: unknown item"),
                }
            }
        });
    })
    .detach();
}

fn harness_item(spec: &str, cx: &App) -> Option<TrayItem> {
    if let Some(index) = spec.strip_prefix("previous:") {
        let index: usize = index.parse().ok()?;
        let item = previous_items(cx).into_iter().nth(index)?;
        return Some(TrayItem::PreviousItem(item.path));
    }
    Some(match spec {
        "open_main" => TrayItem::OpenCap,
        "record_display" => TrayItem::RecordDisplay,
        "record_window" => TrayItem::RecordWindow,
        "record_area" => TrayItem::RecordArea,
        "screenshot_display" => TrayItem::ScreenshotDisplay,
        "screenshot_window" => TrayItem::ScreenshotWindow,
        "screenshot_area" => TrayItem::ScreenshotArea,
        "import_media" => TrayItem::ImportMedia,
        "library" => TrayItem::OpenLibrary,
        "settings" => TrayItem::OpenSettings,
        "quit" => TrayItem::Quit,
        "mode_studio" => TrayItem::ModeStudio,
        "mode_instant" => TrayItem::ModeInstant,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// The AppKit status item
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use gpui::{App, Global};
    use objc2::rc::Id;
    use objc2::runtime::{AnyObject, Sel};
    use objc2::{ClassType, DeclaredClass, class, msg_send, msg_send_id, sel};
    use objc2_foundation::NSString;

    use super::{
        Entry, PreviousItem, STOP_ICON, TrayItem, current_menu_entries, handle_item, mode_icon,
        scan_previous, stop_recording,
    };
    use crate::main_window::Mode;

    /// `NSVariableStatusItemLength`.
    const NS_VARIABLE_STATUS_ITEM_LENGTH: f64 = -1.0;
    /// The point height tray-icon and muda both scale a status-item image and a
    /// menu-item icon to.
    const ICON_HEIGHT: f64 = 18.0;
    /// Not a menu item: the status button itself, clicked mid-recording.
    const STOP_TAG: isize = -1;

    thread_local! {
        /// The live sender, read by the ObjC action. `thread_local` for the
        /// reason `COLOR_PANEL_TX` is: AppKit only calls the action on the main
        /// thread, so it needs no lock.
        static TRAY_TX: RefCell<Option<flume::Sender<isize>>> = const { RefCell::new(None) };
    }

    objc2::declare_class!(
        /// The receiver for every tray action. No ivars: the tag identifies the
        /// item and the sender lives in the thread-local above.
        struct TrayTarget;

        unsafe impl ClassType for TrayTarget {
            type Super = objc2::runtime::NSObject;
            type Mutability = objc2::mutability::InteriorMutable;
            const NAME: &'static str = "FrameEverGpuiTrayTarget";
        }

        impl DeclaredClass for TrayTarget {}

        unsafe impl TrayTarget {
            /// Fires inside AppKit's menu-tracking run loop. Touching gpui here
            /// is what "RefCell already borrowed" looks like, so it only posts
            /// the tag.
            #[method(capTrayItem:)]
            fn tray_item(&self, sender: *mut AnyObject) {
                if sender.is_null() {
                    return;
                }
                let tag: isize = unsafe { msg_send![sender, tag] };
                post(tag);
            }

            /// The status button's action while a recording is running.
            #[method(capTrayStop:)]
            fn tray_stop(&self, _sender: *mut AnyObject) {
                post(STOP_TAG);
            }
        }
    );

    fn post(tag: isize) {
        TRAY_TX.with(|tx| {
            if let Some(sender) = tx.borrow().as_ref() {
                let _ = sender.send(tag);
            }
        });
    }

    struct Tray {
        status_item: Id<AnyObject>,
        target: Id<TrayTarget>,
        /// Retained so the menu can be detached (recording) and reattached
        /// (stopped) without rebuilding it.
        menu: Option<Id<AnyObject>>,
        /// Tag -> item, rebuilt with the menu. The index *is* the tag.
        actions: Vec<TrayItem>,
        mode: Mode,
        previous: Vec<PreviousItem>,
        recording: bool,
    }

    impl Global for Tray {}

    /// Install the status item. Called once from `main`, after the window
    /// registry exists -- every handler reaches into it.
    pub fn init(cx: &mut App) {
        let Some(tray) = create_status_item() else {
            tracing::error!("no NSStatusItem; the tray is not available");
            return;
        };
        cx.set_global(tray);

        let (tx, rx) = flume::unbounded::<isize>();
        TRAY_TX.with(|slot| *slot.borrow_mut() = Some(tx));

        // The drain. One task for the life of the process: every tray click
        // arrives here, on the foreground executor, with nothing borrowed.
        cx.spawn(async move |cx| {
            while let Ok(tag) = rx.recv_async().await {
                cx.update(|cx| {
                    if tag == STOP_TAG {
                        stop_recording(cx);
                        return;
                    }
                    let item = cx.global::<Tray>().actions.get(tag as usize).cloned();
                    match item {
                        Some(item) => handle_item(item, cx),
                        None => tracing::warn!(tag, "tray click with no item behind it"),
                    }
                });
            }
        })
        .detach();

        rebuild(cx);

        // `create_tray`'s background thumbnail pass: the menu is up immediately
        // with no Previous items, and the library scan (plus six image decodes)
        // replaces it when it lands.
        cx.spawn(async move |cx| {
            let previous = cx
                .background_executor()
                .spawn(async { scan_previous(true) })
                .await;
            cx.update(|cx| {
                cx.global_mut::<Tray>().previous = previous;
                rebuild(cx);
            });
        })
        .detach();
    }

    fn create_status_item() -> Option<Tray> {
        unsafe {
            let status_bar: *mut AnyObject = msg_send![class!(NSStatusBar), systemStatusBar];
            if status_bar.is_null() {
                return None;
            }
            let raw: *mut AnyObject =
                msg_send![status_bar, statusItemWithLength: NS_VARIABLE_STATUS_ITEM_LENGTH];
            // `statusItemWithLength:` hands back an autoreleased object owned
            // by the status bar; retain it for as long as we hold it, and never
            // release it -- removing a status item is what makes it disappear
            // from the menu bar, and this one lives for the process.
            let status_item = Id::retain(raw)?;
            let target: Id<TrayTarget> = msg_send_id![TrayTarget::alloc(), init];

            let mode = Mode::from_store();
            let tray = Tray {
                status_item,
                target,
                menu: None,
                actions: Vec::new(),
                mode,
                previous: Vec::new(),
                recording: false,
            };
            set_button_image(&tray, mode_icon(mode));
            let button: *mut AnyObject = msg_send![&*tray.status_item, button];
            let visible: bool = msg_send![&*tray.status_item, isVisible];
            let frame: objc2_foundation::NSRect = if button.is_null() {
                objc2_foundation::NSRect::new(
                    objc2_foundation::NSPoint::new(0., 0.),
                    objc2_foundation::NSSize::new(0., 0.),
                )
            } else {
                msg_send![button, frame]
            };
            tracing::info!(
                has_button = !button.is_null(),
                visible,
                width = frame.size.width,
                height = frame.size.height,
                ?mode,
                "status item created"
            );
            Some(tray)
        }
    }

    /// `set_icon_for_ns_status_item_button`: an 18pt-tall template image on the
    /// status item's button.
    fn set_button_image(tray: &Tray, png: &[u8]) {
        unsafe {
            let button: *mut AnyObject = msg_send![&*tray.status_item, button];
            if button.is_null() {
                return;
            }
            let Some(image) = ns_image(png, ICON_HEIGHT) else {
                return;
            };
            let _: () = msg_send![button, setImage: &*image];
            // `icon_as_template(cfg!(target_os = "macos"))` in `create_tray`.
            let _: () = msg_send![&*image, setTemplate: true];
            // The verification seam. A machine with a full menu bar parks
            // overflow status items behind the notch, where they cannot be
            // photographed -- so which icon is on the button is logged, keyed
            // by the asset's byte length (each of the four differs).
            tracing::info!(
                icon = icon_name(png),
                bytes = png.len(),
                "status item icon set"
            );
        }
    }

    fn icon_name(png: &[u8]) -> &'static str {
        if std::ptr::eq(png.as_ptr(), STOP_ICON.as_ptr()) {
            return "stop";
        }
        for mode in [Mode::Studio, Mode::Instant] {
            if std::ptr::eq(png.as_ptr(), mode_icon(mode).as_ptr()) {
                return match mode {
                    Mode::Studio => "studio",
                    Mode::Instant => "instant",
                };
            }
        }
        "unknown"
    }

    /// An `NSImage` from PNG bytes, scaled to `height` points with its aspect
    /// preserved -- the conversion muda and tray-icon both do.
    fn ns_image(png: &[u8], height: f64) -> Option<Id<AnyObject>> {
        unsafe {
            let data: *mut AnyObject = msg_send![
                class!(NSData),
                dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(),
                length: png.len(),
            ];
            if data.is_null() {
                return None;
            }
            let alloc: *mut AnyObject = msg_send![class!(NSImage), alloc];
            let raw: *mut AnyObject = msg_send![alloc, initWithData: data];
            let image = Id::from_raw(raw)?;
            let size: objc2_foundation::NSSize = msg_send![&*image, size];
            if size.height > 0.0 {
                let width = size.width / (size.height / height);
                let _: () = msg_send![
                    &*image,
                    setSize: objc2_foundation::NSSize::new(width, height)
                ];
            }
            Some(image)
        }
    }

    /// Rebuild the menu from the current mode and Previous cache, and attach it
    /// (unless a recording is running, in which case the *button* owns the
    /// click -- see [`set_recording`]).
    pub fn rebuild(cx: &mut App) {
        if !cx.has_global::<Tray>() {
            return;
        }
        let (mode, previous) = {
            let tray = cx.global::<Tray>();
            (tray.mode, tray.previous.clone())
        };
        let entries = current_menu_entries(cx, mode, &previous);

        let mut actions = Vec::new();
        let menu = {
            let tray = cx.global::<Tray>();
            build_ns_menu(&entries, &tray.target, &mut actions)
        };

        let recording = cx.global::<Tray>().recording;
        unsafe {
            if !recording {
                let tray = cx.global::<Tray>();
                let _: () = msg_send![&*tray.status_item, setMenu: &*menu];
            }
        }

        let tray = cx.global_mut::<Tray>();
        tray.actions = actions;
        tray.menu = Some(menu);
    }

    fn build_ns_menu(
        entries: &[Entry],
        target: &TrayTarget,
        actions: &mut Vec<TrayItem>,
    ) -> Id<AnyObject> {
        unsafe {
            let alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
            let raw: *mut AnyObject = msg_send![alloc, init];
            let menu = Id::from_raw(raw).expect("NSMenu init returned nil");
            // Without this AppKit decides an item's enabled state from whether
            // its target responds to the action -- which ours always does, so
            // the four deliberately-disabled rows would come back enabled.
            let _: () = msg_send![&*menu, setAutoenablesItems: false];

            for entry in entries {
                let item = build_ns_item(entry, target, actions);
                let _: () = msg_send![&*menu, addItem: &*item];
            }
            menu
        }
    }

    fn build_ns_item(
        entry: &Entry,
        target: &TrayTarget,
        actions: &mut Vec<TrayItem>,
    ) -> Id<AnyObject> {
        unsafe {
            match entry {
                Entry::Separator => {
                    let raw: *mut AnyObject = msg_send![class!(NSMenuItem), separatorItem];
                    Id::retain(raw).expect("separatorItem returned nil")
                }
                Entry::Item {
                    title,
                    item,
                    enabled,
                    icon,
                    ..
                } => {
                    let menu_item = new_menu_item(title, sel!(capTrayItem:));
                    let _: () = msg_send![&*menu_item, setTarget: target];
                    let _: () = msg_send![&*menu_item, setEnabled: *enabled && item.is_some()];
                    if let Some(item) = item {
                        let tag = actions.len() as isize;
                        let _: () = msg_send![&*menu_item, setTag: tag];
                        actions.push(item.clone());
                    }
                    if let Some(icon) = icon
                        && let Some(image) = ns_image(icon, ICON_HEIGHT)
                    {
                        let _: () = msg_send![&*menu_item, setImage: &*image];
                    }
                    menu_item
                }
                Entry::Submenu {
                    title,
                    enabled,
                    items,
                    ..
                } => {
                    let menu_item = new_menu_item(title, sel!(capTrayItem:));
                    let submenu = build_ns_menu(items, target, actions);
                    let _: () = msg_send![&*menu_item, setSubmenu: &*submenu];
                    let _: () = msg_send![&*menu_item, setEnabled: *enabled];
                    menu_item
                }
            }
        }
    }

    fn new_menu_item(title: &str, action: Sel) -> Id<AnyObject> {
        unsafe {
            let alloc: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
            let raw: *mut AnyObject = msg_send![
                alloc,
                initWithTitle: &*NSString::from_str(title),
                action: action,
                keyEquivalent: &*NSString::from_str(""),
            ];
            Id::from_raw(raw).expect("NSMenuItem init returned nil")
        }
    }

    /// `RecordingStarted` / `RecordingStopped`.
    ///
    /// The icon swap is the visible half; the mechanism is the other one. A
    /// status item with a menu attached never delivers its button's action --
    /// AppKit opens the menu instead -- so stopping a recording by clicking the
    /// status item means *detaching* the menu and giving the button a
    /// target/action, then putting the menu back when the recording ends.
    pub fn set_recording(recording: bool, cx: &mut App) {
        if !cx.has_global::<Tray>() {
            return;
        }
        cx.global_mut::<Tray>().recording = recording;
        let tray = cx.global::<Tray>();
        unsafe {
            let button: *mut AnyObject = msg_send![&*tray.status_item, button];
            if recording {
                let _: () =
                    msg_send![&*tray.status_item, setMenu: std::ptr::null_mut::<AnyObject>()];
                if !button.is_null() {
                    let _: () = msg_send![button, setTarget: &*tray.target];
                    let _: () = msg_send![button, setAction: Some(sel!(capTrayStop:))];
                }
                set_button_image(tray, STOP_ICON);
            } else {
                if !button.is_null() {
                    let _: () = msg_send![button, setAction: None::<Sel>];
                    let _: () = msg_send![button, setTarget: std::ptr::null_mut::<AnyObject>()];
                }
                if let Some(menu) = &tray.menu {
                    let _: () = msg_send![&*tray.status_item, setMenu: &**menu];
                }
                let icon = mode_icon(tray.mode);
                set_button_image(tray, icon);
            }
        }
        tracing::info!(recording, "tray recording state");
    }

    /// `update_tray_icon_for_mode` + `refresh_tray_menu`: the icon follows the
    /// mode and the ✓ moves.
    ///
    /// Takes the mode rather than re-reading the store, because the caller has
    /// only just written it and a re-read is a race the tray loses (the ✓ stays
    /// on the old mode and the icon never swaps).
    pub fn mode_changed(mode: Mode, cx: &mut App) {
        if !cx.has_global::<Tray>() {
            return;
        }
        if cx.global::<Tray>().mode == mode {
            return;
        }
        cx.global_mut::<Tray>().mode = mode;
        if !cx.global::<Tray>().recording {
            let tray = cx.global::<Tray>();
            set_button_image(tray, mode_icon(mode));
        }
        rebuild(cx);
    }

    /// `NewStudioRecordingAdded` -> `add_new_item_to_cache` + `refresh_tray_menu`.
    pub fn refresh_previous(cx: &mut App) {
        if !cx.has_global::<Tray>() {
            return;
        }
        cx.spawn(async move |cx| {
            let previous = cx
                .background_executor()
                .spawn(async { scan_previous(true) })
                .await;
            cx.update(|cx| {
                if !cx.has_global::<Tray>() {
                    return;
                }
                cx.global_mut::<Tray>().previous = previous;
                rebuild(cx);
            });
        })
        .detach();
    }

    /// The Previous items currently in the menu -- the harness reads this to
    /// pick one to activate, and the recording-lifecycle check asserts the new
    /// recording landed in it.
    pub fn previous_items(cx: &App) -> Vec<PreviousItem> {
        if !cx.has_global::<Tray>() {
            return Vec::new();
        }
        cx.global::<Tray>().previous.clone()
    }

    /// The menu as it currently stands, for the harness dump.
    pub fn menu_snapshot(cx: &App) -> Vec<Entry> {
        if !cx.has_global::<Tray>() {
            return Vec::new();
        }
        let tray = cx.global::<Tray>();
        current_menu_entries(cx, tray.mode, &tray.previous)
    }

    pub fn refresh_menu(cx: &mut App) {
        rebuild(cx);
    }
}

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::*;

/// Keeps the `Global` import honest on non-mac builds.
#[allow(dead_code)]
fn _global_bound<T: Global>() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_truncate_at_thirty_characters() {
        assert_eq!(truncate_title("short"), "short");
        let exactly_thirty = "a".repeat(30);
        assert_eq!(truncate_title(&exactly_thirty), exactly_thirty);

        let thirty_one = "a".repeat(31);
        let truncated = truncate_title(&thirty_one);
        assert_eq!(truncated.chars().count(), 30);
        assert!(truncated.ends_with('\u{2026}'));
        assert_eq!(truncated, format!("{}\u{2026}", "a".repeat(29)));
    }

    /// The byte-index dance in `truncate_title` exists for exactly this: a
    /// title of multi-byte characters must not be sliced mid-character.
    #[test]
    fn titles_truncate_on_character_boundaries() {
        let japanese = "画面収録".repeat(10); // 40 characters, 120 bytes
        let truncated = truncate_title(&japanese);
        assert_eq!(truncated.chars().count(), 30);
        assert!(truncated.ends_with('\u{2026}'));
        assert!(truncated.starts_with("画面収録"));

        // A grapheme built from a base plus a combining mark still counts as
        // two `char`s, which is what the Tauri version counts too.
        let combining = "e\u{0301}".repeat(20);
        assert_eq!(truncate_title(&combining).chars().count(), 30);
    }

    /// `load_thumbnail_data`'s cover-crop: the scale is the *max* of the two
    /// ratios, so the short side reaches 32 and the long side overhangs, and
    /// the overhang is split evenly.
    #[test]
    fn thumbnails_cover_crop_from_the_centre() {
        // Wide: 1920x1080 -> scale 32/1080, so 57x32 with 12px cropped each side.
        assert_eq!(cover_crop_geometry(1920, 1080, 32), (57, 32, 12, 0));
        // Tall: 1080x1920 -> the transpose.
        assert_eq!(cover_crop_geometry(1080, 1920, 32), (32, 57, 0, 12));
        // Square: no crop at all.
        assert_eq!(cover_crop_geometry(424, 424, 32), (32, 32, 0, 0));
        // Smaller than the target still upscales to cover.
        assert_eq!(cover_crop_geometry(16, 8, 32), (64, 32, 16, 0));
    }

    fn temp_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("frameever-tray-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        root
    }

    fn bundle_display_jpg(bundle: &Path, width: u32, height: u32) -> PathBuf {
        let screenshots = bundle.join("screenshots");
        std::fs::create_dir_all(&screenshots).unwrap();
        let display = screenshots.join("display.jpg");
        image::RgbImage::from_fn(width, height, |x, y| {
            let noise = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)) % 48;
            image::Rgb([
                (x * 255 / width) as u8 ^ noise as u8,
                (y * 255 / height) as u8,
                ((x + y) % 256) as u8,
            ])
        })
        .save_with_format(&display, image::ImageFormat::Jpeg)
        .unwrap();
        display
    }

    fn cached_thumbnails(display: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(display.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("thumbnail-"))
            })
            .collect()
    }

    #[test]
    fn a_plain_video_gets_a_previous_item_thumbnail_from_its_first_frame() {
        let root = temp_root("loose-video");
        std::fs::create_dir_all(&root).unwrap();
        let video = root.join("Quick take.mp4");
        std::fs::write(
            &video,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../crates/video-decode/tests/fixtures/h264-no-reordering.mp4"
            )),
        )
        .unwrap();

        let png = load_thumbnail_png(&video).expect("a thumbnail from the first frame");

        let icon = image::load_from_memory(&png).unwrap();
        assert_eq!(
            (icon.width(), icon.height()),
            (THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        );
    }

    #[test]
    fn previous_thumbnails_reuse_the_recents_cache() {
        let root = temp_root("cache");
        let display = bundle_display_jpg(&root.join("bundle.ever"), 1512, 982);

        let cold = load_thumbnail_png(&display).expect("a thumbnail from the original");
        let cold = image::load_from_memory(&cold).unwrap();
        assert_eq!(
            (cold.width(), cold.height()),
            (THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        );
        let cached = cached_thumbnails(&display);
        assert_eq!(cached.len(), 1, "the first scan fills the Recents cache");
        assert_eq!(image::image_dimensions(&cached[0]).unwrap(), (392, 255));

        let marker = image::Rgb([200, 30, 90]);
        image::RgbImage::from_pixel(392, 255, marker)
            .save_with_format(&cached[0], image::ImageFormat::Jpeg)
            .unwrap();
        let marker_bytes = std::fs::read(&cached[0]).unwrap();

        let warm = load_thumbnail_png(&display).expect("a thumbnail from the cache");
        assert_eq!(cached_thumbnails(&display), cached);
        assert_eq!(
            std::fs::read(&cached[0]).unwrap(),
            marker_bytes,
            "a hit rewrites nothing"
        );
        let warm = image::load_from_memory(&warm).unwrap().into_rgb8();
        assert!(
            warm.pixels().all(|pixel| pixel
                .0
                .iter()
                .zip(marker.0)
                .all(|(a, b)| a.abs_diff(b) <= 3)),
            "the warm icon is built from the cached thumbnail, not the original"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn previous_thumbnails_keep_png_transparency_cold_and_warm() {
        let root = temp_root("alpha");
        std::fs::create_dir_all(&root).unwrap();
        let png = root.join("screenshot.png");
        image::RgbaImage::from_fn(800, 600, |x, _| {
            if x < 400 {
                image::Rgba([0, 0, 0, 0])
            } else {
                image::Rgba([220, 40, 40, 255])
            }
        })
        .save_with_format(&png, image::ImageFormat::Png)
        .unwrap();

        for scan in ["cold", "warm"] {
            let icon = image::load_from_memory(&load_thumbnail_png(&png).unwrap())
                .unwrap()
                .into_rgba8();
            assert_eq!(icon.dimensions(), (THUMBNAIL_SIZE, THUMBNAIL_SIZE));
            assert!(
                icon.get_pixel(2, 16)[3] < 8,
                "{scan} scan lost the transparent half"
            );
            assert!(
                icon.get_pixel(29, 16)[3] > 247,
                "{scan} scan lost the opaque half"
            );
        }
        let cache = library::thumbnail_cache_file(&png).unwrap();
        assert!(
            !cache.exists(),
            "a transparent PNG never goes through the alpha-dropping cache"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn previous_thumbnails_reuse_the_cache_for_an_opaque_png() {
        let root = temp_root("opaque-png");
        std::fs::create_dir_all(&root).unwrap();
        let png = root.join("screenshot.png");
        image::RgbImage::from_pixel(1280, 720, image::Rgb([20, 120, 220]))
            .save_with_format(&png, image::ImageFormat::Png)
            .unwrap();
        let cache = library::thumbnail_cache_file(&png).unwrap();
        std::fs::remove_file(&cache).ok();

        let cold = image::load_from_memory(&load_thumbnail_png(&png).unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(cold.dimensions(), (THUMBNAIL_SIZE, THUMBNAIL_SIZE));
        assert_eq!(cold.get_pixel(0, 0)[3], 255);
        assert!(cache.exists(), "the first scan fills the shared cache");

        let marker = image::Rgb([200, 30, 90]);
        image::RgbImage::from_pixel(398, 224, marker)
            .save_with_format(&cache, image::ImageFormat::Jpeg)
            .unwrap();
        let warm = image::load_from_memory(&load_thumbnail_png(&png).unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(warm.dimensions(), (THUMBNAIL_SIZE, THUMBNAIL_SIZE));
        assert!(
            warm.pixels().all(|pixel| pixel.0[..3]
                .iter()
                .zip(marker.0)
                .all(|(a, b)| a.abs_diff(b) <= 3)
                && pixel.0[3] == 255),
            "the warm icon is built from the cached thumbnail, not the original"
        );

        std::fs::remove_file(&cache).ok();
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    #[ignore]
    fn benchmark_previous_thumbnails() {
        use std::time::Instant;

        let root = temp_root("bench");
        let displays: Vec<_> = (0..MAX_PREVIOUS_ITEMS)
            .map(|index| bundle_display_jpg(&root.join(format!("{index}.ever")), 3024, 1964))
            .collect();
        let scan = || {
            let start = Instant::now();
            for display in &displays {
                let png = load_thumbnail_png(display).unwrap();
                assert_eq!(
                    image::load_from_memory(&png).unwrap().width(),
                    THUMBNAIL_SIZE
                );
            }
            start.elapsed().as_secs_f64() * 1000.0
        };
        let mut cold = Vec::new();
        let mut warm = Vec::new();
        for _ in 0..5 {
            for display in &displays {
                for path in cached_thumbnails(display) {
                    std::fs::remove_file(path).unwrap();
                }
            }
            cold.push(scan());
            warm.push(scan());
        }
        cold.sort_by(f64::total_cmp);
        warm.sort_by(f64::total_cmp);
        println!(
            "{{\"items\":{MAX_PREVIOUS_ITEMS},\"source\":\"3024x1964 jpeg\",\"cold_scan_median_ms\":{:.1},\"warm_scan_median_ms\":{:.1}}}",
            cold[2], warm[2]
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    #[ignore]
    fn benchmark_previous_screenshot_thumbnails() {
        use std::time::Instant;

        let root = temp_root("bench-png");
        std::fs::create_dir_all(&root).unwrap();
        let screenshots: Vec<_> = (0..MAX_PREVIOUS_ITEMS)
            .map(|index| {
                let png = root.join(format!("{index}.png"));
                image::RgbImage::from_fn(3840, 2160, |x, y| {
                    image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
                })
                .save_with_format(&png, image::ImageFormat::Png)
                .unwrap();
                png
            })
            .collect();
        let scan = || {
            let start = Instant::now();
            for screenshot in &screenshots {
                assert!(load_thumbnail_png(screenshot).is_some());
            }
            start.elapsed().as_secs_f64() * 1000.0
        };
        scan();
        let mut warm: Vec<f64> = (0..5).map(|_| scan()).collect();
        warm.sort_by(f64::total_cmp);
        println!(
            "{{\"items\":{MAX_PREVIOUS_ITEMS},\"source\":\"3840x2160 rgb png\",\"warm_scan_median_ms\":{:.1}}}",
            warm[2]
        );
        for screenshot in &screenshots {
            if let Some(cache) = library::thumbnail_cache_file(screenshot) {
                std::fs::remove_file(cache).ok();
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    fn titles(entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                Entry::Separator => "-".to_string(),
                Entry::Item { title, .. } => title.clone(),
                Entry::Submenu { title, .. } => title.clone(),
            })
            .collect()
    }

    #[test]
    fn onboarding_menu_is_permissions_only() {
        let menu = build_onboarding_menu("0.1.0");
        assert_eq!(
            titles(&menu),
            vec![
                "Request Permissions",
                "-",
                "FrameEver v0.1.0",
                "Quit FrameEver",
            ]
        );
    }

    #[test]
    fn menu_matches_build_tray_menu() {
        let menu = build_menu(Mode::Studio, &[], "0.1.0");
        assert_eq!(
            titles(&menu),
            vec![
                "Open Main Window",
                "Record Display",
                "Record Window",
                "Record Area",
                "Screenshot",
                "Import Media...",
                "-",
                "Select Mode",
                "Previous",
                "-",
                "Open library",
                "Settings",
                "-",
                "FrameEver v0.1.0",
                "Quit FrameEver",
            ]
        );
    }

    fn submenu(entries: &[Entry], wanted: &str) -> Vec<Entry> {
        entries
            .iter()
            .find_map(|entry| match entry {
                Entry::Submenu { title, items, .. } if title == wanted => Some(items.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn rows(entries: &[Entry]) -> Vec<(String, TrayItem)> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    title,
                    item: Some(item),
                    ..
                } => Some((title.clone(), item.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_menu_is_the_same_in_both_modes_apart_from_the_tick() {
        let without_modes = |mode| {
            build_menu(mode, &[], "0.1.0")
                .into_iter()
                .filter(|entry| !matches!(entry, Entry::Submenu { title, .. } if title == "Select Mode"))
                .collect::<Vec<_>>()
        };
        assert_eq!(without_modes(Mode::Studio), without_modes(Mode::Instant));
    }

    #[test]
    fn screenshot_rows_sit_in_their_own_submenu() {
        let menu = build_menu(Mode::Studio, &[], "0.1.0");
        assert_eq!(
            rows(&menu)[1..4],
            [
                ("Record Display".to_string(), TrayItem::RecordDisplay),
                ("Record Window".to_string(), TrayItem::RecordWindow),
                ("Record Area".to_string(), TrayItem::RecordArea),
            ]
        );
        assert_eq!(
            rows(&submenu(&menu, "Screenshot")),
            vec![
                (
                    "Screenshot Display".to_string(),
                    TrayItem::ScreenshotDisplay
                ),
                ("Screenshot Window".to_string(), TrayItem::ScreenshotWindow),
                ("Screenshot Area".to_string(), TrayItem::ScreenshotArea),
            ]
        );
    }

    #[test]
    fn capture_rows_look_up_their_own_hotkey() {
        for (item, action) in [
            (
                TrayItem::RecordDisplay,
                HotkeyAction::OpenRecordingPickerDisplay,
            ),
            (
                TrayItem::RecordWindow,
                HotkeyAction::OpenRecordingPickerWindow,
            ),
            (TrayItem::RecordArea, HotkeyAction::OpenRecordingPickerArea),
            (TrayItem::ScreenshotDisplay, HotkeyAction::ScreenshotDisplay),
            (TrayItem::ScreenshotWindow, HotkeyAction::ScreenshotWindow),
            (TrayItem::ScreenshotArea, HotkeyAction::ScreenshotArea),
        ] {
            assert_eq!(hotkey_action(&item), Some(action), "{item:?}");
        }
        assert_eq!(hotkey_action(&TrayItem::OpenSettings), None);
        assert_eq!(hotkey_action(&TrayItem::Quit), None);
    }

    fn accelerators(entries: &[Entry]) -> Vec<(String, Accelerator)> {
        entries
            .iter()
            .flat_map(|entry| match entry {
                Entry::Item {
                    title,
                    accelerator: Some(accelerator),
                    ..
                } => vec![(title.clone(), *accelerator)],
                Entry::Submenu { items, .. } => accelerators(items),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn a_row_shows_its_shortcut_only_when_one_is_set() {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};

        let ctrl_shift = Modifiers::CONTROL | Modifiers::SHIFT;
        let area = Accelerator {
            modifiers: ctrl_shift,
            code: Code::Digit4,
        };
        let mut menu = build_menu(Mode::Studio, &[], "0.1.0");
        decorate_accelerators(&mut menu, &|action| {
            (action == HotkeyAction::OpenRecordingPickerArea)
                .then(|| HotKey::new(Some(ctrl_shift), Code::Digit4))
        });
        assert_eq!(accelerators(&menu), vec![("Record Area".to_string(), area)]);

        let screenshot = Accelerator {
            modifiers: ctrl_shift,
            code: Code::Digit2,
        };
        decorate_accelerators(&mut menu, &|action| {
            (action == HotkeyAction::ScreenshotDisplay)
                .then(|| HotKey::new(Some(ctrl_shift), Code::Digit2))
        });
        assert_eq!(
            accelerators(&menu),
            vec![("Screenshot Display".to_string(), screenshot)],
            "a changed shortcut replaces the old one and a removed one disappears"
        );

        decorate_accelerators(&mut menu, &|_| None);
        assert!(accelerators(&menu).is_empty());
    }

    fn row_icons(entries: &[Entry]) -> Vec<(String, Vec<u8>)> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    title,
                    icon: Some(icon),
                    ..
                }
                | Entry::Submenu {
                    title,
                    icon: Some(icon),
                    ..
                } => Some((title.clone(), icon.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn action_rows_carry_their_lucide_icons() {
        let studio = row_icons(&build_menu(Mode::Studio, &[], "0.1.0"));
        assert_eq!(
            studio
                .iter()
                .map(|(title, _)| title.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Record Display",
                "Record Window",
                "Record Area",
                "Screenshot",
                "Import Media...",
                "Previous",
                "Settings",
            ]
        );
        let screenshot = row_icons(&submenu(
            &build_menu(Mode::Studio, &[], "0.1.0"),
            "Screenshot",
        ));
        assert_eq!(
            screenshot
                .iter()
                .map(|(title, _)| title.as_str())
                .collect::<Vec<_>>(),
            vec!["Screenshot Display", "Screenshot Window", "Screenshot Area"]
        );
        assert_eq!(studio[0].1, screenshot[0].1);

        for (title, png) in &studio {
            let image = image::load_from_memory(png).unwrap().into_rgba8();
            assert_eq!(
                image.dimensions(),
                (ROW_ICON_SIZE, ROW_ICON_SIZE),
                "{title}"
            );
            let inked = image.pixels().filter(|pixel| pixel[3] > 128).count();
            assert!(
                inked > 20 && inked < (ROW_ICON_SIZE * ROW_ICON_SIZE / 2) as usize,
                "{title} should draw a stroked glyph, drew {inked} pixels"
            );
        }
        let distinct: std::collections::HashSet<_> = studio.iter().map(|(_, png)| png).collect();
        assert_eq!(distinct.len(), studio.len(), "every row has its own glyph");
    }

    #[test]
    fn the_current_mode_is_ticked() {
        for (mode, expected) in [
            (Mode::Studio, ["\u{2713} Studio", "   Instant"]),
            (Mode::Instant, ["   Studio", "\u{2713} Instant"]),
        ] {
            let Entry::Submenu { items, .. } = mode_submenu(mode) else {
                panic!("Select Mode is a submenu");
            };
            assert_eq!(titles(&items), expected.to_vec());
        }
    }

    #[test]
    fn previous_is_disabled_and_says_so_when_empty() {
        let Entry::Submenu {
            title,
            enabled,
            items,
            ..
        } = previous_submenu(&[])
        else {
            panic!("Previous is a submenu");
        };
        assert_eq!(title, "Previous");
        assert!(!enabled);
        assert_eq!(titles(&items), vec!["No recent items"]);
        assert!(matches!(items[0], Entry::Item { enabled: false, .. }));
    }

    #[test]
    fn previous_items_carry_their_type_prefix() {
        let items = [
            (
                MediaKind::Studio,
                "Screen Recording",
                "\u{1f3ac} Screen Recording",
            ),
            (MediaKind::Instant, "Quick Take", "\u{26a1} Quick Take"),
            (MediaKind::Screenshot, "Shot", "\u{1f4f7} Shot"),
        ]
        .map(|(kind, name, _)| PreviousItem {
            path: PathBuf::from(format!("/tmp/{name}.ever")),
            kind,
            pretty_name: name.to_string(),
            thumbnail: None,
        });
        let Entry::Submenu { items, enabled, .. } = previous_submenu(&items) else {
            panic!("Previous is a submenu");
        };
        assert!(enabled);
        assert_eq!(
            titles(&items),
            vec![
                "\u{1f3ac} Screen Recording",
                "\u{26a1} Quick Take",
                "\u{1f4f7} Shot",
            ]
        );
    }

    /// Only the rows with a real handler are enabled; the deviations are
    /// present and greyed, in place, so the menu keeps its shape.
    #[test]
    fn unimplemented_rows_are_present_but_disabled() {
        let menu = build_menu(Mode::Instant, &[], "0.1.0");
        let disabled: Vec<_> = menu
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    title,
                    enabled: false,
                    ..
                } => Some(title.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(disabled, vec!["FrameEver v0.1.0"]);
    }
}

#[cfg(target_os = "windows")]
pub fn build_surface_menu(mode: Mode, previous: &[PreviousItem]) -> Vec<Entry> {
    let mut entries = vec![
        Entry::item(t!("Open FrameEver"), TrayItem::OpenCap),
        Entry::item(t!("Open library"), TrayItem::OpenLibrary),
        Entry::Separator,
        mode_submenu(mode),
    ];
    entries.extend([
        Entry::icon_item(t!("Record display"), TrayItem::RecordDisplay, DISPLAY_ICON),
        Entry::icon_item(t!("Record window"), TrayItem::RecordWindow, WINDOW_ICON),
        Entry::icon_item(t!("Record area"), TrayItem::RecordArea, AREA_ICON),
        Entry::Separator,
        screenshot_submenu(vec![
            Entry::item(t!("Screenshot display"), TrayItem::ScreenshotDisplay),
            Entry::item(t!("Screenshot window"), TrayItem::ScreenshotWindow),
            Entry::item(t!("Screenshot area"), TrayItem::ScreenshotArea),
        ]),
        Entry::Separator,
    ]);
    if !previous.is_empty() {
        let mut recent = previous_submenu(previous);
        if let Entry::Submenu { title, items, .. } = &mut recent {
            *title = t!("Recent").into();
            items.truncate(MAX_PREVIOUS_ITEMS);
            for (entry, previous) in items.iter_mut().zip(previous) {
                if let Entry::Item { title, .. } = entry {
                    *title = truncate_title(&previous.pretty_name);
                }
            }
            items.push(Entry::Separator);
            items.push(Entry::item(t!("All in library"), TrayItem::OpenLibrary));
        }
        entries.push(recent);
    }
    entries.push(Entry::icon_item(
        t!("Import media…"),
        TrayItem::ImportMedia,
        IMPORT_ICON,
    ));
    entries.push(Entry::icon_item(
        t!("Settings"),
        TrayItem::OpenSettings,
        SETTINGS_ICON,
    ));
    entries.push(Entry::Separator);
    entries.push(Entry::item(t!("Quit FrameEver"), TrayItem::Quit));
    entries
}

#[cfg(all(test, target_os = "windows"))]
mod surface_tests {
    use super::*;

    #[test]
    fn tray_surface_omits_empty_recents_and_places_library_after_open() {
        let menu = build_surface_menu(Mode::Studio, &[]);
        assert!(matches!(
            &menu[1],
            Entry::Item {
                item: Some(TrayItem::OpenLibrary),
                ..
            }
        ));
        assert!(
            !menu
                .iter()
                .any(|entry| matches!(entry, Entry::Submenu { enabled: false, .. }))
        );
    }
}
#[cfg(target_os = "windows")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SurfaceState {
    Idle,
    Starting(u32),
    Recording {
        paused: bool,
        elapsed: u64,
        controls_hidden: bool,
    },
    Exporting {
        title: String,
        percent: u8,
    },
    Compressing {
        position: usize,
        total: usize,
        percent: u8,
    },
    Setup,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LastArea {
    pub record: bool,
    pub screenshot: bool,
}

#[cfg(target_os = "windows")]
fn is_screenshots(entry: &Entry) -> bool {
    matches!(entry, Entry::Submenu { items, .. } if items.iter().any(|item| {
        matches!(
            item,
            Entry::Item {
                item: Some(TrayItem::ScreenshotArea),
                ..
            }
        )
    }))
}

#[cfg(target_os = "windows")]
pub fn build_state_menu(
    mode: Mode,
    previous: &[PreviousItem],
    state: &SurfaceState,
    last_area: LastArea,
) -> Vec<Entry> {
    match state {
        SurfaceState::Setup => vec![
            Entry::item(t!("Continue setup"), TrayItem::RequestPermissions),
            Entry::Separator,
            Entry::item(t!("Quit FrameEver"), TrayItem::Quit),
        ],
        SurfaceState::Starting(seconds) => vec![
            Entry::disabled(t!("Starting in {seconds}", seconds = seconds)),
            Entry::Separator,
            Entry::item(t!("Cancel"), TrayItem::CancelCountdown),
        ],
        SurfaceState::Recording {
            paused,
            elapsed,
            controls_hidden,
        } => {
            let timer = format!("{}:{:02}", elapsed / 60, elapsed % 60);
            let mut entries = vec![
                Entry::disabled(if *paused {
                    t!("Paused · {time}", time = timer)
                } else {
                    t!("Recording · {time}", time = timer)
                }),
                Entry::Separator,
            ];
            if *paused {
                entries.push(Entry::item(t!("Resume"), TrayItem::ResumeRecording));
            }
            entries.push(Entry::item(t!("Stop recording"), TrayItem::StopRecording));
            if !paused {
                entries.push(Entry::item(t!("Pause"), TrayItem::PauseRecording));
            }
            entries.push(Entry::item(t!("Restart…"), TrayItem::RestartRecording));
            entries.push(Entry::Separator);
            entries.push(Entry::item(
                if *controls_hidden {
                    t!("Show controls")
                } else {
                    t!("Hide controls")
                },
                TrayItem::ToggleControls,
            ));
            entries
        }
        SurfaceState::Idle | SurfaceState::Exporting { .. } | SurfaceState::Compressing { .. } => {
            let mut entries = build_surface_menu(mode, previous);
            if last_area.screenshot
                && let Some(Entry::Submenu { items, .. }) =
                    entries.iter_mut().find(|entry| is_screenshots(entry))
            {
                items.push(Entry::item(
                    t!("Screenshot last area"),
                    TrayItem::ScreenshotLastArea,
                ));
            }
            if last_area.record
                && let Some(index) = entries.iter().position(|entry| {
                    matches!(
                        entry,
                        Entry::Item {
                            item: Some(TrayItem::RecordArea),
                            ..
                        }
                    )
                })
            {
                entries.insert(
                    index + 1,
                    Entry::item(t!("Record last area"), TrayItem::RecordLastArea),
                );
            }
            if let SurfaceState::Compressing {
                position,
                total,
                percent,
            } = state
            {
                entries.insert(0, Entry::Separator);
                entries.insert(
                    0,
                    Entry::item(
                        if *total > 1 {
                            t!(
                                "Compressing {position} of {total} · {percent}%",
                                position = position,
                                total = total,
                                percent = percent
                            )
                        } else {
                            t!("Compressing {percent}%", percent = percent)
                        },
                        TrayItem::ShowCompressions,
                    ),
                );
            }
            if let SurfaceState::Exporting { title, percent } = state {
                entries.insert(0, Entry::Separator);
                entries.insert(
                    0,
                    Entry::item(
                        t!(
                            "Exporting {title} · {percent}%",
                            title = title,
                            percent = percent
                        ),
                        TrayItem::ShowExport,
                    ),
                );
            }
            entries
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod surface_state_tests {
    use super::*;

    #[test]
    fn the_update_row_opens_the_panel_restarts_when_ready_and_only_reports_an_install() {
        use crate::updates::Indicator;
        let version = semver::Version::new(1, 2, 0);
        let action = |indicator: Indicator| match update_entry(&indicator) {
            Entry::Item { item, .. } => item,
            _ => None,
        };
        assert_eq!(
            action(Indicator::Available(version.clone())),
            Some(TrayItem::OpenUpdate)
        );
        assert_eq!(
            action(Indicator::Downloading {
                version: version.clone(),
                percent: Some(42)
            }),
            Some(TrayItem::OpenUpdate)
        );
        assert_eq!(
            action(Indicator::Ready(version.clone())),
            Some(TrayItem::RestartToUpdate)
        );
        assert_eq!(action(Indicator::Failed), Some(TrayItem::OpenUpdate));
        assert_eq!(action(Indicator::Installing(version)), None);
    }

    #[test]
    fn tray_recording_menu_exposes_only_live_recording_controls() {
        let entries = build_state_menu(
            Mode::Studio,
            &[],
            &SurfaceState::Recording {
                paused: false,
                elapsed: 83,
                controls_hidden: false,
            },
            LastArea::default(),
        );
        let actions: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    item: Some(item), ..
                } => Some(item.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                TrayItem::StopRecording,
                TrayItem::PauseRecording,
                TrayItem::RestartRecording,
                TrayItem::ToggleControls
            ]
        );
    }
}
#[cfg(target_os = "windows")]
mod native;
#[cfg(target_os = "windows")]
mod popup;

#[cfg(all(test, target_os = "windows"))]
mod redesigned_surface_regressions {
    use super::*;

    fn actions(entries: &[Entry]) -> Vec<TrayItem> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    item: Some(item), ..
                } => Some(item.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tray_paused_menu_offers_resume_first_and_preserves_the_timer() {
        let menu = build_state_menu(
            Mode::Studio,
            &[],
            &SurfaceState::Recording {
                paused: true,
                elapsed: 83,
                controls_hidden: true,
            },
            LastArea::default(),
        );
        assert_eq!(
            actions(&menu),
            vec![
                TrayItem::ResumeRecording,
                TrayItem::StopRecording,
                TrayItem::RestartRecording,
                TrayItem::ToggleControls
            ]
        );
        assert!(
            matches!(&menu[0], Entry::Item { title, item: None, .. } if title == "Paused · 1:23")
        );
        assert!(matches!(menu.last(), Some(Entry::Item { title, .. }) if title == "Show controls"));
    }

    #[test]
    fn tray_countdown_and_first_run_have_only_their_applicable_actions() {
        assert_eq!(
            actions(&build_state_menu(
                Mode::Studio,
                &[],
                &SurfaceState::Starting(3),
                LastArea::default()
            )),
            vec![TrayItem::CancelCountdown]
        );
        assert_eq!(
            actions(&build_state_menu(
                Mode::Studio,
                &[],
                &SurfaceState::Setup,
                LastArea::default()
            )),
            vec![TrayItem::RequestPermissions, TrayItem::Quit]
        );
    }

    fn screenshot_actions(entries: &[Entry]) -> Vec<TrayItem> {
        entries
            .iter()
            .find(|entry| is_screenshots(entry))
            .map(|entry| match entry {
                Entry::Submenu { items, .. } => actions(items),
                _ => Vec::new(),
            })
            .unwrap_or_default()
    }

    #[test]
    fn tray_idle_menu_matches_the_design_in_both_modes() {
        for mode in [Mode::Studio, Mode::Instant] {
            let menu = build_state_menu(
                mode,
                &[],
                &SurfaceState::Idle,
                LastArea {
                    record: true,
                    screenshot: true,
                },
            );
            let titles: Vec<_> = menu
                .iter()
                .map(|entry| match entry {
                    Entry::Separator => "-".to_string(),
                    Entry::Item { title, .. } => title.clone(),
                    Entry::Submenu { title, .. } => title.clone(),
                })
                .collect();
            assert_eq!(
                titles,
                vec![
                    "Open FrameEver",
                    "Open library",
                    "-",
                    "Select Mode",
                    "Record display",
                    "Record window",
                    "Record area",
                    "Record last area",
                    "-",
                    "Screenshot",
                    "-",
                    "Import media…",
                    "Settings",
                    "-",
                    "Quit FrameEver",
                ]
            );
            assert_eq!(
                screenshot_actions(&menu),
                vec![
                    TrayItem::ScreenshotDisplay,
                    TrayItem::ScreenshotWindow,
                    TrayItem::ScreenshotArea,
                    TrayItem::ScreenshotLastArea,
                ]
            );
        }
    }

    #[test]
    fn tray_last_area_rows_are_absent_until_an_area_is_saved() {
        let without = build_state_menu(Mode::Studio, &[], &SurfaceState::Idle, LastArea::default());
        assert!(!actions(&without).contains(&TrayItem::RecordLastArea));
        assert_eq!(
            screenshot_actions(&without),
            vec![
                TrayItem::ScreenshotDisplay,
                TrayItem::ScreenshotWindow,
                TrayItem::ScreenshotArea,
            ]
        );
        let screenshot_only = build_state_menu(
            Mode::Studio,
            &[],
            &SurfaceState::Idle,
            LastArea {
                record: false,
                screenshot: true,
            },
        );
        assert!(!actions(&screenshot_only).contains(&TrayItem::RecordLastArea));
        assert!(screenshot_actions(&screenshot_only).contains(&TrayItem::ScreenshotLastArea));
    }

    #[test]
    fn tray_recent_shows_six_plain_names_and_opens_library_items() {
        let previous: Vec<_> = (0..8)
            .map(|index| PreviousItem {
                path: PathBuf::from(format!("{index}.ever")),
                kind: MediaKind::Screenshot,
                pretty_name: format!("Project {index}"),
                thumbnail: None,
            })
            .collect();
        let menu = build_surface_menu(Mode::Studio, &previous);
        let recent = menu
            .iter()
            .find_map(|entry| match entry {
                Entry::Submenu { title, items, .. } if title == "Recent" => Some(items),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            actions(recent),
            vec![
                TrayItem::PreviousItem(PathBuf::from("0.ever")),
                TrayItem::PreviousItem(PathBuf::from("1.ever")),
                TrayItem::PreviousItem(PathBuf::from("2.ever")),
                TrayItem::PreviousItem(PathBuf::from("3.ever")),
                TrayItem::PreviousItem(PathBuf::from("4.ever")),
                TrayItem::PreviousItem(PathBuf::from("5.ever")),
                TrayItem::OpenLibrary
            ]
        );
        assert!(matches!(&recent[0], Entry::Item { title, .. } if title == "Project 0"));
    }

    #[test]
    fn tray_export_menu_exposes_progress_and_keeps_idle_actions() {
        let menu = build_state_menu(
            Mode::Studio,
            &[],
            &SurfaceState::Exporting {
                title: "Demo".into(),
                percent: 42,
            },
            LastArea::default(),
        );
        assert!(
            matches!(&menu[0], Entry::Item { title, item: Some(TrayItem::ShowExport), .. } if title == "Exporting Demo · 42%")
        );
        let menu = build_state_menu(
            Mode::Studio,
            &[],
            &SurfaceState::Compressing {
                position: 1,
                total: 2,
                percent: 42,
            },
            LastArea::default(),
        );
        assert!(
            matches!(&menu[0], Entry::Item { title, item: Some(TrayItem::ShowCompressions), .. } if title == "Compressing 1 of 2 · 42%")
        );
        let actions = actions(&menu);
        assert!(actions.contains(&TrayItem::OpenLibrary));
        assert!(actions.contains(&TrayItem::Quit));
    }
}
