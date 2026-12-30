//! Probe tool availability without invoking executables or reading user credentials.
use super::{android_doctor, executable_on_path, Finding, Manifest, Report};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
};

struct Rule {
    label: &'static str,
    tools: &'static [&'static str],
    wrappers: &'static [&'static str],
    special: Option<&'static str>,
}

fn rule(label: &'static str, tools: &'static [&'static str]) -> Rule {
    Rule {
        label,
        tools,
        wrappers: &[],
        special: None,
    }
}

fn wrapper(
    label: &'static str,
    tools: &'static [&'static str],
    wrappers: &'static [&'static str],
) -> Rule {
    Rule {
        label,
        tools,
        wrappers,
        special: None,
    }
}

fn special(
    label: &'static str,
    tools: &'static [&'static str],
    wrappers: &'static [&'static str],
    name: &'static str,
) -> Rule {
    Rule {
        label,
        tools,
        wrappers,
        special: Some(name),
    }
}

fn rules(manifest: &Manifest) -> Vec<Rule> {
    match manifest.kind {
        "android" => match manifest.path.file_name().and_then(|n| n.to_str()) {
            Some("Android.bp") => vec![wrapper(
                "AOSP build tools",
                &["soong_ui", "soong_ui.bash"],
                &["build/soong/soong_ui.bash"],
            )],
            Some("Android.mk" | "Application.mk") => vec![special(
                "Android NDK (ndk-build)",
                &["ndk-build"],
                &[],
                "ndk",
            )],
            _ => vec![special("Android SDK", &[], &[], "sdk")],
        },
        "ant" => vec![rule("Ant", &["ant"]), rule("Java", &["java"])],
        "autotools" => vec![
            rule("Autoconf", &["autoconf"]),
            rule("Automake", &["automake"]),
        ],
        "bazel" => vec![wrapper(
            "Bazel or Bazelisk",
            &["bazel", "bazelisk"],
            &["bazel", "bazelisk", "bazel.exe", "bazelisk.exe"],
        )],
        "cargo" => vec![rule("rustc", &["rustc"]), rule("cargo", &["cargo"])],
        "clojure" => vec![rule(
            "Clojure CLI, Leiningen or Babashka",
            &["clojure", "clj", "lein", "bb"],
        )],
        "cmake" => vec![rule("cmake", &["cmake"])],
        "cocoapods" => vec![rule("CocoaPods", &["pod"])],
        "composer" => vec![
            rule("PHP", &["php"]),
            wrapper("Composer", &["composer"], &["composer.phar"]),
        ],
        "crystal" => vec![rule("Crystal", &["crystal"]), rule("Shards", &["shards"])],
        "dart" => vec![rule("Dart or Flutter", &["dart", "flutter"])],
        "deno" => vec![rule("Deno", &["deno"])],
        "dotnet" => vec![rule(
            ".NET SDK or MSBuild",
            &["dotnet", "msbuild", "MSBuild"],
        )],
        "dub" => vec![
            rule("DUB", &["dub"]),
            rule("D compiler", &["dmd", "ldc2", "gdc"]),
        ],
        "elixir" => vec![rule("Elixir Mix", &["mix"])],
        "elm" => vec![rule("Elm", &["elm"])],
        "erlang" => vec![
            wrapper("Rebar3", &["rebar3", "rebar"], &["rebar3"]),
            rule("Erlang", &["erl"]),
        ],
        "fpm" => vec![rule("Fortran Package Manager", &["fpm"])],
        "gleam" => vec![rule("Gleam", &["gleam"])],
        "go" => vec![rule("Go", &["go"])],
        "godot" => vec![rule(
            "Godot",
            &[
                "godot",
                "godot4",
                "godot-mono",
                "godot4-mono",
                "Godot",
                "Godot_v4",
                "godot-headless",
            ],
        )],
        "gradle" => vec![
            wrapper("Gradle", &["gradle"], &["gradlew", "gradlew.bat"]),
            special("Java JDK", &["javac"], &[], "java"),
        ],
        "haskell" => vec![rule("Stack or Cabal", &["stack", "cabal"])],
        "haxe" => vec![rule("Haxe", &["haxe"]), rule("Haxelib", &["haxelib"])],
        "julia" => vec![rule("Julia", &["julia"])],
        "luarocks" => vec![rule("LuaRocks", &["luarocks"])],
        "make" => vec![rule("Make", &["make", "gmake", "mingw32-make", "nmake"])],
        "maven" => vec![
            wrapper("Maven", &["mvn"], &["mvnw", "mvnw.cmd"]),
            special("Java JDK", &["javac"], &[], "java"),
        ],
        "meson" => vec![rule("Meson", &["meson"])],
        "nim" => vec![rule("Nim", &["nim"]), rule("Nimble", &["nimble"])],
        "ninja" => vec![rule("Ninja", &["ninja", "ninja-build", "samu"])],
        "npm" => vec![
            rule("JavaScript runtime", &["node", "nodejs", "bun", "deno"]),
            rule("Package manager", &["npm", "yarn", "pnpm", "bun", "deno"]),
        ],
        "ocaml" => vec![
            rule("OCaml compiler", &["ocamlc", "ocamlopt"]),
            rule("Dune or opam", &["dune", "opam"]),
        ],
        "platformio" => vec![rule("PlatformIO", &["pio", "platformio"])],
        "premake" => vec![rule("Premake", &["premake5", "premake4", "premake"])],
        "python" => vec![rule("Python", &["python3", "python", "py", "pypy3"])],
        "qmake" => vec![rule(
            "Qt qmake",
            &[
                "qmake",
                "qmake6",
                "qmake-qt6",
                "qmake-qt5",
                "qmake5",
                "qmake-qt4",
            ],
        )],
        "rescript" => vec![wrapper(
            "ReScript",
            &["rescript"],
            &[
                "node_modules/.bin/rescript",
                "node_modules/.bin/rescript.cmd",
            ],
        )],
        "ruby" => vec![
            rule("Ruby", &["ruby"]),
            rule("Bundler", &["bundle", "bundler"]),
        ],
        "sbt" => vec![
            wrapper("sbt", &["sbt"], &["sbt", "sbt.bat"]),
            special("Java JDK", &["javac"], &[], "java"),
        ],
        "scons" => vec![rule("SCons", &["scons"])],
        "swift" => vec![rule("Swift", &["swift", "swiftc"])],
        "unity" => vec![special(
            "Unity Editor",
            &["unity-editor", "Unity", "unity"],
            &[],
            "unity",
        )],
        "unreal" => vec![special(
            "Unreal Editor",
            &[
                "UnrealEditor",
                "UE4Editor",
                "UnrealEditor-Cmd",
                "UE4Editor-Cmd",
            ],
            &[],
            "unreal",
        )],
        "v" => vec![rule("V", &["v"])],
        "waf" => vec![wrapper("Waf", &["waf", "waf-light"], &["waf", "waf-light"])],
        "west" => vec![rule("West", &["west"])],
        "xcode" => vec![rule("Xcode build tools", &["xcodebuild"])],
        "xmake" => vec![rule("Xmake", &["xmake"])],
        "zig" => vec![rule("Zig", &["zig"])],
        _ => vec![],
    }
}

// A wrapper may be used by a parent project directory, but never by a sibling
// or outside the scanned root. Resolve symlinks only to validate containment.
fn local_wrapper(root: &Path, manifest: &Manifest, name: &str) -> bool {
    let Some(parent) = manifest.path.parent() else {
        return false;
    };
    parent.ancestors().any(|dir| {
        let candidate = root.join(dir).join(name);
        fs::canonicalize(candidate).ok().is_some_and(|path| {
            path.starts_with(root) && fs::metadata(path).is_ok_and(|m| m.is_file())
        })
    })
}

// Standard installation hints; paths are only inspected, never printed or run.
fn installed_in_env(var: &str, candidates: &[&str]) -> bool {
    env::var_os(var).is_some_and(|base| {
        let base = Path::new(&base);
        base.is_absolute()
            && candidates
                .iter()
                .any(|candidate| base.join(candidate).is_file())
    })
}

fn gradle_wrapper(root: &Path, manifest: &Manifest) -> bool {
    let Some(parent) = manifest.path.parent() else {
        return false;
    };
    parent.ancestors().any(|dir| {
        let base = root.join(dir);
        let local_file = |name: &str| {
            fs::canonicalize(base.join(name)).ok().is_some_and(|path| {
                path.starts_with(root)
                    && fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
            })
        };
        let script = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        };
        local_file(script)
            && local_file("gradle/wrapper/gradle-wrapper.jar")
            && local_file("gradle/wrapper/gradle-wrapper.properties")
    })
}

fn installation_hint(kind: &str) -> bool {
    match kind {
        "java" => installed_in_env("JAVA_HOME", &["bin/javac", "bin/javac.exe"]),
        "unity" => installed_in_env(
            "UNITY_HOME",
            &[
                "Editor/Unity",
                "Editor/Unity.exe",
                "Unity.app/Contents/MacOS/Unity",
                "Unity.exe",
            ],
        ),
        "unreal" => installed_in_env(
            "UE_ROOT",
            &[
                "Engine/Binaries/Linux/UnrealEditor",
                "Engine/Binaries/Win64/UnrealEditor.exe",
                "Engine/Binaries/Mac/UnrealEditor.app/Contents/MacOS/UnrealEditor",
                "Engine/Binaries/Linux/UE4Editor",
                "Engine/Binaries/Win64/UE4Editor.exe",
            ],
        ),
        _ => false,
    }
}

#[cfg(test)]
pub(super) fn has_rules(manifest: &Manifest) -> bool {
    !rules(manifest).is_empty()
}

pub(super) fn findings(report: &Report) -> Vec<Finding> {
    with_installations(
        report,
        executable_on_path,
        installation_hint,
        &android_doctor::Installations::from_env(),
        |name| env::var(name).ok(),
    )
}

#[cfg(test)]
fn with_probes(
    report: &Report,
    on_path: impl Fn(&str) -> bool,
    hint: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    with_installations(
        report,
        on_path,
        hint,
        &android_doctor::Installations::default(),
        |_| None,
    )
}

fn with_installations(
    report: &Report,
    on_path: impl Fn(&str) -> bool,
    hint: impl Fn(&str) -> bool,
    installations: &android_doctor::Installations,
    env_override: impl Fn(&str) -> Option<String>,
) -> Vec<Finding> {
    let mut missing = BTreeMap::new();
    let mut available = BTreeMap::new();
    let mut checked = BTreeSet::new();
    for manifest in &report.manifests {
        for rule in rules(manifest) {
            if rule.special == Some("sdk") && android_doctor::aosp_manifest(report, manifest) {
                continue;
            }
            // Global probes are cached; local wrappers are checked per project.
            let key = (manifest.kind, rule.label);
            let global = *available.entry(key).or_insert_with(|| {
                rule.tools.iter().any(|tool| on_path(tool)) || rule.special.is_some_and(&hint)
            });
            let configured = match rule.special {
                Some("sdk") => installations.configured_sdk(&report.root, manifest),
                Some("ndk") => installations.configured_ndk(&report.root, manifest),
                _ if manifest.kind == "cmake" => {
                    installations.configured_cmake(&report.root, manifest)
                }
                _ => false,
            };
            let local = if manifest.kind == "gradle" && rule.label == "Gradle" {
                gradle_wrapper(&report.root, manifest)
            } else {
                rule.wrappers
                    .iter()
                    .any(|name| local_wrapper(&report.root, manifest, name))
            };
            if global || configured || local {
                continue;
            }
            if checked.insert(key) {
                missing.insert(key, manifest.path.clone());
            }
        }
    }
    let mut findings: Vec<_> = missing.into_iter().map(|((kind, label), path)| Finding {
        level: "warning",
        code: "missing-tool",
        message: format!("{kind}: {label} not found on PATH or in supported local/toolchain locations; a custom installation may still work"),
        path: Some(path),
    }).collect();
    let extra =
        android_doctor::extra_findings(report, &on_path, &hint, installations, env_override);
    if extra
        .iter()
        .any(|f| f.message.contains("Android SDK installation not found"))
    {
        findings.retain(|f| !f.message.starts_with("android: Android SDK not found"));
    }
    findings.extend(extra);
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scan, tests::Temp};

    #[test]
    fn all_detected_manifests_have_rules() {
        let kinds = [
            "android",
            "ant",
            "autotools",
            "bazel",
            "cargo",
            "clojure",
            "cmake",
            "cocoapods",
            "composer",
            "crystal",
            "dart",
            "deno",
            "dotnet",
            "dub",
            "elixir",
            "elm",
            "erlang",
            "fpm",
            "gleam",
            "go",
            "godot",
            "gradle",
            "haskell",
            "haxe",
            "julia",
            "luarocks",
            "make",
            "maven",
            "meson",
            "nim",
            "ninja",
            "npm",
            "ocaml",
            "platformio",
            "premake",
            "python",
            "qmake",
            "rescript",
            "ruby",
            "sbt",
            "scons",
            "swift",
            "unity",
            "unreal",
            "v",
            "waf",
            "west",
            "xcode",
            "xmake",
            "zig",
        ];
        assert_eq!(kinds.len(), 50);
        for kind in kinds {
            let manifest = Manifest {
                kind,
                path: "marker".into(),
                package: None,
                version: None,
                dependencies: None,
                diagnostic: None,
            };
            assert!(!rules(&manifest).is_empty(), "{kind}");
        }
    }

    #[test]
    fn alternatives_and_wrappers_are_recognized_without_running() {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("app")).unwrap();
        fs::write(temp.0.join("app/build.gradle"), "plugins {}").unwrap();
        fs::write(
            temp.0.join(if cfg!(windows) {
                "gradlew.bat"
            } else {
                "gradlew"
            }),
            "THIS MUST NEVER RUN",
        )
        .unwrap();
        fs::create_dir_all(temp.0.join("gradle/wrapper")).unwrap();
        fs::write(temp.0.join("gradle/wrapper/gradle-wrapper.jar"), "jar").unwrap();
        fs::write(
            temp.0.join("gradle/wrapper/gradle-wrapper.properties"),
            "distributionUrl=example",
        )
        .unwrap();
        fs::write(temp.0.join("pom.xml"), "<project/>").unwrap();
        fs::write(temp.0.join("mvnw"), "THIS MUST NEVER RUN").unwrap();
        fs::write(temp.0.join("demo.pro"), "QMAKE_CXXFLAGS += -Wall").unwrap();
        fs::write(temp.0.join("package.json"), "{}").unwrap();
        let report = scan(&temp.0).unwrap();
        let result = with_probes(
            &report,
            |tool| matches!(tool, "qmake6" | "bun"),
            |name| name == "java",
        );
        assert!(result.is_empty(), "{result:?}");
    }

    #[test]
    fn android_markers_and_duplicate_suppression() {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("app")).unwrap();
        fs::write(temp.0.join("AndroidManifest.xml"), "<manifest/>").unwrap();
        fs::write(temp.0.join("app/AndroidManifest.xml"), "<manifest/>").unwrap();
        fs::write(temp.0.join("Android.mk"), "").unwrap();
        fs::write(temp.0.join("Application.mk"), "").unwrap();
        fs::create_dir(temp.0.join("aosp")).unwrap();
        fs::write(temp.0.join("aosp/Android.bp"), "").unwrap();
        fs::write(temp.0.join("aosp/AndroidManifest.xml"), "<manifest/>").unwrap();
        let report = scan(&temp.0).unwrap();
        let result = with_probes(&report, |_| false, |_| false);
        assert_eq!(result.len(), 3, "{result:?}");
        assert!(result
            .iter()
            .all(|f| f.level == "warning" && f.path.is_some()));
        assert!(result.iter().any(|f| f.message.contains("Android NDK")));
        assert!(result.iter().any(|f| f.message.contains("Android SDK")));
        assert!(result.iter().any(|f| f.message.contains("AOSP")));
        let result = with_probes(&report, |_| false, |name| matches!(name, "sdk" | "ndk"));
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("AOSP"));
    }

    fn fixture_file(root: &Path, path: &str, value: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, value).unwrap();
    }

    #[test]
    fn dsu_bridge_regression_real_wrapper_but_missing_sdk_and_cross_compiler() {
        let temp = Temp::new();
        fixture_file(
            &temp.0,
            "app/build.gradle",
            "plugins { id 'com.android.application' }\nandroid { compileSdk 34 }",
        );
        fixture_file(&temp.0, "app/src/main/AndroidManifest.xml", "<manifest/>");
        fixture_file(
            &temp.0,
            "Makefile",
            "ANDROID_CC ?= aarch64-linux-android-clang\nCC := $(ANDROID_CC)\n",
        );
        fixture_file(
            &temp.0,
            if cfg!(windows) {
                "gradlew.bat"
            } else {
                "gradlew"
            },
            "never run",
        );
        fixture_file(&temp.0, "gradle/wrapper/gradle-wrapper.jar", "jar");
        fixture_file(
            &temp.0,
            "gradle/wrapper/gradle-wrapper.properties",
            "distributionUrl=example",
        );
        let report = scan(&temp.0).unwrap();
        let findings = with_probes(
            &report,
            |name| matches!(name, "make" | "javac" | "aapt2" | "sdkmanager"),
            |_| false,
        );
        assert!(
            findings.iter().any(|f| f.message.contains("Android SDK")),
            "{findings:?}"
        );
        assert!(
            findings
                .iter()
                .any(|f| f.message.contains("aarch64-linux-android-clang")),
            "{findings:?}"
        );
        assert!(
            !findings
                .iter()
                .any(|f| f.message.contains("Gradle not found")
                    || f.message.contains("externalNativeBuild")),
            "{findings:?}"
        );
    }

    #[test]
    fn incomplete_gradle_wrapper_is_not_a_global_gradle_substitute() {
        let temp = Temp::new();
        fixture_file(&temp.0, "build.gradle.kts", "plugins {}");
        fixture_file(
            &temp.0,
            if cfg!(windows) {
                "gradlew.bat"
            } else {
                "gradlew"
            },
            "never run",
        );
        let report = scan(&temp.0).unwrap();
        let findings = with_probes(&report, |_| false, |name| name == "java");
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("Gradle"));
        fixture_file(&temp.0, "gradle/wrapper/gradle-wrapper.jar", "jar");
        let findings = with_probes(&report, |_| false, |name| name == "java");
        assert_eq!(findings.len(), 1);
        fixture_file(
            &temp.0,
            "gradle/wrapper/gradle-wrapper.properties",
            "distributionUrl=example",
        );
        assert!(with_probes(&report, |_| false, |name| name == "java").is_empty());
    }

    #[test]
    fn modern_native_build_legacy_ant_and_non_native_android() {
        let temp = Temp::new();
        fixture_file(&temp.0, "android/build.gradle.kts", "plugins { id(\"com.android.library\") }; android { compileSdk = 34; externalNativeBuild { cmake { path = file(\"CMakeLists.txt\") } } }");
        fixture_file(&temp.0, "legacy/build.xml", "<project/>");
        fixture_file(&temp.0, "legacy/project.properties", "target=android-19");
        fixture_file(&temp.0, "legacy/AndroidManifest.xml", "<manifest/>");
        fixture_file(&temp.0, "aosp/Android.bp", "");
        fixture_file(&temp.0, "aosp/AndroidManifest.xml", "<manifest/>");
        fixture_file(
            &temp.0,
            "pure/build.gradle",
            "plugins { id 'com.android.application' } // externalNativeBuild { cmake {} }",
        );
        fixture_file(&temp.0, "Makefile", "CC := clang");
        let report = scan(&temp.0).unwrap();
        let findings = with_probes(
            &report,
            |name| matches!(name, "ant" | "java" | "make" | "gradle"),
            |_| false,
        );
        assert!(findings
            .iter()
            .any(|f| f.message.contains("externalNativeBuild") && f.message.contains("NDK")));
        assert!(findings
            .iter()
            .any(|f| f.message.contains("CMake not found for Android")));
        assert!(findings
            .iter()
            .any(|f| f.message.contains("legacy Android build")));
        assert!(!findings.iter().any(|f| f.path.as_deref()
            == Some(Path::new("aosp/AndroidManifest.xml"))
            || f.message.contains("declared Android cross-compiler")));
        assert!(!findings.iter().any(|f| f.path.as_deref()
            == Some(Path::new("pure/build.gradle"))
            && f.message.contains("NDK")));
    }

    #[cfg(unix)]
    #[test]
    fn wrapper_symlink_outside_repo_is_not_accepted() {
        let temp = Temp::new();
        let outside = Temp::new();
        fs::write(temp.0.join("build.gradle"), "plugins {}").unwrap();
        fs::write(outside.0.join("gradlew"), "external").unwrap();
        std::os::unix::fs::symlink(outside.0.join("gradlew"), temp.0.join("gradlew")).unwrap();
        let report = scan(&temp.0).unwrap();
        let result = with_probes(&report, |_| false, |name| name == "java");
        assert_eq!(result.len(), 1);
        assert!(result[0].message.contains("Gradle"));
    }
}
