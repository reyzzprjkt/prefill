# Failure Modes & Recovery `[PROPOSED]`

| Failure Trigger | Blast Radius | Detection | Handling | Recovery |
| --- | --- | --- | --- | --- |
| HTTP 429 / 5xx from LLM API | Current turn stalls | HTTP status code in `provider` | Exponential backoff with jitter (max 3 retries), honoring `Retry-After` | Resume turn transparently; fail turn cleanly if retries exhausted |
| Mid-stream SSE disconnect | Partial text / truncated tool JSON | EOF before `message_stop` / `[DONE]` | Discard incomplete tool call; do not execute partial JSON | Retry turn once or surface clean error to user |
| Model sends invalid tool name or bad JSON args | Single tool call fails | Schema/JSON parse error in `tools` | Return concise, actionable error `ToolResult` showing expected schema/hint | Model self-corrects on next turn; loop-breaker stops after N identical failures |
| `edit_file` target string not found | Single edit fails | Exact match miss in `files.rs` | Return nearby line snippet / mismatch hint (cuts repeat tool errors!) | Model retries with exact context instead of guessing blindly |
| `bash` command hangs or spawns background child | Turn blocks forever | `tokio::time::timeout` expires | Kill child process group (`killpg`), return partial stdout/stderr + timeout note | Engine stays responsive; model sees timeout output |
| Context window approaches limit | API 400 error / degraded reasoning | Token usage from provider + local estimator | Trigger `compaction` (prune stale large tool outputs first, then summarize old turns) | Continue session seamlessly within token budget |
| Repeated doom-loop (same failing tool call 3x) | Burns tokens & time | `budget::LoopDetector` hash of `(tool, args, error)` | Inject firm redirect message or stop turn at cap | Prevents runaway cost on stuck tasks |
| Process killed / timeout in evals (`SIGTERM`) | Lost metrics (v0.3 bug on pylint-6528!) | `tokio::signal` handler | Flush final `--json` telemetry summary on shutdown/timeout | Eval harness always records accurate tokens & partial state |
