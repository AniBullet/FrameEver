use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::brand::{EXPORTS_DIR_NAME, RECORDINGS_DIR_NAME, SCREENSHOTS_DIR_NAME, STORAGE_DIR_NAME};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectKind {
    Recording,
    Screenshot,
}

impl ProjectKind {
    fn dir_name(self) -> &'static str {
        match self {
            Self::Recording => RECORDINGS_DIR_NAME,
            Self::Screenshot => SCREENSHOTS_DIR_NAME,
        }
    }
}

pub const STORAGE_PATH_KEY: &str = "storagePath";
pub const PREVIOUS_STORAGE_PATHS_KEY: &str = "previousStoragePaths";
pub const LAST_EXPORT_FOLDER_KEY: &str = "lastExportFolder";

pub fn last_export_folder(general: &serde_json::Map<String, serde_json::Value>) -> Option<PathBuf> {
    general
        .get(LAST_EXPORT_FOLDER_KEY)
        .and_then(serde_json::Value::as_str)
        .map(PathBuf::from)
}

pub fn last_export_folder_entry(export: &Path) -> Option<(&'static str, serde_json::Value)> {
    export.parent().map(|folder| {
        (
            LAST_EXPORT_FOLDER_KEY,
            serde_json::Value::from(folder.to_string_lossy()),
        )
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorageSettings {
    pub storage_path: Option<PathBuf>,
    pub previous_storage_paths: Vec<PathBuf>,
}

impl StorageSettings {
    pub fn from_settings_document(document: &serde_json::Value) -> Self {
        document
            .get("general_settings")
            .and_then(serde_json::Value::as_object)
            .map(Self::from_general_settings)
            .unwrap_or_default()
    }

    pub fn from_general_settings(general: &serde_json::Map<String, serde_json::Value>) -> Self {
        let setting = |key: &str| general.get(key);
        Self {
            storage_path: setting(STORAGE_PATH_KEY)
                .and_then(serde_json::Value::as_str)
                .map(PathBuf::from),
            previous_storage_paths: setting(PREVIOUS_STORAGE_PATHS_KEY)
                .and_then(serde_json::Value::as_array)
                .map(|paths| {
                    paths
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn general_settings_entries(&self) -> [(&'static str, serde_json::Value); 2] {
        let path_value = |path: &PathBuf| serde_json::Value::from(path.to_string_lossy());
        [
            (
                STORAGE_PATH_KEY,
                self.storage_path
                    .as_ref()
                    .map(path_value)
                    .unwrap_or_default(),
            ),
            (
                PREVIOUS_STORAGE_PATHS_KEY,
                self.previous_storage_paths.iter().map(path_value).collect(),
            ),
        ]
    }

    pub fn choose_storage_folder(&mut self, folder: Option<PathBuf>) {
        if let Some(old) = self.storage_path.take()
            && Some(&old) != folder.as_ref()
            && !self.previous_storage_paths.contains(&old)
        {
            self.previous_storage_paths.push(old);
        }
        if let Some(new) = &folder {
            self.previous_storage_paths.retain(|path| path != new);
        }
        self.storage_path = folder;
    }

    pub fn remove_previous_storage_folder(&mut self, folder: &Path) {
        self.previous_storage_paths.retain(|path| path != folder);
    }

    pub fn load(settings_file: &Path) -> Self {
        std::fs::read(settings_file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(|document| Self::from_settings_document(&document))
            .unwrap_or_default()
    }
}

pub const APP_DATA_DIR_ENV: &str = "FRAMEEVER_GPUI_APP_DATA_DIR";
pub const SETTINGS_FILE_ENV: &str = "FRAMEEVER_GPUI_TAURI_STORE";
pub const STORAGE_DIR_ENV: &str = "FRAMEEVER_GPUI_STORAGE_DIR";
const SETTINGS_FILE_NAME: &str = "store";
const INPUT_PRESETS_DIR_NAME: &str = "input-presets";
const CAPTION_MODELS_DIR_NAME: &str = "transcription_models";

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
}

pub fn app_data_dir() -> PathBuf {
    env_path(APP_DATA_DIR_ENV).unwrap_or_else(|| app_data_root().join(crate::brand::APP_ID))
}

fn app_data_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
            .join("Library/Application Support")
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

fn local_data_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        app_data_root()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(app_data_root)
    }
}

pub fn caption_models_dir() -> PathBuf {
    caption_models_dir_from(env_path(APP_DATA_DIR_ENV), &local_data_root())
}

fn caption_models_dir_from(test_profile: Option<PathBuf>, local_root: &Path) -> PathBuf {
    match test_profile {
        Some(profile) => profile.join(CAPTION_MODELS_DIR_NAME),
        None => local_root
            .join(crate::brand::APP_ID)
            .join(CAPTION_MODELS_DIR_NAME),
    }
}

pub fn input_presets_dir() -> PathBuf {
    app_data_dir().join(INPUT_PRESETS_DIR_NAME)
}

pub fn settings_file() -> PathBuf {
    env_path(SETTINGS_FILE_ENV).unwrap_or_else(|| app_data_dir().join(SETTINGS_FILE_NAME))
}

pub const RECORD_INPUT_KEY: &str = "captureKeyboardEvents";
const CLASSIC_CAPTURE_KEY: &str = "classicCapture";
pub const WINDOW_AUDIO_ONLY_KEY: &str = "windowAudioOnly";
pub const DEFAULT_WINDOW_AUDIO_ONLY: bool = false;

pub fn records_input(settings_file: &Path) -> bool {
    general_switch(settings_file, RECORD_INPUT_KEY).unwrap_or(true)
}

pub fn classic_capture(settings_file: &Path) -> bool {
    general_switch(settings_file, CLASSIC_CAPTURE_KEY).unwrap_or(false)
}

pub fn window_audio_only(settings_file: &Path) -> bool {
    general_switch(settings_file, WINDOW_AUDIO_ONLY_KEY).unwrap_or(DEFAULT_WINDOW_AUDIO_ONLY)
}

pub fn change_settings<T>(
    settings_file: &Path,
    change: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<T, String>,
) -> Result<T, String> {
    const REPLACE_ATTEMPTS: u32 = 10;
    let mut store = match std::fs::read(settings_file) {
        Ok(bytes) if bytes.iter().all(u8::is_ascii_whitespace) => serde_json::Map::new(),
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("The settings file could not be read: {error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(error) => return Err(format!("The settings file could not be read: {error}")),
    };
    let result = change(&mut store)?;
    let failed = |error: std::io::Error| format!("The settings could not be saved: {error}");
    let bytes =
        serde_json::to_vec_pretty(&store).map_err(|error| failed(std::io::Error::other(error)))?;
    if let Some(parent) = settings_file.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let temporary = settings_file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temporary, bytes).map_err(failed)?;
    let mut attempt = 1;
    loop {
        match std::fs::rename(&temporary, settings_file) {
            Ok(()) => return Ok(result),
            Err(_) if attempt < REPLACE_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                let _ = std::fs::remove_file(&temporary);
                return Err(failed(error));
            }
        }
    }
}

fn general_switch(settings_file: &Path, key: &str) -> Option<bool> {
    let bytes = std::fs::read(settings_file).ok()?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()?
        .get("general_settings")?
        .get(key)?
        .as_bool()
}

pub fn storage_override() -> Option<PathBuf> {
    env_path(STORAGE_DIR_ENV)
}

pub fn default_storage_dir() -> PathBuf {
    if let Some(test_profile) = env_path(APP_DATA_DIR_ENV) {
        return test_profile.join(STORAGE_DIR_NAME);
    }
    directories::UserDirs::new()
        .and_then(|dirs| dirs.video_dir().map(Path::to_path_buf))
        .unwrap_or_else(app_data_dir)
        .join(STORAGE_DIR_NAME)
}

pub fn storage_folder_in(picked: &Path) -> PathBuf {
    let named = picked
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(STORAGE_DIR_NAME));
    let used = [RECORDINGS_DIR_NAME, SCREENSHOTS_DIR_NAME]
        .iter()
        .any(|name| picked.join(name).is_dir());
    if named || used {
        picked.to_path_buf()
    } else {
        picked.join(STORAGE_DIR_NAME)
    }
}

pub fn is_project(path: &Path) -> bool {
    path.is_dir()
        && path
            .extension()
            .is_some_and(|extension| extension == crate::brand::PROJECT_EXTENSION)
}

pub const FORMAT_VERSION: u64 = 2;
pub const PROJECT_FILE_NAME: &str = "frameever.json";
pub const FOLDER_LOOK_FILE_NAME: &str = "desktop.ini";
pub const LIBRARY_FILE_NAME: &str = "library.json";
const KEPT_COPY_MARK: &str = ".unreadable-";
const KEPT_COPY_SOURCES: [&str; 2] = [PROJECT_FILE_NAME, "project-config.json"];
pub const UNUSED_MEDIA_JOURNAL: &str = "unused-media-journal.json";

pub fn unused_media_cleanup_interrupted(project: &Path) -> bool {
    project
        .join(UNUSED_MEDIA_JOURNAL)
        .symlink_metadata()
        .is_ok()
}
const FORMAT_VERSION_KEY: &str = "formatVersion";
const PROJECT_ID_KEY: &str = "id";
const EXPORTS_KEY: &str = "exports";
const CHAPTER_MARKERS_KEY: &str = "chapterMarkers";
const LEGACY_PROJECT_EXTENSION: &str = "cap";

pub fn project_dir_name(name: &str) -> String {
    format!("{name}.{}", crate::brand::PROJECT_EXTENSION)
}

pub fn unused_project_path(parent: &Path, name: &str) -> std::io::Result<PathBuf> {
    crate::ensure_unique_filename(&project_dir_name(name), parent)
        .map(|dir_name| parent.join(dir_name))
        .map_err(std::io::Error::other)
}

pub fn create_project(parent: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    let project = unused_project_path(parent, name)?;
    std::fs::create_dir(&project)?;
    if let Err(error) = stamp_format_version(&project) {
        if let Err(cleanup) = std::fs::remove_dir(&project) {
            tracing::warn!(project = %project.display(), %cleanup, "could not remove an unstamped project folder");
        }
        return Err(error);
    }
    Ok(project)
}

pub fn discard_if_unused(project: &Path) -> std::io::Result<()> {
    if !project.is_dir() {
        return Ok(());
    }
    if holds_nothing_recorded(project)? {
        std::fs::remove_dir_all(project)?;
    }
    Ok(())
}

fn holds_nothing_recorded(folder: &Path) -> std::io::Result<bool> {
    const WRITTEN_BEFORE_ANY_MEDIA: [&str; 5] = [
        PROJECT_FILE_NAME,
        FOLDER_LOOK_FILE_NAME,
        "manifest.json",
        "dash_manifest.mpd",
        "master.m3u8",
    ];
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let nothing = if kind.is_dir() {
            holds_nothing_recorded(&entry.path())?
        } else {
            let name = entry.file_name();
            kind.is_file()
                && (WRITTEN_BEFORE_ANY_MEDIA.iter().any(|known| name == *known)
                    || entry.metadata()?.len() == 0)
        };
        if !nothing {
            return Ok(false);
        }
    }
    Ok(true)
}

fn project_file_turn() -> std::sync::MutexGuard<'static, ()> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WRITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_project_file(project: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read(project.join(PROJECT_FILE_NAME))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_project_file(
    project: &Path,
    document: &serde_json::Map<String, serde_json::Value>,
) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(document).map_err(std::io::Error::other)?;
    let staged = project.join(format!(".{PROJECT_FILE_NAME}.{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&staged, bytes)
        .and_then(|()| std::fs::rename(&staged, project.join(PROJECT_FILE_NAME)))
        .inspect_err(|_| {
            if let Err(error) = std::fs::remove_file(&staged) {
                tracing::debug!(%error, "no staged project file to remove");
            }
        })
}

fn insert_project_id(document: &mut serde_json::Map<String, serde_json::Value>) -> String {
    if let Some(id) = document
        .get(PROJECT_ID_KEY)
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
    {
        return id.to_owned();
    }
    let id = uuid::Uuid::new_v4().to_string();
    document.insert(PROJECT_ID_KEY.into(), id.clone().into());
    id
}

pub fn stamp_format_version(project: &Path) -> std::io::Result<()> {
    let _turn = project_file_turn();
    let mut document = read_project_file(project);
    document.insert(FORMAT_VERSION_KEY.into(), FORMAT_VERSION.into());
    insert_project_id(&mut document);
    write_project_file(project, &document)
}

pub fn project_id(project: &Path) -> Option<String> {
    read_project_file(project)
        .get(PROJECT_ID_KEY)
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub fn ensure_project_id(project: &Path) -> std::io::Result<String> {
    let _turn = project_file_turn();
    let path = project.join(PROJECT_FILE_NAME);
    let (mut document, rebuilt) = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(document) => (document, false),
            Err(error) => {
                tracing::warn!(project = %project.display(), %error, "rebuilding an unreadable project file");
                keep_unreadable_copy(&path, &bytes)?;
                let mut rebuilt = serde_json::Map::from_iter([(
                    FORMAT_VERSION_KEY.into(),
                    FORMAT_VERSION.into(),
                )]);
                if let Some(id) = id_in_damaged(&bytes) {
                    rebuilt.insert(PROJECT_ID_KEY.into(), id.into());
                }
                (rebuilt, true)
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (
            serde_json::Map::from_iter([(FORMAT_VERSION_KEY.into(), FORMAT_VERSION.into())]),
            true,
        ),
        Err(error) => return Err(error),
    };
    let before = document.clone();
    let id = insert_project_id(&mut document);
    if rebuilt || document != before {
        write_project_file(project, &document)?;
    }
    Ok(id)
}

fn id_in_damaged(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let key = format!("\"{PROJECT_ID_KEY}\"");
    text.match_indices(&key).find_map(|(at, _)| {
        let value = text[at + key.len()..].trim_start().strip_prefix(':')?;
        let quoted = value.trim_start().strip_prefix('"')?;
        let id = &quoted[..quoted.find('"')?];
        uuid::Uuid::parse_str(id).ok().map(|_| id.to_owned())
    })
}

pub fn replace_project_id(project: &Path, shared: &str) -> std::io::Result<String> {
    let _turn = project_file_turn();
    let mut document = read_project_file_for_update(project)?;
    let held = document
        .get(PROJECT_ID_KEY)
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty());
    if let Some(held) = held
        && held != shared
    {
        return Ok(held.to_owned());
    }
    let id = uuid::Uuid::new_v4().to_string();
    document.insert(PROJECT_ID_KEY.into(), id.clone().into());
    write_project_file(project, &document)?;
    Ok(id)
}

fn keep_unreadable_copy(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let copy = path.with_file_name(format!("{name}{KEPT_COPY_MARK}{:016x}", hasher.finish()));
    if copy.symlink_metadata().is_ok() {
        return Ok(());
    }
    std::fs::write(copy, bytes)
}

pub fn kept_copy(project: &Path) -> Option<PathBuf> {
    std::fs::read_dir(project)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            KEPT_COPY_SOURCES
                .iter()
                .any(|source| name.starts_with(&format!("{source}{KEPT_COPY_MARK}")))
        })
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .map(|entry| entry.path())
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRecord {
    pub path: PathBuf,
    pub format: String,
    pub codec: Option<String>,
    pub exported_at: u64,
}

fn read_project_file_for_update(
    project: &Path,
) -> std::io::Result<serde_json::Map<String, serde_json::Value>> {
    match std::fs::read(project.join(PROJECT_FILE_NAME)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(std::io::Error::other),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(error) => Err(error),
    }
}

pub fn record_export(project: &Path, record: &ExportRecord) -> std::io::Result<()> {
    let _turn = project_file_turn();
    let mut document = read_project_file_for_update(project)?;
    let entry = serde_json::to_value(record).map_err(std::io::Error::other)?;
    match document.get_mut(EXPORTS_KEY) {
        Some(serde_json::Value::Array(records)) => records.push(entry),
        _ => {
            document.insert(EXPORTS_KEY.into(), vec![entry].into());
        }
    }
    write_project_file(project, &document)
}

pub fn export_records(project: &Path) -> Vec<ExportRecord> {
    let document = read_project_file(project);
    document
        .get(EXPORTS_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| serde_json::from_value::<ExportRecord>(entry.clone()).ok())
        .collect()
}

pub fn exports(project: &Path) -> Vec<ExportRecord> {
    export_records(project)
        .into_iter()
        .filter(|record| record.path.is_file())
        .collect()
}

pub fn remove_export(project: &Path, path: &Path) -> std::io::Result<()> {
    let _turn = project_file_turn();
    let mut document = read_project_file_for_update(project)?;
    let Some(serde_json::Value::Array(records)) = document.get_mut(EXPORTS_KEY) else {
        return Ok(());
    };
    records.retain(|entry| {
        serde_json::from_value::<ExportRecord>(entry.clone())
            .map_or(true, |record| record.path != path)
    });
    write_project_file(project, &document)
}

pub fn retarget_export(project: &Path, from: &Path, to: &Path) -> std::io::Result<()> {
    let _turn = project_file_turn();
    let mut document = read_project_file_for_update(project)?;
    let Some(serde_json::Value::Array(records)) = document.get_mut(EXPORTS_KEY) else {
        return Ok(());
    };
    let target = serde_json::to_value(to).map_err(std::io::Error::other)?;
    let mut changed = false;
    for path in records
        .iter_mut()
        .filter_map(|entry| entry.get_mut("path"))
        .filter(|path| path.as_str().is_some_and(|held| Path::new(held) == from))
    {
        *path = target.clone();
        changed = true;
    }
    if changed {
        write_project_file(project, &document)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterMarker {
    pub recorded_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub fn save_chapter_markers(project: &Path, recorded: &[Duration]) -> std::io::Result<()> {
    if recorded.is_empty() {
        return Ok(());
    }
    let markers: Vec<ChapterMarker> = recorded
        .iter()
        .map(|at| ChapterMarker {
            recorded_at: at.as_secs_f64(),
            name: None,
        })
        .collect();
    write_chapter_markers(project, &markers)
}

pub fn write_chapter_markers(project: &Path, markers: &[ChapterMarker]) -> std::io::Result<()> {
    let _turn = project_file_turn();
    let mut document = read_project_file_for_update(project)?;
    let entries = serde_json::to_value(markers).map_err(std::io::Error::other)?;
    document.insert(CHAPTER_MARKERS_KEY.into(), entries);
    write_project_file(project, &document)
}

pub fn with_chapter_markers(
    project_file: &[u8],
    markers: &[ChapterMarker],
) -> std::io::Result<Vec<u8>> {
    let mut document: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(project_file).map_err(std::io::Error::other)?;
    let entries = serde_json::to_value(markers).map_err(std::io::Error::other)?;
    document.insert(CHAPTER_MARKERS_KEY.into(), entries);
    serde_json::to_vec_pretty(&document).map_err(std::io::Error::other)
}

pub fn shift_chapter_markers(
    markers: &mut [ChapterMarker],
    clip_durations: &[f64],
    shifts: &[(usize, f64)],
) {
    for marker in markers.iter_mut() {
        let mut clip_start = 0.0;
        let clip = clip_durations
            .iter()
            .enumerate()
            .find_map(|(index, &duration)| {
                let start = clip_start;
                clip_start += duration;
                (start..=start + duration)
                    .contains(&marker.recorded_at)
                    .then_some((index, start + duration))
            });
        let Some((index, clip_end)) = clip else {
            continue;
        };
        if let Some(&(_, shift)) = shifts.iter().find(|(shifted, _)| *shifted == index) {
            marker.recorded_at = (marker.recorded_at + shift).min(clip_end);
        }
    }
}

pub fn chapter_markers(project: &Path) -> Vec<ChapterMarker> {
    chapter_markers_of(read_project_file(project))
}

pub fn chapter_markers_in(project_file: &[u8]) -> Vec<ChapterMarker> {
    chapter_markers_of(serde_json::from_slice(project_file).unwrap_or_default())
}

fn chapter_markers_of(document: serde_json::Map<String, serde_json::Value>) -> Vec<ChapterMarker> {
    let mut markers: Vec<ChapterMarker> = document
        .get(CHAPTER_MARKERS_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| serde_json::from_value::<ChapterMarker>(entry.clone()).ok())
        .filter(|marker| marker.recorded_at.is_finite() && marker.recorded_at >= 0.0)
        .collect();
    markers.sort_by(|a, b| a.recorded_at.total_cmp(&b.recorded_at));
    markers
}

pub fn format_version(project: &Path) -> Option<u64> {
    read_project_file(project)
        .get(FORMAT_VERSION_KEY)
        .and_then(serde_json::Value::as_u64)
}

pub fn needs_converter(path: &Path) -> bool {
    let is_older_project = |path: &Path| {
        path.is_dir()
            && path
                .extension()
                .is_some_and(|extension| extension == LEGACY_PROJECT_EXTENSION)
    };
    is_older_project(path) || path.parent().is_some_and(is_older_project)
}

pub fn projects_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter(|path| is_project(path))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Storage {
    default_storage_dir: PathBuf,
    settings: StorageSettings,
    storage_override: Option<PathBuf>,
}

impl Storage {
    pub fn new(default_storage_dir: PathBuf, settings: StorageSettings) -> Self {
        Self {
            default_storage_dir,
            settings,
            storage_override: None,
        }
    }

    pub fn with_storage_override(mut self, dir: Option<PathBuf>) -> Self {
        self.storage_override = dir;
        self
    }

    pub fn from_environment() -> Self {
        Self::new(
            default_storage_dir(),
            StorageSettings::load(&settings_file()),
        )
        .with_storage_override(storage_override())
    }

    pub fn projects(&self, kind: ProjectKind) -> Vec<PathBuf> {
        self.known_dirs(kind)
            .iter()
            .flat_map(|dir| projects_in(dir))
            .collect()
    }

    pub fn storage_dir(&self) -> PathBuf {
        if let Some(dir) = &self.storage_override {
            return dir.clone();
        }
        self.settings
            .storage_path
            .clone()
            .filter(|path| path.is_absolute() && std::fs::create_dir_all(path).is_ok())
            .unwrap_or_else(|| self.default_storage_dir.clone())
    }

    pub fn new_projects_dir(&self, kind: ProjectKind) -> PathBuf {
        self.storage_dir().join(kind.dir_name())
    }

    pub fn recordings_dir(&self) -> PathBuf {
        self.new_projects_dir(ProjectKind::Recording)
    }

    pub fn screenshots_dir(&self) -> PathBuf {
        self.new_projects_dir(ProjectKind::Screenshot)
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.storage_dir().join(EXPORTS_DIR_NAME)
    }

    pub fn library_file(&self) -> PathBuf {
        self.storage_dir().join(LIBRARY_FILE_NAME)
    }

    pub fn export_dialog_folder(&self, last_export_folder: Option<&Path>) -> PathBuf {
        if let Some(folder) = last_export_folder.filter(|folder| folder.is_dir()) {
            return folder.to_path_buf();
        }
        let exports = self.exports_dir();
        if let Err(error) = std::fs::create_dir_all(&exports) {
            tracing::warn!(%error, path = %exports.display(), "Could not create the exports folder");
        }
        exports
    }

    pub fn known_dirs(&self, kind: ProjectKind) -> Vec<PathBuf> {
        let storage_dirs: Vec<PathBuf> = match &self.storage_override {
            Some(dir) => vec![dir.clone()],
            None => self
                .settings
                .storage_path
                .iter()
                .cloned()
                .chain([self.default_storage_dir.clone()])
                .chain(self.settings.previous_storage_paths.iter().cloned())
                .filter(|path| path.is_absolute())
                .collect(),
        };
        dedupe_existing_dirs(
            storage_dirs
                .into_iter()
                .map(|dir| dir.join(kind.dir_name()))
                .collect(),
        )
    }
}

fn dedupe_existing_dirs(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter(|dir| dir.is_dir())
        .filter(|dir| seen.insert(dir.canonicalize().unwrap_or_else(|_| dir.clone())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_change_keeps_the_rest_and_never_replaces_an_unreadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("store");
        change_settings(&file, |store| {
            store.insert("one".into(), 1.into());
            Ok(())
        })
        .unwrap();
        change_settings(&file, |store| {
            store.insert("two".into(), 2.into());
            Ok(())
        })
        .unwrap();
        let refused: Result<(), String> = change_settings(&file, |store| {
            store.clear();
            Err("no".into())
        });
        assert!(refused.is_err());
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved, serde_json::json!({ "one": 1, "two": 2 }));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        std::fs::write(&file, b"{ broken").unwrap();
        assert!(change_settings(&file, |_| Ok(())).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"{ broken");
    }

    #[test]
    fn caption_models_live_in_our_own_local_data_folder() {
        let local = Path::new("local");
        let models = caption_models_dir_from(None, local);
        assert_eq!(
            models,
            local
                .join(crate::brand::APP_ID)
                .join(CAPTION_MODELS_DIR_NAME)
        );
        assert!(!models.to_string_lossy().contains("so.cap"));
        let profile = Path::new("profile");
        assert_eq!(
            caption_models_dir_from(Some(profile.to_path_buf()), local),
            profile.join(CAPTION_MODELS_DIR_NAME)
        );
    }

    struct Tree(tempfile::TempDir);

    impl Tree {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.path().join(relative)
        }

        fn dir(&self, relative: &str) -> PathBuf {
            let path = self.path(relative);
            std::fs::create_dir_all(&path).unwrap();
            path
        }
    }

    fn settings_with_folder(storage_path: PathBuf, previous: Vec<PathBuf>) -> StorageSettings {
        StorageSettings {
            storage_path: Some(storage_path),
            previous_storage_paths: previous,
        }
    }

    #[test]
    fn input_is_recorded_unless_the_settings_switch_is_off() {
        let tree = Tree::new();
        let settings = tree.path("store");
        assert!(records_input(&settings));

        std::fs::write(&settings, r#"{"general_settings":{"theme":"dark"}}"#).unwrap();
        assert!(records_input(&settings));

        std::fs::write(
            &settings,
            r#"{"general_settings":{"captureKeyboardEvents":false}}"#,
        )
        .unwrap();
        assert!(!records_input(&settings));

        std::fs::write(
            &settings,
            r#"{"general_settings":{"captureKeyboardEvents":true}}"#,
        )
        .unwrap();
        assert!(records_input(&settings));
    }

    #[test]
    fn new_projects_go_to_recordings_and_screenshots_in_the_default_storage_folder() {
        let tree = Tree::new();
        let storage = Storage::new(tree.path("Videos/FrameEver"), StorageSettings::default());

        assert_eq!(storage.storage_dir(), tree.path("Videos/FrameEver"));
        assert_eq!(
            storage.recordings_dir(),
            tree.path("Videos/FrameEver/Recordings")
        );
        assert_eq!(
            storage.screenshots_dir(),
            tree.path("Videos/FrameEver/Screenshots")
        );
    }

    #[test]
    fn a_custom_storage_folder_holds_both_recordings_and_screenshots() {
        let tree = Tree::new();
        let storage = Storage::new(
            tree.path("Videos/FrameEver"),
            settings_with_folder(tree.path("D/Captures"), Vec::new()),
        );

        assert_eq!(storage.storage_dir(), tree.path("D/Captures"));
        assert!(tree.path("D/Captures").is_dir());
        assert_eq!(storage.recordings_dir(), tree.path("D/Captures/Recordings"));
        assert_eq!(
            storage.screenshots_dir(),
            tree.path("D/Captures/Screenshots")
        );
    }

    #[test]
    fn an_unavailable_storage_folder_sends_new_projects_to_the_default_until_it_returns() {
        let tree = Tree::new();
        std::fs::write(tree.path("unplugged"), b"").unwrap();
        let default = tree.path("Videos/FrameEver");
        let unplugged = Storage::new(
            default.clone(),
            settings_with_folder(tree.path("unplugged/FrameEver"), Vec::new()),
        );
        let relative = Storage::new(
            default.clone(),
            settings_with_folder("relative".into(), Vec::new()),
        );

        assert_eq!(unplugged.storage_dir(), default);
        assert_eq!(relative.storage_dir(), default);

        std::fs::remove_file(tree.path("unplugged")).unwrap();
        let shot = tree.dir("unplugged/FrameEver/Screenshots/Shot.ever");
        assert_eq!(unplugged.storage_dir(), tree.path("unplugged/FrameEver"));
        assert_eq!(unplugged.projects(ProjectKind::Screenshot), vec![shot]);
    }

    #[test]
    fn known_folders_are_custom_then_default_then_previous_per_kind_without_duplicates_or_missing_ones()
     {
        let tree = Tree::new();
        let default_recordings = tree.dir("Videos/FrameEver/Recordings");
        let default_screenshots = tree.dir("Videos/FrameEver/Screenshots");
        let custom_recordings = tree.dir("custom/Recordings");
        let custom_screenshots = tree.dir("custom/Screenshots");
        let previous_recordings = tree.dir("previous/Recordings");
        let previous_screenshots = tree.dir("previous/Screenshots");
        let storage = Storage::new(
            tree.path("Videos/FrameEver"),
            settings_with_folder(
                tree.path("custom"),
                vec![
                    tree.path("unplugged"),
                    tree.path("previous"),
                    tree.path("custom"),
                    PathBuf::from("relative"),
                ],
            ),
        );

        assert_eq!(
            storage.known_dirs(ProjectKind::Recording),
            vec![custom_recordings, default_recordings, previous_recordings]
        );
        assert_eq!(
            storage.known_dirs(ProjectKind::Screenshot),
            vec![
                custom_screenshots,
                default_screenshots,
                previous_screenshots
            ]
        );
    }

    #[test]
    fn the_storage_override_receives_new_projects_and_is_the_only_folder_scanned() {
        let tree = Tree::new();
        tree.dir("Videos/FrameEver/Recordings");
        tree.dir("custom/Recordings");
        let isolated = tree.dir("isolated/Recordings");
        let storage = Storage::new(
            tree.path("Videos/FrameEver"),
            settings_with_folder(tree.path("custom"), Vec::new()),
        )
        .with_storage_override(Some(tree.path("isolated")));

        assert_eq!(storage.recordings_dir(), isolated);
        assert_eq!(storage.screenshots_dir(), tree.path("isolated/Screenshots"));
        assert_eq!(storage.known_dirs(ProjectKind::Recording), vec![isolated]);
        assert!(storage.known_dirs(ProjectKind::Screenshot).is_empty());
    }

    #[test]
    fn a_picked_folder_gets_its_own_storage_folder_unless_it_already_is_one() {
        let tree = Tree::new();
        let plain = tree.dir("Media");
        assert_eq!(storage_folder_in(&plain), plain.join(STORAGE_DIR_NAME));

        let named = tree.dir("Elsewhere/frameever");
        assert_eq!(storage_folder_in(&named), named);

        let used = tree.dir("Old");
        tree.dir("Old/Recordings");
        assert_eq!(storage_folder_in(&used), used);
    }

    #[test]
    fn choosing_a_new_storage_folder_keeps_the_old_one_as_a_previous_folder() {
        let mut settings = StorageSettings::default();

        settings.choose_storage_folder(Some("D:\\One".into()));
        assert_eq!(settings, settings_with_folder("D:\\One".into(), Vec::new()));

        settings.choose_storage_folder(Some("E:\\Two".into()));
        settings.choose_storage_folder(Some("E:\\Two".into()));
        assert_eq!(
            settings,
            settings_with_folder("E:\\Two".into(), vec!["D:\\One".into()])
        );

        settings.choose_storage_folder(Some("D:\\One".into()));
        assert_eq!(
            settings,
            settings_with_folder("D:\\One".into(), vec!["E:\\Two".into()])
        );

        settings.choose_storage_folder(None);
        assert_eq!(
            settings,
            StorageSettings {
                storage_path: None,
                previous_storage_paths: vec!["E:\\Two".into(), "D:\\One".into()],
            }
        );
    }

    #[test]
    fn a_previous_folder_can_be_removed_and_is_then_no_longer_scanned() {
        let tree = Tree::new();
        tree.dir("old/Recordings/Old.ever");
        let mut settings = settings_with_folder(tree.path("new"), vec![tree.path("old")]);

        settings.remove_previous_storage_folder(&tree.path("old"));

        assert_eq!(settings, settings_with_folder(tree.path("new"), Vec::new()));
        let storage = Storage::new(tree.path("Videos/FrameEver"), settings);
        assert!(storage.projects(ProjectKind::Recording).is_empty());
    }

    #[test]
    fn a_new_project_is_an_ever_folder_stamped_with_the_format_version() {
        let tree = Tree::new();
        let recordings = tree.path("Recordings");

        let first = create_project(&recordings, "Display 2026-10-25").unwrap();
        let second = create_project(&recordings, "Display 2026-10-25").unwrap();

        assert_eq!(first, tree.path("Recordings/Display 2026-10-25.ever"));
        assert_eq!(second, tree.path("Recordings/Display 2026-10-25_2.ever"));
        for project in [&first, &second] {
            assert!(is_project(project));
            assert_eq!(format_version(project), Some(FORMAT_VERSION));
        }
    }

    #[test]
    fn an_unused_new_project_is_discarded_but_one_with_content_is_kept() {
        let tree = Tree::new();
        let unused = create_project(&tree.path("Recordings"), "Unused").unwrap();
        let recorded = create_project(&tree.path("Recordings"), "Recorded").unwrap();
        std::fs::write(recorded.join("recording-meta.json"), b"{}").unwrap();

        discard_if_unused(&unused).unwrap();
        discard_if_unused(&recorded).unwrap();
        discard_if_unused(&tree.path("Recordings/Missing.ever")).unwrap();

        assert!(!unused.exists());
        assert!(recorded.join("recording-meta.json").is_file());
    }

    #[test]
    fn a_recording_that_failed_to_start_leaves_no_shell_behind() {
        let tree = Tree::new();
        let recordings = tree.path("Recordings");
        let shell = |name: &str| {
            let project = create_project(&recordings, name).unwrap();
            let display = project.join("content/display");
            std::fs::create_dir_all(&display).unwrap();
            for playlist in ["manifest.json", "dash_manifest.mpd", "master.m3u8"] {
                std::fs::write(display.join(playlist), b"playlist").unwrap();
            }
            std::fs::write(display.join("init.mp4"), b"").unwrap();
            project
        };
        let failed = shell("Failed");
        let captured = shell("Captured");
        let fragment = captured.join("content/display/segment_001.m4s");
        std::fs::write(&fragment, b"frames").unwrap();

        discard_if_unused(&failed).unwrap();
        discard_if_unused(&captured).unwrap();

        assert!(!failed.exists());
        assert!(fragment.is_file());
    }

    #[test]
    fn stamping_keeps_other_fields_of_the_frameever_file() {
        let tree = Tree::new();
        let project = tree.dir("Demo.ever");
        std::fs::write(
            project.join("frameever.json"),
            br#"{"formatVersion":0,"exports":[{"path":"D:\\out.mp4"}]}"#,
        )
        .unwrap();

        stamp_format_version(&project).unwrap();

        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.join("frameever.json")).unwrap())
                .unwrap();
        assert_eq!(document["formatVersion"], FORMAT_VERSION);
        assert_eq!(document["exports"][0]["path"], "D:\\out.mp4");
        assert_eq!(format_version(&tree.dir("Unstamped.ever")), None);
    }

    fn export_record(path: PathBuf, format: &str, codec: Option<&str>, at: u64) -> ExportRecord {
        ExportRecord {
            path,
            format: format.into(),
            codec: codec.map(Into::into),
            exported_at: at,
        }
    }

    #[test]
    fn an_export_is_recorded_in_the_project_and_read_back() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        let video = tree.path("Exports/Demo.mp4");
        tree.dir("Exports");
        std::fs::write(&video, b"video").unwrap();
        let record = export_record(video, "mp4", Some("H264"), 1_793_000_000);

        record_export(&project, &record).unwrap();

        assert_eq!(exports(&project), vec![record]);
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
    }

    #[test]
    fn a_new_project_carries_an_id_that_a_rename_keeps() {
        let tree = Tree::new();
        let project = create_project(&tree.dir("Recordings"), "Demo").unwrap();
        let id = project_id(&project).expect("a new project has an id");
        let renamed = tree.path("Recordings/Renamed.ever");
        std::fs::rename(&project, &renamed).unwrap();
        assert_eq!(project_id(&renamed), Some(id.clone()));
        assert_eq!(ensure_project_id(&renamed).unwrap(), id);
    }

    #[test]
    fn an_older_project_gets_an_id_once_and_keeps_what_its_file_held() {
        let tree = Tree::new();
        let project = tree.dir("Old.ever");
        std::fs::write(
            project.join(PROJECT_FILE_NAME),
            r#"{"formatVersion":2,"exports":[],"chapterMarkers":[{"recordedAt":1.5}]}"#,
        )
        .unwrap();
        assert_eq!(project_id(&project), None);
        let id = ensure_project_id(&project).unwrap();
        assert_eq!(ensure_project_id(&project).unwrap(), id);
        assert_eq!(project_id(&project), Some(id));
        assert_eq!(chapter_markers(&project).len(), 1);
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
        assert_eq!(kept_copy(&project), None);
    }

    #[test]
    fn a_project_without_a_project_file_gets_one_with_an_id() {
        let tree = Tree::new();
        let project = tree.dir("Bare.ever");
        let id = ensure_project_id(&project).unwrap();
        assert_eq!(project_id(&project), Some(id));
        assert_eq!(kept_copy(&project), None);
    }

    #[test]
    fn an_unreadable_project_file_is_kept_aside_and_rebuilt_with_an_id() {
        let tree = Tree::new();
        let project = tree.dir("Damaged.ever");
        std::fs::write(project.join(PROJECT_FILE_NAME), b"{ not json").unwrap();
        assert_eq!(kept_copy(&project), None);

        let id = ensure_project_id(&project).unwrap();

        assert_eq!(project_id(&project), Some(id));
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
        let copy = kept_copy(&project).expect("the unreadable file is kept");
        assert_eq!(std::fs::read(&copy).unwrap(), b"{ not json");
        assert!(
            copy.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("frameever.json.unreadable-")
        );
    }

    #[test]
    fn a_rebuilt_project_file_keeps_the_id_its_damaged_copy_still_shows() {
        let tree = Tree::new();
        let project = tree.dir("Cut.ever");
        let id = "0b7c1f4e-2d3a-4c5b-8e9f-1a2b3c4d5e6f";
        std::fs::write(
            project.join(PROJECT_FILE_NAME),
            format!(r#"{{"formatVersion":2,"id" : "{id}","exports":[{{"path":"#),
        )
        .unwrap();

        assert_eq!(ensure_project_id(&project).unwrap(), id);
        assert_eq!(project_id(&project).as_deref(), Some(id));
        assert!(kept_copy(&project).is_some());
    }

    #[test]
    fn a_damaged_copy_without_a_usable_id_gets_a_new_one() {
        let tree = Tree::new();
        let project = tree.dir("Cut.ever");
        std::fs::write(
            project.join(PROJECT_FILE_NAME),
            r#"{"id":"not-an-id","exports":[{"#,
        )
        .unwrap();

        let id = ensure_project_id(&project).unwrap();

        assert_ne!(id, "not-an-id");
        assert!(uuid::Uuid::parse_str(&id).is_ok());
    }

    #[test]
    fn requests_for_an_id_at_the_same_time_agree_on_one() {
        let tree = Tree::new();
        for round in 0..20 {
            let project = tree.dir(&format!("Race{round}.ever"));
            let start = std::sync::Barrier::new(8);
            let ids: Vec<String> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            ensure_project_id(&project).unwrap()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect()
            });
            assert!(ids.iter().all(|id| *id == ids[0]), "round {round}: {ids:?}");
            assert_eq!(project_id(&project).as_ref(), Some(&ids[0]));
        }
    }

    #[test]
    fn an_export_recorded_while_an_id_is_given_is_kept() {
        let tree = Tree::new();
        for round in 0..20 {
            let project = tree.dir(&format!("Both{round}.ever"));
            std::fs::write(project.join(PROJECT_FILE_NAME), r#"{"formatVersion":2}"#).unwrap();
            let record = export_record(tree.path(&format!("Both{round}.mp4")), "mp4", None, 1);
            let start = std::sync::Barrier::new(2);
            let id = std::thread::scope(|scope| {
                let exported = scope.spawn(|| {
                    start.wait();
                    record_export(&project, &record).unwrap();
                });
                let given = scope.spawn(|| {
                    start.wait();
                    ensure_project_id(&project).unwrap()
                });
                exported.join().unwrap();
                given.join().unwrap()
            });
            assert_eq!(export_records(&project), vec![record], "round {round}");
            assert_eq!(project_id(&project), Some(id), "round {round}");
        }
    }

    #[test]
    fn a_copy_gets_a_fresh_id_only_while_it_still_holds_the_shared_one() {
        let tree = Tree::new();
        let project = tree.dir("Copy.ever");
        std::fs::write(
            project.join(PROJECT_FILE_NAME),
            r#"{"formatVersion":2,"id":"shared","exports":[]}"#,
        )
        .unwrap();

        let fresh = replace_project_id(&project, "shared").unwrap();

        assert_ne!(fresh, "shared");
        assert_eq!(project_id(&project).as_ref(), Some(&fresh));
        assert_eq!(replace_project_id(&project, "shared").unwrap(), fresh);
        assert_eq!(project_id(&project), Some(fresh));
        assert_eq!(format_version(&project), Some(2));
    }

    #[test]
    fn a_kept_copy_of_an_unreadable_project_config_marks_the_project_too() {
        let tree = Tree::new();
        let project = tree.dir("Edited.ever");
        std::fs::write(project.join("project-config.json"), b"{}").unwrap();
        assert_eq!(kept_copy(&project), None);
        let copy = project.join("project-config.json.unreadable-00000000000000ab");
        std::fs::write(&copy, b"{ cut").unwrap();
        assert_eq!(kept_copy(&project), Some(copy));
    }

    #[test]
    fn project_file_writes_leave_no_temporary_files_behind() {
        let tree = Tree::new();
        let project = create_project(&tree.dir("Recordings"), "Demo").unwrap();
        record_export(
            &project,
            &export_record(tree.path("Demo.mp4"), "mp4", None, 1),
        )
        .unwrap();
        let names: Vec<String> = std::fs::read_dir(&project)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [PROJECT_FILE_NAME]);
    }

    #[test]
    fn the_library_file_lives_in_the_storage_folder() {
        let tree = Tree::new();
        let storage = Storage::new(tree.path("Videos/FrameEver"), StorageSettings::default());
        assert_eq!(
            storage.library_file(),
            tree.path("Videos/FrameEver").join(LIBRARY_FILE_NAME)
        );
    }

    #[test]
    fn an_unreadable_frameever_file_is_left_alone_instead_of_overwritten_by_an_export() {
        let tree = Tree::new();
        let project = tree.dir("Damaged.ever");
        std::fs::write(project.join("frameever.json"), b"{ not json").unwrap();

        let result = record_export(
            &project,
            &export_record(tree.path("Demo.mp4"), "mp4", None, 1),
        );

        assert!(result.is_err());
        assert_eq!(
            std::fs::read(project.join("frameever.json")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn the_save_dialog_opens_in_the_last_export_folder_or_the_exports_folder_the_first_time() {
        let tree = Tree::new();
        let storage = Storage::new(tree.path("Videos/FrameEver"), StorageSettings::default());

        let first_time = storage.export_dialog_folder(None);
        assert_eq!(first_time, tree.path("Videos/FrameEver/Exports"));
        assert!(first_time.is_dir());

        let chosen = tree.dir("D/Shared");
        assert_eq!(storage.export_dialog_folder(Some(&chosen)), chosen);
        assert_eq!(
            storage.export_dialog_folder(Some(&tree.path("unplugged"))),
            first_time
        );

        let general = serde_json::json!({ "lastExportFolder": chosen.to_string_lossy() });
        assert_eq!(
            last_export_folder(general.as_object().unwrap()),
            Some(chosen.clone())
        );
        assert_eq!(last_export_folder(&serde_json::Map::new()), None);
        assert_eq!(
            last_export_folder_entry(&chosen.join("Demo.mp4")),
            Some((LAST_EXPORT_FOLDER_KEY, general["lastExportFolder"].clone()))
        );
        assert_eq!(last_export_folder_entry(Path::new("")), None);
    }

    #[test]
    fn every_export_is_kept_in_order_and_exports_whose_files_are_gone_are_dropped() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        tree.dir("Exports");
        let first = export_record(tree.path("Exports/Demo.mp4"), "mp4", Some("Hevc"), 1);
        let moved = export_record(tree.path("Exports/Demo.gif"), "gif", None, 2);
        let third = export_record(tree.path("Elsewhere/Demo.mov"), "mov", None, 3);
        tree.dir("Elsewhere");
        for record in [&first, &moved, &third] {
            std::fs::write(&record.path, b"video").unwrap();
            record_export(&project, record).unwrap();
        }

        std::fs::remove_file(&moved.path).unwrap();

        assert_eq!(exports(&project), vec![first, third]);
        assert!(exports(&tree.dir("Unexported.ever")).is_empty());
    }

    #[test]
    fn a_moved_export_stays_on_record_until_it_is_removed() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        tree.dir("Exports");
        let kept = export_record(tree.path("Exports/Demo.mp4"), "mp4", None, 1);
        let moved = export_record(tree.path("Exports/Demo.gif"), "gif", None, 2);
        for record in [&kept, &moved] {
            std::fs::write(&record.path, b"video").unwrap();
            record_export(&project, record).unwrap();
        }
        std::fs::remove_file(&moved.path).unwrap();

        assert_eq!(export_records(&project), vec![kept.clone(), moved.clone()]);

        remove_export(&project, &moved.path).unwrap();

        assert_eq!(export_records(&project), vec![kept]);
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
    }

    #[test]
    fn a_renamed_export_keeps_its_record_and_the_others_stay_put() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        let first = export_record(tree.path("Elsewhere/Demo.mp4"), "mp4", None, 1);
        let second = export_record(tree.path("Elsewhere/Other.mp4"), "mp4", None, 2);
        for record in [&first, &second] {
            record_export(&project, record).unwrap();
        }
        let renamed = tree.path("Elsewhere/Launch.mp4");

        retarget_export(&project, &first.path, &renamed).unwrap();

        assert_eq!(
            export_records(&project),
            vec![
                ExportRecord {
                    path: renamed.clone(),
                    ..first.clone()
                },
                second.clone()
            ]
        );
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
        retarget_export(&project, &first.path, &tree.path("Elsewhere/Again.mp4")).unwrap();
        assert_eq!(export_records(&project).len(), 2);
        let unexported = tree.dir("Unexported.ever");
        retarget_export(&unexported, &first.path, &renamed).unwrap();
        assert!(export_records(&unexported).is_empty());
    }

    #[test]
    fn removing_an_export_leaves_a_damaged_frameever_file_alone() {
        let tree = Tree::new();
        let project = tree.dir("Damaged.ever");
        std::fs::write(project.join("frameever.json"), b"{ not json").unwrap();

        assert!(remove_export(&project, &tree.path("Demo.mp4")).is_err());
        assert_eq!(
            std::fs::read(project.join("frameever.json")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn marks_on_a_late_clip_move_with_its_shift_and_stop_at_its_media_end() {
        let mark = |recorded_at: f64| ChapterMarker {
            recorded_at,
            name: None,
        };
        let mut markers = vec![mark(3.0), mark(12.0), mark(17.0), mark(25.0)];
        shift_chapter_markers(&mut markers, &[10.0, 10.0, 10.0], &[(1, 4.0)]);
        let moved: Vec<f64> = markers.iter().map(|marker| marker.recorded_at).collect();
        assert_eq!(moved, [3.0, 16.0, 20.0, 25.0]);
    }

    #[test]
    fn chapter_markers_survive_save_and_reopen_beside_other_fields() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        let video = tree.path("Demo.mp4");
        std::fs::write(&video, b"video").unwrap();
        let record = export_record(video, "mp4", None, 1);
        record_export(&project, &record).unwrap();
        let markers = vec![
            ChapterMarker {
                recorded_at: 4.25,
                name: None,
            },
            ChapterMarker {
                recorded_at: 61.5,
                name: None,
            },
        ];

        save_chapter_markers(
            &project,
            &[Duration::from_secs_f64(4.25), Duration::from_secs_f64(61.5)],
        )
        .unwrap();

        assert_eq!(chapter_markers(&project), markers);
        assert_eq!(exports(&project), vec![record]);
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.join("frameever.json")).unwrap())
                .unwrap();
        assert_eq!(document["chapterMarkers"][1]["recordedAt"], 61.5);
    }

    #[test]
    fn a_take_without_chapter_markers_leaves_the_frameever_file_untouched() {
        let tree = Tree::new();
        let project = tree.dir("Quiet.ever");
        std::fs::write(project.join("frameever.json"), b"{ not json").unwrap();

        save_chapter_markers(&project, &[]).unwrap();

        assert_eq!(
            std::fs::read(project.join("frameever.json")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn a_project_without_chapter_markers_reads_none() {
        let tree = Tree::new();
        let older = tree.dir("Older.ever");
        std::fs::write(
            older.join("frameever.json"),
            br#"{"formatVersion":2,"exports":[]}"#,
        )
        .unwrap();

        assert!(chapter_markers(&older).is_empty());
        assert!(chapter_markers(&tree.dir("Unstamped.ever")).is_empty());
    }

    #[test]
    fn unusable_chapter_markers_are_skipped_and_the_rest_read_in_order() {
        let tree = Tree::new();
        let project = tree.dir("Odd.ever");
        std::fs::write(
            project.join("frameever.json"),
            br#"{"chapterMarkers":[{"recordedAt":9.0},{"recordedAt":-1},{"other":1},{"recordedAt":2.5}]}"#,
        )
        .unwrap();

        assert_eq!(
            chapter_markers(&project),
            vec![
                ChapterMarker {
                    recorded_at: 2.5,
                    name: None
                },
                ChapterMarker {
                    recorded_at: 9.0,
                    name: None
                },
            ]
        );
    }

    #[test]
    fn saving_chapter_markers_leaves_a_damaged_frameever_file_alone() {
        let tree = Tree::new();
        let project = tree.dir("Damaged.ever");
        std::fs::write(project.join("frameever.json"), b"{ not json").unwrap();

        assert!(save_chapter_markers(&project, &[Duration::from_secs(1)]).is_err());
        assert_eq!(
            std::fs::read(project.join("frameever.json")).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn named_chapter_markers_written_from_the_editor_survive_reopen_and_can_all_go() {
        let tree = Tree::new();
        let project = create_project(&tree.path("Recordings"), "Demo").unwrap();
        let named = vec![
            ChapterMarker {
                recorded_at: 2.0,
                name: Some("Intro".into()),
            },
            ChapterMarker {
                recorded_at: 8.5,
                name: None,
            },
        ];

        write_chapter_markers(&project, &named).unwrap();
        assert_eq!(chapter_markers(&project), named);
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(project.join("frameever.json")).unwrap())
                .unwrap();
        assert_eq!(document["chapterMarkers"][0]["name"], "Intro");
        assert!(document["chapterMarkers"][1].get("name").is_none());

        write_chapter_markers(&project, &[]).unwrap();
        assert!(chapter_markers(&project).is_empty());
        assert_eq!(format_version(&project), Some(FORMAT_VERSION));
    }

    #[test]
    fn only_ever_folders_count_as_projects_and_cap_folders_need_the_converter() {
        let tree = Tree::new();
        let project = tree.dir("Demo.ever");
        let older = tree.dir("Demo.cap");
        let folder = tree.dir("Holiday");
        std::fs::write(tree.path("loose.ever"), b"").unwrap();
        std::fs::write(tree.path("loose.cap"), b"").unwrap();

        assert!(is_project(&project));
        assert!(!is_project(&older));
        assert!(!is_project(&folder));
        assert!(!is_project(&tree.path("loose.ever")));
        assert!(!is_project(&tree.path("missing.ever")));

        assert!(needs_converter(&older));
        assert!(needs_converter(&older.join("recording-meta.json")));
        assert!(!needs_converter(&project));
        assert!(!needs_converter(&folder));
        assert!(!needs_converter(&tree.path("loose.cap")));
    }

    #[test]
    fn projects_are_listed_from_every_known_folder_of_their_kind() {
        let tree = Tree::new();
        let default_project = tree.dir("Videos/FrameEver/Recordings/Default.ever");
        let custom_project = tree.dir("custom/Recordings/Custom.ever");
        let previous_project = tree.dir("previous/Recordings/Previous.ever");
        tree.dir("previous/Recordings/Not a project");
        let screenshot = tree.dir("previous/Screenshots/Shot.ever");
        let storage = Storage::new(
            tree.path("Videos/FrameEver"),
            settings_with_folder(tree.path("custom"), vec![tree.path("previous")]),
        );

        let mut recordings = storage.projects(ProjectKind::Recording);
        recordings.sort();
        let mut expected = vec![default_project, custom_project, previous_project];
        expected.sort();
        assert_eq!(recordings, expected);
        assert_eq!(storage.projects(ProjectKind::Screenshot), vec![screenshot]);
    }

    #[test]
    fn storage_settings_are_read_from_the_settings_document_and_written_back_as_entries() {
        let document = serde_json::json!({
            "general_settings": {
                "storagePath": "D:\\Captures",
                "previousStoragePaths": ["E:\\Old", 7, "F:\\Older"],
                "recordingsPath": "G:\\Upstream",
                "hideDockIcon": true
            }
        });
        let settings = StorageSettings::from_settings_document(&document);

        assert_eq!(
            settings,
            settings_with_folder(
                "D:\\Captures".into(),
                vec!["E:\\Old".into(), "F:\\Older".into()]
            )
        );
        let entries: serde_json::Map<_, _> = settings
            .general_settings_entries()
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        assert_eq!(StorageSettings::from_general_settings(&entries), settings);
        assert_eq!(
            StorageSettings::from_settings_document(&serde_json::json!([])),
            StorageSettings::default()
        );
    }
}
