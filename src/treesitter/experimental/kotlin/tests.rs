use crate::model::{Language, Tree};
use crate::treesitter::summary::{FileSummary, RawRefKind};

use super::{Project, Source, analyze};

fn run(files: &[(&str, &str)]) -> Vec<FileSummary> {
    let sources: Vec<Source> = files
        .iter()
        .map(|(path, text)| Source {
            path: (*path).to_owned(),
            text: (*text).to_owned(),
        })
        .collect();
    let mut tree = Tree::new();
    let mut summaries = Vec::new();
    let languages = [Language::Kotlin];
    let mut project = Project {
        tree: &mut tree,
        summaries: &mut summaries,
        languages: &languages,
        warnings: 0,
    };
    analyze(&sources, &mut project).expect("kotlin analysis succeeds");
    summaries
}

fn bound_edges(summaries: &[FileSummary], from_path: &str) -> Vec<(u32, String, String)> {
    let from = summaries
        .iter()
        .find(|s| s.file_path == from_path)
        .expect("source file present");
    let mut edges: Vec<(u32, String, String)> = from
        .refs
        .iter()
        .filter_map(|r| match r.kind {
            RawRefKind::Bound { file, decl } => {
                let target_file = &summaries[file];
                let target_decl = &target_file.decls[decl.0 as usize];
                Some((
                    r.line,
                    target_file.file_path.clone(),
                    target_decl.name.clone(),
                ))
            }
            _ => None,
        })
        .collect();
    edges.sort();
    edges
}

fn has_edge(edges: &[(u32, String, String)], line: u32, target_file: &str, name: &str) -> bool {
    edges
        .iter()
        .any(|(l, f, n)| *l == line && f == target_file && n == name)
}

fn targets_named(edges: &[(u32, String, String)], name: &str) -> Vec<u32> {
    edges
        .iter()
        .filter(|(_, _, n)| n == name)
        .map(|(l, _, _)| *l)
        .collect()
}

#[test]
fn explicit_and_external_imports_shadow_same_package_and_stars() {
    let summaries = run(&[
        (
            "src/main/kotlin/a/A.kt",
            "package a\nfun target() = 1\nfun shadowed() = 2\n",
        ),
        (
            "src/main/kotlin/b/B.kt",
            "package b\nfun target() = 3\nfun shadowed() = 4\n",
        ),
        ("src/main/kotlin/c/C.kt", "package c\nfun target() = 5\n"),
        (
            "src/main/kotlin/a/Use.kt",
            concat!(
                "package a\n",
                "import b.target\n",
                "import external.shadowed\n",
                "import c.*\n",
                "fun run(): Int {\n",
                "    return target() + shadowed()\n",
                "}\n",
            ),
        ),
    ]);
    let edges = bound_edges(&summaries, "src/main/kotlin/a/Use.kt");
    assert!(has_edge(&edges, 6, "src/main/kotlin/b/B.kt", "target"));
    assert!(!edges.iter().any(|(_, _, n)| n == "shadowed"));
    assert!(!edges.iter().any(|(_, f, _)| f == "src/main/kotlin/c/C.kt"));
}

#[test]
fn companion_members_extensions_and_non_inheritance() {
    let summaries = run(&[(
        "src/main/kotlin/p/Types.kt",
        concat!(
            "package p\n",
            "open class Base {\n",
            "    fun inst() = 1\n",
            "    companion object Factory {\n",
            "        const val LIMIT = 10\n",
            "        fun create(): Base = Base()\n",
            "    }\n",
            "}\n",
            "class Sub : Base() {\n",
            "    fun test(): Int {\n",
            "        inst()\n",
            "        return LIMIT\n",
            "    }\n",
            "}\n",
            "const val LIMIT = 99\n",
            "fun Base.Companion.extra() = 2\n",
            "fun String.slug() = helper()\n",
            "fun helper() = \"ok\"\n",
            "fun callSites(): Int {\n",
            "    val a = Base.create()\n",
            "    val b = Base.Factory.LIMIT\n",
            "    val c = Base.extra()\n",
            "    \"hi\".slug()\n",
            "    return a.inst() + b + c\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Types.kt");
    assert!(has_edge(
        &edges,
        11,
        "src/main/kotlin/p/Types.kt",
        "Base::inst"
    ));
    // Sub does not inherit Base.Factory.LIMIT, so LIMIT resolves to top-level LIMIT.
    assert!(has_edge(&edges, 12, "src/main/kotlin/p/Types.kt", "LIMIT"));
    assert!(!has_edge(
        &edges,
        12,
        "src/main/kotlin/p/Types.kt",
        "Base::LIMIT"
    ));
    // Top-level helper remains visible inside an extension on external type String.
    assert!(has_edge(&edges, 17, "src/main/kotlin/p/Types.kt", "helper"));
    assert!(has_edge(
        &edges,
        20,
        "src/main/kotlin/p/Types.kt",
        "Base::create"
    ));
    assert!(has_edge(
        &edges,
        21,
        "src/main/kotlin/p/Types.kt",
        "Base::LIMIT"
    ));
    assert!(has_edge(&edges, 22, "src/main/kotlin/p/Types.kt", "extra"));
    assert!(has_edge(&edges, 23, "src/main/kotlin/p/Types.kt", "slug"));
    assert!(has_edge(
        &edges,
        24,
        "src/main/kotlin/p/Types.kt",
        "Base::inst"
    ));
}

#[test]
fn local_bindings_shadow_outer_typed_locals_and_functions() {
    let summaries = run(&[(
        "src/main/kotlin/p/Shadow.kt",
        concat!(
            "package p\n",
            "class Queue {\n",
            "    fun push(v: Int) {}\n",
            "}\n",
            "fun helper() {}\n",
            "fun test(x: Queue, items: List<String>, pair: Pair<Int, Int>) {\n",
            "    items.forEach { x ->\n",
            "        x.push(1)\n",
            "    }\n",
            "    for (x in items) {\n",
            "        x.push(2)\n",
            "    }\n",
            "    val (x, y) = pair\n",
            "    x.push(3)\n",
            "    when (val z = x) {\n",
            "        else -> z.push(4)\n",
            "    }\n",
            "    fun helper() {\n",
            "        helper()\n",
            "    }\n",
            "    helper()\n",
            "}\n",
            "fun direct(x: Queue) {\n",
            "    x.push(5)\n",
            "}\n",
            "fun selfRef(x: Queue) {\n",
            "    val x = x\n",
            "    x.push(6)\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Shadow.kt");
    // Only line 24 (`direct`'s x.push) should resolve to Queue::push.
    assert_eq!(targets_named(&edges, "Queue::push"), vec![24]);
    // Recursive local `helper` must shadow top-level `helper` inside its body and call site.
    assert!(targets_named(&edges, "helper").is_empty());
}

#[test]
fn implicit_lambda_receivers_block_outer_leak_and_resolve_nested() {
    let summaries = run(&[(
        "src/main/kotlin/p/Receivers.kt",
        concat!(
            "package p\n",
            "class Inner { fun innerOp() = 1 }\n",
            "class Outer {\n",
            "    val item = Inner()\n",
            "    fun outerOp() = 2\n",
            "}\n",
            "class ItemHost { fun ping() {} }\n",
            "val item = ItemHost()\n",
            "fun outerOp() = 9\n",
            "fun test(unknown: Any, o: Outer, i: Inner) {\n",
            "    unknown.apply {\n",
            "        outerOp()\n",
            "        item.ping()\n",
            "        o.apply {\n",
            "            item.innerOp()\n",
            "            outerOp()\n",
            "            ping()\n",
            "        }\n",
            "    }\n",
            "    o.apply {\n",
            "        i.apply {\n",
            "            innerOp()\n",
            "            outerOp()\n",
            "        }\n",
            "    }\n",
            "    \"\".apply {\n",
            "        outerOp()\n",
            "    }\n",
            "}\n",
            "fun ping() {}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Receivers.kt");
    // Unknown receiver blocks outer leaks (lines 12, 13, 17).
    assert!(!edges.iter().any(|(l, _, _)| matches!(*l, 12 | 13 | 17)));
    // External receiver `""` blocks outer leak (line 27).
    assert!(!edges.iter().any(|(l, _, _)| *l == 27));
    // Known inner receiver resolves `Outer::item`, `Inner::innerOp`, `Outer::outerOp`.
    assert!(has_edge(
        &edges,
        15,
        "src/main/kotlin/p/Receivers.kt",
        "Outer::item"
    ));
    assert!(has_edge(
        &edges,
        15,
        "src/main/kotlin/p/Receivers.kt",
        "Inner::innerOp"
    ));
    assert!(has_edge(
        &edges,
        16,
        "src/main/kotlin/p/Receivers.kt",
        "Outer::outerOp"
    ));
    // Nested known receivers fall through from `Inner` to `Outer`.
    assert!(has_edge(
        &edges,
        22,
        "src/main/kotlin/p/Receivers.kt",
        "Inner::innerOp"
    ));
    assert!(has_edge(
        &edges,
        23,
        "src/main/kotlin/p/Receivers.kt",
        "Outer::outerOp"
    ));
}

#[test]
fn non_inner_nested_classes_and_objects_do_not_capture_outer_instance() {
    let summaries = run(&[(
        "src/main/kotlin/p/Nesting.kt",
        concat!(
            "package p\n",
            "fun helper() = 1\n",
            "class Container {\n",
            "    fun helper() = 2\n",
            "    companion object {\n",
            "        const val TAG = \"c\"\n",
            "    }\n",
            "    class Nested {\n",
            "        fun f(): String {\n",
            "            helper()\n",
            "            return TAG\n",
            "        }\n",
            "        fun g() = this@Container.helper()\n",
            "    }\n",
            "    object SubObj {\n",
            "        fun f() = helper()\n",
            "    }\n",
            "    inner class Inner {\n",
            "        fun f() = helper()\n",
            "        fun g() = this@Container.helper()\n",
            "    }\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Nesting.kt");
    // Static nested class sees top-level helper and companion TAG, not Container::helper.
    assert!(has_edge(
        &edges,
        10,
        "src/main/kotlin/p/Nesting.kt",
        "helper"
    ));
    assert!(!has_edge(
        &edges,
        10,
        "src/main/kotlin/p/Nesting.kt",
        "Container::helper"
    ));
    assert!(has_edge(
        &edges,
        11,
        "src/main/kotlin/p/Nesting.kt",
        "Container::TAG"
    ));
    assert!(!edges.iter().any(|(l, _, _)| *l == 13));
    // Nested object also cannot access enclosing instance helper.
    assert!(has_edge(
        &edges,
        16,
        "src/main/kotlin/p/Nesting.kt",
        "helper"
    ));
    assert!(!has_edge(
        &edges,
        16,
        "src/main/kotlin/p/Nesting.kt",
        "Container::helper"
    ));
    // Inner class captures outer instance.
    assert!(has_edge(
        &edges,
        19,
        "src/main/kotlin/p/Nesting.kt",
        "Container::helper"
    ));
    assert!(has_edge(
        &edges,
        20,
        "src/main/kotlin/p/Nesting.kt",
        "Container::helper"
    ));
}

#[test]
fn type_params_shadow_types_and_cyclic_typealiases_terminate() {
    let summaries = run(&[(
        "src/main/kotlin/p/Types.kt",
        concat!(
            "package p\n",
            "class T { fun boom() {} }\n",
            "class Box<T>(val value: T) {\n",
            "    fun use() = value.boom()\n",
            "}\n",
            "typealias A = B\n",
            "typealias B = A\n",
            "fun cycle(a: A) {\n",
            "    a.boom()\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Types.kt");
    assert!(targets_named(&edges, "T").is_empty());
    assert!(targets_named(&edges, "T::boom").is_empty());
}

#[test]
fn visibility_tests_expect_actual_and_boolean_signatures() {
    let summaries = run(&[
        ("settings.gradle.kts", "include(\":a\", \":b\")\n"),
        ("a/build.gradle.kts", ""),
        (
            "a/src/commonMain/kotlin/p/Shared.kt",
            concat!(
                "package p\n",
                "expect fun greet(name: String): String\n",
                "internal fun secret() = 1\n",
                "fun flags(a: Boolean, b: Boolean?, vararg rest: Boolean) {}\n",
            ),
        ),
        (
            "a/src/jvmMain/kotlin/p/SharedJvm.kt",
            "package p\nactual fun greet(name: String): String = name\n",
        ),
        (
            "a/src/test/kotlin/p/SharedTest.kt",
            "package p\nfun onlyTest() = greet(\"x\")\n",
        ),
        ("b/build.gradle.kts", ""),
        (
            "b/src/main/kotlin/p/Other.kt",
            concat!(
                "package p\n",
                "fun run(): Int {\n",
                "    greet(\"hi\")\n",
                "    onlyTest()\n",
                "    return secret()\n",
                "}\n",
            ),
        ),
    ]);
    let other_edges = bound_edges(&summaries, "b/src/main/kotlin/p/Other.kt");
    // `expect` is deduplicated in favor of `actual`.
    assert!(has_edge(
        &other_edges,
        3,
        "a/src/jvmMain/kotlin/p/SharedJvm.kt",
        "greet"
    ));
    // Non-test code never binds to test declarations, and `internal` stays in module `:a`.
    assert!(!other_edges.iter().any(|(_, _, n)| n == "onlyTest"));
    assert!(!other_edges.iter().any(|(_, _, n)| n == "secret"));

    let shared = summaries
        .iter()
        .find(|s| s.file_path == "a/src/commonMain/kotlin/p/Shared.kt")
        .unwrap();
    let (_, flags_sig) = shared
        .boolean_signatures
        .iter()
        .find(|(_, sig)| sig.name == "flags")
        .expect("flags signature present");
    assert_eq!(flags_sig.arity, 3);
    assert_eq!(flags_sig.booleans, 2);
}

#[test]
fn ambiguous_overloads_and_string_interpolation() {
    let summaries = run(&[(
        "src/main/kotlin/p/Calls.kt",
        concat!(
            "package p\n",
            "fun dup(x: Int) = x\n",
            "fun dup(x: String) = x\n",
            "fun unique(x: Int) = x\n",
            "fun unique(x: Int, y: Int) = x + y\n",
            "fun use(): String {\n",
            "    dup(1)\n",
            "    val a = unique(1)\n",
            "    val b = \"unique(1) ${unique(1, 2)} $a\"\n",
            "    return b\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/Calls.kt");
    assert!(targets_named(&edges, "dup").is_empty());
    assert_eq!(targets_named(&edges, "unique"), vec![8, 9]);
}

#[test]
fn labeled_this_inside_lambda_does_not_leak_to_extension_receiver() {
    let summaries = run(&[(
        "src/main/kotlin/p/ExtLabel.kt",
        concat!(
            "package p\n",
            "class Ext { fun extOnly() {} }\n",
            "fun Ext.work(other: Any) {\n",
            "    other.apply {\n",
            "        this@other.extOnly()\n",
            "    }\n",
            "    this@work.extOnly()\n",
            "}\n",
        ),
    )]);
    let edges = bound_edges(&summaries, "src/main/kotlin/p/ExtLabel.kt");
    assert!(!has_edge(
        &edges,
        5,
        "src/main/kotlin/p/ExtLabel.kt",
        "Ext::extOnly"
    ));
    assert!(has_edge(
        &edges,
        7,
        "src/main/kotlin/p/ExtLabel.kt",
        "Ext::extOnly"
    ));
}

#[test]
fn ambiguous_other_build_candidates_return_no_edge() {
    let summaries = run(&[
        ("settings.gradle.kts", "include(\":a\", \":b\", \":c\")\n"),
        ("a/build.gradle.kts", ""),
        ("a/src/main/kotlin/p/A.kt", "package p\nfun shared() = 1\n"),
        ("b/build.gradle.kts", ""),
        ("b/src/main/kotlin/p/B.kt", "package p\nfun shared() = 2\n"),
        ("c/build.gradle.kts", ""),
        (
            "c/src/main/kotlin/p/C.kt",
            "package p\nfun call() = shared()\n",
        ),
    ]);
    let edges = bound_edges(&summaries, "c/src/main/kotlin/p/C.kt");
    assert!(targets_named(&edges, "shared").is_empty());
}

#[test]
fn bare_references_do_not_bind_to_extensions_without_receiver() {
    let summaries = run(&[
        (
            "src/main/kotlin/a/A.kt",
            concat!(
                "package a\n",
                "class Target\n",
                "fun Target.ext() = 1\n",
                "val Target.prop: Int get() = 2\n",
            ),
        ),
        (
            "src/main/kotlin/b/B.kt",
            concat!(
                "package b\n",
                "import a.Target\n",
                "import a.ext\n",
                "import a.prop\n",
                "class Host { fun ext() = 2; val prop = 3 }\n",
                "fun host(block: Host.() -> Unit) = Host().block()\n",
                "fun direct() = ext()\n",
                "fun directProp() = prop\n",
                "fun dsl() = host {\n",
                "    ext()\n",
                "    prop\n",
                "}\n",
                "fun onTarget(t: Target) = t.ext()\n",
                "fun onTargetProp(t: Target) = t.prop\n",
                "fun Target.inExt() = ext()\n",
                "fun scopeFn(t: Target) = t.apply { ext() }\n",
            ),
        ),
    ]);
    let edges = bound_edges(&summaries, "src/main/kotlin/b/B.kt");
    assert_eq!(targets_named(&edges, "ext"), vec![13, 15, 16]);
    assert_eq!(targets_named(&edges, "prop"), vec![14]);
}

#[test]
fn external_extension_receivers_check_package_qualifiers_and_nullability() {
    let summaries = run(&[
        (
            "src/main/kotlin/a/A.kt",
            concat!(
                "package a\n",
                "fun com.foo.Bar.barExt() = 1\n",
                "fun com.foo.Tag.tagExt() = 2\n",
                "fun com.foo.Tag?.optTagExt() = 3\n",
            ),
        ),
        (
            "src/main/kotlin/b/WrongPkg.kt",
            concat!(
                "package b\n",
                "import a.barExt\n",
                "import a.tagExt\n",
                "import org.other.Bar\n",
                "interface Tag\n",
                "class Item : Tag\n",
                "fun wrongPkg(x: Bar) = x.barExt()\n",
                "fun wsTagNonNull(x: Item) = x.tagExt()\n",
                "fun wsTagNull(x: Item?) = x?.tagExt()\n",
            ),
        ),
        (
            "src/main/kotlin/c/Unqualified.kt",
            concat!(
                "package c\n",
                "import a.barExt\n",
                "fun unqual(x: Bar) = x.barExt()\n",
            ),
        ),
        (
            "src/main/kotlin/d/AliasMatch.kt",
            concat!(
                "package d\n",
                "import a.barExt\n",
                "import com.foo.Bar as MyBar\n",
                "fun match(x: MyBar) = x.barExt()\n",
            ),
        ),
        (
            "src/main/kotlin/e/ExtSuper.kt",
            concat!(
                "package e\n",
                "import a.optTagExt\n",
                "import a.tagExt\n",
                "import com.foo.Tag\n",
                "open class ExtBase : Tag\n",
                "class ExtItem : ExtBase\n",
                "fun nonNullOk(x: ExtItem) = x.tagExt()\n",
                "fun nullBlocked(x: ExtItem?) = x?.tagExt()\n",
                "fun nullableOk(x: ExtItem?) = x?.optTagExt()\n",
            ),
        ),
    ]);
    let wrong = bound_edges(&summaries, "src/main/kotlin/b/WrongPkg.kt");
    assert!(targets_named(&wrong, "barExt").is_empty());
    assert!(targets_named(&wrong, "tagExt").is_empty());

    let unqual = bound_edges(&summaries, "src/main/kotlin/c/Unqualified.kt");
    assert!(targets_named(&unqual, "barExt").is_empty());

    let alias = bound_edges(&summaries, "src/main/kotlin/d/AliasMatch.kt");
    assert_eq!(targets_named(&alias, "barExt"), vec![4]);

    let sup = bound_edges(&summaries, "src/main/kotlin/e/ExtSuper.kt");
    assert_eq!(targets_named(&sup, "tagExt"), vec![7]);
    assert_eq!(targets_named(&sup, "optTagExt"), vec![9]);
}

#[test]
fn anonymous_objects_and_local_classes_shadow_without_leaking() {
    let summaries = run(&[
        (
            "src/main/kotlin/a/A.kt",
            "package a\nfun helper() = 1\nval f = 2\n",
        ),
        (
            "src/main/kotlin/b/B.kt",
            concat!(
                "package b\n",
                "import a.f\n",
                "import a.helper\n",
                "fun anonFn() = object {\n",
                "    fun helper() = 2\n",
                "    fun run() = helper()\n",
                "}\n",
                "fun localClassFn() {\n",
                "    class L {\n",
                "        fun helper() = 2\n",
                "        fun run() = helper()\n",
                "    }\n",
                "}\n",
                "fun localClassCtor() {\n",
                "    class P(val helper: Int) {\n",
                "        fun run() = helper\n",
                "    }\n",
                "}\n",
                "fun anonFwdProp() = object {\n",
                "    fun run() = f\n",
                "    val f = 2\n",
                "}\n",
                "fun afterAnon(): Int {\n",
                "    val o = object {\n",
                "        fun helper() = 2\n",
                "        val f = 3\n",
                "    }\n",
                "    return helper() + f\n",
                "}\n",
                "fun extMemberDoesNotShadow() = object {\n",
                "    fun String.helper() = 2\n",
                "    fun run() = helper()\n",
                "}\n",
            ),
        ),
    ]);
    let edges = bound_edges(&summaries, "src/main/kotlin/b/B.kt");
    assert_eq!(targets_named(&edges, "helper"), vec![28, 32]);
    assert_eq!(targets_named(&edges, "f"), vec![28]);
}

#[test]
fn gradle_semicolon_and_multiline_groovy_includes_isolate_internal() {
    for (settings_name, settings_text) in [
        ("settings.gradle.kts", "include(\":a\"); include(\":b\")\n"),
        ("settings.gradle", "include ':a',\n    ':b'\n"),
    ] {
        let summaries = run(&[
            (settings_name, settings_text),
            (
                "src/main/kotlin/p/Root.kt",
                "package p\nimport q.secret\nfun rootOp() = secret()\n",
            ),
            (
                "b/src/main/kotlin/q/B.kt",
                "package q\nimport p.rootOp\ninternal fun secret() = rootOp()\n",
            ),
        ]);
        let root_edges = bound_edges(&summaries, "src/main/kotlin/p/Root.kt");
        assert!(
            targets_named(&root_edges, "secret").is_empty(),
            "{settings_name} leaked internal symbol"
        );
    }
}

#[test]
fn expect_actual_deduplicates_matching_boolean_trap_without_suppressing_others() {
    let summaries = run(&[
        (
            "src/commonMain/kotlin/p/Shared.kt",
            concat!(
                "package p\n",
                "expect fun matched(a: Boolean, b: Boolean, c: Boolean)\n",
                "expect fun ktBool(a: kotlin.Boolean, b: Boolean, c: Boolean)\n",
                "expect fun unmatched(a: Boolean, b: Boolean, c: Boolean)\n",
                "expect fun overload(a: Boolean, b: Boolean, c: Boolean)\n",
                "expect fun Foo.extMatched(a: Boolean, b: Boolean, c: Boolean)\n",
                "fun matched(a: Boolean, b: Boolean, c: Boolean, d: Int) {}\n",
                "fun unrelated(a: Boolean, b: Boolean, c: Boolean) {}\n",
            ),
        ),
        (
            "src/jvmMain/kotlin/p/SharedJvm.kt",
            concat!(
                "package p\n",
                "actual fun matched(a: Boolean, b: Boolean, c: Boolean) {}\n",
                "actual fun ktBool(a: Boolean, b: Boolean, c: Boolean) {}\n",
                "actual fun overload(a: Int, b: Int, c: Int) {}\n",
                "actual fun Bar.extMatched(a: Boolean, b: Boolean, c: Boolean) {}\n",
            ),
        ),
    ]);
    let common = summaries
        .iter()
        .find(|s| s.file_path == "src/commonMain/kotlin/p/Shared.kt")
        .unwrap();
    let common_sigs: Vec<(&str, usize, usize)> = common
        .boolean_signatures
        .iter()
        .map(|(_, sig)| (sig.name.as_str(), sig.arity, sig.booleans))
        .collect();
    assert_eq!(
        common_sigs,
        vec![
            ("unmatched", 3, 3),
            ("overload", 3, 3),
            ("extMatched", 3, 3),
            ("matched", 4, 3),
            ("unrelated", 3, 3),
        ]
    );
    let jvm = summaries
        .iter()
        .find(|s| s.file_path == "src/jvmMain/kotlin/p/SharedJvm.kt")
        .unwrap();
    let jvm_sigs: Vec<(&str, usize, usize)> = jvm
        .boolean_signatures
        .iter()
        .map(|(_, sig)| (sig.name.as_str(), sig.arity, sig.booleans))
        .collect();
    assert_eq!(
        jvm_sigs,
        vec![
            ("matched", 3, 3),
            ("ktBool", 3, 3),
            ("overload", 3, 0),
            ("extMatched", 3, 3),
        ]
    );
}
