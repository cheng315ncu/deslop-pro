//! Directly returned string formatting, for distinguishing presentation from
//! domain work. Where a function returns a formatted string, that is the code of
//! the string and of each local that only the string uses, as if the local's
//! value were written in its place.

use std::ops::Range;
use tree_sitter::Node;

use crate::treesitter::summary::{ImportKind, RawImport};

pub(super) fn go<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
    imports: &[RawImport],
    is_local: impl Fn(Node<'tree>) -> bool,
) -> Vec<Range<usize>> {
    let formats = |value: Node<'tree>| {
        let function = value.child_by_field_name("function")?;
        let operand = function.child_by_field_name("operand")?;
        if operand.kind() != "identifier" || is_local(operand) {
            return None;
        }
        let alias = text(operand);
        let method = text(function.child_by_field_name("field")?);
        Some(
            method == "Sprintf"
                && imports.iter().any(|import| {
                    import.raw_specifier.as_deref() == Some("fmt")
                        && matches!(
                            &import.kind,
                            ImportKind::Namespace { alias: name } if name == alias
                        )
                }),
        )
    };
    tail_value(body, false)
        .filter(|&value| formats(value) == Some(true))
        .map_or_else(Vec::new, |value| with_locals(body, value, &text))
}

pub(super) fn python<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
) -> Vec<Range<usize>> {
    let interpolates = |string: Node<'_>| {
        string.kind() == "string"
            && string
                .named_children(&mut string.walk())
                .any(|part| part.kind() == "interpolation")
    };
    tail_value(body, false)
        .filter(|&value| {
            interpolates(value)
                || (value.kind() == "concatenated_string"
                    && value.named_children(&mut value.walk()).any(interpolates))
        })
        .map_or_else(Vec::new, |value| with_locals(body, value, &text))
}

pub(super) fn rust<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
    format_macro_scopes: &[Range<usize>],
) -> Vec<Range<usize>> {
    tail_value(body, true)
        .filter(|value| value.kind() == "macro_invocation")
        .filter(
            |value| match value.child_by_field_name("macro").map(&text) {
                Some("format") => !format_macro_scopes
                    .iter()
                    .any(|scope| scope.contains(&value.start_byte())),
                Some("std::format" | "alloc::format") => true,
                _ => false,
            },
        )
        .map_or_else(Vec::new, |value| with_locals(body, value, &text))
}

pub(super) fn typescript<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
) -> Vec<Range<usize>> {
    tail_value(body, body.kind() != "statement_block")
        .filter(|value| {
            value.kind() == "template_string"
                && value
                    .named_children(&mut value.walk())
                    .any(|part| part.kind() == "template_substitution")
        })
        .map_or_else(Vec::new, |value| with_locals(body, value, &text))
}

/// `value`, and the value of each local that nothing but these names.
fn with_locals<'tree, 'source>(
    body: Node<'tree>,
    value: Node<'tree>,
    text: &impl Fn(Node<'tree>) -> &'source str,
) -> Vec<Range<usize>> {
    let mut formatted = vec![value.byte_range()];
    let bindings: Vec<(Node, Node)> = statements(body).into_iter().filter_map(binding).collect();
    if bindings.is_empty() {
        return formatted;
    }
    let mut uses = Vec::new();
    collect_uses(body, text, &mut uses);
    uses.retain(|(_, at)| bindings.iter().all(|(name, _)| name.start_byte() != *at));
    // Backwards, since a local can name those before it.
    for (name, value) in bindings.into_iter().rev() {
        let name = text(name);
        let mut named = uses.iter().filter(|(used, _)| *used == name).peekable();
        if named.peek().is_some()
            && named.all(|(_, at)| formatted.iter().any(|range| range.contains(at)))
        {
            formatted.push(value.byte_range());
        }
    }
    formatted
}

/// The name and the value of a local that `statement` declares, if it declares
/// one and the name is all there is on the left.
fn binding(statement: Node<'_>) -> Option<(Node<'_>, Node<'_>)> {
    let (name, value) = match statement.kind() {
        "let_declaration" => (
            statement.child_by_field_name("pattern")?,
            statement.child_by_field_name("value")?,
        ),
        "lexical_declaration" => {
            let declarator = only_value(statement)?;
            (
                declarator.child_by_field_name("name")?,
                declarator.child_by_field_name("value")?,
            )
        }
        "short_var_declaration" => (
            only_value(statement.child_by_field_name("left")?)?,
            only_value(statement.child_by_field_name("right")?)?,
        ),
        "expression_statement" => {
            let assignment = only_value(statement).filter(|node| node.kind() == "assignment")?;
            (
                assignment.child_by_field_name("left")?,
                assignment.child_by_field_name("right")?,
            )
        }
        _ => return None,
    };
    (name.kind() == "identifier").then_some((name, value))
}

/// Every name in `node` and where it is, those that a Rust format string
/// captures (`"{total}"`) too.
fn collect_uses<'tree, 'source>(
    node: Node<'tree>,
    text: &impl Fn(Node<'tree>) -> &'source str,
    uses: &mut Vec<(&'source str, usize)>,
) {
    match node.kind() {
        "identifier" | "shorthand_property_identifier" => {
            uses.push((text(node), node.start_byte()))
        }
        "string_literal" | "raw_string_literal" => {
            let captured = text(node).split('{').skip(1).filter_map(|rest| {
                let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
                (end > 0 && rest[end..].starts_with(['}', ':'])).then(|| &rest[..end])
            });
            uses.extend(captured.map(|name| (name, node.start_byte())));
        }
        // `metrics::small` names no local, and `metrics.small` only `metrics`.
        "scoped_identifier" => {}
        "attribute" => {
            if let Some(object) = node.child_by_field_name("object") {
                collect_uses(object, text, uses);
            }
        }
        _ => {
            for child in node.children(&mut node.walk()) {
                collect_uses(child, text, uses);
            }
        }
    }
}

/// The statements of `body`, without its comments.
fn statements(mut body: Node<'_>) -> Vec<Node<'_>> {
    loop {
        let children = values(body);
        // Go keeps a block's statements in a list of their own.
        match children[..] {
            [list] if list.kind() == "statement_list" => body = list,
            _ => return children,
        }
    }
}

fn is_block(node: Node<'_>) -> bool {
    matches!(node.kind(), "block" | "statement_block" | "statement_list")
}

/// What `node` holds, without the comments in it.
fn values(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|child| !child.is_extra())
        .collect()
}

fn only_value(node: Node<'_>) -> Option<Node<'_>> {
    match values(node)[..] {
        [only] => Some(only),
        _ => None,
    }
}

fn tail_value(mut node: Node<'_>, implicit: bool) -> Option<Node<'_>> {
    // Only inspect the direct return or tail expression of this body.
    while is_block(node) {
        node = values(node).pop()?;
    }
    if node.kind() == "expression_statement" {
        let expression = only_value(node)?;
        if expression.kind() != "return_expression"
            && node.child(node.child_count() - 1)?.kind() == ";"
        {
            return None;
        }
        node = expression;
    }
    if matches!(node.kind(), "return_expression" | "return_statement") {
        node = only_value(node)?;
    } else if !implicit {
        return None;
    }
    while matches!(node.kind(), "parenthesized_expression" | "expression_list") {
        node = only_value(node)?;
    }
    Some(node)
}
