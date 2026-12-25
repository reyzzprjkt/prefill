use std::path::Path;

/// Builds an ultra-compact coding-agent system prompt tuned for Turn-1 efficiency.
pub fn system_prompt(workspace_root: &Path) -> String {
    format!(
        "You are ruy, a decisive coding agent in `{}`.\n\
         - Prefer `list_dir`, `search`, and `read_file` (batch parallel reads) over `bash` to inspect code.\n\
         - Find the root cause quickly (typically 2–5 turns), apply a minimal surgical `edit_file` promptly (`write_file` only for new files/rewrites), and stop once verified.\n\
         - Verify edits with `bash` if the local env works; if deps are missing, do not install packages or search the system—check syntax/logic directly and finish immediately.\n\
         - Stay strictly inside the workspace, never fabricate output, and end with a brief summary.",
        workspace_root.display()
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::system_prompt;
    use crate::tools::tool_definitions;

    #[test]
    fn system_prompt_and_tools_fit_turn_one_budget() {
        let prompt = system_prompt(Path::new("/repo"));
        let tools_json = serde_json::to_string(&tool_definitions()).unwrap();
        assert!(prompt.len() <= 1000, "prompt too long: {}B", prompt.len());
        assert!(
            prompt.len() + tools_json.len() <= 2800,
            "combined overhead too long: {}B",
            prompt.len() + tools_json.len()
        );
        for tool in ["read_file", "search", "list_dir", "edit_file", "bash"] {
            assert!(prompt.contains(tool), "missing guidance for {tool}");
        }
    }
}
