#[test]
fn boolean_trap_tracks_the_signature_in_scope_and_keeps_the_key_after_unrelated_edits() {
    let base = workspace("boolean_trap", None, "boolean-trap");
    let scope = "boolean_test::nested";
    let key = "boolean_test::nested::configure";
    let report = run_without_path(&base, &["--json", scope]);
    assert_eq!(report.code, Some(1));
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(json["count"], 1);
    let diagnostic = &json["diagnostics"][0];
    assert_eq!(diagnostic["lint"], "boolean-trap");
    assert_eq!(diagnostic["key"], key);
    assert_eq!(diagnostic["file"], "src/lib.rs");
    assert_eq!(diagnostic["line"], 2);
    assert_eq!(diagnostic["notes"][0], "arity=3");

    let sarif = run(&base, &["--sarif", scope]);
    let json: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "boolean-trap");

    let allow = base.join("allow");
    assert_eq!(
        run(&base, &["--update-allow", allow.to_str().unwrap()]).code,
        Some(0)
    );
    let unrelated = workspace("boolean_trap", Some("unrelated"), "boolean-trap-unrelated");
    let allowed = run(&unrelated, &["--json", "--allow", allow.to_str().unwrap()]);
    assert_eq!(allowed.code, Some(0));
    let json: serde_json::Value = serde_json::from_str(&allowed.stdout).unwrap();
    assert_eq!(json["fixed_allowed"], 0);

    let fixed = workspace("boolean_trap", Some("fixed"), "boolean-trap-fixed");
    let fixed = run(&fixed, &["--json", "--allow", allow.to_str().unwrap()]);
    assert_eq!(fixed.code, Some(0));
    let json: serde_json::Value = serde_json::from_str(&fixed.stdout).unwrap();
    assert_eq!(json["fixed_allowed"], 1);
}

/// The boolean-trap diagnostics of a `--json` run in `workspace`.
fn boolean_traps(workspace: &Path, arguments: &[&str]) -> (Option<i32>, Vec<serde_json::Value>) {
    let mut arguments = arguments.to_vec();
    arguments.push("--json");
    let report = run_without_path(workspace, &arguments);
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    let diagnostics = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["lint"] == "boolean-trap")
        .cloned()
        .collect();
    (report.code, diagnostics)
}

#[test]
fn a_new_boolean_trap_with_the_name_of_an_allowed_one_still_fails() {
    let cases = [
        ("boolean_trap_keys", "trait_default"),
        ("boolean_trap_typescript", "second_object"),
    ];
    let mut outcomes = Vec::new();
    for (family, variant) in cases {
        let base = workspace(family, None, &format!("{family}-allowed"));
        let allow = base.join("allow");
        assert_eq!(
            run(&base, &["--update-allow", allow.to_str().unwrap()]).code,
            Some(0)
        );
        let added = workspace(family, Some(variant), &format!("{family}-{variant}"));
        let (code, diagnostics) = boolean_traps(&added, &["--allow", allow.to_str().unwrap()]);
        outcomes.push((family, variant, code, diagnostics.len()));
    }
    // Each variant adds one signature whose name an allowed one already has.
    let expected: Vec<_> = cases
        .iter()
        .map(|&(family, variant)| (family, variant, Some(1), 1))
        .collect();
    assert_eq!(
        outcomes, expected,
        "an added signature is hidden by an allowed key"
    );
}

#[test]
fn boolean_trap_keys_name_the_enclosing_class_or_object() {
    let base = workspace(
        "boolean_trap_typescript",
        None,
        "boolean-trap-typescript-keys",
    );
    let (code, diagnostics) = boolean_traps(&base, &[]);
    assert_eq!(code, Some(1));
    let mut keys: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic["key"].as_str().unwrap())
        .collect();
    let lines: Vec<u64> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic["line"].as_u64().unwrap())
        .collect();
    assert!(lines.contains(&1) && lines.contains(&6) && lines.contains(&12));
    keys.sort();
    let all = keys.len();
    keys.dedup();
    assert_eq!(
        keys.len(),
        all,
        "the free function and the methods share a key"
    );
}

#[test]
fn a_typescript_class_field_arrow_function_with_three_flags_is_reported() {
    let base = workspace(
        "boolean_trap_typescript",
        None,
        "boolean-trap-typescript-field",
    );
    let (_, diagnostics) = boolean_traps(&base, &[]);
    let fields: Vec<&serde_json::Value> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic["line"] == 18 || diagnostic["line"] == 19)
        .collect();
    assert_eq!(fields.len(), 1, "{diagnostics:?}");
    assert_eq!(fields[0]["line"], 18);
    assert_eq!(fields[0]["file"], "src/flags.ts");
    assert_eq!(fields[0]["notes"][0], "arity=3");
}

#[test]
fn a_trait_method_with_three_flags_is_reported_once_at_its_declaration() {
    let base = workspace("boolean_trap_traits", None, "boolean-trap-traits");
    let (code, diagnostics) = boolean_traps(&base, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["key"], "boolean_traits::Policy::decide");
    assert_eq!(diagnostic["file"], "src/lib.rs");
    assert_eq!(diagnostic["line"], 2);
    assert_eq!(diagnostic["notes"][0], "arity=3");
}

#[test]
fn a_comment_in_a_python_parameter_list_does_not_count_self() {
    let base = workspace("boolean_trap_python", None, "boolean-trap-python");
    let (code, diagnostics) = boolean_traps(&base, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["key"], "app.report::Report::eight");
    assert_eq!(diagnostic["file"], "app/report.py");
    assert_eq!(diagnostic["line"], 7);
    assert_eq!(diagnostic["notes"][0], "arity=8");
}

#[test]
fn clock_and_pass_through_chain_coexist_in_cli_and_sarif() {
    let workspace = workspace("pass_through_chain", None, "clock-and-chain");
    write(
        &workspace,
        "tests/clock.rs",
        "#[test]\nfn waits() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
    );
    let help = run(&workspace, &["--help"]);
    for lint in ["time-in-test", "pass-through-chain"] {
        assert!(help.stdout.contains(lint));
    }

    let result = run(&workspace, &["--sarif"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let rules = json["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    let results = json["runs"][0]["results"].as_array().unwrap();
    for lint in ["time-in-test", "pass-through-chain"] {
        assert!(rules.iter().any(|rule| rule["id"] == lint));
        assert!(results.iter().any(|result| result["ruleId"] == lint));
    }

    let allow = workspace.join("both.allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&workspace, &["--update-allow", allow]).code, Some(0));
    assert_eq!(run(&workspace, &["--allow", allow]).code, Some(0));
}

/// The keys `lint` reports in `workspace`, without the lint's name.
fn lint_keys(workspace: &Path, lint: &str) -> Vec<String> {
    let prefix = format!("{lint} ");
    keys(workspace)
        .into_iter()
        .filter_map(|key| key.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// For each `(family, variant, expected keys)`, the pass-through-chain keys reported.
fn assert_chain_keys(cases: &[(&str, &str, &[&str])]) {
    for &(family, variant, expected) in cases {
        let test = format!("{family}-{variant}");
        let keys = lint_keys(
            &workspace(family, Some(variant), &test),
            "pass-through-chain",
        );
        assert_eq!(keys, expected, "{family}/{variant}");
    }
}

#[test]
fn chains_on_two_generic_impls_get_distinct_stable_keys() {
    let family = "pass_through_chain_rust";
    let both = workspace(family, Some("two_generic_impls"), "ptc-two-generic-impls");
    let first = run_without_path(&both, &["--json"]);
    assert_eq!(first.code, Some(1), "{}", first.stderr);
    for _ in 0..8 {
        let again = run_without_path(&both, &["--json"]);
        assert_eq!(
            again.stdout, first.stdout,
            "the report changed between runs"
        );
    }
    let json: serde_json::Value = serde_json::from_str(&first.stdout).unwrap();
    let keys: std::collections::BTreeSet<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["lint"] == "pass-through-chain")
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys.len(),
        2,
        "each impl's chain needs its own key: {keys:?}"
    );

    // The base has only the `Foo<u8>` chain; allowing it must not allow `Foo<u16>`'s.
    let base = workspace(family, None, "ptc-two-generic-impls-base");
    let allow = base.with_extension("allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&base, &["--update-allow", allow]).code, Some(0));
    let allowed = run(&both, &["--allow", allow]);
    assert_eq!(
        allowed.code,
        Some(1),
        "the new Foo<u16> chain was hidden by the Foo<u8> entry"
    );
}

#[test]
fn a_chain_ending_in_an_abstract_method_is_not_reported() {
    assert_chain_keys(&[
        ("pass_through_chain_rust", "dyn_trait_terminal", &[]),
        ("pass_through_chain_python", "abstract_terminal", &[]),
    ]);
}

#[test]
fn awaited_chains_are_reported_like_plain_ones() {
    assert_chain_keys(&[
        (
            "pass_through_chain_rust",
            "await",
            &["pass_through_chain_rust::quote"],
        ),
        (
            "pass_through_chain_typescript",
            "await",
            &["web/src/main::quote"],
        ),
        ("pass_through_chain_python", "await", &["app.main::quote"]),
    ]);
}

#[test]
fn rust_chains_written_with_return_or_self_paths_are_reported() {
    assert_chain_keys(&[
        (
            "pass_through_chain_rust",
            "return_statement",
            &["pass_through_chain_rust::quote"],
        ),
        (
            "pass_through_chain_rust",
            "self_path",
            &["pass_through_chain_rust::Pricing::quote"],
        ),
    ]);
}

#[test]
fn python_keyword_and_star_argument_forwarders_form_a_chain() {
    assert_chain_keys(&[
        (
            "pass_through_chain_python",
            "keywords",
            &["app.main::quote"],
        ),
        (
            "pass_through_chain_python",
            "star_args",
            &["app.main::quote"],
        ),
    ]);
}

#[test]
fn feature_envy_reports_a_stable_scoped_diagnostic() {
    let fixture = "feature_envy";
    let base = workspace(fixture, None, "feature-envy-base");
    let key = "feature_envy::measure";
    let reported = run_without_path(&base, &[fixture, "--json"]);
    assert_eq!(reported.code, Some(1), "{}", reported.stderr);
    let json: serde_json::Value = serde_json::from_str(&reported.stdout).unwrap();
    assert_eq!(json["count"], 1);
    let finding = &json["diagnostics"][0];
    assert_eq!(finding["lint"], "feature-envy");
    assert_eq!(finding["key"], key);
    assert_eq!(finding["file"], "src/lib.rs");
    assert_eq!(finding["line"], 7);

    let text = run(&base, &[]);
    assert_eq!(text.code, Some(1));
    assert!(text.stdout.contains("feature-envy"));

    let sarif = run(&base, &["--sarif"]);
    let json: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "feature-envy");

    let unrelated = workspace(fixture, Some("unrelated"), "feature-envy-unrelated");
    assert_eq!(keys(&unrelated), [format!("feature-envy {key}")]);

    let fixed = workspace(fixture, Some("fix"), "feature-envy-fix");
    assert!(keys(&fixed).is_empty());
}

#[test]
fn feature_envy_needs_a_cohesive_module_even_when_the_target_is_out_of_scope() {
    let disconnected = workspace("junk_drawer", None, "feature-envy-disconnected-target");
    let connected = workspace(
        "junk_drawer",
        Some("connected"),
        "feature-envy-connected-target",
    );
    let scope = "junk_drawer_fixture::first";
    assert_eq!(
        configured_keys(&connected, &[scope]),
        ["feature-envy junk_drawer_fixture::first::sum"]
    );
    assert!(configured_keys(&disconnected, &[scope]).is_empty());
}

#[test]
fn feature_envy_still_reports_formatting_one_owners_work() {
    let directory = workspace("feature_envy", Some("formatted"), "feature-envy-formatted");
    assert_eq!(keys(&directory), ["feature-envy feature_envy::measure"]);
}

#[test]
fn feature_envy_distinguishes_same_line_work_from_format_inputs() {
    let findings = feature_envy_findings("feature_envy_format_inputs", None);
    let mut keys: Vec<_> = findings
        .iter()
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "example.com/format-inputs::SameLine",
            "format-inputs/web/javascript::sameLine",
            "format-inputs/web/typescript::sameLine",
            "format_inputs::same_line",
            "rendering::same_line",
        ],
    );
}

/// A comment around the returned string and locals that only hold its parts
/// change nothing; a local that also decides something is work.
#[test]
fn feature_envy_reads_formatting_however_it_is_written() {
    let findings = feature_envy_findings("feature_envy_format_inputs", Some("written_around"));
    let mut keys: Vec<_> = findings
        .iter()
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "example.com/format-inputs::Decided",
            "format-inputs/web/javascript::decided",
            "format-inputs/web/typescript::decided",
            "format_inputs::decided",
            "rendering::decided",
        ],
    );
}

#[test]
fn feature_envy_reports_work_in_a_shadowed_rust_format_macro() {
    let findings = feature_envy_findings("feature_envy", Some("shadowed_format"));
    let keys: Vec<_> = findings
        .iter()
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["feature_envy::measure"]);
}

fn feature_envy_findings(fixture: &str, variant: Option<&str>) -> Vec<serde_json::Value> {
    let test = format!("{fixture}-{}", variant.unwrap_or("base"));
    let directory = workspace(fixture, variant, &test);
    let result = run_without_path(&directory, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["lint"] == "feature-envy")
        .cloned()
        .collect()
}

#[test]
fn two_from_impls_of_one_type_get_distinct_stable_keys() {
    let directory = workspace(
        "feature_envy_owners",
        Some("two_from_impls"),
        "feature-envy-two-from-impls",
    );
    let first = run_without_path(&directory, &["--json"]);
    for _ in 0..8 {
        let again = run_without_path(&directory, &["--json"]);
        assert_eq!(
            again.stdout, first.stdout,
            "the report changed between runs"
        );
    }
    let report: serde_json::Value = serde_json::from_str(&first.stdout).unwrap();
    let mut keys: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["lint"] == "feature-envy")
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    let reported = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), reported, "duplicate keys: {keys:?}");
}

#[test]
fn functions_using_their_own_modules_items_are_not_envious() {
    // An enum or struct of the function's own module, and a method calling
    // its own module's helpers, are the function's own business.
    let envious: Vec<_> = ["own_enum", "own_struct", "own_module_helpers"]
        .into_iter()
        .map(|variant| {
            (
                variant,
                feature_envy_findings("feature_envy_owners", Some(variant)),
            )
        })
        .filter(|(_, findings)| !findings.is_empty())
        .collect();
    assert!(envious.is_empty(), "{envious:#?}");
}

#[test]
fn building_a_foreign_struct_literal_is_not_envy_in_rust_or_go() {
    let rust = feature_envy_findings("feature_envy_owners", Some("struct_literal"));
    let go = feature_envy_findings("feature_envy_go_literal", None);
    assert_eq!(rust.len(), go.len(), "rust: {rust:#?}\ngo: {go:#?}");
    assert!(rust.is_empty(), "{rust:#?}");
}

#[test]
fn functions_that_operate_on_their_parameter_are_not_envious() {
    // Conversions, visitors and matches over a foreign enum must name the
    // parameter's members; they cannot live with the parameter's type.
    let mut envious: Vec<_> = ["two_from_impls", "visitor", "foreign_match"]
        .into_iter()
        .map(|variant| {
            (
                variant,
                feature_envy_findings("feature_envy_owners", Some(variant)),
            )
        })
        .collect();
    envious.push((
        "from_dto",
        feature_envy_findings("feature_envy_python", None),
    ));
    envious.retain(|(_, findings)| !findings.is_empty());
    assert!(envious.is_empty(), "{envious:#?}");
}

#[test]
fn typescript_functions_envying_an_interface_or_type_alias_are_reported() {
    let findings = feature_envy_findings("feature_envy_typescript", None);
    let keys: Vec<&str> = findings
        .iter()
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["web/src/app::area", "web/src/app::vol"]);
}

#[test]
fn the_repository_passes_its_own_checks() {
    let result = run_without_path(Path::new(env!("CARGO_MANIFEST_DIR")), &["--json"]);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
}

#[test]
fn a_go_method_naming_its_receiver_type_can_still_envy_another_type() {
    let findings = feature_envy_findings("feature_envy_go_literal", Some("receiver"));
    let keys: Vec<&str> = findings
        .iter()
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["example.com/demo/app::Report::Sum"]);
}

#[test]
fn hollow_test_reports_each_frontend_and_preserves_allow_keys() {
    let family = "hollow_test";
    let base = workspace(family, None, family);
    let result = run_without_path(&base, &["--json"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let findings = report["diagnostics"].as_array().unwrap();
    let expected = [
        ("src/lib.rs", 10, "tests::tautological_total"),
        ("go_case/compute_test.go", 5, "TestIgnoresTotal"),
        (
            "sample_python/test_compute.py",
            7,
            "Cases::test_compares_local_data",
        ),
        ("web/compute.test.ts", 5, "asserts a canned response"),
    ];
    assert_eq!(findings.len(), expected.len(), "{findings:#?}");
    for (file, line, subject) in expected {
        assert!(
            findings.iter().any(|d| d["lint"] == "hollow-test"
                && d["file"] == file
                && d["line"] == line
                && d["key"] == format!("{file}::{subject}")),
            "{findings:#?}"
        );
    }

    let result = run(&base, &["sample_rust"]);
    assert_eq!(result.code, Some(1));
    assert_eq!(result.stdout.matches("error[hollow-test]").count(), 1);

    let result = run(&base, &["--sarif"]);
    assert_eq!(result.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(
        report["runs"][0]["tool"]["driver"]["rules"][10]["id"],
        "hollow-test"
    );
    assert!(
        report["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["ruleId"] == "hollow-test" && d["ruleIndex"] == 10)
    );

    assert_eq!(variant_keys(family, Some("shifted")), keys(&base));
    assert!(variant_keys(family, Some("fixed")).is_empty());
}

fn hollow_keys(variant: &str) -> Vec<String> {
    let test = format!("hollow_test_probes-{variant}");
    let probe = workspace("hollow_test_probes", Some(variant), &test);
    let result = run_without_path(&probe, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["lint"] == "hollow-test")
        .map(|d| d["key"].as_str().unwrap().to_owned())
        .collect()
}

fn hollow_variants(variants: &[&str]) -> Vec<(String, Vec<String>)> {
    variants
        .iter()
        .map(|variant| (variant.to_string(), hollow_keys(variant)))
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

#[test]
fn hollow_test_probe_base_without_tests_is_clean() {
    let base = workspace("hollow_test_probes", None, "hollow_test_probes-base");
    let result = run_without_path(&base, &["--json"]);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
}

#[test]
fn a_chained_expect_matcher_counts_as_an_assertion() {
    assert_eq!(hollow_keys("chained_expect"), Vec::<String>::new());
}

#[test]
fn testify_assertions_count_as_assertions() {
    assert_eq!(hollow_keys("testify"), Vec::<String>::new());
}

#[test]
fn pytest_raises_counts_as_an_expected_error_check() {
    assert_eq!(hollow_keys("pytest_raises"), Vec::<String>::new());
}

#[test]
fn a_helper_asserting_on_its_parameter_verifies_the_production_value() {
    let hollow = hollow_variants(&[
        "rust_local_helper",
        "rust_common_helper",
        "go_helper",
        "python_local_helper",
        "python_imported_helper",
    ]);
    assert!(hollow.is_empty(), "{hollow:#?}");
}

#[test]
fn a_django_test_client_response_is_production_behavior() {
    assert_eq!(hollow_keys("django_client"), Vec::<String>::new());
}

#[test]
fn a_patched_mock_parameter_is_verified_after_production_code_uses_it() {
    assert_eq!(hollow_keys("patched_mock"), Vec::<String>::new());
}

#[test]
fn snapshot_and_property_assertion_macros_count_as_assertions() {
    assert_eq!(hollow_keys("assertion_macros"), Vec::<String>::new());
}

#[test]
fn a_go_failure_guarded_by_switch_or_early_return_counts_as_an_assertion() {
    assert_eq!(hollow_keys("go_control_flow"), Vec::<String>::new());
}

#[test]
fn a_directly_invoked_vi_fn_mock_is_hollow() {
    assert_eq!(
        hollow_keys("direct_mock"),
        ["web/mock.test.ts::direct mock invoke"]
    );
}

#[test]
fn tests_registered_by_each_concurrent_rstest_or_camel_case_are_checked() {
    let variants = [
        "test_each",
        "it_concurrent",
        "rstest",
        "unittest_camel_case",
    ];
    let missed: Vec<&str> = variants
        .into_iter()
        .filter(|variant| hollow_keys(variant).len() != 1)
        .collect();
    assert!(missed.is_empty(), "no hollow test found in {missed:?}");
}

#[test]
fn a_hollow_test_keeps_its_key_when_its_module_moves() {
    let keys_by_module = |variant: &str| {
        let test = format!("hollow_test_probes-{variant}");
        let probe = workspace("hollow_test_probes", Some(variant), &test);
        let source = std::fs::read_to_string(probe.join("src/lib.rs")).unwrap();
        let lines: Vec<&str> = source.lines().collect();
        let result = run_without_path(&probe, &["--json"]);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let mut pairs: Vec<(String, String)> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let line = d["line"].as_u64().unwrap() as usize;
                let module = lines[..line]
                    .iter()
                    .rev()
                    .find_map(|text| text.strip_prefix("mod "))
                    .unwrap()
                    .trim_end_matches(" {")
                    .to_owned();
                (module, d["key"].as_str().unwrap().to_owned())
            })
            .collect();
        pairs.sort();
        pairs
    };
    let in_order = keys_by_module("modules_in_order");
    assert_eq!(in_order.len(), 2, "{in_order:#?}");
    assert_eq!(in_order, keys_by_module("modules_swapped"));
}

#[test]
fn a_decorated_test_method_key_names_its_class() {
    assert_eq!(
        hollow_keys("patched_hollow"),
        ["probe_python/test_send.py::Sending::test_send_without_checking"]
    );
}

#[test]
fn clock_and_hollow_test_coexist_in_cli_and_sarif() {
    let workspace = workspace("hollow_test", None, "clock-and-hollow-test");
    write(
        &workspace,
        "tests/clock.rs",
        "#[test]\nfn waits() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
    );
    let help = run(&workspace, &["--help"]);
    for lint in ["time-in-test", "hollow-test"] {
        assert!(help.stdout.contains(lint));
    }
    let result = run(&workspace, &["--sarif"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let rules = json["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    let results = json["runs"][0]["results"].as_array().unwrap();
    for lint in ["time-in-test", "hollow-test"] {
        assert!(rules.iter().any(|rule| rule["id"] == lint));
        assert!(results.iter().any(|result| result["ruleId"] == lint));
    }
    let allow = workspace.join("both.allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&workspace, &["--update-allow", allow]).code, Some(0));
    assert_eq!(run(&workspace, &["--allow", allow]).code, Some(0));
}

#[test]
fn disconnected_modules_keep_the_same_key_until_entities_connect() {
    for (variant, expected) in [
        (None, true),
        (Some("unrelated"), true),
        (Some("connected"), false),
    ] {
        let directory = workspace("junk_drawer", variant, "junk-drawer");
        let result = run_without_path(&directory, &["--json", "junk_drawer_fixture::drawer"]);
        assert_eq!(result.code, Some(i32::from(expected)), "{}", result.stderr);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), usize::from(expected));
        if expected {
            assert_eq!(diagnostics[0]["lint"], "junk-drawer");
            assert_eq!(diagnostics[0]["key"], "junk_drawer_fixture::drawer");
            assert_eq!(diagnostics[0]["file"], "src/drawer.rs");
            assert_eq!(diagnostics[0]["line"], 1);
        }
    }
}

fn junk_drawer_findings(variant: &str) -> Vec<serde_json::Value> {
    let test = format!("junk-drawer-groups-{variant}");
    let directory = workspace("junk_drawer_groups", Some(variant), &test);
    let result = run_without_path(&directory, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["lint"] == "junk-drawer")
        .cloned()
        .collect()
}

#[test]
fn a_trait_and_its_implementors_form_one_group() {
    let findings = junk_drawer_findings("trait_impls");
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn functions_sharing_a_type_from_another_module_form_one_group() {
    let findings = junk_drawer_findings("foreign_type");
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn private_items_used_by_child_modules_are_not_an_external_interface() {
    let findings = junk_drawer_findings("child_consumers");
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn an_inline_junk_drawer_is_reported_at_its_declaration() {
    let findings = junk_drawer_findings("inline_module");
    assert_eq!(findings.len(), 1, "{findings:#?}");
    assert_eq!(findings[0]["key"], "junk_drawer_groups::util");
    assert_eq!(findings[0]["file"], "src/lib.rs");
    assert_eq!(findings[0]["line"], 5);
}

#[test]
fn unrelated_helpers_sharing_an_error_type_are_still_a_junk_drawer() {
    let findings = junk_drawer_findings("shared_error");
    assert_eq!(findings.len(), 1, "{findings:#?}");
    assert_eq!(findings[0]["key"], "junk_drawer_groups::util");
}

#[test]
fn clock_and_junk_drawer_coexist_in_cli_and_sarif() {
    let workspace = workspace("junk_drawer", None, "clock-and-junk-drawer");
    write(
        &workspace,
        "tests/clock.rs",
        "#[test]\nfn waits() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
    );
    let help = run(&workspace, &["--help"]);
    for lint in ["time-in-test", "junk-drawer"] {
        assert!(help.stdout.contains(lint));
    }
    let result = run(&workspace, &["--sarif"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let rules = json["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    let results = json["runs"][0]["results"].as_array().unwrap();
    for lint in ["time-in-test", "junk-drawer"] {
        assert!(rules.iter().any(|rule| rule["id"] == lint));
        assert!(results.iter().any(|result| result["ruleId"] == lint));
    }
    let allow = workspace.join("both.allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&workspace, &["--update-allow", allow]).code, Some(0));
    assert_eq!(run(&workspace, &["--allow", allow]).code, Some(0));
}

#[test]
fn parrot_comment_flags_adjacent_repetition_and_keeps_explaining_comments() {
    let base = workspace("parrot_comment", None, "parrot-comment");
    let scope = "comment_fixture";
    let key = "src/lib.rs:retry_delay:Increment attempts.:1";
    let report = run_without_path(&base, &["--json", scope]);
    assert_eq!(report.code, Some(1), "{}", report.stderr);
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(json["count"], 1);
    let diagnostic = &json["diagnostics"][0];
    assert_eq!(diagnostic["lint"], "parrot-comment");
    assert_eq!(diagnostic["key"], key);
    assert_eq!(diagnostic["file"], "src/lib.rs");
    assert_eq!(diagnostic["line"], 2);

    let sarif = run(&base, &["--sarif", scope]);
    let json: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "parrot-comment");

    assert_eq!(
        variant_keys("parrot_comment", Some("unrelated")),
        [format!("parrot-comment {key}")]
    );
    assert!(variant_keys("parrot_comment", Some("fixed")).is_empty());
}

fn parrot_comments(workspace: &Path, arguments: &[&str]) -> (Option<i32>, Vec<serde_json::Value>) {
    let mut arguments = arguments.to_vec();
    arguments.push("--json");
    let report = run_without_path(workspace, &arguments);
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    let diagnostics = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["lint"] == "parrot-comment")
        .cloned()
        .collect();
    (report.code, diagnostics)
}

#[test]
fn a_repeated_parrot_comment_added_below_an_allowed_one_is_reported_at_its_own_line() {
    let base = workspace("parrot_comment", None, "parrot-comment-allowed-once");
    let allow = base.join("allow");
    assert_eq!(
        run(&base, &["--update-allow", allow.to_str().unwrap()]).code,
        Some(0)
    );
    let repeated = workspace(
        "parrot_comment",
        Some("repeated"),
        "parrot-comment-repeated",
    );
    let (code, diagnostics) = parrot_comments(&repeated, &["--allow", allow.to_str().unwrap()]);
    assert_eq!(code, Some(1));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["file"], "src/lib.rs");
    assert_eq!(diagnostic["line"], 6, "the allowed comment is on line 2");
    assert_eq!(
        diagnostic["key"],
        "src/lib.rs:retry_delay:Increment attempts.:2"
    );
}

#[test]
fn a_parrot_comment_on_the_first_statement_of_a_block_is_reported() {
    // The comment explaining why, in each fixture, stays clean.
    let cases = [
        ("parrot_comment_python", "app/counter.py", vec![2, 10]),
        ("parrot_comment_go", "app/total.go", vec![4]),
    ];
    let mut outcomes = Vec::new();
    for (family, file, _) in &cases {
        let base = workspace(family, None, family);
        let (code, diagnostics) = parrot_comments(&base, &[]);
        let mut found: Vec<u64> = diagnostics
            .iter()
            .inspect(|diagnostic| assert_eq!(diagnostic["file"], *file))
            .map(|diagnostic| diagnostic["line"].as_u64().unwrap())
            .collect();
        found.sort();
        outcomes.push((*family, code, found));
    }
    let expected: Vec<_> = cases
        .iter()
        .map(|(family, _, lines)| (*family, Some(1), lines.clone()))
        .collect();
    assert_eq!(outcomes, expected);
}

#[test]
fn a_parrot_comment_above_a_typescript_let_declaration_is_reported() {
    let base = workspace(
        "parrot_comment_typescript",
        None,
        "parrot-comment-typescript",
    );
    let (code, diagnostics) = parrot_comments(&base, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["file"], "src/count.ts");
    assert_eq!(
        diagnostic["line"], 3,
        "`set count` above `const total` is clean"
    );
    assert_eq!(diagnostic["key"], "src/count.ts:start:set count:1");
}

#[test]
fn clock_and_parrot_comment_coexist_in_cli_and_sarif() {
    let workspace = workspace("parrot_comment", None, "clock-and-parrot-comment");
    write(
        &workspace,
        "tests/clock.rs",
        "#[test]\nfn waits() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
    );
    let help = run(&workspace, &["--help"]);
    for lint in ["time-in-test", "parrot-comment"] {
        assert!(help.stdout.contains(lint));
    }
    let result = run(&workspace, &["--sarif"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let rules = json["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    let results = json["runs"][0]["results"].as_array().unwrap();
    for lint in ["time-in-test", "parrot-comment"] {
        assert!(rules.iter().any(|rule| rule["id"] == lint));
        assert!(results.iter().any(|result| result["ruleId"] == lint));
    }
    let allow = workspace.join("both.allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&workspace, &["--update-allow", allow]).code, Some(0));
    assert_eq!(run(&workspace, &["--allow", allow]).code, Some(0));
}

#[test]
fn silent_fallback_reports_each_frontend_and_preserves_allow_keys() {
    let family = "silent_fallback";
    let base = workspace(family, None, family);
    let result = run_without_path(&base, &["--json"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let findings = report["diagnostics"].as_array().unwrap();
    let expected = [
        ("src/lib.rs", 2, "bad::fallback"),
        ("go_case/failure.go", 7, "Bad::fallback"),
        ("sample_python/failure.py", 4, "bad::fallback"),
        ("web/failure.ts", 2, "bad::fallback"),
    ];
    assert_eq!(findings.len(), expected.len(), "{findings:#?}");
    for (file, line, subject) in expected {
        assert!(
            findings.iter().any(|d| d["lint"] == "silent-fallback"
                && d["file"] == file
                && d["line"] == line
                && d["key"] == format!("{file}::{subject}")),
            "{findings:#?}"
        );
    }

    let result = run(&base, &["sample_rust"]);
    assert_eq!(result.code, Some(1));
    assert_eq!(result.stdout.matches("error[silent-fallback]").count(), 1);

    let result = run(&base, &["--sarif"]);
    assert_eq!(result.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(
        report["runs"][0]["tool"]["driver"]["rules"][13]["id"],
        "silent-fallback"
    );
    assert!(
        report["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["ruleId"] == "silent-fallback" && d["ruleIndex"] == 13)
    );

    assert_eq!(variant_keys(family, Some("shifted")), keys(&base));
    assert!(variant_keys(family, Some("fixed")).is_empty());
}

fn lint_findings(
    family: &str,
    variant: &str,
    lint: &str,
) -> (Option<i32>, Vec<(String, u64, String)>) {
    let copy = workspace(
        family,
        Some(variant),
        &format!("findings-{family}-{variant}"),
    );
    let result = run_without_path(&copy, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let mut findings: Vec<(String, u64, String)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["lint"] == lint)
        .map(|d| {
            (
                d["file"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["key"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    findings.sort();
    (result.code, findings)
}

fn finding(file: &str, line: u64, subject: &str) -> (String, u64, String) {
    (file.to_owned(), line, format!("{file}::{subject}"))
}

#[test]
fn unwrap_or_on_a_user_parse_method_returning_option_is_not_a_silent_fallback() {
    let found = lint_findings(
        "silent_fallback_cases",
        "rust_option_parse",
        "silent-fallback",
    );
    assert_eq!(found, (Some(0), Vec::new()));
}

#[test]
fn a_python_tuple_of_narrow_exceptions_is_not_a_broad_fallback() {
    let found = lint_findings(
        "silent_fallback_cases",
        "python_narrow_tuple",
        "silent-fallback",
    );
    assert_eq!(found, (Some(0), Vec::new()));
}

#[test]
fn a_python_tuple_containing_os_error_is_a_broad_fallback() {
    let found = lint_findings(
        "silent_fallback_cases",
        "python_os_error_tuple",
        "silent-fallback",
    );
    assert_eq!(
        found,
        (
            Some(1),
            vec![finding(
                "sample_python/lookup.py",
                4,
                "snapshot_size::fallback"
            )]
        )
    );
}

#[test]
fn a_go_error_branch_returning_only_a_nil_error_is_not_a_silent_fallback() {
    let found = lint_findings("silent_fallback_cases", "go_nil_error", "silent-fallback");
    assert_eq!(found, (Some(1), Vec::new()));
    let (_, swallowed) = lint_findings("silent_fallback_cases", "go_nil_error", "swallowed-error");
    assert_eq!(swallowed.len(), 1);
}

#[test]
fn rust_bool_literal_defaults_for_errors_are_silent_fallbacks() {
    let found = lint_findings(
        "silent_fallback_cases",
        "rust_bool_default",
        "silent-fallback",
    );
    let expected = vec![
        finding("src/lib.rs", 2, "verbose::fallback"),
        finding("src/lib.rs", 8, "quiet::fallback"),
    ];
    assert_eq!(found, (Some(1), expected));
}

#[test]
fn js_catch_returning_an_empty_object_or_undefined_is_a_silent_fallback() {
    let found = lint_findings(
        "silent_fallback_cases",
        "js_object_undefined",
        "silent-fallback",
    );
    let expected = vec![
        finding("web/load.ts", 2, "settings::fallback"),
        finding("web/load.ts", 6, "profile::fallback"),
    ];
    assert_eq!(found, (Some(1), expected));
}

#[test]
fn a_go_method_error_replaced_by_a_literal_is_a_silent_fallback() {
    let found = lint_findings(
        "silent_fallback_cases",
        "go_method_source",
        "silent-fallback",
    );
    assert_eq!(
        found,
        (
            Some(1),
            vec![finding("go_case/store.go", 11, "Count::fallback")]
        )
    );
}

#[test]
fn an_env_var_parse_chain_with_a_literal_default_is_a_silent_fallback() {
    let found = lint_findings("silent_fallback_cases", "rust_env_chain", "silent-fallback");
    assert_eq!(
        found,
        (Some(1), vec![finding("src/lib.rs", 2, "port::fallback")])
    );
}

#[test]
fn a_source_file_that_is_not_utf8_is_still_checked() {
    let found = lint_findings(
        "silent_fallback_cases",
        "python_latin1_source",
        "silent-fallback",
    );
    assert_eq!(
        found,
        (
            Some(1),
            vec![finding("sample_python/legacy.py", 5, "load::fallback")]
        )
    );
}

#[test]
fn speculative_abstraction_reports_its_declaration_until_fixed() {
    for (variant, line) in [
        (None, Some(1)),
        (Some("unrelated"), Some(2)),
        (Some("test_double"), None),
    ] {
        let directory = workspace(
            "speculative_abstraction",
            variant,
            "speculative_abstraction",
        );
        let rule = "speculative-abstraction";
        let result = run_without_path(&directory, &["--json", "speculative_abstraction_fixture"]);
        assert!(matches!(result.code, Some(0 | 1)), "{}", result.stderr);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let diagnostics: Vec<_> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diagnostic| diagnostic["lint"] == rule)
            .collect();
        assert_eq!(diagnostics.len(), usize::from(line.is_some()));
        if let Some(line) = line {
            assert_eq!(
                diagnostics[0]["key"],
                "speculative_abstraction_fixture::Estimate"
            );
            assert_eq!(diagnostics[0]["file"], "src/lib.rs");
            assert_eq!(diagnostics[0]["line"], line);
        }
    }
}

#[test]
fn contracts_only_count_structurally_compatible_methods() {
    let directory = workspace("speculative_abstraction", None, "contract-method-scope");
    for (language, path, line) in [
        ("go", "golocal/rate.go", 3),
        ("typescript", "web/rate.ts", 1),
    ] {
        let result = run_without_path(&directory, &["--json", "--lang", language]);
        assert_eq!(result.code, Some(1), "{}", result.stderr);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let diagnostics = report["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["lint"], "speculative-abstraction");
        assert_eq!(diagnostics[0]["file"], path);
        assert_eq!(diagnostics[0]["line"], line);
        assert!(
            diagnostics[0]["message"]
                .as_str()
                .unwrap()
                .ends_with("(found 1)")
        );
    }
}

fn rule_keys(family: &str, variant: &str, rule: &str) -> Vec<String> {
    let directory = workspace(family, Some(variant), &format!("{family}-{variant}"));
    let result = run_without_path(&directory, &["--json"]);
    assert!(matches!(result.code, Some(0 | 1)), "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let mut keys: Vec<String> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["lint"] == rule)
        .map(|diagnostic| diagnostic["key"].as_str().unwrap().to_owned())
        .collect();
    keys.sort();
    keys
}

fn unexpected_keys(family: &str, rule: &str, cases: &[(&str, &[&str])]) -> Vec<String> {
    cases
        .iter()
        .filter_map(|&(variant, expected)| {
            let found = rule_keys(family, variant, rule);
            (found != expected)
                .then(|| format!("{variant}: expected {expected:?}, found {found:?}"))
        })
        .collect()
}

#[test]
fn rust_impls_on_primitives_str_blankets_and_macros_count_as_implementations() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            ("primitive_impls", &[]),
            ("str_impls", &[]),
            ("blanket_impl", &[]),
            ("macro_impls", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn several_impls_on_one_type_count_as_separate_implementations() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            ("generic_trait_arguments", &[]),
            ("reference_and_box_impls", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn contracts_without_methods_are_not_speculative() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            ("data_interface", &[]),
            ("type_constraint", &[]),
            ("empty_interface", &[]),
            ("data_protocol", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn generic_structural_contracts_match_their_instantiations() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            ("typescript_generic_interface", &[]),
            ("go_generic_interface", &[]),
            ("python_generic_protocol", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn typescript_structural_matches_include_literals_property_signatures_callables_and_optional_parameters()
 {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            ("object_literal_implementations", &[]),
            ("property_signature", &[]),
            ("callable_interface", &[]),
            ("optional_extra_parameter", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn go_contracts_resolve_embedded_interfaces_and_promoted_methods() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[("embedded_interfaces", &[]), ("promoted_methods", &[])],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn internal_contracts_with_one_implementation_are_reported_however_declared() {
    let wrong = unexpected_keys(
        "contract_shapes",
        CONTRACT,
        &[
            (
                "pub_trait_in_private_module",
                &["contract_shapes::engine::Rate"],
            ),
            ("abcmeta_contract", &["pyshapes.rate::_Rate"]),
            (
                "type_alias_contract",
                &["contract-shapes/web/rate::RateSource"],
            ),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn rust_contract_visibility_follows_public_modules_and_reexports() {
    let directory = workspace("rust_contract_visibility", None, "rust-contract-visibility");
    let result = run_without_path(&directory, &["--json"]);
    assert!(matches!(result.code, Some(0 | 1)), "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let mut keys: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["lint"] == "speculative-abstraction")
        .map(|diagnostic| diagnostic["key"].as_str().unwrap())
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "rust_contract_visibility::hidden::ParentRestricted",
            "rust_contract_visibility::hidden::Restricted",
            "rust_contract_visibility::hidden::SeparateInternal",
            "rust_contract_visibility::hidden::crate_only::RestrictedModule",
            "rust_contract_visibility::hidden::inner::private_nested::NestedInternal",
            "rust_contract_visibility::inline_hidden::InlineInternal",
        ]
    );
}

#[test]
fn structural_clone_reports_one_group_and_preserves_different_external_calls() {
    let base = workspace("structural_clone", None, "structural-clone");
    let key = "src/arrivals.rs::inbound | src/departures.rs::outbound";
    let report = run_without_path(&base, &["--json", "clone_fixture::arrivals"]);
    assert_eq!(report.code, Some(1), "{}", report.stderr);
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(json["count"], 1);
    let diagnostic = &json["diagnostics"][0];
    assert_eq!(diagnostic["lint"], "structural-clone");
    assert_eq!(diagnostic["key"], key);
    assert_eq!(diagnostic["file"], "src/arrivals.rs");
    assert_eq!(diagnostic["line"], 1);
    assert_eq!(
        diagnostic["notes"][0],
        "src/departures.rs:1:1: copied in `outbound`"
    );

    let sarif = run(&base, &["--sarif"]);
    let json: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "structural-clone");
    assert_eq!(
        variant_keys("structural_clone", Some("unrelated")),
        [format!("structural-clone {key}")]
    );
    assert!(variant_keys("structural_clone", Some("fixed")).is_empty());
}

fn clone_keys(variant: &str) -> Vec<String> {
    let test = format!("structural_clone_probes-{variant}");
    let probe = workspace("structural_clone_probes", Some(variant), &test);
    let result = run_without_path(&probe, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["lint"] == "structural-clone")
        .map(|d| d["key"].as_str().unwrap().to_owned())
        .collect()
}

fn unreported_clones(variants: &[&'static str]) -> Vec<(&'static str, Vec<String>)> {
    variants
        .iter()
        .map(|variant| (*variant, clone_keys(variant)))
        .filter(|(_, keys)| keys.len() != 1)
        .collect()
}

#[test]
fn structural_clone_probe_base_has_no_clones() {
    let base = workspace(
        "structural_clone_probes",
        None,
        "structural_clone_probes-base",
    );
    let result = run_without_path(&base, &["--json"]);
    assert!(
        !result.stdout.contains("structural-clone"),
        "{}",
        result.stdout
    );
}

#[test]
fn string_and_docstring_lines_do_not_count_toward_the_clone_threshold() {
    let reported: Vec<_> = ["rust_multiline_string", "python_docstring"]
        .into_iter()
        .map(|variant| (variant, clone_keys(variant)))
        .filter(|(_, keys)| !keys.is_empty())
        .collect();
    assert!(reported.is_empty(), "{reported:#?}");
}

#[test]
fn a_clone_containing_a_closure_lambda_or_arrow_is_still_reported() {
    let missed = unreported_clones(&["rust_closure", "ts_arrow", "python_lambda"]);
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn a_clone_that_shadows_a_local_is_still_reported() {
    assert_eq!(
        clone_keys("rust_shadowing"),
        ["src/a.rs::first | src/b.rs::second"]
    );
}

#[test]
fn clones_with_renamed_pattern_binders_still_match() {
    let missed = unreported_clones(&[
        "rust_if_let",
        "python_comprehension",
        "python_with_as",
        "ts_destructuring",
        "ts_catch",
    ]);
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn the_clone_threshold_is_more_than_twenty_code_lines_in_every_language() {
    let counts: Vec<(&str, usize)> = [
        "rust_20_lines",
        "rust_21_lines",
        "python_20_lines",
        "python_21_lines",
    ]
    .into_iter()
    .map(|variant| (variant, clone_keys(variant).len()))
    .collect();
    assert_eq!(
        counts,
        [
            ("rust_20_lines", 0),
            ("rust_21_lines", 1),
            ("python_20_lines", 0),
            ("python_21_lines", 1),
        ]
    );
}

#[test]
fn go_method_clone_keys_name_each_member_distinctly() {
    let keys = clone_keys("go_receivers");
    assert_eq!(keys.len(), 1, "{keys:#?}");
    let mut members: Vec<&str> = keys[0].split(" | ").collect();
    assert_eq!(members.len(), 3, "{}", keys[0]);
    members.sort();
    members.dedup();
    assert_eq!(members.len(), 3, "members share a name in {}", keys[0]);
}

#[test]
fn swallowed_error_reports_each_frontend_and_preserves_allow_keys() {
    let family = "swallowed_error";
    let base = workspace(family, None, family);
    let result = run_without_path(&base, &["--json"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let findings = report["diagnostics"].as_array().unwrap();
    let expected = [
        ("src/lib.rs", 2, "bad::discard"),
        ("go_case/failure.go", 6, "Bad::discard"),
        ("sample_python/failure.py", 4, "bad::handler"),
        ("web/failure.ts", 2, "bad::handler"),
    ];
    assert_eq!(findings.len(), expected.len(), "{findings:#?}");
    for (file, line, subject) in expected {
        assert!(
            findings.iter().any(|d| d["lint"] == "swallowed-error"
                && d["file"] == file
                && d["line"] == line
                && d["key"] == format!("{file}::{subject}")),
            "{findings:#?}"
        );
    }

    let result = run(&base, &["sample_rust"]);
    assert_eq!(result.code, Some(1));
    assert_eq!(result.stdout.matches("error[swallowed-error]").count(), 1);

    let result = run(&base, &["--sarif"]);
    assert_eq!(result.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(
        report["runs"][0]["tool"]["driver"]["rules"][16]["id"],
        "swallowed-error"
    );
    assert!(
        report["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["ruleId"] == "swallowed-error" && d["ruleIndex"] == 16)
    );

    assert_eq!(variant_keys(family, Some("shifted")), keys(&base));
    assert!(variant_keys(family, Some("fixed")).is_empty());
}

#[test]
fn go_fmt_fprint_to_a_writer_or_stderr_is_not_a_swallowed_error() {
    let found = lint_findings("swallowed_error_cases", "go_fprint", "swallowed-error");
    assert_eq!(found, (Some(0), Vec::new()));
}

#[test]
fn narrow_python_not_found_suppression_is_not_a_swallowed_error() {
    let found = lint_findings(
        "swallowed_error_cases",
        "python_not_found",
        "swallowed-error",
    );
    assert_eq!(found, (Some(0), Vec::new()));
}

#[test]
fn a_same_named_function_in_another_rust_module_is_not_a_fallible_call() {
    let found = lint_findings(
        "swallowed_error_cases",
        "rust_shadowed_name",
        "swallowed-error",
    );
    assert_eq!(found, (Some(0), Vec::new()));
}

#[test]
fn discarded_method_results_are_swallowed_errors() {
    let cases = [
        (
            "rust_method_discard",
            vec![
                finding("src/lib.rs", 11, "Store::close::discard"),
                finding("src/lib.rs", 15, "Store::flush::discard"),
            ],
        ),
        (
            "go_method_discard",
            vec![finding("go_case/store.go", 10, "Close::discard")],
        ),
    ];
    for (variant, expected) in cases {
        let found = lint_findings("swallowed_error_cases", variant, "swallowed-error");
        assert_eq!(found, (Some(1), expected), "{variant}");
    }
}

#[test]
fn log_only_handlers_through_a_logger_imported_macro_or_print_are_swallowed_errors() {
    let found = lint_findings("swallowed_error_cases", "log_only", "swallowed-error");
    let mut expected = vec![
        finding("src/lib.rs", 5, "cleanup::handler"),
        finding("go_case/parse.go", 10, "Check::handler"),
        finding("sample_python/parse.py", 9, "check::handler"),
    ];
    expected.sort();
    assert_eq!(found, (Some(1), expected));
}

#[test]
fn a_catch_given_a_logger_reference_is_a_swallowed_error() {
    let found = lint_findings(
        "swallowed_error_cases",
        "catch_logger_reference",
        "swallowed-error",
    );
    assert_eq!(
        found,
        (Some(1), vec![finding("web/save.ts", 2, "save::handler")])
    );
}

#[test]
fn a_go_error_branch_returning_a_nil_error_is_a_swallowed_error() {
    let found = lint_findings("swallowed_error_cases", "go_nil_error", "swallowed-error");
    assert_eq!(
        found,
        (
            Some(1),
            vec![finding("go_case/check.go", 7, "Check::handler")]
        )
    );
}

#[test]
fn thin_wrapper_reports_its_declaration_until_fixed() {
    for (variant, line) in [
        (None, Some(1)),
        (Some("unrelated"), Some(2)),
        (Some("substantive"), None),
    ] {
        let directory = workspace("thin_wrapper", variant, "thin_wrapper");
        let rule = "thin-wrapper";
        let result = run_without_path(&directory, &["--json", "thin_wrapper_fixture"]);
        assert!(matches!(result.code, Some(0 | 1)), "{}", result.stderr);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let diagnostics: Vec<_> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diagnostic| diagnostic["lint"] == rule)
            .collect();
        assert_eq!(diagnostics.len(), usize::from(line.is_some()));
        if let Some(line) = line {
            assert_eq!(diagnostics[0]["key"], "thin_wrapper_fixture::Panel");
            assert_eq!(diagnostics[0]["file"], "src/lib.rs");
            assert_eq!(diagnostics[0]["line"], line);
        }
    }
}

#[test]
fn methods_that_implement_an_interface_are_not_counted_as_thin() {
    let wrong = unexpected_keys(
        "wrapper_shapes",
        WRAPPER,
        &[("typescript_implements", &[]), ("python_abc_subclass", &[])],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn static_factories_count_as_constructors_not_methods() {
    let wrong = unexpected_keys(
        "wrapper_shapes",
        WRAPPER,
        &[
            ("typescript_static_factory", &[]),
            ("python_classmethod_factory", &[]),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn rust_integration_test_helpers_are_test_code_and_not_thin_wrappers() {
    let wrong = unexpected_keys(
        "wrapper_shapes",
        WRAPPER,
        &[("integration_test_helper", &[])],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn facades_forwarding_to_standard_collections_are_thin() {
    let wrong = unexpected_keys(
        "wrapper_shapes",
        WRAPPER,
        &[
            ("rust_hashmap_facade", &["wrapper_shapes::Registry"]),
            (
                "typescript_map_facade",
                &["wrapper-shapes/web/registry::Registry"],
            ),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn javascript_and_typescript_fields_are_seen_however_they_are_declared() {
    let wrong = unexpected_keys(
        "wrapper_shapes",
        WRAPPER,
        &[
            (
                "javascript_constructor_fields",
                &["wrapper-shapes/web/account::Account"],
            ),
            (
                "typescript_mutable_field",
                &["wrapper-shapes/web/facade::Facade"],
            ),
            (
                "typescript_arrow_properties",
                &["wrapper-shapes/web/account::Account"],
            ),
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn clock_and_thin_wrapper_coexist_in_cli_and_sarif() {
    let workspace = workspace("thin_wrapper", None, "clock-and-thin-wrapper");
    write(
        &workspace,
        "tests/clock.rs",
        "#[test]\nfn waits() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n",
    );
    let help = run(&workspace, &["--help"]);
    for lint in ["time-in-test", "thin-wrapper"] {
        assert!(help.stdout.contains(lint));
    }
    let result = run(&workspace, &["--sarif"]);
    assert_eq!(result.code, Some(1), "{}", result.stderr);
    let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let rules = json["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .unwrap();
    let results = json["runs"][0]["results"].as_array().unwrap();
    for lint in ["time-in-test", "thin-wrapper"] {
        assert!(rules.iter().any(|rule| rule["id"] == lint));
        assert!(results.iter().any(|result| result["ruleId"] == lint));
    }
    let allow = workspace.join("both.allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&workspace, &["--update-allow", allow]).code, Some(0));
    assert_eq!(run(&workspace, &["--allow", allow]).code, Some(0));
}

#[test]
fn tramp_data_reports_a_stable_scoped_diagnostic() {
    let fixture = "tramp_data";
    let base = workspace(fixture, None, "tramp-data-base");
    let key = "tramp_data::draft#options";
    let reported = run_without_path(&base, &[fixture, "--json"]);
    assert_eq!(reported.code, Some(1), "{}", reported.stderr);
    let json: serde_json::Value = serde_json::from_str(&reported.stdout).unwrap();
    assert_eq!(json["count"], 1);
    let finding = &json["diagnostics"][0];
    assert_eq!(finding["lint"], "tramp-data");
    assert_eq!(finding["key"], key);
    assert_eq!(finding["file"], "src/lib.rs");
    assert_eq!(finding["line"], 1);
    assert!(
        finding["notes"][0]
            .as_str()
            .unwrap()
            .contains("param=options")
    );

    let text = run(&base, &[]);
    assert_eq!(text.code, Some(1));
    assert!(text.stdout.contains("tramp-data"));

    let sarif = run(&base, &["--sarif"]);
    let json: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(json["runs"][0]["results"][0]["ruleId"], "tramp-data");

    let unrelated = workspace(fixture, Some("unrelated"), "tramp-data-unrelated");
    assert_eq!(keys(&unrelated), [format!("tramp-data {key}")]);

    let fixed = workspace(fixture, Some("fix"), "tramp-data-fix");
    assert!(keys(&fixed).is_empty());
}

fn assert_tramp_keys(cases: &[(&str, &str, &[&str])]) {
    for &(family, variant, expected) in cases {
        let test = format!("{family}-{variant}");
        let keys = lint_keys(&workspace(family, Some(variant), &test), "tramp-data");
        assert_eq!(keys, expected, "{family}/{variant}");
    }
}

#[test]
fn tramp_data_on_two_generic_impls_gets_distinct_stable_keys() {
    let family = "tramp_data_rust";
    let both = workspace(family, Some("two_generic_impls"), "td-two-generic-impls");
    let first = run_without_path(&both, &["--json"]);
    assert_eq!(first.code, Some(1), "{}", first.stderr);
    for _ in 0..8 {
        let again = run_without_path(&both, &["--json"]);
        assert_eq!(
            again.stdout, first.stdout,
            "the report changed between runs"
        );
    }
    let json: serde_json::Value = serde_json::from_str(&first.stdout).unwrap();
    let keys: std::collections::BTreeSet<&str> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["lint"] == "tramp-data")
        .map(|finding| finding["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys.len(),
        2,
        "each impl's chain needs its own key: {keys:?}"
    );

    // The base has only the `Foo<u8>` chain; allowing it must not allow `Foo<u16>`'s.
    let base = workspace(family, None, "td-two-generic-impls-base");
    let allow = base.with_extension("allow");
    let allow = allow.to_str().unwrap();
    assert_eq!(run(&base, &["--update-allow", allow]).code, Some(0));
    let allowed = run(&both, &["--allow", allow]);
    assert_eq!(
        allowed.code,
        Some(1),
        "the new Foo<u16> chain was hidden by the Foo<u8> entry"
    );
}

#[test]
fn python_classmethod_arguments_bind_after_cls() {
    assert_tramp_keys(&[(
        "tramp_data_python",
        "classmethod_middle",
        &["app.main::a#cfg", "app.main::a#extra"],
    )]);

    let tail = workspace(
        "tramp_data_python",
        Some("classmethod_tail"),
        "tramp_data_python-classmethod_tail",
    );
    let reported = run_without_path(&tail, &["--json"]);
    let json: serde_json::Value = serde_json::from_str(&reported.stdout).unwrap();
    let finding = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["lint"] == "tramp-data" && finding["key"] == "app.main::a#cfg")
        .expect("the forwarded parameter is reported");
    assert_eq!(finding["key"], "app.main::a#cfg");
    let last = finding["notes"].as_array().unwrap().last().unwrap();
    assert!(
        last.as_str()
            .unwrap()
            .ends_with("app.main::Svc::build param=cfg"),
        "{last}"
    );
}

#[test]
fn a_parameter_read_by_a_format_string_is_not_tramp_data() {
    assert_tramp_keys(&[(
        "tramp_data_rust",
        "format_argument",
        &["tramp_data_rust::draft#pages"],
    )]);
}

#[test]
fn a_parameter_carried_into_a_cycle_is_tramp_data() {
    assert_tramp_keys(&[(
        "tramp_data_rust",
        "cycle_fed",
        &["tramp_data_rust::start#cfg", "tramp_data_rust::start#n"],
    )]);
}

#[test]
fn a_nested_parameter_with_the_same_name_is_not_a_read() {
    assert_tramp_keys(&[
        (
            "tramp_data_rust",
            "closure_shadow",
            &["tramp_data_rust::draft#cfg"],
        ),
        (
            "tramp_data_python",
            "nested_def_shadow",
            &["app.main::a#cfg"],
        ),
    ]);
}

#[test]
fn a_parameter_passed_by_reference_is_still_passed_unchanged() {
    assert_tramp_keys(&[(
        "tramp_data_rust",
        "borrowed",
        &["tramp_data_rust::draft#ctx"],
    )]);
}

#[test]
fn a_destructured_final_parameter_still_ends_the_chain() {
    assert_tramp_keys(&[(
        "tramp_data_typescript",
        "destructured_tail",
        &["web/src/main::a#cfg"],
    )]);
}

#[test]
fn a_parameter_forwarded_to_either_of_two_callees_is_tramp_data() {
    assert_tramp_keys(&[(
        "tramp_data_rust",
        "two_callees",
        &["tramp_data_rust::draft#cfg"],
    )]);
}

#[test]
fn the_repository_passes_its_own_check() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    let reported = run(repository, &["--json"]);
    assert_eq!(reported.code, Some(0), "{}", reported.stdout);
}

const CONTRACT: &str = "speculative-abstraction";
const WRAPPER: &str = "thin-wrapper";

fn shadow_run(
    test: &str,
    fixture: &str,
    code: &str,
    flags: &[&str],
) -> (Option<i32>, serde_json::Value) {
    let dir = workspace(fixture, None, test);
    let lib = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
    write(&dir, "src/lib.rs", &format!("{lib}\npub mod shadow;\n"));
    write(&dir, "src/shadow.rs", code);
    let mut args = vec!["--json"];
    args.extend(flags);
    let result = run_without_path(&dir, &args);
    assert!(
        matches!(result.code, Some(0 | 1)),
        "{test}: {}",
        result.stderr
    );
    assert!(result.stderr.is_empty(), "{test}: {}", result.stderr);
    (result.code, serde_json::from_str(&result.stdout).unwrap())
}

const SHADOW_OPTION_LET: &str = "pub fn f(x: Option<usize>) { let x = x.map(|n| n); let _ = x; }\n";
const SHADOW_OPTION_UNWRAP: &str =
    "pub fn g(x: Option<usize>) -> usize { let x = x.map(|n| n); x.unwrap_or(0) }\n";

#[test]
fn rust_swallowed_error_shadowing_option_does_not_overflow_or_report() {
    let (code, value) = shadow_run("shadow-option-let", "clean", SHADOW_OPTION_LET, &[]);
    assert_eq!(code, Some(0));
    assert_eq!(value["count"], 0);
}

#[test]
fn rust_silent_fallback_shadowing_option_does_not_overflow_or_report() {
    let (code, value) = shadow_run("shadow-option-unwrap", "clean", SHADOW_OPTION_UNWRAP, &[]);
    assert_eq!(code, Some(0));
    assert_eq!(value["count"], 0);
}

#[test]

fn rust_shadowing_prior_result_still_reports_the_sink() {
    let base = workspace("clean", None, "shadow-result");
    for (sink, rule) in [
        ("let _ = x;", "swallowed-error"),
        ("x.ok();", "swallowed-error"),
        ("x.map(|n| n);", "swallowed-error"),
        ("x.unwrap_or(0);", "silent-fallback"),
        ("x.unwrap_or_default();", "silent-fallback"),
        ("x.unwrap_or_else(|_| 0);", "silent-fallback"),
        ("x.ok().unwrap_or(0);", "silent-fallback"),
    ] {
        let code = format!(
            "pub fn f(s: &str) {{ let x = s.parse::<usize>(); let x = x.map(|n| n); {sink} }}"
        );
        write(&base, "src/lib.rs", &code);
        let result = run_without_path(&base, &["--json"]);
        assert_eq!(result.code, Some(1), "{sink}: {}", result.stderr);
        let json: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(json["count"], 1, "{sink}: {json}");
        assert_eq!(json["diagnostics"][0]["lint"], rule, "{sink}");
    }
}

#[test]
fn rust_shadowing_stops_at_the_most_recent_binding() {
    let code = "pub fn f(s: &str) { let x = s.parse::<usize>(); let x = Some(1usize); let x = x.map(|n| n); let _ = x; }";
    let (exit, value) = shadow_run("shadow-nearest", "clean", code, &[]);
    assert_eq!(exit, Some(0));
    assert_eq!(value["count"], 0);
}

#[test]
fn module_cycle_rule_survives_rust_shadowing_and_reports_only_cycle() {
    let code = format!("{SHADOW_OPTION_LET}{SHADOW_OPTION_UNWRAP}");
    let (exit, value) = shadow_run(
        "shadow-module-cycle",
        "module_cycle",
        &code,
        &["--rule", "module-cycle"],
    );
    assert_eq!(exit, Some(1));
    let got: Vec<_> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["lint"].as_str().unwrap(), d["key"].as_str().unwrap()))
        .collect();
    assert_eq!(got, [("module-cycle", "net::kinds,net::socket")]);
}
