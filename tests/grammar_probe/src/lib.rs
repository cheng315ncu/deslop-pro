//! Standalone probe crate validating pinned Tree-sitter grammars for C, C++, Dart, and Kotlin.

use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor, QueryError, Tree};

/// Parse `source` with `language`, panicking if language setup or parsing fails.
pub fn parse(language: &Language, source: &str) -> Tree {
    let mut parser = Parser::new();
    parser
        .set_language(language)
        .expect("grammar ABI should be compatible with tree-sitter 0.25.10");
    parser
        .parse(source, None)
        .expect("parser should return a tree")
}

/// Compile a Tree-sitter query string against `language`.
pub fn compile_query(language: &Language, query_source: &str) -> Result<Query, QueryError> {
    Query::new(language, query_source)
}

/// Extract `@decl.name` captures from valid `source` in deterministic byte order.
pub fn extract_names(language: &Language, query_source: &str, source: &str) -> Vec<String> {
    let tree = parse(language, source);
    assert!(
        !tree.root_node().has_error(),
        "expected error-free parse, got: {}",
        tree.root_node().to_sexp()
    );

    let query = compile_query(language, query_source).expect("query should compile");
    let Some(name_index) = query.capture_index_for_name("decl.name") else {
        return Vec::new();
    };

    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, tree.root_node(), source.as_bytes());
    let mut hits = Vec::new();

    while let Some(m) = matches.next() {
        for capture in m.captures {
            if capture.index == name_index {
                let node = capture.node;
                hits.push((
                    node.start_byte(),
                    node.end_byte(),
                    source[node.byte_range()].to_owned(),
                ));
            }
        }
    }

    hits.sort_unstable();
    hits.dedup();
    hits.into_iter().map(|(_, _, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Probe {
        name: &'static str,
        language: Language,
        valid_source: &'static str,
        invalid_source: &'static str,
        query: &'static str,
        expected_names: &'static [&'static str],
    }

    fn c_probe() -> Probe {
        Probe {
            name: "c",
            language: tree_sitter_c::LANGUAGE.into(),
            valid_source: r#"
#include <stddef.h>

typedef unsigned long size_alias;

enum Status {
    STATUS_OK = 0,
    STATUS_ERR = 1,
};

struct Buffer {
    int *data;
    size_alias len;
};

static int sum_buffer(const struct Buffer *buf) {
    int total = 0;
    for (size_alias i = 0; i < buf->len; ++i) {
        total += buf->data[i];
    }
    return total;
}

int *find_slot(struct Buffer *buf, int target) {
    for (size_alias i = 0; i < buf->len; ++i) {
        if (buf->data[i] == target) {
            return &buf->data[i];
        }
    }
    return NULL;
}
"#,
            invalid_source: r#"
int broken(int x {
    return x + ;
}
"#,
            query: r#"
(struct_specifier
  name: (type_identifier) @decl.name
  body: (field_declaration_list))
(enum_specifier
  name: (type_identifier) @decl.name
  body: (enumerator_list))
(type_definition
  declarator: (type_identifier) @decl.name)
(function_definition
  declarator: (function_declarator
    declarator: (identifier) @decl.name))
(function_definition
  declarator: (pointer_declarator
    declarator: (function_declarator
      declarator: (identifier) @decl.name)))
"#,
            expected_names: &["size_alias", "Status", "Buffer", "sum_buffer", "find_slot"],
        }
    }

    fn cpp_probe() -> Probe {
        Probe {
            name: "cpp",
            language: tree_sitter_cpp::LANGUAGE.into(),
            valid_source: r#"
#include <vector>

namespace probe {

enum class Mode {
    Fast,
    Safe,
};

struct Point {
    int x;
    int y;
};

class Counter {
public:
    int get() const {
        return total_;
    }

    void reset();

private:
    int total_ = 0;
};

void Counter::reset() {
    total_ = 0;
}

template <typename T>
T identity(T value) {
    return value;
}

} // namespace probe
"#,
            invalid_source: r#"
namespace broken {
class Widget {
public:
    int run( {
        return ;
};
"#,
            query: r#"
(namespace_definition
  name: (namespace_identifier) @decl.name)
(class_specifier
  name: (type_identifier) @decl.name
  body: (field_declaration_list))
(struct_specifier
  name: (type_identifier) @decl.name
  body: (field_declaration_list))
(enum_specifier
  name: (type_identifier) @decl.name
  body: (enumerator_list))
(function_definition
  declarator: (function_declarator
    declarator: [(identifier) (field_identifier)] @decl.name))
(function_definition
  declarator: (function_declarator
    declarator: (qualified_identifier
      name: (identifier) @decl.name)))
"#,
            expected_names: &[
                "probe", "Mode", "Point", "Counter", "get", "reset", "identity",
            ],
        }
    }

    fn dart_probe() -> Probe {
        Probe {
            name: "dart",
            language: tree_sitter_dart::LANGUAGE.into(),
            valid_source: r#"
part 'extra.dart';

enum Status {
  ok,
  failed,
}

mixin Logging {
  void log(String message) {
    print(message);
  }
}

class Greeter with Logging {
  final String prefix;

  Greeter(this.prefix);

  String greet(String target) {
    final text = '$prefix, $target';
    log(text);
    return text;
  }
}

extension StatusLabel on Status {
  String label() => name;
}

Future<String> loadGreeting(String target) async {
  final (prefix, _) = ('hello', 1);
  final greeter = Greeter(prefix);
  return await Future.value(greeter.greet(target));
}
"#,
            invalid_source: r#"
class Broken {
  String run( {
    return ;
}
"#,
            query: r#"
(class_declaration
  name: (identifier) @decl.name)
(mixin_declaration
  name: (identifier) @decl.name)
(enum_declaration
  name: (identifier) @decl.name)
(extension_declaration
  name: (identifier) @decl.name)
(function_signature
  name: (identifier) @decl.name)
"#,
            expected_names: &[
                "Status",
                "Logging",
                "log",
                "Greeter",
                "greet",
                "StatusLabel",
                "label",
                "loadGreeting",
            ],
        }
    }

    fn kotlin_probe() -> Probe {
        Probe {
            name: "kotlin",
            language: tree_sitter_kotlin_codanna::LANGUAGE.into(),
            valid_source: r#"
package sample.probe

import kotlin.collections.List as Items

typealias ItemId = String

interface Greeter {
    fun greet(name: String): String
}

object Defaults {
    const val PREFIX: String = "hello"
}

data class User(val id: ItemId, val label: String)

class ConsoleGreeter(private val prefix: String = Defaults.PREFIX) : Greeter {
    override fun greet(name: String): String = "$prefix, $name"
}

fun Items<User>.labels() = map { it.label }

fun formatGreeting(user: User, greeter: Greeter): String {
    return greeter.greet(user.label)
}
"#,
            invalid_source: r#"
class Broken(val x: Int {
    fun bad( =
}
"#,
            query: r#"
(type_alias
  (type_identifier) @decl.name)
(class_declaration
  (type_identifier) @decl.name)
(object_declaration
  (type_identifier) @decl.name)
(function_declaration
  (simple_identifier) @decl.name)
"#,
            expected_names: &[
                "ItemId",
                "Greeter",
                "greet",
                "Defaults",
                "User",
                "ConsoleGreeter",
                "greet",
                "labels",
                "formatGreeting",
            ],
        }
    }

    fn assert_valid_syntax(probe: &Probe) {
        let tree = parse(&probe.language, probe.valid_source);
        assert!(
            !tree.root_node().has_error(),
            "{}: valid source produced parse errors: {}",
            probe.name,
            tree.root_node().to_sexp()
        );
        assert!(
            tree.root_node().child_count() > 0,
            "{}: expected non-empty syntax tree",
            probe.name
        );
    }

    fn assert_invalid_syntax(probe: &Probe) {
        let tree = parse(&probe.language, probe.invalid_source);
        assert!(
            tree.root_node().has_error(),
            "{}: invalid source unexpectedly parsed without errors: {}",
            probe.name,
            tree.root_node().to_sexp()
        );
    }

    fn assert_query_compiles(probe: &Probe) {
        let query = compile_query(&probe.language, probe.query)
            .unwrap_or_else(|err| panic!("{}: query failed to compile: {err}", probe.name));
        assert!(
            query.capture_index_for_name("decl.name").is_some(),
            "{}: query must define @decl.name capture",
            probe.name
        );
    }

    fn assert_extracts_names(probe: &Probe) {
        let actual = extract_names(&probe.language, probe.query, probe.valid_source);
        assert_eq!(
            actual, probe.expected_names,
            "{}: extracted names mismatch",
            probe.name
        );
    }

    #[test]
    fn c_valid_syntax() {
        assert_valid_syntax(&c_probe());
    }

    #[test]
    fn c_invalid_syntax() {
        assert_invalid_syntax(&c_probe());
    }

    #[test]
    fn c_query_compiles() {
        assert_query_compiles(&c_probe());
    }

    #[test]
    fn c_extracts_declaration_names() {
        assert_extracts_names(&c_probe());
    }

    #[test]
    fn cpp_valid_syntax() {
        assert_valid_syntax(&cpp_probe());
    }

    #[test]
    fn cpp_invalid_syntax() {
        assert_invalid_syntax(&cpp_probe());
    }

    #[test]
    fn cpp_query_compiles() {
        assert_query_compiles(&cpp_probe());
    }

    #[test]
    fn cpp_extracts_declaration_names() {
        assert_extracts_names(&cpp_probe());
    }

    #[test]
    fn dart_valid_syntax() {
        assert_valid_syntax(&dart_probe());
    }

    #[test]
    fn dart_invalid_syntax() {
        assert_invalid_syntax(&dart_probe());
    }

    #[test]
    fn dart_query_compiles() {
        assert_query_compiles(&dart_probe());
    }

    #[test]
    fn dart_extracts_declaration_names() {
        assert_extracts_names(&dart_probe());
    }

    #[test]
    fn kotlin_valid_syntax() {
        assert_valid_syntax(&kotlin_probe());
    }

    #[test]
    fn kotlin_invalid_syntax() {
        assert_invalid_syntax(&kotlin_probe());
    }

    #[test]
    fn kotlin_query_compiles() {
        assert_query_compiles(&kotlin_probe());
    }

    #[test]
    fn kotlin_extracts_declaration_names() {
        assert_extracts_names(&kotlin_probe());
    }
}
