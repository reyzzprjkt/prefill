use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Enforces that all file tool paths stay strictly inside the workspace directory.
#[derive(Debug, Clone)]
pub struct WorkspaceRoot {
    root: PathBuf,
}

impl WorkspaceRoot {
    pub fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        let canonical = fs::canonicalize(root.as_ref()).map_err(|err| {
            format!(
                "invalid workspace root '{}': {err}",
                root.as_ref().display()
            )
        })?;
        Ok(Self { root: canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves a path that must already exist on disk and lie inside `self.root`.
    pub fn resolve_existing(&self, raw_path: &str) -> Result<PathBuf, String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("path cannot be empty".to_string());
        }

        let candidate = self.root.join(trimmed);
        let canonical = fs::canonicalize(&candidate)
            .map_err(|err| format!("cannot access '{raw_path}': {err}"))?;

        if !canonical.starts_with(&self.root) {
            return Err(format!(
                "path '{raw_path}' escapes workspace root '{}'",
                self.root.display()
            ));
        }

        Ok(canonical)
    }

    /// Resolves a path for writing, even when the file or its parent folders do not exist yet.
    pub fn resolve_for_write(&self, raw_path: &str) -> Result<PathBuf, String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("path cannot be empty".to_string());
        }

        let candidate = self.root.join(trimmed);
        if candidate.symlink_metadata().is_ok() {
            return self.resolve_existing(trimmed);
        }

        let mut current = candidate.as_path();
        let mut missing_tail: Vec<OsString> = Vec::new();

        while !current.exists() {
            let name = current.file_name().ok_or_else(|| {
                format!(
                    "path '{raw_path}' escapes workspace root '{}'",
                    self.root.display()
                )
            })?;
            missing_tail.push(name.to_os_string());
            current = current.parent().ok_or_else(|| {
                format!(
                    "path '{raw_path}' escapes workspace root '{}'",
                    self.root.display()
                )
            })?;
        }

        let mut resolved = fs::canonicalize(current)
            .map_err(|err| format!("cannot access parent of '{raw_path}': {err}"))?;

        if !resolved.starts_with(&self.root) {
            return Err(format!(
                "path '{raw_path}' escapes workspace root '{}'",
                self.root.display()
            ));
        }

        for segment in missing_tail.into_iter().rev() {
            resolved.push(segment);
        }

        Ok(resolved)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use tempfile::tempdir;

    use super::WorkspaceRoot;

    #[test]
    fn allows_existing_and_nested_new_files_inside_workspace() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        let existing = dir.path().join("hello.txt");
        fs::write(&existing, "hi").unwrap();

        let resolved = ws.resolve_existing("hello.txt").unwrap();
        assert_eq!(resolved, fs::canonicalize(&existing).unwrap());

        let new_file = ws.resolve_for_write("nested/dir/new.rs").unwrap();
        assert_eq!(new_file, ws.root().join("nested/dir/new.rs"));
    }

    #[test]
    fn rejects_parent_traversal_and_absolute_escape() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        assert!(ws.resolve_existing("../outside.txt").is_err());
        assert!(ws.resolve_for_write("../outside.txt").is_err());
        assert!(ws.resolve_for_write("missing/../../outside.txt").is_err());
        assert!(ws.resolve_for_write("/etc/passwd").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_workspace() {
        let workspace_dir = tempdir().unwrap();
        let outside_dir = tempdir().unwrap();
        let secret = outside_dir.path().join("secret.txt");
        fs::write(&secret, "top-secret").unwrap();

        let link = workspace_dir.path().join("escape_link");
        symlink(outside_dir.path(), &link).unwrap();

        let ws = WorkspaceRoot::new(workspace_dir.path()).unwrap();
        assert!(ws.resolve_existing("escape_link/secret.txt").is_err());
        assert!(ws.resolve_for_write("escape_link/new.txt").is_err());
    }
}
