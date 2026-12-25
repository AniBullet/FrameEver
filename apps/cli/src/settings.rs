use clap::{Args, Subcommand};
use frameever_utils::{
    setting_catalog::{SETTINGS, Setting, setting},
    storage::{change_settings, settings_file},
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{OutputFormat, finish_json, resolve_format, write_json};

#[derive(Args)]
pub struct SettingsArgs {
    #[command(subcommand)]
    command: SettingsCommands,
}

#[derive(Subcommand)]
enum SettingsCommands {
    #[command(about = "List the settings with their values and what each accepts")]
    List(ListArgs),
    #[command(about = "Show one setting")]
    Get(NameArgs),
    #[command(about = "Change one setting")]
    Set(SetArgs),
    #[command(about = "Put one setting back to its default")]
    Reset(NameArgs),
}

#[derive(Args)]
struct ListArgs {
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct NameArgs {
    #[arg(help = "Name of the setting, as `frameever settings list` shows it")]
    name: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct SetArgs {
    #[arg(help = "Name of the setting, as `frameever settings list` shows it")]
    name: String,
    #[arg(help = "The new value")]
    value: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    name: &'static str,
    value: Value,
    default: Value,
    accepts: String,
    does: &'static str,
}

impl Row {
    fn of(setting: &'static Setting, store: &Map<String, Value>) -> Self {
        Self {
            name: setting.name,
            value: setting.value(store),
            default: setting.default(),
            accepts: setting.accepts(),
            does: setting.does,
        }
    }
}

fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "not set".to_string(),
        value => value.to_string(),
    }
}

fn print(row: &Row) {
    println!("{} = {}  ({})", row.name, plain(&row.value), row.accepts);
    println!("    {}", row.does);
}

fn find(name: &str) -> Result<&'static Setting, String> {
    setting(name).ok_or_else(|| {
        format!(
            "There is no setting '{name}' for commands. See `frameever settings list`; the others are changed in FrameEver by the person"
        )
    })
}

fn store() -> Map<String, Value> {
    match crate::automation::load_desktop_store_value() {
        Some(Value::Object(store)) => store,
        _ => Map::new(),
    }
}

fn changed(
    name: &str,
    format: OutputFormat,
    change: impl FnOnce(&Setting, &mut Map<String, Value>) -> Result<(), String>,
) -> Result<(), String> {
    let setting = find(name)?;
    let row = change_settings(&settings_file(), |store| {
        change(setting, store)?;
        Ok(Row::of(setting, store))
    })?;
    match format {
        OutputFormat::Json => write_json(&row),
        OutputFormat::Text => {
            print(&row);
            Ok(())
        }
    }
}

impl SettingsArgs {
    pub fn run(self, json: bool) -> Result<(), String> {
        match self.command {
            SettingsCommands::List(args) => {
                let format = resolve_format(json, args.format);
                let store = store();
                let rows: Vec<_> = SETTINGS
                    .iter()
                    .map(|setting| Row::of(setting, &store))
                    .collect();
                match format {
                    OutputFormat::Json => write_json(&rows),
                    OutputFormat::Text => {
                        rows.iter().for_each(print);
                        Ok(())
                    }
                }
            }
            SettingsCommands::Get(args) => {
                let format = resolve_format(json, args.format);
                finish_json(
                    format,
                    find(&args.name).and_then(|setting| {
                        let row = Row::of(setting, &store());
                        match format {
                            OutputFormat::Json => write_json(&row),
                            OutputFormat::Text => {
                                print(&row);
                                Ok(())
                            }
                        }
                    }),
                )
            }
            SettingsCommands::Set(args) => {
                let format = resolve_format(json, args.format);
                finish_json(
                    format,
                    changed(&args.name, format, |setting, store| {
                        setting.change(store, &args.value)
                    }),
                )
            }
            SettingsCommands::Reset(args) => {
                let format = resolve_format(json, args.format);
                finish_json(
                    format,
                    changed(&args.name, format, |setting, store| {
                        setting.reset(store);
                        Ok(())
                    }),
                )
            }
        }
    }
}
