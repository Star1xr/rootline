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
fn manifest_kind(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    match name {
        "Cargo.toml" => Some("cargo"),
        "CMakeLists.txt" | "CMakePresets.json" => Some("cmake"),
        "package.json" => Some("npm"),
        "pyproject.toml" | "setup.py" | "setup.cfg" | "requirements.txt" | "Pipfile" => {
            Some("python")
        }
        "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts" => {
            Some("gradle")
        }
        "AndroidManifest.xml" | "Android.mk" | "Application.mk" | "Android.bp" => Some("android"),
        "Makefile" | "makefile" | "GNUmakefile" => Some("make"),
        "pom.xml" => Some("maven"),
        "meson.build" => Some("meson"),
        "configure.ac" | "configure.in" | "Makefile.am" => Some("autotools"),
        "WORKSPACE" | "WORKSPACE.bazel" | "MODULE.bazel" | "BUILD" | "BUILD.bazel" => Some("bazel"),
        "SConstruct" | "SConscript" => Some("scons"),
        "xmake.lua" => Some("xmake"),
        "wscript" => Some("waf"),
        "premake5.lua" | "premake4.lua" => Some("premake"),
        "build.xml" => Some("ant"),
        "platformio.ini" => Some("platformio"),
        "west.yml" => Some("west"),
        "gleam.toml" => Some("gleam"),
        "elm.json" => Some("elm"),
        "shard.yml" => Some("crystal"),
        "v.mod" => Some("v"),
        "fpm.toml" => Some("fpm"),
        "rescript.json" | "bsconfig.json" => Some("rescript"),
        "haxelib.json" => Some("haxe"),
        "build.ninja" => Some("ninja"),
        "go.mod" | "go.work" => Some("go"),
        "Gemfile" | "Rakefile" => Some("ruby"),
        "composer.json" => Some("composer"),
        "pubspec.yaml" => Some("dart"),
        "Package.swift" => Some("swift"),
        "Podfile" => Some("cocoapods"),
        "project.pbxproj" => Some("xcode"),
        "mix.exs" => Some("elixir"),
        "rebar.config" => Some("erlang"),
        "build.sbt" => Some("sbt"),
        "deps.edn" | "project.clj" | "build.boot" => Some("clojure"),
        "cabal.project" | "stack.yaml" => Some("haskell"),
        "dune-project" => Some("ocaml"),
        "build.zig" | "build.zig.zon" => Some("zig"),
        "dub.json" | "dub.sdl" => Some("dub"),
        "Project.toml" | "JuliaProject.toml" => Some("julia"),
        "deno.json" | "deno.jsonc" => Some("deno"),
        "project.godot" => Some("godot"),
        "ProjectVersion.txt" if path.parent().and_then(Path::file_name).and_then(|s| s.to_str()) == Some("ProjectSettings") => {
            Some("unity")
        }
        _ => match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "sln" | "slnx" | "csproj" | "fsproj" | "vbproj" => Some("dotnet"),
            "gemspec" => Some("ruby"),
            "cabal" => Some("haskell"),
            "nimble" => Some("nim"),
            "rockspec" => Some("luarocks"),
            "uproject" | "uplugin" => Some("unreal"),
            "pro" | "pri" => Some("qmake"),
            _ => None,
        },
    }
}

// .pro/.pri are also used by Android shrinker rules and other tools.
fn has_qmake_marker(data: &str) -> bool {
    data.lines().any(|line| {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('-') {
            return false;
        }
        if line.starts_with("include(") || line.starts_with("load(") {
            return true;
        }
        let Some((lhs, _)) = line.split_once('=') else {
            return false;
        };
        let key = lhs.trim().trim_end_matches(|c: char| matches!(c, '+' | '-' | '*' | '~')).trim();
        matches!(
            key,
            "TEMPLATE" | "QT" | "CONFIG" | "TARGET" | "SOURCES" | "HEADERS"
                | "FORMS" | "RESOURCES" | "SUBDIRS" | "INCLUDEPATH" | "LIBS" | "DEFINES"
        )
    })
}

fn inspect_manifest(root: &Path, path: &Path, kind: &'static str) -> Option<Manifest> {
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
        if kind == "qmake" {
            return None;
        }
        result.diagnostic = Some("unreadable-manifest");
        return Some(result);
    };
    if kind == "qmake" && !has_qmake_marker(&data) {
        return None;
    }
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
    Some(result)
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
                    let kind = manifest_kind(path);
                    let record = FileRecord {
                        bytes: entry.metadata().map_or(0, |meta| meta.len()),
                        language: language(path),
                        manifest: kind.and_then(|kind| inspect_manifest(root_ref, path, kind)),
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
    fn scan_detects_android_gradle_and_make_project_markers() {
        let temp = Temp::new();
        fs::create_dir_all(temp.0.join("app/src/main")).unwrap();
        for name in ["Makefile", "settings.gradle", "build.gradle.kts", "app/build.gradle", "app/src/main/AndroidManifest.xml"] {
            fs::write(temp.0.join(name), "").unwrap();
        }
        fs::create_dir_all(temp.0.join("app/build")).unwrap();
        fs::write(temp.0.join("app/build/AndroidManifest.xml"), "").unwrap();
        let report = scan(&temp.0).unwrap();
        assert_eq!(report.manifests.len(), 5);
        assert_eq!(report.manifests.iter().filter(|m| m.kind == "gradle").count(), 3);
        assert!(report.manifests.iter().any(|m| m.kind == "android"));
        assert!(report.manifests.iter().any(|m| m.kind == "make"));
    }
    #[test]
    fn recognizes_project_markers_without_guessing_from_source_files() {
        for (name, kind) in [
            ("Cargo.toml", "cargo"), ("CMakeLists.txt", "cmake"),
            ("package.json", "npm"), ("requirements.txt", "python"),
            ("pom.xml", "maven"), ("meson.build", "meson"),
            ("configure.ac", "autotools"), ("MODULE.bazel", "bazel"),
            ("SConstruct", "scons"), ("xmake.lua", "xmake"),
            ("build.ninja", "ninja"), ("go.mod", "go"), ("Gemfile", "ruby"),
            ("composer.json", "composer"), ("pubspec.yaml", "dart"),
            ("Package.swift", "swift"), ("Podfile", "cocoapods"),
            ("Demo.xcodeproj/project.pbxproj", "xcode"), ("mix.exs", "elixir"),
            ("rebar.config", "erlang"), ("build.sbt", "sbt"),
            ("deps.edn", "clojure"), ("stack.yaml", "haskell"),
            ("dune-project", "ocaml"), ("build.zig", "zig"), ("dub.json", "dub"),
            ("Project.toml", "julia"), ("deno.jsonc", "deno"),
            ("project.godot", "godot"), ("ProjectSettings/ProjectVersion.txt", "unity"),
            ("Example.csproj", "dotnet"), ("demo.gemspec", "ruby"),
            ("demo.cabal", "haskell"), ("demo.nimble", "nim"),
            ("demo.rockspec", "luarocks"), ("demo.uproject", "unreal"),
            ("demo.pro", "qmake"),
        ] {
            assert_eq!(manifest_kind(Path::new(name)), Some(kind), "{name}");
        }
        for name in ["build.gradle.backup", "main.kt", "AndroidManifest.xml.bak", "ProjectVersion.txt", "hello.java"] {
            assert_eq!(manifest_kind(Path::new(name)), None, "{name}");
        }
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
