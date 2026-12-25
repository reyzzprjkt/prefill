use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;

use super::files::is_binary_file;
use super::sandbox::WorkspaceRoot;
use super::truncate::{MAX_TOOL_OUTPUT_BYTES, truncate_head_tail};

const DEFAULT_MAX_RESULTS: usize = 50;
const MAX_SEARCH_RESULTS: usize = 200;
const DEFAULT_DIR_DEPTH: usize = 2;
const MAX_DIR_DEPTH: usize = 5;
const MAX_DIR_ENTRIES: usize = 200;
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules"];

/// Searches files under `path` (default `.`) using `rg`, falling back to a
/// pure-Rust recursive substring search if `rg` is not installed.
pub async fn search(
    ws: &WorkspaceRoot,
    pattern: &str,
    path: Option<&str>,
    glob: Option<&str>,
    max_results: Option<usize>,
) -> Result<String, String> {
    if pattern.is_empty() {
        return Err("search pattern cannot be empty".to_string());
    }
    let resolved = ws.resolve_existing(path.unwrap_or("."))?;
    let limit = max_results
        .unwrap_or(DEFAULT_MAX_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS);
    let rel_target = resolved
        .strip_prefix(ws.root())
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut cmd = Command::new("rg");
    cmd.current_dir(ws.root())
        .args(["--line-number", "--no-heading", "--color", "never"])
        .args(["--max-count", &limit.to_string()]);
    for skip in SKIP_DIRS {
        cmd.args(["--glob", &format!("!{skip}/**")]);
    }
    if let Some(g) = glob.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(["--glob", g]);
    }
    cmd.args(["--", pattern])
        .arg(rel_target)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = match cmd.output().await {
        Ok(out) => out,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return search_fallback(ws, pattern, &resolved, glob, limit);
        }
        Err(err) => return Err(format!("failed to run rg: {err}")),
    };

    match output.status.code() {
        Some(0) => {
            let text = String::from_utf8_lossy(&output.stdout);
            let lines: Vec<&str> = text.lines().collect();
            let capped = lines.len() > limit;
            Ok(finish_matches(
                &lines[..lines.len().min(limit)],
                capped,
                limit,
            ))
        }
        Some(1) => Ok("no matches found".to_string()),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = stderr.trim();
            Err(if msg.is_empty() {
                format!("rg exited with status {}", output.status)
            } else {
                format!("rg failed: {msg}")
            })
        }
    }
}

fn finish_matches(lines: &[impl AsRef<str>], truncated: bool, limit: usize) -> String {
    if lines.is_empty() {
        return "no matches found".to_string();
    }
    let mut out = lines
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join("\n");
    if truncated {
        out.push_str(&format!("\n... (truncated at {limit} matches)"));
    }
    truncate_head_tail(&out, MAX_TOOL_OUTPUT_BYTES)
}

struct SearchState<'a> {
    root: &'a Path,
    pattern: &'a str,
    glob: Option<&'a str>,
    limit: usize,
    matches: Vec<String>,
    truncated: bool,
}

/// Pure-Rust recursive substring search used when `rg` is unavailable.
pub(crate) fn search_fallback(
    ws: &WorkspaceRoot,
    pattern: &str,
    target: &Path,
    glob: Option<&str>,
    max_results: usize,
) -> Result<String, String> {
    let mut state = SearchState {
        root: ws.root(),
        pattern,
        glob: glob.map(str::trim).filter(|s| !s.is_empty()),
        limit: max_results.clamp(1, MAX_SEARCH_RESULTS),
        matches: Vec::new(),
        truncated: false,
    };
    walk_search(target, &mut state)?;
    Ok(finish_matches(&state.matches, state.truncated, state.limit))
}

fn walk_search(current: &Path, state: &mut SearchState<'_>) -> Result<(), String> {
    if state.truncated {
        return Ok(());
    }
    if current.is_file() {
        search_file(current, state);
        return Ok(());
    }
    for entry in sorted_entries(current)? {
        if state.truncated {
            break;
        }
        let name = entry.file_name();
        if SKIP_DIRS.contains(&name.to_string_lossy().as_ref()) {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            walk_search(&entry.path(), state)?;
        } else if ft.is_file() {
            search_file(&entry.path(), state);
        }
    }
    Ok(())
}

fn search_file(file: &Path, state: &mut SearchState<'_>) {
    let rel = file
        .strip_prefix(state.root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let fname = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(g) = state.glob
        && !matches_glob(&rel, &fname, g)
    {
        return;
    }
    if is_binary_file(file).unwrap_or(true) {
        return;
    }
    let Ok(content) = fs::read_to_string(file) else {
        return;
    };
    for (idx, line) in content.lines().enumerate() {
        if line.contains(state.pattern) {
            if state.matches.len() >= state.limit {
                state.truncated = true;
                return;
            }
            state.matches.push(format!("{rel}:{}:{line}", idx + 1));
        }
    }
}

/// Lists directory contents inside `ws`, sorted, skipping build/VCS dirs, capped at 200 entries.
pub fn list_dir(
    ws: &WorkspaceRoot,
    path: Option<&str>,
    depth: Option<usize>,
) -> Result<String, String> {
    let raw = path.unwrap_or(".");
    let resolved = ws.resolve_existing(raw)?;
    if !resolved.is_dir() {
        return Err(format!("'{raw}' is not a directory"));
    }
    let max_depth = depth.unwrap_or(DEFAULT_DIR_DEPTH).clamp(1, MAX_DIR_DEPTH);
    let mut lines = Vec::new();
    let truncated = walk_list(&resolved, 0, max_depth, &mut lines)?;
    if lines.is_empty() {
        return Ok("(empty directory)".to_string());
    }
    let mut out = lines.join("\n");
    if truncated {
        out.push_str(&format!("\n... (truncated at {MAX_DIR_ENTRIES} entries)"));
    }
    Ok(out)
}

fn walk_list(
    dir: &Path,
    level: usize,
    max_depth: usize,
    lines: &mut Vec<String>,
) -> Result<bool, String> {
    let indent = "  ".repeat(level);
    for entry in sorted_entries(dir)? {
        if lines.len() >= MAX_DIR_ENTRIES {
            return Ok(true);
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            lines.push(format!("{indent}{name}/"));
            if level + 1 < max_depth && walk_list(&entry.path(), level + 1, max_depth, lines)? {
                return Ok(true);
            }
        } else {
            lines.push(format!("{indent}{name}"));
        }
    }
    Ok(false)
}

fn sorted_entries(dir: &Path) -> Result<Vec<fs::DirEntry>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("cannot read '{}': {e}", dir.display()))?;
    let mut entries = rd
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("error reading '{}': {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

fn matches_glob(rel_path: &str, file_name: &str, glob: &str) -> bool {
    let pat = glob.strip_prefix("**/").unwrap_or(glob);
    let cand = if pat.contains('/') {
        rel_path
    } else {
        file_name
    };
    let (p, t) = (pat.as_bytes(), cand.as_bytes());
    let (mut pi, mut ti, mut star, mut m) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            m = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            m += 1;
            ti = m;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::{list_dir, search, search_fallback};
    use crate::tools::sandbox::WorkspaceRoot;

    fn seed(root: &std::path::Path) {
        for d in ["src/sub", ".git", "target", "node_modules"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let files: &[(&str, &[u8])] = &[
            ("src/main.rs", b"fn main() { println!(\"needle\"); }\n"),
            ("src/sub/mod.rs", b"// needle in sub\n"),
            ("README.md", b"needle in readme\n"),
            ("bin.dat", b"needle\0binary"),
            (".git/config", b"needle\n"),
            ("target/out.txt", b"needle\n"),
            ("node_modules/pkg.js", b"needle\n"),
        ];
        for (rel, bytes) in files {
            fs::write(root.join(rel), bytes).unwrap();
        }
    }

    fn assert_rs_only(out: &str) {
        assert!(out.contains("src/main.rs:1:") && out.contains("src/sub/mod.rs:1:"));
        for skip in ["README.md", "bin.dat", ".git/", "target/", "node_modules/"] {
            assert!(!out.contains(skip));
        }
    }

    #[tokio::test]
    async fn search_finds_matches_and_skips_ignored_dirs() {
        let dir = tempdir().unwrap();
        seed(dir.path());
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        let out = search(&ws, "needle", None, Some("*.rs"), None)
            .await
            .unwrap();
        assert_rs_only(&out);
    }

    #[test]
    fn search_fallback_supports_glob_and_skips_ignored_and_binary_files() {
        let dir = tempdir().unwrap();
        seed(dir.path());
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        assert_rs_only(&search_fallback(&ws, "needle", ws.root(), Some("*.rs"), 10).unwrap());
    }

    #[test]
    fn list_dir_respects_depth_sorting_and_skip_dirs() {
        let dir = tempdir().unwrap();
        seed(dir.path());
        let ws = WorkspaceRoot::new(dir.path()).unwrap();
        assert_eq!(
            list_dir(&ws, None, Some(1)).unwrap(),
            "README.md\nbin.dat\nsrc/"
        );
        let d2 = list_dir(&ws, None, Some(2)).unwrap();
        assert!(d2.contains("src/\n  main.rs\n  sub/") && !d2.contains("mod.rs"));
        assert!(list_dir(&ws, None, Some(3)).unwrap().contains("    mod.rs"));
    }
}
