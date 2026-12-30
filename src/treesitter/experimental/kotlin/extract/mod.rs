//! Tree-sitter AST extraction for a single Kotlin file.
//!
//! Produces a self-contained [`ParsedFile`] with imports, declarations,
//! signatures, local scope bindings, type expressions, and raw usage sites.
//! Comments are ignored; plain string contents are ignored while string
//! interpolations (`"$x"`, `"${f()}"`) are visited.

mod body;
mod infer;
mod ir;
mod state;

use tree_sitter::Node;

use super::ItemKind;

use self::infer::{expr_to_init, is_boolean_type, property_value, value_after_eq};
use self::ir::{
    LocalBinding, OwnerSnapshot, RawSignature, TYPE_NODE_KINDS, def_line, has_keyword,
    named_children, unquote,
};
use self::state::Extractor;

pub(super) use self::ir::{
    CallShape, EnclosingCtx, ExprRef, InitValue, ParamType, ParsedFile, RawDecl, RawImport, RawRef,
    RawRefKind, RawType, Visibility, flatten_expr_segments,
};

struct ParamMetrics {
    arity: usize,
    booleans: usize,
    min_arity: usize,
    max_arity: usize,
    param_types: Vec<ParamType>,
}

pub(super) fn parse_file(source: &str, root: Node<'_>) -> ParsedFile {
    let mut extractor = Extractor {
        source,
        out: ParsedFile {
            has_parse_error: root.has_error(),
            ..ParsedFile::default()
        },
        owners: Vec::new(),
        scopes: Vec::new(),
        type_params: Vec::new(),
        lambda_receivers: Vec::new(),
        extension_stack: Vec::new(),
        static_depth: 1,
        in_companion: None,
    };
    extractor.visit_root(root);
    extractor.out
}

impl Extractor<'_> {
    fn visit_root(&mut self, root: Node<'_>) {
        for child in named_children(root) {
            match child.kind() {
                "package_header" => {}
                "import_list" => {
                    for imp in named_children(child) {
                        self.extract_import(imp);
                    }
                }
                "import_header" => self.extract_import(child),
                "class_declaration" | "object_declaration" => self.extract_type_decl(child),
                "function_declaration" => self.extract_function(child, false),
                "property_declaration" => self.extract_property(child, false, false, None),
                "type_alias" => self.extract_type_alias(child),
                _ => {}
            }
        }
    }

    fn extract_import(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        let Some(ident) = parts.iter().find(|p| p.kind() == "identifier") else {
            return;
        };
        let segments: Vec<String> = named_children(*ident)
            .into_iter()
            .map(|s| unquote(self.text(s)))
            .filter(|s| !s.is_empty())
            .collect();
        if segments.is_empty() {
            return;
        }
        let wildcard = parts.iter().any(|p| p.kind() == "wildcard_import");
        let alias = parts
            .iter()
            .find(|p| p.kind() == "import_alias")
            .and_then(|a| named_children(*a).into_iter().next())
            .map(|n| unquote(self.text(n)));
        self.out.imports.push(RawImport {
            segments,
            wildcard,
            alias,
        });
    }

    fn extract_type_alias(&mut self, node: Node<'_>) {
        let Some(id) = named_children(node)
            .into_iter()
            .find(|c| c.kind() == "type_identifier")
        else {
            return;
        };
        let bare_name = unquote(self.text(id));
        let mods = self.modifiers(node);
        let owner_path = self.owner_path();
        let owner = self.current_owner().map(|o| o.decl_index);
        let line = def_line(node);
        let tp = self.extract_type_params(node);
        self.type_params.push(tp);
        self.visit_annotations(node);
        self.visit_type_param_bounds(node);
        let target_node = named_children(node)
            .into_iter()
            .find(|c| TYPE_NODE_KINDS.contains(&c.kind()));
        let value_type = target_node.and_then(|t| self.parse_type(t));
        if let Some(t) = target_node {
            self.emit_type_refs(t);
        }
        self.type_params.pop();
        let declared_name = Self::format_declared_name(&owner_path, &bare_name);
        self.out.decls.push(RawDecl {
            owner,
            owner_path,
            bare_name,
            declared_name,
            line,
            kind: ItemKind::Type,
            visibility: Self::visibility(&mods),
            is_static: true,
            is_expect: mods.iter().any(|m| m == "expect"),
            is_actual: mods.iter().any(|m| m == "actual"),
            is_object: false,
            companion_name: self.in_companion.clone(),
            receiver_type: None,
            value_type,
            init: None,
            supertypes: Vec::new(),
            param_types: Vec::new(),
            min_arity: 0,
            max_arity: 0,
            is_callable: false,
        });
    }

    fn extract_type_decl(&mut self, node: Node<'_>) {
        let Some(id) = named_children(node)
            .into_iter()
            .find(|c| c.kind() == "type_identifier")
        else {
            return;
        };
        let bare_name = unquote(self.text(id));
        let mods = self.modifiers(node);
        let is_object = node.kind() == "object_declaration";
        let is_interface = has_keyword(self.source, node, "interface");
        let is_inner = !is_object && mods.iter().any(|m| m == "inner");
        let parent_owner = self.current_owner().map(|o| o.decl_index);
        let owner_path = self.owner_path();
        let declared_name = Self::format_declared_name(&owner_path, &bare_name);
        let mut full_path = owner_path.clone();
        full_path.push(bare_name.clone());

        let decl_index = self.out.decls.len();
        self.out.decls.push(RawDecl {
            owner: parent_owner,
            owner_path,
            bare_name,
            declared_name,
            line: def_line(node),
            kind: ItemKind::Type,
            visibility: Self::visibility(&mods),
            is_static: is_object,
            is_expect: mods.iter().any(|m| m == "expect"),
            is_actual: mods.iter().any(|m| m == "actual"),
            is_object,
            companion_name: self.in_companion.clone(),
            receiver_type: None,
            value_type: None,
            init: None,
            supertypes: Vec::new(),
            param_types: Vec::new(),
            min_arity: 0,
            max_arity: 0,
            is_callable: false,
        });

        let tp = self.extract_type_params(node);
        self.type_params.push(tp);
        self.visit_annotations(node);
        self.visit_type_param_bounds(node);

        let mut ctor_bindings = Vec::new();
        let mut ctor_params = Vec::new();
        if let Some(ctor) = named_children(node)
            .into_iter()
            .find(|c| c.kind() == "primary_constructor")
        {
            for param in named_children(ctor) {
                if param.kind() == "class_parameter" {
                    let pname = named_children(param)
                        .into_iter()
                        .find(|c| c.kind() == "simple_identifier")
                        .map(|n| unquote(self.text(n)));
                    let ptype = named_children(param)
                        .into_iter()
                        .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
                        .and_then(|t| self.parse_type(t));
                    if let Some(name) = pname {
                        ctor_bindings.push(LocalBinding {
                            name: name.clone(),
                            ty: ptype.clone(),
                            init: None,
                        });
                        ctor_params.push((param, name, ptype));
                    }
                }
            }
        }

        // Delegation specifiers (supertypes + constructor invocations + delegation exprs).
        let mut supertypes = Vec::new();
        let mut delegation_exprs = Vec::new();
        for child in named_children(node) {
            if child.kind() == "delegation_specifier" {
                for spec in named_children(child) {
                    match spec.kind() {
                        "constructor_invocation" => {
                            for inner in named_children(spec) {
                                if TYPE_NODE_KINDS.contains(&inner.kind()) {
                                    if let Some(t) = self.parse_type(inner) {
                                        supertypes.push(t);
                                    }
                                    self.emit_type_refs(inner);
                                } else if inner.kind() == "value_arguments" {
                                    delegation_exprs.push(inner);
                                }
                            }
                        }
                        "explicit_delegation" => {
                            for inner in named_children(spec) {
                                if TYPE_NODE_KINDS.contains(&inner.kind()) {
                                    if let Some(t) = self.parse_type(inner) {
                                        supertypes.push(t);
                                    }
                                    self.emit_type_refs(inner);
                                } else {
                                    delegation_exprs.push(inner);
                                }
                            }
                        }
                        k if TYPE_NODE_KINDS.contains(&k) => {
                            if let Some(t) = self.parse_type(spec) {
                                supertypes.push(t);
                            }
                            self.emit_type_refs(spec);
                        }
                        _ => {}
                    }
                }
            }
        }
        self.out.decls[decl_index].supertypes = supertypes;

        let saved_companion = self.in_companion.take();
        self.owners.push(OwnerSnapshot {
            decl_index,
            path: full_path.clone(),
            is_inner,
        });
        let saved_static = self.static_depth;
        self.static_depth = usize::from(is_object);

        // Emit primary constructor fields and visit parameter types/defaults.
        self.push_scope();
        for b in &ctor_bindings {
            self.bind_local(b.clone());
        }
        for expr in delegation_exprs {
            if expr.kind() == "value_arguments" {
                self.visit_value_arguments(expr);
            } else {
                self.visit_expr(expr);
            }
        }
        for (param, name, ptype) in ctor_params {
            self.visit_annotations(param);
            if let Some(t_node) = named_children(param)
                .into_iter()
                .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
            {
                self.emit_type_refs(t_node);
            }
            if let Some(default) = value_after_eq(self.source, param) {
                self.visit_expr(default);
            }
            let has_binding = named_children(param)
                .into_iter()
                .any(|c| c.kind() == "binding_pattern_kind");
            if has_binding {
                let pmods = self.modifiers(param);
                let declared_name = Self::format_declared_name(&full_path, &name);
                self.out.decls.push(RawDecl {
                    owner: Some(decl_index),
                    owner_path: full_path.clone(),
                    bare_name: name,
                    declared_name,
                    line: def_line(param),
                    kind: ItemKind::Field,
                    visibility: Self::visibility(&pmods),
                    is_static: false,
                    is_expect: pmods.iter().any(|m| m == "expect"),
                    is_actual: pmods.iter().any(|m| m == "actual"),
                    is_object: false,
                    companion_name: None,
                    receiver_type: None,
                    value_type: ptype,
                    init: None,
                    supertypes: Vec::new(),
                    param_types: Vec::new(),
                    min_arity: 0,
                    max_arity: 0,
                    is_callable: false,
                });
            }
        }
        self.pop_scope();

        // Visit class/enum body.
        for body in named_children(node) {
            if matches!(body.kind(), "class_body" | "enum_class_body") {
                self.visit_class_body(body, is_object, is_interface, &ctor_bindings);
            }
        }

        self.static_depth = saved_static;
        self.owners.pop();
        self.in_companion = saved_companion;
        self.type_params.pop();
    }

    fn visit_class_body(
        &mut self,
        body: Node<'_>,
        is_object: bool,
        is_interface: bool,
        ctor_bindings: &[LocalBinding],
    ) {
        let members = named_children(body);
        let mut i = 0;
        while i < members.len() {
            let member = members[i];
            match member.kind() {
                "property_declaration" => {
                    // Collect sibling getter/setter nodes that the grammar places right after.
                    let mut extra = Vec::new();
                    let mut j = i + 1;
                    while j < members.len() {
                        match members[j].kind() {
                            "getter" | "setter" => {
                                extra.push(members[j]);
                                j += 1;
                            }
                            k if k.contains("comment") => j += 1,
                            _ => break,
                        }
                    }
                    self.extract_property_with_siblings(
                        member,
                        &extra,
                        is_object,
                        is_interface,
                        Some(ctor_bindings),
                    );
                    i = j;
                    continue;
                }
                "function_declaration" => self.extract_function(member, is_object),
                "class_declaration" | "object_declaration" => self.extract_type_decl(member),
                "type_alias" => self.extract_type_alias(member),
                "companion_object" => {
                    let comp_name = named_children(member)
                        .into_iter()
                        .find(|c| c.kind() == "type_identifier")
                        .map(|n| unquote(self.text(n)))
                        .unwrap_or_else(|| "Companion".to_owned());
                    let prev_comp = self.in_companion.replace(comp_name);
                    let prev_static = self.static_depth;
                    self.static_depth += 1;
                    for inner_body in named_children(member) {
                        if inner_body.kind() == "class_body" {
                            self.visit_class_body(inner_body, true, false, &[]);
                        }
                    }
                    self.static_depth = prev_static;
                    self.in_companion = prev_comp;
                }
                "anonymous_initializer" => {
                    self.push_scope();
                    for b in ctor_bindings {
                        self.bind_local(b.clone());
                    }
                    self.visit_block_statements(member);
                    self.pop_scope();
                }
                "secondary_constructor" => {
                    self.extract_secondary_constructor(member);
                }
                "enum_entry" => {
                    if let Some(id) = named_children(member)
                        .into_iter()
                        .find(|c| c.kind() == "simple_identifier")
                    {
                        let bare_name = unquote(self.text(id));
                        let owner = self.current_owner().map(|o| o.decl_index);
                        let owner_path = self.owner_path();
                        let declared_name = Self::format_declared_name(&owner_path, &bare_name);
                        let entry_ty = self.current_owner().and_then(|o| {
                            o.path.last().map(|_| RawType {
                                path: o.path.clone(),
                                nullable: false,
                            })
                        });
                        self.out.decls.push(RawDecl {
                            owner,
                            owner_path,
                            bare_name,
                            declared_name,
                            line: def_line(member),
                            kind: ItemKind::Constant,
                            visibility: Visibility::Public,
                            is_static: true,
                            is_expect: false,
                            is_actual: false,
                            is_object: false,
                            companion_name: None,
                            receiver_type: None,
                            value_type: entry_ty,
                            init: None,
                            supertypes: Vec::new(),
                            param_types: Vec::new(),
                            min_arity: 0,
                            max_arity: 0,
                            is_callable: false,
                        });
                        let prev_static = self.static_depth;
                        self.static_depth += 1;
                        for part in named_children(member) {
                            match part.kind() {
                                "value_arguments" => self.visit_value_arguments(part),
                                "class_body" => self.visit_anonymous_body(part),
                                _ => {}
                            }
                        }
                        self.static_depth = prev_static;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn extract_secondary_constructor(&mut self, node: Node<'_>) {
        self.push_scope();
        self.visit_annotations(node);
        for part in named_children(node) {
            match part.kind() {
                "function_value_parameters" => self.visit_and_bind_params(part),
                "constructor_delegation_call" => {
                    for arg in named_children(part) {
                        if arg.kind() == "value_arguments" {
                            self.visit_value_arguments(arg);
                        }
                    }
                }
                "statements" => self.visit_statements(part),
                _ => {}
            }
        }
        self.pop_scope();
    }

    fn extract_function(&mut self, node: Node<'_>, in_static_owner: bool) {
        let parts = named_children(node);
        let Some(id) = parts.iter().find(|c| c.kind() == "simple_identifier") else {
            return;
        };
        let bare_name = unquote(self.text(*id));
        let mods = self.modifiers(node);
        let is_override = mods.iter().any(|m| m == "override");

        let tp = self.extract_type_params(node);
        self.type_params.push(tp);
        self.visit_annotations(node);
        self.visit_type_param_bounds(node);

        let receiver_node = node.child_by_field_name("receiver").and_then(|r| {
            named_children(r)
                .into_iter()
                .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
        });
        let receiver_type = receiver_node.and_then(|t| self.parse_type(t));
        if let Some(r_node) = receiver_node {
            self.emit_type_refs(r_node);
        }

        let params_idx = parts
            .iter()
            .position(|p| p.kind() == "function_value_parameters");
        let ret_node = params_idx.and_then(|idx| {
            parts[idx..]
                .iter()
                .find(|p| TYPE_NODE_KINDS.contains(&p.kind()))
                .copied()
        });
        let return_type = ret_node.and_then(|t| self.parse_type(t));
        if let Some(r_node) = ret_node {
            self.emit_type_refs(r_node);
        }

        let metrics = params_idx
            .map(|idx| self.measure_params(parts[idx]))
            .unwrap_or(ParamMetrics {
                arity: 0,
                booleans: 0,
                min_arity: 0,
                max_arity: 0,
                param_types: Vec::new(),
            });

        let owner = self.current_owner().map(|o| o.decl_index);
        let owner_path = self.owner_path();
        let declared_name = Self::format_declared_name(&owner_path, &bare_name);
        let line = def_line(node);
        let is_static = in_static_owner || self.owners.is_empty();
        let decl_index = self.out.decls.len();

        self.out.decls.push(RawDecl {
            owner,
            owner_path,
            bare_name: bare_name.clone(),
            declared_name: declared_name.clone(),
            line,
            kind: ItemKind::Function,
            visibility: Self::visibility(&mods),
            is_static,
            is_expect: mods.iter().any(|m| m == "expect"),
            is_actual: mods.iter().any(|m| m == "actual"),
            is_object: false,
            companion_name: self.in_companion.clone(),
            receiver_type: receiver_type.clone(),
            value_type: return_type,
            init: None,
            supertypes: Vec::new(),
            param_types: metrics.param_types,
            min_arity: metrics.min_arity,
            max_arity: metrics.max_arity,
            is_callable: true,
        });
        if !is_override && params_idx.is_some() {
            self.out.signatures.push(RawSignature {
                decl_index,
                name: declared_name,
                line,
                arity: metrics.arity,
                booleans: metrics.booleans,
            });
        }

        let params_node = params_idx.map(|idx| parts[idx]);
        let body_node = parts.iter().find(|p| p.kind() == "function_body").copied();
        self.visit_function_exec_body(
            node,
            params_node,
            body_node,
            bare_name,
            receiver_type,
            is_static,
        );
        self.type_params.pop();
    }

    fn measure_params(&self, params: Node<'_>) -> ParamMetrics {
        let children = named_children(params);
        let mut arity = 0usize;
        let mut booleans = 0usize;
        let mut required = 0usize;
        let mut has_vararg = false;
        let mut pending_vararg = false;
        let mut param_types = Vec::new();

        for (i, part) in children.iter().copied().enumerate() {
            match part.kind() {
                "parameter_modifiers" => {
                    if named_children(part)
                        .into_iter()
                        .any(|m| self.text(m).trim() == "vararg")
                    {
                        pending_vararg = true;
                    }
                }
                "parameter" => {
                    arity += 1;
                    let ty_node = named_children(part)
                        .into_iter()
                        .find(|c| TYPE_NODE_KINDS.contains(&c.kind()));
                    param_types.push(ParamType {
                        ty: ty_node.and_then(|t| self.parse_type(t)),
                        is_vararg: pending_vararg,
                    });
                    if !pending_vararg && ty_node.is_some_and(|t| is_boolean_type(self.source, t)) {
                        booleans += 1;
                    }
                    let has_default = children.get(i + 1).is_some_and(|next| {
                        !matches!(next.kind(), "parameter" | "parameter_modifiers")
                    });
                    if pending_vararg {
                        has_vararg = true;
                        pending_vararg = false;
                    } else if !has_default {
                        required += 1;
                    }
                }
                _ => {}
            }
        }
        let max_arity = if has_vararg { usize::MAX } else { arity };
        ParamMetrics {
            arity,
            booleans,
            min_arity: required,
            max_arity,
            param_types,
        }
    }

    fn extract_property(
        &mut self,
        node: Node<'_>,
        in_static_owner: bool,
        in_interface: bool,
        ctor_bindings: Option<&[LocalBinding]>,
    ) {
        self.extract_property_with_siblings(
            node,
            &[],
            in_static_owner,
            in_interface,
            ctor_bindings,
        );
    }

    fn extract_property_with_siblings(
        &mut self,
        node: Node<'_>,
        siblings: &[Node<'_>],
        in_static_owner: bool,
        in_interface: bool,
        ctor_bindings: Option<&[LocalBinding]>,
    ) {
        let parts = named_children(node);
        let Some(var_decl) = parts.iter().find(|c| c.kind() == "variable_declaration") else {
            return;
        };
        let Some(id) = named_children(*var_decl)
            .into_iter()
            .find(|c| c.kind() == "simple_identifier")
        else {
            return;
        };
        let bare_name = unquote(self.text(id));
        let mods = self.modifiers(node);
        let is_val = parts
            .iter()
            .find(|c| c.kind() == "binding_pattern_kind")
            .is_some_and(|k| self.text(*k).trim() == "val");
        let delegated = parts.iter().any(|c| c.kind() == "property_delegate");
        let value = property_value(self.source, node);

        self.visit_annotations(node);
        let receiver_node = node.child_by_field_name("receiver").and_then(|r| {
            named_children(r)
                .into_iter()
                .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
        });
        let receiver_type = receiver_node.and_then(|t| self.parse_type(t));
        if let Some(r_node) = receiver_node {
            self.emit_type_refs(r_node);
        }

        let ty_node = named_children(*var_decl)
            .into_iter()
            .find(|c| TYPE_NODE_KINDS.contains(&c.kind()));
        let declared_type = ty_node.and_then(|t| self.parse_type(t));
        if let Some(t) = ty_node {
            self.emit_type_refs(t);
        }
        let init_value = value
            .filter(|_| !delegated)
            .and_then(|v| expr_to_init(self.source, v));
        let inferred_type = declared_type.clone().or_else(|| match &init_value {
            Some(InitValue::KnownType(t)) => Some(t.clone()),
            _ => None,
        });

        let mut accessors: Vec<Node<'_>> = parts
            .iter()
            .copied()
            .filter(|c| matches!(c.kind(), "getter" | "setter"))
            .collect();
        accessors.extend(siblings.iter().copied());
        let has_getter = accessors.iter().any(|a| {
            a.kind() == "getter"
                && named_children(*a)
                    .iter()
                    .any(|c| c.kind() == "function_body")
        });

        let is_top = self.owners.is_empty();
        let is_static = in_static_owner || is_top;
        let abstract_iface = in_interface && value.is_none();
        let kind = if has_getter || receiver_type.is_some() || abstract_iface {
            ItemKind::Function
        } else if is_top || (in_static_owner && is_val) {
            ItemKind::Constant
        } else {
            ItemKind::Field
        };

        let owner = self.current_owner().map(|o| o.decl_index);
        let owner_path = self.owner_path();
        let declared_name = Self::format_declared_name(&owner_path, &bare_name);

        self.out.decls.push(RawDecl {
            owner,
            owner_path,
            bare_name: bare_name.clone(),
            declared_name,
            line: def_line(node),
            kind,
            visibility: Self::visibility(&mods),
            is_static,
            is_expect: mods.iter().any(|m| m == "expect"),
            is_actual: mods.iter().any(|m| m == "actual"),
            is_object: false,
            companion_name: self.in_companion.clone(),
            receiver_type: receiver_type.clone(),
            value_type: inferred_type.clone(),
            init: init_value,
            supertypes: Vec::new(),
            param_types: Vec::new(),
            min_arity: 0,
            max_arity: 0,
            is_callable: false,
        });

        let prev_static = self.static_depth;
        if is_static && receiver_type.is_none() {
            self.static_depth += 1;
        }
        if let Some(ext) = &receiver_type {
            self.extension_stack.push((Some(bare_name), ext.clone()));
        }
        if let Some(val) = value {
            self.push_scope();
            if let Some(ctor) = ctor_bindings {
                for b in ctor {
                    self.bind_local(b.clone());
                }
            }
            self.visit_expr(val);
            self.pop_scope();
        }
        for acc in accessors {
            self.push_scope();
            self.bind_local(LocalBinding {
                name: "field".to_owned(),
                ty: inferred_type.clone(),
                init: None,
            });
            if acc.kind() == "setter" {
                let param_name = named_children(acc)
                    .into_iter()
                    .find(|c| c.kind() == "parameter_with_optional_type")
                    .and_then(|p| {
                        named_children(p)
                            .into_iter()
                            .find(|c| c.kind() == "simple_identifier")
                    })
                    .map(|n| unquote(self.text(n)))
                    .unwrap_or_else(|| "value".to_owned());
                self.bind_local(LocalBinding {
                    name: param_name,
                    ty: inferred_type.clone(),
                    init: None,
                });
            }
            if let Some(body) = named_children(acc)
                .into_iter()
                .find(|c| c.kind() == "function_body")
            {
                self.visit_function_body(body);
            }
            self.pop_scope();
        }
        if receiver_type.is_some() {
            self.extension_stack.pop();
        }
        self.static_depth = prev_static;
    }
}
