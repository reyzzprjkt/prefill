# High-Level Design (HLD) `[PROPOSED]`

## System Topology

`ruy` is a single native Rust binary with two frontends (`headless` in Phase 1, `tui` in Phase 2) driving one decoupled `engine` over bounded async channels (`mpsc`).

```mermaid
sequenceDiagram
    participant U as User / Eval
    participant F as Frontend (Headless / TUI)
    participant E as Engine Loop
    participant P as Provider (SSE)
    participant T as Tool Runner

    U->>F: Prompt
    F->>E: UserCommand::Prompt(text)
    loop Until final answer or budget stop
        E->>P: stream_turn(system, messages, tools)
        P-->>E: TextDelta / ThinkingDelta / ToolCallDelta / Usage
        E-->>F: AgentEvent (streaming updates)
        alt Model requested tool calls
            E->>T: execute_batch(calls) (read-only in parallel, writes serial)
            T-->>E: ToolResult (truncated + structured errors)
            E-->>F: AgentEvent::ToolFinished
        end
    end
    E-->>F: AgentEvent::TurnDone(metrics)
    F-->>U: Final output / JSON summary
```

## External Dependencies & Trust Boundaries

| Boundary | Direction | Protocol / Mechanism | Trust / Safety Rule |
| --- | --- | --- | --- |
| LLM APIs (Anthropic / OpenAI-compat) | Outbound | HTTPS + SSE (`reqwest` + `rustls`) | API keys loaded only from env / `~/.config/ruy/.env`; never logged or echoed |
| Local Workspace Filesystem | Read / Write | Canonicalized path checks | Path traversal outside workspace root rejected by `sandbox` |
| Local Shell (`bash`) | Execute | Child process in dedicated process group | Hard timeout + process-group kill (`SIGKILL`) on cancel/timeout; destructive commands gated by permission policy in interactive mode |
| Local Session / Metrics Files | Write | Append-only JSONL under `~/.local/share/ruy/` | Best-effort atomic/line-buffered writes; never crash agent turn on telemetry I/O error |

## Explicit Non-Components (Out of Scope)
- No library/SDK/Wasm boundary.
- No plugin loader, MCP client, or external hook runner.
- No remote cloud orchestration.
