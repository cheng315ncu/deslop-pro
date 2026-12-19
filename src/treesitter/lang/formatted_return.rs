//! Directly returned string formatting, for distinguishing presentation from domain work.

use std::ops::Range;
use tree_sitter::Node;

use crate::treesitter::summary::{ImportKind, RawImport};

pub(super) fn go<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
    imports: &[RawImport],
    is_local: impl Fn(Node<'tree>) -> bool,
) -> Option<Range<usize>> {
    let value = tail_value(body, false)?;
    let function = value.child_by_field_name("function")?;
    let operand = function.child_by_field_name("operand")?;
    if operand.kind() != "identifier" || is_local(operand) {
        return None;
    }
    let alias = text(operand);
    let method = text(function.child_by_field_name("field")?);
    (method == "Sprintf"
        && imports.iter().any(|import| {
            import.raw_specifier.as_deref() == Some("fmt")
                && matches!(&import.kind, ImportKind::Namespace { alias: name } if name == alias)
        }))
    .then(|| value.byte_range())
}

pub(super) fn python(body: Node<'_>) -> Option<Range<usize>> {
    let value = tail_value(body, false)?;
    let interpolates = |string: Node<'_>| {
        string.kind() == "string"
            && string
                .named_children(&mut string.walk())
                .any(|part| part.kind() == "interpolation")
    };
    (interpolates(value)
        || (value.kind() == "concatenated_string"
            && value.named_children(&mut value.walk()).any(interpolates)))
    .then(|| value.byte_range())
}

pub(super) fn rust<'tree, 'source>(
    body: Node<'tree>,
    text: impl Fn(Node<'tree>) -> &'source str,
    format_macro_scopes: &[Range<usize>],
) -> Option<Range<usize>> {
    let value = tail_value(body, true)?;
    if value.kind() != "macro_invocation" {
        return None;
    }
    let name = text(value.child_by_field_name("macro")?);
    let formats = match name {
        "format" => !format_macro_scopes
            .iter()
            .any(|scope| scope.contains(&value.start_byte())),
        "std::format" | "alloc::format" => true,
        _ => false,
    };
    formats.then(|| value.byte_range())
}

pub(super) fn typescript(body: Node<'_>) -> Option<Range<usize>> {
    let value = tail_value(body, body.kind() != "statement_block")?;
    (value.kind() == "template_string"
        && value
            .named_children(&mut value.walk())
            .any(|part| part.kind() == "template_substitution"))
    .then(|| value.byte_range())
}

fn tail_value(mut node: Node<'_>, implicit: bool) -> Option<Node<'_>> {
    // Only inspect the direct return or tail expression of this body.
    while matches!(node.kind(), "block" | "statement_block" | "statement_list") {
        node = node
            .named_children(&mut node.walk())
            .filter(|child| !child.is_extra())
            .last()?;
    }
    if node.kind() == "expression_statement" {
        let expression = node.named_child(0)?;
        if expression.kind() != "return_expression"
            && node.child(node.child_count() - 1)?.kind() == ";"
        {
            return None;
        }
        node = expression;
    }
    if matches!(node.kind(), "return_expression" | "return_statement") {
        node = node.named_child(0)?;
    } else if !implicit {
        return None;
    }
    while node.kind() == "parenthesized_expression"
        || (node.kind() == "expression_list" && node.named_child_count() == 1)
    {
        node = node.named_child(0)?;
    }
    Some(node)
}
