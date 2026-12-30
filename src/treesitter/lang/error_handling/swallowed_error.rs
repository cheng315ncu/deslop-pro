#[path = "swallowed_error/go.rs"]
mod go;
#[path = "swallowed_error/rust.rs"]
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

const DISCARDED: &str = "An error handler discards the failure without recovery";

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

fn in_child(node: Node<'_>, kind: &str) -> bool {
    node.parent().is_some_and(|parent| parent.kind() == kind)
}

/// The `catch` property and the callback of a `.catch(callback)` call.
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
    Some((property, *callback))
}

fn no_action(body: Node<'_>, source: &str) -> bool {
    match body.kind() {
        "block" | "statement_block" | "statement_list" | "expression_statement" => children(body)
            .into_iter()
            .all(|child| no_action(child, source)),
        "pass_statement"
        | "continue_statement"
        | "continue_expression"
        | "unit_expression"
        | "empty_statement" => true,
        "return_expression" | "return_statement" => children(body).is_empty(),
        "call_expression" | "call" => {
            let Some(callee) = body.child_by_field_name("function") else {
                return false;
            };
            let name = text(callee, source);
            logger_call(name)
                || matches!(
                    name,
                    "print"
                        | "println"
                        | "console.log"
                        | "console.warn"
                        | "console.info"
                        | "console.error"
                        | "console.debug"
                        | "log.Print"
                        | "log.Printf"
                        | "log.Println"
                        | "fmt.Print"
                        | "fmt.Printf"
                        | "fmt.Println"
                        | "logging.debug"
                        | "logging.info"
                        | "logging.warning"
                        | "logging.error"
                        | "logging.exception"
                        | "logging.critical"
                )
        }
        "macro_invocation" => body.child_by_field_name("macro").is_some_and(|callee| {
            matches!(
                text(callee, source),
                "eprintln"
                    | "eprint"
                    | "print"
                    | "println"
                    | "dbg"
                    | "tracing::error"
                    | "tracing::warn"
                    | "tracing::info"
                    | "log::error"
                    | "log::warn"
                    | "log::info"
                    | "error"
                    | "warn"
                    | "info"
                    | "debug"
                    | "trace"
                    | "tracing::debug"
                    | "tracing::trace"
                    | "log::debug"
                    | "log::trace"
            )
        }),
        _ => false,
    }
}

/// Whether `callee` reports through a logger object, such as `logger.error`
/// or `self.log.warning`.
fn logger_call(callee: &str) -> bool {
    callee.rsplit_once('.').is_some_and(|(receiver, level)| {
        receiver.to_ascii_lowercase().contains("log")
            && matches!(
                level,
                "debug" | "info" | "warn" | "warning" | "error" | "exception" | "critical"
            )
    })
}

/// Whether `callback`, handed to `.catch`, only reports the failure, as
/// `console.error` does.
fn console_callback(callback: Node<'_>, source: &str) -> bool {
    matches!(
        text(callback, source),
        "console.log" | "console.warn" | "console.info" | "console.error" | "console.debug"
    )
}

/// Whether `exception` names only an expected absence, such as a missing
/// file or key: a narrow branch that lets every other failure propagate.
fn absence(exception: &str) -> bool {
    matches!(
        exception.rsplit('.').next(),
        Some(
            "FileNotFoundError"
                | "KeyError"
                | "IndexError"
                | "LookupError"
                | "ProcessLookupError"
                | "StopIteration"
        )
    )
}

/// Whether a Python `except` clause catches only expected absences.
fn expects_absence(clause: Node<'_>, source: &str) -> bool {
    let Some(exception) = clause.child_by_field_name("value") else {
        return false;
    };
    let exception = if exception.kind() == "as_pattern" {
        exception.named_child(0).unwrap_or(exception)
    } else {
        exception
    };
    if matches!(exception.kind(), "tuple" | "parenthesized_expression") {
        let names = children(exception);
        return !names.is_empty() && names.iter().all(|name| absence(text(*name, source)));
    }
    absence(text(exception, source))
}

fn handlers<'a>(nodes: &[Node<'a>], source: &str, lang: Language) -> Vec<Finding<'a>> {
    nodes
        .iter()
        .filter_map(|&node| {
            let (site, body) = match (lang, node.kind()) {
                (Language::Python, "except_clause") if !expects_absence(node, source) => (
                    node,
                    children(node)
                        .into_iter()
                        .find(|child| child.kind() == "block")?,
                ),
                (Language::TypeScript, "catch_clause") => (node, node.child_by_field_name("body")?),
                (Language::TypeScript, "call_expression") => {
                    let (site, callback) = caught(node, source)?;
                    if console_callback(callback, source) {
                        return Some((site, "handler", DISCARDED));
                    }
                    if !matches!(callback.kind(), "arrow_function" | "function_expression") {
                        return None;
                    }
                    (site, callback.child_by_field_name("body")?)
                }
                (Language::Python, "call") if in_child(node, "with_item") => {
                    let callee = node.child_by_field_name("function")?;
                    let name = text(callee, source);
                    let absent = node.child_by_field_name("arguments").is_some_and(|args| {
                        let args = children(args);
                        !args.is_empty() && args.iter().all(|arg| absence(text(*arg, source)))
                    });
                    if absent {
                        return None;
                    }
                    if name == "contextlib.suppress"
                        || (name == "suppress"
                            && nodes.iter().any(|import| {
                                import.kind() == "import_from_statement"
                                    && text(*import, source)
                                        .strip_prefix("from contextlib import ")
                                        .is_some_and(|names| {
                                            names
                                                .split([',', ' ', '(', ')'])
                                                .any(|name| name == "suppress")
                                        })
                            }))
                    {
                        let stmt = enclosing(node, "with_statement").unwrap_or(node);
                        return Some((
                            stmt,
                            "suppress",
                            "A context manager suppresses an exception",
                        ));
                    }
                    return None;
                }
                _ => return None,
            };
            no_action(body, source).then_some((site, "handler", DISCARDED))
        })
        .collect()
}

fn enclosing<'a>(mut node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return Some(parent);
        }
        node = parent;
    }
    None
}
