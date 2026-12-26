use std::path::{Path, PathBuf};

use frameever_utils::instant_file::{compressed_sibling, is_compressed_name};

pub use crate::versions::CompressError;

pub fn is_hevc(video: &Path) -> bool {
    ffmpeg::format::input(video)
        .ok()
        .and_then(|input| {
            input
                .streams()
                .best(ffmpeg::media::Type::Video)
                .map(|stream| stream.parameters().id() == ffmpeg::codec::Id::HEVC)
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Probe {
    pub hevc: bool,
    pub original_size: Option<u64>,
}

pub fn probe(video: &Path) -> Probe {
    let Ok(input) = ffmpeg::format::input(video) else {
        return Probe::default();
    };
    Probe {
        hevc: input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .is_some_and(|stream| stream.parameters().id() == ffmpeg::codec::Id::HEVC),
        original_size: input
            .metadata()
            .get(crate::compress::ORIGINAL_SIZE_TAG)
            .and_then(|size| size.trim().parse().ok()),
    }
}

pub fn can_compress(video: &Path) -> bool {
    !is_compressed_name(video) && !compressed_sibling(video).exists() && !is_hevc(video)
}

pub fn compress(
    video: &Path,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<PathBuf, CompressError> {
    let _turn = crate::versions::ONE_COMPRESSION_AT_A_TIME
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !can_compress(video) {
        return Err(CompressError::AlreadyCompressed);
    }
    let target = compressed_sibling(video);
    let staging = video.with_file_name(format!(
        ".{}.compressing.mp4",
        video
            .file_stem()
            .map(|stem| stem.to_string_lossy())
            .unwrap_or_default()
    ));
    let result = crate::compress::compress_to_hevc(video, &staging, progress)
        .inspect(|()| frameever_utils::app_icon::carry(video, &staging))
        .and_then(|()| std::fs::rename(&staging, &target).map_err(|error| error.to_string()));
    if result.is_err() {
        let _ = std::fs::remove_file(&staging);
    }
    result.map(|()| target).map_err(CompressError::Failed)
}

pub fn keep_only_compressed(video: &Path) -> std::io::Result<()> {
    std::fs::rename(compressed_sibling(video), video)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::tests::write_h264;

    #[test]
    fn compressing_writes_the_copy_beside_the_video_and_leaves_the_original() {
        ffmpeg::init().ok();
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Demo.mp4");
        write_h264(&video, 20);
        let plain = probe(&video);
        frameever_utils::app_icon::attach(&video, b"icon").unwrap();
        assert_eq!(probe(&video), plain);
        let original = std::fs::read(&video).unwrap();

        let compressed = compress(&video, |_, _| true).unwrap();

        assert_eq!(compressed, dir.path().join("Demo_compressed.mp4"));
        assert!(is_hevc(&compressed));
        assert_eq!(
            frameever_utils::app_icon::attached(&compressed).as_deref(),
            Some(&b"icon"[..])
        );
        assert_eq!(std::fs::read(&video).unwrap(), original);
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert_eq!(leftovers.len(), 2);
    }

    #[test]
    fn a_video_that_is_already_hevc_or_already_has_a_copy_is_not_compressed_again() {
        ffmpeg::init().ok();
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Demo.mp4");
        write_h264(&video, 10);
        let compressed = compress(&video, |_, _| true).unwrap();

        assert_eq!(
            compress(&video, |_, _| true),
            Err(CompressError::AlreadyCompressed)
        );
        assert_eq!(
            compress(&compressed, |_, _| true),
            Err(CompressError::AlreadyCompressed)
        );
        let hevc = dir.path().join("Hevc.mp4");
        std::fs::copy(&compressed, &hevc).unwrap();
        assert_eq!(
            compress(&hevc, |_, _| true),
            Err(CompressError::AlreadyCompressed)
        );
    }

    #[test]
    fn a_cancelled_compression_leaves_nothing_behind() {
        ffmpeg::init().ok();
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Demo.mp4");
        write_h264(&video, 10);

        assert!(compress(&video, |_, _| false).is_err());

        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn keeping_only_the_compressed_copy_replaces_the_original_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Demo.mp4");
        std::fs::write(&video, b"original").unwrap();
        std::fs::write(dir.path().join("Demo_compressed.mp4"), b"small").unwrap();

        keep_only_compressed(&video).unwrap();

        assert_eq!(std::fs::read(&video).unwrap(), b"small");
        assert!(!dir.path().join("Demo_compressed.mp4").exists());
    }
}
