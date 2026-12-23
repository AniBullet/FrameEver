//! The recordings library -- the filesystem scan behind Recents.
//!
//! The Tauri main window's Recents is not backed by an index or a database. It
//! is two `std::fs::read_dir` walks (`list_recordings` and `list_screenshots`,
//! Tauri `src-tauri/src/lib.rs:3974-4092`), each bundle's
//! `recording-meta.json` parsed through `RecordingMeta::load_for_project`,
//! sorted descending by `sort_time_millis` -- which is not stored data either
//! but the bundle directory's own `created()` (falling back to `modified()`),
//! recomputed on every call (`media_sort_time_millis`, `lib.rs:3955-3972`).
//! The `recentMedia` query (`new-main/index.tsx:2217-2263`) then takes the
//! first `RECENT_MEDIA_LIMIT` of each list, merges them, re-sorts by the same
//! key and re-slices.
//!
//! Everything in this module runs on the background executor --
//! [`spawn_decode_pool`] is the one function called from the foreground, and
//! all it does is fan jobs out to that executor. Nothing here touches gpui
//! state.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::UNIX_EPOCH,
};

use frameever_project::{
    InstantRecordingMeta, RecordingMeta, RecordingMetaInner, StudioRecordingMeta,
    StudioRecordingStatus,
};
use frameever_recording::{project_lock::ProjectLock, recovery::RecoveryManager};
use frameever_utils::storage::{
    self, ExportRecord, ProjectKind, Storage, StorageSettings, is_project, last_export_folder,
    last_export_folder_entry,
};
use gpui::{App, ElementId, RenderImage};

use crate::i18n::t;

pub mod compress_queue;
pub mod exports;
pub mod folders;
pub mod gif;
pub mod instant_file;
pub mod places;
pub mod player;
pub mod recycle;
pub mod rules;
pub(crate) mod saving;
mod versions;
pub mod view;
pub mod visuals;
pub mod watch;
pub use frameever_utils::storage::remove_export;
pub use recycle::Deleted;
pub use versions::{
    Version, VideoVersions, delete_original, restore_original, use_compressed, video_versions,
};

/// `RECENT_MEDIA_LIMIT` in `new-main/index.tsx:129`.
pub const RECENT_MEDIA_LIMIT: usize = 9;

/// Which of the three card shapes `RecentCard` draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Studio,
    Instant,
    Screenshot,
    Export,
}

/// One `RecentMediaItem`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentItem {
    pub kind: MediaKind,
    /// The `.ever` bundle. `openRecentMedia` routes on this; here it is what
    /// the card reveals in Finder (see the README's deviation).
    pub bundle: PathBuf,
    /// `target.pretty_name` -- the card's title.
    pub pretty_name: String,
    /// `clip_count`, which drives the `"N clips"` sub-line for multi-segment
    /// studio recordings.
    pub clip_count: u32,
    /// `sort_time_millis`, and therefore `createdAt`.
    pub sort_time_millis: f64,
    /// The pre-baked thumbnail file, when the bundle actually has one. The
    /// TSX always builds the path and lets `<img onError>` fall back; the
    /// existence check happens here instead, on the same background pass that
    /// already stat'd the directory.
    pub thumbnail: Option<PathBuf>,
    pub thumbnail_version: Option<u128>,
}

/// `media_sort_time_millis` (`lib.rs:3966-3972`): the filesystem `created()`
/// time of the path, falling back to `modified()`, then to the epoch.
pub(crate) fn media_sort_time_millis(path: &Path) -> f64 {
    let Ok(metadata) = path.metadata() else {
        return 0.0;
    };
    metadata
        .created()
        .or_else(|_| metadata.modified())
        .unwrap_or(UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}

pub fn storage() -> Storage {
    storage_from(&crate::store::store_section(crate::store::GENERAL_SETTINGS))
}

fn storage_from(general: &serde_json::Map<String, serde_json::Value>) -> Storage {
    Storage::new(
        frameever_utils::storage::default_storage_dir(),
        StorageSettings::from_general_settings(general),
    )
    .with_storage_override(frameever_utils::storage::storage_override())
}

pub fn export_dialog_folder() -> PathBuf {
    let general = crate::store::store_section(crate::store::GENERAL_SETTINGS);
    storage_from(&general).export_dialog_folder(last_export_folder(&general).as_deref())
}

pub fn export_record(path: PathBuf, format: &str, codec: Option<String>) -> ExportRecord {
    ExportRecord {
        path,
        format: format.to_string(),
        codec,
        exported_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    }
}

pub fn new_export_file(name: &str, extension: &str) -> Result<PathBuf, String> {
    let exports = storage().exports_dir();
    std::fs::create_dir_all(&exports).map_err(|error| error.to_string())?;
    unique_export_path(&exports, name, extension)
}

pub fn unique_export_path(exports: &Path, name: &str, extension: &str) -> Result<PathBuf, String> {
    let name = sanitize_filename::sanitize(name);
    let name = name.trim();
    let name = if name.is_empty() { "Recording" } else { name };
    frameever_utils::ensure_unique_filename(&format!("{name}.{extension}"), exports)
        .map(|file| exports.join(file))
}

pub fn record_export(project: &Path, record: &ExportRecord, remember_folder: bool) {
    if let Err(error) = frameever_utils::storage::record_export(project, record) {
        tracing::warn!(%error, project = %project.display(), "Could not record the export");
    }
    if remember_folder
        && let Some((key, value)) = last_export_folder_entry(&record.path)
        && !crate::store::set_store_setting(crate::store::GENERAL_SETTINGS, key, value)
    {
        tracing::warn!("Could not remember the export folder");
    }
}

pub fn known_recordings_dirs() -> Vec<PathBuf> {
    storage().known_dirs(ProjectKind::Recording)
}

pub fn known_project_dirs() -> Vec<PathBuf> {
    let mut dirs = known_recordings_dirs();
    dirs.extend(storage().known_dirs(ProjectKind::Screenshot));
    dirs
}

pub fn screenshots_dir() -> PathBuf {
    storage().screenshots_dir()
}

/// `list_recordings`, narrowed to what a Recents card draws.
///
/// The scan itself is [`recording_items_in`] -- one implementation, so the
/// carousel and the settings page can never disagree about what is in the
/// library.
fn scan_recordings(dirs: &[PathBuf], out: &mut Vec<RecentItem>) {
    out.extend(
        recording_items_in(dirs)
            .take(RECENT_MEDIA_LIMIT)
            .map(|item| RecentItem {
                kind: match item.mode {
                    RecordingMode::Studio => MediaKind::Studio,
                    RecordingMode::Instant => MediaKind::Instant,
                },
                pretty_name: item.pretty_name,
                clip_count: item.clip_count,
                sort_time_millis: item.sort_time_millis,
                thumbnail: item.thumbnail,
                thumbnail_version: item.thumbnail_version,
                bundle: item.path,
            }),
    );
}

// ---------------------------------------------------------------------------
// The whole library -- what the settings Recordings page lists
// ---------------------------------------------------------------------------

/// `RecordingMode`, i.e. `RecordingMetaWithMetadata::mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingMode {
    Studio,
    Instant,
}

/// `StudioRecordingStatus` as the page reads it -- the enum is shared by both
/// modes in `RecordingMetaWithMetadata` (an instant recording's own
/// `InProgress` / `Failed` / `Complete` is mapped onto it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingStatus {
    InProgress,
    NeedsRemux,
    Failed { error: String },
    Complete,
}

impl RecordingStatus {
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete)
    }

    /// The tooltip text on the "Recording failed" badge.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Failed { error } => Some(error.as_str()),
            _ => None,
        }
    }
}

/// One `(path, RecordingMetaWithMetadata)` pair out of `list_recordings`,
/// carrying only the fields `recordings.tsx` reads.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingItem {
    /// The `.ever` bundle -- the `path` half of the tuple, and what every row
    /// action takes.
    pub path: PathBuf,
    pub mode: RecordingMode,
    pub status: RecordingStatus,
    /// `clip_count`, which drives the `"N clips"` badge.
    pub clip_count: u32,
    pub pretty_name: String,
    pub sort_time_millis: f64,
    /// `${path}/screenshots/display.jpg`, existence-checked here rather than
    /// left to an `<img onError>`.
    pub thumbnail: Option<PathBuf>,
    pub thumbnail_version: Option<u128>,
    pub versions: Option<VideoVersions>,
    pub media: Vec<PathBuf>,
    pub audio_only: bool,
    pub blank: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncompleteRecordingItem {
    pub project_path: PathBuf,
    pub pretty_name: String,
    pub segment_count: usize,
    pub estimated_duration_secs: f64,
}

impl RecordingItem {
    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.status == RecordingStatus::InProgress
    }

    pub fn opens_editor(&self, active_recording: Option<&Path>) -> bool {
        self.mode == RecordingMode::Studio
            && !(self.status == RecordingStatus::InProgress
                && active_recording == Some(self.path.as_path()))
    }
}

fn recording_mode(meta: &RecordingMeta) -> RecordingMode {
    match &meta.inner {
        RecordingMetaInner::Studio(_) => RecordingMode::Studio,
        RecordingMetaInner::Instant(_) => RecordingMode::Instant,
    }
}

fn recording_status(meta: &RecordingMeta) -> RecordingStatus {
    match &meta.inner {
        RecordingMetaInner::Studio(studio) => match &**studio {
            // A `MultipleSegments` meta with no `status` key at all is
            // Complete -- `.unwrap_or(StudioRecordingStatus::Complete)`.
            StudioRecordingMeta::MultipleSegments { inner } => match &inner.status {
                Some(StudioRecordingStatus::InProgress) => RecordingStatus::InProgress,
                Some(StudioRecordingStatus::NeedsRemux) => RecordingStatus::NeedsRemux,
                Some(StudioRecordingStatus::Failed { error }) => RecordingStatus::Failed {
                    error: error.clone(),
                },
                Some(StudioRecordingStatus::Complete) | None => RecordingStatus::Complete,
            },
            StudioRecordingMeta::SingleSegment { .. } => RecordingStatus::Complete,
        },
        RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: false }) => {
            RecordingStatus::NeedsRemux
        }
        RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true }) => {
            RecordingStatus::InProgress
        }
        RecordingMetaInner::Instant(InstantRecordingMeta::Failed { error }) => {
            RecordingStatus::Failed {
                error: error.clone(),
            }
        }
        RecordingMetaInner::Instant(InstantRecordingMeta::Complete { .. }) => {
            RecordingStatus::Complete
        }
    }
}

/// `RecordingMetaWithMetadata::new` (`lib.rs:3888-3925`).
fn recording_item(path: PathBuf, meta: RecordingMeta, sort_time_millis: f64) -> RecordingItem {
    let mode = recording_mode(&meta);
    let clip_count = match &meta.inner {
        RecordingMetaInner::Studio(studio) => match &**studio {
            StudioRecordingMeta::MultipleSegments { inner } => inner.segments.len() as u32,
            StudioRecordingMeta::SingleSegment { .. } => 1,
        },
        RecordingMetaInner::Instant(_) => 1,
    };
    let status = recording_status(&meta);
    let audio_only = meta
        .studio_meta()
        .is_some_and(StudioRecordingMeta::is_audio_only);
    let blank = meta
        .studio_meta()
        .is_some_and(StudioRecordingMeta::is_blank);

    let media = project_media(&path, &meta);
    let preview = path.join("screenshots/preview.jpg");
    let thumbnail = if preview.is_file() {
        preview
    } else {
        bundle_thumbnail_path(&path)
    };
    let versions = (mode == RecordingMode::Instant && status.is_complete())
        .then(|| video_versions(&path))
        .flatten();
    RecordingItem {
        media,
        versions,
        mode,
        status,
        clip_count,
        pretty_name: meta.pretty_name,
        sort_time_millis,
        thumbnail_version: source_version(&thumbnail),
        thumbnail: thumbnail.is_file().then_some(thumbnail),
        audio_only,
        blank,
        path,
    }
}

/// `list_recordings` (`lib.rs:3971-3999`), against explicit directories.
///
/// Every project (`frameever_utils::storage::is_project`) in every known
/// recordings folder whose `recording-meta.json` parses; a project whose meta
/// is missing or corrupt is skipped without a word, so the CLI's
/// `recordings list` and this scan agree. Sorted newest first by
/// `sort_time_millis`, which is the directory's own creation time recomputed on
/// every call.
///
/// Recordings only: `list_screenshots` is a separate command behind a separate
/// settings page.
pub fn list_recordings_in(dirs: &[PathBuf]) -> Vec<RecordingItem> {
    recording_items_in(dirs).collect()
}

fn project_paths_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    dirs.iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter(|path| is_project(path))
        .collect()
}

fn recording_items_in(dirs: &[PathBuf]) -> impl Iterator<Item = RecordingItem> {
    let mut paths: Vec<_> = project_paths_in(dirs)
        .into_iter()
        .map(|path| {
            let sort_time_millis = media_sort_time_millis(&path);
            (path, sort_time_millis)
        })
        .collect();
    paths.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    paths.into_iter().filter_map(|(path, sort_time_millis)| {
        let meta = RecordingMeta::load_for_project(&path).ok()?;
        Some(recording_item(path, meta, sort_time_millis))
    })
}

fn project_media(path: &Path, meta: &RecordingMeta) -> Vec<PathBuf> {
    match &meta.inner {
        RecordingMetaInner::Studio(studio) => match &**studio {
            StudioRecordingMeta::SingleSegment { segment } => {
                vec![segment.display.path.to_path(path)]
            }
            StudioRecordingMeta::MultipleSegments { inner } => inner
                .segments
                .iter()
                .map(|segment| segment.display.path.to_path(path))
                .collect(),
        },
        RecordingMetaInner::Instant(_) => vec![instant_output_path(path)],
    }
}

fn folder_size(path: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![path.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                total += metadata.len();
            }
        }
    }
    total
}

const MICROSECONDS_PER_SECOND: f64 = 1_000_000.;

static MEDIA_DURATIONS: LazyLock<Mutex<HashMap<PathBuf, (u128, f64)>>> =
    LazyLock::new(Default::default);

pub(crate) fn media_duration(path: &Path) -> Option<f64> {
    let version = source_mtime_nanos(path)?;
    if let Ok(cache) = MEDIA_DURATIONS.lock()
        && let Some((held, seconds)) = cache.get(path)
        && *held == version
    {
        return Some(*seconds);
    }
    let input = ffmpeg::format::input(path).ok()?;
    let seconds = input.duration() as f64 / MICROSECONDS_PER_SECOND;
    if let Ok(mut cache) = MEDIA_DURATIONS.lock() {
        cache.insert(path.to_path_buf(), (version, seconds));
    }
    Some(seconds)
}

fn recording_duration(item: &RecordingItem) -> Option<f64> {
    if !item.status.is_complete() {
        return None;
    }
    if item.blank {
        return blank_project_duration(&item.path);
    }
    let total: f64 = item
        .media
        .iter()
        .filter_map(|path| media_duration(path))
        .sum();
    (total > 0.).then_some(total)
}

fn blank_project_duration(project: &Path) -> Option<f64> {
    let seconds = frameever_project::ProjectConfiguration::load(project)
        .ok()?
        .timeline?
        .duration();
    (seconds > 0.).then_some(seconds)
}

fn export_files(project: &Path) -> Vec<view::ExportFile> {
    frameever_utils::storage::export_records(project)
        .into_iter()
        .filter_map(|record| {
            let name = record.path.file_name()?.to_string_lossy().into_owned();
            let size = size_of_export(&record.path);
            Some(view::ExportFile {
                name,
                size,
                video: is_video_export(&record.format),
                exported_millis: record.exported_at as f64 * 1000.,
                path: record.path,
            })
        })
        .collect()
}

pub const TRACKS_EXPORT_FORMAT: &str = "tracks";

fn is_video_export(format: &str) -> bool {
    format != TRACKS_EXPORT_FORMAT
        && frameever_export::audio::AudioExportFormat::from_extension(format).is_none()
}

fn size_of_export(path: &Path) -> Option<u64> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.is_file() {
        return Some(metadata.len());
    }
    let files = std::fs::read_dir(path).ok()?;
    Some(
        files
            .filter_map(|entry| entry.ok()?.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|metadata| metadata.len())
            .sum(),
    )
}

pub fn rename_project(project: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a project needs a name".to_string());
    }
    if saving::is_saving(project) {
        return Err("the recording is still saving".to_string());
    }
    if frameever_recording::recovery::is_recording_elsewhere(project) {
        return Err("another process is still recording it".to_string());
    }
    let mut meta = RecordingMeta::load_for_project(project).map_err(|error| error.to_string())?;
    meta.pretty_name = name.to_string();
    meta.save_for_project()
        .map_err(|error| format!("{error:?}"))?;
    Ok(meta.pretty_name)
}

pub fn file_to_share(entry: &view::Entry) -> Option<PathBuf> {
    match entry.kind {
        MediaKind::Screenshot => entry.screenshot.clone(),
        MediaKind::Instant => Some(instant_output_path(&entry.path)).filter(|path| path.is_file()),
        MediaKind::Studio => entry.latest_export().map(|export| export.path.clone()),
        MediaKind::Export => Some(entry.path.clone()).filter(|path| path.is_file()),
    }
}

pub fn files_to_share<'a>(entries: impl IntoIterator<Item = &'a view::Entry>) -> Vec<PathBuf> {
    entries.into_iter().filter_map(file_to_share).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareGap {
    Unexported,
    MissingFile,
    LeftOut(usize),
}

pub fn share_gap<'a>(entries: impl IntoIterator<Item = &'a view::Entry>) -> Option<ShareGap> {
    let entries: Vec<&view::Entry> = entries.into_iter().collect();
    let left_out: Vec<&view::Entry> = entries
        .iter()
        .copied()
        .filter(|entry| file_to_share(entry).is_none())
        .collect();
    match (entries.len(), left_out.as_slice()) {
        (_, []) => None,
        (1, [entry]) if entry.kind == MediaKind::Studio => Some(ShareGap::Unexported),
        (1, [_]) => Some(ShareGap::MissingFile),
        (_, left_out) => Some(ShareGap::LeftOut(left_out.len())),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectTracks {
    pub camera: bool,
    pub microphone: bool,
    pub system_audio: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectDetails {
    pub resolution: Option<(u32, u32)>,
    pub fps: Option<u32>,
    pub tracks: Option<ProjectTracks>,
    pub versions: Option<VideoVersions>,
}

fn studio_tracks(studio: &StudioRecordingMeta) -> ProjectTracks {
    match studio {
        StudioRecordingMeta::SingleSegment { segment } => ProjectTracks {
            camera: segment.camera.is_some(),
            microphone: segment.audio.is_some(),
            system_audio: false,
        },
        StudioRecordingMeta::MultipleSegments { inner } => ProjectTracks {
            camera: inner
                .segments
                .iter()
                .any(|segment| segment.camera.is_some()),
            microphone: inner.segments.iter().any(|segment| segment.mic.is_some()),
            system_audio: inner
                .segments
                .iter()
                .any(|segment| segment.system_audio.is_some()),
        },
    }
}

fn video_shape(path: &Path) -> Option<((u32, u32), Option<u32>)> {
    let input = ffmpeg::format::input(path).ok()?;
    let stream = input.streams().best(ffmpeg::media::Type::Video)?;
    let rate = stream.avg_frame_rate();
    let fps =
        (rate.denominator() != 0 && rate.numerator() > 0).then(|| (f64::from(rate).round()) as u32);
    let video = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
        .ok()?
        .decoder()
        .video()
        .ok()?;
    Some(((video.width(), video.height()), fps))
}

pub fn project_details(entry: &view::Entry) -> ProjectDetails {
    if entry.kind == MediaKind::Export
        || (entry.kind == MediaKind::Instant && instant_file::is_loose(&entry.path))
    {
        let shape = (!entry.audio_only)
            .then(|| video_shape(&entry.path))
            .flatten();
        return ProjectDetails {
            resolution: shape.map(|(resolution, _)| resolution),
            fps: shape.and_then(|(_, fps)| fps),
            versions: (entry.kind == MediaKind::Instant)
                .then(|| instant_file::versions(&entry.path))
                .flatten(),
            ..ProjectDetails::default()
        };
    }
    if let Some(png) = &entry.screenshot {
        return ProjectDetails {
            resolution: image::image_dimensions(png).ok(),
            ..ProjectDetails::default()
        };
    }
    let Ok(meta) = RecordingMeta::load_for_project(&entry.path) else {
        return ProjectDetails::default();
    };
    let shape = project_media(&entry.path, &meta)
        .first()
        .and_then(|path| video_shape(path));
    let (tracks, versions) = match &meta.inner {
        RecordingMetaInner::Studio(studio) => (Some(studio_tracks(studio)), None),
        RecordingMetaInner::Instant(_) => (None, video_versions(&entry.path)),
    };
    ProjectDetails {
        resolution: shape.map(|(resolution, _)| resolution),
        fps: shape.and_then(|(_, fps)| fps),
        tracks,
        versions,
    }
}

fn compression_of(versions: Option<VideoVersions>) -> view::Compression {
    let saving_percent = versions.and_then(VideoVersions::saving_percent);
    match versions {
        Some(VideoVersions::CompressedCopy { .. }) => view::Compression::CompressedCopy {
            playing: false,
            saving_percent,
        },
        Some(VideoVersions::UsingCompressed { .. }) => view::Compression::CompressedCopy {
            playing: true,
            saving_percent,
        },
        Some(VideoVersions::CompressedOnly { .. }) => {
            view::Compression::CompressedOnly { saving_percent }
        }
        Some(VideoVersions::Single { .. }) | None => view::Compression::None,
    }
}

fn recording_entry(item: RecordingItem, active_recording: Option<&Path>) -> view::Entry {
    let compression = compression_of(item.versions);
    let compressible = matches!(item.versions, Some(VideoVersions::Single { .. }));
    view::Entry {
        compressible,
        kind: match item.mode {
            RecordingMode::Studio => MediaKind::Studio,
            RecordingMode::Instant => MediaKind::Instant,
        },
        size: folder_size(&item.path),
        duration: recording_duration(&item),
        created_millis: item.sort_time_millis,
        exports: export_files(&item.path),
        compression,
        clip_count: item.clip_count,
        opens_editor: item.opens_editor(active_recording),
        audio_only: item.audio_only,
        screenshot: None,
        id: storage::project_id(&item.path),
        rebuilt: storage::kept_copy(&item.path),
        name: item.pretty_name,
        thumbnail: item.thumbnail,
        thumbnail_version: item.thumbnail_version,
        path: item.path,
    }
}

fn screenshot_entry(item: ScreenshotItem) -> view::Entry {
    view::Entry {
        kind: MediaKind::Screenshot,
        size: folder_size(&item.bundle),
        duration: None,
        created_millis: item.sort_time_millis,
        exports: export_files(&item.bundle),
        compression: view::Compression::None,
        compressible: false,
        clip_count: 1,
        opens_editor: true,
        audio_only: false,
        id: storage::project_id(&item.bundle),
        rebuilt: storage::kept_copy(&item.bundle),
        thumbnail_version: item.thumbnail.as_deref().and_then(source_version),
        thumbnail: item.thumbnail,
        screenshot: Some(item.path),
        name: item.pretty_name,
        path: item.bundle,
    }
}

pub fn entry_at(bundle: &Path) -> Option<view::Entry> {
    if instant_file::is_loose(bundle) {
        return bundle
            .is_file()
            .then(|| instant_file::entry(bundle.to_path_buf()));
    }
    let meta = RecordingMeta::load_for_project(bundle).ok()?;
    let sort_time_millis = media_sort_time_millis(bundle);
    Some(match screenshot_png(bundle) {
        Some(png) => screenshot_entry(ScreenshotItem {
            path: png.clone(),
            pretty_name: meta.pretty_name,
            sort_time_millis,
            thumbnail: Some(png),
            bundle: bundle.to_path_buf(),
        }),
        None => recording_entry(
            recording_item(bundle.to_path_buf(), meta, sort_time_millis),
            None,
        ),
    })
}

#[cfg(test)]
pub fn entries_in(recording_dirs: &[PathBuf], screenshot_dirs: &[PathBuf]) -> Vec<view::Entry> {
    entries_during(recording_dirs, screenshot_dirs, None, None)
}

#[cfg(test)]
pub fn entries_with_exports_in(
    recording_dirs: &[PathBuf],
    screenshot_dirs: &[PathBuf],
    exports_dir: &Path,
) -> Vec<view::Entry> {
    entries_during(recording_dirs, screenshot_dirs, Some(exports_dir), None)
}

fn entries_during(
    recording_dirs: &[PathBuf],
    screenshot_dirs: &[PathBuf],
    exports_dir: Option<&Path>,
    active_recording: Option<&Path>,
) -> Vec<view::Entry> {
    let recordings = list_recordings_in(recording_dirs)
        .into_iter()
        .map(|item| recording_entry(item, active_recording));
    let screenshots = screenshot_dirs
        .iter()
        .flat_map(|dir| list_screenshots_in(dir))
        .map(screenshot_entry);
    let mut entries: Vec<view::Entry> = recordings.chain(screenshots).collect();
    give_copies_their_own_ids(&mut entries);
    entries.extend(instant_file::scan(recording_dirs));
    if let Some(folder) = exports_dir {
        let exports = exports::scan(folder, &entries);
        entries.extend(exports);
    }
    entries
}

fn give_copies_their_own_ids(entries: &mut [view::Entry]) {
    let mut by_age: Vec<usize> = (0..entries.len())
        .filter(|&index| entries[index].id.is_some())
        .collect();
    by_age.sort_by(|&a, &b| {
        let (a, b) = (&entries[a], &entries[b]);
        a.created_millis
            .total_cmp(&b.created_millis)
            .then_with(|| a.path.cmp(&b.path))
    });
    let mut owners = std::collections::HashSet::new();
    for index in by_age {
        let entry = &mut entries[index];
        let Some(shared) = entry.id.clone() else {
            continue;
        };
        if owners.insert(shared.clone()) {
            continue;
        }
        match storage::replace_project_id(&entry.path, &shared) {
            Ok(id) => {
                owners.insert(id.clone());
                entry.id = Some(id);
            }
            Err(error) => {
                tracing::warn!(path = %entry.path.display(), %error, "could not give a copied project its own id");
                entry.id = None;
            }
        }
    }
}

pub fn list_entries(active_recording: Option<&Path>) -> Vec<view::Entry> {
    let storage = storage();
    entries_during(
        &storage.known_dirs(ProjectKind::Recording),
        &storage.known_dirs(ProjectKind::Screenshot),
        Some(&storage.exports_dir()),
        active_recording,
    )
}

pub fn watched_dirs() -> Vec<PathBuf> {
    let storage = storage();
    let mut dirs = storage.known_dirs(ProjectKind::Recording);
    dirs.extend(storage.known_dirs(ProjectKind::Screenshot));
    dirs.push(storage.exports_dir());
    dirs.retain(|dir| dir.is_dir());
    dirs.sort();
    dirs.dedup();
    dirs
}

struct InterruptedRecording {
    path: PathBuf,
    mode: RecordingMode,
    pretty_name: String,
    sort_time_millis: f64,
}

fn interrupted_recordings_in(
    dirs: &[PathBuf],
    active_recording: Option<&Path>,
) -> Vec<InterruptedRecording> {
    let mut interrupted: Vec<_> = project_paths_in(dirs)
        .into_iter()
        .filter(|path| active_recording != Some(path.as_path()) && !saving::is_saving(path))
        .filter_map(|path| {
            let meta = RecordingMeta::load_for_project(&path).ok()?;
            let interrupted = match recording_status(&meta) {
                RecordingStatus::InProgress | RecordingStatus::NeedsRemux => true,
                RecordingStatus::Failed { .. } => recording_mode(&meta) == RecordingMode::Studio,
                _ => false,
            };
            if !interrupted || frameever_recording::recovery::is_recording_elsewhere(&path) {
                return None;
            }
            let sort_time_millis = media_sort_time_millis(&path);
            is_recording_after_recovery_cutoff(&meta.pretty_name, sort_time_millis).then(|| {
                InterruptedRecording {
                    mode: recording_mode(&meta),
                    pretty_name: meta.pretty_name,
                    sort_time_millis,
                    path,
                }
            })
        })
        .collect();
    interrupted.sort_by(|a, b| b.sort_time_millis.total_cmp(&a.sort_time_millis));
    interrupted
}

pub fn find_incomplete_recordings_in(
    dirs: &[PathBuf],
    active_recording: Option<&Path>,
) -> Vec<IncompleteRecordingItem> {
    interrupted_recordings_in(dirs, active_recording)
        .into_iter()
        .filter_map(|item| {
            if item.mode == RecordingMode::Instant {
                let display = item.path.join("content/display");
                if !display.join("init.mp4").is_file() {
                    return None;
                }
                let segment_count = std::fs::read_dir(display)
                    .ok()?
                    .filter_map(Result::ok)
                    .filter(|entry| RecoveryManager::is_m4s_complete(&entry.path()))
                    .count();
                return (segment_count > 0).then_some(IncompleteRecordingItem {
                    project_path: item.path,
                    pretty_name: item.pretty_name,
                    segment_count,
                    estimated_duration_secs: 0.0,
                });
            }
            let incomplete = RecoveryManager::inspect_recording(&item.path)?;
            (!incomplete.recoverable_segments.is_empty()).then_some(IncompleteRecordingItem {
                project_path: item.path,
                pretty_name: item.pretty_name,
                segment_count: incomplete.recoverable_segments.len(),
                estimated_duration_secs: incomplete.estimated_duration.as_secs_f64(),
            })
        })
        .collect()
}

pub fn find_incomplete_recordings() -> Vec<IncompleteRecordingItem> {
    find_incomplete_recordings_in(&known_recordings_dirs(), None)
}

fn is_recording_after_recovery_cutoff(pretty_name: &str, sort_time_millis: f64) -> bool {
    let Some(date) = pretty_name
        .strip_prefix(concat!(crate::brand::app_name!(), " "))
        .or_else(|| pretty_name.strip_prefix("Cap "))
        .and_then(|name| name.split(" at ").next())
        .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .or_else(|| {
            chrono::DateTime::from_timestamp_millis(sort_time_millis as i64)
                .map(|timestamp| timestamp.date_naive())
        })
    else {
        return false;
    };

    chrono::NaiveDate::from_ymd_opt(2025, 12, 31).is_some_and(|cutoff| date > cutoff)
}

pub fn recover_incomplete_recording(project_path: &Path) -> Result<PathBuf, String> {
    recover_incomplete_recording_in(&known_recordings_dirs(), project_path)
}

fn recover_incomplete_recording_in(
    dirs: &[PathBuf],
    project_path: &Path,
) -> Result<PathBuf, String> {
    if project_path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
        || !dirs.iter().any(|dir| project_path.starts_with(dir))
    {
        return Err(t!("Path is not inside a recordings directory").to_string());
    }

    let canonical_path = project_path
        .canonicalize()
        .map_err(|error| t!("Failed to resolve recording path: {error}", error = error))?;
    if !dirs.iter().any(|dir| {
        dir.canonicalize()
            .is_ok_and(|canonical_dir| canonical_path.starts_with(canonical_dir))
    }) {
        return Err(t!("Path is not inside a recordings directory").to_string());
    }
    if frameever_recording::recovery::is_recording_elsewhere(&canonical_path) {
        return Err(still_recording_message());
    }

    let meta = RecordingMeta::load_for_project(&canonical_path)
        .map_err(|error| t!("Failed to load recording metadata: {error}", error = error))?;
    if matches!(meta.inner, RecordingMetaInner::Instant(_)) {
        let _project_lock = ProjectLock::acquire(&canonical_path).map_err(|error| {
            t!(
                "Could not lock the instant recording for recovery: {error}",
                error = error
            )
        })?;
        return crate::recording::recover_instant_recording(&canonical_path).map_err(|error| {
            t!(
                "Could not save the instant recording: {error}",
                error = format!("{error:#}")
            )
        });
    }
    let Some(studio) = meta.studio_meta() else {
        return Err(t!("Only incomplete studio recordings can be recovered").to_string());
    };
    if matches!(studio.status(), StudioRecordingStatus::Complete) {
        return Ok(canonical_path);
    }

    let incomplete = RecoveryManager::inspect_recording(&canonical_path)
        .ok_or_else(|| nothing_saved_message(&canonical_path))?;
    crate::recording::ensure_finalization_storage(
        &canonical_path,
        frameever_utils::disk_space::FinalizationKind::Studio,
    )
    .map_err(|error| {
        tracing::warn!(path = %canonical_path.display(), error = format!("{error:#}"), "not enough space to recover a recording");
        storage_full_message(&canonical_path)
    })?;
    let recovered = RecoveryManager::salvage(&incomplete)
        .map_err(|error| recovery_failure_message(&error, &canonical_path))?;
    let display = match &recovered.meta {
        StudioRecordingMeta::SingleSegment { segment } => {
            segment.display.path.to_path(&recovered.project_path)
        }
        StudioRecordingMeta::MultipleSegments { inner } => inner
            .segments
            .first()
            .map(|segment| segment.display.path.to_path(&recovered.project_path))
            .ok_or_else(|| t!("Recovered recording has no display segments").to_string())?,
    };
    if let Err(error) = create_screenshot(
        &display,
        &bundle_thumbnail_path(&recovered.project_path),
        None,
    ) {
        tracing::warn!(path = %recovered.project_path.display(), %error, "failed to create recovered recording thumbnail");
    }

    Ok(recovered.project_path)
}

fn nothing_saved_message(project_path: &Path) -> String {
    t!(
        "Couldn't recover this recording. No video was saved before it stopped. Its files are still in {path}.",
        path = project_path.display()
    )
}

fn still_recording_message() -> String {
    t!("Couldn't recover this recording because another FrameEver process is still recording it. Try again once that recording stops.").to_string()
}

fn storage_full_message(project_path: &Path) -> String {
    t!(
        "Couldn't recover this recording because the disk is full. Free up some space, then try again. Nothing was deleted; the files are in {path}.",
        path = project_path.display()
    )
}

fn recovery_failure_message(
    error: &frameever_recording::recovery::RecoveryError,
    project_path: &Path,
) -> String {
    use frameever_recording::recovery::RecoveryError;
    tracing::warn!(path = %project_path.display(), %error, "recording recovery failed");
    match error {
        RecoveryError::NoRecoverableSegments => nothing_saved_message(project_path),
        RecoveryError::RecordingInProgress => still_recording_message(),
        error if is_storage_full(error) => storage_full_message(project_path),
        _ => t!(
            "Couldn't rebuild this recording. Nothing was deleted; the original files are in {path}.",
            path = project_path.display()
        ),
    }
}

fn is_storage_full(error: &frameever_recording::recovery::RecoveryError) -> bool {
    use frameever_recording::recovery::RecoveryError;
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(match error {
        RecoveryError::VideoConcat(remux)
        | RecoveryError::AudioConcat(remux)
        | RecoveryError::MediaMerge(remux) => remux,
        error => error,
    });
    while let Some(error) = current {
        if error_reports_storage_full(error) {
            return true;
        }
        current = error.source();
    }
    false
}

fn error_reports_storage_full(error: &(dyn std::error::Error + 'static)) -> bool {
    const WINDOWS_DISK_FULL: [i32; 2] = [112, 39];
    const STORAGE_FULL_WORDING: [&str; 2] = [
        "No space left on device",
        "There is not enough space on the disk",
    ];
    let io_full = error.downcast_ref::<std::io::Error>().is_some_and(|io| {
        io.kind() == std::io::ErrorKind::StorageFull
            || (cfg!(windows)
                && io
                    .raw_os_error()
                    .is_some_and(|code| WINDOWS_DISK_FULL.contains(&code)))
    });
    let ffmpeg_full = matches!(
        error.downcast_ref::<ffmpeg::Error>(),
        Some(ffmpeg::Error::Other { errno }) if *errno == ffmpeg::error::ENOSPC
    );
    if io_full || ffmpeg_full {
        return true;
    }
    let text = error.to_string();
    STORAGE_FULL_WORDING
        .iter()
        .any(|wording| text.contains(wording))
}

pub fn recover_interrupted_for_editing(
    project_path: &Path,
    active_recording: Option<&Path>,
    opens_as_is: impl FnOnce(&Path) -> bool,
) -> Result<bool, String> {
    recover_interrupted_for_editing_in(
        &known_recordings_dirs(),
        project_path,
        active_recording,
        opens_as_is,
    )
}

fn recover_interrupted_for_editing_in(
    dirs: &[PathBuf],
    project_path: &Path,
    active_recording: Option<&Path>,
    opens_as_is: impl FnOnce(&Path) -> bool,
) -> Result<bool, String> {
    let active = active_recording.is_some_and(|active| {
        active == project_path || active.canonicalize().ok() == project_path.canonicalize().ok()
    });
    let library_path = project_path.canonicalize().ok().and_then(|canonical| {
        dirs.iter().find_map(|dir| {
            let relative = canonical.strip_prefix(dir.canonicalize().ok()?).ok()?;
            Some(dir.join(relative))
        })
    });
    let Some(library_path) = library_path.filter(|_| !active) else {
        return Ok(false);
    };
    let project_path = library_path.as_path();
    RecoveryManager::restore_interrupted_recovery(project_path)
        .map_err(|error| recovery_failure_message(&error, project_path))?;
    let Ok(meta) = RecordingMeta::load_for_project(project_path) else {
        return Ok(false);
    };
    let Some(studio) = meta.studio_meta() else {
        return Ok(false);
    };
    let interrupted = match studio.status() {
        StudioRecordingStatus::Complete => false,
        StudioRecordingStatus::NeedsRemux => {
            RecoveryManager::has_media_beyond_direct_read(project_path, studio)
                || !opens_as_is(project_path)
        }
        StudioRecordingStatus::Failed { .. } | StudioRecordingStatus::InProgress => true,
    };
    if !interrupted {
        return Ok(false);
    }
    if RecoveryManager::inspect_recording(project_path).is_none() {
        let has_segments = match studio {
            StudioRecordingMeta::MultipleSegments { inner } => !inner.segments.is_empty(),
            StudioRecordingMeta::SingleSegment { .. } => true,
        };
        return match studio.status() {
            StudioRecordingStatus::Failed { .. } if has_segments => Ok(false),
            _ => Err(nothing_saved_message(project_path)),
        };
    }
    tracing::info!(path = %project_path.display(), "recovering an interrupted recording before editing");
    recover_incomplete_recording_in(dirs, project_path).map(|_| true)
}

/// Existing targets and roots are canonicalized before containment is checked.
/// This keeps symlink escapes outside the allow-list while accepting Windows
/// editor paths whose canonical form has a `\\?\` prefix. A missing strict child
/// of an allowed root remains a no-op success.
fn deletable_project(dirs: &[PathBuf], path: &Path) -> Result<Option<PathBuf>, String> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(t!("Invalid path").to_string());
    }

    let canonical_dirs: Vec<_> = dirs
        .iter()
        .filter_map(|dir| dir.canonicalize().ok())
        .collect();
    if dirs.iter().chain(&canonical_dirs).any(|dir| path == dir) {
        return Err(t!("Path is not inside a recordings directory").to_string());
    }

    let canonical_path = if path
        .try_exists()
        .map_err(|error| t!("Failed to inspect recording path: {error}", error = error))?
    {
        let canonical_path = path
            .canonicalize()
            .map_err(|error| t!("Failed to resolve recording path: {error}", error = error))?;
        if canonical_dirs.iter().any(|dir| &canonical_path == dir)
            || !canonical_dirs
                .iter()
                .any(|dir| canonical_path.starts_with(dir))
        {
            return Err(t!("Path is not inside a recordings directory").to_string());
        }
        Some(canonical_path)
    } else if dirs
        .iter()
        .chain(&canonical_dirs)
        .any(|dir| path.starts_with(dir))
    {
        None
    } else {
        return Err(t!("Path is not inside a recordings directory").to_string());
    };

    Ok(canonical_path)
}

fn hold_thumbnail_writes() -> Result<impl Drop, String> {
    crate::recording::hold_studio_thumbnail_writes().ok_or_else(|| {
        t!("Couldn't delete the recording because its thumbnail is still being written. Try again in a moment.").to_string()
    })
}

pub fn delete_recording_directory_in(dirs: &[PathBuf], path: &Path) -> Result<(), String> {
    player::release(path);
    if let Some(canonical_path) = deletable_project(dirs, path)? {
        let _thumbnails = hold_thumbnail_writes()?;
        remove_project_whole(&canonical_path)
            .map_err(|error| t!("Failed to delete recording: {error}", error = error))?;
    }

    Ok(())
}

fn remove_project_whole(project: &Path) -> std::io::Result<()> {
    let name = project
        .file_name()
        .ok_or_else(|| std::io::Error::other("the project has no folder name"))?;
    let mut staged_name = std::ffi::OsString::from(".");
    staged_name.push(name);
    staged_name.push(".deleting");
    let staged = project.with_file_name(staged_name);
    match std::fs::rename(project, &staged) {
        Ok(()) => std::fs::remove_dir_all(&staged).inspect_err(|_| {
            if let Err(error) = std::fs::rename(&staged, project) {
                tracing::error!(path = %staged.display(), %error, "a half-deleted project could not be put back");
            }
        }),
        Err(error) if every_file_is_deletable(project) => {
            tracing::info!(path = %project.display(), %error, "removing the project in place");
            std::fs::remove_dir_all(project)
        }
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn every_file_is_deletable(project: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const SHARE_ALL: u32 = 0x7;
    let Ok(entries) = std::fs::read_dir(project) else {
        return false;
    };
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else {
            return false;
        };
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => every_file_is_deletable(&path),
            Ok(_) => std::fs::OpenOptions::new()
                .access_mode(DELETE)
                .share_mode(SHARE_ALL)
                .open(&path)
                .is_ok(),
            Err(_) => false,
        }
    })
}

#[cfg(not(windows))]
fn every_file_is_deletable(_project: &Path) -> bool {
    false
}

pub fn recycle_project_in(dirs: &[PathBuf], path: &Path) -> Result<Option<Deleted>, String> {
    player::release(path);
    let Some(canonical_path) = deletable_project(dirs, path)? else {
        return Ok(None);
    };
    let _cleanup = crate::unused_media::Claim::take(&canonical_path)
        .ok_or_else(|| t!("This recording is still in use. Try again in a moment.").to_string())?;
    let _thumbnails = hold_thumbnail_writes()?;
    let project = dunce::simplified(&canonical_path).to_path_buf();
    recycle::recycle(&project)?;
    Ok(Some(Deleted::Project(project)))
}

pub fn recycle_project(path: &Path) -> Result<Option<Deleted>, String> {
    recycle_project_also_from(&[], path)
}

fn recycle_project_also_from(
    extra_dirs: &[PathBuf],
    path: &Path,
) -> Result<Option<Deleted>, String> {
    if instant_file::is_loose(path) {
        let deleted = instant_file::recycle_files(path)?;
        crate::automation::recording_deleted(path.to_path_buf());
        return Ok(Some(deleted));
    }
    let mut dirs = known_recordings_dirs();
    dirs.extend(storage().known_dirs(ProjectKind::Screenshot));
    dirs.extend_from_slice(extra_dirs);
    let screenshot = is_screenshot_project(path);
    let deleted = recycle_project_in(&dirs, path)?;
    if let Some(Deleted::Project(project)) = &deleted
        && !screenshot
    {
        crate::automation::recording_deleted(project.clone());
    }
    Ok(deleted)
}

const RECYCLE_RETRIES: u32 = 3;
const RECYCLE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(250);

pub async fn recycle_project_retrying(
    path: &Path,
    executor: &gpui::BackgroundExecutor,
) -> Result<Option<Deleted>, String> {
    recycle_retrying(&[], path, executor).await
}

pub async fn recycle_anywhere_retrying(
    path: &Path,
    executor: &gpui::BackgroundExecutor,
) -> Result<Option<Deleted>, String> {
    let beside: Vec<PathBuf> = path.parent().map(Path::to_path_buf).into_iter().collect();
    recycle_retrying(&beside, path, executor).await
}

async fn recycle_retrying(
    extra_dirs: &[PathBuf],
    path: &Path,
    executor: &gpui::BackgroundExecutor,
) -> Result<Option<Deleted>, String> {
    let mut attempt = 0;
    loop {
        match recycle_project_also_from(extra_dirs, path) {
            Err(_) if attempt < RECYCLE_RETRIES => {
                attempt += 1;
                executor.timer(RECYCLE_RETRY_DELAY).await;
            }
            result => return result,
        }
    }
}

/// `delete_recording_directory` against the real library.
///
/// The Tauri command also emits `RecordingDeleted`, which the page listens for
/// to refetch; here the caller refreshes its own list instead.
pub fn delete_recording_directory(path: &Path) -> Result<(), String> {
    if instant_file::is_loose(path) {
        return instant_file::delete_files(path);
    }
    delete_recording_directory_in(&known_recordings_dirs(), path)
}

pub(crate) async fn delete_recording(project: PathBuf) -> Result<(), String> {
    if !project.exists() {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || delete_recording_directory(&project))
        .await
        .map_err(|error| error.to_string())?
}

/// `openRecordingFolder` (`utils/recording.ts:53-70`).
///
/// An instant recording opens its `content` directory --
/// `commands.openFilePath` is `open <dir>` on macOS -- and anything else, or a
/// bundle with no `content` directory, is revealed in the file manager.
pub fn open_recording_folder(path: &Path, mode: RecordingMode, cx: &App) {
    let content = path.join("content");
    if mode == RecordingMode::Instant && content.is_dir() {
        open_with_system(&content, cx);
    } else {
        reveal_path(path, cx);
    }
}

pub fn instant_output_path(project: &Path) -> PathBuf {
    if instant_file::is_loose(project) {
        return project.to_path_buf();
    }
    project.join("content").join("output.mp4")
}

pub fn row_id(project: &Path) -> ElementId {
    ElementId::Path(project.into())
}

pub fn is_screenshot_project(project: &Path) -> bool {
    is_project(project) && screenshot_png(project).is_some()
}

fn screenshot_png(bundle: &Path) -> Option<PathBuf> {
    std::fs::read_dir(bundle).ok().and_then(|entries| {
        entries
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("png"))
    })
}

pub fn reveal_path(path: &Path, cx: &App) {
    cx.reveal_path(dunce::simplified(path));
}

pub fn open_with_system(path: &Path, cx: &App) {
    cx.open_with_system(dunce::simplified(path));
}

pub fn open_path(path: &Path) {
    let result = {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open").arg(path).spawn()
        }
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("cmd")
                .args([
                    "/C",
                    "start",
                    "",
                    &dunce::simplified(path).to_string_lossy(),
                ])
                .spawn()
        }
    };
    if let Err(error) = result {
        tracing::warn!(path = %path.display(), "opening a path failed: {error}");
    }
}

pub fn reveal_in_folder(path: &Path) {
    let result = {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg("-R")
                .arg(path)
                .spawn()
        }
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("explorer")
                .arg(format!("/select,{}", dunce::simplified(path).display()))
                .spawn()
        }
    };
    if let Err(error) = result {
        tracing::warn!(path = %path.display(), "revealing a path failed: {error}");
    }
}

pub fn copy_file_to_path(src: &Path, dest: &Path) -> Result<(), String> {
    copy_file_safely(src, dest)
        .map_err(|error| t!("Failed to copy file: {error}", error = error).to_string())
}

fn copy_file_safely(src: &Path, dest: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(src)?;
    if src == dest {
        return Ok(());
    }
    let parent = dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    #[cfg(windows)]
    let parent = &staging_dir(dest)?;
    #[cfg(windows)]
    let dest = &parent.join(dest.file_name().ok_or(std::io::ErrorKind::InvalidInput)?);
    #[cfg(unix)]
    if dest.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dest)?;
    }
    let mut output = match tempfile::NamedTempFile::new_in(parent) {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return overwrite_existing_file(source, dest);
        }
        Err(error) => return Err(error),
    };
    std::io::copy(&mut source, &mut output)?;
    #[cfg(unix)]
    copy_file_permissions(&source, output.as_file())?;
    drop(source);
    output.persist(dest)?;
    Ok(())
}

#[cfg(windows)]
fn staging_dir(dest: &Path) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;

    const LONGEST_NAME_WITHOUT_VERBATIM_PREFIX: usize = 248;
    let parent = dest.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    if dest.is_absolute()
        && dest.as_os_str().encode_wide().count() < LONGEST_NAME_WITHOUT_VERBATIM_PREFIX
    {
        return Ok(parent.to_owned());
    }
    if parent.as_os_str().is_empty() {
        Path::new(".").canonicalize()
    } else {
        parent.canonicalize()
    }
}

fn overwrite_existing_file(source: std::fs::File, dest: &Path) -> std::io::Result<()> {
    use same_file::Handle;

    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    if !dest.symlink_metadata()?.is_file() || !source.metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let source = Handle::from_file(source)?;
    let mut output = Handle::from_file(options.open(dest)?)?;
    if source == output {
        return Ok(());
    }
    if !output.as_file().metadata()?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let incoming = source.as_file().metadata()?.permissions().mode();
        let existing = output.as_file().metadata()?.permissions().mode();
        let private = std::fs::Permissions::from_mode(incoming & existing & 0o777);
        output.as_file().set_permissions(private)?;
    }
    let count = std::io::copy(&mut source.as_file(), output.as_file_mut())?;
    output.as_file().set_len(count)?;
    #[cfg(unix)]
    copy_file_permissions(source.as_file(), output.as_file())?;
    Ok(())
}

#[cfg(unix)]
fn copy_file_permissions(
    source: &std::fs::File,
    destination: &std::fs::File,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = source.metadata()?.permissions().mode() & 0o777;
    destination.set_permissions(std::fs::Permissions::from_mode(mode))
}

/// One `(png_path, ScreenshotMetaWithMetadata)` pair out of `list_screenshots`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenshotItem {
    /// The PNG inside the `.ever` bundle -- the listed path the Tauri command
    /// returns, and what copy / save / the screenshot editor take.
    pub path: PathBuf,
    /// The `.ever` directory itself -- what delete and reveal operate on.
    pub bundle: PathBuf,
    pub pretty_name: String,
    pub sort_time_millis: f64,
    pub thumbnail: Option<PathBuf>,
}

/// `list_screenshots` (`lib.rs:4055-4091`): `*.ever` directories only, and the
/// sort key is the PNG's timestamp rather than the directory's.
pub fn list_screenshots_in(dir: &Path) -> Vec<ScreenshotItem> {
    screenshot_items_in(std::slice::from_ref(&dir.to_path_buf())).collect()
}

fn screenshot_items_in(dirs: &[PathBuf]) -> impl Iterator<Item = ScreenshotItem> {
    let mut candidates = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let bundle = entry.path();
            if !is_project(&bundle) {
                continue;
            }
            let Some(png) = screenshot_png(&bundle) else {
                continue;
            };
            let sort_time_millis = media_sort_time_millis(&png);
            candidates.push((bundle, png, sort_time_millis));
        }
    }
    candidates.sort_by(|(_, _, a), (_, _, b)| b.total_cmp(a));
    candidates
        .into_iter()
        .filter_map(|(bundle, png, sort_time_millis)| {
            let meta = RecordingMeta::load_for_project(&bundle).ok()?;
            Some(ScreenshotItem {
                path: png.clone(),
                pretty_name: meta.pretty_name,
                sort_time_millis,
                thumbnail: Some(png),
                bundle,
            })
        })
}

pub fn project_count() -> usize {
    let storage = storage();
    let loose: usize = storage
        .known_dirs(ProjectKind::Recording)
        .iter()
        .map(|dir| frameever_utils::instant_file::files_in(dir).len())
        .sum();
    storage.projects(ProjectKind::Recording).len()
        + storage.projects(ProjectKind::Screenshot).len()
        + loose
}

/// Delete the `.ever` bundle that owns `path` (the PNG or the directory).
pub fn delete_screenshot(path: &Path) -> Result<(), String> {
    delete_screenshot_in(path, &storage().known_dirs(ProjectKind::Screenshot))
}

fn delete_screenshot_in(path: &Path, known_dirs: &[PathBuf]) -> Result<(), String> {
    let invalid = || t!("Invalid path").to_string();
    let bundle = match path.extension().and_then(|ext| ext.to_str()) {
        Some(frameever_utils::brand::PROJECT_EXTENSION) => path,
        Some("png") => path.parent().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let bundle = dunce::simplified(bundle).to_path_buf();
    if bundle.extension().and_then(|ext| ext.to_str())
        != Some(frameever_utils::brand::PROJECT_EXTENSION)
    {
        return Err(invalid());
    }
    let outside = || t!("Path is not inside the screenshots directory").to_string();
    let Some(parent) = bundle.parent() else {
        return Err(outside());
    };
    let holds_bundle = |dir: &&PathBuf| {
        parent == dir.as_path()
            || dir
                .canonicalize()
                .is_ok_and(|resolved| parent == dunce::simplified(&resolved))
    };
    let Some(screenshots) = known_dirs.iter().find(holds_bundle) else {
        return Err(outside());
    };

    match bundle.symlink_metadata() {
        Ok(meta) if !meta.is_dir() => return Err(invalid()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(
                t!("Failed to resolve screenshot path: {error}", error = error).to_string(),
            );
        }
        Ok(_) => {}
    }
    let canonical = bundle
        .canonicalize()
        .map_err(|error| t!("Failed to resolve screenshot path: {error}", error = error))?;
    let canonical_root = screenshots.canonicalize().map_err(|error| {
        t!(
            "Failed to resolve screenshots directory: {error}",
            error = error
        )
    })?;
    if canonical.parent() != Some(canonical_root.as_path()) {
        return Err(outside());
    }
    match std::fs::remove_dir_all(&canonical) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(t!("Failed to delete screenshot: {error}", error = error).to_string()),
    }
}

fn scan_screenshots(dirs: &[PathBuf], out: &mut Vec<RecentItem>) {
    out.extend(
        screenshot_items_in(dirs)
            .take(RECENT_MEDIA_LIMIT)
            .map(|item| RecentItem {
                kind: MediaKind::Screenshot,
                bundle: item.bundle,
                pretty_name: item.pretty_name,
                clip_count: 1,
                sort_time_millis: item.sort_time_millis,
                thumbnail_version: item.thumbnail.as_deref().and_then(source_version),
                thumbnail: item.thumbnail,
            }),
    );
}

fn scan_instant_files(dirs: &[PathBuf], out: &mut Vec<RecentItem>) {
    let mut items: Vec<RecentItem> = dirs
        .iter()
        .flat_map(|dir| frameever_utils::instant_file::files_in(dir))
        .map(|path| RecentItem {
            kind: MediaKind::Instant,
            pretty_name: path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
            clip_count: 1,
            sort_time_millis: media_sort_time_millis(&path),
            thumbnail_version: source_version(&path),
            thumbnail: Some(path.clone()),
            bundle: path,
        })
        .collect();
    newest_first(&mut items);
    items.truncate(RECENT_MEDIA_LIMIT);
    out.extend(items);
}

fn newest_first(items: &mut [RecentItem]) {
    items.sort_by(|a, b| b.sort_time_millis.total_cmp(&a.sort_time_millis));
}

/// The `recentMedia` query, against explicit directories.
///
/// Faithful to the shape as well as the result: each list is independently
/// sorted and capped at `RECENT_MEDIA_LIMIT` *before* the merge, then the
/// merged list is sorted and capped again. Capping twice is not redundant --
/// it is what stops ten screenshots from crowding out a recording that is
/// newer than nine of them.
pub fn recent_media_in(recording_dirs: &[PathBuf], screenshot_dirs: &[PathBuf]) -> Vec<RecentItem> {
    let mut recordings = Vec::new();
    scan_recordings(recording_dirs, &mut recordings);
    scan_instant_files(recording_dirs, &mut recordings);
    newest_first(&mut recordings);
    recordings.truncate(RECENT_MEDIA_LIMIT);

    let mut screenshots = Vec::new();
    scan_screenshots(screenshot_dirs, &mut screenshots);
    newest_first(&mut screenshots);
    screenshots.truncate(RECENT_MEDIA_LIMIT);

    let mut merged = recordings;
    merged.extend(screenshots);
    newest_first(&mut merged);
    merged.truncate(RECENT_MEDIA_LIMIT);
    merged
}

/// The `recentMedia` query against the real library.
pub fn recent_media() -> Vec<RecentItem> {
    let storage = storage();
    recent_media_in(
        &storage.known_dirs(ProjectKind::Recording),
        &storage.known_dirs(ProjectKind::Screenshot),
    )
}

// ---------------------------------------------------------------------------
// Thumbnails
// ---------------------------------------------------------------------------

/// The card is `h-28 w-[196px]`; this is that at 2x.
///
/// The bundle's `display.jpg` is written at the display's *native* resolution
/// (`create_screenshot(.., None)`), which on this machine is 3024x1964 -- nine
/// of those uploaded whole would be ~200MB of sprite atlas for nine 196x112
/// cards. Decoding is a background-executor job either way, so it downsamples
/// there too.
const THUMBNAIL_WIDTH: u32 = 392;
const THUMBNAIL_HEIGHT: u32 = 224;

/// Cached thumbnails re-encode at 80: `display.jpg` is itself a quality-75
/// JPEG, and at a few hundred pixels wide the double re-encode stays clean
/// while the biggest cache file lands around 25KB.
const THUMBNAIL_JPEG_QUALITY: u8 = 80;

/// Workers per [`spawn_decode_pool`]. The macOS dispatcher hands every spawn
/// to a GCD global queue and a decode never yields, so each worker occupies a
/// pool thread until the queue drains -- capped so a cold library scan cannot
/// crowd out the camera and recording tasks sharing that executor.
const MAX_DECODE_WORKERS: usize = 8;

/// Fan `jobs` out to the background executor through a bounded worker pool;
/// results come back over the receiver in completion order.
///
/// Callers keep the returned tasks alive while draining the receiver --
/// dropping them cancels whatever has not started, and dropping the receiver
/// stops each running worker after its current decode, the same
/// cancel-on-reassign contract the sequential await-per-item loops this
/// replaced had.
pub fn spawn_decode_pool<J, R>(
    executor: &gpui::BackgroundExecutor,
    jobs: Vec<J>,
    decode: impl Fn(J) -> Option<R> + Send + Sync + Clone + 'static,
) -> (Vec<gpui::Task<()>>, flume::Receiver<R>)
where
    J: Send + 'static,
    R: Send + 'static,
{
    spawn_decode_pool_limited(executor, jobs, MAX_DECODE_WORKERS, decode)
}

pub fn spawn_decode_pool_limited<J, R>(
    executor: &gpui::BackgroundExecutor,
    jobs: Vec<J>,
    max_workers: usize,
    decode: impl Fn(J) -> Option<R> + Send + Sync + Clone + 'static,
) -> (Vec<gpui::Task<()>>, flume::Receiver<R>)
where
    J: Send + 'static,
    R: Send + 'static,
{
    let (job_tx, job_rx) = flume::unbounded();
    for job in jobs {
        let _ = job_tx.send(job);
    }
    drop(job_tx);

    let (result_tx, result_rx) = flume::unbounded();
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .min(max_workers.max(1))
        .min(job_rx.len().max(1));
    let tasks = (0..workers)
        .map(|_| {
            let job_rx = job_rx.clone();
            let result_tx = result_tx.clone();
            let decode = decode.clone();
            executor.spawn(async move { drain_decode_jobs(&job_rx, &result_tx, decode) })
        })
        .collect();
    (tasks, result_rx)
}

fn drain_decode_jobs<J, R>(
    jobs: &flume::Receiver<J>,
    results: &flume::Sender<R>,
    decode: impl Fn(J) -> Option<R>,
) {
    while !results.is_disconnected()
        && let Ok(job) = jobs.try_recv()
    {
        if let Some(result) = decode(job) {
            let _ = results.send(result);
        }
    }
}

/// Where the shared downscaled-thumbnail cache lives: the OS cache dir under
/// this app's own identifier (cache data is regenerable, so it belongs where
/// backups and migration skip it), not the `so.cap.desktop` app-data dir both
/// apps share.
pub(crate) fn thumbnail_cache_dir() -> PathBuf {
    // Verification runs point FRAMEEVER_GPUI_APP_DATA_DIR at a sandbox; a cache that
    // still wrote to the user's real one would leak state across runs.
    if std::env::var("FRAMEEVER_GPUI_APP_DATA_DIR").is_ok_and(|dir| !dir.trim().is_empty()) {
        return crate::store::app_data_dir().join("thumbnail-cache");
    }
    dirs::cache_dir().map_or_else(
        || crate::store::app_data_dir().join("thumbnail-cache"),
        |base| base.join(crate::brand::APP_ID).join("thumbnails"),
    )
}

pub(crate) fn source_version(path: &Path) -> Option<u128> {
    let metadata = path.metadata().ok()?;
    let mtime = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(mtime ^ ((metadata.len() as u128) << 64))
}

fn source_mtime_nanos(path: &Path) -> Option<u128> {
    path.metadata()
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_nanos())
}

/// FNV-1a, spelled out because `DefaultHasher`'s algorithm is unspecified
/// across Rust releases and a silent change would orphan every cached file.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// A recording bundle's pre-baked `screenshots/display.jpg`. Its cache can
/// live next to it: the Tauri app only ever touches that directory by exact
/// filename (`screenshots/display.jpg` at write), never by listing
/// it -- the extension scans in both apps are over the *screenshot* bundle
/// root and the app-data screenshots dir, neither of which is this.
fn is_bundle_display(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == "display.jpg" || name == "preview.jpg")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "screenshots")
}

/// One cache entry for a downscaled thumbnail: `<dir>/<prefix>-<mtime>.jpg`.
///
/// The source's mtime is baked into the file name, so freshness is exact-name
/// existence -- no comparison logic, and a source rewritten in place simply
/// misses. [`Self::store`] sweeps the stale mtime variants after writing.
pub struct CacheSlot {
    dir: PathBuf,
    prefix: String,
    mtime: u128,
}

impl CacheSlot {
    /// The slot [`decode_thumbnail`] uses: bundle-local for a recording's
    /// `display.jpg` (survives the bundle moving, dies with the bundle),
    /// shared-dir keyed by path hash + target size for everything else --
    /// screenshot PNGs live in bundles both apps extension-scan, so extra
    /// files are not written there.
    fn for_source(source: &Path) -> Option<Self> {
        let mtime = source_mtime_nanos(source)?;
        if is_bundle_display(source) {
            return Some(Self {
                dir: source.parent()?.to_path_buf(),
                prefix: if source.file_name().is_some_and(|name| name == "preview.jpg") {
                    "preview-thumbnail".to_string()
                } else {
                    "thumbnail".to_string()
                },
                mtime,
            });
        }
        Some(Self {
            dir: thumbnail_cache_dir(),
            prefix: format!(
                "{:016x}-{THUMBNAIL_WIDTH}x{THUMBNAIL_HEIGHT}",
                fnv1a64(source.to_string_lossy().as_bytes())
            ),
            mtime,
        })
    }

    /// A shared-dir slot under an explicit key -- the wallpaper tiles use
    /// this, keyed by wallpaper id, because the id is stabler (and more
    /// debuggable in the cache dir) than a hash of whichever install's asset
    /// path resolved this run.
    pub fn keyed(source: &Path, prefix: String) -> Option<Self> {
        Some(Self {
            dir: thumbnail_cache_dir(),
            prefix,
            mtime: source_mtime_nanos(source)?,
        })
    }

    fn file(&self) -> PathBuf {
        self.dir
            .join(format!("{}-{:x}.jpg", self.prefix, self.mtime))
    }

    pub fn load(&self) -> Option<Arc<RenderImage>> {
        self.load_rgba().map(rgba_to_render_image)
    }

    fn load_rgba(&self) -> Option<image::RgbaImage> {
        let bytes = std::fs::read(self.file()).ok()?;
        let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).ok()?;
        Some(decoded.into_rgba8())
    }

    /// Best effort throughout: a cache that cannot be written (read-only
    /// bundle, full disk) just means the next run decodes again, and a
    /// half-written file a parallel reader sees fails its JPEG decode and
    /// falls through to a fresh decode-and-store.
    pub fn store(&self, rgba: &image::RgbaImage) {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let Ok(encoded) =
            frameever_gpui_kernels::codec::encode_jpeg_rgba_as_rgb(rgba, THUMBNAIL_JPEG_QUALITY)
        else {
            return;
        };
        let file = self.file();
        // The prefix keeps two same-mtime slots (wallpapers installed in one
        // copy) from interleaving writes into one tmp file.
        let tmp = self.dir.join(format!(
            "{}-{:x}.{}.tmp",
            self.prefix,
            self.mtime,
            std::process::id()
        ));
        if std::fs::write(&tmp, &encoded).is_err() || std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        self.remove_stale_variants(&file);
    }

    /// Sweep the other `<prefix>-<hex>.jpg` mtime variants. The remainder must
    /// parse as bare hex so that one key can never delete another key's files
    /// when it happens to be a string prefix of it (`wallpaper-a-128` vs a
    /// hypothetical `wallpaper-a-128-128`), and so `display.jpg` next to a
    /// bundle-local slot is untouchable by construction.
    fn remove_stale_variants(&self, keep: &Path) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let prefix = format!("{}-", self.prefix);
        for entry in entries.flatten() {
            let path = entry.path();
            if path.as_path() == keep {
                continue;
            }
            let is_stale_variant = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(&prefix))
                .and_then(|rest| rest.strip_suffix(".jpg"))
                .is_some_and(|hex| u128::from_str_radix(hex, 16).is_ok());
            if is_stale_variant {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// gpui's atlas takes BGRA; `image`'s RgbaImage is just the container (the
/// same swap gpui's own asset loader does after decoding).
pub fn rgba_to_render_image(mut rgba: image::RgbaImage) -> Arc<RenderImage> {
    frameever_gpui_kernels::frame::swap_red_blue(&mut rgba);
    Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(
        rgba
    )]))
}

/// Decode a pre-baked bundle thumbnail into a gpui image, through the
/// persistent cache: a warm hit decodes a ~20KB JPEG instead of the
/// native-resolution original, which is what makes a revisit of Recents
/// effectively instant.
pub fn decode_thumbnail(path: &Path) -> Option<Arc<RenderImage>> {
    thumbnail_rgba(path).map(rgba_to_render_image)
}

pub fn decode_still(path: &Path, bounds: (u32, u32)) -> Option<Arc<RenderImage>> {
    let decoded = image::open(path).ok()?;
    let (width, height) = bounds;
    let fitted = if decoded.width() > width || decoded.height() > height {
        decoded.resize(width, height, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    Some(rgba_to_render_image(fitted.into_rgba8()))
}

#[cfg(test)]
pub fn thumbnail_cache_file(source: &Path) -> Option<PathBuf> {
    CacheSlot::for_source(source).map(|slot| slot.file())
}

fn decode_whole_image(
    bytes: &[u8],
    format: image::ImageFormat,
) -> Option<(image::DynamicImage, u32, u32)> {
    let decoded = image::load_from_memory_with_format(bytes, format).ok()?;
    let (width, height) = (decoded.width(), decoded.height());
    Some((decoded, width, height))
}

/// [`decode_thumbnail`]'s pixels before the BGRA swap, through the same cache.
pub fn thumbnail_rgba(path: &Path) -> Option<image::RgbaImage> {
    let cache = CacheSlot::for_source(path);
    if let Some(rgba) = cache.as_ref().and_then(CacheSlot::load_rgba) {
        return Some(rgba);
    }

    let (decoded, width, height) = if exports::has_video_extension(path) {
        let decoded = image::DynamicImage::ImageRgba8(first_frame_rgba(path)?);
        let (width, height) = (decoded.width(), decoded.height());
        (decoded, width, height)
    } else {
        let bytes = std::fs::read(path).ok()?;
        let format = image::guess_format(&bytes).ok()?;
        if format == image::ImageFormat::Jpeg {
            crate::jpeg_thumbnail::decode_jpeg_thumbnail(&bytes, |width, height| {
                let (_, target_width, target_height) = crate::jpeg_thumbnail::cover_target(
                    width,
                    height,
                    THUMBNAIL_WIDTH,
                    THUMBNAIL_HEIGHT,
                );
                (target_width, target_height)
            })
            .or_else(|| decode_whole_image(&bytes, format))?
        } else {
            decode_whole_image(&bytes, format)?
        }
    };
    let (scale, target_width, target_height) =
        crate::jpeg_thumbnail::cover_target(width, height, THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT);
    // Box sampling for the big ratios (one pass over a multi-megapixel
    // source, and at 8x down every output pixel averages a whole block);
    // Triangle when the sizes are close, where box would alias and costs
    // nothing to avoid.
    let rgba = if scale <= 0.5 {
        decoded
            .thumbnail_exact(target_width, target_height)
            .into_rgba8()
    } else if scale < 1.0 {
        decoded
            .resize_exact(
                target_width,
                target_height,
                image::imageops::FilterType::Triangle,
            )
            .into_rgba8()
    } else {
        decoded.into_rgba8()
    };

    if let Some(cache) = &cache {
        cache.store(&rgba);
    }
    Some(rgba)
}

// ---------------------------------------------------------------------------
// Generating the thumbnail a recording made here would otherwise never have
// ---------------------------------------------------------------------------

/// `create_screenshot` (Tauri `src-tauri/src/lib.rs:2582-2655`), ported.
///
/// The Tauri app writes `<bundle>/screenshots/display.jpg` from
/// `handle_recording_finish`; `frameever-recording` itself never does, so a recording
/// made by *this* app would show the icon fallback in both apps' Recents
/// forever. The function has no Tauri dependency beyond living in that binary
/// -- it is `ffmpeg-next` (already built here, for the recorder) plus the
/// `image` crate (already here, for camera frames) -- so it is transcribed
/// rather than deferred.
pub fn create_screenshot(
    input: &Path,
    output: &Path,
    size: Option<(u32, u32)>,
) -> Result<(), String> {
    let frame = first_video_frame(input)?;
    let size = size.unwrap_or((frame.width(), frame.height()));
    let jpeg = match encode_mjpeg(&frame, size) {
        Some(jpeg) => jpeg,
        None => encode_rgb_jpeg(&frame, size)?,
    };
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let staged = output.with_extension(format!("jpg.tmp-{}", crate::store::new_uuid_v4()));
    std::fs::write(&staged, jpeg)
        .and_then(|()| std::fs::rename(&staged, output))
        .map_err(|e| {
            let _ = std::fs::remove_file(&staged);
            e.to_string()
        })
}

fn first_frame_rgba(input: &Path) -> Option<image::RgbaImage> {
    let frame = first_video_frame(input).ok()?;
    let (width, height) = (frame.width(), frame.height());
    let mut rgba = ffmpeg::frame::Video::empty();
    ffmpeg::software::scaling::context::Context::get(
        frame.format(),
        width,
        height,
        ffmpeg::format::Pixel::RGBA,
        width,
        height,
        ffmpeg::software::scaling::flag::Flags::BILINEAR,
    )
    .ok()?
    .run(&frame, &mut rgba)
    .ok()?;
    let buffer = frameever_gpui_kernels::frame::copy_rows(
        rgba.data(0),
        width as usize * 4,
        rgba.stride(0),
        height as usize,
        false,
    )?;
    image::RgbaImage::from_raw(width, height, buffer)
}

fn first_video_frame(input: &Path) -> Result<ffmpeg::frame::Video, String> {
    let mut ictx = ffmpeg::format::input(input).map_err(|e| e.to_string())?;
    let input_stream = ictx
        .streams()
        .best(ffmpeg::media::Type::Video)
        .ok_or("No video stream found")?;
    let video_stream_index = input_stream.index();

    let mut decoder = ffmpeg::codec::context::Context::from_parameters(input_stream.parameters())
        .map_err(|e| e.to_string())?
        .decoder()
        .video()
        .map_err(|e| e.to_string())?;

    let mut frame = ffmpeg::frame::Video::empty();
    for (stream, packet) in ictx.packets() {
        if stream.index() != video_stream_index {
            continue;
        }
        decoder.send_packet(&packet).map_err(|e| e.to_string())?;
        if decoder.receive_frame(&mut frame).is_ok() {
            return Ok(frame);
        }
    }

    Err("Failed to create screenshot".to_string())
}

fn encode_mjpeg(frame: &ffmpeg::frame::Video, (width, height): (u32, u32)) -> Option<Vec<u8>> {
    const QSCALE: i32 = 4;
    let format = ffmpeg::format::Pixel::YUV444P;
    let codec = ffmpeg::codec::encoder::find(ffmpeg::codec::Id::MJPEG)?;
    let mut scaler = ffmpeg::software::scaling::context::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        format,
        width,
        height,
        ffmpeg::software::scaling::flag::Flags::BILINEAR,
    )
    .ok()?;
    write_full_range(&mut scaler)?;
    let mut yuv = ffmpeg::frame::Video::empty();
    scaler.run(frame, &mut yuv).ok()?;

    let mut encoder = ffmpeg::codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
        .ok()?;
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_format(format);
    encoder.set_color_range(ffmpeg::color::Range::JPEG);
    encoder.set_time_base((1, 1));
    encoder.set_flags(ffmpeg::codec::Flags::QSCALE);
    encoder.set_global_quality(QSCALE * ffmpeg::ffi::FF_QP2LAMBDA);
    encoder.set_qmin(QSCALE);
    encoder.set_qmax(QSCALE);
    let mut encoder = encoder.open().ok()?;

    yuv.set_pts(Some(0));
    encoder.send_frame(&yuv).ok()?;
    encoder.send_eof().ok()?;
    let mut packet = ffmpeg::Packet::empty();
    encoder.receive_packet(&mut packet).ok()?;
    packet.data().map(<[u8]>::to_vec)
}

fn write_full_range(scaler: &mut ffmpeg::software::scaling::context::Context) -> Option<()> {
    let mut inv_table = std::ptr::null_mut();
    let mut table = std::ptr::null_mut();
    let (mut src_range, mut dst_range) = (0, 0);
    let (mut brightness, mut contrast, mut saturation) = (0, 0, 0);
    unsafe {
        let context = scaler.as_mut_ptr();
        let read = ffmpeg::ffi::sws_getColorspaceDetails(
            context,
            &mut inv_table,
            &mut src_range,
            &mut table,
            &mut dst_range,
            &mut brightness,
            &mut contrast,
            &mut saturation,
        );
        (read >= 0
            && ffmpeg::ffi::sws_setColorspaceDetails(
                context, inv_table, src_range, table, 1, brightness, contrast, saturation,
            ) >= 0)
            .then_some(())
    }
}

fn encode_rgb_jpeg(
    frame: &ffmpeg::frame::Video,
    (width, height): (u32, u32),
) -> Result<Vec<u8>, String> {
    let mut rgb_frame = ffmpeg::frame::Video::empty();
    ffmpeg::software::scaling::context::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        ffmpeg::format::Pixel::RGB24,
        width,
        height,
        ffmpeg::software::scaling::flag::Flags::BILINEAR,
    )
    .map_err(|e| e.to_string())?
    .run(frame, &mut rgb_frame)
    .map_err(|e| e.to_string())?;

    let buffer = frameever_gpui_kernels::frame::copy_rows(
        rgb_frame.data(0),
        width as usize * 3,
        rgb_frame.stride(0),
        height as usize,
        false,
    )
    .ok_or("Failed to create image from frame data")?;
    frameever_gpui_kernels::codec::encode_jpeg_rgb(&buffer, width, height, 75)
        .map_err(|e| e.to_string())
}

pub fn is_audio_only(project_dir: &Path) -> bool {
    RecordingMeta::load_for_project(project_dir)
        .ok()
        .and_then(|meta| meta.studio_meta().map(StudioRecordingMeta::is_audio_only))
        .unwrap_or(false)
}

pub fn bundle_thumbnail_path(project_dir: &Path) -> PathBuf {
    project_dir.join("screenshots").join("display.jpg")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_screenshot_opened_by_its_resolved_path_is_deleted() {
        let directory = tempfile::tempdir().unwrap();
        let screenshots = directory.path().join("Screenshots");
        let bundle = screenshots.join("Display.ever");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("original.png"), b"png").unwrap();
        let resolved = bundle.canonicalize().unwrap();

        super::delete_screenshot_in(&resolved, &[screenshots.clone()]).unwrap();

        assert!(!bundle.exists());
        assert!(screenshots.exists());
    }

    #[test]
    fn deleting_a_missing_screenshot_never_deletes_its_library() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("Screenshots");
        std::fs::create_dir_all(&root).unwrap();
        let keep = write_screenshot_bundle(&root, "keep");
        let gone = write_screenshot_bundle(&root, "gone");
        let known = [root.clone()];

        super::delete_screenshot_in(&gone.join("shot.png"), &known).unwrap();
        assert!(!gone.exists());
        super::delete_screenshot_in(&gone, &known).unwrap();
        super::delete_screenshot_in(&gone.join("shot.png"), &known).unwrap();
        assert!(super::delete_screenshot_in(&root, &known).is_err());
        assert!(super::delete_screenshot_in(&root.join("loose.png"), &known).is_err());
        assert!(super::delete_screenshot_in(&keep.join("../keep.ever"), &known).is_err());
        assert!(keep.join("shot.png").is_file());

        super::delete_screenshot_in(&keep.canonicalize().unwrap(), &known).unwrap();
        assert!(!keep.exists());
        assert!(root.is_dir());
    }

    #[test]
    fn saving_a_file_over_an_alias_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.png");
        let alias = dir.path().join("ORIGINAL.PNG");
        let export = dir.path().join("export.png");
        std::fs::write(&original, b"original picture").unwrap();
        super::copy_file_safely(&original, &original).unwrap();
        if alias.exists() {
            super::copy_file_safely(&original, &alias).unwrap();
        }
        std::fs::hard_link(&original, &export).unwrap();
        super::copy_file_safely(&original, &export).unwrap();
        assert_eq!(std::fs::read(&export).unwrap(), b"original picture");
        assert_eq!(std::fs::read(&original).unwrap(), b"original picture");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn overwriting_checks_the_open_file_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.png");
        let destination = dir.path().join("destination.png");
        std::fs::write(&original, b"image").unwrap();
        let overwrite = || {
            super::overwrite_existing_file(std::fs::File::open(&original).unwrap(), &destination)
        };
        assert!(overwrite().is_err());
        std::fs::hard_link(&original, &destination).unwrap();
        overwrite().unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), b"image");
        std::fs::remove_file(&destination).unwrap();
        std::fs::write(&destination, b"longer old image").unwrap();
        overwrite().unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"image");
    }

    #[test]
    fn saving_over_an_existing_file_replaces_it_whole() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.png");
        let destination = dir.path().join("nested").join("export.png");
        std::fs::write(&original, b"image").unwrap();
        super::copy_file_safely(&original, &destination).unwrap();
        std::fs::write(&destination, b"a much longer old image").unwrap();
        super::copy_file_safely(&original, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"image");
        assert_eq!(
            std::fs::read_dir(destination.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn saving_into_a_deep_folder_stages_and_replaces_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.png");
        let folder = dir.path().join("a".repeat(135)).join("b".repeat(135));
        let destination = folder.join("copy.png");
        std::fs::write(&original, b"first").unwrap();
        super::copy_file_safely(&original, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"first");
        std::fs::write(&original, b"next").unwrap();
        super::copy_file_safely(&original, &destination).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"next");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_outside_the_screenshots_folder_is_not_deleted() {
        let directory = tempfile::tempdir().unwrap();
        let screenshots = directory.path().join("Screenshots");
        let elsewhere = directory.path().join("Elsewhere.ever");
        std::fs::create_dir_all(&screenshots).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();

        assert!(super::delete_screenshot_in(&elsewhere, &[screenshots]).is_err());

        assert!(elsewhere.exists());
    }

    use super::*;

    #[test]
    fn a_picture_rewritten_with_its_time_kept_still_changes_version() {
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("display.jpg");
        std::fs::write(&picture, b"first").unwrap();
        let kept = std::fs::metadata(&picture).unwrap().modified().unwrap();
        let before = source_version(&picture).unwrap();
        std::fs::write(&picture, b"a longer second picture").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&picture)
            .unwrap()
            .set_modified(kept)
            .unwrap();
        assert_ne!(source_version(&picture).unwrap(), before);
    }

    #[test]
    fn a_blank_project_lasts_as_long_as_its_canvas_not_its_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let recordings = dir.path().join("Recordings");
        let meta = frameever_export::audio_project::create_blank_project(
            &recordings,
            "Untitled",
            "Untitled",
        )
        .unwrap();

        let entries = entries_in(&[recordings], &[]);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, meta.project_path);
        assert_eq!(entries[0].kind, MediaKind::Studio);
        assert_eq!(
            entries[0].duration,
            Some(frameever_export::audio_project::BLANK_PROJECT_CLIP.as_secs_f64())
        );
    }

    struct ExportLibrary {
        dir: tempfile::TempDir,
        recordings: PathBuf,
        screenshots: PathBuf,
        exports: PathBuf,
        project: PathBuf,
    }

    impl ExportLibrary {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let recordings = dir.path().join("Recordings");
            let screenshots = dir.path().join("Screenshots");
            let exports = dir.path().join("Exports");
            for folder in [
                &recordings,
                &screenshots,
                &exports,
                &dir.path().join("Desktop"),
            ] {
                std::fs::create_dir_all(folder).unwrap();
            }
            let project = write_studio_bundle(&recordings, "Demo", 1);
            Self {
                dir,
                recordings,
                screenshots,
                exports,
                project,
            }
        }

        fn file(&self, relative: &str, bytes: &[u8]) -> PathBuf {
            let path = self.dir.path().join(relative);
            std::fs::write(&path, bytes).unwrap();
            path
        }

        fn record(&self, path: &Path, format: &str) {
            frameever_utils::storage::record_export(
                &self.project,
                &ExportRecord {
                    path: path.to_path_buf(),
                    format: format.into(),
                    codec: None,
                    exported_at: 1,
                },
            )
            .unwrap();
        }

        fn scan(&self) -> Vec<view::Entry> {
            entries_with_exports_in(
                &[self.recordings.clone()],
                &[self.screenshots.clone()],
                &self.exports,
            )
        }

        fn exports(&self) -> Vec<view::Entry> {
            let mut found: Vec<view::Entry> = self
                .scan()
                .into_iter()
                .filter(|entry| entry.kind == MediaKind::Export)
                .collect();
            found.sort_by(|a, b| a.path.cmp(&b.path));
            found
        }
    }

    #[test]
    fn a_video_in_the_recordings_folder_is_an_instant_item_beside_the_bundles_and_not_an_export() {
        let library = ExportLibrary::new();
        let video = library.file("Recordings/Quick take.mp4", b"video");
        library.file("Recordings/Quick take_compressed.mp4", b"small");
        library.file("Exports/Share.mp4", b"shared");

        let entries = library.scan();

        let instant: Vec<_> = entries
            .iter()
            .filter(|entry| entry.kind == MediaKind::Instant)
            .collect();
        assert_eq!(instant.len(), 1);
        assert_eq!(instant[0].path, video);
        assert_eq!(instant[0].name, "Quick take");
        assert_eq!(instant_output_path(&video), video);
        assert_eq!(file_to_share(instant[0]), Some(video.clone()));
        assert!(entries.iter().any(|entry| entry.path == library.project));
        assert_eq!(library.exports().len(), 1);
        assert_eq!(entry_at(&video).map(|entry| entry.path), Some(video));
    }

    #[test]
    fn a_video_in_the_recordings_folder_is_among_the_recent_items_and_counts_toward_the_limit() {
        let library = ExportLibrary::new();
        let video = library.file("Recordings/Quick take.mp4", b"video");

        let recent = recent_media_in(
            &[library.recordings.clone()],
            &[library.screenshots.clone()],
        );

        let found = recent.iter().find(|item| item.bundle == video).unwrap();
        assert_eq!(found.kind, MediaKind::Instant);
        assert_eq!(found.pretty_name, "Quick take");
        assert_eq!(found.thumbnail, Some(video));
        assert!(recent.len() <= RECENT_MEDIA_LIMIT);
    }

    #[test]
    fn deleting_a_video_item_removes_it_and_its_compressed_copy_for_good() {
        let library = ExportLibrary::new();
        let video = library.file("Recordings/Quick take.mp4", b"video");
        let copy = library.file("Recordings/Quick take_compressed.mp4", b"small");

        delete_recording_directory(&video).unwrap();

        assert!(!video.exists() && !copy.exists());
        assert!(library.project.is_dir());
    }

    #[test]
    fn exports_in_the_exports_folder_and_recorded_elsewhere_are_listed_once() {
        let library = ExportLibrary::new();
        let video = library.file("Exports/Demo.mp4", b"video");
        let gif = library.file("Exports/Demo.gif", b"gif");
        let voice = library.file("Exports/Voice.MP3", b"mp3");
        let wave = library.file("Exports/Take.wav", b"wav");
        let elsewhere = library.file("Desktop/Share.mp4", b"shared");
        library.file("Exports/notes.txt", b"notes");
        library.file("Exports/Demo.mov", b"mov");
        std::fs::create_dir(library.exports.join("Tracks.mp4")).unwrap();
        library.record(&video, "mp4");
        library.record(&elsewhere, "mp4");
        library.record(&library.dir.path().join("Desktop/Gone.mp4"), "mp4");
        library.record(&library.dir.path().join("Desktop"), "tracks");

        let exports = library.exports();

        let mut expected = vec![
            video.clone(),
            gif.clone(),
            voice.clone(),
            wave.clone(),
            elsewhere.clone(),
        ];
        expected.sort();
        assert_eq!(
            exports
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>(),
            expected
        );
        let by_path = |path: &Path| exports.iter().find(|entry| entry.path == path).unwrap();
        assert_eq!(by_path(&video).name, "Demo");
        assert_eq!(by_path(&video).size, 5);
        assert!(!by_path(&video).audio_only);
        assert!(by_path(&voice).audio_only);
        assert!(by_path(&wave).audio_only);
        assert_eq!(by_path(&video).id, None);
        assert!(by_path(&video).exports.is_empty());
        assert!(!by_path(&video).opens_editor);
        assert_eq!(by_path(&video).screenshot, None);
        let projects = library
            .scan()
            .into_iter()
            .filter(|entry| entry.kind == MediaKind::Studio)
            .count();
        assert_eq!(projects, 1);
    }

    #[test]
    fn deleting_the_source_project_keeps_the_exports_folder_listing_and_drops_the_rest() {
        let library = ExportLibrary::new();
        let kept = library.file("Exports/Demo.mp4", b"video");
        let elsewhere = library.file("Desktop/Share.mp4", b"shared");
        library.record(&kept, "mp4");
        library.record(&elsewhere, "mp4");
        assert_eq!(library.exports().len(), 2);

        std::fs::remove_dir_all(&library.project).unwrap();

        let exports = library.exports();
        assert_eq!(
            exports
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>(),
            vec![kept]
        );
        assert!(elsewhere.is_file());
    }

    #[test]
    fn the_scan_without_an_exports_folder_lists_projects_and_screenshots_only() {
        let library = ExportLibrary::new();
        library.file("Exports/Demo.mp4", b"video");

        let entries = entries_in(
            &[library.recordings.clone()],
            &[library.screenshots.clone()],
        );

        assert!(entries.iter().all(|entry| entry.kind != MediaKind::Export));
    }

    #[test]
    fn renaming_an_export_keeps_its_extension_and_its_place_in_the_library() {
        let library = ExportLibrary::new();
        let kept = library.file("Exports/Demo.mp4", b"video");
        let elsewhere = library.file("Desktop/Share.mp4", b"shared");
        library.record(&elsewhere, "mp4");

        let renamed =
            exports::rename(&elsewhere, "Launch: v2", &[library.recordings.clone()]).unwrap();

        assert_eq!(renamed, library.dir.path().join("Desktop/Launch v2.mp4"));
        assert!(!elsewhere.exists());
        let listed: Vec<PathBuf> = library
            .exports()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        assert!(listed.contains(&renamed));
        assert!(listed.contains(&kept));
        assert_eq!(listed.len(), 2);

        let neighbour = library.file("Desktop/Taken.mp4", b"other");
        let taken = exports::rename(&renamed, "Taken", &[library.recordings.clone()]);
        assert!(taken.is_err());
        assert_eq!(std::fs::read(&neighbour).unwrap(), b"other");
        assert!(renamed.is_file());
        let blank = exports::rename(&renamed, "  ", &[library.recordings.clone()]);
        assert!(blank.is_err());
    }

    #[test]
    fn the_whole_library_scan_reads_kinds_sizes_and_exports() {
        let dir = tempfile::tempdir().unwrap();
        let recordings = dir.path().join("Recordings");
        let screenshots = dir.path().join("Screenshots");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&screenshots).unwrap();

        let studio = write_studio_bundle(&recordings, "Demo", 2);
        std::fs::write(studio.join("payload.bin"), vec![0_u8; 1000]).unwrap();
        let export = dir.path().join("Launch final.mp4");
        std::fs::write(&export, b"video").unwrap();
        frameever_utils::storage::record_export(
            &studio,
            &ExportRecord {
                path: export,
                format: "mp4".into(),
                codec: Some("h264".into()),
                exported_at: 1,
            },
        )
        .unwrap();

        let shot = write_studio_bundle(&screenshots, "Shot", 1);
        std::fs::write(shot.join("Shot.png"), b"png").unwrap();

        let entries = entries_in(&[recordings], &[screenshots]);
        assert_eq!(entries.len(), 2);

        let demo = entries.iter().find(|entry| entry.name == "Demo").unwrap();
        assert_eq!(demo.kind, MediaKind::Studio);
        assert_eq!(demo.clip_count, 2);
        assert!(demo.size >= 1000);
        assert_eq!(demo.exports[0].name, "Launch final.mp4");
        assert_eq!(demo.exports[0].size, Some(5));
        assert_eq!(demo.exports[0].exported_millis, 1000.);
        assert_eq!(demo.compression, view::Compression::None);
        assert_eq!(demo.duration, None);
        assert_eq!(demo.screenshot, None);

        let shot = entries.iter().find(|entry| entry.name == "Shot").unwrap();
        assert_eq!(shot.kind, MediaKind::Screenshot);
        assert!(shot.screenshot.is_some());
        assert!(shot.opens_editor);
    }

    #[test]
    fn a_tracks_export_lists_its_folder_with_the_size_of_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);
        let tracks = dir.path().join("Demo tracks");
        std::fs::create_dir_all(&tracks).unwrap();
        std::fs::write(tracks.join("Screen.mp4"), b"video").unwrap();
        std::fs::write(tracks.join("Microphone.wav"), b"aud").unwrap();
        frameever_utils::storage::record_export(
            &studio,
            &ExportRecord {
                path: tracks,
                format: "tracks".into(),
                codec: None,
                exported_at: 1,
            },
        )
        .unwrap();

        let exports = export_files(&studio);
        assert_eq!(exports[0].name, "Demo tracks");
        assert_eq!(exports[0].size, Some(8));
    }

    #[test]
    fn a_later_audio_or_tracks_export_leaves_the_video_as_the_one_played_and_shared() {
        let dir = tempfile::tempdir().unwrap();
        let recordings = dir.path().join("Recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let studio = write_studio_bundle(&recordings, "Demo", 1);
        let video = dir.path().join("Demo.mp4");
        let audio = dir.path().join("Demo.mp3");
        let tracks = dir.path().join("Demo tracks");
        std::fs::write(&video, b"video").unwrap();
        std::fs::write(&audio, b"audio").unwrap();
        std::fs::create_dir_all(&tracks).unwrap();
        std::fs::write(tracks.join("Screen.mp4"), b"video").unwrap();
        for (exported_at, path, format) in [
            (1, &video, "mp4"),
            (2, &audio, "mp3"),
            (3, &tracks, "tracks"),
        ] {
            frameever_utils::storage::record_export(
                &studio,
                &ExportRecord {
                    path: path.clone(),
                    format: format.into(),
                    codec: None,
                    exported_at,
                },
            )
            .unwrap();
        }

        let entries = entries_in(&[recordings], &[]);
        assert_eq!(entries[0].exports.len(), 3);
        assert_eq!(entries[0].latest_export().unwrap().path, video);
        assert_eq!(file_to_share(&entries[0]), Some(video));
    }

    #[test]
    fn one_bundle_reads_back_as_the_same_entry_the_library_scan_gives() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 2);
        let shot = write_studio_bundle(dir.path(), "Shot", 1);
        std::fs::write(shot.join("Shot.png"), b"png").unwrap();

        let demo = entry_at(&studio).unwrap();
        assert_eq!(demo.kind, MediaKind::Studio);
        assert_eq!(demo.name, "Demo");
        assert_eq!(demo.clip_count, 2);

        let shot_entry = entry_at(&shot).unwrap();
        assert_eq!(shot_entry.kind, MediaKind::Screenshot);
        assert_eq!(shot_entry.screenshot, Some(shot.join("Shot.png")));
        assert_eq!(entry_at(&dir.path().join("Missing.ever")), None);
    }

    #[test]
    fn a_moved_export_shows_as_not_found_and_can_be_removed() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);
        let export = dir.path().join("Moved.mp4");
        std::fs::write(&export, b"video").unwrap();
        frameever_utils::storage::record_export(
            &studio,
            &ExportRecord {
                path: export.clone(),
                format: "mp4".into(),
                codec: None,
                exported_at: 1,
            },
        )
        .unwrap();
        std::fs::remove_file(&export).unwrap();

        let entry = &entries_in(&[dir.path().to_path_buf()], &[])[0];
        assert_eq!(entry.exports.len(), 1);
        assert!(!entry.exports[0].found());
        assert!(!entry.exported());

        remove_export(&studio, &export).unwrap();
        assert!(
            entries_in(&[dir.path().to_path_buf()], &[])[0]
                .exports
                .is_empty()
        );
    }

    #[test]
    fn a_copied_project_gets_its_own_id_and_the_original_keeps_its_one() {
        let dir = tempfile::tempdir().unwrap();
        let original = write_studio_bundle(dir.path(), "Original", 1);
        let id = frameever_utils::storage::ensure_project_id(&original).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let copy = write_studio_bundle(dir.path(), "Copy", 1);
        std::fs::copy(original.join("frameever.json"), copy.join("frameever.json")).unwrap();

        let id_of = |entries: &[view::Entry], path: &Path| {
            entries
                .iter()
                .find(|entry| entry.path == path)
                .and_then(|entry| entry.id.clone())
        };
        let entries = entries_in(&[dir.path().to_path_buf()], &[]);

        assert_eq!(id_of(&entries, &original), Some(id.clone()));
        let fresh = id_of(&entries, &copy).expect("the copy keeps an id");
        assert_ne!(fresh, id);
        assert_eq!(
            frameever_utils::storage::project_id(&copy),
            Some(fresh.clone())
        );
        let again = entries_in(&[dir.path().to_path_buf()], &[]);
        assert_eq!(id_of(&again, &original), Some(id));
        assert_eq!(id_of(&again, &copy), Some(fresh));
    }

    #[test]
    fn renaming_changes_the_shown_name_and_keeps_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);

        assert_eq!(
            rename_project(&studio, "  Launch take 2 ").as_deref(),
            Ok("Launch take 2")
        );

        let entry = &entries_in(&[dir.path().to_path_buf()], &[])[0];
        assert_eq!(entry.name, "Launch take 2");
        assert_eq!(entry.path, studio);
    }

    #[test]
    fn a_project_cannot_be_renamed_to_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);

        assert!(rename_project(&studio, "   ").is_err());
        assert_eq!(entries_in(&[dir.path().to_path_buf()], &[])[0].name, "Demo");
    }

    #[test]
    fn a_recording_still_saving_cannot_be_renamed_until_the_save_lands() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);

        let saving = saving::Saving::begin(&studio);
        assert!(rename_project(&studio, "Launch take 2").is_err());
        assert_eq!(entries_in(&[dir.path().to_path_buf()], &[])[0].name, "Demo");

        drop(saving);
        assert_eq!(
            rename_project(&studio, "Launch take 2").as_deref(),
            Ok("Launch take 2")
        );
    }

    #[test]
    fn the_shared_file_is_the_png_the_current_video_or_the_latest_export() {
        let dir = tempfile::tempdir().unwrap();
        let recordings = dir.path().join("Recordings");
        let screenshots = dir.path().join("Screenshots");
        let exports = dir.path().join("Exports");
        for folder in [&recordings, &screenshots, &exports] {
            std::fs::create_dir_all(folder).unwrap();
        }

        let unexported = write_studio_bundle(&recordings, "Unexported", 1);
        let exported = write_studio_bundle(&recordings, "Exported", 1);
        let older = exports.join("Exported v1.mp4");
        let newer = exports.join("Exported v2.mp4");
        let moved = exports.join("Exported v3.mp4");
        std::fs::write(&older, b"v1").unwrap();
        std::fs::write(&newer, b"v2").unwrap();
        for (path, exported_at) in [(&older, 1), (&newer, 2), (&moved, 3)] {
            frameever_utils::storage::record_export(
                &exported,
                &ExportRecord {
                    path: path.clone(),
                    format: "mp4".into(),
                    codec: None,
                    exported_at,
                },
            )
            .unwrap();
        }

        let instant_meta =
            |name: &str| format!(r#"{{"pretty_name":"{name}","fps":30,"sample_rate":48000}}"#);
        let instant = write_bundle(&recordings, "Instant", &instant_meta("Instant"));
        std::fs::create_dir_all(instant.join("content")).unwrap();
        std::fs::write(instant_output_path(&instant), b"current").unwrap();
        let lost = write_bundle(&recordings, "Lost", &instant_meta("Lost"));

        let shot = write_screenshot_bundle(&screenshots, "Shot");

        let entries = entries_in(&[recordings], &[screenshots]);
        let named = |name: &str| entries.iter().find(|entry| entry.name == name).unwrap();
        let shared = |names: &[&str]| files_to_share(names.iter().map(|name| named(name)));

        assert_eq!(shared(&["Unexported"]), Vec::<PathBuf>::new());
        assert_eq!(shared(&["Exported"]), vec![newer.clone()]);
        assert_eq!(
            shared(&["Instant"]),
            vec![instant.join("content").join("output.mp4")]
        );
        assert_eq!(shared(&["Lost"]), Vec::<PathBuf>::new());
        assert_eq!(shared(&["Shot"]), vec![shot.join("shot.png")]);
        assert_eq!(
            shared(&["Shot", "Unexported", "Exported", "Lost", "Instant"]),
            vec![
                shot.join("shot.png"),
                newer,
                instant.join("content").join("output.mp4")
            ]
        );
        assert!(!unexported.join("content").exists());
        assert!(!lost.join("content").exists());

        let gap = |names: &[&str]| share_gap(names.iter().map(|name| named(name)));
        assert_eq!(gap(&["Shot", "Exported", "Instant"]), None);
        assert_eq!(gap(&["Unexported"]), Some(ShareGap::Unexported));
        assert_eq!(gap(&["Lost"]), Some(ShareGap::MissingFile));
        assert_eq!(
            gap(&["Shot", "Unexported", "Lost", "Instant"]),
            Some(ShareGap::LeftOut(2))
        );
        assert_eq!(gap(&["Unexported", "Lost"]), Some(ShareGap::LeftOut(2)));
    }

    #[test]
    fn project_details_list_tracks_and_a_project_without_media_has_no_shape() {
        let dir = tempfile::tempdir().unwrap();
        let studio = write_studio_bundle(dir.path(), "Demo", 1);
        let entry = &entries_in(&[dir.path().to_path_buf()], &[])[0];

        let details = project_details(entry);

        assert_eq!(details.resolution, None);
        assert_eq!(details.tracks, Some(ProjectTracks::default()));
        assert_eq!(details.versions, None);
        assert_eq!(entry.path, studio);
    }

    #[test]
    fn a_file_ffmpeg_cannot_read_has_no_duration() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("broken.mp4");
        std::fs::write(&file, b"not a video").unwrap();
        assert_eq!(media_duration(&file), None);
        assert_eq!(media_duration(&dir.path().join("missing.mp4")), None);
    }

    #[test]
    fn decode_jobs_stop_once_nobody_takes_the_results() {
        let (job_tx, job_rx) = flume::unbounded();
        for job in 0..6_u32 {
            job_tx.send(job).unwrap();
        }
        let (result_tx, result_rx) = flume::unbounded();
        let receiver = std::cell::RefCell::new(Some(result_rx));
        let decoded = std::cell::RefCell::new(Vec::new());

        drain_decode_jobs(&job_rx, &result_tx, |job| {
            decoded.borrow_mut().push(job);
            if job == 2 {
                receiver.borrow_mut().take();
            }
            (job != 1).then_some(job)
        });

        assert_eq!(*decoded.borrow(), [0, 1, 2]);
        assert_eq!(job_rx.len(), 3);
    }

    /// A `.ever` bundle with a `recording-meta.json` the real parser accepts.
    /// `filetime` is not a dependency here, so the sort key -- the directory's
    /// own creation time -- is separated by creating the fixtures in order
    /// with a gap between them.
    fn write_studio_bundle(dir: &Path, name: &str, segments: usize) -> PathBuf {
        let bundle = dir.join(format!("{name}.ever"));
        std::fs::create_dir_all(&bundle).unwrap();
        let segments: Vec<String> = (0..segments)
            .map(|i| {
                format!(
                    r#"{{"display":{{"path":"content/segments/segment-{i}/display.mp4","fps":30}}}}"#
                )
            })
            .collect();
        std::fs::write(
            bundle.join("recording-meta.json"),
            format!(
                r#"{{"pretty_name":"{name}","segments":[{}]}}"#,
                segments.join(",")
            ),
        )
        .unwrap();
        bundle
    }

    fn write_screenshot_bundle(dir: &Path, name: &str) -> PathBuf {
        let bundle = dir.join(format!("{name}.ever"));
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("recording-meta.json"),
            format!(r#"{{"pretty_name":"{name}","fps":0}}"#),
        )
        .unwrap();
        // The scan finds the preview by extension, not by name.
        std::fs::write(bundle.join("shot.png"), b"not really a png").unwrap();
        bundle
    }

    fn psnr(jpeg: &[u8], screen: &image::RgbImage) -> f64 {
        let decoded = image::load_from_memory(jpeg).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), screen.dimensions());
        let squared: f64 = decoded
            .as_raw()
            .iter()
            .zip(screen.as_raw())
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum();
        10.0 * (255.0_f64.powi(2) * screen.as_raw().len() as f64 / squared).log10()
    }

    fn recorded_frame(screen: &image::RgbImage) -> ffmpeg::frame::Video {
        let (width, height) = screen.dimensions();
        let mut rgb = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::RGB24, width, height);
        let stride = rgb.stride(0);
        for (row, pixels) in rgb
            .data_mut(0)
            .chunks_mut(stride)
            .zip(screen.as_raw().chunks(width as usize * 3))
        {
            row[..pixels.len()].copy_from_slice(pixels);
        }
        let mut frame = ffmpeg::frame::Video::empty();
        ffmpeg::software::scaling::context::Context::get(
            ffmpeg::format::Pixel::RGB24,
            width,
            height,
            ffmpeg::format::Pixel::YUV420P,
            width,
            height,
            ffmpeg::software::scaling::flag::Flags::BILINEAR,
        )
        .unwrap()
        .run(&rgb, &mut frame)
        .unwrap();
        frame
    }

    #[test]
    fn an_exported_video_is_thumbnailed_from_its_first_frame_and_nothing_lands_beside_it() {
        ffmpeg::init().unwrap();
        let root = temp_dir("export-thumbnail");
        let export = root.join("Demo.mp4");
        std::fs::write(
            &export,
            include_bytes!("../../../crates/video-decode/tests/fixtures/h264-no-reordering.mp4"),
        )
        .unwrap();

        let thumbnail = thumbnail_rgba(&export).expect("the first frame is decoded");

        assert!(thumbnail.width() > 0 && thumbnail.height() > 0);
        assert!(thumbnail.width() <= THUMBNAIL_WIDTH || thumbnail.height() <= THUMBNAIL_HEIGHT);
        let beside: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().collect();
        assert_eq!(beside.len(), 1);
        if let Some(cached) = thumbnail_cache_file(&export) {
            std::fs::remove_file(cached).ok();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn screenshot_is_written_with_the_mjpeg_encoder() {
        ffmpeg::init().unwrap();
        let root = temp_dir("mjpeg-screenshot");
        let source = root.join("display.mp4");
        std::fs::write(
            &source,
            include_bytes!("../../../crates/video-decode/tests/fixtures/h264-no-reordering.mp4"),
        )
        .unwrap();
        let output = bundle_thumbnail_path(&root);

        create_screenshot(&source, &output, None).unwrap();

        let frame = first_video_frame(&source).unwrap();
        let written = std::fs::read(&output).unwrap();
        let size = (frame.width(), frame.height());
        assert_eq!(written, encode_mjpeg(&frame, size).unwrap());
        let decoded = image::load_from_memory_with_format(&written, image::ImageFormat::Jpeg);
        assert_eq!(decoded.unwrap().to_rgb8().dimensions(), size);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mjpeg_screenshot_is_at_least_as_close_to_the_screen() {
        ffmpeg::init().unwrap();
        let screen = image::RgbImage::from_fn(640, 360, |x, y| {
            let text = (x / 2 + y / 3) % 7 == 0 && y % 24 < 14;
            match (x / 160, text) {
                (0, _) => image::Rgb([61, 106, 242]),
                (_, true) => image::Rgb([212, 212, 212]),
                (3, false) => image::Rgb([(x - 480) as u8, 53, (y / 2) as u8 + 60]),
                _ => image::Rgb([30, 31, 34]),
            }
        });
        let frame = recorded_frame(&screen);
        let size = screen.dimensions();

        let mjpeg = psnr(&encode_mjpeg(&frame, size).unwrap(), &screen);
        let rgb = psnr(&encode_rgb_jpeg(&frame, size).unwrap(), &screen);

        assert!(mjpeg >= rgb, "mjpeg {mjpeg:.2} dB, rgb {rgb:.2} dB");
    }

    fn median_ms(mut runs: Vec<f64>) -> f64 {
        runs.sort_by(f64::total_cmp);
        runs[runs.len() / 2]
    }

    #[test]
    #[ignore = "needs FRAMEEVER_SCREENSHOT_BENCH_VIDEO"]
    fn benchmark_create_screenshot() {
        ffmpeg::init().unwrap();
        let video = PathBuf::from(std::env::var("FRAMEEVER_SCREENSHOT_BENCH_VIDEO").unwrap());
        let root = temp_dir("bench-screenshot");
        let output = bundle_thumbnail_path(&root);
        let runs: Vec<f64> = (0..11)
            .map(|_| {
                let started = std::time::Instant::now();
                create_screenshot(&video, &output, None).unwrap();
                started.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        let decoded = image::open(&output).unwrap();
        println!(
            "{{\"create_screenshot_median_ms\":{:.1},\"jpeg_bytes\":{},\"size\":\"{}x{}\"}}",
            median_ms(runs),
            std::fs::metadata(&output).unwrap().len(),
            decoded.width(),
            decoded.height()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "needs FRAMEEVER_THUMBNAIL_BENCH_JPEG"]
    fn benchmark_thumbnail_rgba_jpeg() {
        let source = PathBuf::from(std::env::var("FRAMEEVER_THUMBNAIL_BENCH_JPEG").unwrap());
        let cache = thumbnail_cache_file(&source).unwrap();
        let runs: Vec<f64> = (0..11)
            .map(|_| {
                std::fs::remove_file(&cache).ok();
                let started = std::time::Instant::now();
                let thumbnail = thumbnail_rgba(&source).unwrap();
                let elapsed = started.elapsed().as_secs_f64() * 1e3;
                assert!(thumbnail.width() >= THUMBNAIL_WIDTH);
                elapsed
            })
            .collect();
        let thumbnail = thumbnail_rgba(&source).unwrap();
        println!(
            "{{\"thumbnail_rgba_cold_median_ms\":{:.1},\"output\":\"{}x{}\"}}",
            median_ms(runs),
            thumbnail.width(),
            thumbnail.height()
        );
        std::fs::remove_file(&cache).ok();
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "frameever-gpui-library-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn complete_m4s_fragment() -> Vec<u8> {
        let mut fragment = Vec::new();
        for name in [b"moof", b"mdat"] {
            fragment.extend_from_slice(&72u32.to_be_bytes());
            fragment.extend_from_slice(name);
            fragment.extend_from_slice(&[0; 64]);
        }
        fragment
    }

    #[test]
    fn recents_are_newest_first_and_capped_at_nine() {
        let root = temp_dir("cap");
        let recordings = root.join("recordings");
        let screenshots = root.join("screenshots");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&screenshots).unwrap();

        // Twelve recordings, oldest first, so the newest nine are 3..=11.
        for i in 0..12 {
            write_studio_bundle(&recordings, &format!("rec-{i:02}"), 1);
            std::thread::sleep(std::time::Duration::from_millis(6));
        }

        let items = recent_media_in(
            std::slice::from_ref(&recordings),
            std::slice::from_ref(&screenshots),
        );
        assert_eq!(items.len(), RECENT_MEDIA_LIMIT, "capped at the limit");
        assert_eq!(items[0].pretty_name, "rec-11", "newest first");
        assert_eq!(
            items[8].pretty_name, "rec-03",
            "oldest kept is the 9th newest"
        );
        assert!(
            items
                .windows(2)
                .all(|pair| pair[0].sort_time_millis >= pair[1].sort_time_millis),
            "descending by sort time"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn recordings_and_screenshots_merge_into_one_ordering() {
        let root = temp_dir("merge");
        let recordings = root.join("recordings");
        let screenshots = root.join("screenshots");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&screenshots).unwrap();

        write_studio_bundle(&recordings, "old-recording", 1);
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_screenshot_bundle(&screenshots, "middle-screenshot");
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_studio_bundle(&recordings, "new-recording", 3);

        let items = recent_media_in(
            std::slice::from_ref(&recordings),
            std::slice::from_ref(&screenshots),
        );
        let names: Vec<&str> = items.iter().map(|item| item.pretty_name.as_str()).collect();
        assert_eq!(
            names,
            ["new-recording", "middle-screenshot", "old-recording"],
            "one ordering across both kinds"
        );
        assert_eq!(items[0].kind, MediaKind::Studio);
        assert_eq!(
            items[0].clip_count, 3,
            "multi-segment studio meta counts segments"
        );
        assert_eq!(items[1].kind, MediaKind::Screenshot);
        assert!(
            items[1]
                .thumbnail
                .as_ref()
                .is_some_and(|path| path.extension().unwrap() == "png"),
            "a screenshot's own PNG is its thumbnail"
        );
        assert_eq!(items[2].clip_count, 1);
        assert!(
            items[2].thumbnail.is_none(),
            "no display.jpg on disk means the icon fallback, not a broken path"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn an_audio_only_recording_is_listed_as_audio_only() {
        let root = temp_dir("audio-only");
        let bundle = root.join("voice.ever");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("recording-meta.json"),
            r#"{"pretty_name":"voice","segments":[{"display":{"path":"content/segments/segment-0/display.mp4","fps":30},"mic":{"path":"content/segments/segment-0/audio-input.ogg"}}],"audioOnly":true}"#,
        )
        .unwrap();
        write_studio_bundle(&root, "video", 1);

        let items = list_recordings_in(std::slice::from_ref(&root));
        let audio = |name: &str| {
            items
                .iter()
                .find(|item| item.pretty_name == name)
                .unwrap()
                .audio_only
        };
        assert!(audio("voice"));
        assert!(!audio("video"));
        assert!(is_audio_only(&bundle));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_baked_thumbnail_is_found_and_junk_is_skipped() {
        let root = temp_dir("thumb");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();

        let bundle = write_studio_bundle(&recordings, "with-thumb", 1);
        let thumbnail = bundle_thumbnail_path(&bundle);
        std::fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        std::fs::write(&thumbnail, b"jpeg bytes").unwrap();

        // Neither of these has a parseable meta, and neither may appear.
        std::fs::create_dir_all(recordings.join("not-a-recording")).unwrap();
        std::fs::write(recordings.join("loose-file.mp4"), b"").unwrap();

        let items = recent_media_in(
            std::slice::from_ref(&recordings),
            &[root.join("missing-screenshots")],
        );
        assert_eq!(items.len(), 1, "only the bundle with a meta is listed");
        assert_eq!(items[0].thumbnail.as_deref(), Some(thumbnail.as_path()));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn edited_thumbnails_take_precedence_and_change_the_library_revision() {
        let root = temp_dir("edited-thumbnail");
        let bundle = write_studio_bundle(&root, "edited", 1);
        let original = bundle_thumbnail_path(&bundle);
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::write(&original, b"original").unwrap();
        let before = list_recordings_in(std::slice::from_ref(&root)).remove(0);
        let preview = bundle.join("screenshots/preview.jpg");
        std::fs::write(&preview, b"edited preview").unwrap();
        let after = list_recordings_in(std::slice::from_ref(&root)).remove(0);
        assert_eq!(before.thumbnail.as_ref(), Some(&original));
        assert_eq!(after.thumbnail.as_ref(), Some(&preview));
        assert!(after.thumbnail_version.is_some());
        assert_ne!(before, after);
        let recent = recent_media_in(std::slice::from_ref(&root), &[root.join("missing")]);
        assert_eq!(recent[0].thumbnail.as_ref(), Some(&preview));
        assert_eq!(recent[0].thumbnail_version, after.thumbnail_version);
        std::fs::remove_dir_all(root).unwrap();
    }

    // -- The settings page's listing ------------------------------------

    /// A bundle with a hand-written meta, so a test can spell out exactly the
    /// JSON `RecordingMeta` has to survive.
    fn write_bundle(dir: &Path, name: &str, meta: &str) -> PathBuf {
        let bundle = dir.join(format!("{name}.ever"));
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("recording-meta.json"), meta).unwrap();
        bundle
    }

    #[test]
    fn the_library_lists_ever_projects_from_every_known_folder_and_ignores_cap_folders() {
        let root = temp_dir("storage-folders");
        let default = root.join("Videos/FrameEver");
        let custom = root.join("custom");
        let previous = root.join("previous");
        let previous_recordings = previous.join("Recordings");
        for dir in [
            default.join("Recordings"),
            custom.join("Recordings"),
            previous_recordings.clone(),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        write_studio_bundle(&default.join("Recordings"), "Default", 1);
        write_studio_bundle(&custom.join("Recordings"), "Custom", 1);
        write_studio_bundle(&previous_recordings, "Previous", 1);
        for folder in ["Not a project", "Older.cap"] {
            let not_a_project = previous_recordings.join(folder);
            std::fs::create_dir_all(&not_a_project).unwrap();
            std::fs::copy(
                previous_recordings.join("Previous.ever/recording-meta.json"),
                not_a_project.join("recording-meta.json"),
            )
            .unwrap();
        }
        let screenshots = previous.join("Screenshots");
        write_screenshot_bundle(&screenshots, "Shot");
        let older_shot = write_screenshot_bundle(&screenshots, "Older shot");
        std::fs::rename(&older_shot, screenshots.join("Older shot.cap")).unwrap();
        let storage = Storage::new(
            default,
            StorageSettings {
                storage_path: Some(custom),
                previous_storage_paths: vec![previous],
            },
        );

        let mut names: Vec<_> = list_recordings_in(&storage.known_dirs(ProjectKind::Recording))
            .into_iter()
            .map(|item| item.pretty_name)
            .collect();
        names.sort();
        assert_eq!(names, ["Custom", "Default", "Previous"]);
        let shots: Vec<_> = storage
            .known_dirs(ProjectKind::Screenshot)
            .iter()
            .flat_map(|dir| list_screenshots_in(dir))
            .map(|item| item.pretty_name)
            .collect();
        assert_eq!(shots, ["Shot"]);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bounded_recordings_fill_from_valid_bundles_across_directories() {
        let root = temp_dir("bounded-recordings");
        let active = root.join("active");
        let archived = root.join("archived");
        std::fs::create_dir_all(&active).unwrap();
        std::fs::create_dir_all(&archived).unwrap();
        write_studio_bundle(&active, "old-studio", 1);
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_studio_bundle(&archived, "new-studio", 3);
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &active,
            "instant",
            r#"{"pretty_name":"Instant","fps":30,"sample_rate":48000}"#,
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        std::fs::create_dir_all(archived.join("missing-meta")).unwrap();
        write_bundle(&active, "corrupt-meta", "{ not json ");
        std::fs::write(archived.join("loose.mp4"), b"").unwrap();
        let dirs = [active, archived, root.join("missing-directory")];

        let full = list_recordings_in(&dirs);
        let bounded: Vec<_> = recording_items_in(&dirs).take(2).collect();
        assert_eq!(bounded, full[..2]);
        assert_eq!(bounded[0].pretty_name, "Instant");
        assert_eq!(bounded[1].pretty_name, "new-studio");
        assert_eq!(bounded[1].clip_count, 3);
        assert!(recording_items_in(&dirs).take(0).next().is_none());
        assert_eq!(recording_items_in(&dirs).take(20).collect::<Vec<_>>(), full);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "manual filesystem benchmark; set FRAMEEVER_GPUI_LIBRARY_BENCH_DIR and FRAMEEVER_GPUI_LIBRARY_BENCH_MODE"]
    fn recording_scan_benchmark() {
        fn eager_scan(dirs: &[PathBuf]) -> Vec<RecordingItem> {
            let mut out = Vec::new();
            for dir in dirs {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    let Ok(meta) = RecordingMeta::load_for_project(&path) else {
                        continue;
                    };
                    let sort_time_millis = media_sort_time_millis(&path);
                    out.push(recording_item(path, meta, sort_time_millis));
                }
            }
            out.sort_by(|a, b| b.sort_time_millis.total_cmp(&a.sort_time_millis));
            out
        }

        let dirs = [PathBuf::from(
            std::env::var("FRAMEEVER_GPUI_LIBRARY_BENCH_DIR")
                .expect("Set the benchmark library directory"),
        )];
        let eager = match std::env::var("FRAMEEVER_GPUI_LIBRARY_BENCH_MODE").as_deref() {
            Ok("eager") => true,
            Ok("bounded") => false,
            _ => panic!("FRAMEEVER_GPUI_LIBRARY_BENCH_MODE must be eager or bounded"),
        };
        let limit = std::env::var("FRAMEEVER_GPUI_LIBRARY_BENCH_LIMIT")
            .unwrap_or_else(|_| RECENT_MEDIA_LIMIT.to_string())
            .parse::<usize>()
            .expect("The benchmark limit must be an integer");
        let scan = || {
            if eager {
                let mut items = eager_scan(&dirs);
                items.truncate(limit);
                return items;
            }
            recording_items_in(&dirs).take(limit).collect()
        };
        let mut expected = eager_scan(&dirs);
        expected.truncate(limit);
        assert_eq!(
            recording_items_in(&dirs).take(limit).collect::<Vec<_>>(),
            expected
        );

        for _ in 0..3 {
            drop(std::hint::black_box(scan()));
        }
        let mut samples = Vec::new();
        for _ in 0..15 {
            let started = std::time::Instant::now();
            let items = std::hint::black_box(scan());
            samples.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(items, expected);
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "{}",
            serde_json::json!({
                "mode": if eager { "eager" } else { "bounded" },
                "limit": limit,
                "items": expected.len(),
                "samples": samples.len(),
                "median_ms": samples[samples.len() / 2],
                "p95_ms": samples[(samples.len() * 95).div_ceil(100) - 1],
            })
        );
    }

    /// `RecordingMetaWithMetadata::new`: the mode, the clip count and the
    /// status for each shape of meta the two recorders write.
    #[test]
    fn every_meta_shape_derives_its_mode_status_and_clip_count() {
        let root = temp_dir("listing");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();

        let segment = r#"{"display":{"path":"content/segments/segment-0/display.mp4","fps":30}}"#;
        // Oldest first, so the sort assertion below has something to do.
        write_bundle(
            &recordings,
            "studio-multi",
            &format!(
                r#"{{"pretty_name":"Studio multi","segments":[{segment},{segment},{segment}]}}"#
            ),
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "studio-single",
            r#"{"pretty_name":"Studio single","display":{"path":"content/display.mp4","fps":30}}"#,
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "studio-failed",
            &format!(
                r#"{{"pretty_name":"Studio failed","segments":[{segment}],"status":{{"status":"Failed","error":"encoder died"}}}}"#
            ),
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "studio-remux",
            &format!(
                r#"{{"pretty_name":"Studio remux","segments":[{segment}],"status":{{"status":"NeedsRemux"}}}}"#
            ),
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "instant-complete",
            r#"{"pretty_name":"Instant complete","fps":30,"sample_rate":48000}"#,
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "instant-progress",
            r#"{"pretty_name":"Instant in progress","recording":true}"#,
        );
        std::thread::sleep(std::time::Duration::from_millis(6));
        write_bundle(
            &recordings,
            "instant-failed",
            r#"{"pretty_name":"Instant failed","error":"encoder died"}"#,
        );
        // Corrupt bundles are skipped in silence, exactly as `if let Ok` does.
        std::fs::create_dir_all(recordings.join("empty-dir")).unwrap();
        write_bundle(&recordings, "unparseable", "{ not json ");
        std::fs::write(recordings.join("loose-file.mp4"), b"").unwrap();

        let items = list_recordings_in(std::slice::from_ref(&recordings));
        let names: Vec<&str> = items.iter().map(|item| item.pretty_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Instant failed",
                "Instant in progress",
                "Instant complete",
                "Studio remux",
                "Studio failed",
                "Studio single",
                "Studio multi",
            ],
            "newest first, and only the seven parseable bundles"
        );

        let by_name = |name: &str| {
            items
                .iter()
                .find(|item| item.pretty_name == name)
                .unwrap_or_else(|| panic!("{name} missing"))
        };

        let multi = by_name("Studio multi");
        assert_eq!(multi.mode, RecordingMode::Studio);
        assert_eq!(multi.clip_count, 3, "one clip per segment");
        assert_eq!(
            multi.status,
            RecordingStatus::Complete,
            "a MultipleSegments meta with no status key is Complete"
        );
        assert!(
            multi.opens_editor(None),
            "studio + Complete is the clickable row"
        );
        assert!(!multi.is_active());

        let single = by_name("Studio single");
        assert_eq!(single.mode, RecordingMode::Studio);
        assert_eq!(single.clip_count, 1);
        assert_eq!(single.status, RecordingStatus::Complete);

        let failed = by_name("Studio failed");
        assert_eq!(
            failed.status,
            RecordingStatus::Failed {
                error: "encoder died".to_string()
            }
        );
        assert_eq!(failed.status.error(), Some("encoder died"));
        assert!(
            failed.opens_editor(None),
            "a failed studio row opens the editor, which recovers it first"
        );
        assert!(!failed.is_active(), "Failed does not keep the poll running");

        let remux = by_name("Studio remux");
        assert_eq!(remux.status, RecordingStatus::NeedsRemux);
        assert!(remux.opens_editor(None));
        assert!(
            !remux.is_active(),
            "deferred finalization does not keep polling"
        );

        let complete = by_name("Instant complete");
        assert_eq!(complete.mode, RecordingMode::Instant);
        assert_eq!(complete.clip_count, 1, "an instant recording is one clip");
        assert_eq!(complete.status, RecordingStatus::Complete);
        assert!(
            !complete.opens_editor(None),
            "instant rows never open the editor, complete or not"
        );

        let progress = by_name("Instant in progress");
        assert_eq!(progress.status, RecordingStatus::InProgress);
        assert!(progress.is_active());

        assert_eq!(
            by_name("Instant failed").status,
            RecordingStatus::Failed {
                error: "encoder died".to_string()
            }
        );

        std::fs::remove_dir_all(&root).ok();
    }

    fn write_incomplete_bundle(
        recordings: &Path,
        name: &str,
        pretty_name: &str,
        status: &str,
        fragments: bool,
    ) -> PathBuf {
        let bundle = write_bundle(
            recordings,
            name,
            &format!(
                r#"{{"pretty_name":"{pretty_name}","segments":[],"status":{{"status":"{status}"}}}}"#
            ),
        );
        if fragments {
            let display = bundle.join("content/segments/segment-0/display");
            let fragment = complete_m4s_fragment();
            std::fs::create_dir_all(&display).unwrap();
            std::fs::write(display.join("init.mp4"), vec![0u8; 128]).unwrap();
            std::fs::write(display.join("segment_001.m4s"), &fragment).unwrap();
            std::fs::write(
                display.join("manifest.json"),
                serde_json::to_vec(&serde_json::json!({
                    "version": 5,
                    "type": "m4s_segments",
                    "init_segment": "init.mp4",
                    "segments": [{
                        "path": "segment_001.m4s",
                        "is_complete": true,
                        "file_size": fragment.len()
                    }]
                }))
                .unwrap(),
            )
            .unwrap();
        }
        bundle
    }

    #[test]
    fn recovery_scan_preserves_active_terminal_legacy_and_unrecoverable_recordings() {
        let _ = ffmpeg::init();
        let root = temp_dir("recovery-scan");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let eligible = write_incomplete_bundle(
            &recordings,
            "eligible",
            "FrameEver 2026-01-02 at 10.00.00",
            "InProgress",
            true,
        );
        let active = write_incomplete_bundle(
            &recordings,
            "active",
            "Cap 2026-01-03 at 10.00.00",
            "InProgress",
            true,
        );
        let remux = write_incomplete_bundle(
            &recordings,
            "remux",
            "FrameEver 2026-01-04 at 10.00.00",
            "NeedsRemux",
            true,
        );
        write_incomplete_bundle(
            &recordings,
            "legacy",
            "FrameEver 2025-12-31 at 10.00.00",
            "InProgress",
            true,
        );
        write_incomplete_bundle(
            &recordings,
            "terminal",
            "FrameEver 2026-01-05 at 10.00.00",
            "Complete",
            true,
        );
        let corrupt = write_incomplete_bundle(
            &recordings,
            "unrecoverable",
            "FrameEver 2026-01-06 at 10.00.00",
            "InProgress",
            false,
        );
        let corrupt_before = std::fs::read(corrupt.join("recording-meta.json")).unwrap();

        let found = find_incomplete_recordings_in(
            std::slice::from_ref(&recordings),
            Some(active.as_path()),
        );

        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|item| item.project_path == eligible));
        assert!(found.iter().any(|item| item.project_path == remux));
        assert!(found.iter().all(|item| item.segment_count == 1));
        assert_eq!(
            std::fs::read(corrupt.join("recording-meta.json")).unwrap(),
            corrupt_before
        );
        assert!(active.exists());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bounded_screenshots_fill_from_valid_bundles_across_directories() {
        let root = temp_dir("bounded-screenshots");
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        write_screenshot_bundle(&first, "oldest");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_screenshot_bundle(&second, "middle");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_bundle(&first, "corrupt-meta", "{ not json ");
        std::fs::write(first.join("corrupt-meta.ever/shot.png"), b"png").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_screenshot_bundle(&second, "newest");
        std::fs::create_dir_all(first.join("no-png.ever")).unwrap();
        let dirs = [first, second, root.join("missing-directory")];

        let full: Vec<_> = dirs
            .iter()
            .flat_map(|dir| list_screenshots_in(dir))
            .collect();
        assert_eq!(full.len(), 3);
        let bounded: Vec<_> = screenshot_items_in(&dirs).take(2).collect();
        assert_eq!(bounded[0].pretty_name, "newest");
        assert_eq!(bounded[1].pretty_name, "middle");
        assert!(screenshot_items_in(&dirs).take(0).next().is_none());
        assert_eq!(screenshot_items_in(&dirs).take(20).count(), 3);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_lists_the_newest_incomplete_recording_first() {
        let _ = ffmpeg::init();
        let root = temp_dir("recovery-order");
        std::fs::create_dir_all(&root).unwrap();
        for name in ["older", "newer"] {
            write_incomplete_bundle(
                &root,
                name,
                "FrameEver 2026-02-02 at 10.00.00",
                "InProgress",
                true,
            );
            write_studio_bundle(&root, &format!("complete-{name}"), 1);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        let found = find_incomplete_recordings_in(std::slice::from_ref(&root), None);

        let names: Vec<_> = found
            .iter()
            .map(|item| {
                item.project_path
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(names, ["newer.ever", "older.ever"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn write_benchmark_library(
        root: &Path,
        recordings: usize,
        screenshots: usize,
    ) -> (PathBuf, PathBuf) {
        let recordings_dir = root.join("recordings");
        let screenshots_dir = root.join("screenshots");
        std::fs::create_dir_all(&recordings_dir).unwrap();
        std::fs::create_dir_all(&screenshots_dir).unwrap();
        for index in 0..recordings {
            let name = format!("rec-{index:04}");
            let pretty = format!("FrameEver 2026-03-{:02} at 10.00.00", index % 28 + 1);
            let bundle = if index % 3 == 0 {
                let bundle = write_bundle(
                    &recordings_dir,
                    &name,
                    &format!(r#"{{"pretty_name":"{pretty}","fps":30,"sample_rate":48000}}"#),
                );
                let output = instant_output_path(&bundle);
                std::fs::create_dir_all(output.parent().unwrap()).unwrap();
                std::fs::write(output, vec![0u8; 4096]).unwrap();
                bundle
            } else {
                let bundle = write_studio_bundle(&recordings_dir, &name, 3);
                for segment in 0..3 {
                    let display = bundle.join(format!("content/segments/segment-{segment}"));
                    std::fs::create_dir_all(&display).unwrap();
                    std::fs::write(display.join("display.mp4"), vec![0u8; 4096]).unwrap();
                }
                bundle
            };
            let thumbnail = bundle_thumbnail_path(&bundle);
            std::fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
            std::fs::write(thumbnail, vec![0u8; 2048]).unwrap();
        }
        for index in 0..5 {
            write_incomplete_bundle(
                &recordings_dir,
                &format!("incomplete-{index}"),
                "FrameEver 2026-04-01 at 10.00.00",
                "InProgress",
                true,
            );
        }
        for index in 0..screenshots {
            let bundle = write_screenshot_bundle(&screenshots_dir, &format!("shot-{index:04}"));
            std::fs::write(bundle.join("shot.png"), vec![0u8; 8192]).unwrap();
        }
        (recordings_dir, screenshots_dir)
    }

    fn benchmark_median_ms(mut scan: impl FnMut()) -> f64 {
        for _ in 0..3 {
            scan();
        }
        let mut samples: Vec<f64> = (0..15)
            .map(|_| {
                let started = std::time::Instant::now();
                scan();
                started.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    }

    fn benchmark_library_size(variable: &str, default: usize) -> usize {
        std::env::var(variable)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    #[test]
    #[ignore = "manual benchmark; generates its own library, FRAMEEVER_GPUI_LIBRARY_BENCH_SCREENSHOTS sets the size"]
    fn screenshot_recents_benchmark() {
        let _ = ffmpeg::init();
        let root = temp_dir("bench-screenshot-recents");
        let count = benchmark_library_size("FRAMEEVER_GPUI_LIBRARY_BENCH_SCREENSHOTS", 1000);
        let (recordings, screenshots) = write_benchmark_library(&root, 0, count);
        let median = benchmark_median_ms(|| {
            let items = recent_media_in(
                std::slice::from_ref(&recordings),
                std::slice::from_ref(&screenshots),
            );
            assert_eq!(items.len(), RECENT_MEDIA_LIMIT);
        });
        println!(
            "{}",
            serde_json::json!({"screenshots": count, "recents_median_ms": median})
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    #[ignore = "manual benchmark; generates its own library, FRAMEEVER_GPUI_LIBRARY_BENCH_RECORDINGS sets the size"]
    fn recovery_scan_benchmark() {
        let _ = ffmpeg::init();
        let root = temp_dir("bench-recovery-scan");
        let count = benchmark_library_size("FRAMEEVER_GPUI_LIBRARY_BENCH_RECORDINGS", 1000);
        let (recordings, _) = write_benchmark_library(&root, count, 0);
        let median = benchmark_median_ms(|| {
            let found = find_incomplete_recordings_in(std::slice::from_ref(&recordings), None);
            assert_eq!(found.len(), 5);
        });
        println!(
            "{}",
            serde_json::json!({"recordings": count, "recovery_median_ms": median})
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn recovery_scan_offers_failed_studio_recordings_that_kept_their_media() {
        let _ = ffmpeg::init();
        let root = temp_dir("recovery-failed-scan");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let failed_meta = r#"{"pretty_name":"FrameEver 2026-11-03 at 15.51.00","segments":[],"status":{"status":"Failed","error":"stop_pipeline: display: Task capture-video failed: Capture setup cancelled"}}"#;
        let failed = write_incomplete_bundle(
            &recordings,
            "failed",
            "FrameEver 2026-11-03 at 15.51.00",
            "InProgress",
            true,
        );
        std::fs::write(failed.join("recording-meta.json"), failed_meta).unwrap();
        let empty = write_incomplete_bundle(
            &recordings,
            "failed-empty",
            "FrameEver 2026-11-03 at 15.52.00",
            "InProgress",
            false,
        );
        std::fs::write(empty.join("recording-meta.json"), failed_meta).unwrap();

        let found = find_incomplete_recordings_in(std::slice::from_ref(&recordings), None);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].project_path, failed);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_full_disk_inside_a_track_rebuild_gets_the_free_space_advice() {
        use frameever_enc_ffmpeg::remux::RemuxError;
        use frameever_recording::recovery::RecoveryError;
        let path = Path::new("/recordings/FrameEver 2026-11-03 at 15.51.00.ever");
        let full = || std::io::Error::from(std::io::ErrorKind::StorageFull);
        for error in [
            RecoveryError::Io(full()),
            RecoveryError::VideoConcat(RemuxError::Io(full())),
            RecoveryError::AudioConcat(RemuxError::Io(full())),
            RecoveryError::MediaMerge(RemuxError::Io(full())),
        ] {
            let message = recovery_failure_message(&error, path);
            assert!(message.contains("the disk is full"), "{message}");
        }
        let message =
            recovery_failure_message(&RecoveryError::VideoConcat(RemuxError::NoFragments), path);
        assert!(
            message.starts_with("Couldn't rebuild this recording"),
            "{message}"
        );
    }

    #[test]
    fn a_full_disk_reported_by_windows_or_ffmpeg_gets_the_free_space_advice() {
        use frameever_enc_ffmpeg::remux::RemuxError;
        use frameever_recording::recovery::RecoveryError;
        let path = Path::new("/recordings/FrameEver 2026-11-03 at 15.51.00.ever");
        let mut errors = vec![
            RecoveryError::VideoConcat(RemuxError::Ffmpeg(ffmpeg::Error::Other {
                errno: ffmpeg::error::ENOSPC,
            })),
            RecoveryError::UnplayableVideo("There is not enough space on the disk.".into()),
            RecoveryError::RequiredTrackFailure(
                "display: There is not enough space on the disk. (os error 112)".into(),
            ),
        ];
        if cfg!(windows) {
            errors.push(RecoveryError::Io(std::io::Error::from_raw_os_error(112)));
            errors.push(RecoveryError::MediaMerge(RemuxError::Io(
                std::io::Error::from_raw_os_error(39),
            )));
        }
        for error in errors {
            let message = recovery_failure_message(&error, path);
            assert!(message.contains("the disk is full"), "{error}: {message}");
        }
    }

    #[test]
    fn opening_stops_when_an_interrupted_recovery_cannot_be_settled() {
        let root = temp_dir("recovery-unsettled");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let project = write_incomplete_bundle(
            &recordings,
            "unsettled",
            "FrameEver 2026-11-03 at 11.00.00",
            "Complete",
            true,
        );
        std::fs::write(project.join(".recovery.lock"), b"not a lock").unwrap();

        let error = recover_interrupted_for_editing_in(
            std::slice::from_ref(&recordings),
            &project,
            None,
            |_| true,
        )
        .unwrap_err();

        assert!(error.contains("Nothing was deleted"), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn opening_an_interrupted_recording_recovers_it_or_explains_what_is_kept() {
        let _ = ffmpeg::init();
        let root = temp_dir("recovery-for-editing");
        let recordings = root.join("recordings");
        let outside = root.join("elsewhere");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let dirs = std::slice::from_ref(&recordings);

        let complete = write_incomplete_bundle(
            &recordings,
            "complete",
            "FrameEver 2026-11-03 at 10.00.00",
            "Complete",
            true,
        );
        assert_eq!(
            recover_interrupted_for_editing_in(dirs, &complete, None, |_| false),
            Ok(false)
        );

        let live = write_incomplete_bundle(
            &recordings,
            "live",
            "FrameEver 2026-11-03 at 10.01.00",
            "InProgress",
            true,
        );
        let live_before = std::fs::read(live.join("recording-meta.json")).unwrap();
        assert_eq!(
            recover_interrupted_for_editing_in(dirs, &live, Some(&live), |_| false),
            Ok(false)
        );
        assert_eq!(
            std::fs::read(live.join("recording-meta.json")).unwrap(),
            live_before
        );

        let foreign = write_incomplete_bundle(
            &outside,
            "foreign",
            "FrameEver 2026-11-03 at 10.02.00",
            "InProgress",
            true,
        );
        assert_eq!(
            recover_interrupted_for_editing_in(dirs, &foreign, None, |_| false),
            Ok(false)
        );

        let empty = write_incomplete_bundle(
            &recordings,
            "empty",
            "FrameEver 2026-11-03 at 10.03.00",
            "InProgress",
            false,
        );
        let error = recover_interrupted_for_editing_in(dirs, &empty, None, |_| false).unwrap_err();
        assert!(error.contains("No video was saved"), "{error}");
        assert!(error.contains(&empty.display().to_string()), "{error}");

        let damaged = write_incomplete_bundle(
            &recordings,
            "damaged",
            "FrameEver 2026-11-03 at 10.04.00",
            "InProgress",
            true,
        );
        let fragment = damaged.join("content/segments/segment-0/display/segment_001.m4s");
        let fragment_before = std::fs::read(&fragment).unwrap();
        let error =
            recover_interrupted_for_editing_in(dirs, &damaged, None, |_| false).unwrap_err();
        assert!(error.contains("Nothing was deleted"), "{error}");
        assert_eq!(std::fs::read(&fragment).unwrap(), fragment_before);

        #[cfg(unix)]
        {
            let linked = root.join("linked-recordings");
            std::os::unix::fs::symlink(&recordings, &linked).unwrap();
            let error = recover_interrupted_for_editing_in(
                std::slice::from_ref(&linked),
                &damaged.canonicalize().unwrap(),
                None,
                |_| false,
            )
            .unwrap_err();
            assert!(
                error.contains("Nothing was deleted"),
                "an editor path in canonical form still reaches recovery: {error}"
            );
        }

        std::fs::remove_dir_all(root).unwrap();
    }

    fn bundle_files(bundle: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut pending = vec![bundle.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path
                    .file_name()
                    .is_some_and(|name| name != ".recovery.lock")
                {
                    let bytes = std::fs::read(&path).unwrap();
                    files.insert(path.strip_prefix(bundle).unwrap().to_path_buf(), bytes);
                }
            }
        }
        files
    }

    fn needs_remux_bundle(recordings: &Path, name: &str) -> PathBuf {
        let bundle = write_bundle(
            recordings,
            name,
            r#"{"pretty_name":"FrameEver 2026-11-10 at 09.00.00","segments":[{"display":{"path":"content/segments/segment-0/display","fps":30}}],"status":{"status":"NeedsRemux"}}"#,
        );
        let display = bundle.join("content/segments/segment-0/display");
        std::fs::create_dir_all(&display).unwrap();
        std::fs::write(display.join("init.mp4"), vec![0u8; 128]).unwrap();
        for index in 1..=3 {
            std::fs::write(
                display.join(format!("segment_{index:03}.m4s")),
                complete_m4s_fragment(),
            )
            .unwrap();
        }
        bundle
    }

    #[test]
    fn a_recording_that_still_needs_its_remux_opens_without_recovery() {
        let root = temp_dir("needs-remux-open");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let dirs = std::slice::from_ref(&recordings);
        let bundle = needs_remux_bundle(&recordings, "Recording - Copy (2)");
        let before = bundle_files(&bundle);

        let mut asked = None;
        let opened = recover_interrupted_for_editing_in(dirs, &bundle, None, |path| {
            asked = Some(path.to_path_buf());
            true
        });
        assert_eq!(opened, Ok(false));
        assert_eq!(asked.as_deref(), Some(bundle.as_path()));
        assert_eq!(bundle_files(&bundle), before, "nothing was rewritten");

        let error = recover_interrupted_for_editing_in(dirs, &bundle, None, |_| false).unwrap_err();
        assert!(error.contains("Nothing was deleted"), "{error}");
        assert_eq!(bundle_files(&bundle), before);
        assert!(
            std::fs::read_dir(&bundle)
                .unwrap()
                .flatten()
                .all(|entry| !entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".recovery-")),
            "a failed recovery leaves no copy behind"
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recording_whose_muxer_restarted_goes_through_recovery_instead_of_opening_part_of_it() {
        let root = temp_dir("needs-remux-restarted");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let dirs = std::slice::from_ref(&recordings);
        let bundle = needs_remux_bundle(&recordings, "restarted");
        let respawn = bundle.join("content/segments/segment-0/display/respawn-1");
        std::fs::create_dir_all(&respawn).unwrap();
        std::fs::write(respawn.join("init.mp4"), vec![0u8; 128]).unwrap();
        std::fs::write(respawn.join("segment_001.m4s"), complete_m4s_fragment()).unwrap();
        let before = bundle_files(&bundle);

        let error = recover_interrupted_for_editing_in(dirs, &bundle, None, |_| {
            panic!("a restarted recording must not open from its first muxer alone")
        })
        .unwrap_err();
        assert!(error.contains("Nothing was deleted"), "{error}");
        assert_eq!(bundle_files(&bundle), before);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recording_an_older_build_left_without_its_media_is_restored_when_opened() {
        let root = temp_dir("stranded-open");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let dirs = std::slice::from_ref(&recordings);
        let bundle = needs_remux_bundle(&recordings, "stranded");
        let before = bundle_files(&bundle);

        let workspace = bundle.join(".recovery-5f0b7c1e-2d4a-4c8e-9a61-3b7d2e9f4c10");
        std::fs::create_dir_all(workspace.join("staged/content")).unwrap();
        std::fs::rename(
            bundle.join("content/segments"),
            workspace.join("original-segments"),
        )
        .unwrap();
        std::fs::copy(
            bundle.join("recording-meta.json"),
            workspace.join("original-recording-meta.json"),
        )
        .unwrap();
        let rebuilt = bundle.join("content/segments/segment-0");
        std::fs::create_dir_all(rebuilt.join("display")).unwrap();
        std::fs::write(rebuilt.join("display.mp4"), b"rebuilt output").unwrap();

        let opened = recover_interrupted_for_editing_in(dirs, &bundle, None, |path| {
            path.join("content/segments/segment-0/display/segment_003.m4s")
                .is_file()
        });
        assert_eq!(opened, Ok(false), "the editor opens the restored fragments");
        let after = bundle_files(&bundle);
        for (path, bytes) in &before {
            assert_eq!(after.get(path), Some(bytes), "{path:?}");
        }
        assert_eq!(
            std::fs::read(workspace.join("displaced-segments/segment-0/display.mp4")).unwrap(),
            b"rebuilt output",
            "nothing is deleted"
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_instant_recordings_are_recoverable_but_active_recordings_are_excluded() {
        for recording in [false, true] {
            let root = temp_dir("instant-storage-recovery");
            let metadata = serde_json::json!({
                "pretty_name": "Custom instant recording",
                "recording": recording,
            })
            .to_string();
            let bundle = write_bundle(&root, "deferred-instant", &metadata);
            let display = bundle.join("content/display");
            std::fs::create_dir_all(&display).unwrap();
            std::fs::write(display.join("init.mp4"), [0; 8]).unwrap();
            let fragment = complete_m4s_fragment();
            std::fs::write(display.join("segment_001.m4s"), &fragment).unwrap();
            std::fs::write(
                display.join("segment_002.m4s"),
                &fragment[..fragment.len() - 1],
            )
            .unwrap();
            let items = list_recordings_in(std::slice::from_ref(&root));
            if !recording {
                assert_eq!(items[0].status, RecordingStatus::NeedsRemux);
                assert!(!items[0].is_active());
            }
            let recoverable = find_incomplete_recordings_in(std::slice::from_ref(&root), None);
            assert_eq!(recoverable.len(), 1);
            assert_eq!(recoverable[0].project_path, bundle);
            assert_eq!(recoverable[0].segment_count, 1);
            assert!(
                find_incomplete_recordings_in(std::slice::from_ref(&root), Some(&bundle))
                    .is_empty()
            );
            assert!(display.join("segment_001.m4s").is_file());
            assert!(display.join("segment_002.m4s").is_file());
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn a_recording_still_saving_is_not_offered_for_recovery() {
        let root = temp_dir("still-saving-recovery");
        let metadata = serde_json::json!({
            "pretty_name": "Custom instant recording",
            "recording": false,
        })
        .to_string();
        let bundle = write_bundle(&root, "still-saving", &metadata);
        let display = bundle.join("content/display");
        std::fs::create_dir_all(&display).unwrap();
        std::fs::write(display.join("init.mp4"), [0; 8]).unwrap();
        std::fs::write(display.join("segment_001.m4s"), complete_m4s_fragment()).unwrap();

        let saving = saving::Saving::begin(&bundle);
        assert!(find_incomplete_recordings_in(std::slice::from_ref(&root), None).is_empty());
        drop(saving);
        assert_eq!(
            find_incomplete_recordings_in(std::slice::from_ref(&root), None).len(),
            1
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recording_held_by_another_process_is_not_offered_recovered_or_renamed_until_it_ends() {
        let root = temp_dir("recording-elsewhere");
        let metadata = serde_json::json!({
            "pretty_name": "Custom instant recording",
            "recording": false,
        })
        .to_string();
        let bundle = write_bundle(&root, "recording-elsewhere", &metadata);
        let display = bundle.join("content/display");
        std::fs::create_dir_all(&display).unwrap();
        std::fs::write(display.join("init.mp4"), [0; 8]).unwrap();
        std::fs::write(display.join("segment_001.m4s"), complete_m4s_fragment()).unwrap();
        let dirs = std::slice::from_ref(&root);

        let recorder = recorded_elsewhere::record_in_another_process(&bundle);
        assert!(find_incomplete_recordings_in(dirs, None).is_empty());
        assert_eq!(
            recover_incomplete_recording_in(dirs, &bundle),
            Err(still_recording_message())
        );
        assert!(rename_project(&bundle, "Launch take 2").is_err());
        assert!(display.join("segment_001.m4s").is_file());
        assert!(!bundle.join("content/output.mp4").exists());

        drop(recorder);
        assert_eq!(find_incomplete_recordings_in(dirs, None).len(), 1);
        assert_eq!(
            rename_project(&bundle, "Launch take 2").as_deref(),
            Ok("Launch take 2")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interrupted_instant_recordings_with_only_partial_fragments_are_not_recoverable() {
        let root = temp_dir("instant-partial-recovery");
        let metadata = serde_json::json!({
            "pretty_name": "Custom instant recording",
            "recording": false,
        })
        .to_string();
        let bundle = write_bundle(&root, "deferred-instant", &metadata);
        let display = bundle.join("content/display");
        std::fs::create_dir_all(&display).unwrap();
        std::fs::write(display.join("init.mp4"), [0; 8]).unwrap();
        let fragment = complete_m4s_fragment();
        std::fs::write(
            display.join("segment_001.m4s"),
            &fragment[..fragment.len() - 1],
        )
        .unwrap();

        let recoverable = find_incomplete_recordings_in(std::slice::from_ref(&root), None);

        assert!(recoverable.is_empty());
        assert!(display.join("segment_001.m4s").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_rejects_paths_outside_the_recording_library() {
        let root = temp_dir("recovery-path");
        let recordings = root.join("recordings");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();

        let result = recover_incomplete_recording_in(std::slice::from_ref(&recordings), &elsewhere);

        assert_eq!(
            result,
            Err("Path is not inside a recordings directory".to_string())
        );
        assert!(elsewhere.is_dir());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn instant_recovery_preserves_live_recording_while_its_project_lock_is_held() {
        fn snapshot(directory: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
            let mut entries = std::collections::BTreeMap::new();
            let mut pending = vec![directory.to_path_buf()];
            while let Some(parent) = pending.pop() {
                for entry in std::fs::read_dir(parent).unwrap() {
                    let entry = entry.unwrap();
                    let path = entry.path();
                    let relative = path.strip_prefix(directory).unwrap().to_path_buf();
                    if entry.file_type().unwrap().is_dir() {
                        assert!(entries.insert(relative, None).is_none());
                        pending.push(path);
                    } else {
                        assert!(
                            entries
                                .insert(relative, Some(std::fs::read(path).unwrap()))
                                .is_none()
                        );
                    }
                }
            }
            entries
        }

        let root = temp_dir("instant-recovery-owned");
        let recordings = root.join("recordings");
        let metadata = serde_json::json!({
            "pretty_name": "Live instant recording",
            "recording": true,
        })
        .to_string();
        let bundle = write_bundle(&recordings, "live-instant", &metadata);
        for (relative, contents) in [
            (
                "content/display/init.mp4",
                b"unfinished video init".as_slice(),
            ),
            (
                "content/display/segment_001.m4s",
                b"unfinished video fragment",
            ),
            (
                "content/audio/segment_001.m4s",
                b"unfinished audio fragment",
            ),
            ("content/output.mp4", b"existing partial output"),
        ] {
            let path = bundle.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let before = snapshot(&bundle);
        let owner = ProjectLock::acquire(&bundle).unwrap();

        let result = recover_incomplete_recording_in(std::slice::from_ref(&recordings), &bundle);

        assert_eq!(
            result,
            Err("Could not lock the instant recording for recovery: Another process has this recording open".to_string())
        );
        assert_eq!(snapshot(&bundle), before);
        assert!(matches!(
            RecordingMeta::load_for_project(&bundle).unwrap().inner,
            RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true })
        ));

        drop(owner);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recovery_restores_interrupted_real_recording_when_fixture_is_provided() {
        let Ok(source) = std::env::var("FRAMEEVER_GPUI_RECOVERY_FIXTURE") else {
            return;
        };
        let _ = ffmpeg::init();
        let source = PathBuf::from(source);
        let root = temp_dir("recovery-real");
        let recordings = root.join("recordings");
        let copy = recordings.join("interrupted.ever");
        std::fs::create_dir_all(&copy).unwrap();

        let mut pending = vec![(source, copy.clone())];
        while let Some((from, to)) = pending.pop() {
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let destination = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    std::fs::create_dir_all(&destination).unwrap();
                    pending.push((entry.path(), destination));
                } else {
                    std::fs::copy(entry.path(), destination).unwrap();
                }
            }
        }

        let mut interrupted = RecordingMeta::load_for_project(&copy).unwrap();
        if matches!(interrupted.inner, RecordingMetaInner::Instant(_)) {
            interrupted.inner =
                RecordingMetaInner::Instant(InstantRecordingMeta::InProgress { recording: true });
            interrupted.save_for_project().unwrap();
        }

        let dirs = std::slice::from_ref(&recordings);
        let found = find_incomplete_recordings_in(dirs, None);
        assert_eq!(found.len(), 1);
        assert!(found[0].segment_count > 0);

        let recovered = recover_incomplete_recording_in(dirs, &copy).unwrap();
        let meta = RecordingMeta::load_for_project(&recovered).unwrap();

        match &meta.inner {
            RecordingMetaInner::Studio(studio) => {
                assert!(matches!(studio.status(), StudioRecordingStatus::Complete));
                assert!(
                    recovered
                        .join("content/segments/segment-0/display.mp4")
                        .is_file()
                );
                assert!(recovered.join("project-config.json").is_file());
            }
            RecordingMetaInner::Instant(InstantRecordingMeta::Complete { fps, sample_rate }) => {
                assert_eq!(*fps, 30);
                assert_eq!(*sample_rate, Some(48_000));
                let output = recovered.join("content/output.mp4");
                assert!(output.is_file());
                assert!(ffmpeg::format::input(&output).unwrap().duration() >= 2_900_000);
                assert!(recovered.join("content/display/segment_001.m4s").is_file());
                assert!(recovered.join("content/audio/segment_001.m4s").is_file());
                let status = std::process::Command::new("ffmpeg")
                    .args(["-v", "error", "-xerror", "-i"])
                    .arg(output)
                    .args(["-f", "null", "-"])
                    .status()
                    .unwrap();
                assert!(status.success());
            }
            _ => panic!("Recovery left incomplete metadata"),
        }
        assert!(bundle_thumbnail_path(&recovered).is_file());
        assert!(find_incomplete_recordings_in(dirs, None).is_empty());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_row_follows_its_project_and_never_its_position() {
        let first = Path::new("recordings/same-name.ever");
        let second = Path::new("archive/same-name.ever");
        assert_eq!(row_id(first), row_id(first));
        assert_ne!(row_id(first), row_id(second));
    }

    #[cfg(windows)]
    #[test]
    fn shell_paths_lose_the_verbatim_prefix() {
        assert_eq!(
            dunce::simplified(Path::new(r"\\?\C:\Videos\FrameEver")),
            Path::new(r"C:\Videos\FrameEver")
        );
    }

    #[test]
    fn a_screenshot_project_is_told_from_a_recording() {
        let root = tempfile::tempdir().unwrap();
        let screenshot = root.path().join("Shot.ever");
        std::fs::create_dir_all(&screenshot).unwrap();
        std::fs::write(screenshot.join("original.png"), b"png").unwrap();
        let recording = root.path().join("Take.ever");
        std::fs::create_dir_all(recording.join("content")).unwrap();

        assert!(is_screenshot_project(&screenshot));
        assert!(!is_screenshot_project(&recording));
        assert!(!is_screenshot_project(&root.path().join("Missing.ever")));
    }

    #[cfg(windows)]
    #[test]
    fn a_recording_with_a_file_still_held_open_is_deleted_whole_or_not_at_all() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let root = temp_dir("delete-unit");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let dirs = vec![recordings.clone()];
        let bundle = write_studio_bundle(&recordings, "held", 1);
        std::fs::write(bundle.join("a-first.json"), b"{}").unwrap();
        let held = bundle.join("z-last.mp4");
        std::fs::write(&held, b"video").unwrap();
        let before = std::fs::read_dir(&bundle).unwrap().count();
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&held)
            .unwrap();
        assert!(delete_recording_directory_in(&dirs, &bundle).is_err());
        assert!(bundle.join("a-first.json").is_file());
        assert_eq!(std::fs::read_dir(&bundle).unwrap().count(), before);
        assert_eq!(std::fs::read_dir(&recordings).unwrap().count(), 1);
        drop(handle);
        delete_recording_directory_in(&dirs, &bundle).unwrap();
        assert!(!bundle.exists());
        assert_eq!(std::fs::read_dir(&recordings).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recording_held_open_by_a_reader_that_allows_deletion_is_still_deleted() {
        let root = temp_dir("delete-shared");
        let recordings = root.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let dirs = vec![recordings.clone()];
        let bundle = write_studio_bundle(&recordings, "shared", 1);
        let held = bundle.join("output.mp4");
        std::fs::write(&held, b"video").unwrap();
        let reader = std::fs::File::open(&held).unwrap();
        delete_recording_directory_in(&dirs, &bundle).unwrap();
        drop(reader);
        assert!(!bundle.exists());
        assert_eq!(std::fs::read_dir(&recordings).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The three `delete_recording_directory` guards, one test each.
    #[test]
    fn delete_rejects_traversal_paths_outside_and_symlink_escapes() {
        let root = temp_dir("delete");
        let recordings = root.join("recordings");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        let dirs = vec![recordings.clone()];

        // 1. A `..` component anywhere, even one that resolves back inside.
        let bundle = write_studio_bundle(&recordings, "keep-me", 1);
        let traversal = recordings.join("..").join("elsewhere");
        assert_eq!(
            delete_recording_directory_in(&dirs, &traversal),
            Err("Invalid path".to_string())
        );
        assert!(elsewhere.is_dir(), "the traversal target survives");

        // 2. A real path that is simply not in a recordings directory.
        assert_eq!(
            delete_recording_directory_in(&dirs, &elsewhere),
            Err("Path is not inside a recordings directory".to_string())
        );
        assert!(elsewhere.is_dir());

        // 3. A symlink *inside* the recordings directory pointing out of it.
        let victim = elsewhere.join("precious");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("recording.mp4"), b"irreplaceable").unwrap();
        let escape = recordings.join("escape.ever");
        #[cfg(unix)]
        let symlink = std::os::unix::fs::symlink(&victim, &escape);
        #[cfg(windows)]
        let symlink = std::os::windows::fs::symlink_dir(&victim, &escape);
        match symlink {
            Ok(()) => assert_eq!(
                delete_recording_directory_in(&dirs, &escape),
                Err("Path is not inside a recordings directory".to_string()),
                "canonicalizing catches the symlink the prefix check let through"
            ),
            #[cfg(windows)]
            Err(error) if error.raw_os_error() == Some(1314) => {
                eprintln!("Skipping symlink assertion: Windows symlink privilege unavailable");
            }
            Err(error) => panic!("Failed to create symlink fixture: {error}"),
        }
        assert!(
            victim.join("recording.mp4").is_file(),
            "the symlink's target is untouched"
        );

        assert_eq!(
            delete_recording_directory_in(&dirs, &recordings),
            Err("Path is not inside a recordings directory".to_string())
        );
        assert!(recordings.is_dir(), "the recordings root survives");

        // And the happy path still deletes.
        assert_eq!(delete_recording_directory_in(&dirs, &bundle), Ok(()));
        assert!(!bundle.exists());
        // A path that is already gone is a no-op success, as it is there.
        assert_eq!(delete_recording_directory_in(&dirs, &bundle), Ok(()));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn delete_rejects_an_allowed_root_nested_in_another_allowed_root() {
        let root = temp_dir("delete-nested-roots");
        let recordings = root.join("recordings");
        let nested = recordings.join("nested");
        let bundle = write_studio_bundle(&nested, "keep-me", 1);
        let dirs = [recordings, nested.clone()];

        for path in [&nested, &nested.canonicalize().unwrap()] {
            assert_eq!(
                delete_recording_directory_in(&dirs, path),
                Err("Path is not inside a recordings directory".to_string())
            );
            assert!(bundle.is_dir());
        }

        assert_eq!(delete_recording_directory_in(&dirs, &bundle), Ok(()));
        assert!(nested.is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn delete_accepts_a_canonical_windows_project_under_a_raw_root() {
        let root = temp_dir("delete-canonical-windows");
        let recordings = root.join("recordings");
        let bundle = write_studio_bundle(&recordings, "delete-me", 1);
        let canonical_bundle = bundle.canonicalize().unwrap();

        assert_eq!(
            delete_recording_directory_in(std::slice::from_ref(&recordings), &canonical_bundle),
            Ok(())
        );
        assert!(!canonical_bundle.exists());
        assert_eq!(
            delete_recording_directory_in(&[recordings], &canonical_bundle),
            Ok(())
        );

        std::fs::remove_dir_all(root).ok();
    }

    // -- The thumbnail cache ---------------------------------------------

    #[test]
    fn fnv1a64_matches_the_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x85944171f73967e8);
    }

    #[test]
    fn a_bundle_display_caches_next_to_itself_and_a_png_does_not() {
        let root = temp_dir("slot");
        let screenshots = root.join("bundle.ever").join("screenshots");
        std::fs::create_dir_all(&screenshots).unwrap();
        let display = screenshots.join("display.jpg");
        std::fs::write(&display, b"jpeg bytes").unwrap();

        let slot = CacheSlot::for_source(&display).unwrap();
        let file = slot.file();
        assert_eq!(file.parent(), Some(screenshots.as_path()));
        let name = file.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("thumbnail-") && name.ends_with(".jpg"));

        let png = root.join("shot.png");
        std::fs::write(&png, b"png bytes").unwrap();
        let shared = CacheSlot::for_source(&png).unwrap();
        assert_ne!(
            shared.file().parent(),
            Some(root.as_path()),
            "a non-display source caches in the shared dir, not beside itself"
        );
        assert!(
            shared
                .prefix
                .contains(&format!("{THUMBNAIL_WIDTH}x{THUMBNAIL_HEIGHT}")),
            "the target size is part of the key, so a size change re-decodes"
        );

        assert!(
            CacheSlot::for_source(&root.join("missing.jpg")).is_none(),
            "no mtime, no slot"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn store_sweeps_stale_mtime_variants_but_not_lookalike_keys() {
        let root = temp_dir("sweep");
        let rgba = image::RgbaImage::from_pixel(8, 6, image::Rgba([200, 40, 40, 255]));

        let stale = CacheSlot {
            dir: root.clone(),
            prefix: "wallpaper-a-128".to_string(),
            mtime: 1,
        };
        stale.store(&rgba);
        assert!(stale.file().is_file());

        // A different key that the sweep prefix happens to be a string prefix
        // of, and a non-hex sibling; neither may be swept.
        let lookalike = root.join("wallpaper-a-128-128-ff.jpg");
        std::fs::write(&lookalike, b"other key").unwrap();
        let display = root.join("display.jpg");
        std::fs::write(&display, b"not a variant").unwrap();

        let fresh = CacheSlot {
            dir: root.clone(),
            prefix: "wallpaper-a-128".to_string(),
            mtime: 2,
        };
        fresh.store(&rgba);

        assert!(!stale.file().exists(), "the old mtime variant is swept");
        assert!(fresh.file().is_file());
        assert!(lookalike.is_file(), "another key's file survives the sweep");
        assert!(display.is_file());

        let loaded = fresh.load().expect("a stored thumbnail loads back");
        assert_eq!(loaded.size(0).width.0, 8);
        assert_eq!(loaded.size(0).height.0, 6);
        let missing = CacheSlot {
            dir: root.clone(),
            prefix: "wallpaper-a-128".to_string(),
            mtime: 3,
        };
        assert!(
            missing.load().is_none(),
            "a missing mtime variant is a miss, not a fallback"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn decode_thumbnail_writes_reuses_and_invalidates_the_bundle_cache() {
        let root = temp_dir("decode");
        let screenshots = root.join("bundle.ever").join("screenshots");
        std::fs::create_dir_all(&screenshots).unwrap();
        let display = screenshots.join("display.jpg");
        image::RgbImage::from_pixel(800, 600, image::Rgb([10, 120, 240]))
            .save_with_format(&display, image::ImageFormat::Jpeg)
            .unwrap();

        let cached_thumbs = || -> Vec<PathBuf> {
            std::fs::read_dir(&screenshots)
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("thumbnail-"))
                })
                .collect()
        };

        assert!(decode_thumbnail(&display).is_some());
        let first = cached_thumbs();
        assert_eq!(first.len(), 1, "one decode, one cached variant");
        // 800x600 covering 392x224: scale = 392/800, so 392x294.
        assert_eq!(image::image_dimensions(&first[0]).unwrap(), (392, 294));

        let image = decode_thumbnail(&display).expect("the warm path decodes the cache");
        assert_eq!(image.size(0).width.0, 392);
        assert_eq!(image.size(0).height.0, 294);
        assert_eq!(cached_thumbs(), first, "a hit rewrites nothing");

        // A regenerated display.jpg (new mtime) misses and re-caches.
        std::thread::sleep(std::time::Duration::from_millis(20));
        image::RgbImage::from_pixel(600, 600, image::Rgb([240, 120, 10]))
            .save_with_format(&display, image::ImageFormat::Jpeg)
            .unwrap();
        assert!(decode_thumbnail(&display).is_some());
        let second = cached_thumbs();
        assert_eq!(second.len(), 1, "the stale variant is swept");
        assert_ne!(second, first);
        // 600x600 covering 392x224: scale = 392/600, so 392x392.
        assert_eq!(image::image_dimensions(&second[0]).unwrap(), (392, 392));

        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
pub(crate) mod recorded_elsewhere {
    use std::{
        path::Path,
        time::{Duration, Instant},
    };

    const PROJECT: &str = "FRAMEEVER_TEST_RECORDING_LOCK_PROJECT";
    const READY: &str = "FRAMEEVER_TEST_RECORDING_LOCK_READY";

    pub(crate) struct Recorder {
        child: std::process::Child,
        _signals: tempfile::TempDir,
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn recording_lock_child_holder() {
        let (Some(project), Some(ready)) = (std::env::var_os(PROJECT), std::env::var_os(READY))
        else {
            return;
        };
        let _lock =
            frameever_recording::recovery::RecordingLock::acquire(Path::new(&project)).unwrap();
        std::fs::write(ready, b"ready").unwrap();
        std::thread::sleep(Duration::from_secs(120));
    }

    pub(crate) fn record_in_another_process(project: &Path) -> Recorder {
        let signals = tempfile::tempdir().unwrap();
        let ready = signals.path().join("ready");
        let mut recorder = Recorder {
            child: std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "library::recorded_elsewhere::recording_lock_child_holder",
                    "--nocapture",
                ])
                .env(PROJECT, project)
                .env(READY, &ready)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap(),
            _signals: signals,
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ready.exists() {
            assert!(
                Instant::now() < deadline,
                "the recording process never took its lock"
            );
            assert!(
                recorder.child.try_wait().unwrap().is_none(),
                "the recording process exited before taking its lock"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        recorder
    }
}
