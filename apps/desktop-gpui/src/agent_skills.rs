use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use frameever_cli_install::agent_skill::{Folder, Home, readers};
use serde_json::Value;

use crate::store::{self, GENERAL_SETTINGS};

const OFFER_KEY: &str = "agentSkillOffer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Install,
    Skip,
    Seen,
}

impl Offer {
    fn code(self) -> &'static str {
        match self {
            Offer::Install => "install",
            Offer::Skip => "skip",
            Offer::Seen => "seen",
        }
    }

    fn parse(code: &str) -> Option<Offer> {
        [Offer::Install, Offer::Skip, Offer::Seen]
            .into_iter()
            .find(|offer| offer.code() == code)
    }
}

pub fn offer() -> Option<Offer> {
    store::store_section(GENERAL_SETTINGS)
        .get(OFFER_KEY)
        .and_then(Value::as_str)
        .and_then(Offer::parse)
}

fn set_offer(offer: Offer) -> bool {
    store::set_store_setting(
        GENERAL_SETTINGS,
        OFFER_KEY,
        Value::String(offer.code().to_string()),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub folder: Folder,
    pub path: PathBuf,
    pub installed: bool,
    pub found: Vec<&'static str>,
    pub others: Vec<&'static str>,
}

pub fn rows(home: &Home) -> Vec<FolderRow> {
    home.folders()
        .into_iter()
        .map(|folder| {
            let (found, others) = match &folder {
                Folder::Place(place) => {
                    readers(*place).partition::<Vec<_>, _>(|agent| home.detected(agent))
                }
                Folder::Custom(_) => (Vec::new(), Vec::new()),
            };
            FolderRow {
                path: home.path(&folder),
                installed: home.installed(&folder),
                found: found.into_iter().map(|agent| agent.label).collect(),
                others: others.into_iter().map(|agent| agent.label).collect(),
                folder,
            }
        })
        .collect()
}

static ATTENTION: AtomicBool = AtomicBool::new(false);

pub fn needs_attention(home: &Home, offer: Option<Offer>) -> bool {
    offer.is_none() && home.any_detected() && !home.any_installed()
}

pub fn attention() -> bool {
    ATTENTION.load(Ordering::Relaxed)
}

pub fn attended() -> bool {
    if !ATTENTION.swap(false, Ordering::Relaxed) {
        return false;
    }
    if offer().is_none() {
        set_offer(Offer::Seen);
    }
    true
}

pub fn install(
    home: &Home,
    folder: &Folder,
    command_installed: bool,
    install_command: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !command_installed {
        install_command()?;
    }
    home.apply(&home.plan_install(folder))
}

pub fn add_folder(
    home: &Home,
    path: &Path,
    command_installed: bool,
    install_command: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !command_installed {
        install_command()?;
    }
    home.add_folder(path)
}

pub fn remove(home: &Home, folder: &Folder) -> Result<(), String> {
    home.remove_folder(folder)
}

pub fn settle(home: &Home, offer: Option<Offer>) -> Result<Option<Offer>, String> {
    home.refresh()?;
    if offer == Some(Offer::Install) {
        home.install_detected()?;
        return Ok(Some(Offer::Seen));
    }
    Ok(offer)
}

pub fn on_launch() {
    let before = offer();
    if let Ok(home) = Home::current() {
        ATTENTION.store(needs_attention(&home, before), Ordering::Relaxed);
    }
    std::thread::spawn(move || {
        let Ok(home) = Home::current() else {
            return;
        };
        match settle(&home, before) {
            Ok(after) if after != before => {
                if let Some(after) = after {
                    set_offer(after);
                }
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "Could not update the agent skill"),
        }
    });
}

#[cfg(test)]
mod tests {
    use std::fs;

    use frameever_cli_install::agent_skill::Place;

    use super::*;

    fn with_store<T>(run: impl FnOnce() -> T) -> T {
        let directory = tempfile::tempdir().unwrap();
        store::set_test_tauri_store_path(Some(directory.path().join("store")));
        let result = run();
        store::set_test_tauri_store_path(None);
        result
    }

    fn claude_copy(root: &Path) -> PathBuf {
        root.join(".claude/skills/frameever/SKILL.md")
    }

    fn shared_copy(root: &Path) -> PathBuf {
        root.join(".agents/skills/frameever/SKILL.md")
    }

    #[test]
    fn the_installers_choice_is_read_and_settled_once() {
        with_store(|| {
            assert_eq!(offer(), None);
            assert!(set_offer(Offer::Install));
            assert_eq!(offer(), Some(Offer::Install));
            assert!(set_offer(Offer::Seen));
            assert_eq!(offer(), Some(Offer::Seen));
        });
    }

    #[test]
    fn an_upgrader_with_an_agent_and_no_skill_is_shown_the_dot_until_it_decides() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        assert!(!needs_attention(&home, None));
        fs::create_dir_all(root.path().join(".cursor")).unwrap();
        assert!(needs_attention(&home, None));
        for decided in [Offer::Install, Offer::Skip, Offer::Seen] {
            assert!(!needs_attention(&home, Some(decided)));
        }
        install(&home, &Folder::Place(Place::Agents), true, || Ok(())).unwrap();
        assert!(!needs_attention(&home, None));
    }

    #[test]
    fn seeing_the_dot_records_a_decision_once() {
        with_store(|| {
            ATTENTION.store(true, Ordering::Relaxed);
            assert!(attended());
            assert_eq!(offer(), Some(Offer::Seen));
            assert!(!attention());
            assert!(!attended());
        });
    }

    #[test]
    fn an_install_offer_puts_the_skill_where_detected_agents_read_and_is_then_seen() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".claude")).unwrap();
        let home = Home::at(root.path());
        assert_eq!(
            settle(&home, Some(Offer::Install)).unwrap(),
            Some(Offer::Seen)
        );
        assert!(claude_copy(root.path()).exists());
        assert!(!shared_copy(root.path()).exists());
    }

    #[test]
    fn upgraders_and_skippers_get_nothing_installed() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".claude")).unwrap();
        let home = Home::at(root.path());
        for offer in [None, Some(Offer::Skip), Some(Offer::Seen)] {
            assert_eq!(settle(&home, offer).unwrap(), offer);
        }
        assert!(!claude_copy(root.path()).exists());
    }

    #[test]
    fn every_launch_rewrites_an_outdated_copy_but_never_adds_one() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let old = "---\nname: frameever\ndescription: old\n---\nold\n";
        fs::create_dir_all(claude_copy(root.path()).parent().unwrap()).unwrap();
        fs::write(claude_copy(root.path()), old).unwrap();
        settle(&home, Some(Offer::Seen)).unwrap();
        assert_eq!(
            fs::read_to_string(claude_copy(root.path())).unwrap(),
            frameever_cli_install::agent_skill::skill_text()
        );
        assert!(!shared_copy(root.path()).exists());
    }

    #[test]
    fn rows_list_each_folder_with_the_agents_found_first() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".cursor")).unwrap();
        let home = Home::at(root.path());
        let custom = root.path().join("mine");
        add_folder(&home, &custom, true, || Ok(())).unwrap();
        let rows = rows(&home);
        assert_eq!(
            rows.iter()
                .map(|row| row.folder.clone())
                .collect::<Vec<_>>(),
            vec![
                Folder::Place(Place::Agents),
                Folder::Place(Place::Claude),
                Folder::Place(Place::Antigravity),
                Folder::Custom(custom.clone()),
            ]
        );
        assert_eq!(rows[0].found, vec!["Cursor"]);
        assert!(rows[0].others.contains(&"Codex"));
        assert!(!rows[0].installed);
        assert!(rows[3].installed);
        assert!(rows[3].found.is_empty() && rows[3].others.is_empty());
        remove(&home, &Folder::Custom(custom)).unwrap();
        assert_eq!(super::rows(&home).len(), 3);
    }

    #[test]
    fn installing_a_folder_installs_the_command_first_when_it_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let claude = Folder::Place(Place::Claude);
        let mut installed_command = false;
        install(&home, &claude, false, || {
            installed_command = true;
            Ok(())
        })
        .unwrap();
        assert!(installed_command);
        assert!(claude_copy(root.path()).exists());

        remove(&home, &claude).unwrap();
        assert!(!claude_copy(root.path()).exists());

        install(&home, &claude, true, || {
            panic!("the command is already installed")
        })
        .unwrap();
        assert!(claude_copy(root.path()).exists());
    }

    #[test]
    fn a_command_that_cannot_be_installed_leaves_the_folder_without_the_skill() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let error = install(&home, &Folder::Place(Place::Claude), false, || {
            Err("no PATH".to_string())
        })
        .unwrap_err();
        assert_eq!(error, "no PATH");
        assert!(!claude_copy(root.path()).exists());
    }
}
