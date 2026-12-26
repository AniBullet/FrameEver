use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum ProjectLockError {
    Busy,
    Io(io::Error),
}

impl std::fmt::Display for ProjectLockError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => formatter.write_str("Another process has this recording open"),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ProjectLockError {}

impl From<io::Error> for ProjectLockError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Copy)]
enum LockAccess {
    Exclusive,
    Shared,
}

impl LockAccess {
    #[cfg(windows)]
    fn windows_share_mode(self) -> u32 {
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        match self {
            Self::Exclusive => 0,
            Self::Shared => FILE_SHARE_READ | FILE_SHARE_WRITE,
        }
    }

    #[cfg(unix)]
    fn flock_operation(self) -> libc::c_int {
        match self {
            Self::Exclusive => libc::LOCK_EX,
            Self::Shared => libc::LOCK_SH,
        }
    }
}

#[cfg(windows)]
fn hide(directory: &Path, current: &fs::Metadata) {
    use std::os::windows::fs::MetadataExt;
    use windows::{
        Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
        },
        core::HSTRING,
    };
    let attributes = current.file_attributes();
    if attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
        return;
    }
    let wanted = FILE_FLAGS_AND_ATTRIBUTES(attributes | FILE_ATTRIBUTE_HIDDEN.0);
    if let Err(error) = unsafe { SetFileAttributesW(&HSTRING::from(directory), wanted) } {
        tracing::debug!(%error, "could not hide the project lock folder");
    }
}

pub struct ProjectLock {
    _file: fs::File,
    project: PathBuf,
    #[cfg(unix)]
    owner_pid: libc::pid_t,
}

impl ProjectLock {
    pub fn acquire(project: &Path) -> Result<Self, ProjectLockError> {
        Self::acquire_as(project, LockAccess::Exclusive)
    }

    pub fn acquire_shared(project: &Path) -> Result<Self, ProjectLockError> {
        Self::acquire_as(project, LockAccess::Shared)
    }

    fn acquire_as(project: &Path, access: LockAccess) -> Result<Self, ProjectLockError> {
        metadata(project, true).map_err(io::Error::other)?;
        let project = project.canonicalize()?;
        let parent = project
            .parent()
            .ok_or_else(|| io::Error::other("Recording has no parent directory"))?;
        let directory = parent.join(".project-locks");
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        match builder.create(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let directory_meta = metadata(&directory, true).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if directory_meta.uid() != unsafe { libc::geteuid() }
                || directory_meta.permissions().mode() & 0o077 != 0
            {
                return Err(io::Error::other("Project lock directory is not private").into());
            }
        }
        #[cfg(windows)]
        hide(&directory, &directory_meta);
        #[cfg(windows)]
        let identity = project.to_string_lossy().to_lowercase().into_bytes();
        #[cfg(not(windows))]
        let identity = project.as_os_str().as_encoded_bytes().to_vec();
        let path = directory.join(format!("{}.lock", blake3::hash(&identity).to_hex()));
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options
                .share_mode(access.windows_share_mode())
                .custom_flags(0x0020_0000);
        }
        let file = options.open(&path).map_err(|error| {
            if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
                ProjectLockError::Busy
            } else {
                ProjectLockError::Io(error)
            }
        })?;
        let file_meta = file.metadata()?;
        if !file_meta.is_file() || file_meta.len() != 0 {
            return Err(io::Error::other("Invalid project lock file").into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if file_meta.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("Project lock is a reparse point").into());
            }
        }
        #[cfg(unix)]
        {
            use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
            if file_meta.nlink() != 1 || file_meta.uid() != unsafe { libc::geteuid() } {
                return Err(io::Error::other("Project lock is not exclusively owned").into());
            }
            if unsafe { libc::flock(file.as_raw_fd(), access.flock_operation() | libc::LOCK_NB) }
                != 0
            {
                let error = io::Error::last_os_error();
                return Err(if error.kind() == io::ErrorKind::WouldBlock {
                    ProjectLockError::Busy
                } else {
                    ProjectLockError::Io(error)
                });
            }
        }
        let lock = Self {
            _file: file,
            project,
            #[cfg(unix)]
            owner_pid: unsafe { libc::getpid() },
        };
        metadata(&lock.project, true).map_err(io::Error::other)?;
        if lock.project.canonicalize()? != lock.project {
            return Err(io::Error::other("Recording identity changed while locking it").into());
        }
        Ok(lock)
    }

    pub fn project_path(&self) -> &Path {
        &self.project
    }
}

#[cfg(unix)]
impl Drop for ProjectLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;

        if self.owner_pid == unsafe { libc::getpid() }
            && unsafe { libc::flock(self._file.as_raw_fd(), libc::LOCK_UN) } != 0
        {
            tracing::warn!(error = %io::Error::last_os_error(), "Failed to release project lock");
        }
    }
}

fn metadata(path: &Path, directory: bool) -> Result<fs::Metadata, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(format!(
                "{}: reparse points are not supported",
                path.display()
            ));
        }
    }
    if metadata.file_type().is_symlink()
        || (directory && !metadata.is_dir())
        || (!directory && (!metadata.is_file() || metadata.len() == 0))
    {
        return Err(format!(
            "{}: invalid recording file or directory",
            path.display()
        ));
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_lock_defers_other_owners_and_survives_bundle_deletion() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("recording.ever");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("original-media"), b"retained").unwrap();
        let first = ProjectLock::acquire(&project).unwrap();
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Busy)
        ));
        assert_eq!(
            fs::read(project.join("original-media")).unwrap(),
            b"retained"
        );
        fs::remove_dir_all(&project).unwrap();
        fs::create_dir(&project).unwrap();
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Busy)
        ));
        drop(first);
        drop(ProjectLock::acquire(&project).unwrap());
        assert_eq!(
            fs::read_dir(directory.path().join(".project-locks"))
                .unwrap()
                .count(),
            1
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_lock_folder_is_hidden_even_when_it_already_existed() {
        use std::os::windows::fs::MetadataExt;
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("recording.ever");
        fs::create_dir(&project).unwrap();
        let locks = directory.path().join(".project-locks");
        fs::create_dir(&locks).unwrap();

        drop(ProjectLock::acquire(&project).unwrap());

        assert_ne!(locks.metadata().unwrap().file_attributes() & 0x2, 0);
        drop(ProjectLock::acquire(&project).unwrap());
    }

    #[test]
    fn readers_share_a_project_and_exclude_its_owner() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("recording.ever");
        fs::create_dir(&project).unwrap();

        let reader = ProjectLock::acquire_shared(&project).unwrap();
        let second_reader = ProjectLock::acquire_shared(&project).unwrap();
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Busy)
        ));
        drop(reader);
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Busy)
        ));
        drop(second_reader);

        let owner = ProjectLock::acquire(&project).unwrap();
        assert!(matches!(
            ProjectLock::acquire_shared(&project),
            Err(ProjectLockError::Busy)
        ));
        drop(owner);
        drop(ProjectLock::acquire_shared(&project).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn project_lock_releases_despite_an_inherited_descriptor() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("recording.ever");
        fs::create_dir(&project).unwrap();
        let first = ProjectLock::acquire(&project).unwrap();
        let inherited = first._file.try_clone().unwrap();
        drop(first);
        let second = ProjectLock::acquire(&project).unwrap();
        drop(inherited);
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Busy)
        ));
        drop(second);
    }

    #[cfg(unix)]
    #[test]
    fn project_lock_rejects_a_linked_lock_directory() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let project = directory.path().join("recording.ever");
        fs::create_dir(&project).unwrap();
        std::os::unix::fs::symlink(outside.path(), directory.path().join(".project-locks"))
            .unwrap();
        assert!(matches!(
            ProjectLock::acquire(&project),
            Err(ProjectLockError::Io(_))
        ));
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn project_lock_normalizes_windows_path_case() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("Recording.ever");
        fs::create_dir(&project).unwrap();
        let _first = ProjectLock::acquire(&project).unwrap();
        let uppercase = PathBuf::from(project.to_string_lossy().to_uppercase());
        assert!(matches!(
            ProjectLock::acquire(&uppercase),
            Err(ProjectLockError::Busy)
        ));
    }
}
