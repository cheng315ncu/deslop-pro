use tree_sitter::Node;

use crate::model::{BooleanSignature, Language};

pub(super) fn collect(
    root: Node<'_>,
    source: &str,
    language: Language,
) -> Vec<(usize, BooleanSignature)> {
    let mut sites = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        pending.extend(named_children(node));
        if !function(node, language) || !declares_signature(node) {
            continue;
        }
        let Some(parameters) = node.child_by_field_name("parameters") else {
            continue;
        };
        let (arity, booleans) = counts(node, parameters, source, language);
        let Some(name) = declaration_name(node, source, language) else {
            continue;
        };
        sites.push((
            node.start_byte(),
            BooleanSignature {
                name,
                line: (node.start_position().row + 1) as u32,
                arity,
                booleans,
            },
        ));
    }
    sites
}

fn function(node: Node<'_>, language: Language) -> bool {
    match language {
        Language::Kotlin | Language::Dart | Language::C | Language::Cpp => false,
        Language::Rust => matches!(node.kind(), "function_item" | "function_signature_item"),
        Language::Go => matches!(node.kind(), "function_declaration" | "method_declaration"),
        Language::Python => node.kind() == "function_definition",
        Language::TypeScript => matches!(
            node.kind(),
            "function_declaration"
                | "method_definition"
                | "generator_function_declaration"
                | "arrow_function"
                | "function_expression"
                | "generator_function"
        ),
    }
}

/// Whether `function` owns its signature: it has a body and does not
/// implement a trait, or it declares a trait method. An implementation
/// repeats the trait's signature, which only the trait can change.
fn declares_signature(function: Node<'_>) -> bool {
    let container = function
        .parent()
        .filter(|parent| parent.kind() == "declaration_list")
        .and_then(|list| list.parent());
    if function.kind() == "function_signature_item" {
        return container.is_some_and(|item| item.kind() == "trait_item");
    }
    function.child_by_field_name("body").is_some()
        && !container.is_some_and(|item| {
            item.kind() == "impl_item" && item.child_by_field_name("trait").is_some()
        })
}

fn code<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or_default()
}

fn declaration_name(node: Node<'_>, source: &str, language: Language) -> Option<String> {
    let name_node = node
        .child_by_field_name("name")
        .or_else(|| binding_name(node))?;
    let mut segments = vec![code(name_node, source).trim()];
    if language == Language::Go
        && let Some(receiver) = node.child_by_field_name("receiver")
        && let Some(parameter) = receiver.named_child(0)
        && let Some(ty) = parameter.child_by_field_name("type")
    {
        segments.push(code(ty, source).trim().trim_start_matches('*'));
    }
    let mut container = node.parent();
    while let Some(parent) = container {
        let qualifier = match parent.kind() {
            "impl_item" => parent.child_by_field_name("type"),
            "trait_item"
            | "class_declaration"
            | "abstract_class_declaration"
            | "class_definition" => parent.child_by_field_name("name"),
            "class" | "object" => parent
                .child_by_field_name("name")
                .or_else(|| binding_name(parent)),
            _ if function(parent, language) => parent.child_by_field_name("name"),
            _ => None,
        };
        if let Some(qualifier) = qualifier {
            segments.push(code(qualifier, source).trim());
        }
        container = parent.parent();
    }
    segments.reverse();
    Some(segments.join("::"))
}

/// The name an anonymous function, class or object is bound to: a variable,
/// a class field or an object property.
fn binding_name(node: Node<'_>) -> Option<Node<'_>> {
    let parent = node.parent()?;
    match parent.kind() {
        "variable_declarator" | "public_field_definition" => parent.child_by_field_name("name"),
        "pair" => parent.child_by_field_name("key"),
        _ => None,
    }
}

fn counts(
    function: Node<'_>,
    parameters: Node<'_>,
    source: &str,
    language: Language,
) -> (usize, usize) {
    let mut arity = 0;
    let mut booleans = 0;
    let mut keyword_only = false;
    let mut first = true;
    for parameter in named_children(parameters) {
        let kind = parameter.kind();
        if kind == "comment" {
            continue;
        }
        if matches!(kind, "keyword_separator" | "list_splat_pattern")
            || kind == "typed_parameter"
                && parameter
                    .named_child(0)
                    .is_some_and(|child| child.kind() == "list_splat_pattern")
        {
            keyword_only = true;
        }
        let count = match language {
            Language::Kotlin | Language::Dart | Language::C | Language::Cpp => 0,
            Language::Rust => usize::from(matches!(kind, "parameter" | "variadic_parameter")),
            Language::Go
                if matches!(
                    kind,
                    "parameter_declaration" | "variadic_parameter_declaration"
                ) =>
            {
                named_children(parameter)
                    .iter()
                    .filter(|n| n.kind() == "identifier")
                    .count()
                    .max(1)
            }
            Language::Go => 0,
            Language::Python
                if matches!(
                    kind,
                    "identifier"
                        | "typed_parameter"
                        | "default_parameter"
                        | "typed_default_parameter"
                        | "list_splat_pattern"
                        | "dictionary_splat_pattern"
                ) =>
            {
                usize::from(!first || !python_receiver(function, source))
            }
            Language::Python => 0,
            Language::TypeScript if matches!(kind, "required_parameter" | "optional_parameter") => {
                let receiver = parameter
                    .child_by_field_name("pattern")
                    .is_some_and(|pattern| code(pattern, source) == "this");
                usize::from(!receiver)
            }
            Language::TypeScript => 0,
        };
        let ty = parameter
            .child_by_field_name("type")
            .map(|ty| code(ty, source).trim_start_matches(':').trim());
        let default = parameter
            .child_by_field_name("value")
            .map(|value| value.kind());
        let boolean = match language {
            Language::TypeScript => {
                ty == Some("boolean") || ty.is_none() && matches!(default, Some("true" | "false"))
            }
            Language::Python => {
                ty == Some("bool") || ty.is_none() && matches!(default, Some("true" | "false"))
            }
            _ => ty == Some("bool"),
        };
        first = false;
        arity += count;
        if boolean && !keyword_only {
            booleans += count;
        }
    }
    (arity, booleans)
}

fn python_receiver(function: Node<'_>, source: &str) -> bool {
    let Some(parent) = function.parent() else {
        return false;
    };
    let class_member = if parent.kind() == "decorated_definition" {
        if named_children(parent)
            .iter()
            .any(|node| node.kind() == "decorator" && code(*node, source).trim() == "@staticmethod")
        {
            return false;
        }
        parent.parent()
    } else {
        Some(parent)
    };
    class_member.is_some_and(|body| {
        body.parent()
            .is_some_and(|class| class.kind() == "class_definition")
    })
}

fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk()).collect()
}
