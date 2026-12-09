use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub const MAX_LOG_BYTES: usize = 512 * 1024;
const MAX_CRASH_LOG_BYTES: usize = 64 * 1024;
const MAX_FILES: usize = 2;

pub struct LogBundle {
    pub text: String,
    pub files: Vec<LogFile>,
    pub directory_entries_scanned: usize,
    pub directory_available: bool,
}

impl LogBundle {
    pub fn unavailable() -> Self {
        let text = "Log directory is unavailable.\n".to_string();
        Self {
            text,
            files: Vec::new(),
            directory_entries_scanned: 0,
            directory_available: false,
        }
    }
}

pub struct LogFile {
    pub name: String,
    pub original_bytes: u64,
    pub bytes_read: usize,
    pub truncated: bool,
    pub readable: bool,
}

fn read_tail(path: &Path, budget: usize) -> std::io::Result<(String, u64, usize)> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("Log is not a regular file"));
    }
    let length = metadata.len();
    let offset = length.saturating_sub(budget as u64);
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(length.saturating_sub(offset))
        .read_to_end(&mut bytes)?;
    let bytes_read = bytes.len();
    let start = if offset > 0 {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    } else {
        0
    };
    let mut text = String::from_utf8_lossy(&bytes[start..]).into_owned();
    if text.len() > budget {
        let mut end = budget;
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.truncate(end);
    }
    Ok((text, length, bytes_read))
}

pub fn collect(dir: &Path, prefix: &str) -> LogBundle {
    let mut bundle = LogBundle {
        text: String::new(),
        files: Vec::new(),
        directory_entries_scanned: 0,
        directory_available: false,
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return LogBundle::unavailable();
    };
    bundle.directory_available = true;
    let mut candidates = Vec::new();
    for entry in entries {
        bundle.directory_entries_scanned = bundle.directory_entries_scanned.saturating_add(1);
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(suffix) = name.strip_prefix(prefix) else {
            continue;
        };
        if !suffix
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'-'))
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        candidates.push((name.to_string(), entry.path()));
        candidates.sort_unstable_by(|left, right| right.0.cmp(&left.0));
        candidates.truncate(MAX_FILES);
    }
    let normal_budget = MAX_LOG_BYTES / candidates.len().max(1);
    let mut selected: Vec<_> = candidates
        .into_iter()
        .rev()
        .map(|(name, path)| (name, path, normal_budget))
        .collect();
    for suffix in ["crashes-previous", "crashes", "stderr-previous", "stderr"] {
        let name = format!("{prefix}.{suffix}");
        let path = dir.join(&name);
        if std::fs::symlink_metadata(&path)
            .is_ok_and(|metadata| metadata.file_type().is_file() && metadata.len() > 0)
        {
            selected.push((name, path, MAX_CRASH_LOG_BYTES));
        }
    }
    for suffix in ["diagnostic-previous.jsonl", "diagnostic-current.jsonl"] {
        let name = format!("{prefix}.{suffix}");
        let path = dir.join(&name);
        if std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_file()) {
            selected.push((
                name,
                path,
                crate::diagnostic_writer::MAX_FILE_BYTES as usize,
            ));
        }
    }
    for (name, path, budget) in selected {
        match read_tail(&path, budget) {
            Ok((text, original_bytes, bytes_read)) => {
                bundle.text.push_str(&format!("\n--- {name} ---\n"));
                if original_bytes > bytes_read as u64 {
                    bundle.text.push_str("[Earlier log bytes omitted]\n");
                }
                bundle.text.push_str(&text);
                bundle.files.push(LogFile {
                    name,
                    original_bytes,
                    bytes_read,
                    truncated: original_bytes > bytes_read as u64,
                    readable: true,
                });
            }
            Err(_) => {
                bundle
                    .text
                    .push_str(&format!("\n--- {name}: unavailable ---\n"));
                bundle.files.push(LogFile {
                    name,
                    original_bytes: 0,
                    bytes_read: 0,
                    truncated: false,
                    readable: false,
                });
            }
        }
    }
    if bundle.files.is_empty() {
        bundle.text.push_str("No matching log files were found.\n");
    }
    bundle
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unavailable_directory_produces_an_explicit_bundle() {
        let bundle = LogBundle::unavailable();
        assert!(!bundle.directory_available);
        assert_eq!(bundle.directory_entries_scanned, 0);
        assert!(bundle.files.is_empty());
        assert_eq!(bundle.text, "Log directory is unavailable.\n");
    }

    #[test]
    fn reads_only_the_tail_of_a_large_file() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.as_file_mut().set_len(4 * 1024 * 1024 * 1024).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(b"\nlast event\n").unwrap();
        let (text, length, read) = read_tail(file.path(), 1024).unwrap();
        assert!(length > 4 * 1024 * 1024 * 1024);
        assert_eq!(read, 1024);
        assert_eq!(text, "last event\n");
    }

    #[test]
    fn collects_two_recent_files_with_a_fixed_read_budget() {
        let dir = tempfile::tempdir().unwrap();
        for day in ["2026-09-06", "2026-09-07", "2026-09-08"] {
            std::fs::write(dir.path().join(format!("frameever.log.{day}")), "event\n").unwrap();
        }
        std::fs::write(dir.path().join("frameever.log.secret-title"), "private").unwrap();
        let bundle = collect(dir.path(), "frameever.log");
        assert_eq!(bundle.files.len(), 2);
        assert!(bundle.files[1].name.ends_with("2026-09-08"));
        assert!(!bundle.text.contains("private"));
        assert!(
            bundle
                .files
                .iter()
                .map(|file| file.bytes_read)
                .sum::<usize>()
                <= MAX_LOG_BYTES
        );
    }

    #[test]
    fn carries_crash_records_and_captured_stderr_after_the_daily_logs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("frameever.log.2026-10-22"), "event\n").unwrap();
        std::fs::write(
            dir.path().join("frameever.log.crashes"),
            "native crash: unhandled exception 0xc0000005\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("frameever.log.stderr-previous"),
            "thread 'main' has overflowed its stack\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("frameever.log.stderr"), "").unwrap();
        std::fs::write(dir.path().join("frameever.log.crashes-other"), "private").unwrap();

        let bundle = collect(dir.path(), "frameever.log");

        assert!(bundle.text.contains("unhandled exception"));
        assert!(bundle.text.contains("overflowed its stack"));
        assert!(!bundle.text.contains("private"));
        assert!(
            !bundle
                .files
                .iter()
                .any(|file| file.name == "frameever.log.stderr")
        );
    }

    #[test]
    fn handles_partial_utf8_missing_logs_and_scan_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frameever.log");
        std::fs::write(&path, "éééé\ncomplete\n").unwrap();
        assert_eq!(read_tail(&path, 12).unwrap().0, "complete\n");
        for index in 0..150 {
            std::fs::write(dir.path().join(format!("unrelated-{index}")), "").unwrap();
        }
        let bundle = collect(dir.path(), "frameever.log");
        assert_eq!(bundle.directory_entries_scanned, 151);
        assert!(bundle.files.iter().any(|file| file.name == "frameever.log"));
        assert!(!collect(&dir.path().join("missing"), "frameever.log").directory_available);
    }
}
