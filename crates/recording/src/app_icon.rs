use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

use anyhow::Context;
use image::{ImageFormat, imageops::FilterType};

use crate::sources::screen_capture::ScreenCaptureTarget;

const FILE: &str = "screenshots/app-icon.png";
const SIZE: u32 = 64;

pub fn of(project: &Path) -> Option<PathBuf> {
    let path = project.join(FILE);
    path.is_file().then_some(path)
}

pub(crate) fn keep_in_background(target: ScreenCaptureTarget, project: PathBuf) {
    let ScreenCaptureTarget::Window { id } = target else {
        return;
    };
    tokio::task::spawn_blocking(move || {
        let Some(icon) = scap_targets::Window::from_id(&id).and_then(|window| window.app_icon())
        else {
            return;
        };
        if let Err(error) = keep(&icon, &project) {
            tracing::debug!(%error, "could not keep the recorded app's icon");
        }
    });
}

fn keep(icon: &[u8], project: &Path) -> anyhow::Result<()> {
    let mut png = Cursor::new(Vec::new());
    image::load_from_memory(icon)?
        .resize(SIZE, SIZE, FilterType::Lanczos3)
        .write_to(&mut png, ImageFormat::Png)?;
    let path = project.join(FILE);
    std::fs::create_dir_all(path.parent().context("the icon has no folder")?)?;
    let staged = path.with_extension("tmp");
    std::fs::write(&staged, png.into_inner())?;
    std::fs::rename(staged, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_recording_keeps_a_small_icon_away_from_the_project_root() {
        let project = tempfile::tempdir().unwrap();
        assert_eq!(of(project.path()), None);

        let mut large = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(512, 512, image::Rgba([20, 120, 240, 255]))
            .write_to(&mut large, ImageFormat::Png)
            .unwrap();
        keep(&large.into_inner(), project.path()).unwrap();

        let kept = of(project.path()).unwrap();
        assert_eq!(image::image_dimensions(&kept).unwrap(), (SIZE, SIZE));
        let at_root = std::fs::read_dir(project.path())
            .unwrap()
            .flatten()
            .any(|entry| entry.path().is_file());
        assert!(!at_root);
    }

    #[test]
    fn an_unreadable_icon_leaves_the_project_as_it_was() {
        let project = tempfile::tempdir().unwrap();
        assert!(keep(b"not an image", project.path()).is_err());
        assert!(std::fs::read_dir(project.path()).unwrap().next().is_none());
    }
}
