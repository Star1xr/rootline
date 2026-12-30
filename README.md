# <img src="assets/rootline-icon.svg" width="40" height="40" alt="" /> Rootline

Rootline is a command-line tool for inspecting unfamiliar repositories. Run it in a project directory to see what's there, which build systems it uses and which tools you might be missing.

It's written in Rust and runs locally. Once installed, it needs no internet connection, API key or AI service. It does not build the project or run its scripts.

## Install

With Node.js 18 or later:

```sh
npm install -g @star1xr/rootline
```

If you don't want a global installation:

```sh
npx @star1xr/rootline doctor
```

The npm package includes native binaries for Linux, Windows and macOS (x64 and ARM64), plus Android ARM64 for Termux. No Rust compiler is needed to use the package. Update an existing global installation with `npm update -g @star1xr/rootline`.

## Usage

Open a terminal in the repository you want to inspect.

```sh
rootline
rootline scan --json
rootline doctor
```

`rootline` and `rootline info` print file counts, repository size, detected languages and build manifests. `scan` currently returns the same information. `doctor` checks the build tools associated with the discovered manifests and reports problems it can detect without running the build.

For instance, in an Android project, Doctor can tell you whether the SDK was found and whether a Makefile's declared Android cross-compiler is available. It checks for a working Gradle wrapper layout before warning about a missing global Gradle installation.

## How it works

```mermaid
flowchart LR
    Repo["Project directory"] --> Walk["Parallel directory scan"]
    Walk --> Filter["Ignore rules and file metadata"]
    Filter --> Report["Repository report"]
    Filter --> Markers["Recognized manifests"]
    Markers --> Doctor["Doctor checks"]
    Report --> Output["Text or JSON"]
    Doctor --> Output
    classDef node fill:#263931,stroke:#708f79,color:#ecefed
    classDef result fill:#3d3737,stroke:#a86b65,color:#f0eeee
    class Repo,Walk,Filter,Markers,Doctor,Report node
    class Output result
```

The scanner reads directory entries and a limited amount of manifest content. Worker threads feed a bounded queue, and the reports are assembled and sorted before printing. Doctor uses the detected manifests to choose which tools to look for.

## Build from source

You'll need Rust 1.85 or later and Cargo.

```sh
git clone https://github.com/Star1xr/rootline.git
cd rootline
cargo build --release --locked
cargo test --workspace --locked
```

Run `target/release/rootline` (or `target/release/rootline.exe` on Windows). You can also run `cargo run -p rootline -- doctor --path .` while developing.

## Documentation

- [Commands, output and exit codes](docs/usage.md)
- [Project detection and Doctor checks](docs/project-types.md)
- [Builds and benchmarks](docs/development.md)

## Status

Rootline is at version 0.2.1. The scanner and Doctor are available today. Incremental indexing, dependency graphs, symbol search, change-impact analysis and optional MCP support are planned; they are not part of this release. Cargo registry distribution is also planned.

If a project is misidentified or Doctor misses a tool, please include the Rootline version, operating system and a small example of the relevant project files in a [GitHub issue](https://github.com/Star1xr/rootline/issues).
