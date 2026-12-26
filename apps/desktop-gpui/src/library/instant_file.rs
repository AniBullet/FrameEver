use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use frameever_export::loose::Probe;
use frameever_utils::instant_file::{self as file, compressed_sibling};

use super::{
    Deleted, MediaKind, Version, VideoVersions, media_duration, media_sort_time_millis, player,
    recycle, source_version,
    view::{Compression, Entry},
};

pub fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn size_of(path: &Path) -> Option<u64> {
    path.metadata()
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|metadata| metadata.len())
}

static PROBES: LazyLock<Mutex<HashMap<PathBuf, (u128, Probe)>>> = LazyLock::new(Default::default);

fn probe(path: &Path) -> Option<Probe> {
    let version = source_version(path)?;
    if let Ok(cache) = PROBES.lock()
        && let Some((held, probe)) = cache.get(path)
        && *held == version
    {
        return Some(*probe);
    }
    let probe = frameever_export::loose::probe(path);
    if let Ok(mut cache) = PROBES.lock() {
        cache.insert(path.to_path_buf(), (version, probe));
    }
    Some(probe)
}

fn is_hevc(path: &Path) -> bool {
    probe(path).is_some_and(|probe| probe.hevc)
}

pub fn compressible(path: &Path) -> bool {
    !file::is_compressed_name(path) && !compressed_sibling(path).exists() && !is_hevc(path)
}

pub fn saving_percent(path: &Path) -> Option<u64> {
    versions(path)?.saving_percent()
}

pub fn name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn entry(path: PathBuf) -> Entry {
    let original = size_of(&path).unwrap_or(0);
    let copy = size_of(&compressed_sibling(&path));
    let compression = match versions(&path) {
        Some(VideoVersions::CompressedCopy { .. }) => Compression::CompressedCopy {
            playing: false,
            saving_percent: saving_percent(&path),
        },
        Some(VideoVersions::CompressedOnly { .. }) => Compression::CompressedOnly {
            saving_percent: saving_percent(&path),
        },
        _ => Compression::None,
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
        app_icon: shown_icon(&path, &super::thumbnail_cache_dir()),
        path,
    }
}

fn shown_icon(video: &Path, cache: &Path) -> Option<PathBuf> {
    let icon = frameever_utils::app_icon::attached(video)?;
    let shown = cache.join(format!("app-icon-{:016x}.png", super::fnv1a64(&icon)));
    if !shown.is_file() {
        let staged = cache.join(format!(
            ".app-icon-{:016x}.{}.tmp",
            super::fnv1a64(key(video).as_bytes()),
            std::process::id()
        ));
        std::fs::create_dir_all(cache).ok()?;
        std::fs::write(&staged, &icon).ok()?;
        std::fs::rename(&staged, &shown).ok()?;
    }
    Some(shown)
}

pub fn scan(dirs: &[PathBuf]) -> Vec<Entry> {
    dirs.iter()
        .flat_map(|dir| file::files_in(dir))
        .map(entry)
        .collect()
}

pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    let name = sanitize_filename::sanitize(name.trim());
    let name = name.trim();
    if name.is_empty() {
        return Err("a recording needs a name".to_string());
    }
    let copy = compressed_sibling(path);
    player::retry_while_in_use(&[path, &copy], || file::rename(path, name))
        .map_err(|error| error.to_string())
}

pub fn recycle_files(path: &Path) -> Result<Option<Deleted>, String> {
    player::release(path);
    let copy = compressed_sibling(path);
    player::release(&copy);
    let mut files = Vec::new();
    for candidate in [copy, path.to_path_buf()] {
        if candidate.is_file() {
            if let Err(error) = recycle::recycle(&candidate) {
                put_back(files);
                return Err(error);
            }
            files.push(candidate);
        }
    }
    Ok((!files.is_empty()).then_some(Deleted::Files(files)))
}

fn put_back(files: Vec<PathBuf>) {
    if !files.is_empty()
        && let Err(error) = recycle::undo(&[Deleted::Files(files)])
    {
        tracing::warn!(%error, "could not bring back half of a deleted pair");
    }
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

pub fn versions(path: &Path) -> Option<VideoVersions> {
    let size = size_of(path)?;
    if let Some(compressed) = size_of(&compressed_sibling(path)) {
        return Some(VideoVersions::CompressedCopy {
            original: size,
            compressed,
        });
    }
    let probe = probe(path)?;
    (probe.hevc || probe.original_size.is_some()).then_some(VideoVersions::CompressedOnly {
        original: probe.original_size,
        compressed: size,
    })
}

pub fn recycle_version(path: &Path, version: Version) -> Result<Deleted, String> {
    match version {
        Version::Compressed => {
            let copy = compressed_sibling(path);
            player::release(&copy);
            if !copy.is_file() {
                return Err("there is no compressed copy to delete".to_string());
            }
            recycle::recycle(&copy)?;
            Ok(Deleted::File(copy))
        }
        Version::Original => {
            replace_with_compressed(path)?;
            Ok(Deleted::KeptCompressed(path.to_path_buf()))
        }
    }
}

pub fn move_compressed_aside(path: &Path) -> std::io::Result<()> {
    player::release(path);
    std::fs::rename(path, compressed_sibling(path))
}

pub fn put_compressed_back(path: &Path) {
    if let Err(error) = std::fs::rename(compressed_sibling(path), path) {
        tracing::warn!(path = %path.display(), "could not put the compressed copy back: {error}");
    }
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
    fn recordings_of_one_app_share_the_icon_the_library_shows() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let shown: Vec<_> = ["One.mp4", "Two.mp4", "Plain.mp4"]
            .map(|name| {
                let path = write(dir.path(), name, b"video");
                if name != "Plain.mp4" {
                    frameever_utils::app_icon::attach(&path, b"icon").unwrap();
                }
                shown_icon(&path, &cache)
            })
            .into();

        assert_eq!(std::fs::read(shown[0].as_ref().unwrap()).unwrap(), b"icon");
        assert_eq!(shown[0], shown[1]);
        assert_eq!(shown[2], None);
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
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
    fn a_name_that_is_taken_or_blank_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Old.mp4", b"video");
        write(dir.path(), "Taken.mp4", b"other");

        assert!(rename(&path, "Taken").is_err());
        assert!(rename(&path, "  ").is_err());

        assert!(path.is_file());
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

        let deleted = recycle_files(&path).unwrap().unwrap();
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

    #[cfg(windows)]
    #[test]
    fn a_video_open_in_the_preview_can_still_be_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = root.join("Demo.mp4");
        write_h264(&path);
        let shown = entry(path.clone());
        let (player, events) = player::Player::open(
            &path,
            {
                let shown = shown.clone();
                move || player::segments_of(&shown)
            },
            player::Start {
                position: 0.,
                muted: true,
                volume: 1.,
                looping: false,
                bounds: (320, 240),
            },
            None,
        )
        .unwrap();
        loop {
            match events
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
            {
                player::Event::Frame => break,
                player::Event::Failed(error) => panic!("{error:?}"),
                _ => {}
            }
        }

        let renamed = rename(&path, "Renamed").unwrap();

        assert_eq!(renamed, root.join("Renamed.mp4"));
        assert!(renamed.is_file() && !path.exists());
        drop(player);
    }

    #[cfg(windows)]
    #[test]
    fn a_rename_waits_for_a_reader_that_lets_go_a_moment_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"video");
        let reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x3)
            .open(&path)
            .unwrap();
        assert!(std::fs::rename(&path, root.join("Probe.mp4")).is_err());
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            drop(reader);
        });

        let renamed = rename(&path, "Renamed").unwrap();

        letting_go.join().unwrap();
        assert_eq!(renamed, root.join("Renamed.mp4"));
        assert_eq!(std::fs::read(&renamed).unwrap(), b"video");
    }

    #[test]
    fn a_pair_reports_both_sizes_and_a_single_video_reports_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "Demo.mp4", b"original-video");
        assert_eq!(versions(&path), None);

        write(dir.path(), "Demo_compressed.mp4", b"small");

        let pair = versions(&path).unwrap();
        assert_eq!(
            pair,
            VideoVersions::CompressedCopy {
                original: 14,
                compressed: 5
            }
        );
        assert_eq!(pair.saving_percent(), Some(64));
    }

    #[test]
    fn a_video_compressed_in_place_shows_as_compressed_with_its_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Demo.mp4");
        write_h264(&path);
        let original = size_of(&path).unwrap();
        compress(&path, || false, |_, _| true).unwrap();
        frameever_export::loose::keep_only_compressed(&path).unwrap();
        let compressed = size_of(&path).unwrap();

        let entries = scan(&[dir.path().to_path_buf()]);

        assert_eq!(entries.len(), 1);
        assert!(!entries[0].compressible);
        assert_eq!(
            entries[0].compression,
            Compression::CompressedOnly {
                saving_percent: Some(original.saturating_sub(compressed) * 100 / original)
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn deleting_the_original_keeps_the_copy_as_the_video_and_undo_puts_the_pair_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"original-video");
        let copy = write(&root, "Demo_compressed.mp4", b"small");

        let deleted = recycle_version(&path, Version::Original).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"small");
        assert!(!copy.exists());
        assert_eq!(versions(&path), None);

        recycle::undo(&[deleted]).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"original-video");
        assert_eq!(std::fs::read(&copy).unwrap(), b"small");
        purge(&[&path]);
    }

    #[cfg(windows)]
    #[test]
    fn deleting_the_copy_leaves_the_original_and_undo_brings_the_copy_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"original-video");
        let copy = write(&root, "Demo_compressed.mp4", b"small");

        let deleted = recycle_version(&path, Version::Compressed).unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"original-video");
        assert!(!copy.exists());

        recycle::undo(&[deleted]).unwrap();

        assert_eq!(std::fs::read(&copy).unwrap(), b"small");
        assert_eq!(std::fs::read(&path).unwrap(), b"original-video");
    }

    #[cfg(windows)]
    #[test]
    fn undo_after_the_original_left_the_recycle_bin_keeps_the_copy_as_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::simplified(&dir.path().canonicalize().unwrap()).to_path_buf();
        let path = write(&root, "Demo.mp4", b"original-video");
        write(&root, "Demo_compressed.mp4", b"small");
        let deleted = recycle_version(&path, Version::Original).unwrap();
        purge(&[&path]);

        assert!(recycle::undo(&[deleted]).is_err());

        assert_eq!(std::fs::read(&path).unwrap(), b"small");
        assert!(!compressed_sibling(&path).exists());
    }
}
