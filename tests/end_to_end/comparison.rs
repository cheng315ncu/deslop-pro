/// A workspace in a Git repository of its own, whose first commit is what
/// `files` say. What a test writes later is the change.
fn repository(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let workspace = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace).unwrap();
    }
    for (path, text) in files {
        write(&workspace, path, text);
    }
    commit_base(&workspace);
    workspace
}

fn commit_base(workspace: &Path) {
    git(workspace, &["init", "-q", "-b", "main"]);
    git(workspace, &["add", "-A"]);
    git(workspace, &["commit", "-q", "-m", "base"]);
}

/// Git with nothing of the user's configuration, and commits that come out the
/// same wherever they are made.
fn git(workspace: &Path, arguments: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(arguments)
        .current_dir(workspace)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "deslop")
        .env("GIT_AUTHOR_EMAIL", "deslop@example.com")
        .env("GIT_COMMITTER_NAME", "deslop")
        .env("GIT_COMMITTER_EMAIL", "deslop@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .status()
        .unwrap();
    assert!(done.success(), "git {arguments:?}");
}

/// What `deslop --base main` says of the change in `workspace`.
fn compared(workspace: &Path, arguments: &[&str]) -> serde_json::Value {
    let mut all = vec!["--base", "main", "--json"];
    all.extend(arguments);
    let result = run(workspace, &all);
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let clean = value["count"] == 0;
    assert_eq!(result.code, Some(if clean { 0 } else { 1 }));
    value
}

/// `lint file:line` of each of `diagnostics`.
fn places(diagnostics: &serde_json::Value) -> Vec<String> {
    diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let (lint, file) = (d["lint"].as_str().unwrap(), d["file"].as_str().unwrap());
            format!("{lint} {file}:{}", d["line"])
        })
        .collect()
}

const PACKAGE: (&str, &str) = ("package.json", "{ \"name\": \"app\" }\n");

/// A function that discards the error of each of `calls`.
fn discarding(name: &str, calls: &[&str]) -> String {
    let discards: String = calls
        .iter()
        .map(|call| format!("    let _ = \"1\".parse::<{call}>();\n"))
        .collect();
    format!("pub fn {name}() {{\n{discards}}}\n")
}

const CARGO: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
);

/// `a -> b -> c -> a`, one module each.
fn ring() -> Vec<(&'static str, &'static str)> {
    vec![
        PACKAGE,
        (
            "src/a/a.ts",
            "import { b } from \"../b/b\";\nexport function a(n: number): number {\n  return n > 0 ? b(n - 1) : 0;\n}\n",
        ),
        (
            "src/b/b.ts",
            "import { c } from \"../c/c\";\nexport function b(n: number): number {\n  return n > 0 ? c(n - 1) : 1;\n}\n",
        ),
        (
            "src/c/c.ts",
            "import { a } from \"../a/a\";\nexport function c(n: number): number {\n  return n > 0 ? a(n - 1) : 2;\n}\n",
        ),
    ]
}

/// `b` also uses `a`: a new edge in the old ring.
fn add_edge(workspace: &Path) {
    write(
        workspace,
        "src/b/b.ts",
        "import { a } from \"../a/a\";\nimport { c } from \"../c/c\";\nexport function b(n: number): number {\n  return n > 0 ? c(n - 1) : 1;\n}\nexport function again(n: number): number {\n  return a(n) * 2;\n}\n",
    );
}

#[test]
fn the_example_reports_one_new_finding_in_the_file_that_changed() {
    let fixture = Path::new("new_module_cycle");
    let test = workspace(
        fixture.join("base").to_str().unwrap(),
        None,
        "new-module-cycle",
    );
    commit_base(&test);
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    copy_directory(&tests.join(fixture).join("head"), &test);
    for (flag, name) in [
        (None, "report.txt"),
        (Some("--json"), "report.json"),
        (Some("--sarif"), "report.sarif"),
    ] {
        let mut arguments = vec!["--base", "main"];
        arguments.extend(flag);
        let result = run(&test, &arguments);
        assert_eq!(result.code, Some(1));
        let expected = tests.join(fixture).join("expected").join(name);
        // `UPDATE_EXPECTED=1 cargo test` writes the files; review the diff.
        if std::env::var_os("UPDATE_EXPECTED").is_some() {
            let text = result.stdout.replace(env!("CARGO_PKG_VERSION"), "<version>");
            std::fs::write(&expected, text).unwrap();
        }
        let expected = std::fs::read_to_string(&expected).unwrap();
        let expected = expected.replace("<version>", env!("CARGO_PKG_VERSION"));
        assert_eq!(result.stdout, expected, "{name}");
    }
}

#[test]
fn an_edge_added_to_an_old_cycle_is_new_and_the_cycle_is_not() {
    let workspace = repository("base-cycle-edge", &ring());
    let value = compared(&workspace, &[]);
    assert_eq!(value["count"], 0);
    assert_eq!(value["comparison"]["existing"].as_array().unwrap().len(), 2);

    add_edge(&workspace);
    let value = compared(&workspace, &["--rule", "module-cycle"]);
    assert_eq!(
        places(&value["diagnostics"]),
        ["module-cycle src/b/b.ts:7"]
    );
    let edges = value["diagnostics"][0]["edges"].as_array().unwrap();
    let new: Vec<_> = edges.iter().filter(|edge| edge["new"] == true).collect();
    assert_eq!(edges.len(), 4);
    assert_eq!(new.len(), 1);
    assert_eq!((&new[0]["from"], &new[0]["to"]), (&"app/src/b".into(), &"app/src/a".into()));
}

#[test]
fn an_edge_added_to_an_allowed_cycle_is_reported() {
    let workspace = repository("allow-cycle-edge", &ring());
    let allow = workspace.join(".deslop.allow");
    let arguments = ["--allow", ".deslop.allow", "--rule", "module-cycle"];
    let update = ["--update-allow", ".deslop.allow", "--rule", "module-cycle"];
    assert_eq!(run(&workspace, &update).code, Some(0));
    assert_eq!(run(&workspace, &arguments).code, Some(0));

    add_edge(&workspace);
    let result = run(&workspace, &arguments);
    assert_eq!(result.code, Some(1));
    assert!(result.stdout.contains("--> src/b/b.ts:7:1"));
    assert!(result.stdout.contains("does not list 1 of the 4 edges: `b` → `a`"));

    // An entry from before, for all the cycle's members, is about the cycle as
    // it was: against a base it does not cover the new edge.
    let members = "module-cycle app/src/a,app/src/b,app/src/c\n";
    std::fs::write(&allow, members).unwrap();
    assert_eq!(run(&workspace, &arguments).code, Some(0));
    write(&workspace, "src/b/b.ts", ring()[2].1);
    git(&workspace, &["add", "-A"]);
    git(&workspace, &["commit", "-q", "-m", "allow"]);
    add_edge(&workspace);
    let value = compared(&workspace, &arguments);
    assert_eq!(value["count"], 1);
    assert_eq!(value["comparison"]["new_exceptions"], serde_json::json!([]));
}

#[test]
fn a_finding_added_above_an_old_one_is_the_one_reported() {
    let workspace = repository(
        "base-ordinal",
        &[CARGO, ("src/lib.rs", &discarding("load", &["u8"]))],
    );
    write(&workspace, "src/lib.rs", &discarding("load", &["u16", "u8"]));
    let value = compared(&workspace, &[]);
    assert_eq!(places(&value["diagnostics"]), ["swallowed-error src/lib.rs:2"]);
    assert_eq!(
        places(&value["comparison"]["existing"]),
        ["swallowed-error src/lib.rs:3"]
    );

    // The same line twice is still one more finding.
    write(&workspace, "src/lib.rs", &discarding("load", &["u8", "u8"]));
    assert_eq!(compared(&workspace, &[])["count"], 1);
    // Fixing one and adding another elsewhere in the function is not a trade.
    let traded = "pub fn load() {\n    let n: u8 = 1;\n    println!(\"{n}\");\n    \
                  let _ = \"1\".parse::<u16>();\n}\n";
    let before = "pub fn load() {\n    let _ = \"1\".parse::<u8>();\n    let n: u8 = 1;\n    \
                  println!(\"{n}\");\n}\n";
    let workspace = repository("base-traded", &[CARGO, ("src/lib.rs", before)]);
    write(&workspace, "src/lib.rs", traded);
    let value = compared(&workspace, &[]);
    assert_eq!(value["count"], 1);
    assert_eq!(value["comparison"]["resolved"].as_array().unwrap().len(), 1);
}

#[test]
fn moved_and_renamed_code_brings_no_new_findings() {
    let trap = "pub fn export(a: bool, b: bool, c: bool) -> bool {\n    a && b && c\n}\n";
    let lib = format!("pub mod one;\npub mod two;\n{}", discarding("stay", &["u8"]));
    let one = format!("{trap}{}", discarding("load", &["u8", "u16"]));
    let two = "pub fn other() -> u32 {\n    7\n}\n";
    let files = [
        CARGO,
        ("src/lib.rs", lib.as_str()),
        ("src/one.rs", one.as_str()),
        ("src/two.rs", two),
    ];
    let check = |name: &str, new: usize, change: &dyn Fn(&Path)| {
        let workspace = repository(&format!("base-moved-{name}"), &files);
        change(&workspace);
        let value = compared(&workspace, &[]);
        assert_eq!(value["count"], new, "{name}");
        assert_eq!(value["comparison"]["resolved"], serde_json::json!([]), "{name}");
        let existing = value["comparison"]["existing"].as_array().unwrap();
        assert_eq!(existing.len(), 4, "{name}");
    };
    check("function", 0, &|workspace| {
        write(workspace, "src/one.rs", "pub fn left() -> u32 {\n    1\n}\n");
        write(workspace, "src/two.rs", &format!("{two}{one}"));
    });
    check("visibility", 0, &|workspace| {
        write(workspace, "src/one.rs", "pub fn left() -> u32 {\n    1\n}\n");
        let hidden = one.replace("pub fn", "pub(crate) fn");
        write(workspace, "src/two.rs", &format!("{two}{hidden}"));
    });
    check("copy", 3, &|workspace| {
        write(workspace, "src/two.rs", &format!("{two}{one}"));
    });
    check("file", 0, &|workspace| {
        std::fs::remove_file(workspace.join("src/one.rs")).unwrap();
        write(workspace, "src/first.rs", &format!("// Moved.\n{one}"));
        write(workspace, "src/lib.rs", &lib.replace("mod one", "mod first"));
    });
    check("rename", 0, &|workspace| {
        let renamed = one.replace("export", "publish").replace("load", "read");
        write(workspace, "src/one.rs", &renamed);
    });
    check("lines", 0, &|workspace| {
        write(workspace, "src/one.rs", &format!("{two}\n\n{one}"));
    });
    check("package", 0, &|workspace| {
        write(workspace, "Cargo.toml", &CARGO.1.replace("app", "service"));
    });
    check("edit", 0, &|workspace| {
        write(workspace, "src/one.rs", &one.replace("u16", "i64"));
    });
}

#[test]
fn an_overload_added_above_another_is_the_new_one() {
    let class = |methods: &str| {
        format!(
            "class Store:\n{methods}    def save(self, a: bool, b: bool, c: bool):\n        return a and b and c\n"
        )
    };
    let project = ("pyproject.toml", "[project]\nname = \"shop\"\n");
    let init = ("shop/__init__.py", "");
    let store = class("");
    let workspace = repository(
        "base-overload",
        &[project, init, ("shop/store.py", &store)],
    );
    let added = "    def save(self, x: bool, y: bool, z: bool, w: bool):\n        return x or y or z or w\n";
    write(&workspace, "shop/store.py", &class(added));
    let value = compared(&workspace, &["--rule", "boolean-trap"]);
    assert_eq!(places(&value["diagnostics"]), ["boolean-trap shop/store.py:2"]);
}

#[test]
fn a_renamed_directory_keeps_its_cycle_and_its_old_edges() {
    let workspace = repository("base-renamed-directory", &ring());
    std::fs::rename(workspace.join("src/c"), workspace.join("src/core")).unwrap();
    let b = ring()[2].1.replace("../c/c", "../core/c");
    write(&workspace, "src/b/b.ts", &b);
    let value = compared(&workspace, &[]);
    assert_eq!(value["count"], 0);
    assert_eq!(value["comparison"]["resolved"], serde_json::json!([]));
}

#[test]
fn an_exception_in_the_change_is_shown_with_its_reason_and_does_not_fail() {
    let workspace = repository("base-exception", &ring());
    add_edge(&workspace);
    let allow = "# owner: core. b polls a until the event bus lands.\n\
                 module-cycle app/src/b -> app/src/a\n\
                 tangle app/src/b/b/again -> app/src/a/a/a\n";
    write(&workspace, ".deslop.allow", allow);
    let arguments = ["--allow", ".deslop.allow", "--rule", "module-cycle"];
    let value = compared(&workspace, &arguments);
    assert_eq!(value["count"], 0);
    assert_eq!(
        places(&value["comparison"]["excepted"]),
        ["module-cycle src/b/b.ts:7"]
    );
    let first = &value["comparison"]["new_exceptions"][0];
    assert_eq!(first["reason"], "owner: core. b polls a until the event bus lands.");
    let result = run(&workspace, &[&["--base", "main"][..], &arguments].concat());
    assert!(result.stdout.contains(
        "new exception: module-cycle app/src/b -> app/src/a  (owner: core. b polls a until"
    ));
    assert!(result.stdout.contains("deslop: ok, 1 excepted since "));
}

/// A change that mixes one new violation and one new edge with old ones.
#[test]
fn only_the_new_violation_and_the_new_edge_of_a_mixed_change_fail() {
    let trap = |name: &str| {
        format!("export function {name}(a: boolean, b: boolean, c: boolean): boolean {{\n  return a && b && c;\n}}\n")
    };
    let mut files = ring();
    let (kept, fixed, moved) = (trap("kept"), trap("fixed"), trap("moved"));
    files.push(("src/old/kept.ts", &kept));
    files.push(("src/old/fixed.ts", &fixed));
    let from = format!("export function stays(): number {{\n  return 1;\n}}\n{moved}");
    files.push(("src/old/from.ts", &from));
    files.push(("src/new/to.ts", "export function here(): number {\n  return 2;\n}\n"));
    files.push((".deslop.allow", "# owner: web\nboolean-trap app/src/old/kept::kept\n"));
    let workspace = repository("base-replay", &files);

    add_edge(&workspace);
    write(
        &workspace,
        "src/old/fixed.ts",
        "export function fixed(options: { a: boolean }): boolean {\n  return options.a;\n}\n",
    );
    write(&workspace, "src/old/from.ts", "export function stays(): number {\n  return 1;\n}\n");
    let to = format!("export function here(): number {{\n  return 2;\n}}\n{moved}");
    write(&workspace, "src/new/to.ts", &to);
    write(&workspace, "src/new/added.ts", &trap("added"));
    write(&workspace, "src/new/meant.ts", &trap("meant"));
    let meant = run(&workspace, &["--rule", "boolean-trap", "--json"]).stdout;
    let meant: serde_json::Value = serde_json::from_str(&meant).unwrap();
    let key = meant["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|d| d["key"].as_str().filter(|key| key.ends_with("meant")))
        .unwrap();
    let allow = format!(
        "# owner: web\nboolean-trap app/src/old/kept::kept\n# owner: api. Mirrors the wire flags.\nboolean-trap {key}\n"
    );
    write(&workspace, ".deslop.allow", &allow);

    let arguments = ["--allow", ".deslop.allow", "--rule", "boolean-trap,module-cycle"];
    let value = compared(&workspace, &arguments);
    assert_eq!(
        places(&value["diagnostics"]),
        ["module-cycle src/b/b.ts:7", "boolean-trap src/new/added.ts:1"]
    );
    let comparison = &value["comparison"];
    let resolved = places(&comparison["resolved"]);
    assert_eq!(resolved, ["boolean-trap src/old/fixed.ts:1"]);
    assert_eq!(
        places(&comparison["existing"]),
        ["boolean-trap src/new/to.ts:4", "boolean-trap src/old/kept.ts:1"]
    );
    assert_eq!(places(&comparison["excepted"]), ["boolean-trap src/new/meant.ts:1"]);
    assert_eq!(
        comparison["new_exceptions"],
        serde_json::json!([{
            "lint": "boolean-trap",
            "key": key,
            "reason": "owner: api. Mirrors the wire flags.",
        }])
    );
}

#[test]
fn a_new_copy_of_an_old_clone_is_reported_where_it_was_written() {
    let clone = |name: &str| {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/structural_clone/src/arrivals.rs"),
        )
        .map(|text| text.replace("credit", name))
        .unwrap()
    };
    let (z, y) = (clone("zeta"), clone("yard"));
    let lib = "pub mod y;\npub mod z;\n";
    let workspace = repository(
        "base-clone",
        &[CARGO, ("src/lib.rs", lib), ("src/y.rs", &y), ("src/z.rs", &z)],
    );
    let rule = ["--rule", "structural-clone"];
    let before = compared(&workspace, &rule);
    let known = before["comparison"]["existing"].as_array().unwrap().len();
    assert!(known > 0);
    write(&workspace, "src/zz.rs", &clone("third"));
    write(&workspace, "src/lib.rs", &format!("{lib}pub mod zz;\n"));
    let value = compared(&workspace, &rule);
    assert_eq!(value["count"], known);
    assert_eq!(value["diagnostics"][0]["file"], "src/zz.rs");
    // Removing a copy again leaves the old clone.
    write(&workspace, "src/lib.rs", lib);
    std::fs::remove_file(workspace.join("src/zz.rs")).unwrap();
    assert_eq!(compared(&workspace, &rule)["count"], 0);
}

#[test]
fn the_base_is_where_the_branch_started_and_the_repository_is_left_alone() {
    let load = discarding("load", &["u8"]);
    let workspace = repository("base-merge", &[CARGO, ("src/lib.rs", &load)]);
    git(&workspace, &["checkout", "-q", "-b", "topic"]);
    git(&workspace, &["checkout", "-q", "main"]);
    // Fixed on main after the branch started: the branch did not add it.
    write(&workspace, "src/lib.rs", "pub fn load() {}\n");
    git(&workspace, &["commit", "-q", "-a", "-m", "fix"]);
    git(&workspace, &["checkout", "-q", "topic"]);
    let value = compared(&workspace, &[]);
    assert_eq!(value["count"], 0);
    assert_eq!(value["comparison"]["existing"].as_array().unwrap().len(), 1);
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&workspace)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(status.stdout).unwrap(), "");

    let missing = run(&workspace, &["--base", "no-such-branch"]);
    assert_eq!(missing.code, Some(2));
    assert!(missing.stderr.contains("not a commit"));
    let option = run(&workspace, &["--base=--output=x"]);
    assert_eq!(option.code, Some(2));
}

#[test]
fn a_partial_clone_gets_the_files_of_the_base_it_lacks() {
    let origin = repository(
        "base-partial-origin",
        &[CARGO, ("src/lib.rs", &discarding("load", &["u8"]))],
    );
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(&origin, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    write(&origin, "src/lib.rs", &discarding("load", &["u16", "u8"]));
    git(&origin, &["commit", "-q", "-a", "-m", "change"]);
    let clone = origin.with_file_name("base-partial-clone");
    if clone.exists() {
        std::fs::remove_dir_all(&clone).unwrap();
    }
    let from = format!("file://{}", origin.display());
    let to = clone.to_str().unwrap();
    git(&origin, &["clone", "-q", "--filter=blob:none", &from, to]);
    let result = run(&clone, &["--base", "HEAD~1", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(places(&value["diagnostics"]), ["swallowed-error src/lib.rs:2"]);
}

#[test]
fn a_workspace_new_to_the_repository_has_only_new_findings() {
    let workspace = repository("base-new-workspace", &[("README.md", "nothing yet\n")]);
    let load = discarding("load", &["u8"]);
    for (path, text) in [CARGO, ("src/lib.rs", load.as_str())] {
        write(&workspace.join("service"), path, text);
    }
    assert_eq!(compared(&workspace.join("service"), &[])["count"], 1);
}

#[test]
fn ignored_files_that_git_tracks_are_ignored_on_both_sides() {
    let workspace = repository(
        "base-ignored",
        &[
            PACKAGE,
            ("src/a.js", "export function a() {\n  return 1;\n}\n"),
            ("gen/b.js", "export function b() {\n  try {\n    a();\n  } catch (error) {}\n}\n"),
        ],
    );
    write(&workspace, ".gitignore", "gen/\n");
    git(&workspace, &["add", "-A"]);
    git(&workspace, &["commit", "-q", "-m", "ignore"]);
    let value = compared(&workspace, &[]);
    assert_eq!(value["count"], 0);
    assert_eq!(value["comparison"]["resolved"], serde_json::json!([]));
}

#[cfg(unix)]
#[test]
fn linking_dependencies_does_not_follow_a_base_directory_symlink() {
    let workspace = repository(
        "base-directory-link",
        &[("package.json", r#"{"name":"app"}"#), ("index.ts", "export const x = 1;")],
    );
    let original = workspace.join("original");
    std::fs::create_dir(&original).unwrap();
    let src = workspace.join("src");
    std::os::unix::fs::symlink(&original, &src).unwrap();
    git(&workspace, &["add", "src"]);
    git(&workspace, &["commit", "-q", "-m", "link"]);
    std::fs::remove_file(&src).unwrap();
    write(&workspace, "src/item.ts", "export const item = 2;");
    std::fs::create_dir(src.join("node_modules")).unwrap();

    compared(&workspace, &[]);
    assert!(!original.join("node_modules").exists());
}

#[cfg(unix)]
#[test]
fn packages_linked_in_node_modules_import_each_other_on_both_sides() {
    let workspace = repository(
        "base-node-modules",
        &[
            ("package.json", "{ \"name\": \"root\", \"workspaces\": [\"packages/*\"] }\n"),
            (".gitignore", "node_modules\n"),
            ("packages/one/package.json", "{ \"name\": \"@app/one\", \"main\": \"index.ts\" }\n"),
            (
                "packages/one/index.ts",
                "import { Two } from \"@app/two\";\nexport class One {\n  peer?: Two;\n}\n",
            ),
            ("packages/two/package.json", "{ \"name\": \"@app/two\", \"main\": \"index.ts\" }\n"),
            (
                "packages/two/index.ts",
                "import { One } from \"@app/one\";\nexport class Two {\n  peer?: One;\n}\n",
            ),
        ],
    );
    let scope = workspace.join("node_modules/@app");
    std::fs::create_dir_all(&scope).unwrap();
    for name in ["one", "two"] {
        let package = workspace.join("packages").join(name);
        std::os::unix::fs::symlink(package, scope.join(name)).unwrap();
    }
    let value = compared(&workspace, &["--rule", "tangle"]);
    assert_eq!(value["count"], 0);
    assert_eq!(value["comparison"]["existing"].as_array().unwrap().len(), 1);
}

#[test]
fn a_scoped_run_leaves_entries_outside_its_scope_alone() {
    let (one, two) = (discarding("load", &["u8"]), discarding("save", &["u8"]));
    let files = [
        CARGO,
        ("src/lib.rs", "pub mod one;\npub mod two;\n"),
        ("src/one.rs", &one),
        ("src/two.rs", &two),
    ];
    let workspace = repository("allow-scope", &files);
    let allow = workspace.join(".deslop.allow");
    let read = || std::fs::read_to_string(&allow).unwrap();
    assert_eq!(run(&workspace, &["--update-allow", ".deslop.allow"]).code, Some(0));
    let two_entry = read().lines().last().unwrap().to_owned();
    assert!(two_entry.contains("src/two.rs"));
    std::fs::write(&allow, read().replace(&two_entry, &format!("# team two: later\n{two_entry}")))
        .unwrap();
    let before = read();

    // The check does not call the other module's entry fixed.
    let check = run(&workspace, &["app::one", "--allow", ".deslop.allow", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&check.stdout).unwrap();
    assert_eq!((check.code, &value["fixed_allowed"]), (Some(0), &0.into()));
    // The update does not touch it.
    let update = ["app::one", "--update-allow", ".deslop.allow"];
    assert_eq!(run(&workspace, &update).code, Some(0));
    assert_eq!(read(), before);
    // Nor does one of another rule or language.
    for other in [["--rule", "tangle"], ["--lang", "rust"]] {
        let update = [&other[..], &["--update-allow", ".deslop.allow"]].concat();
        assert_eq!(run(&workspace, &update).code, Some(0));
        assert_eq!(read(), before, "{other:?}");
    }

    // Once fixed, the scoped run tidies its own entry only.
    write(&workspace, "src/one.rs", "pub fn load() {}\n");
    let check = run(&workspace, &["app::one", "--allow", ".deslop.allow"]);
    assert!(check.stdout.contains("1 allowed entry"));
    assert_eq!(run(&workspace, &update).code, Some(0));
    assert!(!read().contains("src/one.rs"));
    assert!(read().ends_with(&format!("# team two: later\n{two_entry}\n")));

    // Another module's entry stays even when its finding is gone.
    write(&workspace, "src/two.rs", "pub fn save() {}\n");
    assert_eq!(run(&workspace, &update).code, Some(0));
    assert!(read().contains(&two_entry));
}

#[test]
fn a_rule_runs_alone() {
    let workspace = repository("rule", &ring());
    let one = configured_keys(&workspace, &["--rule", "module-cycle"]);
    assert_eq!(one, ["module-cycle app/src/a,app/src/b,app/src/c"]);
    assert!(configured_keys(&workspace, &[]).len() > 1);
    assert_eq!(run(&workspace, &["--rule", "feature-envy"]).code, Some(0));
}

#[test]
fn sarif_fingerprints_do_not_change_with_the_lines_above() {
    let fingerprints = |workspace: &Path| -> Vec<String> {
        let result = run(workspace, &["--sarif"]);
        let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        value["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let hash = &r["partialFingerprints"]["primaryLocationLineHash"];
                hash.as_str().unwrap().to_owned()
            })
            .collect()
    };
    let workspace = repository(
        "sarif-fingerprints",
        &[CARGO, ("src/lib.rs", &discarding("load", &["u8", "u8"]))],
    );
    let before = fingerprints(&workspace);
    assert_eq!(before.len(), 2);
    assert_ne!(before[0], before[1]);
    write(&workspace, "src/lib.rs", &discarding("load", &["u16", "u8", "u8"]));
    let after = fingerprints(&workspace);
    assert_eq!(after.len(), 3);
    assert!(before.iter().all(|hash| after.contains(hash)));
}
