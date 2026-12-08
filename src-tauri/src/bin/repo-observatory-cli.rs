use std::path::PathBuf;
use std::process::ExitCode;

use serde::Serialize;

use repo_observatory::contracts::DiffMode;
use repo_observatory::error::AppError;
use repo_observatory::git::DiffRequest;
use repo_observatory::groups;
use repo_observatory::mcp;
use repo_observatory::query::{self, OverviewFilter, QueryContext};

const USAGE: &str = "Usage: repo-observatory-cli <command> [options]

Commands:
  overview   Repository overview
  report     Alignment and hygiene report
  repo       Repository detail
  diff       Repository diff
  agents     Active coding agent sessions
  groups     Configured repository groups
  mcp        MCP stdio server (JSON-RPC 2.0)

Global options:
  -h, --help      Show this help
  -V, --version   Show the version

Use \"repo-observatory-cli <command> --help\" for command options.";

const OVERVIEW_USAGE: &str = "Usage: repo-observatory-cli overview [options]

Options:
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --filter <FILTER>  all | dirty | align | agents | conflicts
  --query <TEXT>     Filter by name, identifier, path, branch, or upstream
  --group <GROUP>    Restrict to a configured repository group
  --no-agents        Do not inspect active agent sessions
  --json             JSON output
  -h, --help         Show this help";

const REPORT_USAGE: &str = "Usage: repo-observatory-cli report [options]

Options:
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --group <GROUP>    Restrict to a configured repository group
  --no-agents        Do not inspect active agent sessions
  --json             JSON output
  -h, --help         Show this help";

const GROUPS_USAGE: &str = "Usage: repo-observatory-cli groups [options]

Options:
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --json             JSON output
  -h, --help         Show this help";

const REPO_USAGE: &str = "Usage: repo-observatory-cli repo <repository> [options]

Options:
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --json             JSON output
  -h, --help         Show this help";

const DIFF_USAGE: &str = "Usage: repo-observatory-cli diff <repository> [options]

Options:
  --mode <MODE>      unstaged | staged | untracked | compare (default: unstaged)
  --file <PATH>      Path relative to the repository
  --ref <REFERENCE>  Comparison reference (compare mode only)
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --json             JSON output
  -h, --help         Show this help";

const AGENTS_USAGE: &str = "Usage: repo-observatory-cli agents [options]

Options:
  --root <DIR>       Override the configured root
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  --group <GROUP>    Restrict to a configured repository group
  --json             JSON output
  -h, --help         Show this help";

const MCP_USAGE: &str = "Usage: repo-observatory-cli mcp [options]

Options:
  --data-dir <DIR>   Data directory (settings.json, activity.json)
  -h, --help         Show this help

MCP stdio server: JSON-RPC 2.0, one response per line on stdout, diagnostics on stderr.";

struct CliError {
    message: String,
    code: u8,
}

impl CliError {
    fn usage(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 2,
        }
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 1,
        }
    }
}

#[derive(Default)]
struct CommonOptions {
    root: Option<PathBuf>,
    data_dir: Option<PathBuf>,
}

enum Command {
    Help(Option<&'static str>),
    Version,
    Overview {
        options: CommonOptions,
        filter: OverviewFilter,
        query: Option<String>,
        group: Option<String>,
        include_agents: bool,
        json: bool,
    },
    Report {
        options: CommonOptions,
        include_agents: bool,
        group: Option<String>,
        json: bool,
    },
    Repo {
        options: CommonOptions,
        repository: String,
        json: bool,
    },
    Diff {
        options: CommonOptions,
        repository: String,
        mode: DiffMode,
        file: Option<String>,
        reference: Option<String>,
        json: bool,
    },
    Agents {
        options: CommonOptions,
        group: Option<String>,
        json: bool,
    },
    Groups {
        options: CommonOptions,
        json: bool,
    },
    Mcp {
        data_dir: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|value| {
            value
                .into_string()
                .map_err(|_| CliError::usage("Non-UTF-8 argument."))
        })
        .collect()
    {
        Ok(raw) => raw,
        Err(error) => return fail(error),
    };
    let command = match parse_args(&raw) {
        Ok(command) => command,
        Err(error) => return fail(error),
    };
    match run(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(error),
    }
}

fn fail(error: CliError) -> ExitCode {
    eprintln!("{}", error.message);
    if error.code == 2 {
        eprintln!("Use \"repo-observatory-cli --help\".");
    }
    ExitCode::from(error.code)
}

fn parse_args(raw: &[String]) -> Result<Command, CliError> {
    let Some(first) = raw.first() else {
        return Err(CliError::usage("No command provided."));
    };
    let rest = &raw[1..];
    match first.as_str() {
        "-h" | "--help" => Ok(Command::Help(None)),
        "-V" | "--version" => Ok(Command::Version),
        "overview" => parse_overview(rest),
        "report" => parse_report(rest),
        "repo" => parse_repo(rest),
        "diff" => parse_diff(rest),
        "agents" => parse_agents(rest),
        "groups" => parse_groups(rest),
        "mcp" => parse_mcp(rest),
        _ => Err(CliError::usage("Unknown command.")),
    }
}

fn parse_overview(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut filter = OverviewFilter::All;
    let mut query = None;
    let mut group = None;
    let mut include_agents = true;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--filter" => {
                let value = next_value(args, &mut index, "--filter")?;
                filter = OverviewFilter::parse(&value).ok_or_else(|| {
                    CliError::usage("Invalid filter. Values: all, dirty, align, agents, conflicts.")
                })?;
            }
            "--query" => query = Some(next_query_value(args, &mut index)?),
            value if value.starts_with("--query=") => {
                query = Some(value["--query=".len()..].to_string())
            }
            "--group" => group = Some(next_group_value(args, &mut index)?),
            value if value.starts_with("--group=") => {
                group = Some(parse_group_value(&value["--group=".len()..])?)
            }
            "--no-agents" => include_agents = false,
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(OVERVIEW_USAGE))),
            other => return Err(unknown_argument(other)),
        }
        index += 1;
    }
    Ok(Command::Overview {
        options,
        filter,
        query,
        group,
        include_agents,
        json,
    })
}

fn parse_report(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut include_agents = true;
    let mut group = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--group" => group = Some(next_group_value(args, &mut index)?),
            value if value.starts_with("--group=") => {
                group = Some(parse_group_value(&value["--group=".len()..])?)
            }
            "--no-agents" => include_agents = false,
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(REPORT_USAGE))),
            other => return Err(unknown_argument(other)),
        }
        index += 1;
    }
    Ok(Command::Report {
        options,
        include_agents,
        group,
        json,
    })
}

fn parse_repo(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut repository = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(REPO_USAGE))),
            other if other.starts_with('-') => return Err(unknown_argument(other)),
            other => {
                if repository.is_some() {
                    return Err(CliError::usage("Unexpected argument for repo."));
                }
                repository = Some(other.to_string());
            }
        }
        index += 1;
    }
    let repository = repository.ok_or_else(|| CliError::usage("Repository name or id required."))?;
    Ok(Command::Repo {
        options,
        repository,
        json,
    })
}

fn parse_diff(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut repository = None;
    let mut mode = DiffMode::Unstaged;
    let mut file = None;
    let mut reference = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--mode" => {
                let value = next_value(args, &mut index, "--mode")?;
                mode = DiffMode::parse(&value).ok_or_else(|| {
                    CliError::usage("Invalid mode. Values: unstaged, staged, untracked, compare.")
                })?;
            }
            "--file" => file = Some(next_value(args, &mut index, "--file")?),
            "--ref" => reference = Some(next_value(args, &mut index, "--ref")?),
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(DIFF_USAGE))),
            other if other.starts_with('-') => return Err(unknown_argument(other)),
            other => {
                if repository.is_some() {
                    return Err(CliError::usage("Unexpected argument for diff."));
                }
                repository = Some(other.to_string());
            }
        }
        index += 1;
    }
    let repository = repository.ok_or_else(|| CliError::usage("Repository name or id required."))?;
    if mode == DiffMode::Compare && reference.is_none() {
        return Err(CliError::usage("--ref is required with --mode compare."));
    }
    if mode != DiffMode::Compare && reference.is_some() {
        return Err(CliError::usage("--ref requires --mode compare."));
    }
    Ok(Command::Diff {
        options,
        repository,
        mode,
        file,
        reference,
        json,
    })
}

fn parse_agents(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut group = None;
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--group" => group = Some(next_group_value(args, &mut index)?),
            value if value.starts_with("--group=") => {
                group = Some(parse_group_value(&value["--group=".len()..])?)
            }
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(AGENTS_USAGE))),
            other => return Err(unknown_argument(other)),
        }
        index += 1;
    }
    Ok(Command::Agents {
        options,
        group,
        json,
    })
}

fn parse_groups(args: &[String]) -> Result<Command, CliError> {
    let mut options = CommonOptions::default();
    let mut json = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => options.root = Some(PathBuf::from(next_value(args, &mut index, "--root")?)),
            "--data-dir" => {
                options.data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "--json" => json = true,
            "-h" | "--help" => return Ok(Command::Help(Some(GROUPS_USAGE))),
            other => return Err(unknown_argument(other)),
        }
        index += 1;
    }
    Ok(Command::Groups { options, json })
}

/// Group references are validated on the raw value by the shared settings helper. Unknown names
/// are left to the query engine, whose error message never echoes the submitted value.
fn parse_group_value(value: &str) -> Result<String, CliError> {
    groups::parse_group_reference(value)
        .map(|trimmed| trimmed.to_string())
        .ok_or_else(|| CliError::usage("Invalid group name."))
}

fn parse_mcp(args: &[String]) -> Result<Command, CliError> {
    let mut data_dir = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--data-dir" => {
                data_dir = Some(PathBuf::from(next_value(args, &mut index, "--data-dir")?))
            }
            "-h" | "--help" => return Ok(Command::Help(Some(MCP_USAGE))),
            other => return Err(unknown_argument(other)),
        }
        index += 1;
    }
    Ok(Command::Mcp { data_dir })
}

/// Query text may legitimately start with `-`. A following known option still means the value
/// is missing, while any other dashed token is accepted as the search text.
fn next_query_value(args: &[String], index: &mut usize) -> Result<String, CliError> {
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(CliError::usage("Missing value for --query."));
    };
    if is_known_option(value) {
        return Err(CliError::usage("Missing value for --query."));
    }
    Ok(value.clone())
}

fn is_known_option(value: &str) -> bool {
    matches!(
        value,
        "--root"
            | "--data-dir"
            | "--filter"
            | "--query"
            | "--group"
            | "--no-agents"
            | "--json"
            | "-h"
            | "--help"
    ) || value.starts_with("--query=")
}

/// Group labels may legitimately start with `-`. A following known option still means the value
/// is missing, while any other dashed token is accepted as the label. `--group=<label>`
/// disambiguates labels that collide with known option names.
fn next_group_value(args: &[String], index: &mut usize) -> Result<String, CliError> {
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(CliError::usage("Missing value for --group."));
    };
    if is_known_option(value) || value.starts_with("--group=") {
        return Err(CliError::usage("Missing value for --group."));
    }
    parse_group_value(value)
}

fn next_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, CliError> {
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(CliError::usage(format!("Missing value for {flag}.")));
    };
    if value.starts_with('-') || (value.is_empty() && flag != "--query") {
        return Err(CliError::usage(format!("Missing value for {flag}.")));
    }
    Ok(value.clone())
}

fn unknown_argument(_argument: &str) -> CliError {
    CliError::usage("Unknown option or argument.")
}

async fn run(command: Command) -> Result<(), CliError> {
    match command {
        Command::Help(usage) => {
            println!("{}", usage.unwrap_or(USAGE));
            Ok(())
        }
        Command::Version => {
            println!("repo-observatory-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::Overview {
            options,
            filter,
            query: search,
            group,
            include_agents,
            json,
        } => {
            let context = load_context(&options)?;
            let overview = context
                .overview(filter, search.as_deref(), include_agents, group.as_deref())
                .await
                .map_err(runtime_error)?;
            if json {
                print_json(&overview)
            } else {
                print!("{}", query::format_overview(&overview));
                Ok(())
            }
        }
        Command::Report {
            options,
            include_agents,
            group,
            json,
        } => {
            let context = load_context(&options)?;
            let report = context
                .alignment_report(include_agents, group.as_deref())
                .await
                .map_err(runtime_error)?;
            if json {
                print_json(&report)
            } else {
                print!("{}", query::format_report(&report));
                Ok(())
            }
        }
        Command::Repo {
            options,
            repository,
            json,
        } => {
            let context = load_context(&options)?;
            let detail = context.repo(&repository).await.map_err(runtime_error)?;
            if json {
                print_json(&detail)
            } else {
                print!("{}", query::format_repo(&detail));
                Ok(())
            }
        }
        Command::Diff {
            options,
            repository,
            mode,
            file,
            reference,
            json,
        } => {
            let context = load_context(&options)?;
            let result = context
                .diff(
                    &repository,
                    DiffRequest {
                        mode,
                        path: file,
                        reference,
                    },
                )
                .await
                .map_err(runtime_error)?;
            if json {
                print_json(&result)
            } else {
                if result.binary {
                    eprintln!("[Binary diff omitted]");
                }
                if result.truncated {
                    eprintln!("[Diff truncated]");
                }
                print!("{}", result.patch);
                if !result.patch.is_empty() && !result.patch.ends_with('\n') {
                    println!();
                }
                Ok(())
            }
        }
        Command::Agents {
            options,
            group,
            json,
        } => {
            let context = load_context(&options)?;
            let agents = context
                .active_agents(group.as_deref())
                .await
                .map_err(runtime_error)?;
            if json {
                print_json(&agents)
            } else {
                print!("{}", query::format_agents(&agents));
                Ok(())
            }
        }
        Command::Groups { options, json } => {
            let context = load_context(&options)?;
            let groups = context.list_groups();
            if json {
                print_json(&groups)
            } else {
                print!("{}", query::format_groups(&groups));
                Ok(())
            }
        }
        Command::Mcp { data_dir } => mcp::run(data_dir.as_deref()).await.map_err(runtime_error),
    }
}

fn load_context(options: &CommonOptions) -> Result<QueryContext, CliError> {
    QueryContext::load(options.data_dir.as_deref(), options.root.as_deref()).map_err(runtime_error)
}

fn runtime_error(error: AppError) -> CliError {
    CliError::runtime(error.message().to_string())
}

fn print_json<T: Serialize>(value: &T) -> Result<(), CliError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|_| CliError::runtime("The JSON output could not be produced."))?;
    println!("{text}");
    Ok(())
}
