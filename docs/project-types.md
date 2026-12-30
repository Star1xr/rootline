# Project detection

[Back to README](../README.md) · [Usage](usage.md)

Rootline 0.2.1 recognizes 50 project types through filenames and extensions. The markers are the entry point for Doctor's tool checks. Detection does not mean Rootline can parse the entire build format.

## Recognized markers

| Project type | Files |
| --- | --- |
| Cargo | `Cargo.toml` |
| CMake | `CMakeLists.txt`, `CMakePresets.json` |
| Make | `Makefile`, `makefile`, `GNUmakefile` |
| Meson | `meson.build` |
| Autotools | `configure.ac`, `configure.in`, `Makefile.am` |
| Bazel | `WORKSPACE`, `WORKSPACE.bazel`, `MODULE.bazel`, `BUILD`, `BUILD.bazel` |
| SCons | `SConstruct`, `SConscript` |
| Xmake | `xmake.lua` |
| Waf | `wscript` |
| Premake | `premake4.lua`, `premake5.lua` |
| Ninja | `build.ninja` |
| qmake | `*.pro`, `*.pri` |
| PlatformIO | `platformio.ini` |
| west | `west.yml` |
| Fortran fpm | `fpm.toml` |
| Gradle | `build.gradle`, `settings.gradle` and their `.kts` equivalents |
| Android | `AndroidManifest.xml`, `Android.mk`, `Application.mk`, `Android.bp` |
| Maven | `pom.xml` |
| Ant | `build.xml` |
| sbt | `build.sbt` |
| npm | `package.json` |
| Deno | `deno.json`, `deno.jsonc` |
| Python | `pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt`, `Pipfile` |
| Ruby | `Gemfile`, `Rakefile`, `*.gemspec` |
| Composer | `composer.json` |
| Dart / Flutter | `pubspec.yaml` |
| LuaRocks | `*.rockspec` |
| Elm | `elm.json` |
| Gleam | `gleam.toml` |
| ReScript | `rescript.json`, `bsconfig.json` |
| Haxe | `haxelib.json` |
| Go | `go.mod`, `go.work` |
| .NET | `*.sln`, `*.slnx`, `*.csproj`, `*.fsproj`, `*.vbproj` |
| Swift | `Package.swift` |
| CocoaPods | `Podfile` |
| Xcode | `*.xcodeproj/project.pbxproj` |
| Elixir | `mix.exs` |
| Erlang | `rebar.config` |
| Clojure | `deps.edn`, `project.clj`, `build.boot` |
| Haskell | `cabal.project`, `stack.yaml`, `*.cabal` |
| OCaml | `dune-project` |
| Zig | `build.zig`, `build.zig.zon` |
| D | `dub.json`, `dub.sdl` |
| Julia | `Project.toml`, `JuliaProject.toml` |
| Nim | `*.nimble` |
| Crystal | `shard.yml` |
| V | `v.mod` |
| Godot | `project.godot` |
| Unity | `ProjectSettings/ProjectVersion.txt` |
| Unreal | `*.uproject`, `*.uplugin` |

Some filenames are shared by unrelated tools. Rootline looks for supporting content before classifying qmake, Ant, Julia and ambiguous Bazel files. In particular, an Android ProGuard file ending in `.pro` should not be treated as a qmake project simply because of its extension.

## Doctor

Doctor looks for tools on PATH, supported repository-local wrappers and known installation locations. Each recognized project type has a tool-check rule. For example, Cargo projects are checked for Cargo and rustc; CMake projects for CMake and a common C/C++ compiler; Maven projects for Maven and a JDK.

Cargo manifests also receive basic TOML and package/workspace validation. Package name, version and the count of distinct names in the top-level dependency, dev-dependency and build-dependency tables are included when available. Rootline does not resolve the dependency tree.

```mermaid
flowchart TD
    M["Detected manifest"] --> R["Select project-specific rules"]
    R --> P{"Tool on PATH or known installation?"}
    P -->|Yes| N["No missing-tool warning"]
    P -->|No| W{"Recognized local wrapper or configured toolchain?"}
    W -->|Yes| N
    W -->|No| F["Missing-tool warning"]
    classDef node fill:#263931,stroke:#708f79,color:#ecefed
    classDef warn fill:#3d3737,stroke:#a86b65,color:#f0eeee
    class M,R,P,W,N node
    class F warn
```

The diagram shows the common tool check. Android adds SDK, NDK and cross-compiler checks when the relevant build markers are present; manifest errors are reported separately.

### Android projects

Android-related checks depend on what the project declares:

- Gradle: a global Gradle executable or a local wrapper with launcher, JAR and properties; a JDK; Android SDK for recognizable Android builds.
- Native Gradle builds: NDK and CMake where the `externalNativeBuild` configuration calls for them.
- Legacy Ant projects: SDK and the declared platform when recognizable from `project.properties`, plus JDK.
- NDK projects: `Android.mk` or `Application.mk` indicates ndk-build tooling. Literal Android cross-compiler assignments in Makefiles are checked separately, including a supported environment override for conditional assignments.
- AOSP: `Android.bp` indicates Soong-based build tooling; a standalone SDK is not required for a manifest recognized as part of an AOSP project.

SDK detection requires installed platform and build-tool files. A standalone `adb`, `aapt2` or `sdkmanager` executable is not enough. SDK and NDK checks consider environment variables, supported installation layouts and relevant values in `local.properties`.

A custom toolchain, bespoke wrapper or dynamically configured build can still work even if Doctor warns about it. Rootline does not execute Gradle, Make, SDK managers or other project tooling to find out.
