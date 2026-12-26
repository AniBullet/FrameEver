use std::{
    fs::OpenOptions,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub const IN_PROJECT: &str = "screenshots/app-icon.png";

const TAG: [u8; 16] = [
    0xaa, 0xf1, 0x81, 0x44, 0xb1, 0x24, 0x4a, 0x48, 0x9a, 0x00, 0x0d, 0x8c, 0x93, 0x90, 0xb4, 0x02,
];
const HEADER: usize = 24;
const FOOTER: usize = 4;
const LARGEST: usize = 256 * 1024;

fn boxed(png: &[u8]) -> io::Result<Vec<u8>> {
    let size = HEADER + png.len() + FOOTER;
    if png.is_empty() || size > LARGEST {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let length = (size as u32).to_be_bytes();
    Ok([&length[..], b"uuid", &TAG, png, &length].concat())
}

pub fn attach(video: &Path, png: &[u8]) -> io::Result<()> {
    let icon = boxed(png)?;
    let mut file = OpenOptions::new().write(true).open(video)?;
    let end = file.seek(SeekFrom::End(0))?;
    file.write_all(&icon).or_else(|error| {
        file.set_len(end)?;
        Err(error)
    })
}

pub fn attached(video: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(video).ok()?;
    file.seek(SeekFrom::End(-(FOOTER as i64))).ok()?;
    let mut length = [0; FOOTER];
    file.read_exact(&mut length).ok()?;
    let size = u32::from_be_bytes(length) as usize;
    if !(HEADER + FOOTER + 1..=LARGEST).contains(&size) {
        return None;
    }
    file.seek(SeekFrom::End(-(size as i64))).ok()?;
    let mut icon = vec![0; size];
    file.read_exact(&mut icon).ok()?;
    let marked = icon[..4] == length && &icon[4..8] == b"uuid" && icon[8..HEADER] == TAG;
    marked.then(|| icon[HEADER..size - FOOTER].to_vec())
}

pub fn keep_in_project(project: &Path, png: &[u8]) -> io::Result<()> {
    let path = project.join(IN_PROJECT);
    if let Some(folder) = path.parent() {
        std::fs::create_dir(folder).or_else(
            |error| {
                if folder.is_dir() { Ok(()) } else { Err(error) }
            },
        )?;
    }
    let staged = path.with_extension("tmp");
    std::fs::write(&staged, png)?;
    std::fs::rename(staged, path)
}

pub fn carry(from: &Path, to: &Path) {
    if let Some(icon) = attached(from)
        && let Err(error) = attach(to, &icon)
    {
        tracing::debug!(%error, "could not carry the recorded app's icon over");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attached_icon_is_read_back_and_follows_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let (video, copy) = (dir.path().join("a.mp4"), dir.path().join("b.mp4"));
        std::fs::write(&video, b"video").unwrap();
        std::fs::write(&copy, b"smaller").unwrap();
        assert_eq!(attached(&video), None);

        attach(&video, b"icon").unwrap();
        carry(&video, &copy);

        assert_eq!(attached(&video).as_deref(), Some(&b"icon"[..]));
        assert_eq!(attached(&copy).as_deref(), Some(&b"icon"[..]));
        assert!(std::fs::read(&video).unwrap().starts_with(b"video"));
    }

    #[test]
    fn an_icon_that_comes_late_does_not_bring_back_a_discarded_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Demo.ever");
        assert!(keep_in_project(&project, b"icon").is_err());
        assert!(!project.exists());

        std::fs::create_dir(&project).unwrap();
        keep_in_project(&project, b"old").unwrap();
        keep_in_project(&project, b"icon").unwrap();
        assert_eq!(std::fs::read(project.join(IN_PROJECT)).unwrap(), b"icon");
    }

    #[test]
    fn a_video_ending_in_something_else_has_no_icon() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("a.mp4");
        for bytes in [
            &b""[..],
            b"abc",
            &[0, 0, 0, 40],
            &[0; 64],
            &[[0; 60].as_slice(), &[0, 0, 0, 40]].concat(),
            &[0xff; 64],
        ] {
            std::fs::write(&video, bytes).unwrap();
            assert_eq!(attached(&video), None);
        }
        assert!(attach(&video, &[]).is_err());
        assert!(attach(&video, &vec![0; LARGEST]).is_err());
        assert_eq!(std::fs::read(&video).unwrap(), [0xff; 64]);
    }
}
