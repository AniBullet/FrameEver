use std::{io::IsTerminal, path::PathBuf};

use clap::{Args, Subcommand};
use frameever_cli_install::agent_skill::{self, AGENTS, Change, Folder, Home, Place};
use serde::Serialize;
use serde_json::json;

use crate::{OutputFormat, resolve_format, write_json};

#[derive(Args)]
pub struct AgentsArgs {
    #[command(subcommand)]
    command: AgentsCommands,
}

#[derive(Subcommand)]
enum AgentsCommands {
    /// Install the FrameEver skill into a skills folder
    Install(InstallArgs),
    /// Remove the FrameEver skill from one folder, or from every folder
    Remove(RemoveArgs),
    /// List the skills folders, the agents and where each agent finds the skill
    List(ListArgs),
}

#[derive(Args)]
struct InstallArgs {
    /// A folder id (agents, claude, antigravity) or an agent id (codex, cursor, ...)
    #[arg(long, required_unless_present = "folder", conflicts_with = "folder")]
    target: Option<String>,
    /// A skills folder of your own; FrameEver remembers it
    #[arg(long)]
    folder: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct RemoveArgs {
    /// A folder id (agents, claude, antigravity) or an agent id (codex, cursor, ...)
    #[arg(long, conflicts_with = "folder")]
    target: Option<String>,
    /// A skills folder of your own
    #[arg(long)]
    folder: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct ListArgs {
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

fn resolve_target(id: &str) -> Result<Folder, String> {
    if let Some(place) = Place::from_id(id) {
        return Ok(Folder::Place(place));
    }
    if let Some(spec) = agent_skill::agent(id) {
        return Ok(Folder::Place(agent_skill::primary(spec)));
    }
    let valid: Vec<&str> = Place::ALL
        .iter()
        .map(|place| place.id())
        .chain(AGENTS.iter().map(|spec| spec.id))
        .collect();
    Err(format!(
        "Unknown target '{id}'. Use one of: {}",
        valid.join(", ")
    ))
}

fn absolute(path: &std::path::Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|error| error.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlannedChange {
    path: PathBuf,
    action: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallResult {
    target: String,
    dry_run: bool,
    applied: bool,
    changes: Vec<PlannedChange>,
}

fn planned(changes: &[Change]) -> Vec<PlannedChange> {
    changes
        .iter()
        .map(|change| PlannedChange {
            path: change.path.clone(),
            action: change.action.id(),
        })
        .collect()
}

fn confirm() -> Result<(), String> {
    if !std::io::stdin().is_terminal() {
        return Err("Non-interactive installation requires --yes".to_string());
    }
    eprint!("Apply these changes? [y/N] ");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|error| error.to_string())?;
    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err("Cancelled".to_string());
    }
    Ok(())
}

enum Finish {
    Apply,
    AddFolder(PathBuf),
    RemoveFolder(Folder),
    RemoveAll,
}

struct Job {
    target: String,
    changes: Vec<Change>,
    finish: Finish,
    dry_run: bool,
    yes: bool,
    format: OutputFormat,
    done: &'static str,
}

impl Job {
    fn run(self, home: &Home) -> Result<(), String> {
        let changes = planned(&self.changes);
        let result = |applied: bool| InstallResult {
            target: self.target.clone(),
            dry_run: self.dry_run,
            applied,
            changes: planned(&self.changes),
        };
        if self.dry_run {
            return match self.format {
                OutputFormat::Json => write_json(&result(false)),
                OutputFormat::Text => print_changes(&changes),
            };
        }
        if self.format == OutputFormat::Text {
            print_changes(&changes)?;
        } else if !self.yes {
            eprintln!(
                "{}",
                serde_json::to_string_pretty(&changes).map_err(|error| error.to_string())?
            );
        }
        if !self.yes {
            confirm()?;
        }
        match &self.finish {
            Finish::Apply => home.apply(&self.changes)?,
            Finish::AddFolder(path) => home.add_folder(path)?,
            Finish::RemoveFolder(folder) => home.remove_folder(folder)?,
            Finish::RemoveAll => home.remove_all()?,
        }
        match self.format {
            OutputFormat::Json => write_json(&result(true)),
            OutputFormat::Text => {
                println!("{} for {}.", self.done, self.target);
                Ok(())
            }
        }
    }
}

fn print_changes(changes: &[PlannedChange]) -> Result<(), String> {
    for change in changes {
        println!("{}: {}", change.action, change.path.display());
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderInfo {
    id: &'static str,
    path: PathBuf,
    installed: bool,
    readers: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentInfo {
    id: &'static str,
    label: &'static str,
    detected: bool,
    installed_through: Option<&'static str>,
}

#[derive(Serialize)]
struct Listing {
    folders: Vec<FolderInfo>,
    agents: Vec<AgentInfo>,
}

fn listing(home: &Home) -> Listing {
    Listing {
        folders: home
            .folders()
            .iter()
            .map(|folder| match folder {
                Folder::Place(place) => FolderInfo {
                    id: place.id(),
                    path: home.path(folder),
                    installed: home.installed(folder),
                    readers: agent_skill::readers(*place).map(|spec| spec.id).collect(),
                },
                Folder::Custom(path) => FolderInfo {
                    id: "custom",
                    path: path.clone(),
                    installed: home.installed(folder),
                    readers: Vec::new(),
                },
            })
            .collect(),
        agents: AGENTS
            .iter()
            .map(|spec| AgentInfo {
                id: spec.id,
                label: spec.label,
                detected: home.detected(spec),
                installed_through: home.agent_installed(spec).map(Place::id),
            })
            .collect(),
    }
}

fn print_listing(listing: &Listing) {
    println!("Folders");
    for folder in &listing.folders {
        let state = if folder.installed {
            "installed"
        } else {
            "not installed"
        };
        println!("  {} ({state}): {}", folder.id, folder.path.display());
    }
    println!("Agents");
    for agent in &listing.agents {
        let found = if agent.detected { "found" } else { "not found" };
        let through = agent
            .installed_through
            .map_or("no skill".to_string(), |place| format!("skill via {place}"));
        println!("  {} ({found}): {through}", agent.id);
    }
}

fn blocked(home: &Home, folder: &Folder) -> Result<(), String> {
    match home.blocked_path(folder) {
        Some(path) => Err(format!(
            "{} already holds a skill named frameever that FrameEver didn't write",
            path.display()
        )),
        None => Ok(()),
    }
}

impl AgentsArgs {
    pub fn run(self, global_json: bool) -> Result<(), String> {
        let format = match &self.command {
            AgentsCommands::Install(args) => resolve_format(global_json, args.format),
            AgentsCommands::Remove(args) => resolve_format(global_json, args.format),
            AgentsCommands::List(args) => resolve_format(global_json, args.format),
        };
        let result = self.run_inner(format);
        if let Err(error) = &result
            && format == OutputFormat::Json
        {
            let _ = write_json(&json!({ "error": error }));
        }
        result
    }

    fn run_inner(self, format: OutputFormat) -> Result<(), String> {
        let home = Home::current()?;
        match self.command {
            AgentsCommands::Install(args) => {
                let (target, folder, finish) = match (&args.target, &args.folder) {
                    (Some(id), None) => (id.clone(), resolve_target(id)?, Finish::Apply),
                    (None, Some(path)) => {
                        let path = absolute(path)?;
                        (
                            "custom".to_string(),
                            Folder::Custom(path.clone()),
                            Finish::AddFolder(path),
                        )
                    }
                    _ => return Err("Pass exactly one of --target and --folder".to_string()),
                };
                blocked(&home, &folder)?;
                Job {
                    target,
                    changes: home.plan_install(&folder),
                    finish,
                    dry_run: args.dry_run,
                    yes: args.yes,
                    format,
                    done: "Installed the FrameEver skill",
                }
                .run(&home)
            }
            AgentsCommands::Remove(args) => {
                let (target, changes, finish) = match (&args.target, &args.folder) {
                    (Some(id), None) => {
                        let folder = resolve_target(id)?;
                        (id.clone(), home.plan_remove(&folder), Finish::Apply)
                    }
                    (None, Some(path)) => {
                        let folder = Folder::Custom(absolute(path)?);
                        (
                            "custom".to_string(),
                            home.plan_remove(&folder),
                            Finish::RemoveFolder(folder),
                        )
                    }
                    _ => ("all".to_string(), home.plan_remove_all(), Finish::RemoveAll),
                };
                Job {
                    target,
                    changes,
                    finish,
                    dry_run: args.dry_run,
                    yes: args.yes,
                    format,
                    done: "Removed the FrameEver skill",
                }
                .run(&home)
            }
            AgentsCommands::List(_) => {
                let listing = listing(&home);
                match format {
                    OutputFormat::Json => write_json(&listing),
                    OutputFormat::Text => {
                        print_listing(&listing);
                        Ok(())
                    }
                }
            }
        }
    }
}
