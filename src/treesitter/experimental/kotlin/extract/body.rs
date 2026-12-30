//! Statement, body, expression, annotation, and parameter extraction.

use tree_sitter::Node;

use super::infer::{expr_to_init, property_value, to_expr_ref, unpack_call_suffix};
use super::ir::{
    CallShape, ExprRef, InitValue, LocalBinding, RawType, TYPE_NODE_KINDS, is_binary_expr,
    is_comment, line_of, named_children, unquote,
};
use super::state::Extractor;

const STDLIB_SCOPE_RECEIVER: [&str; 3] = ["apply", "run", "with"];
const STDLIB_SCOPE_IT: [&str; 4] = ["let", "also", "takeIf", "takeUnless"];

impl Extractor<'_> {
    pub fn visit_annotations(&mut self, node: Node<'_>) {
        for child in named_children(node) {
            if child.kind() == "modifiers" {
                for m in named_children(child) {
                    if m.kind() == "annotation" {
                        self.visit_single_annotation(m);
                    }
                }
            }
        }
    }

    pub fn visit_single_annotation(&mut self, ann: Node<'_>) {
        for part in named_children(ann) {
            match part.kind() {
                "use_site_target" => {}
                "constructor_invocation" => {
                    for c in named_children(part) {
                        if TYPE_NODE_KINDS.contains(&c.kind()) {
                            self.emit_type_refs(c);
                        } else if c.kind() == "value_arguments" {
                            self.visit_value_arguments(c);
                        }
                    }
                }
                k if TYPE_NODE_KINDS.contains(&k) => self.emit_type_refs(part),
                _ => {}
            }
        }
    }

    pub fn bind_context_params(&mut self, node: Node<'_>) {
        for child in named_children(node) {
            if child.kind() == "modifiers" {
                for m in named_children(child) {
                    if m.kind() == "context_receiver" {
                        for param in named_children(m) {
                            if param.kind() == "parameter" {
                                let name = named_children(param)
                                    .into_iter()
                                    .find(|c| c.kind() == "simple_identifier")
                                    .map(|n| unquote(self.text(n)));
                                let ty_node = named_children(param)
                                    .into_iter()
                                    .find(|c| TYPE_NODE_KINDS.contains(&c.kind()));
                                let ty = ty_node.and_then(|t| self.parse_type(t));
                                if let Some(t) = ty_node {
                                    self.emit_type_refs(t);
                                }
                                if let Some(name) = name {
                                    self.bind_local(LocalBinding {
                                        name,
                                        ty,
                                        init: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn visit_and_bind_params(&mut self, list: Node<'_>) {
        for part in named_children(list) {
            match part.kind() {
                "parameter" => {
                    let name = named_children(part)
                        .into_iter()
                        .find(|c| c.kind() == "simple_identifier")
                        .map(|n| unquote(self.text(n)));
                    let ty_node = named_children(part)
                        .into_iter()
                        .find(|c| TYPE_NODE_KINDS.contains(&c.kind()));
                    let ty = ty_node.and_then(|t| self.parse_type(t));
                    if let Some(t) = ty_node {
                        self.emit_type_refs(t);
                    }
                    if let Some(name) = name {
                        self.bind_local(LocalBinding {
                            name,
                            ty,
                            init: None,
                        });
                    }
                }
                "parameter_modifiers" => {
                    for m in named_children(part) {
                        if m.kind() == "annotation" {
                            self.visit_single_annotation(m);
                        }
                    }
                }
                _ => self.visit_expr(part),
            }
        }
    }

    pub fn visit_function_exec_body(
        &mut self,
        node: Node<'_>,
        params_node: Option<Node<'_>>,
        body_node: Option<Node<'_>>,
        bare_name: String,
        receiver_type: Option<RawType>,
        bump_static: bool,
    ) {
        let prev_static = self.static_depth;
        if bump_static {
            self.static_depth += 1;
        }
        let has_receiver = receiver_type.is_some();
        self.push_scope();
        self.bind_context_params(node);
        if let Some(params) = params_node {
            self.visit_and_bind_params(params);
        }
        if let Some(ext) = receiver_type {
            self.extension_stack.push((Some(bare_name), ext));
        }
        if let Some(body) = body_node {
            self.visit_function_body(body);
        }
        if has_receiver {
            self.extension_stack.pop();
        }
        self.pop_scope();
        self.static_depth = prev_static;
    }

    fn visit_local_function(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        let Some(id) = parts.iter().find(|c| c.kind() == "simple_identifier") else {
            return;
        };
        let bare_name = unquote(self.text(*id));
        // Bind before visiting the body so self-recursive local functions shadow outer ones.
        self.bind_name(bare_name.clone());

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
        if let Some(idx) = params_idx
            && let Some(ret_node) = parts[idx..]
                .iter()
                .find(|p| TYPE_NODE_KINDS.contains(&p.kind()))
                .copied()
        {
            self.emit_type_refs(ret_node);
        }

        let params_node = params_idx.map(|idx| parts[idx]);
        let body_node = parts.iter().find(|p| p.kind() == "function_body").copied();
        let bump_static = self.owners.is_empty();
        self.visit_function_exec_body(
            node,
            params_node,
            body_node,
            bare_name,
            receiver_type,
            bump_static,
        );
        self.type_params.pop();
    }

    pub fn visit_function_body(&mut self, body: Node<'_>) {
        self.push_scope();
        let children = named_children(body);
        if super::ir::has_keyword(self.source, body, "=") {
            for child in children {
                self.visit_expr(child);
            }
        } else {
            for child in children {
                if child.kind() == "statements" {
                    self.visit_statements(child);
                } else {
                    self.visit_statement(child);
                }
            }
        }
        self.pop_scope();
    }

    pub fn visit_block_statements(&mut self, node: Node<'_>) {
        for child in named_children(node) {
            if child.kind() == "statements" {
                self.visit_statements(child);
            }
        }
    }

    pub fn visit_statements(&mut self, node: Node<'_>) {
        for stmt in named_children(node) {
            self.visit_statement(stmt);
        }
    }

    fn visit_statement(&mut self, node: Node<'_>) {
        match node.kind() {
            "property_declaration" => self.visit_local_property(node),
            "destructuring_declaration" => self.visit_destructuring(node),
            "anonymous_initializer" => {
                self.push_scope();
                self.visit_block_statements(node);
                self.pop_scope();
            }
            "function_declaration" => self.visit_local_function(node),
            "class_declaration" | "object_declaration" => {
                if let Some(id) = named_children(node)
                    .into_iter()
                    .find(|c| c.kind() == "type_identifier")
                {
                    self.bind_name(unquote(self.text(id)));
                }
                self.push_scope();
                for child in named_children(node) {
                    if child.kind() == "primary_constructor" {
                        for param in named_children(child) {
                            if param.kind() == "class_parameter"
                                && let Some(id) = named_children(param)
                                    .into_iter()
                                    .find(|c| c.kind() == "simple_identifier")
                            {
                                self.bind_name(unquote(self.text(id)));
                            }
                        }
                    } else if matches!(child.kind(), "class_body" | "enum_class_body") {
                        self.visit_anonymous_body(child);
                    }
                }
                self.pop_scope();
            }
            "annotated_expression" => {
                for child in named_children(node) {
                    if child.kind() == "annotation" {
                        self.visit_single_annotation(child);
                    } else {
                        self.visit_statement(child);
                    }
                }
            }
            "for_statement" => {
                self.push_scope();
                let mut pending_names = Vec::new();
                for child in named_children(node) {
                    match child.kind() {
                        "variable_declaration" | "multi_variable_declaration" => {
                            self.collect_var_decl_names(child, &mut pending_names);
                        }
                        "annotation" | "label" => {}
                        "control_structure_body" => {
                            for name in pending_names.drain(..) {
                                self.bind_name(name);
                            }
                            self.visit_single_body(child);
                        }
                        _ => self.visit_expr(child),
                    }
                }
                self.pop_scope();
            }
            "while_statement" | "do_while_statement" => {
                for child in named_children(node) {
                    if child.kind() == "control_structure_body" {
                        self.visit_single_body(child);
                    } else {
                        self.visit_expr(child);
                    }
                }
            }
            "type_alias" | "label" | "getter" | "setter" => {}
            _ => self.visit_expr(node),
        }
    }

    fn visit_single_body(&mut self, node: Node<'_>) {
        self.push_scope();
        for child in named_children(node) {
            if child.kind() == "statements" {
                self.visit_statements(child);
            } else {
                self.visit_statement(child);
            }
        }
        self.pop_scope();
    }

    fn visit_local_property(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        let value = property_value(self.source, node);
        if let Some(val) = value {
            self.visit_expr(val);
        }
        if let Some(multi) = parts
            .iter()
            .find(|c| c.kind() == "multi_variable_declaration")
        {
            let mut names = Vec::new();
            self.collect_var_decl_names(*multi, &mut names);
            for name in names {
                self.bind_name(name);
            }
            return;
        }
        if let Some(vd) = parts.iter().find(|c| c.kind() == "variable_declaration") {
            let vd_parts = named_children(*vd);
            let name = vd_parts
                .iter()
                .find(|c| c.kind() == "simple_identifier")
                .map(|n| unquote(self.text(*n)));
            let ty_node = vd_parts
                .iter()
                .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
                .copied();
            let ty = ty_node.and_then(|t| self.parse_type(t));
            if let Some(t) = ty_node {
                self.emit_type_refs(t);
            }
            let init = value.and_then(|v| expr_to_init(self.source, v)).filter(
                |init| !matches!(init, InitValue::Name(other) if name.as_ref() == Some(other)),
            );
            let final_ty = ty.or_else(|| match &init {
                Some(InitValue::KnownType(t)) => Some(t.clone()),
                _ => None,
            });
            if let Some(name) = name {
                self.bind_local(LocalBinding {
                    name,
                    ty: final_ty,
                    init,
                });
            }
        }
    }

    fn visit_destructuring(&mut self, node: Node<'_>) {
        let value = property_value(self.source, node);
        let Some(multi) = named_children(node)
            .into_iter()
            .find(|c| c.kind() == "multi_variable_declaration")
        else {
            if let Some(v) = value {
                self.visit_expr(v);
            }
            return;
        };
        let entries = named_children(multi);
        let has_binding = entries.iter().any(|e| {
            named_children(*e)
                .into_iter()
                .any(|c| c.kind() == "binding_pattern_kind")
        });
        if has_binding {
            if let Some(v) = value {
                self.visit_expr(v);
            }
            let mut names = Vec::new();
            self.collect_var_decl_names(multi, &mut names);
            for name in names {
                self.bind_name(name);
            }
        } else {
            // Grammar misreads `data[k] = v` as destructuring without val/var.
            if let Some(mods) = named_children(node)
                .into_iter()
                .find(|c| c.kind() == "modifiers")
            {
                let base = unquote(self.text(mods));
                if !base.is_empty() {
                    self.emit_bare_ref(line_of(mods), base, CallShape::Value);
                }
            }
            for e in entries {
                if let Some(id) = named_children(e)
                    .into_iter()
                    .find(|c| c.kind() == "simple_identifier")
                {
                    self.emit_bare_ref(line_of(id), unquote(self.text(id)), CallShape::Value);
                }
            }
            if let Some(v) = value {
                self.visit_expr(v);
            }
        }
    }

    pub fn visit_anonymous_body(&mut self, body: Node<'_>) {
        let prev_static = self.static_depth;
        self.static_depth = 0;
        self.push_scope();
        let members = named_children(body);
        // Pre-bind non-extension member names so forward and recursive references
        // inside anonymous objects and local classes shadow outer bindings.
        for m in &members {
            match m.kind() {
                "function_declaration" => {
                    if m.child_by_field_name("receiver").is_none()
                        && let Some(id) = named_children(*m)
                            .into_iter()
                            .find(|c| c.kind() == "simple_identifier")
                    {
                        self.bind_name(unquote(self.text(id)));
                    }
                }
                "property_declaration" => {
                    if m.child_by_field_name("receiver").is_none()
                        && let Some(vd) = named_children(*m)
                            .into_iter()
                            .find(|c| c.kind() == "variable_declaration")
                        && let Some(id) = named_children(vd)
                            .into_iter()
                            .find(|c| c.kind() == "simple_identifier")
                    {
                        self.bind_name(unquote(self.text(id)));
                    }
                }
                "class_declaration" | "object_declaration" | "type_alias" => {
                    if let Some(id) = named_children(*m)
                        .into_iter()
                        .find(|c| c.kind() == "type_identifier")
                    {
                        self.bind_name(unquote(self.text(id)));
                    }
                }
                _ => {}
            }
        }
        for m in members {
            match m.kind() {
                "function_declaration" => {
                    self.push_scope();
                    let parts = named_children(m);
                    if let Some(p) = parts
                        .iter()
                        .find(|c| c.kind() == "function_value_parameters")
                    {
                        self.visit_and_bind_params(*p);
                    }
                    if let Some(b) = parts.iter().find(|c| c.kind() == "function_body") {
                        self.visit_function_body(*b);
                    }
                    self.pop_scope();
                }
                "property_declaration"
                | "anonymous_initializer"
                | "class_declaration"
                | "object_declaration" => self.visit_statement(m),
                _ => {}
            }
        }
        self.pop_scope();
        self.static_depth = prev_static;
    }

    pub fn visit_expr(&mut self, node: Node<'_>) {
        if is_comment(node) {
            return;
        }
        match node.kind() {
            "simple_identifier" | "interpolated_identifier" => {
                let name = unquote(self.text(node));
                if !name.is_empty() {
                    self.emit_bare_ref(line_of(node), name, CallShape::Value);
                }
            }
            "string_literal" => {
                // Only visit interpolated parts; ignore plain string content.
                for child in named_children(node) {
                    if matches!(
                        child.kind(),
                        "interpolated_identifier" | "interpolated_expression"
                    ) {
                        self.visit_expr(child);
                    }
                }
            }
            "interpolated_expression" | "parenthesized_expression" => {
                for child in named_children(node) {
                    self.visit_expr(child);
                }
            }
            "annotated_expression" => {
                for child in named_children(node) {
                    if child.kind() == "annotation" {
                        self.visit_single_annotation(child);
                    } else if child.kind() != "label" {
                        self.visit_expr(child);
                    }
                }
            }
            "navigation_expression" => self.visit_navigation(node, None),
            "call_expression" => self.visit_call(node),
            "indexing_expression" => {
                for child in named_children(node) {
                    if child.kind() == "indexing_suffix" {
                        for inner in named_children(child) {
                            self.visit_expr(inner);
                        }
                    } else {
                        self.visit_expr(child);
                    }
                }
            }
            "infix_expression" => {
                let parts = named_children(node);
                if let [left, op, right] = parts.as_slice() {
                    self.visit_expr(*left);
                    self.visit_expr(*right);
                    let recv = to_expr_ref(self.source, *left);
                    let op_name = unquote(self.text(*op));
                    self.emit_member_ref(line_of(*op), recv, op_name, CallShape::Call(1));
                } else {
                    for part in parts {
                        self.visit_expr(part);
                    }
                }
            }
            "callable_reference" => self.visit_callable_reference(node),
            "as_expression" | "check_expression" => {
                for child in named_children(node) {
                    if TYPE_NODE_KINDS.contains(&child.kind()) {
                        self.emit_type_refs(child);
                    } else {
                        self.visit_expr(child);
                    }
                }
            }
            "assignment" => {
                for child in named_children(node) {
                    if child.kind() == "directly_assignable_expression" {
                        self.visit_assign_target(child);
                    } else {
                        self.visit_expr(child);
                    }
                }
            }
            "if_expression" => {
                if let Some(cond) = node.child_by_field_name("condition") {
                    self.visit_expr(cond);
                }
                for arm in ["consequence", "alternative"] {
                    if let Some(a) = node.child_by_field_name(arm) {
                        self.visit_single_body(a);
                    }
                }
            }
            "when_expression" => self.visit_when(node),
            "try_expression" => {
                self.push_scope();
                for child in named_children(node) {
                    match child.kind() {
                        "statements" => self.visit_statements(child),
                        "catch_block" => {
                            self.pop_scope();
                            self.push_scope();
                            let pieces = named_children(child);
                            if let Some(id) =
                                pieces.iter().find(|c| c.kind() == "simple_identifier")
                            {
                                let ty_node = pieces
                                    .iter()
                                    .find(|c| TYPE_NODE_KINDS.contains(&c.kind()))
                                    .copied();
                                let ty = ty_node.and_then(|t| self.parse_type(t));
                                if let Some(t) = ty_node {
                                    self.emit_type_refs(t);
                                }
                                self.bind_local(LocalBinding {
                                    name: unquote(self.text(*id)),
                                    ty,
                                    init: None,
                                });
                            }
                            if let Some(stmts) = pieces.iter().find(|c| c.kind() == "statements") {
                                self.visit_statements(*stmts);
                            }
                        }
                        "finally_block" => {
                            self.pop_scope();
                            self.push_scope();
                            self.visit_block_statements(child);
                        }
                        _ => self.visit_statement(child),
                    }
                }
                self.pop_scope();
            }
            "lambda_literal" => self.visit_lambda(node, None, None),
            "annotated_lambda" => {
                for child in named_children(node) {
                    if child.kind() == "lambda_literal" {
                        self.visit_lambda(child, None, None);
                    } else if child.kind() == "annotation" {
                        self.visit_single_annotation(child);
                    }
                }
            }
            "anonymous_function" => {
                self.push_scope();
                for child in named_children(node) {
                    match child.kind() {
                        "function_value_parameters" => self.visit_and_bind_params(child),
                        "function_body" => self.visit_function_body(child),
                        k if TYPE_NODE_KINDS.contains(&k) => self.emit_type_refs(child),
                        _ => {}
                    }
                }
                self.pop_scope();
            }
            "object_literal" => {
                for child in named_children(node) {
                    match child.kind() {
                        "delegation_specifier" => {
                            for spec in named_children(child) {
                                if TYPE_NODE_KINDS.contains(&spec.kind()) {
                                    self.emit_type_refs(spec);
                                } else if spec.kind() == "constructor_invocation" {
                                    for c in named_children(spec) {
                                        if TYPE_NODE_KINDS.contains(&c.kind()) {
                                            self.emit_type_refs(c);
                                        } else if c.kind() == "value_arguments" {
                                            self.visit_value_arguments(c);
                                        }
                                    }
                                }
                            }
                        }
                        "class_body" => self.visit_anonymous_body(child),
                        _ => {}
                    }
                }
            }
            "property_declaration" => self.visit_local_property(node),
            "statements" | "control_structure_body" => self.visit_single_body(node),
            "jump_expression" => {
                for child in named_children(node) {
                    if child.kind() != "label" {
                        self.visit_expr(child);
                    }
                }
            }
            "this_expression" | "super_expression" | "integer_literal" | "long_literal"
            | "hex_literal" | "bin_literal" | "unsigned_literal" | "real_literal"
            | "character_literal" | "boolean_literal" | "null_literal" => {}
            _ => {
                // Iteratively handle left-nested binary expressions and other compound nodes.
                let mut stack = named_children(node);
                stack.reverse();
                while let Some(child) = stack.pop() {
                    if is_binary_expr(child.kind()) {
                        let mut sub = named_children(child);
                        sub.reverse();
                        stack.extend(sub);
                    } else {
                        self.visit_expr(child);
                    }
                }
            }
        }
    }

    fn visit_assign_target(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        if parts.is_empty() {
            return;
        }
        if parts.len() == 1 && parts[0].kind() == "simple_identifier" {
            self.emit_bare_ref(
                line_of(parts[0]),
                unquote(self.text(parts[0])),
                CallShape::Value,
            );
            return;
        }
        let Some((base, suffixes)) = parts.split_first() else {
            return;
        };
        let mut expr = to_expr_ref(self.source, *base);
        self.visit_expr(*base);
        for suffix in suffixes {
            match suffix.kind() {
                "navigation_suffix" => {
                    if let Some(id) = named_children(*suffix)
                        .into_iter()
                        .last()
                        .filter(|c| c.kind() == "simple_identifier")
                    {
                        let member = unquote(self.text(id));
                        self.emit_member_ref(
                            line_of(id),
                            expr.clone(),
                            member.clone(),
                            CallShape::Value,
                        );
                        expr = ExprRef::Member {
                            receiver: Box::new(expr),
                            name: member,
                        };
                    }
                }
                "indexing_suffix" => {
                    for inner in named_children(*suffix) {
                        self.visit_expr(inner);
                    }
                    expr = ExprRef::Unknown;
                }
                _ => self.visit_expr(*suffix),
            }
        }
    }

    fn visit_when(&mut self, node: Node<'_>) {
        self.push_scope();
        for child in named_children(node) {
            match child.kind() {
                "when_subject" => {
                    let mut var_name = None;
                    for inner in named_children(child) {
                        match inner.kind() {
                            "variable_declaration" => {
                                if let Some(id) = named_children(inner)
                                    .into_iter()
                                    .find(|c| c.kind() == "simple_identifier")
                                {
                                    var_name = Some(unquote(self.text(id)));
                                }
                            }
                            "annotation" => self.visit_single_annotation(inner),
                            _ => self.visit_expr(inner),
                        }
                    }
                    if let Some(name) = var_name {
                        self.bind_name(name);
                    }
                }
                "when_entry" => {
                    self.push_scope();
                    for piece in named_children(child) {
                        match piece.kind() {
                            "when_condition" => {
                                for cond in named_children(piece) {
                                    if cond.kind() == "type_test" {
                                        for t in named_children(cond) {
                                            if TYPE_NODE_KINDS.contains(&t.kind()) {
                                                self.emit_type_refs(t);
                                            }
                                        }
                                    } else {
                                        self.visit_expr(cond);
                                    }
                                }
                            }
                            "guard_condition" => {
                                for g in named_children(piece) {
                                    self.visit_expr(g);
                                }
                            }
                            _ => self.visit_single_body(piece),
                        }
                    }
                    self.pop_scope();
                }
                _ => {}
            }
        }
        self.pop_scope();
    }

    fn visit_navigation(&mut self, node: Node<'_>, call_args: Option<usize>) {
        let parts = named_children(node);
        let Some((base, suffixes)) = parts.split_first() else {
            return;
        };
        let mut expr = to_expr_ref(self.source, *base);
        self.visit_expr(*base);
        let last_idx = suffixes.len().saturating_sub(1);
        for (idx, suffix) in suffixes.iter().enumerate() {
            let call = match call_args {
                Some(args) if idx == last_idx => CallShape::Call(args),
                _ => CallShape::Value,
            };
            match suffix.kind() {
                "navigation_suffix" => {
                    if let Some(id) = named_children(*suffix)
                        .into_iter()
                        .last()
                        .filter(|c| c.kind() == "simple_identifier")
                    {
                        let member = unquote(self.text(id));
                        self.emit_member_ref(line_of(id), expr.clone(), member.clone(), call);
                        expr = ExprRef::Member {
                            receiver: Box::new(expr),
                            name: member,
                        };
                    }
                    // `Foo::class` already visited `Foo`.
                }
                _ => self.visit_expr(*suffix),
            }
        }
    }

    fn visit_call(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        let Some(callee) = parts.first().copied() else {
            return;
        };
        let call_suffix = parts.iter().find(|c| c.kind() == "call_suffix").copied();
        let (arg_nodes, trailing_lambda, type_args) =
            call_suffix.map(unpack_call_suffix).unwrap_or_default();
        let arg_count = arg_nodes.len() + usize::from(trailing_lambda.is_some());

        // Visit type arguments on the call (`foo<Bar>()`).
        for ta in type_args {
            for proj in named_children(ta) {
                for inner in named_children(proj) {
                    if TYPE_NODE_KINDS.contains(&inner.kind()) {
                        self.emit_type_refs(inner);
                    }
                }
            }
        }

        // Detect Kotlin scope functions (`apply`, `run`, `with`, `let`, `also`, `takeIf`, `takeUnless`).
        let mut scope_receiver: Option<Option<RawType>> = None;
        let mut scope_it: Option<Option<RawType>> = None;
        if trailing_lambda.is_some() {
            match callee.kind() {
                "simple_identifier" => {
                    let cname = unquote(self.text(callee));
                    if cname == "with" && arg_nodes.len() == 1 {
                        let ty = self.infer_simple_node_type(arg_nodes[0]);
                        scope_receiver = Some(ty);
                    }
                }
                "navigation_expression" => {
                    let nav_parts = named_children(callee);
                    if let (Some(base), Some(suffix)) = (nav_parts.first(), nav_parts.last())
                        && suffix.kind() == "navigation_suffix"
                        && let Some(id) = named_children(*suffix).into_iter().last()
                    {
                        let mname = unquote(self.text(id));
                        let recv_ty = self.infer_simple_node_type(*base);
                        if STDLIB_SCOPE_RECEIVER.contains(&mname.as_str()) {
                            scope_receiver = Some(recv_ty);
                        } else if STDLIB_SCOPE_IT.contains(&mname.as_str()) {
                            scope_it = Some(recv_ty);
                        }
                    }
                }
                _ => {}
            }
        }

        // Emit callee reference.
        match callee.kind() {
            "simple_identifier" => {
                let name = unquote(self.text(callee));
                self.emit_bare_ref(line_of(callee), name, CallShape::Call(arg_count));
            }
            "navigation_expression" => {
                self.visit_navigation(callee, Some(arg_count));
            }
            _ => self.visit_expr(callee),
        }

        // Visit arguments.
        for arg in arg_nodes {
            self.visit_expr(arg);
        }

        // Visit trailing lambda with scope-function receiver/it if recognized.
        if let Some(lam) = trailing_lambda {
            let lam_node = if lam.kind() == "annotated_lambda" {
                named_children(lam)
                    .into_iter()
                    .find(|c| c.kind() == "lambda_literal")
            } else {
                Some(lam)
            };
            if let Some(lam_node) = lam_node {
                self.visit_lambda(lam_node, scope_receiver, scope_it);
            }
        }
    }

    fn visit_lambda(
        &mut self,
        node: Node<'_>,
        receiver: Option<Option<RawType>>,
        it_type: Option<Option<RawType>>,
    ) {
        self.push_scope();
        let has_receiver = receiver.is_some();
        if let Some(recv) = receiver {
            self.lambda_receivers.push(recv);
        }
        let params = named_children(node)
            .into_iter()
            .find(|c| c.kind() == "lambda_parameters");
        match params {
            Some(params) => {
                for p in named_children(params) {
                    let mut names = Vec::new();
                    self.collect_var_decl_names(p, &mut names);
                    for name in names {
                        self.bind_name(name);
                    }
                }
            }
            None => {
                self.bind_local(LocalBinding {
                    name: "it".to_owned(),
                    ty: it_type.flatten(),
                    init: None,
                });
            }
        }
        self.visit_block_statements(node);
        if has_receiver {
            self.lambda_receivers.pop();
        }
        self.pop_scope();
    }

    fn visit_callable_reference(&mut self, node: Node<'_>) {
        let parts = named_children(node);
        if super::ir::has_keyword(self.source, node, "class") {
            for p in parts {
                if TYPE_NODE_KINDS.contains(&p.kind()) {
                    self.emit_type_refs(p);
                } else if p.kind() == "type_identifier" {
                    self.emit_type_path(line_of(p), vec![unquote(self.text(p))]);
                } else {
                    self.visit_expr(p);
                }
            }
            return;
        }
        let Some((last, base)) = parts.split_last() else {
            return;
        };
        let name = unquote(self.text(*last));
        let target = if base.is_empty() {
            None
        } else {
            // `A::b` or `a::b`
            let mut expr = if base[0].kind() == "type_identifier" {
                ExprRef::Name(unquote(self.text(base[0])))
            } else {
                to_expr_ref(self.source, base[0])
            };
            for seg in &base[1..] {
                expr = ExprRef::Member {
                    receiver: Box::new(expr),
                    name: unquote(self.text(*seg)),
                };
            }
            Some(expr)
        };
        self.emit_callable_ref(line_of(*last), target, name);
    }

    pub fn visit_value_arguments(&mut self, node: Node<'_>) {
        for arg in named_children(node) {
            if arg.kind() == "value_argument" {
                if let Some(expr) = named_children(arg).into_iter().last() {
                    self.visit_expr(expr);
                }
            } else {
                self.visit_expr(arg);
            }
        }
    }
}
