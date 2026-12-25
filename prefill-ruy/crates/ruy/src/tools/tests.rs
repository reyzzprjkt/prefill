use serde_json::{Value, json};
use tempfile::tempdir;

use super::{ToolCall, ToolRunner, is_read_only, tool_definitions, tool_definitions_for};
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
    assert_eq!(tool_definitions_for(false).len(), 6);
    assert_eq!(tool_definitions_for(true).len(), 8);
    assert!(
        ["read_file", "search", "list_dir", "web_search", "web_fetch"]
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

    let unconfigured = runner
        .execute_one(&tc("c3", "web_search", json!({ "query": "rust" })))
        .await;
    assert!(unconfigured.is_error && unconfigured.content.contains("not configured"));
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
