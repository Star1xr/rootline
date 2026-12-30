//! Bounded, read-only Android build hints. Never evaluates build scripts.
use super::{Finding, Manifest, Report};
use std::{
    collections::BTreeSet,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_HINT_BYTES: u64 = 256 * 1024;

pub(super) fn bounded_text(root: &Path, relative: &Path) -> Option<String> {
    let path = fs::canonicalize(root.join(relative)).ok()?;
    if !path.starts_with(root) || !fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_HINT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_HINT_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

// Only consume these two Android path properties; neither values nor other
// properties are emitted in diagnostics. Reject URLs, substitutions and escapes
// other than Java properties' common path escapes.
fn properties_dir(root: &Path, file: &Path, key: &str) -> Option<PathBuf> {
    let text = bounded_text(root, file)?;
    for line in text.lines() {
        let Some((name, raw)) = line.trim().split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let raw = raw.trim();
        if raw.starts_with(['#', '!'])
            || raw.contains('$')
            || raw.contains("://")
            || raw.starts_with("\\\\")
        {
            return None;
        }
        let mut value = String::new();
        let mut chars = raw.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                value.push(ch);
                continue;
            }
            match chars.next()? {
                '\\' => value.push('\\'),
                ':' => value.push(':'),
                ' ' => value.push(' '),
                _ => return None,
            }
        }
        let path = PathBuf::from(value);
        // Android Gradle's local.properties uses absolute local filesystem paths.
        if path.is_absolute() && !path.to_string_lossy().starts_with("//") {
            return Some(path);
        }
    }
    None
}

fn local_dirs(root: &Path, manifest: &Manifest, key: &str) -> Vec<PathBuf> {
    manifest
        .path
        .parent()
        .into_iter()
        .flat_map(Path::ancestors)
        .filter_map(|dir| properties_dir(root, &dir.join("local.properties"), key))
        .collect()
}

fn env_dirs(names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with("//"))
        .collect()
}

fn sdk_dirs(root: &Path, manifest: &Manifest, env_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = local_dirs(root, manifest, "sdk.dir");
    dirs.extend_from_slice(env_paths);
    dirs
}

fn children(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .take(256)
        .filter_map(Result::ok)
        .map(|entry| entry.path())
}

fn has_sdk(path: &Path) -> bool {
    children(&path.join("platforms")).any(|p| p.join("android.jar").is_file())
        && children(&path.join("build-tools"))
            .any(|p| p.join("aapt2").is_file() || p.join("aapt2.exe").is_file())
}

fn has_ndk(path: &Path) -> bool {
    (path.join("ndk-build").is_file() || path.join("ndk-build.cmd").is_file())
        && (children(&path.join("toolchains/llvm/prebuilt"))
            .any(|p| p.join("bin/clang").is_file() || p.join("bin/clang.exe").is_file())
            || children(&path.join("toolchains")).any(|toolchain| {
                children(&toolchain.join("prebuilt")).any(|host| {
                    children(&host.join("bin")).any(|compiler| {
                        compiler
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.ends_with("-gcc") || n.ends_with("-gcc.exe"))
                            && compiler.is_file()
                    })
                })
            }))
}

fn ndk_available(
    root: &Path,
    manifest: &Manifest,
    sdk_paths: &[PathBuf],
    ndk_paths: &[PathBuf],
) -> bool {
    local_dirs(root, manifest, "ndk.dir")
        .iter()
        .chain(ndk_paths)
        .any(|p| has_ndk(p))
        || sdk_dirs(root, manifest, sdk_paths).iter().any(|sdk| {
            has_ndk(&sdk.join("ndk-bundle")) || children(&sdk.join("ndk")).any(|p| has_ndk(&p))
        })
}

fn standard_sdk_dirs() -> Vec<PathBuf> {
    let mut paths = env_dirs(&["ANDROID_HOME", "ANDROID_SDK_ROOT"]);
    for (variable, suffix) in [
        ("HOME", "Android/Sdk"),
        ("HOME", "Library/Android/sdk"),
        ("LOCALAPPDATA", "Android/Sdk"),
    ] {
        paths.extend(env_dirs(&[variable]).iter().map(|p| p.join(suffix)));
    }
    paths
}

// Snapshot installation paths once per diagnosis. Tests can supply their own
// paths without observing or mutating the host runner's process environment.
#[derive(Default)]
pub(super) struct Installations {
    sdk: Vec<PathBuf>,
    ndk: Vec<PathBuf>,
}

impl Installations {
    pub(super) fn from_env() -> Self {
        Self {
            sdk: standard_sdk_dirs(),
            ndk: env_dirs(&[
                "ANDROID_NDK_HOME",
                "ANDROID_NDK_ROOT",
                "NDK_HOME",
                "ANDROID_NDK",
            ]),
        }
    }

    pub(super) fn configured_sdk(&self, root: &Path, manifest: &Manifest) -> bool {
        sdk_dirs(root, manifest, &self.sdk)
            .iter()
            .any(|p| has_sdk(p))
    }

    pub(super) fn configured_ndk(&self, root: &Path, manifest: &Manifest) -> bool {
        ndk_available(root, manifest, &self.sdk, &self.ndk)
    }

    fn configured_platform(&self, root: &Path, manifest: &Manifest, api: u32) -> bool {
        sdk_dirs(root, manifest, &self.sdk).iter().any(|p| {
            has_sdk(p)
                && p.join("platforms")
                    .join(format!("android-{api}"))
                    .join("android.jar")
                    .is_file()
        })
    }

    pub(super) fn configured_cmake(&self, root: &Path, manifest: &Manifest) -> bool {
        sdk_dirs(root, manifest, &self.sdk).iter().any(|sdk| {
            children(&sdk.join("cmake"))
                .any(|p| p.join("bin/cmake").is_file() || p.join("bin/cmake.exe").is_file())
        })
    }
}

// Plain literal assignments only. Do not expand make variables, run commands,
// interpret quoting, or assume that a generic desktop compiler targets Android.
fn compiler_assignment(line: &str) -> Option<(&str, &str, bool)> {
    if line.starts_with('\t') {
        return None;
    }
    let line = line.split('#').next()?.trim();
    let (left, right) = line.split_once('=')?;
    let left = left.trim();
    let conditional = left.ends_with('?');
    let var = left.trim_end_matches(['?', ':']).trim();
    if !matches!(var, "ANDROID_CC" | "ANDROID_CXX" | "CC" | "CXX") {
        return None;
    }
    let value = right.trim();
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return None;
    }
    Some((var, value, conditional))
}

fn android_compiler(name: &str) -> bool {
    let Some(base) = Path::new(name).file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let base = base.trim_end_matches(".exe");
    let Some((prefix, suffix)) = base.split_once("-linux-android") else {
        return false;
    };
    matches!(
        prefix,
        "aarch64" | "armv7a" | "arm" | "i686" | "x86_64" | "riscv64"
    ) && suffix
        .trim_start_matches("eabi")
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with("-clang")
        && name.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.' | '/' | '\\' | ':')
        })
}

fn executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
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
}

fn compiler_available(
    root: &Path,
    manifest: &Manifest,
    value: &str,
    on_path: &impl Fn(&str) -> bool,
) -> bool {
    let path = Path::new(value);
    if path.is_absolute() {
        return !value.starts_with("//") && executable_file(path);
    }
    if path.components().count() > 1 {
        let Some(parent) = manifest.path.parent() else {
            return false;
        };
        return fs::canonicalize(root.join(parent).join(path))
            .ok()
            .is_some_and(|p| p.starts_with(root) && executable_file(&p));
    }
    // Never transmit or execute the override, and only probe a plain executable name.
    value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.'))
        && on_path(value)
}

// Lex only simple identifiers, punctuation and string literals, skipping comments.
// This makes Groovy/Kotlin syntax and one-line blocks work without evaluating DSL.
fn gradle_tokens(text: &str) -> Vec<String> {
    let mut chars = text.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            while chars.next().is_some_and(|c| c != '\n') {}
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
            continue;
        }
        if matches!(ch, '\'' | '"') {
            let mut token = String::new();
            while let Some(c) = chars.next() {
                if c == ch {
                    break;
                }
                if c == '\\' {
                    chars.next();
                    continue;
                }
                token.push(c);
            }
            tokens.push(format!("quoted:{token}"));
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            let mut token = String::from(ch);
            while chars
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                token.push(chars.next().unwrap());
            }
            tokens.push(token);
        } else {
            tokens.push(ch.to_string());
        }
    }
    tokens
}

fn literal_compile_sdk(tokens: &[String]) -> Option<u32> {
    tokens.windows(2).enumerate().find_map(|(idx, pair)| {
        if !matches!(pair[0].as_str(), "compileSdk" | "compileSdkVersion") {
            return None;
        }
        tokens
            .iter()
            .skip(idx + 1)
            .take(3)
            .find(|t| !matches!(t.as_str(), "=" | "("))?
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=999).contains(n))
    })
}

fn android_gradle(tokens: &[String]) -> bool {
    tokens.iter().any(|t| {
        matches!(
            t.as_str(),
            "quoted:com.android.application"
                | "quoted:com.android.library"
                | "quoted:com.android.test"
                | "quoted:com.android.dynamic-feature"
                | "quoted:com.android.feature"
        )
    }) || literal_compile_sdk(tokens).is_some()
        || tokens.iter().any(|t| t == "externalNativeBuild")
}

fn native_gradle(tokens: &[String]) -> bool {
    tokens
        .windows(2)
        .any(|p| p[0] == "externalNativeBuild" && matches!(p[1].as_str(), "{" | "."))
}

fn legacy_target(root: &Path, manifest: &Manifest) -> Option<u32> {
    let parent = manifest.path.parent()?;
    let text = bounded_text(root, &parent.join("project.properties"))?;
    text.lines().find_map(|line| {
        let (k, v) = line.trim().split_once('=')?;
        if k.trim() != "target" {
            return None;
        }
        v.trim()
            .strip_prefix("android-")?
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=999).contains(n))
    })
}

pub(super) fn aosp_manifest(report: &Report, manifest: &Manifest) -> bool {
    let Some(parent) = manifest.path.parent() else {
        return false;
    };
    let in_ancestor = |kind: &str| {
        report
            .manifests
            .iter()
            .any(|m| m.kind == kind && m.path.parent().is_some_and(|p| parent.starts_with(p)))
    };
    // AOSP uses the platform build system rather than an independently installed SDK.
    in_ancestor("android")
        && report.manifests.iter().any(|m| {
            m.path.file_name().is_some_and(|n| n == "Android.bp")
                && m.path.parent().is_some_and(|p| parent.starts_with(p))
        })
        && !in_ancestor("gradle")
        && !in_ancestor("ant")
}

pub(super) fn extra_findings(
    report: &Report,
    on_path: &impl Fn(&str) -> bool,
    hint: &impl Fn(&str) -> bool,
    installations: &Installations,
    env_override: impl Fn(&str) -> Option<String>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut missing = BTreeSet::new();
    for manifest in &report.manifests {
        if !matches!(manifest.kind, "make" | "gradle" | "ant") {
            continue;
        }
        let Some(text) = bounded_text(&report.root, &manifest.path) else {
            continue;
        };
        if matches!(manifest.kind, "gradle" | "ant") {
            let tokens = gradle_tokens(&text);
            let legacy = if manifest.kind == "ant" {
                legacy_target(&report.root, manifest)
            } else {
                None
            };
            if (manifest.kind == "gradle" && android_gradle(&tokens)) || legacy.is_some() {
                let api = if manifest.kind == "gradle" {
                    literal_compile_sdk(&tokens)
                } else {
                    legacy
                };
                let sdk = hint("sdk") || installations.configured_sdk(&report.root, manifest);
                if !sdk && missing.insert("android/sdk".to_owned()) {
                    findings.push(Finding { level:"warning", code:"missing-tool", message:"android: Android SDK installation not found (platform android.jar and build tools required); standalone adb/aapt2/sdkmanager are not an SDK".into(), path:Some(manifest.path.clone()) });
                } else if let Some(api) = api {
                    if sdk
                        && !hint("sdk")
                        && !installations.configured_platform(&report.root, manifest, api)
                        && missing.insert(format!("android/platform-{api}"))
                    {
                        findings.push(Finding { level:"warning", code:"missing-tool", message:format!("android: declared SDK platform android-{api} not found in supported SDK locations"), path:Some(manifest.path.clone()) });
                    }
                }
                if legacy.is_some()
                    && !on_path("javac")
                    && !hint("java")
                    && missing.insert("ant/android-jdk".to_owned())
                {
                    findings.push(Finding {
                        level: "warning",
                        code: "missing-tool",
                        message: "ant: Java JDK not found for legacy Android build".into(),
                        path: Some(manifest.path.clone()),
                    });
                }
            }
            if manifest.kind == "gradle" && native_gradle(&tokens) {
                if !hint("ndk")
                    && !installations.configured_ndk(&report.root, manifest)
                    && missing.insert("gradle/android-ndk".to_owned())
                {
                    findings.push(Finding { level:"warning", code:"missing-tool", message:"gradle: Android NDK installation not found for externalNativeBuild; a custom or automatically provisioned NDK may still work".into(), path:Some(manifest.path.clone()) });
                }
                if tokens.iter().any(|t| t == "cmake")
                    && !on_path("cmake")
                    && !installations.configured_cmake(&report.root, manifest)
                    && missing.insert("gradle/android-cmake".to_owned())
                {
                    findings.push(Finding { level:"warning", code:"missing-tool", message:"gradle: CMake not found for Android externalNativeBuild; Gradle may provision it automatically".into(), path:Some(manifest.path.clone()) });
                }
            }
            continue;
        }
        for (var, declared, conditional) in text.lines().filter_map(compiler_assignment) {
            if !android_compiler(declared) {
                continue;
            }
            let override_value = if conditional { env_override(var) } else { None };
            // Do not inspect arbitrary complex override syntax or leak its contents.
            let selected = override_value.as_deref().unwrap_or(declared);
            if compiler_available(&report.root, manifest, selected, on_path) {
                continue;
            }
            // Deduplicate the same declared target across Makefiles/aliases.
            if missing.insert(format!("make/{declared}")) {
                findings.push(Finding { level:"warning", code:"missing-tool", message:format!("make: declared Android cross-compiler ({var}, default {}) not found; set {var} to a valid Android toolchain compiler or adjust PATH", Path::new(declared).file_name().and_then(|n| n.to_str()).unwrap_or("Android compiler")) , path:Some(manifest.path.clone()) });
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scan, tests::Temp};

    fn file(root: &Path, relative: &str) {
        let p = root.join(relative);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "fixture").unwrap();
    }

    #[test]
    fn sdk_requires_platform_and_build_tools_and_side_by_side_ndk_works() {
        let project = Temp::new();
        let sdk = Temp::new();
        file(&project.0, "AndroidManifest.xml");
        let path = sdk.0.to_string_lossy().replace('\\', "\\\\");
        fs::write(
            project.0.join("local.properties"),
            format!("sdk.dir={path}\nsecret=DO_NOT_PRINT\n"),
        )
        .unwrap();
        let report = scan(&project.0).unwrap();
        let manifest = &report.manifests[0];
        let installations = Installations::default();
        let dirs = sdk_dirs(&report.root, manifest, &[]);
        assert_eq!(dirs, vec![sdk.0.clone()]);
        file(&sdk.0, "cmdline-tools/latest/bin/sdkmanager");
        assert!(!has_sdk(&sdk.0));
        file(&sdk.0, "platforms/android-34/android.jar");
        file(&sdk.0, "build-tools/34.0.0/aapt2");
        assert!(has_sdk(&sdk.0));
        assert!(installations.configured_platform(&report.root, manifest, 34));
        assert!(!installations.configured_platform(&report.root, manifest, 19));
        file(&sdk.0, "ndk/26.1.0/ndk-build");
        file(
            &sdk.0,
            "ndk/26.1.0/toolchains/llvm/prebuilt/linux-x86_64/bin/clang",
        );
        assert!(ndk_available(&report.root, manifest, &[], &[]));
        file(&sdk.0, "cmake/3.22.1/bin/cmake");
        assert!(installations.configured_cmake(&report.root, manifest));
    }

    #[test]
    fn injected_installations_are_independent_of_host_environment() {
        let project = Temp::new();
        let sdk = Temp::new();
        file(&project.0, "AndroidManifest.xml");
        file(&sdk.0, "platforms/android-34/android.jar");
        file(&sdk.0, "build-tools/34.0.0/aapt2");
        file(&sdk.0, "ndk/26.1.0/ndk-build");
        file(
            &sdk.0,
            "ndk/26.1.0/toolchains/llvm/prebuilt/linux-x86_64/bin/clang",
        );
        file(&sdk.0, "cmake/3.22.1/bin/cmake");
        let report = scan(&project.0).unwrap();
        let manifest = &report.manifests[0];
        let empty = Installations::default();
        assert!(!empty.configured_sdk(&report.root, manifest));
        assert!(!empty.configured_ndk(&report.root, manifest));
        assert!(!empty.configured_cmake(&report.root, manifest));
        let populated = Installations {
            sdk: vec![sdk.0.clone()],
            ndk: vec![],
        };
        assert!(populated.configured_sdk(&report.root, manifest));
        assert!(populated.configured_ndk(&report.root, manifest));
        assert!(populated.configured_cmake(&report.root, manifest));
        assert!(populated.configured_platform(&report.root, manifest, 34));
        assert!(!populated.configured_platform(&report.root, manifest, 35));
    }

    #[test]
    fn cross_compiler_override_and_comments_are_safe() {
        let project = Temp::new();
        fs::write(project.0.join("Makefile"), "# CC := aarch64-linux-android34-clang\nANDROID_CC ?= aarch64-linux-android-clang\nCC := $(ANDROID_CC)\n").unwrap();
        let report = scan(&project.0).unwrap();
        asserts(&report);
        fn asserts(report: &Report) {
            let f = extra_findings(
                report,
                &|_| false,
                &|_| false,
                &Installations::default(),
                |_| None,
            );
            assert_eq!(f.len(), 1);
            let f = extra_findings(
                report,
                &|t| t == "aarch64-linux-android34-clang",
                &|_| false,
                &Installations::default(),
                |_| Some("aarch64-linux-android34-clang".into()),
            );
            assert!(f.is_empty());
            let f = extra_findings(
                report,
                &|_| false,
                &|_| false,
                &Installations::default(),
                |_| Some("PRIVATE_ENV_VALUE".into()),
            );
            assert_eq!(f.len(), 1);
            assert!(!f[0].message.contains("PRIVATE_ENV_VALUE"));
        }
    }

    #[test]
    fn gradle_lexing_does_not_treat_comments_or_strings_as_native_builds() {
        let t = gradle_tokens("android { compileSdkVersion(34); /* externalNativeBuild { cmake {} } */ } // externalNativeBuild {}");
        assert_eq!(literal_compile_sdk(&t), Some(34));
        assert!(!native_gradle(&t));
        let t = gradle_tokens("android { compileSdk = 35; externalNativeBuild { ndkBuild { path = file(\"Android.mk\") } } }");
        assert_eq!(literal_compile_sdk(&t), Some(35));
        assert!(native_gradle(&t));
    }
}
