use crate::model::{Language, Tree};
use crate::treesitter::experimental::{Project, Source};
use crate::treesitter::summary::{FileSummary, RawRefKind};

fn run_dart_analysis(files: &[(&str, &str)]) -> Vec<FileSummary> {
    let sources: Vec<Source> = files
        .iter()
        .map(|(path, text)| Source {
            path: (*path).to_owned(),
            text: (*text).to_owned(),
        })
        .collect();
    let mut tree = Tree::default();
    let mut summaries = Vec::new();
    let languages = [Language::Dart];
    let mut project = Project {
        tree: &mut tree,
        summaries: &mut summaries,
        languages: &languages,
        warnings: 0,
    };
    super::analyze(&sources, &mut project).expect("dart analysis succeeds");
    summaries
}

fn bound_ref_lines(
    summaries: &[FileSummary],
    from_path: &str,
    target_path: &str,
    target_name: &str,
) -> Vec<u32> {
    let target_file = summaries
        .iter()
        .position(|s| s.file_path == target_path)
        .expect("target file exists");
    let target_decl = summaries[target_file]
        .decls
        .iter()
        .position(|d| d.name == target_name)
        .and_then(|idx| u32::try_from(idx).ok())
        .expect("target decl exists");
    let from = summaries
        .iter()
        .find(|s| s.file_path == from_path)
        .expect("source file exists");
    let mut lines: Vec<u32> = from
        .refs
        .iter()
        .filter_map(|r| match r.kind {
            RawRefKind::Bound { file, decl } if file == target_file && decl.0 == target_decl => {
                Some(r.line)
            }
            _ => None,
        })
        .collect();
    lines.sort_unstable();
    lines
}

#[test]
fn dynamic_and_reassigned_calls_do_not_falsely_bind() {
    let src = r#"
class Service {
  Service();
  Service.named();
  static dynamic makeDynamic() => Service();
  void run() {}
}

void helper() {}

void caller(dynamic param, Object obj) {
  param.run();
  obj.run();
  dynamic dynVar = Service();
  dynVar.run();
  Object objVar = Service();
  objVar.run();
  var fromStatic = Service.makeDynamic();
  fromStatic.run();
  var reassigned = Service();
  reassigned = param;
  reassigned.run();
  var typed = Service();
  typed.run();
  var fromCtor = Service.named();
  fromCtor.run();
  dynamic helper = () {};
  helper();
  param.helper();
  (param as dynamic).run();
  this.helper();
  super.run();
}
"#;
    let summaries = run_dart_analysis(&[("pubspec.yaml", "name: app\n"), ("lib/main.dart", src)]);
    let run_lines = bound_ref_lines(&summaries, "lib/main.dart", "lib/main.dart", "Service::run");
    // Only `typed.run()` (line 24) and `fromCtor.run()` (line 26) should bind.
    assert_eq!(
        run_lines,
        vec![24, 26],
        "unexpected Service::run refs: {run_lines:?}"
    );
    let helper_lines = bound_ref_lines(&summaries, "lib/main.dart", "lib/main.dart", "helper");
    assert!(
        helper_lines.is_empty(),
        "shadowed/dynamic/member helper calls must not bind: {helper_lines:?}"
    );
    assert!(
        !bound_ref_lines(
            &summaries,
            "lib/main.dart",
            "lib/main.dart",
            "Service::makeDynamic"
        )
        .is_empty()
    );
    assert!(
        !bound_ref_lines(
            &summaries,
            "lib/main.dart",
            "lib/main.dart",
            "Service::named"
        )
        .is_empty()
    );
}

#[test]
fn enclosing_members_shadow_top_level_and_keep_member_calls_distinct() {
    let src = r#"
void ping() {}
class Box {
  void ping() {}
  void useLocal() {
    ping();
  }
}
void top() {
  ping();
}
"#;
    let summaries = run_dart_analysis(&[("pubspec.yaml", "name: app\n"), ("lib/main.dart", src)]);
    let ping_lines = bound_ref_lines(&summaries, "lib/main.dart", "lib/main.dart", "ping");
    assert_eq!(ping_lines, vec![10]);
}

#[test]
fn static_escaped_imports_bind_while_conditional_and_interpolated_do_not() {
    let dep = "void target() {}\nclass Api { static void call() {} }\n";
    let main = r#"
import '\u{74}arget.dart' as dep;
import 'cond.dart' if (dart.library.io) 'cond_io.dart' as cond;
import 'dyn_$name.dart';

void run(dynamic dep2) {
  dep.target();
  dep.Api.call();
  cond.target();
  dep2.target();
}
void shadow(dynamic dep) {
  dep.target();
}
"#;
    let summaries = run_dart_analysis(&[
        ("pubspec.yaml", "name: app\n"),
        ("lib/target.dart", dep),
        ("lib/cond.dart", dep),
        ("lib/cond_io.dart", dep),
        ("lib/main.dart", main),
    ]);
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/target.dart", "target"),
        vec![7]
    );
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/target.dart", "Api::call"),
        vec![8]
    );
    assert!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/cond.dart", "target").is_empty(),
        "conditional import must not bind"
    );
    assert!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/cond_io.dart", "target").is_empty(),
        "conditional import fallback must not bind"
    );
}

#[test]
fn inherited_and_unnamed_extension_members_shadow_imports_conservatively() {
    let base = r#"
class Base {
  int run() => 1;
  int get val => 2;
  int _secret() => 3;
}
mixin Mix on Base {
  int mixFn() => 4;
}
abstract class IFace {
  int ifaceFn();
}
class Box {
  int boxFn() => 5;
}
"#;
    let dep = r#"
int run() => 10;
int val() => 11;
int mixFn() => 12;
int ifaceFn() => 13;
int boxFn() => 14;
int helper() => 15;
int extVal() => 16;
"#;
    let main = r#"
import 'base.dart';
import 'dep.dart';

int _secret() => 99;

class Child extends Base with Mix implements IFace {
  int go() => run() + val + mixFn() + ifaceFn() + _secret();
  static int staticGo() => run();
  factory Child.make() {
    run();
    return Child();
  }
}

class GrandChild extends Child {
  int deep() => run();
}

extension type Wrap(Base inner) implements Base {
  int go() => run();
}

extension type PlainWrap(Base inner) {
  int go() => run();
}

extension NamedExt on Box {
  int go() => boxFn();
}

extension on Box {
  int helper() => 1;
  int get extVal => 2;
  int go() => helper() + extVal + boxFn();
}

extension<Box> on Box {
  int go() => boxFn();
}
"#;
    let summaries = run_dart_analysis(&[
        ("pubspec.yaml", "name: app\n"),
        ("lib/base.dart", base),
        ("lib/dep.dart", dep),
        ("lib/main.dart", main),
    ]);
    // Only staticGo (line 9), factory make (line 11), PlainWrap (line 25),
    // and generic type-param extension<Box> (line 39) should bind to dep.dart.
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "run"),
        vec![9, 11, 25]
    );
    assert!(bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "val").is_empty());
    assert!(bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "mixFn").is_empty());
    assert!(bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "ifaceFn").is_empty());
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "boxFn"),
        vec![39]
    );
    assert!(bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "helper").is_empty());
    assert!(bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "extVal").is_empty());
    // Cross-library private Base._secret must not shadow lib/main.dart's own _secret().
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/main.dart", "_secret"),
        vec![8]
    );
}

#[test]
fn unprefixed_conditional_imports_and_exports_taint_conservatively() {
    let cond_stub = "int target() => 1;\n";
    let cond_io = "int target() => 2;\n";
    let dep = "int target() => 3;\nint other() => 4;\n";
    let main_resolved = r#"
import 'cond.dart' if (dart.library.io) 'cond_io.dart';
import 'dep.dart';
int localFn() => 5;
int go() => target() + other() + localFn();
"#;
    let main_unknown_show = r#"
import 'cond.dart' if (dart.library.io) 'dart:io' show target;
import 'dep.dart';
int localFn() => 5;
int go() => target() + other() + localFn();
"#;
    let barrel_resolved = r#"
export 'cond.dart' if (dart.library.io) 'cond_io.dart';
export 'dep.dart';
int barrelLocal() => 6;
"#;
    let barrel_unknown = r#"
export 'cond.dart' if (dart.library.io) 'dart:io';
export 'dep.dart';
int barrelLocal() => 6;
"#;
    let barrel_reexport = "export 'barrel_unknown.dart';\n";
    let use_barrel_resolved = r#"
import 'barrel_resolved.dart';
int go() => target() + other() + barrelLocal();
"#;
    let use_barrel_unknown = r#"
import 'barrel_reexport.dart';
import 'barrel_unknown.dart' as b;
int go() => target() + other() + barrelLocal() + b.target() + b.barrelLocal();
"#;
    let summaries = run_dart_analysis(&[
        ("pubspec.yaml", "name: app\n"),
        ("lib/cond.dart", cond_stub),
        ("lib/cond_io.dart", cond_io),
        ("lib/dep.dart", dep),
        ("lib/main_resolved.dart", main_resolved),
        ("lib/main_unknown_show.dart", main_unknown_show),
        ("lib/barrel_resolved.dart", barrel_resolved),
        ("lib/barrel_unknown.dart", barrel_unknown),
        ("lib/barrel_reexport.dart", barrel_reexport),
        ("lib/use_barrel_resolved.dart", use_barrel_resolved),
        ("lib/use_barrel_unknown.dart", use_barrel_unknown),
    ]);
    assert!(
        bound_ref_lines(
            &summaries,
            "lib/main_resolved.dart",
            "lib/dep.dart",
            "target"
        )
        .is_empty()
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/main_resolved.dart",
            "lib/dep.dart",
            "other"
        ),
        vec![5]
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/main_resolved.dart",
            "lib/main_resolved.dart",
            "localFn"
        ),
        vec![5]
    );
    assert!(
        bound_ref_lines(
            &summaries,
            "lib/main_unknown_show.dart",
            "lib/dep.dart",
            "target"
        )
        .is_empty()
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/main_unknown_show.dart",
            "lib/dep.dart",
            "other"
        ),
        vec![5]
    );
    assert!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_resolved.dart",
            "lib/dep.dart",
            "target"
        )
        .is_empty()
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_resolved.dart",
            "lib/dep.dart",
            "other"
        ),
        vec![3]
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_resolved.dart",
            "lib/barrel_resolved.dart",
            "barrelLocal"
        ),
        vec![3]
    );
    assert!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_unknown.dart",
            "lib/dep.dart",
            "target"
        )
        .is_empty()
    );
    assert!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_unknown.dart",
            "lib/dep.dart",
            "other"
        )
        .is_empty()
    );
    assert_eq!(
        bound_ref_lines(
            &summaries,
            "lib/use_barrel_unknown.dart",
            "lib/barrel_unknown.dart",
            "barrelLocal"
        ),
        vec![4]
    );
}

#[test]
fn constructor_initializers_bind_calls_and_respect_param_shadowing() {
    let dep = r#"
int fb() => 1;
bool ok() => true;
String msg() => 'bad';
int shadowed(int v) => v;
"#;
    let main = r#"
import 'dep.dart';
class Base {
  Base(int v);
}
class A extends Base {
  final int x;
  A() : x = fb(), assert(ok(), msg()), super(fb()) {}
  A.semi() : this.x = fb();
  A.redir() : this.semi();
  A.redirArg() : super(fb());
  A.shadow(int Function() fb) : x = fb(), super(0);
  A.thisShadow(this.x) : assert(ok()) {}
}
class B {
  final int x;
  B(int v) : x = v;
  B.redir() : this(fb());
}
"#;
    let summaries = run_dart_analysis(&[
        ("pubspec.yaml", "name: app\n"),
        ("lib/dep.dart", dep),
        ("lib/main.dart", main),
    ]);
    // fb() on lines 8 (twice), 9, 11, 18; NOT line 12 (shadowed by parameter `fb`).
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "fb"),
        vec![8, 9, 11, 18]
    );
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "ok"),
        vec![8, 13]
    );
    assert_eq!(
        bound_ref_lines(&summaries, "lib/main.dart", "lib/dep.dart", "msg"),
        vec![8]
    );
}
