use std::collections::HashSet;

use super::super::error_rust::{called, method, result_type, trace_result};
use tree_sitter::Node;

use super::{Finding, children, literal, returned, text};

/// The functions of a file that return a `Result`, and whether the file
/// declares its own `parse` that does not, so `.parse()` may not be `str::parse`.
struct Declared<'a> {
    results: HashSet<&'a str>,
    own_parse: bool,
}

fn declared_results<'a>(nodes: &[Node<'_>], source: &'a str) -> Declared<'a> {
    let mut declared = Declared {
        results: HashSet::new(),
        own_parse: false,
    };
    for node in nodes {
        if node.kind() != "function_item" {
            continue;
        }
        let Some(name) = node.child_by_field_name("name") else {
            continue;
        };
        let name = text(name, source);
        let fallible = node
            .child_by_field_name("return_type")
            .is_some_and(|result| result_type(text(result, source)));
        if fallible {
            declared.results.insert(name);
        } else if name == "parse" {
            declared.own_parse = true;
        }
    }
    declared
}

fn known_result(node: Node<'_>, names: &Declared<'_>, source: &str) -> bool {
    trace_result(
        node,
        source,
        |call, _, name| {
            name == "parse"
                && (!names.own_parse
                    || call
                        .child_by_field_name("function")
                        .is_some_and(|callee| callee.kind() == "generic_function"))
        },
        |_, _, target| names.results.contains(target) || target == "env::var",
    )
}

fn err_pattern(node: Node<'_>, source: &str) -> bool {
    node.kind() == "tuple_struct_pattern"
        && node
            .child_by_field_name("type")
            .is_some_and(|name| text(name, source).rsplit("::").next() == Some("Err"))
}

fn error_arm<'a>(node: Node<'a>, source: &str) -> Option<Node<'a>> {
    let pattern = node.child_by_field_name("pattern")?;
    if pattern.child_by_field_name("condition").is_some()
        || !pattern
            .named_child(0)
            .is_some_and(|pattern| err_pattern(pattern, source))
    {
        return None;
    }
    node.child_by_field_name("value")
}

fn default_value(node: Node<'_>, source: &str) -> bool {
    let node = returned(node).unwrap_or(node);
    if literal(node) {
        return true;
    }
    if node.kind() == "block" {
        let body = children(node);
        return matches!(&body[..], [value] if value.kind() != "block" && default_value(*value, source));
    }
    if node.kind() == "macro_invocation" {
        let parts = children(node);
        return matches!(&parts[..], [name, args] if text(*name, source) == "vec"
            && children(*args).is_empty() && text(*args, source).len() == 2);
    }
    let Some(callee) = called(node) else {
        return false;
    };
    matches!(
        text(callee, source),
        "Vec::new"
            | "String::new"
            | "HashMap::new"
            | "HashSet::new"
            | "BTreeMap::new"
            | "BTreeSet::new"
            | "Default::default"
    ) && node
        .child_by_field_name("arguments")
        .is_some_and(|args| children(args).is_empty())
}

fn erased_result(mut node: Node<'_>, known: &Declared<'_>, source: &str) -> bool {
    while let Some((receiver, name)) = method(node, source) {
        match name {
            "ok" => return known_result(receiver, known, source),
            "map" | "and_then" | "or_else" | "inspect" => {
                if receiver.id() == node.id() {
                    return false;
                }
                node = receiver;
            }
            _ => return false,
        }
    }
    false
}

pub(super) fn find<'a>(nodes: &[Node<'a>], source: &str) -> Vec<Finding<'a>> {
    let known = declared_results(nodes, source);
    nodes
        .iter()
        .filter_map(|&node| match node.kind() {
            "match_arm"
                if error_arm(node, source).is_some_and(|body| default_value(body, source)) =>
            {
                Some((
                    node,
                    "fallback",
                    "An Err match arm substitutes a default value",
                ))
            }
            "if_expression" => {
                let condition = node.child_by_field_name("condition")?;
                let pattern = condition.child_by_field_name("pattern")?;
                let body = node.child_by_field_name("consequence")?;
                (condition.kind() == "let_condition"
                    && err_pattern(pattern, source)
                    && default_value(body, source))
                .then_some((
                    node,
                    "fallback",
                    "An Err branch substitutes a default value",
                ))
            }
            "call_expression" => {
                let (receiver, name) = method(node, source)?;
                let args = children(node.child_by_field_name("arguments")?);
                let fallback = match (name, &args[..]) {
                    ("unwrap_or_default", []) => true,
                    ("unwrap_or", [value]) => default_value(*value, source),
                    ("unwrap_or_else", [closure]) if closure.kind() == "closure_expression" => {
                        closure
                            .child_by_field_name("body")
                            .is_some_and(|body| default_value(body, source))
                    }
                    _ => false,
                };
                (fallback
                    && (known_result(receiver, &known, source)
                        || erased_result(receiver, &known, source)))
                .then_some((
                    node,
                    "fallback",
                    "A fallible result substitutes a default value",
                ))
            }
            _ => None,
        })
        .collect()
}
