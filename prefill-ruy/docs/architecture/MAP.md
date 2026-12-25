# ruy v2 — System Map

A 3-minute mental model of `ruy` v2: an opinionated, single-binary Rust coding agent CLI built headless-first, with a full-screen TUI layered on top of the same event stream.

```mermaid
flowchart LR
    User["User / Eval Harness"] --> CLI["cli (args, config, modes)"]
    CLI -->|Phase 1| Headless["headless runner (--prompt / --json)"]
    CLI -->|Phase 2| TUI["tui (full-screen ratatui)"]

    Headless <-->|UserCommand / AgentEvent| Engine["engine (agent loop, budget, compaction)"]
    TUI <-->|UserCommand / AgentEvent| Engine

    Engine <--> Provider["provider (Anthropic + OpenAI-compat SSE)"]
    Engine <--> Tools["tools (read, edit, write, search, bash)"]
    Engine --> Session["session (JSONL persistence)"]
    Engine --> Metrics["metrics (tokens, latency, tool errors)"]

    Provider <--> LLM["LLM APIs (HTTPS + SSE)"]
    Tools <--> FS["Workspace FS & Subprocess Shell"]
```

## Architecture Docs

| Doc | What it covers |
| --- | --- |
| [HLD.md](./HLD.md) | Top-level components, request/event flows, external APIs, and trust boundaries |
| [LLD.md](./LLD.md) | Module layout, narrow Rust interfaces, agent state machine, invariants, and test seams |
| [FAILURE-MODES.md](./FAILURE-MODES.md) | Failure matrix: API/SSE drops, malformed tool args, hung bash commands, context overflow |
| [SCALE-PERF.md](./SCALE-PERF.md) | Hot paths, token/cache/latency budgets, why v0.3 hit 94s avg, and 10x/100x limits |

## Related Docs
- Statement of Intent: [../intent/ruy-v2.md](../intent/ruy-v2.md)
- Quality Constraints: [../../CONSTRAINTS.md](../../CONSTRAINTS.md)
- Capability Map & Specs: [../../spec/capability-map.md](../../spec/capability-map.md)
- Codebase Reading Guides: [../guide/README.md](../guide/README.md)
