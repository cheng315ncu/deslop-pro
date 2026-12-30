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
