#![allow(dead_code)]

pub mod bash;
pub mod edit;
pub mod files;
pub mod sandbox;
pub mod search;
pub mod truncate;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use self::sandbox::WorkspaceRoot;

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

/// Returns compact JSON schemas for all 6 built-in workspace tools.
pub fn tool_definitions() -> Vec<ToolDefinition> {
    let s = json!({ "type": "string" });
    let i = json!({ "type": "integer" });
    vec![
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
    ]
}

/// Returns `true` for side-effect-free tools that can run concurrently in batches.
pub fn is_read_only(name: &str) -> bool {
    matches!(name, "read_file" | "search" | "list_dir")
}

/// Executes tool calls inside a sandboxed `WorkspaceRoot`.
#[derive(Debug, Clone)]
pub struct ToolRunner {
    ws: WorkspaceRoot,
}

impl ToolRunner {
    pub fn new(ws: WorkspaceRoot) -> Self {
        Self { ws }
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
mod tests {
    use serde_json::{Value, json};
    use tempfile::tempdir;

    use super::{ToolCall, ToolRunner, is_read_only, tool_definitions};
    use crate::tools::sandbox::WorkspaceRoot;

    fn tc(id: &str, name: &str, input: Value) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: name.into(),
            input,
        }
    }

    #[test]
    fn tool_definitions_are_compact() {
        let defs = tool_definitions();
        let serialized = serde_json::to_string(&defs).unwrap();
        assert!(
            defs.len() == 6 && serialized.len() <= 1800,
            "{}B",
            serialized.len()
        );
        assert!(
            ["read_file", "search", "list_dir"]
                .into_iter()
                .all(is_read_only)
        );
        assert!(
            ["write_file", "edit_file", "bash"]
                .into_iter()
                .all(|n| !is_read_only(n))
        );
    }

    #[tokio::test]
    async fn invalid_tool_name_and_malformed_args_return_errors() {
        let dir = tempdir().unwrap();
        let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());

        let unknown = runner.execute_one(&tc("c1", "nope", json!({}))).await;
        assert!(unknown.is_error && unknown.content.contains("unknown tool"));

        let bad_args = runner
            .execute_one(&tc("c2", "read_file", json!({ "wrong": 123 })))
            .await;
        assert!(bad_args.is_error);
        assert!(
            bad_args
                .content
                .contains("expected {path, offset?, limit?}")
        );
    }

    #[tokio::test]
    async fn batch_preserves_order_and_serializes_mutations() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "before-a").unwrap();
        std::fs::write(dir.path().join("b.txt"), "before-b").unwrap();

        let runner = ToolRunner::new(WorkspaceRoot::new(dir.path()).unwrap());
        let calls = vec![
            tc("r1", "read_file", json!({ "path": "a.txt" })),
            tc("r2", "read_file", json!({ "path": "b.txt" })),
            tc(
                "w1",
                "write_file",
                json!({ "path": "a.txt", "content": "after-a" }),
            ),
            tc("r3", "read_file", json!({ "path": "a.txt" })),
        ];

        let out = runner.execute_batch(&calls).await;
        assert_eq!(out.len(), 4);
        assert!(out[0].tool_use_id == "r1" && out[0].content.contains("before-a"));
        assert!(out[1].tool_use_id == "r2" && out[1].content.contains("before-b"));
        assert!(out[2].tool_use_id == "w1" && !out[2].is_error);
        assert!(out[3].tool_use_id == "r3" && out[3].content.contains("after-a"));
    }
}
