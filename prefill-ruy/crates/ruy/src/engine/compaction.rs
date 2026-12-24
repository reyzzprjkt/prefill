use crate::types::{ContentBlock, Message, Role};

/// Default assumed context window budget in tokens.
pub const DEFAULT_CONTEXT_LIMIT: usize = 160_000;

/// Tool outputs longer than this outside the recent window are pruned in Stage 1.
pub const STALE_TOOL_OUTPUT_BYTES: usize = 2_000;

/// Number of newest messages left completely untouched during compaction.
pub const KEEP_RECENT_MESSAGES: usize = 6;

/// Fast character-based token estimate (`chars / 4`) over all message blocks.
pub fn estimate_tokens(messages: &[Message]) -> usize {
    let total_chars: usize = messages.iter().map(message_chars).sum();
    total_chars / 4
}

/// Runs two-stage prefix-preserving compaction when usage exceeds 80% of `context_limit`.
///
/// Returns `Some((before_tokens, after_tokens))` when tokens were reduced.
pub fn compact_if_needed(
    messages: &mut Vec<Message>,
    context_limit: usize,
) -> Option<(usize, usize)> {
    let threshold = context_limit.saturating_mul(80) / 100;
    let before = estimate_tokens(messages);
    if before <= threshold {
        return None;
    }

    prune_stale_tool_outputs(messages);
    let after_stage1 = estimate_tokens(messages);
    if after_stage1 <= threshold {
        return (after_stage1 < before).then_some((before, after_stage1));
    }

    if messages.len() > KEEP_RECENT_MESSAGES + 2 {
        fold_middle_turns(messages);
    }

    let after = estimate_tokens(messages);
    (after < before).then_some((before, after))
}

fn prune_stale_tool_outputs(messages: &mut [Message]) {
    let prune_end = messages.len().saturating_sub(KEEP_RECENT_MESSAGES);
    for msg in &mut messages[..prune_end] {
        for block in &mut msg.content {
            if let ContentBlock::ToolResult { content, .. } = block
                && content.len() > STALE_TOOL_OUTPUT_BYTES
            {
                let original_len = content.len();
                *content = format!("[pruned tool output: {original_len} bytes]");
            }
        }
    }
}

fn fold_middle_turns(messages: &mut Vec<Message>) {
    let target = messages.len().saturating_sub(KEEP_RECENT_MESSAGES);
    let Some(split) = find_safe_split(messages, target) else {
        return;
    };

    let folded_count = split - 1;
    let summary_text = format!(
        "[compacted {folded_count} earlier messages; preserved initial prompt and last {} messages]",
        messages.len() - split
    );

    let first = messages[0].clone();
    let tail: Vec<Message> = messages.drain(split..).collect();
    let first_role = first.role;
    let tail_role = tail[0].role;

    let mut compacted = Vec::with_capacity(tail.len() + 3);
    compacted.push(first);
    match (first_role, tail_role) {
        (Role::User, Role::User) => compacted.push(text_msg(Role::Assistant, summary_text)),
        (Role::Assistant, Role::Assistant) => compacted.push(text_msg(Role::User, summary_text)),
        (Role::User, Role::Assistant) => {
            compacted.push(text_msg(Role::Assistant, summary_text));
            compacted.push(text_msg(
                Role::User,
                "Continue from the compacted history.".to_string(),
            ));
        }
        (Role::Assistant, Role::User) => {
            compacted.push(text_msg(Role::User, summary_text));
            compacted.push(text_msg(
                Role::Assistant,
                "Acknowledged compacted history.".to_string(),
            ));
        }
    }
    compacted.extend(tail);
    *messages = compacted;
}

/// Finds a split index that never severs an assistant `ToolUse` from its user `ToolResult`.
fn find_safe_split(messages: &[Message], target: usize) -> Option<usize> {
    let is_safe = |idx: usize| -> bool {
        idx >= 2
            && idx < messages.len()
            && !has_tool_result(&messages[idx])
            && !has_tool_use(&messages[idx - 1])
    };

    (2..=target)
        .rev()
        .find(|&idx| is_safe(idx))
        .or_else(|| ((target + 1)..messages.len()).find(|&idx| is_safe(idx)))
}

fn has_tool_use(msg: &Message) -> bool {
    msg.content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolUse { .. }))
}

fn has_tool_result(msg: &Message) -> bool {
    msg.content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolResult { .. }))
}

fn text_msg(role: Role, text: String) -> Message {
    Message {
        role,
        content: vec![ContentBlock::Text { text }],
    }
}

fn message_chars(msg: &Message) -> usize {
    msg.content
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } => text.chars().count(),
            ContentBlock::Thinking { thinking } => thinking.chars().count(),
            ContentBlock::ToolUse { id, name, input } => {
                id.len() + name.len() + input.to_string().chars().count()
            }
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } => tool_use_id.len() + content.chars().count(),
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        KEEP_RECENT_MESSAGES, STALE_TOOL_OUTPUT_BYTES, compact_if_needed, estimate_tokens,
    };
    use crate::types::{ContentBlock, Message, Role};

    fn tool_use(id: &str) -> Message {
        Message {
            role: Role::Assistant,
            content: vec![ContentBlock::ToolUse {
                id: id.to_string(),
                name: "read_file".to_string(),
                input: json!({ "path": "a.rs" }),
            }],
        }
    }

    fn tool_result(id: &str, content: String) -> Message {
        Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: id.to_string(),
                content,
                is_error: false,
            }],
        }
    }

    fn assert_pairing_and_alternation(messages: &[Message]) {
        for pair in messages.windows(2) {
            assert_ne!(pair[0].role, pair[1].role, "roles must alternate");
            if let Some(ContentBlock::ToolUse { id, .. }) = pair[0].content.first() {
                assert!(
                    matches!(
                        pair[1].content.first(),
                        Some(ContentBlock::ToolResult { tool_use_id, .. }) if tool_use_id == id
                    ),
                    "ToolUse {id} lost its matching ToolResult"
                );
            }
        }
        if let Some(first) = messages.first() {
            assert!(
                !first
                    .content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::ToolResult { .. })),
                "first message must not be an orphan ToolResult"
            );
        }
    }

    #[test]
    fn under_threshold_is_a_noop() {
        let mut msgs = vec![Message::user_text("hello")];
        assert_eq!(compact_if_needed(&mut msgs, 1000), None);
        assert_eq!(msgs.len(), 1);
    }

    #[test]
    fn stage_one_prunes_old_large_tool_outputs_and_keeps_recent_intact() {
        let big = "x".repeat(STALE_TOOL_OUTPUT_BYTES + 500);
        let mut msgs = vec![
            Message::user_text("initial"),
            tool_use("old"),
            tool_result("old", big.clone()),
        ];
        for i in 0..KEEP_RECENT_MESSAGES {
            msgs.push(if i % 2 == 0 {
                tool_use(&format!("r{i}"))
            } else {
                tool_result(&format!("r{}", i - 1), big.clone())
            });
        }

        let before = estimate_tokens(&msgs);
        let result = compact_if_needed(&mut msgs, before);
        assert!(result.is_some());

        let ContentBlock::ToolResult {
            content: old_out, ..
        } = &msgs[2].content[0]
        else {
            panic!("expected tool result");
        };
        assert!(old_out.starts_with("[pruned tool output:"));

        let last_idx = msgs.len() - 1;
        let ContentBlock::ToolResult {
            content: recent_out,
            ..
        } = &msgs[last_idx].content[0]
        else {
            panic!("expected recent tool result");
        };
        assert_eq!(recent_out.len(), big.len());
    }

    #[test]
    fn stage_two_folds_middle_turns_preserving_tool_pairing() {
        let mut msgs = vec![Message::user_text("fix the bug")];
        for i in 0..6 {
            let id = format!("call_{i}");
            msgs.push(Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::Text {
                        text: format!("step {i} {}", "a".repeat(200)),
                    },
                    ContentBlock::ToolUse {
                        id: id.clone(),
                        name: "read_file".to_string(),
                        input: json!({ "path": "lib.rs" }),
                    },
                ],
            });
            msgs.push(tool_result(&id, "y".repeat(200)));
        }

        let (before, after) = compact_if_needed(&mut msgs, 200).unwrap();
        assert!(after < before);
        assert_eq!(msgs[0], Message::user_text("fix the bug"));
        assert_pairing_and_alternation(&msgs);
    }
}
