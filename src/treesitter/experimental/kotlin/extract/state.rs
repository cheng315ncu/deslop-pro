//! Shared mutable extractor state, scope management, and reference emission.

use std::collections::HashSet;

use tree_sitter::Node;

use super::infer::{InferCtx, infer_simple_node_type, parse_type};
use super::ir::{
    CallShape, EnclosingCtx, ExprRef, LocalBinding, OwnerSnapshot, ParsedFile, RawRef, RawRefKind,
    RawType, Scope, TYPE_NODE_KINDS, Visibility, line_of, named_children, node_text, unquote,
};

pub(super) struct Extractor<'a> {
    pub source: &'a str,
    pub out: ParsedFile,
    pub owners: Vec<OwnerSnapshot>,
    pub scopes: Vec<Scope>,
    pub type_params: Vec<Vec<String>>,
    /// `Some(ty)` for known receiver type, `None` for unknown receiver type.
    pub lambda_receivers: Vec<Option<RawType>>,
    /// `(fn_name, receiver_type)` for enclosing extension functions/properties.
    pub extension_stack: Vec<(Option<String>, RawType)>,
    pub static_depth: usize,
    pub in_companion: Option<String>,
}

impl<'a> Extractor<'a> {
    pub fn text(&self, node: Node<'_>) -> &'a str {
        node_text(self.source, node)
    }

    pub fn parse_type(&self, node: Node<'_>) -> Option<RawType> {
        parse_type(self.source, node, &self.type_params)
    }

    pub fn infer_simple_node_type(&self, node: Node<'_>) -> Option<RawType> {
        let ctx = InferCtx {
            source: self.source,
            scopes: &self.scopes,
            owners: &self.owners,
            extension_stack: &self.extension_stack,
        };
        infer_simple_node_type(&ctx, node)
    }

    pub fn modifiers(&self, node: Node<'_>) -> Vec<String> {
        let mut mods = Vec::new();
        for child in named_children(node) {
            if child.kind() == "modifiers" {
                for m in named_children(child) {
                    if !matches!(m.kind(), "annotation" | "context_receiver") {
                        mods.push(self.text(m).trim().to_owned());
                    }
                }
            }
        }
        mods
    }

    pub fn visibility(mods: &[String]) -> Visibility {
        if mods.iter().any(|m| m == "private") {
            Visibility::Private
        } else if mods.iter().any(|m| m == "internal") {
            Visibility::Internal
        } else if mods.iter().any(|m| m == "protected") {
            Visibility::Protected
        } else {
            Visibility::Public
        }
    }

    pub fn extract_type_params(&self, node: Node<'_>) -> Vec<String> {
        let mut names = Vec::new();
        for child in named_children(node) {
            if child.kind() == "type_parameters" {
                for tp in named_children(child) {
                    if tp.kind() == "type_parameter"
                        && let Some(id) = named_children(tp)
                            .into_iter()
                            .find(|c| c.kind() == "type_identifier")
                    {
                        names.push(unquote(self.text(id)));
                    }
                }
            }
        }
        names
    }

    pub fn visit_type_param_bounds(&mut self, node: Node<'_>) {
        for child in named_children(node) {
            if matches!(child.kind(), "type_parameters" | "type_constraints") {
                for inner in named_children(child) {
                    for part in named_children(inner) {
                        if TYPE_NODE_KINDS.contains(&part.kind()) {
                            self.emit_type_refs(part);
                        }
                    }
                }
            }
        }
    }

    pub fn current_owner(&self) -> Option<&OwnerSnapshot> {
        self.owners.last()
    }

    pub fn owner_path(&self) -> Vec<String> {
        self.owners
            .last()
            .map(|o| o.path.clone())
            .unwrap_or_default()
    }

    pub fn format_declared_name(owner_path: &[String], bare: &str) -> String {
        if owner_path.is_empty() {
            bare.to_owned()
        } else {
            format!("{}::{bare}", owner_path.join("::"))
        }
    }

    pub fn collect_var_decl_names(&self, node: Node<'_>, out: &mut Vec<String>) {
        match node.kind() {
            "multi_variable_declaration" => {
                for c in named_children(node) {
                    self.collect_var_decl_names(c, out);
                }
            }
            "variable_declaration" => {
                if let Some(id) = named_children(node)
                    .into_iter()
                    .find(|c| c.kind() == "simple_identifier")
                {
                    out.push(unquote(self.text(id)));
                }
            }
            _ => {}
        }
    }

    pub fn enclosing_ctx(&self) -> EnclosingCtx {
        EnclosingCtx {
            owners: self.owners.clone(),
            extension_receiver: self.extension_stack.last().map(|(_, t)| t.clone()),
            static_context: self.static_depth > 0,
        }
    }

    pub fn emit_type_refs(&mut self, node: Node<'_>) {
        match node.kind() {
            "user_type" => {
                let mut segments = Vec::new();
                for child in named_children(node) {
                    match child.kind() {
                        "type_identifier" => segments.push(unquote(self.text(child))),
                        "type_arguments" => {
                            for proj in named_children(child) {
                                for inner in named_children(proj) {
                                    if TYPE_NODE_KINDS.contains(&inner.kind()) {
                                        self.emit_type_refs(inner);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if !segments.is_empty() {
                    self.emit_type_path(line_of(node), segments);
                }
            }
            "nullable_type" | "not_nullable_type" | "parenthesized_type" => {
                for child in named_children(node) {
                    if TYPE_NODE_KINDS.contains(&child.kind()) {
                        self.emit_type_refs(child);
                    }
                }
            }
            "function_type" => {
                for child in named_children(node) {
                    match child.kind() {
                        "receiver_type" => {
                            for inner in named_children(child) {
                                if TYPE_NODE_KINDS.contains(&inner.kind()) {
                                    self.emit_type_refs(inner);
                                }
                            }
                        }
                        "function_type_parameters" => {
                            for p in named_children(child) {
                                if p.kind() == "parameter" {
                                    for inner in named_children(p) {
                                        if TYPE_NODE_KINDS.contains(&inner.kind()) {
                                            self.emit_type_refs(inner);
                                        }
                                    }
                                } else if TYPE_NODE_KINDS.contains(&p.kind()) {
                                    self.emit_type_refs(p);
                                }
                            }
                        }
                        k if TYPE_NODE_KINDS.contains(&k) => self.emit_type_refs(child),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pub fn emit_type_path(&mut self, line: u32, segments: Vec<String>) {
        let in_type_params: Vec<String> = self
            .type_params
            .iter()
            .flat_map(|v| v.iter().cloned())
            .collect();
        self.out.refs.push(RawRef {
            line,
            kind: RawRefKind::TypePath {
                segments,
                in_type_params,
            },
            enclosing_owner_ids: self.owners.iter().map(|o| o.decl_index).collect(),
            locals: self.snapshot_locals(),
            shadowed_names: self.snapshot_names(),
            lambda_receivers: Vec::new(),
        });
    }

    pub fn emit_bare_ref(&mut self, line: u32, name: String, call: CallShape) {
        self.out.refs.push(RawRef {
            line,
            kind: RawRefKind::Bare {
                name,
                call,
                enclosing: self.enclosing_ctx(),
            },
            enclosing_owner_ids: self.owners.iter().map(|o| o.decl_index).collect(),
            locals: self.snapshot_locals(),
            shadowed_names: self.snapshot_names(),
            lambda_receivers: self.lambda_receivers.clone(),
        });
    }

    pub fn emit_member_ref(&mut self, line: u32, expr: ExprRef, member: String, call: CallShape) {
        self.out.refs.push(RawRef {
            line,
            kind: RawRefKind::Member {
                expr,
                member,
                call,
                enclosing: self.enclosing_ctx(),
            },
            enclosing_owner_ids: self.owners.iter().map(|o| o.decl_index).collect(),
            locals: self.snapshot_locals(),
            shadowed_names: self.snapshot_names(),
            lambda_receivers: self.lambda_receivers.clone(),
        });
    }

    pub fn emit_callable_ref(&mut self, line: u32, target: Option<ExprRef>, name: String) {
        self.out.refs.push(RawRef {
            line,
            kind: RawRefKind::CallableRef {
                target,
                name,
                enclosing: self.enclosing_ctx(),
            },
            enclosing_owner_ids: self.owners.iter().map(|o| o.decl_index).collect(),
            locals: self.snapshot_locals(),
            shadowed_names: self.snapshot_names(),
            lambda_receivers: self.lambda_receivers.clone(),
        });
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(Scope::default());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn bind_local(&mut self, binding: LocalBinding) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.names.insert(binding.name.clone());
            scope.locals.push(binding);
        }
    }

    /// Record an untyped local binding so it shadows any outer typed local of the
    /// same name during both type inference and member resolution.
    pub fn bind_name(&mut self, name: String) {
        self.bind_local(LocalBinding {
            name,
            ty: None,
            init: None,
        });
    }

    pub fn snapshot_locals(&self) -> Vec<LocalBinding> {
        let mut out = Vec::new();
        for scope in &self.scopes {
            out.extend(scope.locals.iter().cloned());
        }
        out
    }

    pub fn snapshot_names(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        for scope in &self.scopes {
            out.extend(scope.names.iter().cloned());
        }
        out
    }
}
