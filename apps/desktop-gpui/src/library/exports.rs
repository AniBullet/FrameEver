use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{
    Deleted, MediaKind, media_duration, media_sort_time_millis, recycle, source_version,
    view::{Compression, Entry},
};

const EXTENSIONS: [&str; 4] = ["mp4", "gif", "mp3", "wav"];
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

pub fn is_export_file(path: &Path) -> bool {
    extension_in(path, &EXTENSIONS) && path.is_file()
}

pub fn is_audio_file(path: &Path) -> bool {
    extension_in(path, &AUDIO_EXTENSIONS)
}

fn same_file_key(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn scan(_folder: &Path, _listed: &[Entry]) -> Vec<Entry> {
    Vec::new()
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

pub fn rename(_path: &Path, _name: &str, _project_dirs: &[PathBuf]) -> Result<PathBuf, String> {
    Err(String::new())
}

pub fn recycle_file(path: &Path) -> Result<Deleted, String> {
    super::player::release(path);
    recycle::recycle(path)?;
    Ok(Deleted::File(path.to_path_buf()))
}
