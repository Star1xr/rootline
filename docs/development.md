# Development

[Back to README](../README.md) · [Usage](usage.md)

The repository is a Rust workspace with two crates:

- `crates/rootline-cli`: command-line arguments and text/JSON output.
- `crates/rootline-core`: directory walking, project detection and Doctor checks.

Build and test with Rust 1.85 or later:

```sh
cargo build --release --locked
cargo test --workspace --locked
cargo run -p rootline -- scan --path .
```

Keep parsing and environment checks in the core crate. The scanner uses bounded parallel directory traversal and sorts manifest and warning lists so their order does not depend on worker scheduling.

## Native targets

The build matrix covers Linux, Windows and macOS on the x64 and ARM64 architectures, and Android ARM64. Android is cross-compiled with the NDK for the Rust `aarch64-linux-android` target at API level 24. Device testing is separate from successful compilation.

The npm package wraps these binaries with a Node.js launcher. The launcher selects a binary for the current platform and architecture, passes through arguments and preserves the process exit status. The package requires Node.js 18 or later. It does not download additional binaries during installation.

## Benchmark

The synthetic scan benchmark in `benchmarks/scan.py` creates a temporary directory containing small Rust files and compares one, two, four and eight scanner workers.

On Linux or macOS:

```sh
cargo build --release --locked
python3 benchmarks/scan.py target/release/rootline --files 10000 --rounds 5
```

Use `target/release/rootline.exe` as the binary path on Windows. Each line reports the median and minimum wall-clock scan time. The script validates the file count before accepting a timing. These are synthetic results; share the CPU, OS and filesystem alongside benchmark numbers.

## Reporting bugs

Include the installed version, platform, command and the output that surprised you. If you can reduce a detection problem to one manifest or a small directory of fixtures, do that rather than sharing an entire private repository. For new Doctor checks, use isolated fixtures or injected tool probes so tests do not depend on SDKs and compilers already installed on a CI runner.
