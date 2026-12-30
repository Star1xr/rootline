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

Current foundation: bounded parallel repository scanning, manifest discovery, Cargo package/dependency summaries, language file counts, PATH checks, Cargo TOML validation and versioned JSON output. Ignores common generated directories, respects ignore rules, and does not follow symlinks or execute project scripts.

### Supported project markers

Rootline detects build and project manifests by filename or well-known extension. Cargo metadata is parsed; other formats are detected, not executed or fully parsed.

| Ecosystem | Recognized markers |
| --- | --- |
| Rust, C/C++ | Cargo, CMake, Make, Meson, Autotools, Bazel, SCons, Xmake, Ninja, qmake |
| JVM / Android | Gradle (Groovy/Kotlin DSL), Maven, Android manifests and native build files, sbt |
| Web / scripting | npm, Deno, Python, Ruby, Composer, Dart/Flutter (pubspec.yaml), LuaRocks |
| Other languages | Go, .NET, Swift, CocoaPods, Xcode, Elixir, Erlang, Clojure, Haskell, OCaml, Zig, D, Julia, Nim |
| Game projects | Godot, Unity, Unreal |

Use `--threads 1` for a sequential scan, or `--threads 4` to select a worker count. The default is detected CPUs, capped at eight.

## Platform targets

Linux and Windows (x86-64 and ARM64), macOS (Intel and Apple Silicon), and native Android/Termux ARM64 are build targets. Cross-platform tests run in the private CI workspace. Android builds use the NDK and the `aarch64-linux-android` Rust target (Android API 24+); actual device compatibility still requires testing.

For a Termux test binary, extract the Android tar archive in Termux’s home directory and install the executable:

```sh
tar -xzf rootline-Android-ARM64.tar.gz
install -m 755 rootline "$PREFIX/bin/rootline"
rootline --help
```

Planned: incremental indexing and benchmarks, dependency graph, symbol search, change-impact analysis, CI checks, optional local MCP, and Cargo/npm/npx distribution. Package names and availability are not confirmed yet.

This is an early development snapshot, not a stable release.
