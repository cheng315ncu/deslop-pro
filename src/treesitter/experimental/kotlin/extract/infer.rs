//! Pure type-parsing and lightweight initializer/expression inference helpers.

use tree_sitter::Node;

use super::ir::{
    ExprRef, InitValue, OwnerSnapshot, RawType, Scope, TYPE_NODE_KINDS, flatten_expr_segments,
    is_comment, named_children, node_text, simple_type, unquote,
};

const STDLIB_BUILDERS: [(&str, &str); 21] = [
    ("listOf", "List"),
    ("emptyList", "List"),
    ("listOfNotNull", "List"),
    ("mutableListOf", "MutableList"),
    ("arrayListOf", "ArrayList"),
    ("setOf", "Set"),
    ("emptySet", "Set"),
    ("mutableSetOf", "MutableSet"),
    ("hashSetOf", "HashSet"),
    ("linkedSetOf", "LinkedHashSet"),
    ("sortedSetOf", "TreeSet"),
    ("mapOf", "Map"),
    ("emptyMap", "Map"),
    ("mutableMapOf", "MutableMap"),
    ("hashMapOf", "HashMap"),
    ("linkedMapOf", "LinkedHashMap"),
    ("sortedMapOf", "TreeMap"),
    ("arrayOf", "Array"),
    ("emptyArray", "Array"),
    ("sequenceOf", "Sequence"),
    ("emptySequence", "Sequence"),
];

pub(super) struct InferCtx<'a> {
    pub source: &'a str,
    pub scopes: &'a [Scope],
    pub owners: &'a [OwnerSnapshot],
    pub extension_stack: &'a [(Option<String>, RawType)],
}

pub(super) fn parse_type(
    source: &str,
    node: Node<'_>,
    type_params: &[Vec<String>],
) -> Option<RawType> {
    match node.kind() {
        "nullable_type" => {
            let inner = named_children(node)
                .into_iter()
                .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))?;
            let mut t = parse_type(source, inner, type_params)?;
            t.nullable = true;
            Some(t)
        }
        "not_nullable_type" | "parenthesized_type" => named_children(node)
            .into_iter()
            .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
            .and_then(|inner| parse_type(source, inner, type_params)),
        "user_type" => {
            let path: Vec<String> = named_children(node)
                .into_iter()
                .filter(|c| c.kind() == "type_identifier")
                .map(|c| unquote(node_text(source, c)))
                .filter(|s| !s.is_empty())
                .collect();
            if path.is_empty() {
                return None;
            }
            if path.len() == 1 && type_params.iter().any(|group| group.contains(&path[0])) {
                return None;
            }
            Some(RawType {
                path,
                nullable: false,
            })
        }
        _ => None,
    }
}

pub(super) fn is_boolean_type(source: &str, node: Node<'_>) -> bool {
    match node.kind() {
        "nullable_type" | "not_nullable_type" | "parenthesized_type" => named_children(node)
            .into_iter()
            .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
            .is_some_and(|inner| is_boolean_type(source, inner)),
        "user_type" => {
            let path: Vec<&str> = named_children(node)
                .into_iter()
                .filter(|c| c.kind() == "type_identifier")
                .map(|c| node_text(source, c).trim().trim_matches('`'))
                .collect();
            matches!(path.as_slice(), ["Boolean"] | ["kotlin", "Boolean"])
        }
        _ => false,
    }
}

pub(super) fn unpack_call_suffix(
    suffix: Node<'_>,
) -> (Vec<Node<'_>>, Option<Node<'_>>, Vec<Node<'_>>) {
    let mut args = Vec::new();
    let mut trailing_lambda = None;
    let mut type_args = Vec::new();
    for child in named_children(suffix) {
        match child.kind() {
            "value_arguments" => {
                for arg in named_children(child) {
                    if arg.kind() == "value_argument" {
                        if let Some(val) = named_children(arg).into_iter().last() {
                            args.push(val);
                        }
                    } else {
                        args.push(arg);
                    }
                }
            }
            "annotated_lambda" | "lambda_literal" => trailing_lambda = Some(child),
            "type_arguments" => type_args.push(child),
            _ => {}
        }
    }
    (args, trailing_lambda, type_args)
}

pub(super) fn infer_simple_node_type(ctx: &InferCtx<'_>, node: Node<'_>) -> Option<RawType> {
    infer_node_type_depth(ctx, node, 0)
}

fn infer_node_type_depth(ctx: &InferCtx<'_>, node: Node<'_>, depth: usize) -> Option<RawType> {
    if depth > 4 {
        return None;
    }
    if let Some(init) = expr_to_init(ctx.source, node)
        && let Some(ty) = init_simple_type(ctx, &init, depth + 1)
    {
        return Some(ty);
    }
    if node.kind() == "simple_identifier" {
        let name = unquote(node_text(ctx.source, node));
        return lookup_local_type(ctx, &name, depth + 1);
    }
    if node.kind() == "this_expression" {
        if let Some(ext) = ctx.extension_stack.last() {
            return Some(ext.1.clone());
        }
        if let Some(owner) = ctx.owners.last() {
            return Some(RawType {
                path: owner.path.clone(),
                nullable: false,
            });
        }
    }
    None
}

fn init_simple_type(ctx: &InferCtx<'_>, init: &InitValue, depth: usize) -> Option<RawType> {
    if depth > 4 {
        return None;
    }
    match init {
        InitValue::KnownType(t) => Some(t.clone()),
        InitValue::Call {
            receiver: None,
            name,
            ..
        } if name.starts_with(char::is_uppercase) && name != "TODO" => Some(simple_type(name)),
        InitValue::Call {
            receiver: Some(_),
            segments,
            ..
        } if segments
            .last()
            .is_some_and(|last| last.starts_with(char::is_uppercase) && last != "TODO") =>
        {
            Some(RawType {
                path: segments.clone(),
                nullable: false,
            })
        }
        InitValue::Name(name) => lookup_local_type(ctx, name, depth + 1),
        _ => None,
    }
}

fn lookup_local_type(ctx: &InferCtx<'_>, name: &str, depth: usize) -> Option<RawType> {
    for scope in ctx.scopes.iter().rev() {
        if let Some(binding) = scope.locals.iter().rev().find(|l| l.name == name) {
            if let Some(ty) = &binding.ty {
                return Some(ty.clone());
            }
            if let Some(inner) = &binding.init {
                return init_simple_type(ctx, inner, depth);
            }
            return None;
        }
    }
    None
}

pub(super) fn expr_to_init(source: &str, node: Node<'_>) -> Option<InitValue> {
    match node.kind() {
        "string_literal" => Some(InitValue::KnownType(simple_type("String"))),
        "character_literal" => Some(InitValue::KnownType(simple_type("Char"))),
        "boolean_literal" => Some(InitValue::KnownType(simple_type("Boolean"))),
        "integer_literal" | "hex_literal" | "bin_literal" => {
            let name = if node_text(source, node).ends_with(['L', 'l']) {
                "Long"
            } else {
                "Int"
            };
            Some(InitValue::KnownType(simple_type(name)))
        }
        "long_literal" => Some(InitValue::KnownType(simple_type("Long"))),
        "unsigned_literal" => {
            let name = if node_text(source, node).ends_with(['L', 'l']) {
                "ULong"
            } else {
                "UInt"
            };
            Some(InitValue::KnownType(simple_type(name)))
        }
        "real_literal" => {
            let name = if node_text(source, node).ends_with(['f', 'F']) {
                "Float"
            } else {
                "Double"
            };
            Some(InitValue::KnownType(simple_type(name)))
        }
        "parenthesized_expression" => named_children(node)
            .into_iter()
            .next()
            .and_then(|c| expr_to_init(source, c)),
        "simple_identifier" => Some(InitValue::Name(unquote(node_text(source, node)))),
        "navigation_expression" => match to_expr_ref(source, node) {
            ExprRef::Member { receiver, name } => Some(InitValue::Member { receiver, name }),
            _ => None,
        },
        "call_expression" => {
            let parts = named_children(node);
            let callee = parts.first().copied()?;
            let (args, lam, _) = parts
                .iter()
                .find(|c| c.kind() == "call_suffix")
                .copied()
                .map(unpack_call_suffix)
                .unwrap_or_default();
            let arg_count = args.len() + usize::from(lam.is_some());
            if callee.kind() == "simple_identifier" {
                let name = unquote(node_text(source, callee));
                if let Some((_, ty)) = STDLIB_BUILDERS.iter().find(|(b, _)| *b == name) {
                    return Some(InitValue::KnownType(simple_type(ty)));
                }
                return Some(InitValue::Call {
                    receiver: None,
                    segments: vec![name.clone()],
                    name,
                    arg_count,
                });
            }
            if callee.kind() == "navigation_expression"
                && let ExprRef::Member { receiver, name } = to_expr_ref(source, callee)
            {
                let mut segments = Vec::new();
                flatten_expr_segments(&receiver, &mut segments);
                segments.push(name.clone());
                return Some(InitValue::Call {
                    receiver: Some(receiver),
                    name,
                    segments,
                    arg_count,
                });
            }
            None
        }
        _ => None,
    }
}

pub(super) fn to_expr_ref(source: &str, node: Node<'_>) -> ExprRef {
    match node.kind() {
        "this_expression" => {
            let label = named_children(node)
                .into_iter()
                .next()
                .map(|l| unquote(node_text(source, l)));
            ExprRef::This { label }
        }
        "super_expression" => ExprRef::Super,
        "simple_identifier" => ExprRef::Name(unquote(node_text(source, node))),
        "parenthesized_expression" => named_children(node)
            .into_iter()
            .next()
            .map_or(ExprRef::Unknown, |c| to_expr_ref(source, c)),
        "string_literal" => ExprRef::Typed(simple_type("String")),
        "character_literal" => ExprRef::Typed(simple_type("Char")),
        "boolean_literal" => ExprRef::Typed(simple_type("Boolean")),
        "integer_literal" | "hex_literal" | "bin_literal" => {
            let name = if node_text(source, node).ends_with(['L', 'l']) {
                "Long"
            } else {
                "Int"
            };
            ExprRef::Typed(simple_type(name))
        }
        "long_literal" => ExprRef::Typed(simple_type("Long")),
        "real_literal" => {
            let name = if node_text(source, node).ends_with(['f', 'F']) {
                "Float"
            } else {
                "Double"
            };
            ExprRef::Typed(simple_type(name))
        }
        "navigation_expression" => {
            let parts = named_children(node);
            let Some((base, suffixes)) = parts.split_first() else {
                return ExprRef::Unknown;
            };
            let mut cur = to_expr_ref(source, *base);
            for suffix in suffixes {
                if suffix.kind() == "navigation_suffix"
                    && let Some(id) = named_children(*suffix)
                        .into_iter()
                        .last()
                        .filter(|c| c.kind() == "simple_identifier")
                {
                    cur = ExprRef::Member {
                        receiver: Box::new(cur),
                        name: unquote(node_text(source, id)),
                    };
                } else {
                    return ExprRef::Unknown;
                }
            }
            cur
        }
        "call_expression" => {
            let parts = named_children(node);
            let Some(callee) = parts.first().copied() else {
                return ExprRef::Unknown;
            };
            let (args, lam, _) = parts
                .iter()
                .find(|c| c.kind() == "call_suffix")
                .copied()
                .map(unpack_call_suffix)
                .unwrap_or_default();
            let arg_count = args.len() + usize::from(lam.is_some());
            match callee.kind() {
                "simple_identifier" => {
                    let name = unquote(node_text(source, callee));
                    if let Some((_, ty)) = STDLIB_BUILDERS.iter().find(|(b, _)| *b == name) {
                        return ExprRef::Typed(simple_type(ty));
                    }
                    ExprRef::Call {
                        receiver: None,
                        name,
                        arg_count,
                    }
                }
                "navigation_expression" => {
                    if let ExprRef::Member { receiver, name } = to_expr_ref(source, callee) {
                        ExprRef::Call {
                            receiver: Some(receiver),
                            name,
                            arg_count,
                        }
                    } else {
                        ExprRef::Unknown
                    }
                }
                _ => ExprRef::Unknown,
            }
        }
        _ => ExprRef::Unknown,
    }
}

pub(super) fn value_after_eq<'t>(source: &str, node: Node<'t>) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    let mut after_eq = false;
    for child in node.children(&mut cursor) {
        if after_eq && child.is_named() && !is_comment(child) {
            return Some(child);
        }
        after_eq |= !child.is_named() && node_text(source, child) == "=";
    }
    None
}

pub(super) fn property_value<'t>(source: &str, node: Node<'t>) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    let mut after_eq = false;
    for child in node.children(&mut cursor) {
        if child.kind() == "property_delegate" {
            return named_children(child).into_iter().next();
        }
        if after_eq && child.is_named() && !is_comment(child) {
            return Some(child);
        }
        after_eq |= !child.is_named() && node_text(source, child) == "=";
    }
    None
}
