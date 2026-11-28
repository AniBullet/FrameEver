use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

struct Held {
    spelled: PathBuf,
    resolved: PathBuf,
}

static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Saving(PathBuf);

#[cfg_attr(not(windows), allow(dead_code))]
impl Saving {
    pub(crate) fn begin(project_dir: &Path) -> Self {
        let resolved = project_dir
            .canonicalize()
            .unwrap_or_else(|_| project_dir.to_path_buf());
        held().push(Held {
            spelled: project_dir.to_path_buf(),
            resolved,
        });
        Self(project_dir.to_path_buf())
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        let mut held = held();
        if let Some(index) = held.iter().position(|held| held.spelled == self.0) {
            held.swap_remove(index);
        }
    }
}

pub(crate) fn is_saving(path: &Path) -> bool {
    held()
        .iter()
        .any(|held| held.spelled == path || held.resolved == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_saving_under_its_own_and_its_resolved_path_until_let_go() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Late.ever");
        std::fs::create_dir_all(project.join("content")).unwrap();
        let resolved = project.canonicalize().unwrap();
        let other = root.path().join("Other.ever");

        let saving = Saving::begin(&project);
        assert!(is_saving(&project));
        assert!(is_saving(&resolved));
        assert!(!is_saving(&other));

        drop(saving);
        assert!(!is_saving(&project));
        assert!(!is_saving(&resolved));
    }

    #[test]
    fn a_project_held_twice_stays_saving_until_both_let_go() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("Twice.ever");
        let first = Saving::begin(&project);
        let second = Saving::begin(&project);
        drop(first);
        assert!(is_saving(&project));
        drop(second);
        assert!(!is_saving(&project));
    }
}
