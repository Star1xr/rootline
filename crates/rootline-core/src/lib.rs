//! Read-only repository inspection. Never executes project code or contacts a network.
use ignore::WalkBuilder;
use serde::Serialize;
use std::{collections::BTreeMap, env, fs, io, path::{Path, PathBuf}};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Manifest {
    pub path: PathBuf,
    pub kind: &'static str,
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
const EXCLUDED: &[&str] = &[".git", "target", "node_modules", ".venv", "build", "dist", ".rootline"];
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
pub fn scan(path: &Path) -> io::Result<Report> {
    let root = path.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "path must be a directory"));
    }
    let mut report = Report { schema_version: 1, git: root.join(".git").exists(), root: root.clone(),
        files: 0, bytes: 0, languages: BTreeMap::new(), manifests: Vec::new(), warnings: Vec::new() };
    let depth_root = root.clone();
    let walker = WalkBuilder::new(&root)
        .hidden(false).follow_links(false).git_ignore(true).git_global(false)
        .git_exclude(true).require_git(false)
        .filter_entry(move |entry| {
            entry.path() == depth_root || !EXCLUDED.contains(&entry.file_name().to_string_lossy().as_ref())
        }).build();
    for item in walker {
        let entry = match item {
            Ok(entry) => entry,
            Err(error) => { report.warnings.push(error.to_string()); continue; }
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) { continue; }
        let path = entry.path();
        report.files += 1;
        if let Ok(meta) = entry.metadata() { report.bytes += meta.len(); }
        if let Some(lang) = language(path) { *report.languages.entry(lang).or_default() += 1; }
        let kind = match entry.file_name().to_str() {
            Some("Cargo.toml") => Some("cargo"),
            Some("CMakeLists.txt") => Some("cmake"),
            Some("package.json") => Some("npm"),
            Some("pyproject.toml") => Some("python"),
            _ => None,
        };
        if let Some(kind) = kind {
            report.manifests.push(Manifest { kind, path: path.strip_prefix(&root).unwrap_or(path).to_owned() });
        }
    }
    report.manifests.sort_by(|a,b| a.path.cmp(&b.path));
    report.warnings.sort();
    Ok(report)
}
fn executable_on_path(name: &str) -> bool {
    let Some(path) = env::var_os("PATH") else { return false; };
    env::split_paths(&path).any(|dir| {
        if dir.as_os_str().is_empty() || !dir.is_absolute() { return false; }
        let candidates = if cfg!(windows) { vec![dir.join(format!("{name}.exe")), dir.join(format!("{name}.cmd"))] }
            else { vec![dir.join(name)] };
        candidates.iter().any(|file| {
            let Ok(meta) = fs::metadata(file) else { return false; };
            if !meta.is_file() { return false; }
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; meta.permissions().mode() & 0o111 != 0 }
            #[cfg(not(unix))] { true }
        })
    })
}
pub fn doctor(report: &Report) -> Diagnosis {
    let mut findings = Vec::new();
    for (kind, tools) in [("cargo", &["rustc", "cargo"][..]), ("cmake", &["cmake"][..]), ("npm", &["node", "npm"][..])] {
        if !report.manifests.iter().any(|m| m.kind == kind) { continue; }
        for &tool in tools {
            if !executable_on_path(tool) {
                findings.push(Finding { level: "warning", code: "missing-tool", message: format!("{tool} is not available on PATH"), path: None });
            }
        }
    }
    for manifest in report.manifests.iter().filter(|m| m.kind == "cargo") {
        let absolute = report.root.join(&manifest.path);
        // Avoid following symlinks and bound manifest reads; no scripts or build hooks.
        let result = fs::symlink_metadata(&absolute).and_then(|meta| {
            if !meta.is_file() || meta.len() > 1024 * 1024 { return Err(io::Error::new(io::ErrorKind::InvalidData, "not a regular manifest or exceeds 1 MiB")); }
            fs::read_to_string(&absolute)
        });
        match result {
            Ok(text) => if text.parse::<toml::Value>().is_err() {
                findings.push(Finding { level: "error", code: "invalid-cargo-manifest", message: "Cargo.toml is not valid TOML".into(), path: Some(manifest.path.clone()) });
            },
            Err(_) => findings.push(Finding { level: "warning", code: "unreadable-manifest", message: "Unable to inspect Cargo.toml".into(), path: Some(manifest.path.clone()) }),
        }
    }
    if report.manifests.is_empty() {
        findings.push(Finding { level: "info", code: "no-manifest", message: "No supported build manifests detected".into(), path: None });
    }
    if !report.warnings.is_empty() {
        findings.push(Finding { level: "warning", code: "incomplete-scan", message: format!("{} paths could not be fully scanned", report.warnings.len()), path: None });
    }
    Diagnosis { schema_version: 1, root: report.root.clone(), findings }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = env::temp_dir().join(format!("rootline-test-{}-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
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
    }
    #[test]
    fn doctor_flags_invalid_manifest() {
        let temp = Temp::new();
        fs::write(temp.0.join("Cargo.toml"), "[not valid").unwrap();
        let d = doctor(&scan(&temp.0).unwrap());
        assert!(d.findings.iter().any(|f| f.code == "invalid-cargo-manifest"), "unexpected diagnostics: {:?}", d.findings);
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
