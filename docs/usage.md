# Usage

[Back to README](../README.md)

Rootline scans the directory you specify, then prints a summary or runs checks against the scan. The default directory is the current working directory.

## Commands

```sh
rootline info --path .
rootline scan --path .
rootline doctor --path .
```

Running Rootline without a subcommand is equivalent to `info`. In 0.2.1, `scan` and `info` produce the same report. The report includes the number and total size of regular files encountered, file counts by recognized language, and a list of detected project manifests. A `.git` entry in the scan root is reported as Git presence.

Doctor starts with the same scan, checks for build tools and reports unreadable manifests and some Cargo configuration errors. It does not invoke a compiler or verify that compilation succeeds.

## Options

The options below work before or after the subcommand.

| Option | Meaning |
| --- | --- |
| `--path <directory>` | Directory to inspect. Defaults to `.`. |
| `--json` | Write the report as JSON to standard output. |
| `--threads <1-64>` | Number of scanner workers. Defaults to the available CPU count, capped at eight. |
| `--quiet` | Suppress the ordinary scan summary or Doctor's no-issues message. Findings still print. Cannot be combined with `--json`. |
| `--version` | Print the installed version. |
| `--help` | Show command help. |

Use a single worker to compare scan behavior or timings:

```sh
rootline scan --threads 1
rootline scan --threads 4
```

## JSON reports

```sh
rootline scan --json > scan.json
rootline doctor --json > doctor.json
```

Both reports have `schema_version` (currently `1`) and `root` (the canonical directory path). A scan also contains:

- `git`: whether the root has a `.git` entry.
- `files`, `bytes`: regular file count and total size.
- `languages`: recognized language names mapped to file counts, not lines of code.
- `manifests`: entries with relative `path`, `kind`, `package`, `version`, `dependencies` and `diagnostic`. Fields that do not apply are null.
- `warnings`: scan errors encountered while walking the directory.

Doctor returns a `findings` array instead. Each finding has a `level`, `code`, `message` and nullable `path`. Check the structured `level` and `code` fields when consuming the output in a script rather than matching the wording of a message.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | The command completed; Doctor may still have warnings or informational findings. |
| 1 | Doctor found at least one error. |
| 2 | Rootline could not complete the command, or the command-line arguments were invalid. |

A clean Doctor run means that the available checks did not find a problem. It is not a guarantee that the project will build.

## What gets scanned

Rootline walks directories without following symlinks. It honors local ignore rules, including Git ignore and exclude files, but does not use the user's global Git ignore configuration. Hidden files are included unless ignored.

The following directory names are skipped by default: `.git`, `target`, `node_modules`, `.venv`, `build`, `dist`, `.rootline`, `.godot`, `.gradle`, `.dart_tool` and `__pycache__`.

Source language counts come from file extensions: Rust, C, C++, C/C++ headers, Python, JavaScript, TypeScript, Go and Java. Other files still count toward the total, but do not appear under a language name. Manifest reads are limited to 1 MiB; the scanner can report an unreadable manifest rather than parse it.
