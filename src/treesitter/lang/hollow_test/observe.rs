use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::model::Language;

use super::{children, text};

pub(super) struct Observations<'a, 's> {
    pub(super) source: &'s str,
    pub(super) bodies: HashMap<&'s str, Node<'a>>,
    pub(super) local_types: HashSet<&'s str>,
    pub(super) language: Language,
}

#[derive(Default)]
pub(super) struct BodyCheck<'s> {
    vars: HashMap<&'s str, bool>,
    pub(super) checked: bool,
    pub(super) invokes_production: bool,
    /// Functions defined elsewhere that received an observed value: each may
    /// be a helper that asserts on it.
    pub(super) deferred: Vec<&'s str>,
}

impl<'a, 's> Observations<'a, 's> {
    /// The check of a test body whose `unobserved` parameters hold test doubles.
    pub(super) fn checked(&self, body: Node<'a>, unobserved: &[&'s str]) -> BodyCheck<'s> {
        let seed: Vec<_> = unobserved.iter().map(|name| (*name, false)).collect();
        self.check_seeded(body, &mut HashSet::new(), &seed)
    }

    /// Whether a helper body asserts on the values passed to it.
    pub(super) fn asserts_on_parameters(&self, body: Node<'a>) -> bool {
        let seed: Vec<_> = self
            .parameters(body)
            .into_iter()
            .map(|name| (name, true))
            .collect();
        !seed.is_empty() && self.check_seeded(body, &mut HashSet::new(), &seed).checked
    }

    fn check(&self, body: Node<'a>, stack: &mut HashSet<usize>) -> BodyCheck<'s> {
        self.check_seeded(body, stack, &[])
    }

    fn check_seeded(
        &self,
        body: Node<'a>,
        stack: &mut HashSet<usize>,
        seed: &[(&'s str, bool)],
    ) -> BodyCheck<'s> {
        let mut result = BodyCheck {
            vars: seed.iter().copied().collect(),
            ..BodyCheck::default()
        };
        if stack.insert(body.id()) {
            self.statement(body, &mut result, stack);
            stack.remove(&body.id());
        }
        result
    }

    /// The names a helper's parameters bind.
    pub(super) fn parameters(&self, body: Node<'a>) -> Vec<&'s str> {
        let Some(params) = body
            .parent()
            .and_then(|function| function.child_by_field_name("parameters"))
        else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for param in children(params) {
            if param.kind() == "identifier" {
                names.push(text(param, self.source));
            } else if let Some(pattern) = param.child_by_field_name("pattern") {
                names.extend(bound_names(pattern, self.source));
            } else if param.child_by_field_name("name").is_some() {
                let mut cursor = param.walk();
                names.extend(
                    param
                        .children_by_field_name("name", &mut cursor)
                        .map(|name| text(name, self.source)),
                );
            } else if let Some(name) = children(param)
                .into_iter()
                .find(|child| child.kind() == "identifier")
            {
                names.push(text(name, self.source));
            }
        }
        names.retain(|name| *name != "self");
        names
    }

    fn statement(&self, node: Node<'a>, result: &mut BodyCheck<'s>, stack: &mut HashSet<usize>) {
        if result.checked {
            return;
        }
        let calls = matches!(node.kind(), "call" | "call_expression" | "new_expression");
        if self.assertion(node, result, stack) {
            result.checked = true;
            return;
        }

        if let Some((pattern, value)) = assignment(node) {
            let observed = self.depends(value, result, stack);
            for name in bound_names(pattern, self.source) {
                result.vars.insert(name, observed);
            }
        }

        if calls {
            let observed_arguments = node
                .child_by_field_name("arguments")
                .is_some_and(|args| self.depends(args, result, stack));
            if let Some(body) = self.helper(node) {
                let seed: Vec<_> = if observed_arguments {
                    self.parameters(body)
                        .into_iter()
                        .map(|name| (name, true))
                        .collect()
                } else {
                    Vec::new()
                };
                let checked = self.check_seeded(body, stack, &seed);
                result.checked |= checked.checked;
                result.invokes_production |= checked.invokes_production;
                result.deferred.extend(checked.deferred);
                if checked.invokes_production {
                    self.mark_arguments(node, result);
                }
                return;
            }
            if self.call_is_production(node, result) {
                result.invokes_production = true;
                self.mark_arguments(node, result);
                if observed_arguments && let Some(callee) = node.child_by_field_name("function") {
                    let name = text(callee, self.source);
                    result
                        .deferred
                        .push(name.rsplit(['.', ':']).next().unwrap_or(name));
                }
            }
        }
        for child in children(node) {
            self.statement(child, result, stack);
        }
    }

    fn mark_arguments(&self, node: Node<'a>, result: &mut BodyCheck<'s>) {
        if let Some(args) = node.child_by_field_name("arguments") {
            self.mark_variables(args, result);
        }
    }

    fn mark_variables(&self, node: Node<'a>, result: &mut BodyCheck<'s>) {
        if matches!(node.kind(), "identifier" | "shorthand_property_identifier") {
            if let Some(known) = result.vars.get_mut(text(node, self.source)) {
                *known = true;
            }
        } else {
            for child in children(node) {
                self.mark_variables(child, result);
            }
        }
    }

    fn helper(&self, call: Node<'a>) -> Option<Node<'a>> {
        let callee = call.child_by_field_name("function")?;
        let name = text(callee, self.source);
        let name = name.strip_prefix("self.").unwrap_or(name);
        self.bodies.get(name).copied()
    }

    fn assertion(
        &self,
        node: Node<'a>,
        result: &BodyCheck<'s>,
        stack: &mut HashSet<usize>,
    ) -> bool {
        match (self.language, node.kind()) {
            (Language::Rust, "macro_invocation") => {
                let Some(name) = node.child_by_field_name("macro") else {
                    return false;
                };
                let name = text(name, self.source)
                    .rsplit("::")
                    .next()
                    .unwrap_or_default();
                // `assert*!` from std and crates such as insta, and proptest's `prop_assert*!`.
                (name.starts_with("assert")
                    || name.starts_with("debug_assert")
                    || name.starts_with("prop_assert"))
                    && children(node).into_iter().any(|child| {
                        child.kind() == "token_tree"
                            && !self.token_tautology(child, name)
                            && self.token_depends(child, result, stack)
                    })
            }
            (Language::Python, "assert_statement") => self.depends(node, result, stack),
            (Language::Python, "with_statement") => {
                children(node)
                    .iter()
                    .find(|child| child.kind() == "with_clause")
                    .is_some_and(|clause| {
                        let clause = text(*clause, self.source).trim_start();
                        [
                            "self.assertRaises",
                            "self.assertWarns",
                            "pytest.raises",
                            "pytest.warns",
                        ]
                        .iter()
                        .any(|context| clause.starts_with(context))
                    })
                    && node
                        .child_by_field_name("body")
                        .is_some_and(|body| self.depends(body, result, stack))
            }
            (Language::Python, "call") => {
                let Some(callee) = node.child_by_field_name("function") else {
                    return false;
                };
                let name = text(callee, self.source);
                if python_assertion(name) {
                    return node
                        .child_by_field_name("arguments")
                        .is_some_and(|args| self.observed_arguments(args, result, stack));
                }
                name.rsplit('.')
                    .next()
                    .is_some_and(|name| name.starts_with("assert_called"))
                    && callee
                        .child_by_field_name("object")
                        .is_some_and(|obj| self.depends(obj, result, stack))
            }
            (Language::Go, "call_expression") => {
                let Some(callee) = node.child_by_field_name("function") else {
                    return false;
                };
                let Some(method) = callee.child_by_field_name("field") else {
                    return false;
                };
                // testify's `assert.*` and `require.*` take the values to compare.
                if callee
                    .child_by_field_name("operand")
                    .is_some_and(|package| {
                        matches!(text(package, self.source), "assert" | "require")
                    })
                {
                    return node
                        .child_by_field_name("arguments")
                        .is_some_and(|args| self.observed_arguments(args, result, stack));
                }
                if !matches!(
                    text(method, self.source),
                    "Fatal" | "Fatalf" | "Fail" | "FailNow" | "Error" | "Errorf"
                ) {
                    return false;
                }
                let mut current = node;
                while let Some(parent) = current.parent() {
                    if matches!(parent.kind(), "function_declaration" | "func_literal") {
                        break;
                    }
                    let guard = match parent.kind() {
                        "if_statement" => parent.child_by_field_name("condition"),
                        "expression_switch_statement" | "expression_case" => {
                            parent.child_by_field_name("value")
                        }
                        _ => None,
                    };
                    if guard.is_some_and(|guard| self.depends(guard, result, stack)) {
                        return true;
                    }
                    // An earlier `if` that returns on the expected value guards the failure.
                    let mut previous = current.prev_named_sibling();
                    while let Some(sibling) = previous {
                        if sibling.kind() == "if_statement"
                            && sibling
                                .child_by_field_name("consequence")
                                .is_some_and(returns)
                            && sibling
                                .child_by_field_name("condition")
                                .is_some_and(|cond| self.depends(cond, result, stack))
                        {
                            return true;
                        }
                        previous = sibling.prev_named_sibling();
                    }
                    current = parent;
                }
                false
            }
            (Language::TypeScript, "call_expression") => {
                let Some(callee) = node.child_by_field_name("function") else {
                    return false;
                };
                let name = text(callee, self.source);
                if name == "assert"
                    || name.starts_with("assert.")
                    || matches!(name, "assertEquals" | "assertThrows" | "assertRejects")
                {
                    return name != "assert.fail"
                        && node
                            .child_by_field_name("arguments")
                            .is_some_and(|args| self.observed_arguments(args, result, stack));
                }
                // `expect(value)` ends a chain such as `.not.toBe(..)` or `.rejects.toThrow()`.
                let mut base = callee.child_by_field_name("object");
                while let Some(member) = base.filter(|node| node.kind() == "member_expression") {
                    base = member.child_by_field_name("object");
                }
                if let Some(base) = base
                    && let Some(expect) = base.child_by_field_name("function")
                    && matches!(text(expect, self.source), "expect" | "expect.soft")
                {
                    return base
                        .child_by_field_name("arguments")
                        .is_some_and(|args| self.depends(args, result, stack));
                }
                false
            }
            _ => false,
        }
    }

    fn depends(&self, node: Node<'a>, result: &BodyCheck<'s>, stack: &mut HashSet<usize>) -> bool {
        match node.kind() {
            "identifier" | "self" => result
                .vars
                .get(text(node, self.source))
                .is_some_and(|&value| value),
            "call" | "call_expression" | "new_expression" => {
                self.helper(node)
                    .is_some_and(|body| self.check(body, stack).invokes_production)
                    || self.call_is_production(node, result)
                    || children(node)
                        .into_iter()
                        .any(|child| self.depends(child, result, stack))
            }
            "token_tree" => self.token_depends(node, result, stack),
            _ => children(node)
                .into_iter()
                .any(|child| self.depends(child, result, stack)),
        }
    }

    fn observed_arguments(
        &self,
        args: Node<'a>,
        result: &BodyCheck<'s>,
        stack: &mut HashSet<usize>,
    ) -> bool {
        let args = children(args);
        if let [left, right, ..] = args.as_slice() {
            let left = text(*left, self.source);
            if simple_operand(left) && left == text(*right, self.source) {
                return false;
            }
        }
        args.into_iter().any(|arg| self.depends(arg, result, stack))
    }

    fn token_tautology(&self, tree: Node<'a>, mac: &str) -> bool {
        let input = text(tree, self.source);
        let input = input
            .get(1..input.len().saturating_sub(1))
            .unwrap_or_default();
        if mac.ends_with("_eq") || mac.ends_with("_ne") {
            let mut args = input.split(',').map(str::trim);
            let first = args.next().unwrap_or_default();
            return simple_operand(first) && args.next() == Some(first);
        }
        for operator in ["==", "!="] {
            if let Some((left, right)) = input.split_once(operator) {
                let left = left.trim();
                return simple_operand(left) && left == right.trim();
            }
        }
        false
    }

    fn token_depends(
        &self,
        node: Node<'a>,
        result: &BodyCheck<'s>,
        stack: &mut HashSet<usize>,
    ) -> bool {
        let parts = children(node);
        parts.iter().enumerate().any(|(index, &part)| {
            if part.kind() == "identifier" {
                let name = text(part, self.source);
                result.vars.get(name).is_some_and(|&value| value)
                    || (parts.get(index + 1).is_some_and(|part| {
                        part.kind() == "token_tree" && text(*part, self.source).starts_with('(')
                    }) && !result.vars.contains_key(name)
                        && !local_operation(name, self.language)
                        && self
                            .bodies
                            .get(name)
                            .is_none_or(|&body| self.check(body, stack).invokes_production))
            } else if part.kind() == "token_tree" {
                self.token_depends(part, result, stack)
            } else {
                false
            }
        })
    }

    fn call_is_production(&self, call: Node<'a>, result: &BodyCheck<'s>) -> bool {
        let Some(callee) = call
            .child_by_field_name("function")
            .or_else(|| call.child_by_field_name("constructor"))
        else {
            return false;
        };
        let full = text(callee, self.source);
        let root = full.split(['.', ':', '[', '(']).next().unwrap_or(full);
        let tail = full.rsplit(['.', ':']).next().unwrap_or(full);
        if self.language == Language::Python
            && let Some(rest) = full.strip_prefix("self.")
            && let Some((attribute, _)) = rest.split_once('.')
        {
            // An object the fixture holds, such as Django's `self.client`, unless it is a mock.
            return !attribute.to_lowercase().contains("mock");
        }
        !root.is_empty()
            && result.vars.get(root).is_none_or(|&observed| observed)
            && self.helper(call).is_none()
            && !self.local_types.contains(root)
            && !local_operation(root, self.language)
            && !local_operation(tail, self.language)
            && !matches!(
                root,
                "self" | "mock" | "assert" | "expect" | "console" | "t" | "vi" | "jest" | "sinon"
            )
            && !python_assertion(full)
    }
}

/// Whether `node` returns from its function, outside any nested function.
fn returns(node: Node<'_>) -> bool {
    node.kind() == "return_statement"
        || (node.kind() != "func_literal" && children(node).into_iter().any(returns))
}

fn simple_operand(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.' | ':'))
}

fn python_assertion(name: &str) -> bool {
    let Some(method) = name.strip_prefix("self.assert") else {
        return false;
    };
    matches!(
        method,
        "Equal"
            | "NotEqual"
            | "True"
            | "False"
            | "In"
            | "NotIn"
            | "Is"
            | "IsNot"
            | "IsNone"
            | "IsNotNone"
            | "IsInstance"
            | "NotIsInstance"
            | "Raises"
            | "RaisesRegex"
            | "Warns"
            | "WarnsRegex"
            | "AlmostEqual"
            | "Greater"
            | "Less"
            | "GreaterEqual"
            | "LessEqual"
            | "Regex"
            | "NotRegex"
            | "CountEqual"
            | "SequenceEqual"
            | "ListEqual"
            | "TupleEqual"
            | "DictEqual"
            | "SetEqual"
            | "MultiLineEqual"
    )
}

fn local_operation(name: &str, language: Language) -> bool {
    match language {
        Language::Kotlin | Language::Dart | Language::C | Language::Cpp => false,
        Language::Rust => matches!(
            name,
            "len" | "is_empty" | "unwrap" | "expect" | "Some" | "Ok" | "Err" | "Vec" | "String"
        ),
        Language::Go => matches!(name, "len" | "cap" | "make" | "new" | "append"),
        Language::Python => matches!(
            name,
            "len" | "list" | "dict" | "tuple" | "set" | "Mock" | "MagicMock" | "print"
        ),
        Language::TypeScript => {
            matches!(name, "length" | "from" | "Array" | "Map" | "Object" | "Set")
        }
    }
}

fn assignment(node: Node<'_>) -> Option<(Node<'_>, Node<'_>)> {
    let (pattern, value) = match node.kind() {
        "let_declaration" => ("pattern", "value"),
        "short_var_declaration" | "assignment_statement" => ("left", "right"),
        "assignment" | "assignment_expression" => ("left", "right"),
        "variable_declarator" => ("name", "value"),
        _ => return None,
    };
    Some((
        node.child_by_field_name(pattern)?,
        node.child_by_field_name(value)?,
    ))
}

fn bound_names<'s>(node: Node<'_>, source: &'s str) -> Vec<&'s str> {
    match node.kind() {
        "identifier" => vec![text(node, source)],
        "expression_list" | "tuple_pattern" | "array_pattern" | "pattern_list" => children(node)
            .into_iter()
            .flat_map(|child| bound_names(child, source))
            .collect(),
        _ => Vec::new(),
    }
}
