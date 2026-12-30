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
    ".godot",
    ".gradle",
    ".dart_tool",
    "__pycache__",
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
        "project.pbxproj"
            if path
                .parent()
                .and_then(Path::extension)
                .and_then(|s| s.to_str())
                == Some("xcodeproj") =>
        {
            Some("xcode")
        }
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
        "ProjectVersion.txt"
            if path
                .parent()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                == Some("ProjectSettings") =>
        {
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
    data.trim_start_matches('\u{feff}').lines().any(|line| {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('-') {
            return false;
        }
        // qmake permits conditional scopes such as unix:SOURCES += main.cpp.
        if let Some((lhs, _)) = line.split_once('=') {
            let key = lhs
                .rsplit_once(':')
                .map_or(lhs, |(_, tail)| tail)
                .trim()
                .trim_end_matches(['+', '-', '*', '~'])
                .trim();
            if key.starts_with("QMAKE_")
                || matches!(
                    key,
                    "TEMPLATE"
                        | "QT"
                        | "CONFIG"
                        | "TARGET"
                        | "SOURCES"
                        | "HEADERS"
                        | "FORMS"
                        | "RESOURCES"
                        | "SUBDIRS"
                        | "INCLUDEPATH"
                        | "LIBS"
                        | "DEFINES"
                        | "DESTDIR"
                        | "OBJECTS_DIR"
                        | "MOC_DIR"
                        | "UI_DIR"
                        | "RCC_DIR"
                        | "PKGCONFIG"
                        | "DEPENDPATH"
                        | "VPATH"
                        | "PRE_TARGETDEPS"
                        | "POST_TARGETDEPS"
                )
            {
                return true;
            }
        }
        // Include-only .pri files are common. Require evidence of qmake rather
        // than treating arbitrary include()/load() calls as a Qt project.
        let call = if let Some((head, tail)) = line.split_once('(') {
            // Scope separators before the call are meaningful; a colon in the
            // included filename (e.g. C:/...) is not.
            let head = head.rsplit_once(':').map_or(head, |(_, v)| v).trim();
            (head, tail)
        } else {
            return false;
        };
        if call.0 == "include" {
            return call.1.contains(".pri") || call.1.contains(".pro") || call.1.contains("$$");
        }
        if call.0 == "load" {
            let arg = call.1.trim_start();
            return arg.starts_with("qt")
                || arg.starts_with("qmake")
                || arg.starts_with("configure");
        }
        false
    })
}

// A handful of generic filenames are used by unrelated tools and documents.
// Restrict content checks to these ambiguous markers; canonical names such as
// Cargo.toml or AndroidManifest.xml still surface even when malformed.
fn xml_project_root(mut data: &str) -> bool {
    data = data.trim_start_matches('\u{feff}');
    loop {
        data = data.trim_start();
        if let Some(rest) = data.strip_prefix("<?") {
            let Some((_, tail)) = rest.split_once("?>") else {
                return false;
            };
            data = tail;
        } else if let Some(rest) = data.strip_prefix("<!--") {
            let Some((_, tail)) = rest.split_once("-->") else {
                return false;
            };
            data = tail;
        } else {
            break;
        }
    }
    data.strip_prefix("<project").is_some_and(|tail| {
        tail.starts_with('>') || tail.starts_with('/') || tail.starts_with(char::is_whitespace)
    })
}

fn has_bazel_marker(data: &str) -> bool {
    data.trim_start_matches('\u{feff}').lines().any(|line| {
        let line = line.trim_start();
        if line.starts_with('#') {
            return false;
        }
        let Some((head, _)) = line.split_once('(') else {
            return false;
        };
        let head = head.trim();
        !head.is_empty()
            && head
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && head
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    })
}

fn empty_workspace(data: &str) -> bool {
    data.trim_start_matches('\u{feff}')
        .lines()
        .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
}

fn valid_workspace_marker(root: &Path, path: &Path) -> bool {
    use std::io::Read;
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        || !path.canonicalize().is_ok_and(|p| p.starts_with(root))
    {
        return false;
    }
    let mut data = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(1024 * 1024 + 1).read_to_string(&mut data))
        .is_ok_and(|size| size <= 1024 * 1024)
        && (empty_workspace(&data) || has_bazel_marker(&data))
}

fn bazel_context(root: &Path, path: &Path) -> bool {
    path.parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .take_while(|p| p.starts_with(root))
        .any(|dir| {
            let explicit = ["MODULE.bazel", "WORKSPACE.bazel", "BUILD.bazel", ".bazelrc"]
                .iter()
                .any(|name| {
                    let marker = dir.join(name);
                    marker != path && fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file())
                });
            let workspace = dir.join("WORKSPACE");
            explicit || (workspace != path && valid_workspace_marker(root, &workspace))
        })
}

fn is_ambiguous_marker(path: &Path, kind: &str) -> bool {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    kind == "qmake" || matches!(name, "build.xml" | "Project.toml" | "BUILD" | "WORKSPACE")
}

fn has_project_evidence(root: &Path, path: &Path, kind: &str, data: &str) -> bool {
    if kind == "qmake" {
        return has_qmake_marker(data);
    }
    match path.file_name().and_then(|s| s.to_str()).unwrap_or("") {
        "build.xml" => xml_project_root(data),
        "Project.toml" => {
            // Julia projects and environments use these well-known TOML keys.
            let data = data.trim_start_matches('\u{feff}');
            data.parse::<toml::Value>().is_ok_and(|v| {
                v.get("uuid").and_then(|v| v.as_str()).is_some_and(|id| {
                    let parts: Vec<_> = id.split('-').collect();
                    parts.len() == 5
                        && parts
                            .iter()
                            .zip([8, 4, 4, 4, 12])
                            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
                }) || [
                    "deps",
                    "compat",
                    "extras",
                    "targets",
                    "weakdeps",
                    "extensions",
                    "sources",
                ]
                .iter()
                .any(|key| v.get(key).is_some_and(toml::Value::is_table))
            }) || path.parent().is_some_and(|p| {
                fs::symlink_metadata(p.join("Manifest.toml")).is_ok_and(|m| m.is_file())
            })
        }
        "BUILD" | "WORKSPACE" => {
            has_bazel_marker(data)
                || bazel_context(root, path)
                // An empty/comment-only WORKSPACE is a legitimate Bazel marker.
                || (path.file_name().is_some_and(|n| n == "WORKSPACE")
                    && empty_workspace(data))
        }
        _ => true,
    }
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
        if is_ambiguous_marker(path, kind) {
            return None;
        }
        result.diagnostic = Some("unreadable-manifest");
        return Some(result);
    };
    if is_ambiguous_marker(path, kind) && !has_project_evidence(root, path, kind, &data) {
        return None;
    }
    if kind == "cargo" {
        match data.trim_start_matches('\u{feff}').parse::<toml::Value>() {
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
                || !entry.file_type().is_some_and(|t| t.is_dir())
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
        for name in [
            "Makefile",
            "settings.gradle",
            "build.gradle.kts",
            "app/build.gradle",
            "app/src/main/AndroidManifest.xml",
        ] {
            fs::write(temp.0.join(name), "").unwrap();
        }
        fs::create_dir_all(temp.0.join("app/build")).unwrap();
        fs::write(temp.0.join("app/build/AndroidManifest.xml"), "").unwrap();
        let report = scan(&temp.0).unwrap();
        assert_eq!(report.manifests.len(), 5);
        assert_eq!(
            report
                .manifests
                .iter()
                .filter(|m| m.kind == "gradle")
                .count(),
            3
        );
        assert!(report.manifests.iter().any(|m| m.kind == "android"));
        assert!(report.manifests.iter().any(|m| m.kind == "make"));
    }
    #[test]
    fn recognizes_project_markers_without_guessing_from_source_files() {
        for (name, kind) in [
            ("Cargo.toml", "cargo"),
            ("CMakeLists.txt", "cmake"),
            ("package.json", "npm"),
            ("requirements.txt", "python"),
            ("pom.xml", "maven"),
            ("meson.build", "meson"),
            ("configure.ac", "autotools"),
            ("MODULE.bazel", "bazel"),
            ("SConstruct", "scons"),
            ("xmake.lua", "xmake"),
            ("build.ninja", "ninja"),
            ("go.mod", "go"),
            ("Gemfile", "ruby"),
            ("composer.json", "composer"),
            ("pubspec.yaml", "dart"),
            ("Package.swift", "swift"),
            ("Podfile", "cocoapods"),
            ("Demo.xcodeproj/project.pbxproj", "xcode"),
            ("mix.exs", "elixir"),
            ("rebar.config", "erlang"),
            ("build.sbt", "sbt"),
            ("deps.edn", "clojure"),
            ("stack.yaml", "haskell"),
            ("dune-project", "ocaml"),
            ("build.zig", "zig"),
            ("dub.json", "dub"),
            ("Project.toml", "julia"),
            ("deno.jsonc", "deno"),
            ("project.godot", "godot"),
            ("ProjectSettings/ProjectVersion.txt", "unity"),
            ("Example.csproj", "dotnet"),
            ("demo.gemspec", "ruby"),
            ("demo.cabal", "haskell"),
            ("demo.nimble", "nim"),
            ("demo.rockspec", "luarocks"),
            ("demo.uproject", "unreal"),
            ("demo.pro", "qmake"),
        ] {
            assert_eq!(manifest_kind(Path::new(name)), Some(kind), "{name}");
        }
        for name in [
            "build.gradle.backup",
            "main.kt",
            "AndroidManifest.xml.bak",
            "ProjectVersion.txt",
            "hello.java",
        ] {
            assert_eq!(manifest_kind(Path::new(name)), None, "{name}");
        }
    }
    #[test]
    fn all_fifty_project_types_are_discovered() {
        let temp = Temp::new();
        let markers = [
            ("Cargo.toml", "cargo", "[workspace]"),
            ("CMakeLists.txt", "cmake", "project(example)"),
            ("package.json", "npm", "{}"),
            ("pyproject.toml", "python", "[project]"),
            ("build.gradle.kts", "gradle", "plugins {}"),
            ("app/src/main/AndroidManifest.xml", "android", "<manifest/>"),
            ("Makefile", "make", "all:"),
            ("pom.xml", "maven", "<project/>"),
            ("meson.build", "meson", "project('demo')"),
            ("configure.ac", "autotools", ""),
            ("MODULE.bazel", "bazel", ""),
            ("SConstruct", "scons", ""),
            ("xmake.lua", "xmake", ""),
            ("wscript", "waf", ""),
            ("premake5.lua", "premake", ""),
            ("build.xml", "ant", "<project/>"),
            ("platformio.ini", "platformio", ""),
            ("west.yml", "west", ""),
            ("gleam.toml", "gleam", ""),
            ("elm.json", "elm", "{}"),
            ("shard.yml", "crystal", ""),
            ("v.mod", "v", ""),
            ("fpm.toml", "fpm", ""),
            ("rescript.json", "rescript", "{}"),
            ("haxelib.json", "haxe", "{}"),
            ("build.ninja", "ninja", ""),
            ("go.mod", "go", "module demo"),
            ("Gemfile", "ruby", ""),
            ("composer.json", "composer", "{}"),
            ("pubspec.yaml", "dart", ""),
            ("Package.swift", "swift", ""),
            ("Podfile", "cocoapods", ""),
            ("Demo.xcodeproj/project.pbxproj", "xcode", ""),
            ("mix.exs", "elixir", ""),
            ("rebar.config", "erlang", ""),
            ("build.sbt", "sbt", ""),
            ("deps.edn", "clojure", ""),
            ("stack.yaml", "haskell", ""),
            ("dune-project", "ocaml", ""),
            ("build.zig", "zig", ""),
            ("dub.json", "dub", "{}"),
            ("Project.toml", "julia", "[deps]"),
            ("deno.json", "deno", "{}"),
            ("project.godot", "godot", ""),
            (
                "ProjectSettings/ProjectVersion.txt",
                "unity",
                "m_EditorVersion: 6000.0",
            ),
            ("Demo.csproj", "dotnet", "<Project/>"),
            ("demo.nimble", "nim", ""),
            ("demo.rockspec", "luarocks", ""),
            ("demo.uproject", "unreal", "{}"),
            ("demo.pro", "qmake", "QMAKE_CXXFLAGS += -Wall"),
        ];
        for (index, (name, _, data)) in markers.iter().enumerate() {
            let file = temp.0.join(format!("fixture-{index}")).join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
        let report = scan(&temp.0).unwrap();
        let expected: std::collections::BTreeSet<_> =
            markers.iter().map(|(_, kind, _)| *kind).collect();
        let actual: std::collections::BTreeSet<_> =
            report.manifests.iter().map(|m| m.kind).collect();
        assert_eq!(expected.len(), 50);
        assert_eq!(report.manifests.len(), 50);
        assert_eq!(actual, expected);
    }
    #[test]
    fn ambiguous_markers_require_evidence() {
        let temp = Temp::new();
        for (dir, files) in [
            (
                "valid",
                vec![
                    (
                        "ui.pro",
                        "\u{feff}# comment\r\nunix:SOURCES += main.cpp\r\n",
                    ),
                    ("shared.pri", "include(C:/src/common.pri)"),
                    (
                        "Project.toml",
                        "[deps]\nExample = \"12345678-1234-1234-1234-123456789abc\"",
                    ),
                    (
                        "build.xml",
                        "<?xml version=\"1.0\"?><!-- Ant --><project name=\"demo\"/>",
                    ),
                    ("BUILD", "cc_library(name=\"demo\")"),
                ],
            ),
            (
                "invalid",
                vec![
                    (
                        "proguard-rules.pro",
                        "# Android rules\n-keep class example.** { *; }",
                    ),
                    ("script.pro", "include(foo)\nload(data)"),
                    ("Project.toml", "[general]\nname=\"Unrelated\""),
                    ("build.xml", "<!-- <project> --><configuration/>"),
                    ("BUILD", "Instructions for building this software"),
                    ("WORKSPACE", "Workspace instructions"),
                ],
            ),
        ] {
            let folder = temp.0.join(dir);
            fs::create_dir_all(&folder).unwrap();
            for (name, contents) in files {
                fs::write(folder.join(name), contents).unwrap();
            }
        }
        let report = scan(&temp.0).unwrap();
        let kinds: Vec<_> = report.manifests.iter().map(|m| m.kind).collect();
        assert_eq!(kinds.len(), 5, "{:?}", report.manifests);
        assert_eq!(kinds.iter().filter(|&&k| k == "qmake").count(), 2);
        for kind in ["julia", "ant", "bazel"] {
            assert!(kinds.contains(&kind), "missing {kind}");
        }
        assert!(report.manifests.iter().all(|m| m.path.starts_with("valid")));
    }
    #[test]
    fn bazel_empty_build_in_workspace_and_xcode_context() {
        let temp = Temp::new();
        fs::create_dir_all(temp.0.join("repo/sub")).unwrap();
        fs::create_dir_all(temp.0.join("Demo.xcodeproj")).unwrap();
        fs::write(temp.0.join("repo/WORKSPACE"), "# Bazel workspace\n").unwrap();
        fs::write(temp.0.join("repo/sub/BUILD"), "").unwrap();
        fs::write(temp.0.join("Demo.xcodeproj/project.pbxproj"), "// project").unwrap();
        fs::write(temp.0.join("project.pbxproj"), "unrelated").unwrap();
        let report = scan(&temp.0).unwrap();
        assert_eq!(
            report
                .manifests
                .iter()
                .filter(|m| m.kind == "bazel")
                .count(),
            2
        );
        assert_eq!(
            report
                .manifests
                .iter()
                .filter(|m| m.kind == "xcode")
                .count(),
            1
        );
    }
    #[test]
    fn generated_directories_are_skipped_but_same_named_files_are_counted() {
        let temp = Temp::new();
        for folder in [".godot", ".gradle", ".dart_tool", "__pycache__"] {
            fs::create_dir(temp.0.join(folder)).unwrap();
            fs::write(temp.0.join(folder).join("package.json"), "{}").unwrap();
        }
        fs::write(temp.0.join("build"), "standalone file").unwrap();
        fs::write(temp.0.join("project.godot"), "config_version=5").unwrap();
        let report = scan(&temp.0).unwrap();
        assert_eq!(report.files, 2);
        assert_eq!(report.manifests.len(), 1);
        assert_eq!(report.manifests[0].kind, "godot");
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
