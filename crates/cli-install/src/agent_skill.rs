use std::{
    fs,
    path::{Path, PathBuf},
};

const SKILL_SOURCE: &str = include_str!("../../../apps/cli/skill/frameever/SKILL.md");
const SKILL_NAME: &str = "frameever";
const FOLDERS_FILE: &str = ".frameever/agent-skill-folders.json";
pub const HOME_ENV: &str = "FRAMEEVER_AGENT_HOME";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Shared,
    Claude,
    Antigravity,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Shared, Place::Claude, Place::Antigravity];

    pub fn id(self) -> &'static str {
        match self {
            Place::Shared => "shared",
            Place::Claude => "claude",
            Place::Antigravity => "antigravity",
        }
    }

    pub fn from_id(id: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|place| place.id() == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Folder {
    Place(Place),
    Custom(PathBuf),
}

pub struct AgentSpec {
    pub id: &'static str,
    pub label: &'static str,
    detect: &'static [&'static str],
    pub reads: &'static [Place],
}

pub const AGENTS: &[AgentSpec] = &[
    AgentSpec {
        id: "claude",
        label: "Claude Code",
        detect: &[".claude"],
        reads: &[Place::Claude],
    },
    AgentSpec {
        id: "codex",
        label: "Codex",
        detect: &[".codex"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "cursor",
        label: "Cursor",
        detect: &[".cursor"],
        reads: &[Place::Shared, Place::Claude],
    },
    AgentSpec {
        id: "copilot",
        label: "GitHub Copilot",
        detect: &[".copilot"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "gemini",
        label: "Gemini CLI",
        detect: &[".gemini"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "antigravity",
        label: "Antigravity",
        detect: &[".gemini/antigravity"],
        reads: &[Place::Antigravity],
    },
    AgentSpec {
        id: "opencode",
        label: "OpenCode",
        detect: &[".config/opencode"],
        reads: &[Place::Shared, Place::Claude],
    },
    AgentSpec {
        id: "amp",
        label: "Amp",
        detect: &[".config/amp"],
        reads: &[Place::Shared, Place::Claude],
    },
    AgentSpec {
        id: "cline",
        label: "Cline",
        detect: &[".cline"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "roo",
        label: "Roo Code",
        detect: &[".roo"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "kilo",
        label: "Kilo Code",
        detect: &[".kilo", ".kilocode"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "windsurf",
        label: "Windsurf",
        detect: &[".codeium/windsurf", ".config/devin"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "kiro",
        label: "Kiro",
        detect: &[".kiro"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "goose",
        label: "goose",
        detect: &[".config/goose"],
        reads: &[Place::Shared, Place::Claude],
    },
    AgentSpec {
        id: "qwen",
        label: "Qwen Code",
        detect: &[".qwen"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "droid",
        label: "Factory Droid",
        detect: &[".factory"],
        reads: &[Place::Shared],
    },
    AgentSpec {
        id: "junie",
        label: "Junie",
        detect: &[".junie"],
        reads: &[Place::Shared],
    },
];

pub fn agent(id: &str) -> Option<&'static AgentSpec> {
    AGENTS.iter().find(|agent| agent.id == id)
}

pub fn readers(place: Place) -> impl Iterator<Item = &'static AgentSpec> {
    AGENTS
        .iter()
        .filter(move |agent| agent.reads.contains(&place))
}

pub fn primary(agent: &AgentSpec) -> Place {
    agent.reads[0]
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

fn skill_file(skills_dir: &Path) -> PathBuf {
    skills_dir.join(SKILL_NAME).join("SKILL.md")
}

fn managed_copy(skills_dir: &Path) -> Option<(PathBuf, bool)> {
    let path = skill_file(skills_dir);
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

fn removal(path: PathBuf) -> Change {
    Change {
        path,
        action: Action::Remove,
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

    pub fn path(&self, folder: &Folder) -> PathBuf {
        match folder {
            Folder::Place(Place::Shared) => self.root.join(".agents/skills"),
            Folder::Place(Place::Claude) => self.root.join(".claude/skills"),
            Folder::Place(Place::Antigravity) => self.root.join(".gemini/config/skills"),
            Folder::Custom(path) => path.clone(),
        }
    }

    fn legacy_dirs(&self) -> [PathBuf; 2] {
        [self.codex.join("skills"), self.root.join(".cursor/skills")]
    }

    fn legacy_copies(&self) -> Vec<PathBuf> {
        self.legacy_dirs()
            .iter()
            .filter_map(|dir| managed_copy(dir).map(|(path, _)| path))
            .collect()
    }

    pub fn detected(&self, agent: &AgentSpec) -> bool {
        agent
            .detect
            .iter()
            .any(|relative| self.root.join(relative).is_dir())
            || (agent.id == "codex" && self.codex.is_dir())
    }

    pub fn any_detected(&self) -> bool {
        AGENTS.iter().any(|agent| self.detected(agent))
    }

    fn folders_file(&self) -> PathBuf {
        self.root.join(FOLDERS_FILE)
    }

    pub fn custom_folders(&self) -> Vec<PathBuf> {
        fs::read_to_string(self.folders_file())
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
            .map(|paths| paths.into_iter().map(PathBuf::from).collect())
            .unwrap_or_default()
    }

    fn save_custom_folders(&self, folders: &[PathBuf]) -> Result<(), String> {
        let paths: Vec<String> = folders
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let text = serde_json::to_string_pretty(&paths).map_err(|error| error.to_string())?;
        write(&self.folders_file(), &text)
    }

    pub fn remember_folder(&self, path: &Path) -> Result<(), String> {
        let mut folders = self.custom_folders();
        if folders.iter().any(|known| known == path) {
            return Ok(());
        }
        folders.push(path.to_path_buf());
        self.save_custom_folders(&folders)
    }

    pub fn forget_folder(&self, path: &Path) -> Result<(), String> {
        let mut folders = self.custom_folders();
        let before = folders.len();
        folders.retain(|known| known != path);
        if folders.len() == before {
            return Ok(());
        }
        self.save_custom_folders(&folders)
    }

    fn forget_all_folders(&self) -> Result<(), String> {
        match fs::remove_file(self.folders_file()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn folders(&self) -> Vec<Folder> {
        Place::ALL
            .into_iter()
            .map(Folder::Place)
            .chain(self.custom_folders().into_iter().map(Folder::Custom))
            .collect()
    }

    pub fn installed(&self, folder: &Folder) -> bool {
        managed_copy(&self.path(folder)).is_some()
    }

    pub fn any_installed(&self) -> bool {
        self.folders().iter().any(|folder| self.installed(folder))
            || !self.legacy_copies().is_empty()
    }

    pub fn agent_installed(&self, agent: &AgentSpec) -> Option<Place> {
        agent
            .reads
            .iter()
            .copied()
            .find(|place| self.installed(&Folder::Place(*place)))
    }

    pub fn blocked_path(&self, folder: &Folder) -> Option<PathBuf> {
        let dir = self.path(folder);
        let path = skill_file(&dir);
        (path.exists() && managed_copy(&dir).is_none()).then_some(path)
    }

    pub fn plan_install(&self, folder: &Folder) -> Vec<Change> {
        let dir = self.path(folder);
        if self.blocked_path(folder).is_some() {
            return Vec::new();
        }
        match managed_copy(&dir) {
            Some((path, current)) => vec![change_for(path, current)],
            None => vec![Change {
                path: skill_file(&dir),
                action: Action::Create,
            }],
        }
    }

    pub fn plan_remove(&self, folder: &Folder) -> Vec<Change> {
        managed_copy(&self.path(folder))
            .map(|(path, _)| removal(path))
            .into_iter()
            .collect()
    }

    pub fn plan_remove_all(&self) -> Vec<Change> {
        self.folders()
            .iter()
            .flat_map(|folder| self.plan_remove(folder))
            .chain(self.legacy_copies().into_iter().map(removal))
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

    pub fn add_folder(&self, path: &Path) -> Result<(), String> {
        if let Some(place) = Place::ALL
            .into_iter()
            .find(|place| self.path(&Folder::Place(*place)) == path)
        {
            return self.apply(&self.plan_install(&Folder::Place(place)));
        }
        let folder = Folder::Custom(path.to_path_buf());
        if let Some(blocked) = self.blocked_path(&folder) {
            return Err(format!(
                "{} already holds a skill named {SKILL_NAME} that FrameEver didn't write",
                blocked.display()
            ));
        }
        self.remember_folder(path)?;
        self.apply(&self.plan_install(&folder))
    }

    pub fn remove_folder(&self, folder: &Folder) -> Result<(), String> {
        self.apply(&self.plan_remove(folder))?;
        match folder {
            Folder::Custom(path) => self.forget_folder(path),
            Folder::Place(_) => Ok(()),
        }
    }

    pub fn refresh(&self) -> Result<usize, String> {
        let outdated: Vec<Change> = self
            .folders()
            .iter()
            .filter_map(|folder| managed_copy(&self.path(folder)))
            .filter(|(_, current)| !current)
            .map(|(path, _)| Change {
                path,
                action: Action::Replace,
            })
            .collect();
        self.apply(&outdated)?;
        let mut changed = outdated.len();

        let legacy = self.legacy_copies();
        if !legacy.is_empty() {
            let shared = Folder::Place(Place::Shared);
            if !self.installed(&shared) {
                let plan = self.plan_install(&shared);
                changed += plan.len();
                self.apply(&plan)?;
            }
            changed += legacy.len();
            self.apply(&legacy.into_iter().map(removal).collect::<Vec<_>>())?;
        }
        Ok(changed)
    }

    pub fn install_detected(&self) -> Result<Vec<Place>, String> {
        let mut installed = Vec::new();
        for agent in AGENTS {
            if !self.detected(agent) || self.agent_installed(agent).is_some() {
                continue;
            }
            let place = primary(agent);
            let plan = self.plan_install(&Folder::Place(place));
            if plan.is_empty() {
                continue;
            }
            self.apply(&plan)?;
            installed.push(place);
        }
        installed.sort_by_key(|place| Place::ALL.iter().position(|known| known == place));
        Ok(installed)
    }

    pub fn remove_all(&self) -> Result<(), String> {
        self.apply(&self.plan_remove_all())?;
        self.forget_all_folders()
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

    fn copy(dir: &tempfile::TempDir, relative: &str) -> PathBuf {
        dir.path().join(relative).join("frameever/SKILL.md")
    }

    fn shared() -> Folder {
        Folder::Place(Place::Shared)
    }

    fn claude() -> Folder {
        Folder::Place(Place::Claude)
    }

    fn install(home: &Home, folder: &Folder) {
        home.apply(&home.plan_install(folder)).unwrap();
    }

    fn agent_spec(id: &str) -> &'static AgentSpec {
        agent(id).unwrap()
    }

    fn make_dirs(dir: &tempfile::TempDir, names: &[&str]) {
        for name in names {
            fs::create_dir_all(dir.path().join(name)).unwrap();
        }
    }

    #[test]
    fn places_and_agents_round_trip_through_their_ids() {
        for place in Place::ALL {
            assert_eq!(Place::from_id(place.id()), Some(place));
        }
        assert_eq!(Place::from_id("emacs"), None);
        for spec in AGENTS {
            assert_eq!(agent(spec.id).map(|found| found.id), Some(spec.id));
            assert!(!spec.reads.is_empty());
        }
        assert!(agent("emacs").is_none());
        assert_eq!(primary(agent_spec("cursor")), Place::Shared);
    }

    #[test]
    fn install_writes_one_copy_and_reports_it() {
        let (dir, home) = home();
        let changes = home.plan_install(&claude());
        assert_eq!(
            changes,
            vec![Change {
                path: copy(&dir, ".claude/skills"),
                action: Action::Create
            }]
        );
        assert!(!copy(&dir, ".claude/skills").exists());
        home.apply(&changes).unwrap();
        assert_eq!(
            fs::read_to_string(copy(&dir, ".claude/skills")).unwrap(),
            skill_text()
        );
        assert!(home.installed(&claude()));
        assert_eq!(home.plan_install(&claude())[0].action, Action::Unchanged);
    }

    #[test]
    fn each_place_lives_in_its_own_folder() {
        let (dir, home) = home();
        for place in Place::ALL {
            install(&home, &Folder::Place(place));
        }
        assert!(copy(&dir, ".agents/skills").exists());
        assert!(copy(&dir, ".claude/skills").exists());
        assert!(copy(&dir, ".gemini/config/skills").exists());
    }

    #[test]
    fn installing_shared_reaches_every_shared_reader_but_not_claude_code() {
        let (_dir, home) = home();
        install(&home, &shared());
        let readers: Vec<_> = readers(Place::Shared).collect();
        assert!(readers.len() > 10);
        for spec in readers {
            assert_eq!(
                home.agent_installed(spec),
                Some(Place::Shared),
                "{}",
                spec.id
            );
        }
        assert_eq!(home.agent_installed(agent_spec("claude")), None);
        assert_eq!(home.agent_installed(agent_spec("antigravity")), None);
    }

    #[test]
    fn an_agent_reports_the_first_place_it_reads_that_has_a_copy() {
        let (_dir, home) = home();
        let cursor = agent_spec("cursor");
        install(&home, &claude());
        assert_eq!(home.agent_installed(cursor), Some(Place::Claude));
        install(&home, &shared());
        assert_eq!(home.agent_installed(cursor), Some(Place::Shared));
    }

    #[test]
    fn an_outdated_copy_is_replaced_in_place() {
        let (dir, home) = home();
        write(
            &copy(&dir, ".claude/skills"),
            "---\nname: frameever\ndescription: old\n---\nold body\n",
        );
        assert_eq!(home.plan_install(&claude())[0].action, Action::Replace);
        assert_eq!(home.refresh().unwrap(), 1);
        assert_eq!(
            fs::read_to_string(copy(&dir, ".claude/skills")).unwrap(),
            skill_text()
        );
        assert_eq!(home.refresh().unwrap(), 0);
    }

    #[test]
    fn a_skill_of_someone_else_named_frameever_is_never_touched() {
        let (dir, home) = home();
        let own = "---\nname: something-else\n---\nmine\n";
        let path = copy(&dir, ".agents/skills");
        write(&path, own);
        assert!(!home.installed(&shared()));
        assert_eq!(home.blocked_path(&shared()), Some(path.clone()));
        assert!(home.plan_install(&shared()).is_empty());
        assert!(home.plan_remove(&shared()).is_empty());
        assert_eq!(home.refresh().unwrap(), 0);
        assert!(home.install_detected().unwrap().is_empty());
        home.add_folder(&dir.path().join(".agents/skills")).unwrap();
        home.remove_all().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), own);
        let custom = dir.path().join("elsewhere");
        write(&custom.join("frameever/SKILL.md"), own);
        assert!(home.add_folder(&custom).is_err());
        assert!(home.custom_folders().is_empty());
        assert_eq!(
            fs::read_to_string(custom.join("frameever/SKILL.md")).unwrap(),
            own
        );
    }

    #[test]
    fn remove_takes_the_copy_and_leaves_other_files() {
        let (dir, home) = home();
        install(&home, &claude());
        let sibling = dir.path().join(".claude/skills/other/SKILL.md");
        write(&sibling, "other");
        home.apply(&home.plan_remove(&claude())).unwrap();
        assert!(!copy(&dir, ".claude/skills").exists());
        assert!(!copy(&dir, ".claude/skills").parent().unwrap().exists());
        assert!(sibling.exists());
        assert!(!home.installed(&claude()));
    }

    #[test]
    fn legacy_copies_move_to_shared_on_refresh() {
        let (dir, home) = home();
        let old = skill_text();
        write(&copy(&dir, ".codex/skills"), &old);
        write(&copy(&dir, ".cursor/skills"), &old);
        assert!(home.any_installed());
        assert!(!home.installed(&shared()));
        assert_eq!(home.refresh().unwrap(), 3);
        assert!(!copy(&dir, ".codex/skills").exists());
        assert!(!copy(&dir, ".cursor/skills").exists());
        assert_eq!(
            fs::read_to_string(copy(&dir, ".agents/skills")).unwrap(),
            old
        );
        assert_eq!(home.refresh().unwrap(), 0);
    }

    #[test]
    fn a_legacy_copy_next_to_an_existing_shared_copy_is_just_removed() {
        let (dir, home) = home();
        install(&home, &shared());
        write(&copy(&dir, ".cursor/skills"), &skill_text());
        assert_eq!(home.refresh().unwrap(), 1);
        assert!(!copy(&dir, ".cursor/skills").exists());
        assert!(home.installed(&shared()));
    }

    #[test]
    fn a_foreign_skill_in_a_legacy_folder_stays_put() {
        let (dir, home) = home();
        let own = "---\nname: something-else\n---\nmine\n";
        write(&copy(&dir, ".codex/skills"), own);
        assert!(!home.any_installed());
        assert_eq!(home.refresh().unwrap(), 0);
        assert_eq!(
            fs::read_to_string(copy(&dir, ".codex/skills")).unwrap(),
            own
        );
        assert!(!copy(&dir, ".agents/skills").exists());
    }

    #[test]
    fn a_custom_folder_is_remembered_installed_and_forgotten() {
        let (dir, home) = home();
        let custom = dir.path().join("work/skills");
        home.add_folder(&custom).unwrap();
        home.add_folder(&custom).unwrap();
        let folder = Folder::Custom(custom.clone());
        assert!(home.installed(&folder));
        assert_eq!(home.path(&folder), custom);
        assert_eq!(home.custom_folders(), vec![custom.clone()]);
        assert_eq!(home.folders().last(), Some(&folder));
        assert_eq!(home.folders().len(), Place::ALL.len() + 1);
        assert!(custom.join("frameever/SKILL.md").exists());

        home.remove_folder(&folder).unwrap();
        assert!(!custom.join("frameever/SKILL.md").exists());
        assert!(home.custom_folders().is_empty());
        assert_eq!(home.folders().len(), Place::ALL.len());
    }

    #[test]
    fn a_custom_folder_is_refreshed_with_the_others() {
        let (dir, home) = home();
        let custom = dir.path().join("work/skills");
        home.add_folder(&custom).unwrap();
        write(
            &custom.join("frameever/SKILL.md"),
            "---\nname: frameever\n---\nold\n",
        );
        assert_eq!(home.refresh().unwrap(), 1);
        assert_eq!(
            fs::read_to_string(custom.join("frameever/SKILL.md")).unwrap(),
            skill_text()
        );
    }

    #[test]
    fn a_broken_folder_list_reads_as_empty() {
        let (dir, home) = home();
        write(&dir.path().join(FOLDERS_FILE), "{not json");
        assert!(home.custom_folders().is_empty());
        home.remember_folder(&dir.path().join("a")).unwrap();
        assert_eq!(home.custom_folders(), vec![dir.path().join("a")]);
    }

    #[test]
    fn adding_the_path_of_a_built_in_place_does_not_make_it_custom() {
        let (dir, home) = home();
        home.add_folder(&dir.path().join(".agents/skills")).unwrap();
        assert!(home.installed(&shared()));
        assert!(home.custom_folders().is_empty());
    }

    #[test]
    fn install_detected_installs_only_where_a_detected_agent_reads() {
        let (dir, home) = home();
        make_dirs(&dir, &[".claude", ".cursor", ".junie"]);
        let installed = home.install_detected().unwrap();
        assert_eq!(installed, vec![Place::Shared, Place::Claude]);
        assert!(copy(&dir, ".claude/skills").exists());
        assert!(copy(&dir, ".agents/skills").exists());
        assert!(!copy(&dir, ".gemini/config/skills").exists());
        assert!(!copy(&dir, ".cursor/skills").exists());
        assert!(home.install_detected().unwrap().is_empty());
    }

    #[test]
    fn install_detected_does_nothing_without_agents() {
        let (dir, home) = home();
        assert!(!home.any_detected());
        assert!(home.install_detected().unwrap().is_empty());
        assert!(!dir.path().join(".agents").exists());
    }

    #[test]
    fn install_detected_gives_a_cursor_only_machine_one_copy() {
        let (dir, home) = home();
        make_dirs(&dir, &[".cursor"]);
        assert_eq!(home.install_detected().unwrap(), vec![Place::Shared]);
        assert!(!copy(&dir, ".claude/skills").exists());
    }

    #[test]
    fn antigravity_is_detected_and_served_by_its_own_folder() {
        let (dir, home) = home();
        make_dirs(&dir, &[".gemini/antigravity"]);
        assert!(home.detected(agent_spec("antigravity")));
        assert!(home.detected(agent_spec("gemini")));
        let installed = home.install_detected().unwrap();
        assert_eq!(installed, vec![Place::Shared, Place::Antigravity]);
    }

    #[test]
    fn codex_home_counts_as_a_detected_codex() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let home = Home {
            root: dir.path().join("home"),
            codex: elsewhere,
        };
        assert!(home.detected(agent_spec("codex")));
        assert!(home.any_detected());
    }

    #[test]
    fn remove_all_takes_every_copy_including_legacy_and_custom() {
        let (dir, home) = home();
        for place in Place::ALL {
            install(&home, &Folder::Place(place));
        }
        let custom = dir.path().join("work/skills");
        home.add_folder(&custom).unwrap();
        write(&copy(&dir, ".codex/skills"), &skill_text());
        write(&copy(&dir, ".cursor/skills"), &skill_text());
        let sibling = dir.path().join(".claude/skills/other/SKILL.md");
        write(&sibling, "other");
        assert!(!home.plan_remove_all().is_empty());

        home.remove_all().unwrap();
        for relative in [
            ".agents/skills",
            ".claude/skills",
            ".gemini/config/skills",
            ".codex/skills",
            ".cursor/skills",
        ] {
            assert!(!copy(&dir, relative).exists(), "{relative}");
        }
        assert!(!custom.join("frameever/SKILL.md").exists());
        assert!(home.custom_folders().is_empty());
        assert!(!home.any_installed());
        assert!(sibling.exists());
    }
}
