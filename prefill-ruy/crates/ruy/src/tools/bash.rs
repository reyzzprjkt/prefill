use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use super::sandbox::WorkspaceRoot;
use super::truncate::{MAX_TOOL_OUTPUT_BYTES, truncate_head_tail};

const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 300;
const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const DRAIN_GRACE_MS: u64 = 250;

/// Executes `command` via `sh -c` inside `ws.root()` with a timeout and
/// Unix process-group cleanup (`killpg`) so background children cannot hang.
pub async fn run_bash(
    ws: &WorkspaceRoot,
    command: &str,
    timeout_secs: Option<u64>,
) -> Result<String, String> {
    if command.trim().is_empty() {
        return Err("command cannot be empty".to_string());
    }

    let timeout_secs = timeout_secs
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(1, MAX_TIMEOUT_SECS);
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(command)
        .current_dir(ws.root())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|err| format!("failed to spawn shell command: {err}"))?;
    let pgid = child.id();
    let mut pg_guard = ProcessGroupGuard(pgid);

    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    let out_task = child
        .stdout
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&stdout_buf)));
    let err_task = child
        .stderr
        .take()
        .map(|pipe| spawn_pipe_reader(pipe, Arc::clone(&stderr_buf)));

    match tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait()).await {
        Ok(wait_result) => {
            pg_guard.defuse();
            let status = wait_result
                .map_err(|err| format!("failed while waiting for shell command: {err}"))?;
            finish_reader(out_task).await;
            finish_reader(err_task).await;

            let combined = combine_streams(&stdout_buf, &stderr_buf).await;
            let truncated = truncate_head_tail(&combined, MAX_TOOL_OUTPUT_BYTES);
            let exit_code = status.code().unwrap_or(-1);
            if truncated.is_empty() {
                Ok(format!("[exit code: {exit_code}]"))
            } else {
                Ok(format!("{truncated}\n[exit code: {exit_code}]"))
            }
        }
        Err(_) => {
            kill_process_group(pgid);
            let _ = child.kill().await;
            let _ = child.wait().await;
            pg_guard.defuse();
            finish_reader(out_task).await;
            finish_reader(err_task).await;

            let partial = combine_streams(&stdout_buf, &stderr_buf).await;
            let truncated = truncate_head_tail(&partial, MAX_TOOL_OUTPUT_BYTES);
            if truncated.is_empty() {
                Err(format!(
                    "command timed out after {timeout_secs}s (process group killed)"
                ))
            } else {
                Err(format!(
                    "{truncated}\n\n[command timed out after {timeout_secs}s; process group killed]"
                ))
            }
        }
    }
}

struct ProcessGroupGuard(Option<u32>);

impl ProcessGroupGuard {
    fn defuse(&mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessGroupGuard {
    fn drop(&mut self) {
        kill_process_group(self.0);
    }
}

fn spawn_pipe_reader<R>(mut pipe: R, buf: Arc<Mutex<Vec<u8>>>) -> JoinHandle<()>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut locked = buf.lock().await;
                    if locked.len() < MAX_CAPTURE_BYTES {
                        let remaining = MAX_CAPTURE_BYTES - locked.len();
                        let take = n.min(remaining);
                        locked.extend_from_slice(&chunk[..take]);
                    }
                }
            }
        }
    })
}

async fn finish_reader(task: Option<JoinHandle<()>>) {
    let Some(mut handle) = task else {
        return;
    };
    if tokio::time::timeout(Duration::from_millis(DRAIN_GRACE_MS), &mut handle)
        .await
        .is_err()
    {
        handle.abort();
    }
}

async fn combine_streams(
    stdout_buf: &Arc<Mutex<Vec<u8>>>,
    stderr_buf: &Arc<Mutex<Vec<u8>>>,
) -> String {
    let stdout = String::from_utf8_lossy(&stdout_buf.lock().await).into_owned();
    let stderr = String::from_utf8_lossy(&stderr_buf.lock().await).into_owned();

    match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => String::new(),
        (false, true) => stdout.trim_end_matches('\n').to_string(),
        (true, false) => format!("--- stderr ---\n{}", stderr.trim_end_matches('\n')),
        (false, false) => format!(
            "{}\n--- stderr ---\n{}",
            stdout.trim_end_matches('\n'),
            stderr.trim_end_matches('\n')
        ),
    }
}

fn kill_process_group(pgid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pgid {
        // SAFETY: `pid` is the process group leader created by `Command::process_group(0)`.
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = pgid;
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tempfile::tempdir;

    use super::run_bash;
    use crate::tools::sandbox::WorkspaceRoot;

    #[tokio::test]
    async fn captures_stdout_stderr_and_exit_code() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        let out = run_bash(&ws, "echo hello; echo oops >&2; exit 7", Some(5))
            .await
            .unwrap();
        assert!(out.contains("hello"));
        assert!(out.contains("--- stderr ---\noops"));
        assert!(out.contains("[exit code: 7]"));
    }

    #[tokio::test]
    async fn truncates_large_output_head_and_tail() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        let cmd = "i=1; while [ $i -le 1500 ]; do echo \"line $i padding padding padding padding\"; i=$((i+1)); done";
        let out = run_bash(&ws, cmd, Some(10)).await.unwrap();
        assert!(out.contains("line 1 padding"));
        assert!(out.contains("... [truncated "));
        assert!(out.contains("line 1500 padding"));
        assert!(out.contains("[exit code: 0]"));
    }

    #[tokio::test]
    async fn timeout_kills_background_child_promptly() {
        let dir = tempdir().unwrap();
        let ws = WorkspaceRoot::new(dir.path()).unwrap();

        let start = Instant::now();
        let err = run_bash(&ws, "echo partial; sleep 30 & wait", Some(1))
            .await
            .unwrap_err();
        let elapsed = start.elapsed();

        assert!(err.contains("partial"));
        assert!(err.contains("timed out after 1s"));
        assert!(
            elapsed < Duration::from_secs(5),
            "expected prompt timeout teardown, took {elapsed:?}"
        );
    }
}
