/// Default byte budget for any single tool output (32 KiB).
pub const MAX_TOOL_OUTPUT_BYTES: usize = 32 * 1024;

/// Truncates `text` to stay near `max_bytes`, keeping both the start (head)
/// and the end (tail) so error summaries and exit codes remain visible.
pub fn truncate_head_tail(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }

    let head_budget = max_bytes * 3 / 5;
    let tail_budget = max_bytes.saturating_sub(head_budget);

    let head_end = floor_char_boundary(text, head_budget);
    let tail_start = ceil_char_boundary(text, text.len().saturating_sub(tail_budget));

    if head_end >= tail_start {
        return text.to_string();
    }

    let head = &text[..head_end];
    let middle = &text[head_end..tail_start];
    let tail = &text[tail_start..];

    let omitted_bytes = middle.len();
    let omitted_lines = middle.bytes().filter(|&b| b == b'\n').count();

    format!("{head}\n\n... [truncated {omitted_bytes} bytes / {omitted_lines} lines] ...\n\n{tail}")
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index < s.len() && !s.is_char_boundary(index) {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::truncate_head_tail;

    #[test]
    fn leaves_short_text_unchanged() {
        let input = "hello world";
        assert_eq!(truncate_head_tail(input, 100), input);
    }

    #[test]
    fn keeps_head_and_tail_with_omission_marker() {
        let mut input = String::new();
        for i in 1..=200 {
            input.push_str(&format!("line {i:03}: some repeated output text\n"));
        }

        let result = truncate_head_tail(&input, 400);
        assert!(result.starts_with("line 001:"));
        assert!(result.contains("... [truncated "));
        assert!(result.ends_with("line 200: some repeated output text\n"));
    }

    #[test]
    fn handles_multibyte_utf8_without_panicking() {
        let input = "🦀".repeat(50);
        let result = truncate_head_tail(&input, 51);
        assert!(result.starts_with("🦀"));
        assert!(result.contains("... [truncated "));
        assert!(result.ends_with("🦀"));
    }
}
