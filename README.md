# Rootline

**Fast. Local. No AI required.**

Rootline is an early Rust-based repository inspection tool. Its goal is to make project structure, dependencies, environment issues, and change impact visible without cloud services or executing project code.

## Development build

```sh
cargo build --release --locked
cargo run -p rootline -- info --path .
cargo run -p rootline -- scan --json --path .
cargo run -p rootline -- doctor --path .
```

Current foundation: read-only repository scanning, manifest discovery, language file counts, PATH checks, Cargo TOML validation and versioned JSON output. Ignores common generated directories, respects ignore rules, and does not follow symlinks or execute project scripts.

Planned: incremental indexing and benchmarks, dependency graph, symbol search, change-impact analysis, CI checks, optional local MCP, and Cargo/npm/npx distribution. Package names and availability are not confirmed yet.

This is an early development snapshot, not a stable release.
