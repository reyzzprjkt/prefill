use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::sandbox::WorkspaceRoot;
use super::truncate::{MAX_TOOL_OUTPUT_BYTES, truncate_head_tail};

const DEFAULT_READ_LIMIT: usize = 200;
const BINARY_SNIFF_BYTES: usize = 8192;
const MAX_LINE_CHARS: usize = 2000;
const MAX_TEMP_ATTEMPTS: usize = 16;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `content` to `path` via a unique sibling temp file and atomic rename.
pub fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let parent_dir = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };

    fs::create_dir_all(parent_dir).map_err(|err| {
        format!(
            "failed to create directory '{}': {err}",
            parent_dir.display()
        )
    })?;

    let (tmp_path, mut file) = create_unique_temp(parent_dir, path)?;
    if let Err(err) = file
        .write_all(content.as_bytes())
        .and_then(|()| file.flush())
    {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to write temp file for '{}': {err}",
            path.display()
        ));
    }
    drop(file);

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("failed to replace '{}': {err}", path.display()));
    }

    Ok(())
}

fn create_unique_temp(parent_dir: &Path, target: &Path) -> Result<(PathBuf, File), String> {
    let base = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let pid = std::process::id();

    for _ in 0..MAX_TEMP_ATTEMPTS {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_name = format!(".{base}.ruy-tmp-{pid}-{nanos}-{seq}");
        let tmp_path = parent_dir.join(tmp_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "failed to create temp file in '{}': {err}",
                    parent_dir.display()
                ));
            }
        }
    }

    Err(format!(
        "failed to allocate unique temp file for '{}'",
        target.display()
    ))
}

/// Returns `true` if the first 8 KiB of `path` contain a NUL byte.
pub(crate) fn is_binary_file(path: &Path) -> Result<bool, String> {
    let mut file =
        File::open(path).map_err(|err| format!("cannot open '{}': {err}", path.display()))?;
    let mut buf = [0u8; BINARY_SNIFF_BYTES];
    let n = file
        .read(&mut buf)
        .map_err(|err| format!("cannot read '{}': {err}", path.display()))?;
    Ok(buf[..n].contains(&0u8))
}

/// Reads a UTF-8 text file with 1-indexed line numbers, optional `offset`/`limit`,
/// binary rejection, per-line char capping, and head+tail output truncation.
pub fn read_file(
    ws: &WorkspaceRoot,
    path: &str,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<String, String> {
    let resolved = ws.resolve_existing(path)?;
    if resolved.is_dir() {
        return Err(format!("'{path}' is a directory; use list_dir instead"));
    }

    if is_binary_file(&resolved)? {
        return Err(format!(
            "cannot read binary file '{path}' (contains NUL byte)"
        ));
    }

    let content = fs::read_to_string(&resolved)
        .map_err(|err| format!("cannot read '{path}' as UTF-8 text: {err}"))?;

    let lines: Vec<&str> = content.lines().collect();
    let total_lines = lines.len();
    if total_lines == 0 {
        return Ok("(empty file)".to_string());
    }

    let start_line = offset.unwrap_or(1).max(1);
    if start_line > total_lines {
        return Err(format!(
            "offset {start_line} is beyond end of '{path}' ({total_lines} lines)"
        ));
    }

    let count = limit.unwrap_or(DEFAULT_READ_LIMIT).max(1);
    let start_idx = start_line - 1;
    let end_idx = start_idx.saturating_add(count).min(total_lines);

    let mut out = String::new();
    for (idx, line) in lines[start_idx..end_idx].iter().enumerate() {
        let line_no = start_line + idx;
        if idx > 0 {
            out.push('\n');
        }
        let clipped = truncate_line(line, MAX_LINE_CHARS);
        out.push_str(&format!("{line_no:>4} | {clipped}"));
    }

    if end_idx < total_lines {
        out.push_str(&format!(
            "\n... (showing lines {start_line}-{end_idx} of {total_lines})"
        ));
    }

    Ok(truncate_head_tail(&out, MAX_TOOL_OUTPUT_BYTES))
}

fn truncate_line(line: &str, max_chars: usize) -> String {
    match line.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => format!("{}... [line truncated]", &line[..byte_idx]),
        None => line.to_string(),
    }
}

/// Writes `content` atomically to `path` inside `ws`.
pub fn write_file(ws: &WorkspaceRoot, path: &str, content: &str) -> Result<String, String> {
    let resolved = ws.resolve_for_write(path)?;
    atomic_write(&resolved, content)?;
    let bytes = content.len();
    let lines = content.lines().count();
    Ok(format!("wrote {bytes} bytes ({lines} lines) to {path}"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::{atomic_write, read_file, write_file};
    use crate::tools::sandbox::WorkspaceRoot;

    #[test]
    fn read_file_returns_line_numbers_with_offset_limit_and_footer() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let content = (1..=10)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(dir.path().join("sample.txt"), content).unwrap();

        let out = read_file(&ws, "sample.txt", Some(3), Some(4)).unwrap();
        assert_eq!(
            out,
            "   3 | line 3\n   4 | line 4\n   5 | line 5\n   6 | line 6\n... (showing lines 3-6 of 10)"
        );

        let tail = read_file(&ws, "sample.txt", Some(9), Some(5)).unwrap();
        assert_eq!(tail, "   9 | line 9\n  10 | line 10");
    }

    #[test]
    fn read_file_truncates_long_utf8_line_safely() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let long = "é".repeat(2500);
        fs::write(dir.path().join("long.txt"), long).unwrap();

        let out = read_file(&ws, "long.txt", None, None).unwrap();
        assert!(out.starts_with("   1 | "));
        assert!(out.ends_with("... [line truncated]"));
        let line_body = out
            .strip_prefix("   1 | ")
            .unwrap()
            .strip_suffix("... [line truncated]")
            .unwrap();
        assert_eq!(line_body.chars().count(), 2000);
    }

    #[test]
    fn read_file_rejects_binary_file() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        fs::write(dir.path().join("bin.dat"), b"abc\0def").unwrap();

        let err = read_file(&ws, "bin.dat", None, None).unwrap_err();
        assert!(err.contains("binary"));
    }

    #[test]
    fn atomic_write_creates_nested_dirs_and_replaces_content() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("a/b/c/file.txt");

        atomic_write(&target, "first").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");

        atomic_write(&target, "second").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "second");

        let leftover: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftover.len(), 1);
    }

    #[test]
    fn rejects_workspace_escape_for_read_and_write() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        assert!(read_file(&ws, "../outside.txt", None, None).is_err());
        assert!(write_file(&ws, "../outside.txt", "nope").is_err());
    }

    #[test]
    fn write_file_reports_bytes_and_lines() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        let msg = write_file(&ws, "nested/note.md", "alpha\nbeta\n").unwrap();
        assert_eq!(msg, "wrote 11 bytes (2 lines) to nested/note.md");
        assert_eq!(
            fs::read_to_string(dir.path().join("nested/note.md")).unwrap(),
            "alpha\nbeta\n"
        );
    }
}
