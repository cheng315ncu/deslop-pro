//! Each workspace has one real dependency and one unused import or include.
//! Turning the latter into a call should introduce a single, anchored cycle.
use super::{compared, places, repository, run, run_without_path, write};
use serde_json::Value;
use std::path::Path;

fn scan(root: &Path, lang: &str, rule: &str, status: i32) -> Value {
    let out = run_without_path(root, &["--lang", lang, "--rule", rule, "--json"]);
    assert_eq!(
        out.code,
        Some(status),
        "{lang}: {}\n{}",
        out.stderr,
        out.stdout
    );
    serde_json::from_str(&out.stdout).unwrap()
}

fn cycle(lang: &str, sources: &[(&str, &str)], edited: &str, code: &str, line: u32) {
    let root = repository(&format!("language-cycle-{lang}"), sources);
    assert_eq!(scan(&root, lang, "module-cycle", 0)["count"], 0);
    write(&root, edited, code);
    let report = scan(&root, lang, "module-cycle", 1);
    assert_eq!(report["count"], 1, "{lang}: {report}");
    let lint = &report["diagnostics"][0];
    assert_eq!(lint["lint"], "module-cycle");
    assert_eq!(lint["edges"].as_array().unwrap().len(), 2);
    let inventory = run_without_path(&root, &["--lang", lang, "--list-files", "--json"]);
    assert_eq!(inventory.code, Some(0), "{}", inventory.stderr);
    let listed: Value = serde_json::from_str(&inventory.stdout).unwrap();
    let files = listed["files"].as_array().unwrap();
    let caller = files.iter().find(|f| f["path"] == edited).unwrap();
    let bindings = &caller["lookups"];
    assert!(bindings["resolved"].as_u64().unwrap() > 0);
    assert!(bindings["attempted"].as_u64().unwrap() >= bindings["resolved"].as_u64().unwrap());
    let module = caller["module"].as_str().unwrap();
    let scoped = run_without_path(&root, &[module, "--lang", lang, "--list-files", "--json"]);
    assert_eq!(scoped.code, Some(0), "{lang} {}", scoped.stderr);
    let inside: Value = serde_json::from_str(&scoped.stdout).unwrap();
    assert!(
        inside["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["module"] == module)
    );
    let scope = ["--lang", lang, "--rule", "module-cycle"];
    let delta = compared(&root, &scope);
    assert_eq!(
        places(&delta["diagnostics"]),
        [format!("module-cycle {edited}:{line}")]
    );
    let sarif = run(
        &root,
        &[
            "--base",
            "main",
            "--lang",
            lang,
            "--rule",
            "module-cycle",
            "--sarif",
        ],
    );
    assert_eq!(sarif.code, Some(1), "{}", sarif.stderr);
    let value: Value = serde_json::from_str(&sarif.stdout).unwrap();
    let location = &value["runs"][0]["results"][0]["locations"][0]["physicalLocation"];
    assert_eq!(location["artifactLocation"]["uri"], edited);
    assert_eq!(location["region"]["startLine"], line);
    let update = run(
        &root,
        &[
            "--lang",
            lang,
            "--rule",
            "module-cycle",
            "--update-allow",
            ".allow",
        ],
    );
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let allowed = run_without_path(
        &root,
        &[
            "--lang",
            lang,
            "--rule",
            "module-cycle",
            "--allow",
            ".allow",
        ],
    );
    assert_eq!(allowed.code, Some(0), "{}", allowed.stderr);
}

#[test]
fn kotlin_alias_uses_a_package_not_a_source_directory() {
    cycle(
        "kt",
        &[
            ("settings.gradle.kts", "rootProject.name = \"shop\"\n"),
            ("build.gradle.kts", "error(\"must never execute Gradle\")\n"),
            (
                "src/main/kotlin/X.kt",
                "package shop.a\nimport shop.b.price as cost\nfun submit() = cost()\n",
            ),
            (
                "src/main/kotlin/Y.kt",
                "package shop.b\nimport shop.a.submit\nfun price() = 1\n",
            ),
            (
                "src/androidTest/kotlin/Test.kt",
                "package shop.b\nimport shop.a.submit\nfun smoke() = submit()\n",
            ),
        ],
        "src/main/kotlin/Y.kt",
        "package shop.b\nimport shop.a.submit\nfun price(): Int = submit()\n",
        3,
    );
}

#[test]
fn dart_library_and_part_keep_the_physical_call_site() {
    cycle(
        "dart",
        &[
            ("pubspec.yaml", "name: shop\n"),
            (
                "lib/a.dart",
                "import 'package:shop/b.dart' as b;\nint submit() => b.price();\n",
            ),
            (
                "lib/b.dart",
                "import 'a.dart';\npart 'detail.dart';\nint price() => _total();\n",
            ),
            ("lib/detail.dart", "part of 'b.dart';\nint _total() => 1;\n"),
        ],
        "lib/detail.dart",
        "part of 'b.dart';\nint _total() => submit();\n",
        2,
    );
}

#[test]
fn c_calls_through_headers_not_includes_make_a_cycle() {
    cycle(
        "c",
        &[
            ("a/a.h", "int submit(void);\n"),
            (
                "a/a.c",
                "#include \"../b/b.h\"\nint submit(void) { return price(); }\n",
            ),
            ("b/b.h", "int price(void);\n"),
            (
                "b/b.c",
                "#include \"../a/a.h\"\nint price(void) { return 1; }\n",
            ),
        ],
        "b/b.c",
        "#include \"../a/a.h\"\nint price(void) { return submit(); }\n",
        2,
    );
}

#[test]
fn cpp_namespaced_calls_across_directories() {
    cycle(
        "c++",
        &[
            ("CMakeLists.txt", "project(shop)\n"),
            ("a/a.hpp", "namespace shop { int submit(); }\n"),
            (
                "a/a.cpp",
                "#include \"../b/b.hpp\"\nnamespace shop { int submit() { return shop::price(); } }\n",
            ),
            ("b/b.hpp", "namespace shop { int price(); }\n"),
            (
                "b/b.cpp",
                "#include \"../a/a.hpp\"\nnamespace shop { int price() { return 1; } }\n",
            ),
        ],
        "b/b.cpp",
        "#include \"../a/a.hpp\"\nnamespace shop { int price() { return shop::submit(); } }\n",
        2,
    );
}

#[test]
fn experimental_languages_are_explicit_and_selective() {
    let long = "\n".repeat(2001);
    let root = repository(
        "language-filter",
        &[
            ("pyproject.toml", "[project]\nname = \"old\"\n"),
            ("main.py", "x = 1\n"),
            ("app.kt", &long),
            ("app.dart", &long),
            ("app.cpp", &long),
            ("app.c", &long),
            ("build/dist.kt", &long),
            (".dart_tool/gen.dart", &long),
            ("target/gen.cpp", &long),
            ("generated.g.dart", &long),
        ],
    );
    assert_eq!(run_without_path(&root, &[]).code, Some(0));
    for (lang, ext) in [
        ("kotlin", "kt"),
        ("dart", "dart"),
        ("cpp", "cpp"),
        ("c", "c"),
    ] {
        let report = scan(&root, lang, "long-file", 1);
        assert_eq!(report["count"], 1, "{report}");
        assert_eq!(report["diagnostics"][0]["file"], format!("app.{ext}"));
        let unsupported = run_without_path(&root, &["--lang", lang, "--rule", "feature-envy"]);
        assert_eq!(unsupported.code, Some(2), "{}", unsupported.stdout);
        assert!(
            unsupported.stderr.contains("feature-envy"),
            "{}",
            unsupported.stderr
        );
    }
    let all = scan(&root, "kt,dart,c,cpp", "long-file", 1);
    assert_eq!(all["count"], 4, "{all}");
}

#[test]
fn conditional_c_definitions_do_not_bind_to_another_platform() {
    // A platform-specific implementation can disappear from the extracted
    // declarations inside a conditional or a recovered parse-error node.
    // The other implementation still isn't a unique definition.
    let root = repository(
        "native-multiple-platforms",
        &[
            ("unix/api.h", "int stop(void);\n"),
            ("win/api.h", "int close_tty(void);\n"),
            (
                "unix/loop.c",
                "#include \"api.h\"\nint close_tty(void) { return stop(); }\n",
            ),
            (
                "win/loop.c",
                "#include \"api.h\"\nint stop(void) { return close_tty(); }\n",
            ),
            (
                "unix/async.c",
                "#if PLATFORM\nint stop(void) { return 0; }\n#endif\n",
            ),
            (
                "win/tty.c",
                "#if PLATFORM\nint close_tty(void) { return 0; }\n#endif\n",
            ),
        ],
    );
    assert_eq!(scan(&root, "c", "module-cycle", 0)["count"], 0);
}

const SIGNATURES: [(&str, &str, &str, &str); 4] = [
    (
        "kotlin",
        "kt",
        "fun render(a: Boolean, b: Boolean, c: Boolean) {}\n",
        "fun render(a: Boolean, b: Boolean) {}\n",
    ),
    (
        "dart",
        "dart",
        "void render(bool a, bool b, bool c) {}\n",
        "void render({required bool a, required bool b, required bool c}) {}\n",
    ),
    (
        "c",
        "c",
        "void render(_Bool a, _Bool b, _Bool c) {}\n",
        "void render(_Bool a, _Bool b, int c) {}\n",
    ),
    (
        "cpp",
        "cpp",
        "void render(bool a, bool b, bool c) {}\n",
        "void render(bool a, bool b, bool* out) {}\n",
    ),
];

#[test]
fn new_file_can_introduce_a_trap_and_a_fix_clears_only_its_allowance() {
    let root = repository(
        "signature-allow",
        &[
            ("pyproject.toml", "[project]\nname='old'\n"),
            ("old.py", "x = 1\n"),
        ],
    );
    for (lang, ext, bad, _) in SIGNATURES {
        let file = format!("src/main.{ext}");
        write(&root, &file, bad);
        let delta = compared(&root, &["--lang", lang, "--rule", "boolean-trap"]);
        assert_eq!(
            places(&delta["diagnostics"]),
            [format!("boolean-trap {file}:1")],
            "{lang}"
        );
        let update = run_without_path(&root, &["--lang", lang, "--update-allow", ".allow"]);
        assert_eq!(update.code, Some(0), "{lang} {}", update.stderr);
    }
    let contents = || std::fs::read_to_string(root.join(".allow")).unwrap();
    let before = contents();
    assert_eq!(before.matches("boolean-trap ").count(), 4, "{before}");
    let update = run_without_path(&root, &["--update-allow", ".allow"]);
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    assert_eq!(contents(), before);
    for (lang, ext, _, good) in SIGNATURES {
        write(&root, &format!("src/main.{ext}"), good);
        assert_eq!(scan(&root, lang, "boolean-trap", 0)["count"], 0);
    }
    let update = run_without_path(
        &root,
        &["--lang", "c,cpp,kt,dart", "--update-allow", ".allow"],
    );
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    assert!(!contents().contains("boolean-trap "), "{}", contents());
}

#[test]
fn directory_threshold_and_generated_sources_are_language_specific() {
    for (lang, ext, _, _) in SIGNATURES {
        let root = repository(
            &format!("wide-{lang}"),
            &[(".gitignore", "src/ignored.*\n")],
        );
        for i in 0..15 {
            write(&root, &format!("src/f{i}.{ext}"), "\n");
        }
        for name in ["src/ignored", "src/build/dropped", "src/.cache/dropped"] {
            write(&root, &format!("{name}.{ext}"), "\n");
        }
        assert_eq!(scan(&root, lang, "wide-directory", 0)["count"], 0);
        write(&root, &format!("src/new/one.{ext}"), "\n");
        let wide = scan(&root, lang, "wide-directory", 1);
        assert_eq!(wide["count"], 1);
        assert_eq!(wide["diagnostics"][0]["key"], "src/");
    }
}

#[test]
fn inventory_keeps_each_physical_file_once_even_for_shared_headers() {
    let root = repository(
        "native-shared",
        &[
            (
                "api.h",
                "#ifndef API_H\n#define API_H\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nint version(void);\n#ifdef __cplusplus\n}\n#endif\n#endif\n",
            ),
            (
                "api.c",
                "#include \"api.h\"\nint version(void) { return 1; }\n",
            ),
            (
                "use.cc",
                "#include \"api.h\"\nint read() { return version(); }\n",
            ),
            ("test/skip_test.dart", "void testMe() {}\n"),
            ("test/skip_test.g.dart", "bad\n"),
            ("src/androidTest/Test.kt", "package app\nfun testMe() {}\n"),
        ],
    );
    for (lang, expected) in [
        ("c", vec!["api.c", "api.h"]),
        ("c++", vec!["api.h", "use.cc"]),
        (
            "dart,kt,c,cpp",
            vec![
                "api.c",
                "api.h",
                "src/androidTest/Test.kt",
                "test/skip_test.dart",
                "use.cc",
            ],
        ),
    ] {
        let output = run_without_path(&root, &["--lang", lang, "--list-files", "--json"]);
        assert_eq!(output.code, Some(0), "{lang} {}", output.stderr);
        let value: Value = serde_json::from_str(&output.stdout).unwrap();
        let files = value["files"].as_array().unwrap();
        let paths = files
            .iter()
            .map(|entry| entry["path"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(paths, expected);
        assert_eq!(value["count"], files.len());
        for entry in files {
            assert!(entry["lines"].as_u64().unwrap() > 0);
            assert_eq!(
                entry["test"],
                entry["path"].as_str().unwrap().contains("Test")
                    || entry["path"].as_str().unwrap().contains("test/")
            );
        }
    }
    for flag in [
        "--sarif",
        "--update-allow=.allow",
        "--base=main",
        "--allow=.allow",
    ] {
        let output = run_without_path(&root, &["--lang", "c", "--list-files", flag]);
        assert_eq!(output.code, Some(2), "{flag} {}", output.stdout);
    }
    assert!(!root.join(".allow").exists());
}

#[test]
fn deeply_nested_input_is_a_controlled_error_and_never_updates_allow() {
    for (lang, prefix, suffix) in [
        ("kt", "fun f() = ", "\n"),
        ("dart", "int f() => ", ";\n"),
        ("c", "int f(void){return ", ";}\n"),
        ("cpp", "int f(){return ", ";}\n"),
    ] {
        let code = format!(
            "{prefix}{}0{}{suffix}",
            "(".repeat(20000),
            ")".repeat(20000)
        );
        let name = format!("deep.{lang}");
        let root = repository(
            &format!("too-deep-{lang}"),
            &[(&name, &code), (".allow", "# Keep this reason\n")],
        );
        let run = run_without_path(&root, &["--lang", lang, "--update-allow", ".allow"]);
        assert_eq!(run.code, Some(2), "{lang} {}", run.stderr);
        assert!(
            run.stderr.contains(&name) && run.stderr.contains("nesting"),
            "{}",
            run.stderr
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".allow")).unwrap(),
            "# Keep this reason\n"
        );
    }
}

#[test]
fn unselected_native_sources_and_unreachable_headers_cannot_abort_a_scan() {
    let nested = format!(
        "#include \"other.h\"\nint f(void) {{ return {}1{}; }}\n",
        "(".repeat(512),
        ")".repeat(512)
    );
    for (lang, other) in [("c", "cpp"), ("cpp", "c")] {
        let main = format!("src/main.{lang}");
        let root = repository(
            &format!("native-isolation-{lang}"),
            &[
                (&main, "int main(void) { return 0; }\n"),
                (&format!("src/unused.{other}"), &nested),
                ("src/unused.h", &nested),
            ],
        );
        let list = || run_without_path(&root, &["--lang", lang, "--list-files", "--json"]);
        let clean = list();
        assert_eq!(clean.code, Some(0), "{lang}: {}", clean.stderr);
        let inventory: Value = serde_json::from_str(&clean.stdout).unwrap();
        assert_eq!(inventory["count"], 1);
        assert_eq!(inventory["files"][0]["path"], main);
        assert!(clean.stderr.contains("unused.h"), "{}", clean.stderr);

        write(&root, &main, "#include \"unused.h\"\n");
        let included = list();
        assert_eq!(included.code, Some(2), "{lang}: {}", included.stderr);
        assert!(included.stderr.contains("unused.h") && included.stderr.contains("nesting"));
    }
}

#[test]
fn header_only_c_or_cpp_requires_a_language_and_cpp_headers_stay_cpp() {
    let root = repository("ambiguous-header", &[("public.h", "int f(void);\n")]);
    let both = run_without_path(&root, &["--lang", "c,cpp"]);
    assert_eq!(both.code, Some(2));
    assert!(both.stderr.contains("--lang c") && both.stderr.contains("--lang cpp"));
    for lang in ["c", "cpp"] {
        let files = run_without_path(&root, &["--lang", lang, "--list-files"]);
        assert_eq!(files.code, Some(0));
        assert_eq!(files.stdout, "public.h\n");
    }
    write(&root, "api.hpp", "#include \"public.h\"\n");
    let files = run_without_path(&root, &["--lang", "c,cpp", "--list-files", "--json"]);
    assert_eq!(files.code, Some(0), "{}", files.stderr);
    let value: Value = serde_json::from_str(&files.stdout).unwrap();
    assert_eq!(value["count"], 2);
    assert!(
        value["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["language"] == "cpp")
    );
}

#[test]
fn output_names_inside_source_packages_are_not_build_directories() {
    let root = repository(
        "real-source-names",
        &[
            ("pkg/pubspec.yaml", "name: example\n"),
            (
                "pkg/lib/src/build/b.dart",
                "import '../../a.dart';\nint b() => a();\n",
            ),
            (
                "pkg/lib/a.dart",
                "import 'src/build/b.dart';\nint a() => b();\n",
            ),
            ("pkg/lib/target/c.dart", "int c() => 1;\n"),
            ("pkg/build/lib/hidden.dart", "int generated() => 42;\n"),
            ("pkg/lib/src/build/omitted.c", "int generated(void);\n"),
            (
                "app/src/main/kotlin/org/build/Api.kt",
                "package org.build\nfun api() = 1\n",
            ),
            (
                "app/build/generated/src/main/kotlin/Temp.kt",
                "fun generated() = 1\n",
            ),
            (
                "app/src/main/kotlin/org/build/omitted.dart",
                "int generated() => 42;\n",
            ),
            ("main.c", "int main(void) {return 0;}\n"),
        ],
    );
    let files = run_without_path(&root, &["--lang", "dart,c,kt", "--list-files"]);
    assert_eq!(files.code, Some(0), "{}", files.stderr);
    assert_eq!(
        files.stdout.lines().collect::<Vec<_>>(),
        [
            "app/src/main/kotlin/org/build/Api.kt",
            "main.c",
            "pkg/lib/a.dart",
            "pkg/lib/src/build/b.dart",
            "pkg/lib/target/c.dart"
        ]
    );
    assert_eq!(scan(&root, "dart", "module-cycle", 1)["count"], 1);
}

#[test]
fn bad_bytes_and_links_neither_escape_the_workspace_nor_skip_an_owned_file() {
    let root = repository("source-links", &[("pubspec.yaml", "name: demo\n")]);
    let mut bytes = vec![0xff, b'\n'];
    bytes.extend(vec![b'\n'; 2000]);
    std::fs::write(root.join("invalid.dart"), bytes).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("invalid.dart"), root.join("alias.dart")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        std::os::unix::fs::symlink(root.join("missing.dart"), root.join("dangling.dart")).unwrap();
    }
    let report = scan(&root, "dart", "long-file", 1);
    assert_eq!(places(&report["diagnostics"]), ["long-file invalid.dart:1"]);
}

#[test]
fn a_mixed_request_reports_skips_and_never_claims_empty_coverage() {
    let root = repository("language-empty", &[("App.kt", "fun f() = 1\n")]);
    let only_missing = run_without_path(&root, &["--lang", "dart"]);
    assert_eq!(only_missing.code, Some(2));
    assert!(only_missing.stderr.contains("dart"));
    let partial = run_without_path(
        &root,
        &["--lang=kt,dart", "--rule=long-file,tangle", "--json"],
    );
    assert_eq!(partial.code, Some(0), "{}", partial.stderr);
    assert!(partial.stderr.contains("dart") && partial.stderr.contains("no source files"));
    assert!(partial.stderr.contains("kotlin does not support tangle"));
    assert!(
        serde_json::from_str::<Value>(&partial.stdout).unwrap()["ok"]
            .as_bool()
            .unwrap()
    );
    let empty = run_without_path(&root, &["--lang=kt,dart", "--rule=tangle", "--json"]);
    assert_eq!(empty.code, Some(2));
    assert!(empty.stdout.is_empty());

    // A comparison should reject the same invalid selection before invoking Git.
    let compared = run_without_path(
        &root,
        &["--lang=kt,dart", "--rule=tangle", "--json", "--base=HEAD"],
    );
    assert_eq!(compared.code, empty.code);
    assert_eq!(compared.stderr, empty.stderr);
    assert!(compared.stdout.is_empty());
}

#[test]
fn compile_database_paths_follow_long_and_cyclic_header_chains() {
    let root = repository(
        "long-includes",
        &[
            (
                "compile_commands.json",
                r#"[{"directory":"/repo/build","file":"/repo/main.c","arguments":["cc","-I../inc","-c","/repo/main.c"]}]"#,
            ),
            ("main.c", "#include <h0.h>\nint main(void) {return 0;}\n"),
        ],
    );
    for n in 0..40 {
        write(
            &root,
            &format!("inc/h{n}.h"),
            &format!("#include <h{}.h>\n", (n + 1) % 40),
        );
    }
    let files = run_without_path(&root, &["--lang=c", "--list-files"]);
    assert_eq!(files.code, Some(0), "{}", files.stderr);
    assert_eq!(files.stdout.lines().count(), 41);
    assert_eq!(scan(&root, "c", "module-cycle", 0)["count"], 0);
}

#[test]
fn cmake_build_interface_resolves_local_headers_without_install_or_conditional_directories() {
    let root = repository(
        "cmake-interfaces",
        &[
            (
                "CMakeLists.txt",
                r#"project(example)
target_include_directories(app PUBLIC
  $<BUILD_INTERFACE:${PROJECT_SOURCE_DIR}/include>
  "$<INSTALL_INTERFACE:installed>"
  $<BUILD_INTERFACE:$<IF:$<CONFIG:Debug>,dev,release>>)
"#,
            ),
            (
                "app.cpp",
                "#include <api.h>\n#include <deployment.h>\n#include <variant.h>\n",
            ),
            ("include/api.h", "int api();\n"),
            ("installed/deployment.h", "int deployed();\n"),
            ("dev/variant.h", "int debug();\n"),
            ("release/variant.h", "int optimised();\n"),
        ],
    );
    let files = run_without_path(&root, &["--lang=cpp", "--list-files"]);
    assert_eq!(files.code, Some(0), "{}", files.stderr);
    assert_eq!(files.stdout, "app.cpp\ninclude/api.h\n");
}

#[test]
fn a_partial_native_scan_keeps_the_other_languages_header_exception() {
    for (owner, other) in [("cpp", "c"), ("c", "cpp")] {
        let header =
            "static int f(int a,int b,int c,int d,int e,int g,int h,int i) { return a; }\n";
        let root = repository(
            &format!("header-allow-{owner}"),
            &[
                ("src/flags.h", header),
                (&format!("src/main.{owner}"), "#include \"flags.h\"\n"),
                (
                    &format!("src/other.{other}"),
                    "int other(void) { return 1; }\n",
                ),
            ],
        );
        let update = |lang: &str| {
            let output = run_without_path(&root, &["--lang", lang, "--update-allow", ".allow"]);
            assert_eq!(output.code, Some(0), "{lang}: {}", output.stderr);
            std::fs::read_to_string(root.join(".allow")).unwrap()
        };
        let original = update(owner);
        assert!(
            original.contains("boolean-trap @native/src::flags.h::f"),
            "{original}"
        );
        assert_eq!(update(other), original, "{other} did not inspect flags.h");
        write(&root, "src/flags.h", "static int f(int a) { return a; }\n");
        assert!(!update("c,cpp").contains("boolean-trap"));
    }
}

#[test]
fn a_partial_scan_preserves_shared_directories_and_native_cycle_keys() {
    let root = repository(
        "partial-allow",
        &[
            ("pyproject.toml", "[project]\nname='demo'\n"),
            ("shared/script.py", "x=1\n"),
            ("shared/api.c", "void f(void) {}\n"),
            ("a/api.c", "void a(void) {}\n"),
            ("b/api.c", "void b(void) {}\n"),
            ("a/api.cpp", "void other_a() {}\n"),
            ("b/api.cpp", "void other_b() {}\n"),
            ("a/test.h", "void missing(void);\n"),
            ("shared/X.kt", "fun x() = 1\n"),
            ("shared/other.dart", "int y = 0;\n"),
        ],
    );
    let original = "# other language issues\nwide-directory shared/\nmodule-cycle @native/a -> @native/b\nmodule-cycle @native/b -> @native/a\n";
    write(&root, ".allow", original);
    for languages in ["", "c", "cpp", "kt", "dart", "python"] {
        let mut args = vec!["--update-allow", ".allow"];
        if !languages.is_empty() {
            args.extend(["--lang", languages]);
        }
        let update = run_without_path(&root, &args);
        assert_eq!(update.code, Some(0), "{languages}: {}", update.stderr);
        assert_eq!(
            std::fs::read_to_string(root.join(".allow")).unwrap(),
            original,
            "{languages}"
        );
    }
    let update = run_without_path(
        &root,
        &[
            "--lang",
            "kotlin,c,cpp,dart,python",
            "--update-allow",
            ".allow",
        ],
    );
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let after = std::fs::read_to_string(root.join(".allow")).unwrap();
    assert!(
        !after.contains("wide-directory") && !after.contains("module-cycle"),
        "{after}"
    );
}
