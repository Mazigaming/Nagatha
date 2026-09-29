# docs/DECISIONS.md

## Decision Log

*Update at the end of every phase.*

### 2026-09-24: Project bootstrap
- **Name:** Nagatha — binary is `nagatha`, config in `~/.config/nagatha/`.
- **Language:** Rust stable, workspace layout per roadmap.
- **Scripting:** Lua 5.4 via `mlua` (vendored).
- **Platform layers:** separate crates, no OS calls in core.
- **Config:** TOML with serde; `config.toml` and `rules.toml`.
- **Persistence:** JSONL minute log + daily JSON rollup, 90-day retention.
- **CI:** GitHub Actions matrix (ubuntu, windows) from day one.
