#![allow(dead_code)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::metrics::RunMetrics;
use crate::types::Message;

/// One record written per line in an append-only JSONL session log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SessionRecord {
    Header {
        version: u32,
        model: String,
        workspace: String,
    },
    Message {
        message: Message,
    },
    Metrics {
        metrics: RunMetrics,
    },
}

/// Append-only JSONL persistence for conversation history and run metrics.
#[derive(Debug, Clone)]
pub struct SessionStore {
    path: PathBuf,
}

impl SessionStore {
    /// Opens or creates a session log, creating parent directories if needed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "failed to create session directory {}: {err}",
                    parent.display()
                )
            })?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|err| format!("failed to open session file {}: {err}", path.display()))?;
        Ok(Self { path })
    }

    /// Appends one serialized `SessionRecord` line and flushes immediately.
    pub fn append(&self, record: &SessionRecord) -> Result<(), String> {
        let mut line = serde_json::to_string(record)
            .map_err(|err| format!("failed to serialize session record: {err}"))?;
        line.push('\n');

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|err| format!("failed to open session file {}: {err}", self.path.display()))?;
        file.write_all(line.as_bytes()).map_err(|err| {
            format!(
                "failed to write session file {}: {err}",
                self.path.display()
            )
        })?;
        file.flush().map_err(|err| {
            format!(
                "failed to flush session file {}: {err}",
                self.path.display()
            )
        })?;
        Ok(())
    }

    /// Reads and parses all non-empty JSONL records from `path`.
    pub fn load(path: impl AsRef<Path>) -> Result<Vec<SessionRecord>, String> {
        let path = path.as_ref();
        let contents = fs::read_to_string(path)
            .map_err(|err| format!("failed to read session file {}: {err}", path.display()))?;

        let mut records = Vec::new();
        for (idx, line) in contents.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let record: SessionRecord = serde_json::from_str(trimmed).map_err(|err| {
                format!(
                    "invalid session record at {} line {}: {err}",
                    path.display(),
                    idx + 1
                )
            })?;
            records.push(record);
        }
        Ok(records)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::{SessionRecord, SessionStore};
    use crate::metrics::RunMetrics;
    use crate::types::{ContentBlock, Message, Role, TokenUsage};

    #[test]
    fn session_store_appends_and_reloads_jsonl_records() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("nested").join("session.jsonl");
        let store = SessionStore::open(&path).unwrap();

        let header = SessionRecord::Header {
            version: 2,
            model: "claude-sonnet-4-6".to_string(),
            workspace: "/repo".to_string(),
        };
        let msg = SessionRecord::Message {
            message: Message {
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Done.".to_string(),
                }],
            },
        };
        let metrics = SessionRecord::Metrics {
            metrics: RunMetrics {
                turns: 1,
                total_usage: TokenUsage {
                    input: 100,
                    output: 20,
                    cache_read: 50,
                    cache_write: 0,
                },
                tool_calls: 1,
                tool_errors: 0,
                ttft_ms: Some(90),
                duration_ms: 250,
                compactions: 0,
                stop_reason: "end_turn".to_string(),
            },
        };

        store.append(&header).unwrap();
        store.append(&msg).unwrap();
        store.append(&metrics).unwrap();

        let loaded = SessionStore::load(&path).unwrap();
        assert_eq!(loaded, vec![header, msg, metrics]);
    }
}
