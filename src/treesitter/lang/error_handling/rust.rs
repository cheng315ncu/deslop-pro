use tree_sitter::Node;

fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    node.utf8_text(source.as_bytes()).unwrap_or_default()
}

pub(super) fn result_type(ty: &str) -> bool {
    ty.split('<')
        .next()
        .is_some_and(|head| head.rsplit("::").next() == Some("Result"))
}

pub(super) fn called(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() != "call_expression" {
        return None;
    }
    let callee = node.child_by_field_name("function")?;
    if callee.kind() == "generic_function" {
        callee.child_by_field_name("function")
    } else {
        Some(callee)
    }
}

pub(super) fn method<'a, 's>(node: Node<'a>, source: &'s str) -> Option<(Node<'a>, &'s str)> {
    let callee = called(node)?;
    Some((
        callee.child_by_field_name("value")?,
        text(callee.child_by_field_name("field")?, source),
    ))
}

/// A let binding becomes visible only after its statement. Walk backwards
/// from the statement containing the use, never into its own initializer.
fn previous_binding<'a>(node: Node<'a>, source: &str) -> Option<Node<'a>> {
    if node.kind() != "identifier" {
        return None;
    }
    let name = text(node, source);
    let mut statement = node;
    loop {
        let parent = statement.parent()?;
        if parent.kind() == "block" {
            break;
        }
        statement = parent;
    }
    while let Some(previous) = statement.prev_named_sibling() {
        if previous.kind() == "let_declaration"
            && previous
                .child_by_field_name("pattern")
                .is_some_and(|pat| text(pat, source) == name)
        {
            return Some(previous);
        }
        statement = previous;
    }
    None
}

/// Each step visits a receiver subexpression or a strictly earlier declaration.
/// The two rules recognize different user-defined calls and methods.
pub(super) fn trace_result(
    mut node: Node<'_>,
    source: &str,
    result_method: impl Fn(Node<'_>, Node<'_>, &str) -> bool,
    result_call: impl Fn(Node<'_>, Node<'_>, &str) -> bool,
) -> bool {
    loop {
        if let Some((receiver, name)) = method(node, source) {
            if result_method(node, receiver, name) {
                return true;
            }
            if !matches!(
                name,
                "map" | "map_err" | "and_then" | "or_else" | "inspect" | "inspect_err"
            ) {
                return false;
            }
            node = receiver;
            continue;
        }
        if let Some(callee) = called(node) {
            let path = text(callee, source);
            let target = path.strip_prefix("std::").unwrap_or(path);
            return result_call(node, callee, target)
                || matches!(
                    target,
                    "Ok" | "Err"
                        | "fs::write"
                        | "fs::read"
                        | "fs::read_to_string"
                        | "fs::remove_file"
                        | "fs::metadata"
                        | "fs::create_dir"
                        | "fs::create_dir_all"
                        | "fs::remove_dir_all"
                        | "File::open"
                        | "File::create"
                        | "from_utf8"
                        | "str::from_utf8"
                        | "String::from_utf8"
                );
        }
        let Some(decl) = previous_binding(node, source) else {
            return false;
        };
        if decl
            .child_by_field_name("type")
            .is_some_and(|ty| result_type(text(ty, source)))
        {
            return true;
        }
        let Some(value) = decl
            .child_by_field_name("value")
            .filter(|v| v.kind() == "call_expression")
        else {
            return false;
        };
        node = value;
    }
}
