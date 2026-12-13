use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::contracts::DiffMode;
use crate::error::AppError;
use crate::git::DiffRequest;
use crate::groups;
use crate::query::{OverviewFilter, QueryContext};

/// Hard cap for one newline-delimited JSON-RPC message. Longer lines are discarded up to the next
/// newline and reported as a parse error, so a malformed client cannot grow memory without bound.
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// One extra byte lets a CRLF line carry its `\r` outside the 1 MiB content budget.
const MAX_RAW_LINE_BYTES: usize = MAX_LINE_BYTES + 1;
const MAX_QUERY_CHARS: usize = 4_096;
const MAX_PATH_CHARS: usize = 4_096;

const PROTOCOL_FALLBACK: &str = "2025-03-26";
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-03-26", "2025-06-18", "2025-11-25"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Runs the read-only MCP server over stdin/stdout until EOF. No data directory file is touched
/// before a `tools/call` executes; diagnostics never reach stdout.
pub async fn run(data_dir: Option<&Path>) -> Result<(), AppError> {
    serve(data_dir)
        .await
        .map_err(|_| AppError::new("The MCP stdio server stopped on an input/output error"))
}

struct ServerState {
    data_dir: Option<PathBuf>,
    protocol_version: &'static str,
}

enum BoundedLine {
    Line(Vec<u8>),
    TooLong,
}

async fn serve(data_dir: Option<&Path>) -> std::io::Result<()> {
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut writer = tokio::io::BufWriter::new(tokio::io::stdout());
    let mut state = ServerState {
        data_dir: data_dir.map(Path::to_path_buf),
        protocol_version: PROTOCOL_FALLBACK,
    };

    while let Some(bounded) = read_bounded_line(&mut reader).await? {
        match bounded {
            BoundedLine::TooLong => {
                write_message(
                    &mut writer,
                    &error_response(
                        Value::Null,
                        PARSE_ERROR,
                        "JSON-RPC line too long (maximum 1 MiB)",
                    ),
                )
                .await?;
            }
            BoundedLine::Line(bytes) => {
                match serde_json::from_slice::<Value>(&bytes) {
                    Ok(value) => handle_message(&mut state, value, &mut writer).await?,
                    Err(_) => {
                        write_message(
                            &mut writer,
                            &error_response(Value::Null, PARSE_ERROR, "Invalid JSON"),
                        )
                        .await?;
                    }
                }
            }
        }
    }
    writer.flush().await
}

/// Reads one bounded line using `fill_buf`/`consume` only. A trailing CR is removed, a final line
/// without newline is accepted at EOF, and an oversized line is drained through its newline.
async fn read_bounded_line<R>(reader: &mut R) -> std::io::Result<Option<BoundedLine>>
where
    R: AsyncBufRead + Unpin,
{
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let (has_newline, chunk_len) = {
            let buffer = reader.fill_buf().await?;
            if buffer.is_empty() {
                if too_long {
                    return Ok(Some(BoundedLine::TooLong));
                }
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.len() > MAX_LINE_BYTES {
                    return Ok(Some(BoundedLine::TooLong));
                }
                if line.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(BoundedLine::Line(std::mem::take(&mut line))));
            }
            match buffer.iter().position(|byte| *byte == b'\n') {
                Some(index) => {
                    if !too_long {
                        if line.len() + index > MAX_RAW_LINE_BYTES {
                            too_long = true;
                            line.clear();
                        } else {
                            line.extend_from_slice(&buffer[..index]);
                        }
                    }
                    (true, index + 1)
                }
                None => {
                    if !too_long {
                        if line.len() + buffer.len() > MAX_RAW_LINE_BYTES {
                            too_long = true;
                            line.clear();
                        } else {
                            line.extend_from_slice(buffer);
                        }
                    }
                    (false, buffer.len())
                }
            }
        };
        reader.consume(chunk_len);
        if has_newline {
            if too_long {
                return Ok(Some(BoundedLine::TooLong));
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.len() > MAX_LINE_BYTES {
                return Ok(Some(BoundedLine::TooLong));
            }
            return Ok(Some(BoundedLine::Line(line)));
        }
    }
}

async fn handle_message<W>(state: &mut ServerState, value: Value, writer: &mut W) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    match value {
        Value::Array(items) if items.is_empty() => {
            write_message(
                writer,
                &error_response(Value::Null, INVALID_REQUEST, "Empty JSON-RPC batch"),
            )
            .await
        }
        Value::Array(items) => {
            let mut started = false;
            for item in items {
                if let Some(response) = handle_single(state, item).await {
                    if !started {
                        writer.write_all(b"[").await?;
                        started = true;
                    } else {
                        writer.write_all(b",").await?;
                    }
                    write_json(writer, &response).await?;
                }
            }
            if started {
                writer.write_all(b"]\n").await?;
                writer.flush().await?;
            }
            Ok(())
        }
        single => {
            if let Some(response) = handle_single(state, single).await {
                write_message(writer, &response).await?;
            }
            Ok(())
        }
    }
}

/// Processes one JSON-RPC message. Returns `None` for a valid notification, which is never
/// answered, including inside a batch.
async fn handle_single(state: &mut ServerState, value: Value) -> Option<Value> {
    let Value::Object(mut object) = value else {
        return Some(error_response(
            Value::Null,
            INVALID_REQUEST,
            "Invalid JSON-RPC request",
        ));
    };

    let has_id = object.contains_key("id");
    let id = match object.remove("id") {
        Some(Value::String(value)) => Value::String(value),
        Some(Value::Number(value)) => Value::Number(value),
        Some(_) => {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "Invalid JSON-RPC id",
            ));
        }
        None => Value::Null,
    };

    let jsonrpc_ok = object.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
    let method = match object.remove("method") {
        Some(Value::String(method)) if !method.is_empty() => Some(method),
        _ => None,
    };
    let params = object.remove("params");

    let Some(method) = method else {
        return Some(error_response(
            id.clone(),
            INVALID_REQUEST,
            "Invalid JSON-RPC request",
        ));
    };
    if !jsonrpc_ok {
        return Some(error_response(
            id.clone(),
            INVALID_REQUEST,
            "Invalid JSON-RPC request",
        ));
    }
    if !has_id {
        return None;
    }

    let params = match params {
        None => Value::Object(Map::new()),
        Some(Value::Object(object)) => Value::Object(object),
        Some(_) => {
            return Some(error_response(
                id.clone(),
                INVALID_PARAMS,
                "Invalid JSON-RPC params",
            ));
        }
    };

    Some(match dispatch(state, &method, params).await {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => error_response(id, error.code, error.message),
    })
}

struct RpcError {
    code: i64,
    message: &'static str,
}

impl RpcError {
    fn invalid_params(message: &'static str) -> Self {
        Self {
            code: INVALID_PARAMS,
            message,
        }
    }
}

async fn dispatch(
    state: &mut ServerState,
    method: &str,
    params: Value,
) -> Result<Value, RpcError> {
    match method {
        "initialize" => initialize(state, &params),
        "notifications/initialized" => Ok(json!({})),
        "ping" => Ok(json!({})),
        "tools/list" => list_tools(&params),
        "tools/call" => call_tool(state, &params).await,
        _ => Err(RpcError {
            code: METHOD_NOT_FOUND,
            message: "Unknown method",
        }),
    }
}

fn initialize(state: &mut ServerState, params: &Value) -> Result<Value, RpcError> {
    let object = params
        .as_object()
        .ok_or_else(|| RpcError::invalid_params("Invalid params"))?;

    if let Some(value) = object.get("capabilities") {
        if !value.is_object() {
            return Err(RpcError::invalid_params("Invalid client capabilities"));
        }
    }
    if let Some(value) = object.get("clientInfo") {
        let info = value
            .as_object()
            .ok_or_else(|| RpcError::invalid_params("Invalid clientInfo"))?;
        for key in ["name", "version"] {
            if let Some(field) = info.get(key) {
                if !field.is_string() {
                    return Err(RpcError::invalid_params("Invalid clientInfo"));
                }
            }
        }
    }
    if let Some(value) = object.get("_meta") {
        if !value.is_object() {
            return Err(RpcError::invalid_params("Invalid metadata"));
        }
    }

    let requested = match object.get("protocolVersion") {
        None => None,
        Some(Value::String(value)) => Some(value.as_str()),
        Some(_) => return Err(RpcError::invalid_params("Invalid protocol version")),
    };
    state.protocol_version = requested
        .and_then(|value| {
            PROTOCOL_VERSIONS
                .iter()
                .copied()
                .find(|supported| *supported == value)
        })
        .unwrap_or(PROTOCOL_FALLBACK);

    Ok(json!({
        "protocolVersion": state.protocol_version,
        "capabilities": {"tools": {}},
        "serverInfo": {
            "name": "repo-observatory",
            "version": env!("CARGO_PKG_VERSION"),
        },
    }))
}

fn list_tools(params: &Value) -> Result<Value, RpcError> {
    let object = params
        .as_object()
        .ok_or_else(|| RpcError::invalid_params("Invalid params"))?;
    if let Some(value) = object.get("cursor") {
        if !value.is_string() {
            return Err(RpcError::invalid_params("Invalid cursor"));
        }
    }
    validate_meta(object)?;
    Ok(json!({"tools": tools()}))
}

fn validate_meta(object: &Map<String, Value>) -> Result<(), RpcError> {
    if let Some(value) = object.get("_meta") {
        if !value.is_object() {
            return Err(RpcError::invalid_params("Invalid metadata"));
        }
    }
    Ok(())
}

async fn call_tool(state: &ServerState, params: &Value) -> Result<Value, RpcError> {
    let object = params
        .as_object()
        .ok_or_else(|| RpcError::invalid_params("Invalid params"))?;
    for key in object.keys() {
        if !matches!(key.as_str(), "name" | "arguments" | "_meta") {
            return Err(RpcError::invalid_params(
                "Unknown tools/call parameter",
            ));
        }
    }
    validate_meta(object)?;

    let name = object
        .get("name")
        .ok_or_else(|| RpcError::invalid_params("Missing required parameter"))?
        .as_str()
        .ok_or_else(|| RpcError::invalid_params("Invalid parameter type"))?;
    if name.is_empty() {
        return Err(RpcError::invalid_params("Invalid parameter type"));
    }
    let arguments = match object.get("arguments") {
        None => Map::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => return Err(RpcError::invalid_params("Invalid tool arguments")),
    };

    let call = parse_tool_call(name, arguments)?;
    Ok(match execute_tool(state.data_dir.as_deref(), call).await {
        Ok(value) => success_tool_result(value),
        Err(error) => tool_error_result(error.message()),
    })
}

enum ToolCall {
    Overview {
        root: Option<String>,
        filter: OverviewFilter,
        query: Option<String>,
        group: Option<String>,
        include_agents: bool,
    },
    AlignmentReport {
        root: Option<String>,
        group: Option<String>,
        include_agents: bool,
    },
    RepoDetail {
        root: Option<String>,
        repository: String,
    },
    RepoDiff {
        root: Option<String>,
        repository: String,
        mode: DiffMode,
        path: Option<String>,
        reference: Option<String>,
    },
    ActiveAgents {
        root: Option<String>,
        group: Option<String>,
    },
    ListGroups {
        root: Option<String>,
    },
}

fn parse_tool_call(name: &str, arguments: Map<String, Value>) -> Result<ToolCall, RpcError> {
    match name {
        "observatory_overview" => {
            validate_allowed(
                &arguments,
                &["root", "filter", "query", "group", "includeAgents"],
            )?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            let filter = match optional_string(&arguments, "filter", 32, false)? {
                None => OverviewFilter::All,
                Some(value) => match value.as_str() {
                    "all" => OverviewFilter::All,
                    "dirty" => OverviewFilter::Dirty,
                    "align" => OverviewFilter::Align,
                    "agents" => OverviewFilter::Agents,
                    "conflicts" => OverviewFilter::Conflicts,
                    _ => return Err(invalid_enum()),
                },
            };
            let query = optional_string(&arguments, "query", MAX_QUERY_CHARS, true)?;
            let group = optional_group(&arguments)?;
            let include_agents = optional_bool(&arguments, "includeAgents")?.unwrap_or(true);
            Ok(ToolCall::Overview {
                root,
                filter,
                query,
                group,
                include_agents,
            })
        }
        "observatory_alignment_report" => {
            validate_allowed(&arguments, &["root", "group", "includeAgents"])?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            let group = optional_group(&arguments)?;
            let include_agents = optional_bool(&arguments, "includeAgents")?.unwrap_or(true);
            Ok(ToolCall::AlignmentReport {
                root,
                group,
                include_agents,
            })
        }
        "observatory_repo_detail" => {
            validate_allowed(&arguments, &["repository", "root"])?;
            let repository = required_string(&arguments, "repository", MAX_PATH_CHARS)?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            Ok(ToolCall::RepoDetail { root, repository })
        }
        "observatory_repo_diff" => {
            validate_allowed(
                &arguments,
                &["repository", "mode", "filePath", "compareRef", "root"],
            )?;
            let repository = required_string(&arguments, "repository", MAX_PATH_CHARS)?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            let mode = match optional_string(&arguments, "mode", 32, false)? {
                None => DiffMode::Unstaged,
                Some(value) => DiffMode::parse(&value).ok_or_else(invalid_enum)?,
            };
            let path = optional_string(&arguments, "filePath", MAX_PATH_CHARS, false)?;
            let reference = optional_string(&arguments, "compareRef", MAX_PATH_CHARS, false)?;
            match (mode, reference.as_ref()) {
                (DiffMode::Compare, None) => {
                    return Err(RpcError::invalid_params(
                        "compareRef is required when mode is compare",
                    ));
                }
                (DiffMode::Compare, Some(_)) => {}
                (_, Some(_)) => {
                    return Err(RpcError::invalid_params(
                        "compareRef requires compare mode",
                    ));
                }
                (_, None) => {}
            }
            Ok(ToolCall::RepoDiff {
                root,
                repository,
                mode,
                path,
                reference,
            })
        }
        "observatory_active_agents" => {
            validate_allowed(&arguments, &["root", "group"])?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            let group = optional_group(&arguments)?;
            Ok(ToolCall::ActiveAgents { root, group })
        }
        "observatory_list_groups" => {
            validate_allowed(&arguments, &["root"])?;
            let root = optional_string(&arguments, "root", MAX_PATH_CHARS, false)?;
            Ok(ToolCall::ListGroups { root })
        }
        _ => Err(RpcError::invalid_params("Unknown tool")),
    }
}

fn validate_allowed(arguments: &Map<String, Value>, allowed: &[&str]) -> Result<(), RpcError> {
    if arguments
        .keys()
        .any(|key| !allowed.contains(&key.as_str()))
    {
        return Err(RpcError::invalid_params("Unknown tool argument"));
    }
    Ok(())
}

fn optional_string(
    arguments: &Map<String, Value>,
    key: &str,
    max_chars: usize,
    allow_empty: bool,
) -> Result<Option<String>, RpcError> {
    match arguments.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => {
            let length = value.chars().count();
            if (!allow_empty && length == 0) || length > max_chars {
                return Err(RpcError::invalid_params("Parameter value out of bounds"));
            }
            Ok(Some(value.clone()))
        }
        Some(_) => Err(RpcError::invalid_params("Invalid parameter type")),
    }
}

fn required_string(
    arguments: &Map<String, Value>,
    key: &str,
    max_chars: usize,
) -> Result<String, RpcError> {
    optional_string(arguments, key, max_chars, false)?
        .ok_or_else(|| RpcError::invalid_params("Missing required parameter"))
}

fn optional_bool(
    arguments: &Map<String, Value>,
    key: &str,
) -> Result<Option<bool>, RpcError> {
    match arguments.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(RpcError::invalid_params("Invalid parameter type")),
    }
}

/// Group references are validated on the raw value by the shared settings helper: at most 128
/// characters, no control characters, and non-empty after trimming. Unknown names reach the query
/// engine, which returns a sanitized domain error.
fn optional_group(arguments: &Map<String, Value>) -> Result<Option<String>, RpcError> {
    match arguments.get("group") {
        None => Ok(None),
        Some(Value::String(value)) => match groups::parse_group_reference(value) {
            Some(trimmed) => Ok(Some(trimmed.to_string())),
            None => Err(RpcError::invalid_params("Parameter value out of bounds")),
        },
        Some(_) => Err(RpcError::invalid_params("Invalid parameter type")),
    }
}

fn invalid_enum() -> RpcError {
    RpcError::invalid_params("Invalid enum value")
}

async fn execute_tool(data_dir: Option<&Path>, call: ToolCall) -> Result<Value, AppError> {
    match call {
        ToolCall::Overview {
            root,
            filter,
            query,
            group,
            include_agents,
        } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            let overview = context
                .overview(filter, query.as_deref(), include_agents, group.as_deref())
                .await?;
            to_value(&overview)
        }
        ToolCall::AlignmentReport {
            root,
            group,
            include_agents,
        } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            let report = context
                .alignment_report(include_agents, group.as_deref())
                .await?;
            to_value(&report)
        }
        ToolCall::RepoDetail { root, repository } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            let detail = context.repo(&repository).await?;
            to_value(&detail)
        }
        ToolCall::RepoDiff {
            root,
            repository,
            mode,
            path,
            reference,
        } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            let diff = context
                .diff(
                    &repository,
                    DiffRequest {
                        mode,
                        path,
                        reference,
                    },
                )
                .await?;
            to_value(&diff)
        }
        ToolCall::ActiveAgents { root, group } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            let agents = context.active_agents(group.as_deref()).await?;
            to_value(&agents)
        }
        ToolCall::ListGroups { root } => {
            let context = QueryContext::load(data_dir, root.as_deref().map(|value| Path::new(value)))?;
            to_value(&context.list_groups())
        }
    }
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, AppError> {
    serde_json::to_value(value)
        .map_err(|_| AppError::new("The response could not be serialized"))
}

fn success_tool_result(value: Value) -> Value {
    match serde_json::to_string(&value) {
        Ok(text) => json!({
            "content": [{"type": "text", "text": text}],
            "structuredContent": value,
            "isError": false,
        }),
        Err(_) => tool_error_result("The response could not be serialized"),
    }
}

fn tool_error_result(message: &str) -> Value {
    json!({
        "content": [{"type": "text", "text": message}],
        "isError": true,
    })
}

fn annotations() -> Value {
    json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false,
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "observatory_overview",
            "title": "Overview",
            "description": "Read-only local analysis of repositories: root, filters, search, unversioned top-level folders, and live local coding agent sessions.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."},
                    "filter": {
                        "type": "string",
                        "enum": ["all", "dirty", "align", "agents", "conflicts"],
                        "description": "Filter by all, dirty, align, agents, or conflicts."
                    },
                    "query": {"type": "string", "maxLength": MAX_QUERY_CHARS, "description": "Search text over repository name, ID, path, branch, and upstream."},
                    "group": {"type": "string", "minLength": 1, "maxLength": groups::MAX_GROUP_REFERENCE_CHARS, "description": "Configured repository group name or ID; scopes the snapshot to its repositories."},
                    "includeAgents": {"type": "boolean", "description": "Include live local coding agent sessions (Tern/omp and local processes) when available."}
                }
            },
            "annotations": annotations()
        },
        {
            "name": "observatory_alignment_report",
            "title": "Alignment report",
            "description": "Prioritized local report of conflicts, legacy branches, drift, detached heads, agent work, outside-root or prunable worktrees, dirty/drifted/uninitialized submodules, stale/merged local branches, saved stashes, unversioned folders, and missing AGENTS.md files.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."},
                    "group": {"type": "string", "minLength": 1, "maxLength": groups::MAX_GROUP_REFERENCE_CHARS, "description": "Configured repository group name or ID; scopes the report to its repositories."},
                    "includeAgents": {"type": "boolean", "description": "Include live local coding agent sessions (Tern/omp and local processes) when available."}
                }
            },
            "annotations": annotations()
        },
        {
            "name": "observatory_repo_detail",
            "title": "Repository detail",
            "description": "Read-only local detail for a repository resolved by id, relative path, or name, including files, local branches, submodules (with intra-workspace correlation), detected project stack and declared commands, saved git stashes, refs, and bounded commit previews.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["repository"],
                "properties": {
                    "repository": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Repository ID, relative path, or name."},
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."}
                }
            },
            "annotations": annotations()
        },
        {
            "name": "observatory_repo_diff",
            "title": "Repository diff",
            "description": "Read-only local Git patch, staged, unstaged, untracked, or compared to a reference, for a resolved repository.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["repository"],
                "properties": {
                    "repository": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Repository ID, relative path, or name."},
                    "mode": {
                        "type": "string",
                        "enum": ["unstaged", "staged", "untracked", "compare"],
                        "description": "Diff mode: unstaged, staged, untracked, or compare; defaults to unstaged."
                    },
                    "filePath": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Repository-relative path to restrict the diff; required in untracked mode."},
                    "compareRef": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Reference to compare against; required only in compare mode."},
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."}
                }
            },
            "annotations": annotations()
        },
        {
            "name": "observatory_active_agents",
            "title": "Active agents",
            "description": "Live local coding agent sessions (Tern/omp and local claude, codex, opencode, aider, omp processes) observed read-only by cwd, without access to session contents.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."},
                    "group": {"type": "string", "minLength": 1, "maxLength": groups::MAX_GROUP_REFERENCE_CHARS, "description": "Configured repository group name or ID; scopes sessions to its repositories."},
                }
            },
            "annotations": annotations()
        },
        {
            "name": "observatory_list_groups",
            "title": "Repository groups",
            "description": "Read-only local inventory of configured repository groups for the workspace root: id, name, root, ordered repository paths, and note. Reads settings and runs no Git.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "root": {"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": "Absolute workspace path; defaults to the configured root when omitted."}
                }
            },
            "annotations": annotations()
        }
    ])
}

fn error_response(id: Value, code: i64, message: &'static str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    })
}

async fn write_message<W>(writer: &mut W, value: &Value) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    write_json(writer, value).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

async fn write_json<W>(writer: &mut W, value: &Value) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let bytes = serde_json::to_vec(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    writer.write_all(&bytes).await
}
