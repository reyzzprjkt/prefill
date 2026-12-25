use std::fs;

use super::files::atomic_write;
use super::sandbox::WorkspaceRoot;

struct LineSpan<'a> {
    start: usize,
    end_no_eol: usize,
    end_with_eol: usize,
    text: &'a str,
}

/// Replaces a unique occurrence of `old_str` with `new_str` inside `path`.
/// Tries exact matching first, then trimmed line-block matching, and otherwise
/// returns nearby lines as a hint so the caller can self-correct.
pub fn edit_file(
    ws: &WorkspaceRoot,
    path: &str,
    old_str: &str,
    new_str: &str,
) -> Result<String, String> {
    if old_str.is_empty() {
        return Err("old_str cannot be empty".to_string());
    }

    let resolved = ws.resolve_existing(path)?;
    let content =
        fs::read_to_string(&resolved).map_err(|err| format!("cannot read '{path}': {err}"))?;

    // Pass 1: exact substring match.
    let exact_matches: Vec<usize> = content.match_indices(old_str).map(|(i, _)| i).collect();
    if exact_matches.len() == 1 {
        let idx = exact_matches[0];
        let line_no = line_number_at(&content, idx);
        let mut updated = String::with_capacity(content.len() - old_str.len() + new_str.len());
        updated.push_str(&content[..idx]);
        updated.push_str(new_str);
        updated.push_str(&content[idx + old_str.len()..]);
        atomic_write(&resolved, &updated)?;
        return Ok(format!("edited {path} (exact match at line {line_no})"));
    }
    if exact_matches.len() > 1 {
        let lines = exact_matches
            .iter()
            .map(|&idx| line_number_at(&content, idx).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "old_str matches {count} locations in '{path}' (lines {lines}); provide more surrounding context",
            count = exact_matches.len()
        ));
    }

    // Pass 2: whitespace-trimmed line-block match.
    let spans = split_line_spans(&content);
    let old_lines: Vec<&str> = old_str.lines().map(str::trim).collect();
    if !old_lines.is_empty() && old_lines.len() <= spans.len() {
        let trimmed_matches = find_trimmed_matches(&spans, &old_lines);
        if trimmed_matches.len() == 1 {
            let start_idx = trimmed_matches[0];
            let end_idx = start_idx + old_lines.len() - 1;
            let start_byte = spans[start_idx].start;
            let end_byte = if old_str.ends_with('\n') {
                spans[end_idx].end_with_eol
            } else {
                spans[end_idx].end_no_eol
            };
            let mut updated =
                String::with_capacity(content.len() - (end_byte - start_byte) + new_str.len());
            updated.push_str(&content[..start_byte]);
            updated.push_str(new_str);
            updated.push_str(&content[end_byte..]);
            atomic_write(&resolved, &updated)?;
            return Ok(format!(
                "edited {path} (trimmed match at line {})",
                start_idx + 1
            ));
        }
        if trimmed_matches.len() > 1 {
            let lines = trimmed_matches
                .iter()
                .map(|&idx| (idx + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "old_str matches {count} locations in '{path}' after trimming whitespace (lines {lines}); provide more surrounding context",
                count = trimmed_matches.len()
            ));
        }
    }

    // Pass 3: no match — return closest nearby context lines.
    Err(format_no_match_error(path, old_str, &spans))
}

fn line_number_at(content: &str, byte_idx: usize) -> usize {
    content[..byte_idx].bytes().filter(|&b| b == b'\n').count() + 1
}

fn split_line_spans(content: &str) -> Vec<LineSpan<'_>> {
    let mut spans = Vec::new();
    let bytes = content.as_bytes();
    let mut start = 0;

    while start < bytes.len() {
        let rel_nl = bytes[start..].iter().position(|&b| b == b'\n');
        match rel_nl {
            Some(pos) => {
                let nl = start + pos;
                let end_no_eol = if nl > start && bytes[nl - 1] == b'\r' {
                    nl - 1
                } else {
                    nl
                };
                spans.push(LineSpan {
                    start,
                    end_no_eol,
                    end_with_eol: nl + 1,
                    text: &content[start..end_no_eol],
                });
                start = nl + 1;
            }
            None => {
                spans.push(LineSpan {
                    start,
                    end_no_eol: bytes.len(),
                    end_with_eol: bytes.len(),
                    text: &content[start..],
                });
                break;
            }
        }
    }

    spans
}

fn find_trimmed_matches(spans: &[LineSpan<'_>], old_lines: &[&str]) -> Vec<usize> {
    let mut matches = Vec::new();
    let window = old_lines.len();
    for start in 0..=spans.len() - window {
        let all_match = spans[start..start + window]
            .iter()
            .zip(old_lines.iter())
            .all(|(span, needle)| span.text.trim() == *needle);
        if all_match {
            matches.push(start);
        }
    }
    matches
}

fn format_no_match_error(path: &str, old_str: &str, spans: &[LineSpan<'_>]) -> String {
    let needle = old_str
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_else(|| old_str.trim());

    if spans.is_empty() {
        return format!("old_str not found in '{path}' (file is empty)");
    }

    let best = find_closest_line(spans, needle);
    match best {
        Some(idx) => {
            let from = idx.saturating_sub(2);
            let to = (idx + 3).min(spans.len());
            let mut msg = format!(
                "old_str not found in '{path}'. Closest lines around line {}:\n",
                idx + 1
            );
            for (i, span) in spans[from..to].iter().enumerate() {
                if i > 0 {
                    msg.push('\n');
                }
                msg.push_str(&format!("{:>4} | {}", from + i + 1, span.text));
            }
            msg
        }
        None => format!(
            "old_str not found in '{path}' ({} lines); read the file to check exact contents",
            spans.len()
        ),
    }
}

fn find_closest_line(spans: &[LineSpan<'_>], needle: &str) -> Option<usize> {
    let needle_lc = needle.to_ascii_lowercase();
    let tokens: Vec<String> = needle_lc
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| t.len() >= 2)
        .map(str::to_string)
        .collect();

    let mut best_idx = None;
    let mut best_score = 0usize;

    for (idx, span) in spans.iter().enumerate() {
        let candidate = span.text.trim().to_ascii_lowercase();
        if candidate.is_empty() {
            continue;
        }
        let mut score = 0usize;
        if !needle_lc.is_empty()
            && (candidate.contains(&needle_lc) || needle_lc.contains(&candidate))
        {
            score += 5;
        }
        for tok in &tokens {
            if candidate.contains(tok) {
                score += 2;
            }
        }
        if score > best_score {
            best_score = score;
            best_idx = Some(idx);
        }
    }

    best_idx
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::edit_file;
    use crate::tools::sandbox::WorkspaceRoot;

    #[test]
    fn exact_match_replaces_content() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let file = dir.path().join("main.rs");
        fs::write(&file, "fn main() {\n    let x = 1;\n}\n").unwrap();

        let msg = edit_file(&ws, "main.rs", "let x = 1;", "let x = 42;").unwrap();
        assert!(msg.contains("exact match"));
        assert!(msg.contains("line 2"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "fn main() {\n    let x = 42;\n}\n"
        );
    }

    #[test]
    fn trimmed_whitespace_match_handles_indentation_mismatch() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let file = dir.path().join("lib.rs");
        fs::write(
            &file,
            "fn greet() {\n        let a = 1;\n        let b = 2;\n}\n",
        )
        .unwrap();

        let msg = edit_file(
            &ws,
            "lib.rs",
            "  let a = 1;\n  let b = 2;",
            "    let a = 10;\n    let b = 20;",
        )
        .unwrap();
        assert!(msg.contains("trimmed match"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "fn greet() {\n    let a = 10;\n    let b = 20;\n}\n"
        );
    }

    #[test]
    fn ambiguous_matches_return_all_line_numbers() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let file = dir.path().join("dup.txt");
        fs::write(&file, "one\ntarget\ntwo\ntarget\nthree\n").unwrap();

        let err = edit_file(&ws, "dup.txt", "target", "new").unwrap_err();
        assert!(err.contains("2"));
        assert!(err.contains("4"));

        let err_trimmed = edit_file(&ws, "dup.txt", "  target  ", "new").unwrap_err();
        assert!(err_trimmed.contains("after trimming whitespace"));
        assert!(err_trimmed.contains("2"));
        assert!(err_trimmed.contains("4"));
    }

    #[test]
    fn zero_match_returns_nearby_context_hint() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let file = dir.path().join("app.rs");
        fs::write(
            &file,
            "line one\nline two\nfn compute_total(items: &[i32]) -> i32 {\n    items.iter().sum()\n}\nline six\n",
        )
        .unwrap();

        let err = edit_file(
            &ws,
            "app.rs",
            "fn compute_total(items: &[u64]) -> u64 {",
            "fn compute_total() {}",
        )
        .unwrap_err();
        assert!(err.contains("Closest lines around line 3"));
        assert!(err.contains("3 | fn compute_total(items: &[i32]) -> i32 {"));
    }

    #[test]
    fn rejects_empty_old_str() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        fs::write(dir.path().join("a.txt"), "hello").unwrap();

        let err = edit_file(&ws, "a.txt", "", "world").unwrap_err();
        assert!(err.contains("empty"));
    }
}
