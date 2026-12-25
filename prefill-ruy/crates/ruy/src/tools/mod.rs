pub mod bash;
pub mod edit;
pub mod files;
pub mod sandbox;
pub mod search;
pub mod truncate;
pub mod web;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use self::sandbox::WorkspaceRoot;
use self::web::WebSearchConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub tool_use_id: String,
    pub content: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(tool_use_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_use_id: tool_use_id.into(),
            content: content.into(),
            is_error: false,
        }
    }

    pub fn err(tool_use_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_use_id: tool_use_id.into(),
            content: content.into(),
            is_error: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

#[derive(Deserialize)]
struct ReadFileArgs {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct WriteFileArgs {
    path: String,
    content: String,
}
#[derive(Deserialize)]
struct EditFileArgs {
    path: String,
    old_str: String,
    new_str: String,
}
#[derive(Deserialize)]
struct SearchArgs {
    pattern: String,
    path: Option<String>,
    glob: Option<String>,
    max_results: Option<usize>,
}
#[derive(Deserialize)]
struct ListDirArgs {
    path: Option<String>,
    depth: Option<usize>,
}
#[derive(Deserialize)]
struct BashArgs {
    command: String,
    timeout_secs: Option<u64>,
}
#[derive(Deserialize)]
struct WebSearchArgs {
    query: String,
    max_results: Option<usize>,
}
#[derive(Deserialize)]
struct WebFetchArgs {
    url: String,
}

fn def(
    name: &'static str,
    description: &'static str,
    props: Value,
    req: &[&str],
) -> ToolDefinition {
    let input_schema = if req.is_empty() {
        json!({ "type": "object", "properties": props })
    } else {
        json!({ "type": "object", "properties": props, "required": req })
    };
    ToolDefinition {
        name,
        description,
        input_schema,
    }
}

/// Returns compact JSON schemas for the 6 built-in workspace tools.
#[cfg(test)]
pub fn tool_definitions() -> Vec<ToolDefinition> {
    tool_definitions_for(false)
}

/// Returns workspace tool schemas, appending `web_search` and `web_fetch` when enabled.
pub fn tool_definitions_for(include_web: bool) -> Vec<ToolDefinition> {
    let s = json!({ "type": "string" });
    let i = json!({ "type": "integer" });
    let mut defs = vec![
        def(
            "read_file",
            "Read a UTF-8 file with line numbers.",
            json!({
                "path": s,
                "offset": { "type": "integer", "description": "1-based start line" },
                "limit": { "type": "integer", "description": "max lines (default 200)" }
            }),
            &["path"],
        ),
        def(
            "write_file",
            "Create or overwrite a file atomically.",
            json!({ "path": s, "content": s }),
            &["path", "content"],
        ),
        def(
            "edit_file",
            "Replace one unique match in a file.",
            json!({ "path": s, "old_str": s, "new_str": s }),
            &["path", "old_str", "new_str"],
        ),
        def(
            "search",
            "Search text in workspace files.",
            json!({ "pattern": s, "path": s, "glob": s, "max_results": i }),
            &["pattern"],
        ),
        def(
            "list_dir",
            "List directory entries.",
            json!({ "path": s, "depth": i }),
            &[],
        ),
        def(
            "bash",
            "Run a shell command in workspace root.",
            json!({
                "command": s,
                "timeout_secs": { "type": "integer", "description": "default 30, max 300" }
            }),
            &["command"],
        ),
    ];
    if include_web {
        defs.push(def(
            "web_search",
            "Search the live internet for docs, APIs, or current information.",
            json!({ "query": s, "max_results": i }),
            &["query"],
        ));
        defs.push(def(
            "web_fetch",
            "Fetch an http(s) URL and return readable plain text.",
            json!({ "url": s }),
            &["url"],
        ));
    }
    defs
}

/// Returns `true` for side-effect-free tools that can run concurrently in batches.
pub fn is_read_only(name: &str) -> bool {
    matches!(
        name,
        "read_file" | "search" | "list_dir" | "web_search" | "web_fetch"
    )
}

/// Executes tool calls inside a sandboxed `WorkspaceRoot`.
#[derive(Debug, Clone)]
pub struct ToolRunner {
    ws: WorkspaceRoot,
    web: Option<WebSearchConfig>,
}

impl ToolRunner {
    pub fn new(ws: WorkspaceRoot) -> Self {
        Self { ws, web: None }
    }

    pub fn with_web_search(mut self, web: Option<WebSearchConfig>) -> Self {
        self.web = web;
        self
    }

    pub fn set_web_search(&mut self, web: Option<WebSearchConfig>) {
        self.web = web;
    }

    pub fn has_web_search(&self) -> bool {
        self.web.is_some()
    }

    /// Executes a single tool call, turning all errors into `ToolOutput { is_error: true }`.
    pub async fn execute_one(&self, call: &ToolCall) -> ToolOutput {
        let result = match call.name.as_str() {
            "read_file" => parse_args::<ReadFileArgs>(call, "{path, offset?, limit?}")
                .and_then(|a| files::read_file(&self.ws, &a.path, a.offset, a.limit)),
            "write_file" => parse_args::<WriteFileArgs>(call, "{path, content}")
                .and_then(|a| files::write_file(&self.ws, &a.path, &a.content)),
            "edit_file" => parse_args::<EditFileArgs>(call, "{path, old_str, new_str}")
                .and_then(|a| edit::edit_file(&self.ws, &a.path, &a.old_str, &a.new_str)),
            "search" => {
                match parse_args::<SearchArgs>(call, "{pattern, path?, glob?, max_results?}") {
                    Ok(a) => {
                        search::search(
                            &self.ws,
                            &a.pattern,
                            a.path.as_deref(),
                            a.glob.as_deref(),
                            a.max_results,
                        )
                        .await
                    }
                    Err(msg) => Err(msg),
                }
            }
            "list_dir" => parse_args::<ListDirArgs>(call, "{path?, depth?}")
                .and_then(|a| search::list_dir(&self.ws, a.path.as_deref(), a.depth)),
            "bash" => match parse_args::<BashArgs>(call, "{command, timeout_secs?}") {
                Ok(a) => bash::run_bash(&self.ws, &a.command, a.timeout_secs).await,
                Err(msg) => Err(msg),
            },
            "web_search" => match &self.web {
                Some(cfg) => match parse_args::<WebSearchArgs>(call, "{query, max_results?}") {
                    Ok(a) => web::web_search(cfg, &a.query, a.max_results).await,
                    Err(msg) => Err(msg),
                },
                None => {
                    Err("web_search is not configured; set a search API key via /web or env".into())
                }
            },
            "web_fetch" => match parse_args::<WebFetchArgs>(call, "{url}") {
                Ok(a) => web::web_fetch(&a.url).await,
                Err(msg) => Err(msg),
            },
            other => Err(format!(
                "unknown tool '{other}' (available: read_file, write_file, edit_file, search, list_dir, bash)"
            )),
        };

        match result {
            Ok(content) => ToolOutput::ok(&call.id, content),
            Err(err) => ToolOutput::err(&call.id, err),
        }
    }

    /// Runs consecutive read-only calls concurrently while serializing mutating
    /// and unknown calls as barriers, strictly preserving call order.
    pub async fn execute_batch(&self, calls: &[ToolCall]) -> Vec<ToolOutput> {
        let mut outputs = Vec::with_capacity(calls.len());
        let mut idx = 0;

        while idx < calls.len() {
            if !is_read_only(&calls[idx].name) {
                outputs.push(self.execute_one(&calls[idx]).await);
                idx += 1;
                continue;
            }

            let start = idx;
            while idx < calls.len() && is_read_only(&calls[idx].name) {
                idx += 1;
            }
            let run = &calls[start..idx];
            if run.len() == 1 {
                outputs.push(self.execute_one(&run[0]).await);
                continue;
            }

            let mut set = JoinSet::new();
            for (offset, call) in run.iter().enumerate() {
                let (runner, call) = (self.clone(), call.clone());
                set.spawn(async move { (offset, runner.execute_one(&call).await) });
            }

            let mut ordered: Vec<Option<ToolOutput>> = vec![None; run.len()];
            while let Some(Ok((offset, output))) = set.join_next().await {
                ordered[offset] = Some(output);
            }
            for (offset, maybe_out) in ordered.into_iter().enumerate() {
                outputs.push(maybe_out.unwrap_or_else(|| {
                    ToolOutput::err(&run[offset].id, "internal error: tool task failed")
                }));
            }
        }

        outputs
    }
}

fn parse_args<T: for<'de> Deserialize<'de>>(call: &ToolCall, hint: &str) -> Result<T, String> {
    serde_json::from_value(call.input.clone()).map_err(|err| {
        format!(
            "invalid arguments for '{}': {err} (expected {hint})",
            call.name
        )
    })
}

#[cfg(test)]
mod tests;
