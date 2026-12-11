use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use frameever_utils::instant_file::{self as file, compressed_sibling};

use super::{
    Deleted, MediaKind, folders, media_duration, media_sort_time_millis, player, recycle,
    source_version,
    view::{Compression, Entry},
};

pub fn is_loose(path: &Path) -> bool {
    file::has_video_extension(path)
}

pub fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn size_of(path: &Path) -> Option<u64> {
    path.metadata()
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|metadata| metadata.len())
}

static CODECS: LazyLock<Mutex<HashMap<PathBuf, (u128, bool)>>> = LazyLock::new(Default::default);

fn is_hevc(path: &Path) -> bool {
    let Some(version) = source_version(path) else {
        return false;
    };
    if let Ok(cache) = CODECS.lock()
        && let Some((held, hevc)) = cache.get(path)
        && *held == version
    {
        return *hevc;
    }
    let hevc = frameever_export::loose::is_hevc(path);
    if let Ok(mut cache) = CODECS.lock() {
        cache.insert(path.to_path_buf(), (version, hevc));
    }
    hevc
}

pub fn compressible(path: &Path) -> bool {
    !file::is_compressed_name(path) && !compressed_sibling(path).exists() && !is_hevc(path)
}

pub fn saving_percent(path: &Path) -> Option<u64> {
    let original = size_of(path).filter(|size| *size > 0)?;
    let copy = size_of(&compressed_sibling(path))?;
    Some(original.saturating_sub(copy) * 100 / original)
}

pub fn name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn entry(path: PathBuf) -> Entry {
    let original = size_of(&path).unwrap_or(0);
    let copy = size_of(&compressed_sibling(&path));
    let compression = match copy {
        Some(copy) => Compression::CompressedCopy {
            playing: false,
            saving_percent: (original > 0).then(|| original.saturating_sub(copy) * 100 / original),
        },
        None => Compression::None,
    };
    Entry {
        kind: MediaKind::Instant,
        name: name(&path),
        size: original + copy.unwrap_or(0),
        duration: media_duration(&path).filter(|seconds| *seconds > 0.),
        created_millis: media_sort_time_millis(&path),
        exports: Vec::new(),
        compression,
        compressible: compressible(&path),
        clip_count: 1,
        thumbnail: Some(path.clone()),
        thumbnail_version: source_version(&path),
        screenshot: None,
        opens_editor: false,
        audio_only: false,
        id: Some(key(&path)),
        rebuilt: None,
        path,
    }
}

pub fn scan(dirs: &[PathBuf]) -> Vec<Entry> {
    dirs.iter()
        .flat_map(|dir| file::files_in(dir))
        .map(entry)
        .collect()
}

pub fn rename(path: &Path, name: &str, library_file: &Path) -> Result<PathBuf, String> {
    let name = sanitize_filename::sanitize(name.trim());
    let name = name.trim();
    if name.is_empty() {
        return Err("a recording needs a name".to_string());
    }
    player::release(path);
    player::release(&compressed_sibling(path));
    let renamed = file::rename(path, name).map_err(|error| error.to_string())?;
    if renamed != path {
        let (from, to) = (key(path), key(&renamed));
        if let Err(error) = folders::update(library_file, |library| library.retarget(&from, &to)) {
            tracing::warn!(
                ?error,
                "Could not move the pins and folders to the new name"
            );
        }
    }
    Ok(renamed)
}

pub fn recycle_files(path: &Path) -> Result<Deleted, String> {
    player::release(path);
    let copy = compressed_sibling(path);
    player::release(&copy);
    let mut files = Vec::new();
    for candidate in [copy, path.to_path_buf()] {
        if candidate.is_file() {
            recycle::recycle(&candidate)?;
            files.push(candidate);
        }
    }
    Ok(Deleted::Files(files))
}

pub fn delete_files(path: &Path) -> Result<(), String> {
    player::release(path);
    for candidate in [compressed_sibling(path), path.to_path_buf()] {
        match std::fs::remove_file(&candidate) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error.to_string());
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn replace_with_compressed(path: &Path) -> Result<(), String> {
    player::release(path);
    let copy = compressed_sibling(path);
    player::release(&copy);
    if !copy.is_file() {
        return Err("there is no compressed copy to keep".to_string());
    }
    recycle::recycle(path)?;
    frameever_export::loose::keep_only_compressed(path).map_err(|error| error.to_string())
}

pub fn compress(
    path: &Path,
    keep_only_compressed: impl FnOnce() -> bool,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64, String> {
    let original = size_of(path).unwrap_or(0);
    frameever_export::loose::compress(path, progress).map_err(|error| match error {
        frameever_export::loose::CompressError::AlreadyCompressed => {
            crate::i18n::t!("This recording already has a compressed version").to_string()
        }
        frameever_export::loose::CompressError::Failed(error) => error,
    })?;
    let saved = original.saturating_sub(size_of(&compressed_sibling(path)).unwrap_or(original));
    if keep_only_compressed()
        && let Err(error) = replace_with_compressed(path)
    {
        tracing::warn!(path = %path.display(), "could not remove the original after compressing: {error}");
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_loose_video_is_an_instant_entry_keyed_by_its_path_with_its_own_thumbnail_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Demo.mp4", b"video");

        let entry = entry(path.clone());

        assert_eq!(entry.kind, MediaKind::Instant);
        assert_eq!(entry.name, "Demo");
        assert_eq!(entry.id, Some(key(&path)));
        assert_eq!(entry.thumbnail, Some(path));
        assert_eq!(entry.size, 5);
        assert!(!entry.opens_editor);
        assert_eq!(entry.compression, Compression::None);
    }

    #[test]
    fn a_compressed_copy_beside_a_video_is_one_item_that_counts_both_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Demo.mp4", b"0123456789");
        write(dir.path(), "Demo_compressed.mp4", b"0123");

        let entries = scan(&[dir.path().to_path_buf()]);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, path);
        assert_eq!(entries[0].size, 14);
        assert_eq!(
            entries[0].compression,
            Compression::CompressedCopy {
                playing: false,
                saving_percent: Some(60)
            }
        );
        assert!(!entries[0].compressible);
    }

    #[test]
    fn renaming_moves_the_pins_and_folders_to_the_new_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Old.mp4", b"video");
        write(dir.path(), "Old_compressed.mp4", b"v");
        let library = dir.path().join("library.json");
        let old_key = key(&path);
        folders::update(&library, |file| {
            file.toggle_pins(std::slice::from_ref(&old_key));
            file.new_folder("Launch", std::slice::from_ref(&old_key));
        })
        .unwrap();

        let renamed = rename(&path, "New: take", &library).unwrap();

        let new_key = key(&renamed);
        let file = folders::load(&library).file;
        assert!(file.is_pinned(&new_key));
        assert!(!file.is_pinned(&old_key));
        assert_eq!(file.folders[0].members, [new_key]);
        assert!(renamed.is_file());
        assert!(compressed_sibling(&renamed).is_file());
    }

    #[test]
    fn a_name_that_is_taken_or_blank_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Old.mp4", b"video");
        write(dir.path(), "Taken.mp4", b"other");
        let library = dir.path().join("library.json");

        assert!(rename(&path, "Taken", &library).is_err());
        assert!(rename(&path, "  ", &library).is_err());

        assert!(path.is_file());
        assert!(!library.exists());
    }
    fn write_h264(path: &Path) {
        use frameever_enc_ffmpeg::{h264::H264Encoder, mp4::MP4File};
        ffmpeg::init().ok();
        let info = frameever_media_info::VideoInfo {
            pixel_format: frameever_media_info::Pixel::NV12,
            width: 320,
            height: 240,
            time_base: ffmpeg::Rational(1, 1_000_000),
            frame_rate: ffmpeg::Rational(30, 1),
        };
        let mut file = MP4File::init(
            "source",
            path.to_path_buf(),
            false,
            |output| H264Encoder::builder(info).build(output),
            |_| None,
        )
        .unwrap();
        for index in 0..30_u64 {
            let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::NV12, 320, 240);
            frame.data_mut(0).fill(40 + (index * 3) as u8);
            frame.data_mut(1).fill(128);
            file.queue_video_frame(
                frame,
                std::time::Duration::from_nanos(index * 1_000_000_000 / 30),
            )
            .unwrap();
        }
        file.finish().unwrap();
    }

    #[test]
    fn compressing_a_video_adds_the_copy_beside_it_and_the_pair_is_not_compressed_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Demo.mp4");
        write_h264(&path);
        assert!(entry(path.clone()).compressible);
        assert!(entry(path.clone()).duration.is_some());

        let saved = compress(&path, || false, |_, _| true).unwrap();

        let copy = compressed_sibling(&path);
        assert!(path.is_file() && copy.is_file());
        assert_eq!(
            saved,
            size_of(&path)
                .unwrap()
                .saturating_sub(size_of(&copy).unwrap())
        );
        let entries = scan(&[dir.path().to_path_buf()]);
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].compressible);
        assert!(matches!(
            entries[0].compression,
            Compression::CompressedCopy { .. }
        ));
        assert!(compress(&path, || false, |_, _| true).is_err());
    }

    #[test]
    fn a_video_that_is_already_hevc_is_not_offered_for_compression() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Demo.mp4");
        write_h264(&path);
        compress(&path, || false, |_, _| true).unwrap();
        let hevc = dir.path().join("Hevc.mp4");
        std::fs::copy(compressed_sibling(&path), &hevc).unwrap();

        assert!(!entry(hevc).compressible);
    }

    #[cfg(windows)]
    fn purge(paths: &[&Path]) {
        let binned: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|item| {
                paths.iter().any(|path| {
                    dunce::simplified(&item.original_path())
                        .as_os_str()
                        .eq_ignore_ascii_case(dunce::simplified(path).as_os_str())
                })
            })
            .collect();
        trash::os_limited::purge_all(binned).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn deleting_a_video_takes_its_compressed_copy_and_undo_brings_both_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"video");
        let copy = write(&root, "Demo_compressed.mp4", b"small");

        let deleted = recycle_files(&path).unwrap();
        assert!(!path.exists() && !copy.exists());

        recycle::undo(&[deleted]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"video");
        assert_eq!(std::fs::read(&copy).unwrap(), b"small");
    }

    #[cfg(windows)]
    #[test]
    fn replacing_in_place_sends_the_original_to_the_recycle_bin_and_renames_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"original-video");
        write(&root, "Demo_compressed.mp4", b"small");

        replace_with_compressed(&path).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"small");
        assert!(!compressed_sibling(&path).exists());
        purge(&[&path]);
    }
}
