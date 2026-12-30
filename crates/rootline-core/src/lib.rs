//! Read-only repository inspection. Never executes project code or contacts a network.
use ignore::{WalkBuilder, WalkState};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Manifest {
    pub path: PathBuf,
    pub kind: &'static str,
    pub package: Option<String>,
    pub version: Option<String>,
    pub dependencies: Option<usize>,
    pub diagnostic: Option<&'static str>,
}
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub root: PathBuf,
    pub git: bool,
    pub files: usize,
    pub bytes: u64,
    pub languages: BTreeMap<&'static str, usize>,
    pub manifests: Vec<Manifest>,
    pub warnings: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Finding {
    pub level: &'static str,
    pub code: &'static str,
    pub message: String,
    pub path: Option<PathBuf>,
}
#[derive(Debug, Serialize)]
pub struct Diagnosis {
    pub schema_version: u32,
    pub root: PathBuf,
    pub findings: Vec<Finding>,
}
const EXCLUDED: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".venv",
    "build",
    "dist",
    ".rootline",
];
fn language(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "rs" => Some("Rust"),
        "c" => Some("C"),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Some("C++"),
        "h" => Some("C/C++ header"),
        "py" => Some("Python"),
        "js" | "mjs" | "cjs" | "jsx" => Some("JavaScript"),
        "ts" | "tsx" => Some("TypeScript"),
        "go" => Some("Go"),
        "java" => Some("Java"),
        _ => None,
    }
}
fn inspect_manifest(root: &Path, path: &Path, kind: &'static str) -> Manifest {
    use std::io::Read;
    let mut result = Manifest {
        path: path.strip_prefix(root).unwrap_or(path).to_owned(),
        kind,
        package: None,
        version: None,
        dependencies: None,
        diagnostic: None,
    };
    // Limit reads to a single manifest and never read source files or secret values.
    let data = (|| -> io::Result<String> {
        let target = path.canonicalize()?;
        if !target.starts_with(root) || !fs::symlink_metadata(path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "outside project or not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "manifest too large",
            ));
        }
        String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    })();
    let Ok(data) = data else {
        result.diagnostic = Some("unreadable-manifest");
        return result;
    };
    if kind == "cargo" {
        match data.parse::<toml::Value>() {
            Ok(value) => {
                let package = value.get("package");
                result.package = package
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                result.version = package
                    .and_then(|p| p.get("version"))
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                let mut names = std::collections::BTreeSet::new();
                for group in ["dependencies", "dev-dependencies", "build-dependencies"] {
                    if let Some(table) = value.get(group).and_then(|v| v.as_table()) {
                        names.extend(table.keys().cloned());
                    }
                }
                result.dependencies = Some(names.len());
                if value.get("package").is_none() && value.get("workspace").is_none() {
                    result.diagnostic = Some("missing-cargo-section");
                }
            }
            Err(_) => result.diagnostic = Some("invalid-cargo-manifest"),
        }
    }
    // CMakeLists is detected, not executed or heuristically treated as a full parser.
    result
}

struct FileRecord {
    bytes: u64,
    language: Option<&'static str>,
    manifest: Option<Manifest>,
}
pub fn scan(path: &Path) -> io::Result<Report> {
    let threads = thread::available_parallelism().map_or(1, |n| n.get().min(8));
    scan_with_threads(path, threads)
}
pub fn scan_with_threads(path: &Path, threads: usize) -> io::Result<Report> {
    let root = path.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must be a directory",
        ));
    }
    if !(1..=64).contains(&threads) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "threads must be between 1 and 64",
        ));
    }
    let mut report = Report {
        schema_version: 1,
        git: root.join(".git").exists(),
        root: root.clone(),
        files: 0,
        bytes: 0,
        languages: BTreeMap::new(),
        manifests: Vec::new(),
        warnings: Vec::new(),
    };
    let depth_root = root.clone();
    let walker = WalkBuilder::new(&root)
        .hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .require_git(false)
        .threads(threads)
        .filter_entry(move |entry| {
            entry.path() == depth_root
                || !EXCLUDED.contains(&entry.file_name().to_string_lossy().as_ref())
        })
        .build_parallel();
    // Bounded channel = bounded memory while scanning large trees. Aggregate and sort deterministically.
    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel::<Result<FileRecord, String>>(256);
        let root_ref = &root;
        scope.spawn(move || {
            walker.run(|| {
                let tx = tx.clone();
                Box::new(move |item| {
                    let entry = match item {
                        Ok(entry) => entry,
                        Err(error) => {
                            let _ = tx.send(Err(error.to_string()));
                            return WalkState::Continue;
                        }
                    };
                    if !entry.file_type().is_some_and(|t| t.is_file()) {
                        return WalkState::Continue;
                    }
                    let path = entry.path();
                    let kind = match entry.file_name().to_str() {
                        Some("Cargo.toml") => Some("cargo"),
                        Some("CMakeLists.txt") => Some("cmake"),
                        Some("package.json") => Some("npm"),
                        Some("pyproject.toml") => Some("python"),
                        _ => None,
                    };
                    let record = FileRecord {
                        bytes: entry.metadata().map_or(0, |meta| meta.len()),
                        language: language(path),
                        manifest: kind.map(|kind| inspect_manifest(root_ref, path, kind)),
                    };
                    if tx.send(Ok(record)).is_err() {
                        WalkState::Quit
                    } else {
                        WalkState::Continue
                    }
                })
            });
        });
        for result in rx {
            match result {
                Ok(record) => {
                    report.files += 1;
                    report.bytes += record.bytes;
                    if let Some(lang) = record.language {
                        *report.languages.entry(lang).or_default() += 1;
                    }
                    if let Some(manifest) = record.manifest {
                        report.manifests.push(manifest);
                    }
                }
                Err(warning) => report.warnings.push(warning),
            }
        }
    });
    report.manifests.sort_by(|a, b| a.path.cmp(&b.path));
    report.warnings.sort();
    Ok(report)
}
fn executable_on_path(name: &str) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path).any(|dir| {
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            return false;
        }
        let candidates = if cfg!(windows) {
            vec![
                dir.join(format!("{name}.exe")),
                dir.join(format!("{name}.cmd")),
            ]
        } else {
            vec![dir.join(name)]
        };
        candidates.iter().any(|file| {
            let Ok(meta) = fs::metadata(file) else {
                return false;
            };
            if !meta.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        })
    })
}
pub fn doctor(report: &Report) -> Diagnosis {
    let mut findings = Vec::new();
    for (kind, tools) in [
        ("cargo", &["rustc", "cargo"][..]),
        ("cmake", &["cmake"][..]),
        ("npm", &["node", "npm"][..]),
    ] {
        if !report.manifests.iter().any(|m| m.kind == kind) {
            continue;
        }
        for &tool in tools {
            if !executable_on_path(tool) {
                findings.push(Finding {
                    level: "warning",
                    code: "missing-tool",
                    message: format!("{tool} is not available on PATH"),
                    path: None,
                });
            }
        }
    }
    for manifest in &report.manifests {
        if let Some(code) = manifest.diagnostic {
            let (level, message) = match code {
                "invalid-cargo-manifest" => ("error", "Cargo.toml is not valid TOML"),
                "missing-cargo-section" => {
                    ("error", "Cargo.toml needs a package or workspace section")
                }
                _ => ("warning", "Unable to inspect manifest safely"),
            };
            findings.push(Finding {
                level,
                code,
                message: message.into(),
                path: Some(manifest.path.clone()),
            });
        }
    }
    if report.manifests.iter().any(|m| m.kind == "cmake")
        && !["cc", "gcc", "clang", "cl", "c++", "g++", "clang++"]
            .iter()
            .any(|name| executable_on_path(name))
    {
        findings.push(Finding { level: "warning", code: "missing-compiler",
            message: "No common C/C++ compiler is available on PATH; a configured toolchain may still work".into(), path: None });
    }
    if report.manifests.is_empty() {
        findings.push(Finding {
            level: "info",
            code: "no-manifest",
            message: "No supported build manifests detected".into(),
            path: None,
        });
    }
    if !report.warnings.is_empty() {
        findings.push(Finding {
            level: "warning",
            code: "incomplete-scan",
            message: format!("{} paths could not be fully scanned", report.warnings.len()),
            path: None,
        });
    }
    Diagnosis {
        schema_version: 1,
        root: report.root.clone(),
        findings,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = env::temp_dir().join(format!(
                "rootline-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn scan_detects_manifests_and_skips_build_outputs() {
        let temp = Temp::new();
        fs::write(temp.0.join("Cargo.toml"), "[package]\nname = \"test\"\n").unwrap();
        fs::write(temp.0.join("main.rs"), "fn main() {}").unwrap();
        fs::create_dir(temp.0.join("target")).unwrap();
        fs::write(temp.0.join("target/generated.rs"), "ignore").unwrap();
        let r = scan(&temp.0).unwrap();
        assert_eq!(r.files, 2);
        assert_eq!(r.languages.get("Rust"), Some(&1));
        assert_eq!(r.manifests[0].kind, "cargo");
        assert_eq!(r.manifests[0].package.as_deref(), Some("test"));
        assert_eq!(r.manifests[0].dependencies, Some(0));
    }
    #[test]
    fn parallel_results_match_single_thread() {
        let temp = Temp::new();
        for i in 0..32 {
            fs::write(temp.0.join(format!("module{i}.rs")), "fn f() {}").unwrap();
        }
        let a = scan_with_threads(&temp.0, 1).unwrap();
        let b = scan_with_threads(&temp.0, 4).unwrap();
        assert_eq!(a.files, b.files);
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.languages, b.languages);
        assert_eq!(a.manifests, b.manifests);
    }
    #[test]
    fn doctor_flags_invalid_manifest() {
        let temp = Temp::new();
        fs::write(temp.0.join("Cargo.toml"), "[not valid").unwrap();
        let d = doctor(&scan(&temp.0).unwrap());
        assert!(
            d.findings
                .iter()
                .any(|f| f.code == "invalid-cargo-manifest"),
            "unexpected diagnostics: {:?}",
            d.findings
        );
    }
    #[test]
    fn scan_honors_gitignore() {
        let temp = Temp::new();
        fs::write(temp.0.join(".gitignore"), "scratch/\n").unwrap();
        fs::create_dir(temp.0.join("scratch")).unwrap();
        fs::write(temp.0.join("scratch/hidden.rs"), "hidden").unwrap();
        fs::write(temp.0.join("visible.cpp"), "int main() {}").unwrap();
        let r = scan(&temp.0).unwrap();
        assert_eq!(r.languages.get("C++"), Some(&1));
        assert_eq!(r.languages.get("Rust"), None);
    }
}
