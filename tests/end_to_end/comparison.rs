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

    // An entry from before, for all the cycle's members, still covers it.
    let members = "module-cycle app/src/a,app/src/b,app/src/c\n";
    std::fs::write(&allow, members).unwrap();
    assert_eq!(run(&workspace, &arguments).code, Some(0));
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
