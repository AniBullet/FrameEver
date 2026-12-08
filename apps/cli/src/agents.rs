use std::{io::IsTerminal, path::PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use frameever_cli_install::agent_skill::{self, Agent, Change, Home};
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
    /// Install the FrameEver skill for one agent
    Install(InstallArgs),
    /// Remove the FrameEver skill from one agent, or from every agent
    Remove(RemoveArgs),
}

#[derive(Clone, Copy, ValueEnum)]
enum AgentTarget {
    Codex,
    Claude,
    Cursor,
}

impl AgentTarget {
    fn agent(self) -> Agent {
        match self {
            AgentTarget::Codex => Agent::Codex,
            AgentTarget::Claude => Agent::Claude,
            AgentTarget::Cursor => Agent::Cursor,
        }
    }
}

#[derive(Args)]
struct InstallArgs {
    #[arg(long, value_enum)]
    target: AgentTarget,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct RemoveArgs {
    #[arg(long, value_enum)]
    target: Option<AgentTarget>,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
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
    target: &'static str,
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

struct Job {
    target: &'static str,
    changes: Vec<Change>,
    dry_run: bool,
    yes: bool,
    format: OutputFormat,
    done: &'static str,
}

impl Job {
    fn run(self, home: &Home) -> Result<(), String> {
        let changes = planned(&self.changes);
        let result = |applied: bool| InstallResult {
            target: self.target,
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
        home.apply(&self.changes)?;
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

impl AgentsArgs {
    pub fn run(self, global_json: bool) -> Result<(), String> {
        let format = match &self.command {
            AgentsCommands::Install(args) => resolve_format(global_json, args.format),
            AgentsCommands::Remove(args) => resolve_format(global_json, args.format),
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
            AgentsCommands::Install(args) => Job {
                target: args.target.agent().id(),
                changes: home.plan_install(args.target.agent())?,
                dry_run: args.dry_run,
                yes: args.yes,
                format,
                done: "Installed the FrameEver skill",
            }
            .run(&home),
            AgentsCommands::Remove(args) => {
                let agents = match args.target {
                    Some(target) => vec![target.agent()],
                    None => agent_skill::Agent::ALL.to_vec(),
                };
                Job {
                    target: args.target.map_or("all", |target| target.agent().id()),
                    changes: agents
                        .into_iter()
                        .flat_map(|agent| home.plan_remove(agent))
                        .collect(),
                    dry_run: args.dry_run,
                    yes: args.yes,
                    format,
                    done: "Removed the FrameEver skill",
                }
                .run(&home)
            }
        }
    }
}
