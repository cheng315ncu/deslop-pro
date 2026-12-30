#[path = "silent_fallback/go.rs"]
mod go;
#[path = "silent_fallback/rust.rs"]
mod rust;

use tree_sitter::Node;

use crate::model::{CodeSite, Language};
use crate::treesitter::query::ScopeIndex;
use crate::treesitter::summary::ModuleScope;

pub(super) fn scan(
    root: Node<'_>,
    source: &str,
    language: Language,
    test: bool,
    index: &ScopeIndex,
    offset: usize,
    line_offset: u32,
) -> Vec<(ModuleScope, CodeSite)> {
    if test {
        return Vec::new();
    }
    let nodes = descendants(root);
    let found = match language {
        Language::Kotlin | Language::Dart | Language::C | Language::Cpp => Vec::new(),
        Language::Go => go::find(&nodes, source),
        Language::Rust => rust::find(&nodes, source),
        Language::Python | Language::TypeScript => handlers(&nodes, source, language),
    };
    super::error_sites::collect(found, source, language, index, offset, line_offset)
}

type Finding<'a> = (Node<'a>, &'static str, &'static str);

fn descendants(root: Node<'_>) -> Vec<Node<'_>> {
    let mut result = Vec::new();
    let mut cursor = root.walk();
    loop {
        if cursor.node().is_named() && !cursor.node().is_extra() {
            result.push(cursor.node());
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return result;
            }
        }
    }
}

fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|node| !node.is_extra())
        .collect()
}

fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    node.utf8_text(source.as_bytes()).unwrap_or_default()
}

fn caught<'a>(node: Node<'a>, source: &str) -> Option<(Node<'a>, Node<'a>)> {
    let callee = node.child_by_field_name("function")?;
    let property = callee.child_by_field_name("property")?;
    if callee.kind() != "member_expression" || text(property, source) != "catch" {
        return None;
    }
    let args = children(node.child_by_field_name("arguments")?);
    let [callback] = args.as_slice() else {
        return None;
    };
    if !matches!(callback.kind(), "arrow_function" | "function_expression") {
        return None;
    }
    Some((property, callback.child_by_field_name("body")?))
}

fn returned(body: Node<'_>) -> Option<Node<'_>> {
    match body.kind() {
        "block" | "statement_block" | "statement_list" => {
            let statements = children(body);
            let [statement] = statements.as_slice() else {
                return None;
            };
            returned(*statement)
        }
        "return_expression" | "return_statement" => body.named_child(0),
        _ => None,
    }
}

fn literal(node: Node<'_>) -> bool {
    match node.kind() {
        "null"
        | "none"
        | "true"
        | "false"
        | "nil"
        | "number"
        | "integer"
        | "float"
        | "int_literal"
        | "rune_literal"
        | "integer_literal"
        | "boolean_literal"
        | "float_literal"
        | "char_literal"
        | "string_literal"
        | "raw_string_literal"
        | "interpreted_string_literal" => true,
        "string" => !children(node)
            .iter()
            .any(|node| node.kind() == "interpolation"),
        "array" | "object" | "list" | "dictionary" | "tuple" | "literal_value"
        | "array_expression" | "tuple_expression" => children(node).is_empty(),
        "expression_list" => children(node).into_iter().all(literal),
        "composite_literal" => node.child_by_field_name("body").is_some_and(literal),
        "unary_expression" => children(node).into_iter().all(literal),
        "parenthesized_expression" => matches!(&children(node)[..], [inner] if literal(*inner)),
        _ => false,
    }
}

fn broad_python(node: Node<'_>, source: &str) -> bool {
    node.child_by_field_name("value").is_none_or(|exception| {
        let exception = if exception.kind() == "as_pattern" {
            exception.named_child(0).unwrap_or(exception)
        } else {
            exception
        };
        let broad = |name: Node<'_>| {
            matches!(
                text(name, source),
                "Exception"
                    | "BaseException"
                    | "OSError"
                    | "builtins.Exception"
                    | "builtins.BaseException"
                    | "builtins.OSError"
            )
        };
        if matches!(exception.kind(), "tuple" | "list") {
            children(exception).into_iter().any(broad)
        } else {
            broad(exception)
        }
    })
}

fn handlers<'a>(nodes: &[Node<'a>], source: &str, lang: Language) -> Vec<Finding<'a>> {
    nodes
        .iter()
        .filter_map(|&node| {
            let (site, body, implicit) = match (lang, node.kind()) {
                (Language::Python, "except_clause") if broad_python(node, source) => (
                    node,
                    children(node)
                        .into_iter()
                        .find(|child| child.kind() == "block")?,
                    false,
                ),
                (Language::TypeScript, "catch_clause") => {
                    (node, node.child_by_field_name("body")?, false)
                }
                (Language::TypeScript, "call_expression") => {
                    let (site, body) = caught(node, source)?;
                    (site, body, body.kind() != "statement_block")
                }
                _ => return None,
            };
            let value = if implicit { body } else { returned(body)? };
            let undefined = matches!(value.kind(), "undefined" | "identifier")
                && text(value, source) == "undefined";
            (literal(value) || undefined).then_some((
                site,
                "fallback",
                "A broad error handler substitutes a default value",
            ))
        })
        .collect()
}
