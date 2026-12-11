use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{
    Deleted, MediaKind, media_duration, media_sort_time_millis, recycle, source_version,
    view::{Compression, Entry},
};

const EXTENSIONS: [&str; 4] = ["mp4", "gif", "mp3", "wav"];
const VIDEO_EXTENSIONS: [&str; 2] = ["mp4", "gif"];
const AUDIO_EXTENSIONS: [&str; 2] = ["mp3", "wav"];

fn extension_in(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            allowed
                .iter()
                .any(|held| held.eq_ignore_ascii_case(extension))
        })
}

pub fn has_video_extension(path: &Path) -> bool {
    extension_in(path, &VIDEO_EXTENSIONS)
}

pub fn has_export_extension(path: &Path) -> bool {
    extension_in(path, &EXTENSIONS)
}

pub fn is_export_file(path: &Path) -> bool {
    has_export_extension(path) && path.is_file()
}

pub fn is_audio_file(path: &Path) -> bool {
    extension_in(path, &AUDIO_EXTENSIONS)
}

fn same_file_key(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn scan(folder: &Path, listed: &[Entry]) -> Vec<Entry> {
    let in_folder = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let recorded = listed
        .iter()
        .flat_map(|entry| &entry.exports)
        .filter(|export| export.found())
        .map(|export| export.path.clone());
    let mut seen = HashSet::new();
    in_folder
        .chain(recorded)
        .filter(|path| is_export_file(path))
        .filter(|path| seen.insert(same_file_key(path)))
        .map(entry)
        .collect()
}

fn entry(path: PathBuf) -> Entry {
    let audio_only = is_audio_file(&path);
    Entry {
        kind: MediaKind::Export,
        name: path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size: path.metadata().map_or(0, |metadata| metadata.len()),
        duration: media_duration(&path).filter(|seconds| *seconds > 0.),
        created_millis: media_sort_time_millis(&path),
        exports: Vec::new(),
        compression: Compression::None,
        compressible: false,
        clip_count: 1,
        thumbnail: (!audio_only).then(|| path.clone()),
        thumbnail_version: source_version(&path),
        screenshot: None,
        opens_editor: false,
        audio_only,
        id: None,
        rebuilt: None,
        path,
    }
}

pub fn rename(path: &Path, name: &str, project_dirs: &[PathBuf]) -> Result<PathBuf, String> {
    let name = sanitize_filename::sanitize(name.trim());
    if name.trim().is_empty() {
        return Err("an export needs a name".to_string());
    }
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    let renamed = path.with_file_name(format!("{name}.{extension}"));
    if renamed == path {
        return Ok(renamed);
    }
    if renamed.exists() {
        return Err(format!("{} already exists", renamed.display()));
    }
    super::player::retry_while_in_use(&[path], || std::fs::rename(path, &renamed))
        .map_err(|error| error.to_string())?;
    for project in super::project_paths_in(project_dirs) {
        if let Err(error) = frameever_utils::storage::retarget_export(&project, path, &renamed) {
            tracing::warn!(%error, project = %project.display(), "Could not update an export record");
        }
    }
    Ok(renamed)
}

pub fn recycle_file(path: &Path) -> Result<Deleted, String> {
    super::player::release(path);
    recycle::recycle(path)?;
    Ok(Deleted::File(path.to_path_buf()))
}
