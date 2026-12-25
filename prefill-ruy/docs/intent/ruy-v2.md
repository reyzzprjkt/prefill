# Statement of Intent — ruy v2

- **Outcome:** Rebuild `ruy` (`crates/ruy`) from scratch in Rust on branch `ruy/v2` as an opinionated, standalone coding agent CLI — starting with a high-performing headless core and adding a full-screen Claude Code / OpenCode-style TUI only after the core beats our benchmarks.
- **User:** Developers using a fast, lightweight standalone coding agent CLI (and dogfooding daily, with a future cloud coding agent product in mind later).
- **Why now:** v0.3 was vibe-coded without the engineering skills workflow (e.g. a 3,245-line `engine.rs`); this rewrite uses the skills discipline properly and ensures every line of Rust is clean, minimal, and understood.
- **Success:** Beat `pi`, `opencode`, and Vercel's `fx` on `ruy-evals` / SWE-bench Verified benchmarks — prioritizing resolve rate, lowest token usage per task, lowest tool-call error rate, faster task completion, and tiny runtime footprint (binary size, cold start, RSS).
- **Constraint:** Beginner-friendly, readable Rust; Anthropic native + OpenAI-compatible providers only; opinionated architecture with zero plugin/extensibility bloat.
- **Out of scope:** Embeddable library / SDK / Wasm target, plugins or extensibility (no MCP, no custom hooks, no custom skills loader), `/rewind` & `/replay`, provider-specific bloat beyond Anthropic + OpenAI-compatible, and any cloud coding agent integration.
