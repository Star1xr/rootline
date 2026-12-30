use clap::{Parser, Subcommand};
use rootline_core::{doctor, scan, scan_with_threads};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    version,
    about = "Fast, local repository intelligence. No AI required."
)]
struct Cli {
    #[arg(long, global = true, default_value = ".")]
    path: PathBuf,
    #[arg(long, global = true)]
    json: bool,
    /// Number of scanner workers (1–64). Defaults to detected CPUs, capped at 8.
    #[arg(long, global = true)]
    threads: Option<usize>,
    #[arg(long, global = true, conflicts_with = "json")]
    quiet: bool,
    #[command(subcommand)]
    command: Option<Command>,
}
#[derive(Subcommand)]
enum Command {
    /// Inspect project manifests and file counts.
    Scan,
    /// Summarize the repository.
    Info,
    /// Diagnose missing build tooling and malformed manifests.
    Doctor,
}
fn run(cli: Cli) -> Result<bool, Box<dyn std::error::Error>> {
    let report = match cli.threads {
        Some(n) => scan_with_threads(&cli.path, n)?,
        None => scan(&cli.path)?,
    };
    match cli.command.unwrap_or(Command::Info) {
        Command::Scan | Command::Info => {
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if !cli.quiet {
                println!("Rootline | {}", report.root.display());
                println!(
                    "{} files · {} bytes · Git: {}",
                    report.files, report.bytes, report.git
                );
                for (language, count) in &report.languages {
                    println!("  {language:<16} {count}");
                }
                for m in &report.manifests {
                    println!("  [{}] {}", m.kind, m.path.display());
                    if let Some(name) = &m.package {
                        println!("    Package: {name}");
                    }
                    if let Some(version) = &m.version {
                        println!("    Version: {version}");
                    }
                    if let Some(deps) = m.dependencies {
                        println!("    Direct dependency names: {deps}");
                    }
                }
                for warning in &report.warnings {
                    eprintln!("warning: {warning}");
                }
            }
            Ok(false)
        }
        Command::Doctor => {
            let diagnosis = doctor(&report);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&diagnosis)?);
            } else if !diagnosis.findings.is_empty() {
                for f in &diagnosis.findings {
                    if let Some(path) = &f.path {
                        println!("[{}] {}: {}", f.level, path.display(), f.message);
                    } else {
                        println!("[{}] {}", f.level, f.message);
                    }
                }
            } else if !cli.quiet {
                println!("No issues detected by available checks.");
            }
            Ok(diagnosis.findings.iter().any(|f| f.level == "error"))
        }
    }
}
fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(e) => {
            eprintln!("rootline: {e}");
            ExitCode::from(2)
        }
    }
}
