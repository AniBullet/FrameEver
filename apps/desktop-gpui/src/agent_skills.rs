use std::sync::atomic::{AtomicBool, Ordering};

use frameever_cli_install::agent_skill::{Agent, Home, Status};
use serde_json::Value;

use crate::store::{self, GENERAL_SETTINGS};

const OFFER_KEY: &str = "agentSkillOffer";

static DOT: AtomicBool = AtomicBool::new(false);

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

pub fn label(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Cursor => "Cursor",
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

pub fn show_dot() -> bool {
    DOT.load(Ordering::Relaxed)
}

pub fn mark_seen() {
    if DOT.swap(false, Ordering::Relaxed) {
        set_offer(Offer::Seen);
    }
}

pub fn statuses(home: &Home) -> Vec<(Agent, Status)> {
    Agent::ALL
        .into_iter()
        .map(|agent| (agent, home.status(agent)))
        .collect()
}

pub fn install(
    home: &Home,
    agent: Agent,
    command_installed: bool,
    install_command: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !command_installed {
        install_command()?;
    }
    home.apply(&home.plan_install(agent)?)
}

pub fn remove(home: &Home, agent: Agent) -> Result<(), String> {
    home.apply(&home.plan_remove(agent))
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
    DOT.store(before.is_none(), Ordering::Relaxed);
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

    use super::*;

    fn with_store<T>(run: impl FnOnce() -> T) -> T {
        let directory = tempfile::tempdir().unwrap();
        store::set_test_tauri_store_path(Some(directory.path().join("store")));
        let result = run();
        store::set_test_tauri_store_path(None);
        result
    }

    fn copy(root: &std::path::Path) -> std::path::PathBuf {
        root.join(".claude/skills/frameever/SKILL.md")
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
    fn an_install_offer_puts_the_skill_with_detected_agents_and_is_then_seen() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".claude")).unwrap();
        let home = Home::at(root.path());
        assert_eq!(
            settle(&home, Some(Offer::Install)).unwrap(),
            Some(Offer::Seen)
        );
        assert!(copy(root.path()).exists());
        assert!(!root.path().join(".codex").exists());
        assert!(!root.path().join(".cursor").exists());
    }

    #[test]
    fn upgraders_and_skippers_get_nothing_installed() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".claude")).unwrap();
        let home = Home::at(root.path());
        for offer in [None, Some(Offer::Skip), Some(Offer::Seen)] {
            assert_eq!(settle(&home, offer).unwrap(), offer);
        }
        assert!(!copy(root.path()).exists());
    }

    #[test]
    fn every_launch_rewrites_an_outdated_copy_but_never_adds_one() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let old = "---\nname: frameever\ndescription: old\n---\nold\n";
        fs::create_dir_all(copy(root.path()).parent().unwrap()).unwrap();
        fs::write(copy(root.path()), old).unwrap();
        settle(&home, Some(Offer::Seen)).unwrap();
        assert_eq!(
            fs::read_to_string(copy(root.path())).unwrap(),
            frameever_cli_install::agent_skill::skill_text()
        );
        assert!(!root.path().join(".cursor").exists());
    }

    #[test]
    fn installing_for_an_agent_installs_the_command_first_when_it_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let mut installed_command = false;
        install(&home, Agent::Claude, false, || {
            installed_command = true;
            Ok(())
        })
        .unwrap();
        assert!(installed_command);
        assert!(copy(root.path()).exists());

        remove(&home, Agent::Claude).unwrap();
        assert!(!copy(root.path()).exists());

        install(&home, Agent::Claude, true, || {
            panic!("the command is already installed")
        })
        .unwrap();
        assert!(copy(root.path()).exists());
    }

    #[test]
    fn a_command_that_cannot_be_installed_leaves_the_agent_without_the_skill() {
        let root = tempfile::tempdir().unwrap();
        let home = Home::at(root.path());
        let error =
            install(&home, Agent::Claude, false, || Err("no PATH".to_string())).unwrap_err();
        assert_eq!(error, "no PATH");
        assert!(!copy(root.path()).exists());
    }

    #[test]
    fn the_dot_shows_only_until_the_agents_settings_have_been_seen() {
        with_store(|| {
            DOT.store(true, Ordering::Relaxed);
            assert!(show_dot());
            mark_seen();
            assert!(!show_dot());
            assert_eq!(offer(), Some(Offer::Seen));
            mark_seen();
            assert_eq!(offer(), Some(Offer::Seen));
        });
    }
}
