use std::{
    fs,
    path::{Path, PathBuf},
};

const SKILL_SOURCE: &str = include_str!("../../../apps/cli/skill/frameever/SKILL.md");
const SKILL_NAME: &str = "frameever";
pub const HOME_ENV: &str = "FRAMEEVER_AGENT_HOME";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Cursor,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Cursor];

    pub fn id(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Cursor => "cursor",
        }
    }

    pub fn from_id(id: &str) -> Option<Agent> {
        Agent::ALL.into_iter().find(|agent| agent.id() == id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Create,
    Replace,
    Unchanged,
    Remove,
}

impl Action {
    pub fn id(self) -> &'static str {
        match self {
            Action::Create => "create",
            Action::Replace => "replace",
            Action::Unchanged => "unchanged",
            Action::Remove => "remove",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    Installed,
    Shared(Agent),
}

#[derive(Clone, Debug)]
pub struct Home {
    root: PathBuf,
    codex: PathBuf,
}

pub fn skill_text() -> String {
    SKILL_SOURCE.replace("\r\n", "\n")
}

fn is_managed(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next() == Some("---")
        && lines
            .take_while(|line| *line != "---")
            .any(|line| line.trim() == format!("name: {SKILL_NAME}"))
}

fn managed_copy(skills_dir: &Path) -> Option<(PathBuf, bool)> {
    let path = skills_dir.join(SKILL_NAME).join("SKILL.md");
    let text = fs::read_to_string(&path).ok()?;
    is_managed(&text).then(|| {
        let current = text == skill_text();
        (path, current)
    })
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "The skill path has no folder".to_string())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("md.tmp");
    fs::write(&temporary, text).map_err(|error| error.to_string())?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        error.to_string()
    })
}

fn change_for(path: PathBuf, current: bool) -> Change {
    Change {
        path,
        action: if current {
            Action::Unchanged
        } else {
            Action::Replace
        },
    }
}

impl Home {
    pub fn at(root: &Path) -> Home {
        Home {
            root: root.to_path_buf(),
            codex: root.join(".codex"),
        }
    }

    pub fn current() -> Result<Home, String> {
        if let Some(root) = std::env::var_os(HOME_ENV).filter(|value| !value.is_empty()) {
            return Ok(Home::at(Path::new(&root)));
        }
        let root = dirs::home_dir().ok_or_else(|| "Couldn't find the home folder".to_string())?;
        let codex = std::env::var_os("CODEX_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join(".codex"));
        Ok(Home { root, codex })
    }

    fn own_dirs(&self, agent: Agent) -> Vec<PathBuf> {
        match agent {
            Agent::Claude => vec![self.root.join(".claude/skills")],
            Agent::Codex => vec![self.codex.join("skills"), self.root.join(".agents/skills")],
            Agent::Cursor => vec![self.root.join(".cursor/skills")],
        }
    }

    fn own_copies(&self, agent: Agent) -> Vec<(PathBuf, bool)> {
        self.own_dirs(agent)
            .iter()
            .filter_map(|dir| managed_copy(dir))
            .collect()
    }

    fn shared_with_cursor(&self) -> Option<(Agent, Vec<(PathBuf, bool)>)> {
        [Agent::Claude, Agent::Codex]
            .into_iter()
            .map(|agent| (agent, self.own_copies(agent)))
            .find(|(_, copies)| !copies.is_empty())
    }

    pub fn detected(&self, agent: Agent) -> bool {
        match agent {
            Agent::Claude => self.root.join(".claude").is_dir(),
            Agent::Codex => self.codex.is_dir(),
            Agent::Cursor => self.root.join(".cursor").is_dir(),
        }
    }

    pub fn status(&self, agent: Agent) -> Status {
        if !self.own_copies(agent).is_empty() {
            return Status::Installed;
        }
        match (agent, self.shared_with_cursor()) {
            (Agent::Cursor, Some((owner, _))) => Status::Shared(owner),
            _ => Status::NotInstalled,
        }
    }

    pub fn plan_install(&self, agent: Agent) -> Result<Vec<Change>, String> {
        let mut changes: Vec<Change> = match self.status(agent) {
            Status::Installed => self
                .own_copies(agent)
                .into_iter()
                .map(|(path, current)| change_for(path, current))
                .collect(),
            Status::Shared(_) => self
                .shared_with_cursor()
                .map(|(_, copies)| copies)
                .unwrap_or_default()
                .into_iter()
                .map(|(path, current)| change_for(path, current))
                .collect(),
            Status::NotInstalled => {
                let dir = self
                    .own_dirs(agent)
                    .into_iter()
                    .next()
                    .ok_or_else(|| "No skill folder for this agent".to_string())?;
                vec![Change {
                    path: dir.join(SKILL_NAME).join("SKILL.md"),
                    action: Action::Create,
                }]
            }
        };
        let cursor_copies = self.own_copies(Agent::Cursor);
        let others_have = agent != Agent::Cursor || self.shared_with_cursor().is_some();
        if others_have {
            for (path, _) in cursor_copies {
                changes.retain(|change| change.path != path);
                changes.push(Change {
                    path,
                    action: Action::Remove,
                });
            }
        }
        Ok(changes)
    }

    pub fn plan_remove(&self, agent: Agent) -> Vec<Change> {
        self.own_copies(agent)
            .into_iter()
            .map(|(path, _)| Change {
                path,
                action: Action::Remove,
            })
            .collect()
    }

    pub fn apply(&self, changes: &[Change]) -> Result<(), String> {
        let text = skill_text();
        for change in changes {
            match change.action {
                Action::Create | Action::Replace => write(&change.path, &text)?,
                Action::Unchanged => {}
                Action::Remove => {
                    match fs::remove_file(&change.path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    if let Some(parent) = change.path.parent() {
                        let _ = fs::remove_dir(parent);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn refresh(&self) -> Result<usize, String> {
        let outdated: Vec<Change> = Agent::ALL
            .into_iter()
            .flat_map(|agent| self.own_copies(agent))
            .filter(|(_, current)| !current)
            .map(|(path, _)| Change {
                path,
                action: Action::Replace,
            })
            .collect();
        self.apply(&outdated)?;
        Ok(outdated.len())
    }

    pub fn install_detected(&self) -> Result<Vec<Agent>, String> {
        let mut installed = Vec::new();
        for agent in Agent::ALL {
            if self.detected(agent) && self.status(agent) == Status::NotInstalled {
                self.apply(&self.plan_install(agent)?)?;
                installed.push(agent);
            }
        }
        Ok(installed)
    }

    pub fn remove_all(&self) -> Result<(), String> {
        for agent in Agent::ALL {
            self.apply(&self.plan_remove(agent))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Home) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path());
        (dir, home)
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn claude_copy(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join(".claude/skills/frameever/SKILL.md")
    }

    fn cursor_copy(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join(".cursor/skills/frameever/SKILL.md")
    }

    #[test]
    fn agents_round_trip_through_their_ids() {
        for agent in Agent::ALL {
            assert_eq!(Agent::from_id(agent.id()), Some(agent));
        }
        assert_eq!(Agent::from_id("emacs"), None);
    }

    #[test]
    fn install_writes_one_copy_in_the_folder_the_agent_reads() {
        let (dir, home) = home();
        let changes = home.plan_install(Agent::Claude).unwrap();
        assert_eq!(
            changes,
            vec![Change {
                path: claude_copy(&dir),
                action: Action::Create
            }]
        );
        assert!(!claude_copy(&dir).exists());
        home.apply(&changes).unwrap();
        assert_eq!(fs::read_to_string(claude_copy(&dir)).unwrap(), skill_text());
        assert_eq!(home.status(Agent::Claude), Status::Installed);
        let again = home.plan_install(Agent::Claude).unwrap();
        assert_eq!(again[0].action, Action::Unchanged);
    }

    #[test]
    fn codex_copy_lives_in_codex_skills() {
        let (dir, home) = home();
        home.apply(&home.plan_install(Agent::Codex).unwrap())
            .unwrap();
        assert!(dir.path().join(".codex/skills/frameever/SKILL.md").exists());
    }

    #[test]
    fn cursor_reads_the_claude_copy_instead_of_getting_a_second_one() {
        let (dir, home) = home();
        home.apply(&home.plan_install(Agent::Claude).unwrap())
            .unwrap();
        assert_eq!(home.status(Agent::Cursor), Status::Shared(Agent::Claude));
        let plan = home.plan_install(Agent::Cursor).unwrap();
        assert!(plan.iter().all(|change| change.action == Action::Unchanged));
        home.apply(&plan).unwrap();
        assert!(!cursor_copy(&dir).exists());
    }

    #[test]
    fn installing_for_claude_removes_cursors_own_copy_so_cursor_sees_one() {
        let (dir, home) = home();
        home.apply(&home.plan_install(Agent::Cursor).unwrap())
            .unwrap();
        assert!(cursor_copy(&dir).exists());
        let plan = home.plan_install(Agent::Claude).unwrap();
        assert!(plan.contains(&Change {
            path: cursor_copy(&dir),
            action: Action::Remove
        }));
        home.apply(&plan).unwrap();
        assert!(!cursor_copy(&dir).exists());
        assert!(claude_copy(&dir).exists());
    }

    #[test]
    fn an_outdated_copy_is_replaced_in_place() {
        let (dir, home) = home();
        write(
            &claude_copy(&dir),
            "---\nname: frameever\ndescription: old\n---\nold body\n",
        );
        let plan = home.plan_install(Agent::Claude).unwrap();
        assert_eq!(plan[0].action, Action::Replace);
        assert_eq!(home.refresh().unwrap(), 1);
        assert_eq!(fs::read_to_string(claude_copy(&dir)).unwrap(), skill_text());
        assert_eq!(home.refresh().unwrap(), 0);
    }

    #[test]
    fn a_skill_of_someone_else_named_frameever_is_never_touched() {
        let (dir, home) = home();
        let own = "---\nname: something-else\n---\nmine\n";
        write(&claude_copy(&dir), own);
        assert_eq!(home.status(Agent::Claude), Status::NotInstalled);
        assert_eq!(home.refresh().unwrap(), 0);
        assert!(home.plan_remove(Agent::Claude).is_empty());
        assert_eq!(fs::read_to_string(claude_copy(&dir)).unwrap(), own);
    }

    #[test]
    fn remove_takes_the_copy_and_leaves_other_files() {
        let (dir, home) = home();
        home.apply(&home.plan_install(Agent::Claude).unwrap())
            .unwrap();
        let sibling = dir.path().join(".claude/skills/other/SKILL.md");
        write(&sibling, "other");
        home.apply(&home.plan_remove(Agent::Claude)).unwrap();
        assert!(!claude_copy(&dir).exists());
        assert!(!claude_copy(&dir).parent().unwrap().exists());
        assert!(sibling.exists());
        assert_eq!(home.status(Agent::Claude), Status::NotInstalled);
    }

    #[test]
    fn cursor_remove_leaves_a_copy_that_belongs_to_claude() {
        let (_dir, home) = home();
        home.apply(&home.plan_install(Agent::Claude).unwrap())
            .unwrap();
        assert!(home.plan_remove(Agent::Cursor).is_empty());
        assert_eq!(home.status(Agent::Claude), Status::Installed);
    }

    #[test]
    fn install_detected_skips_agents_that_are_not_on_the_computer() {
        let (dir, home) = home();
        fs::create_dir_all(dir.path().join(".claude")).unwrap();
        fs::create_dir_all(dir.path().join(".cursor")).unwrap();
        let installed = home.install_detected().unwrap();
        assert_eq!(installed, vec![Agent::Claude]);
        assert!(claude_copy(&dir).exists());
        assert!(!cursor_copy(&dir).exists());
        assert!(!dir.path().join(".codex").exists());
    }

    #[test]
    fn remove_all_takes_every_copy_it_installed() {
        let (dir, home) = home();
        home.apply(&home.plan_install(Agent::Claude).unwrap())
            .unwrap();
        home.apply(&home.plan_install(Agent::Codex).unwrap())
            .unwrap();
        home.remove_all().unwrap();
        assert!(!claude_copy(&dir).exists());
        assert!(!dir.path().join(".codex/skills/frameever").exists());
    }
}
