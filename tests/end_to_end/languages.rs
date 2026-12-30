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
