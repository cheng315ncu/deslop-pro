//! Low-level tree-sitter AST, declarator, type-name, and parameter-signature
//! helpers shared by declaration and body extraction.

use tree_sitter::Node;

use super::super::Linkage;

pub(super) struct ParamStats {
    pub(super) signature: String,
    pub(super) min_arity: usize,
    pub(super) max_arity: usize,
    pub(super) variadic: bool,
    pub(super) booleans: usize,
}

pub(super) fn children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

pub(super) fn text<'s>(node: Node<'_>, source: &'s str) -> &'s str {
    source.get(node.byte_range()).unwrap_or("")
}

pub(super) fn line(node: Node<'_>) -> u32 {
    node.start_position().row as u32 + 1
}

pub(super) fn compact_ws(s: &str) -> String {
    s.split_whitespace().collect()
}

pub(super) fn qualified(prefix: &str, name: &str) -> String {
    let stripped = name.trim_start_matches("::");
    if prefix.is_empty() || name.starts_with("::") {
        stripped.to_owned()
    } else {
        format!("{prefix}::{stripped}")
    }
}

pub(super) fn linkage_spec_kind(node: Node<'_>, source: &str) -> Option<Linkage> {
    let val = node.child_by_field_name("value")?;
    let raw = text(val, source).trim_matches('"');
    match raw {
        "C" => Some(Linkage::ExternC),
        "C++" => Some(Linkage::ExternalCpp),
        _ => None,
    }
}

pub(super) fn has_token(node: Node<'_>, source: &str, kind: &str, token: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|n| n.kind() == kind && text(n, source) == token)
}

pub(super) fn inner(node: Node<'_>) -> Option<Node<'_>> {
    node.child_by_field_name("declarator").or_else(|| {
        matches!(
            node.kind(),
            "reference_declarator"
                | "abstract_reference_declarator"
                | "parenthesized_declarator"
                | "abstract_parenthesized_declarator"
                | "attributed_declarator"
        )
        .then(|| {
            children(node).into_iter().find(|n| {
                !matches!(
                    n.kind(),
                    "type_qualifier" | "attribute_declaration" | "attribute_specifier"
                )
            })
        })
        .flatten()
    })
}

pub(super) fn declarator_name(node: Node<'_>) -> Option<Node<'_>> {
    match node.kind() {
        "identifier"
        | "field_identifier"
        | "type_identifier"
        | "qualified_identifier"
        | "destructor_name"
        | "operator_name"
        | "operator_cast" => Some(node),
        "pointer_declarator"
        | "pointer_type_declarator"
        | "reference_declarator"
        | "init_declarator"
        | "function_declarator"
        | "parenthesized_declarator"
        | "array_declarator"
        | "attributed_declarator" => declarator_name(inner(node)?),
        _ => None,
    }
}

/// The declarator nearest the name determines whether this is a function:
/// `int *f()` declares a function, whereas `int (*f)()` declares a pointer.
pub(super) fn function_declarator(node: Node<'_>) -> Option<Node<'_>> {
    let mut name = declarator_name(node)?;
    while name != node {
        let parent = name.parent()?;
        if !matches!(
            parent.kind(),
            "parenthesized_declarator" | "attributed_declarator"
        ) {
            return (parent.kind() == "function_declarator").then_some(parent);
        }
        name = parent;
    }
    None
}

pub(super) fn is_function_pointer_declarator(node: Node<'_>) -> bool {
    if function_declarator(node).is_some() {
        return false;
    }
    let mut cur = Some(node);
    let mut saw_ptr_around_name = false;
    let mut saw_fn_outside = false;
    while let Some(d) = cur {
        if d.kind() == "function_declarator" || d.kind() == "abstract_function_declarator" {
            saw_fn_outside = true;
        }
        if matches!(
            d.kind(),
            "pointer_declarator" | "abstract_pointer_declarator"
        ) && saw_fn_outside
        {
            saw_ptr_around_name = true;
        }
        cur = inner(d);
    }
    saw_fn_outside && saw_ptr_around_name
}

fn parameter_cv_owner<'t>(param: Node<'t>, mut declarator: Option<Node<'t>>) -> Node<'t> {
    let mut owner = param;
    while let Some(d) = declarator {
        if !matches!(
            d.kind(),
            "identifier" | "parenthesized_declarator" | "abstract_parenthesized_declarator"
        ) {
            owner = d;
        }
        declarator = inner(d);
    }
    owner
}

/// Collect canonical parameter signature tokens: strips param names, default
/// values, top-level cv-qualifiers on the parameter itself, and leading
/// elaborated type keywords (`struct`, `class`, `union`, `enum`).
fn signature_tokens<'s>(
    node: Node<'_>,
    name: Option<Node<'_>>,
    cv_owner: Node<'_>,
    source: &'s str,
    tokens: &mut Vec<&'s str>,
) {
    if Some(node) == name || node.kind() == "comment" {
        return;
    }
    if node.kind() == "type_qualifier"
        && node.parent() == Some(cv_owner)
        && matches!(text(node, source), "const" | "volatile" | "restrict")
    {
        return;
    }
    if node.child_count() == 0 {
        let tok = text(node, source);
        if matches!(tok, "struct" | "class" | "union" | "enum")
            && node.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier"
                )
            })
        {
            return;
        }
        tokens.push(tok);
    } else {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            signature_tokens(child, name, cv_owner, source, tokens);
        }
    }
}

fn is_void_only_params(list: Node<'_>, source: &str) -> bool {
    let params = children(list);
    if params.len() != 1 {
        return false;
    }
    let p = params[0];
    if p.kind() != "parameter_declaration" {
        return false;
    }
    if p.child_by_field_name("declarator").is_some() {
        return false;
    }
    p.child_by_field_name("type")
        .is_some_and(|ty| compact_ws(text(ty, source)) == "void")
}

fn is_boolean_param(param: Node<'_>, declarator: Option<Node<'_>>, source: &str) -> bool {
    let Some(base) = param.child_by_field_name("type") else {
        return false;
    };
    let base_text = compact_ws(text(base, source));
    if !matches!(base_text.as_str(), "bool" | "_Bool") {
        return false;
    }
    let is_const = has_token(param, source, "type_qualifier", "const");
    let mut cur = declarator;
    let mut saw_ref = false;
    while let Some(d) = cur {
        match d.kind() {
            "identifier"
            | "parenthesized_declarator"
            | "abstract_parenthesized_declarator"
            | "init_declarator" => {
                cur = inner(d);
            }
            "reference_declarator" | "abstract_reference_declarator" => {
                // `const bool&` is a positional boolean value param; mutable `bool&` may be an out-param.
                if saw_ref || !is_const {
                    return false;
                }
                saw_ref = true;
                cur = inner(d);
            }
            _ => return false,
        }
    }
    true
}

pub(super) fn param_stats(fn_decl: Node<'_>, source: &str) -> ParamStats {
    let Some(list) = fn_decl.child_by_field_name("parameters") else {
        return ParamStats {
            signature: "()".to_owned(),
            min_arity: 0,
            max_arity: 0,
            variadic: false,
            booleans: 0,
        };
    };
    let mut sig_parts = Vec::new();
    let mut min_arity = 0usize;
    let mut max_arity = 0usize;
    let mut booleans = 0usize;
    let mut variadic = false;

    if !is_void_only_params(list, source) {
        let mut cursor = list.walk();
        for param in list.children(&mut cursor) {
            match param.kind() {
                "..." => {
                    variadic = true;
                    sig_parts.push("...".to_owned());
                    max_arity += 1;
                    min_arity += 1;
                }
                "parameter_declaration"
                | "optional_parameter_declaration"
                | "variadic_parameter_declaration" => {
                    let declarator = param.child_by_field_name("declarator");
                    let name = declarator.and_then(declarator_name);
                    let cv_owner = parameter_cv_owner(param, declarator);
                    let mut tokens = Vec::new();
                    let mut pcur = param.walk();
                    for child in param.children(&mut pcur).take_while(|n| n.kind() != "=") {
                        signature_tokens(child, name, cv_owner, source, &mut tokens);
                    }
                    sig_parts.push(tokens.join(" "));
                    let is_optional = param.kind() == "optional_parameter_declaration"
                        || param.child_by_field_name("default_value").is_some();
                    if !is_optional {
                        min_arity += 1;
                    }
                    max_arity += 1;
                    if param.kind() != "variadic_parameter_declaration"
                        && is_boolean_param(param, declarator, source)
                    {
                        booleans += 1;
                    }
                }
                _ => {}
            }
        }
    }

    let qualifiers: String = children(fn_decl)
        .into_iter()
        .filter(|n| matches!(n.kind(), "type_qualifier" | "ref_qualifier"))
        .map(|n| text(n, source))
        .collect();
    ParamStats {
        signature: format!("({}){qualifiers}", sig_parts.join(",")),
        min_arity,
        max_arity,
        variadic,
        booleans,
    }
}

pub(super) fn simple_type_name(node: Node<'_>, source: &str) -> Option<(String, bool)> {
    let mut cur = node;
    loop {
        match cur.kind() {
            "type_identifier" | "qualified_identifier" | "scoped_type_identifier" => {
                let s = compact_ws(text(cur, source));
                let global = s.starts_with("::");
                return Some((s.trim_start_matches("::").to_owned(), global));
            }
            "template_type" => {
                let name = cur.child_by_field_name("name")?;
                return simple_type_name(name, source);
            }
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
                let name = cur.child_by_field_name("name")?;
                return simple_type_name(name, source);
            }
            "type_descriptor" => {
                cur = cur.child_by_field_name("type")?;
            }
            _ => return None,
        }
    }
}

fn is_pointer_or_ref_declarator(declarator: Option<Node<'_>>) -> bool {
    let mut cur = declarator;
    let mut ptr_depth = 0usize;
    while let Some(d) = cur {
        match d.kind() {
            "pointer_declarator" | "abstract_pointer_declarator" => {
                ptr_depth += 1;
                if ptr_depth > 1 {
                    return false;
                }
                cur = inner(d);
            }
            "reference_declarator"
            | "abstract_reference_declarator"
            | "parenthesized_declarator"
            | "abstract_parenthesized_declarator"
            | "init_declarator"
            | "identifier"
            | "field_identifier" => {
                cur = inner(d);
            }
            "array_declarator" => return false,
            _ => return false,
        }
    }
    true
}

pub(super) fn declarator_receiver_type(
    decl_node: Node<'_>,
    declarator: Option<Node<'_>>,
    source: &str,
) -> Option<String> {
    let base = decl_node.child_by_field_name("type")?;
    if !is_pointer_or_ref_declarator(declarator) {
        return None;
    }
    simple_type_name(base, source).map(|(name, _)| name)
}

pub(super) fn is_const_or_constexpr(node: Node<'_>, source: &str) -> bool {
    has_token(node, source, "type_qualifier", "const")
        || has_token(node, source, "type_qualifier", "constexpr")
        || has_token(node, source, "storage_class_specifier", "constexpr")
        || has_token(node, source, "storage_class_specifier", "constinit")
}

pub(super) fn bound_names(declarator: Node<'_>, source: &str) -> Vec<String> {
    if let Some(name) = declarator_name(declarator) {
        return vec![text(name, source).to_owned()];
    }
    let mut cur = Some(declarator);
    while let Some(node) = cur {
        if node.kind() == "structured_binding_declarator" {
            return children(node)
                .into_iter()
                .map(|n| text(n, source).to_owned())
                .collect();
        }
        cur = inner(node);
    }
    Vec::new()
}

pub(super) fn collect_template_param_name(node: Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "type_parameter_declaration"
        | "optional_type_parameter_declaration"
        | "variadic_type_parameter_declaration" => children(node)
            .into_iter()
            .find(|n| n.kind() == "type_identifier")
            .map(|n| text(n, source).to_owned()),
        "parameter_declaration" | "optional_parameter_declaration" => node
            .child_by_field_name("declarator")
            .and_then(declarator_name)
            .map(|n| text(n, source).to_owned()),
        _ => None,
    }
}
