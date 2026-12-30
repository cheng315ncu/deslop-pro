//! Header-guard unwrapping, `#include` directive parsing, and byte-/line-preserving
//! masking for balanced `#ifdef __cplusplus extern "C" { #endif` guards.

use tree_sitter::Node;

use super::syntax::{children, text};

/// Byte- and line-preserving masking for balanced `#ifdef __cplusplus`
/// `extern "C" {` ... `}` header guards. Returns `None` if no balanced pairs
/// are present.
pub(super) fn mask_cplusplus_extern_c(text: &str, for_cpp: bool) -> Option<String> {
    if !text.contains("__cplusplus") || !text.contains("extern") {
        return None;
    }
    #[derive(Clone, Copy)]
    struct LineSpan {
        start: usize,
        end: usize, // excludes trailing \r/\n
        kind: GuardLine,
    }

    let mut spans = Vec::new();
    let mut in_block_comment = false;
    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let without_nl = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let content = without_nl.strip_suffix('\r').unwrap_or(without_nl);
        let kind = classify_guard_line(content, &mut in_block_comment);
        spans.push(LineSpan {
            start: offset,
            end: offset + content.len(),
            kind,
        });
        offset += raw_line.len();
    }

    let mut to_blank: Vec<(usize, usize)> = Vec::new();
    let mut opens = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < spans.len() {
        if spans[i].kind != GuardLine::IfdefCpp {
            i += 1;
            continue;
        }
        let first = i;
        let mut j = i + 1;
        while j < spans.len() && spans[j].kind == GuardLine::BlankOrComment {
            j += 1;
        }
        if j >= spans.len()
            || !matches!(
                spans[j].kind,
                GuardLine::ExternCOpen | GuardLine::CloseBrace
            )
        {
            i += 1;
            continue;
        }
        let middle = j;
        let mut k = j + 1;
        while k < spans.len() && spans[k].kind == GuardLine::BlankOrComment {
            k += 1;
        }
        if k >= spans.len() || spans[k].kind != GuardLine::Endif {
            i += 1;
            continue;
        }
        if spans[middle].kind == GuardLine::ExternCOpen {
            opens += 1;
            depth += 1;
        } else {
            if depth == 0 {
                return None;
            }
            depth -= 1;
        }
        to_blank.push((spans[first].start, spans[first].end));
        if !for_cpp {
            to_blank.push((spans[middle].start, spans[middle].end));
        }
        to_blank.push((spans[k].start, spans[k].end));
        i = k + 1;
    }

    if opens == 0 || depth != 0 {
        return None;
    }
    let mut bytes = text.as_bytes().to_vec();
    for (start, end) in to_blank {
        for b in &mut bytes[start..end] {
            if *b != b'\r' && *b != b'\n' {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuardLine {
    BlankOrComment,
    IfdefCpp,
    ExternCOpen,
    CloseBrace,
    Endif,
    Other,
}

fn classify_guard_line(line: &str, in_block_comment: &mut bool) -> GuardLine {
    // Strip comments conservatively so we only match exact single-statement guard lines.
    let bytes = line.as_bytes();
    let mut code = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if *in_block_comment {
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            break;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        code.push(bytes[i] as char);
        i += 1;
    }
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return GuardLine::BlankOrComment;
    }
    let compact: String = trimmed.split_whitespace().collect();
    if let Some(rest) = trimmed.strip_prefix('#') {
        let dir = rest.trim_start();
        if let Some(name) = dir.strip_prefix("ifdef")
            && name.starts_with(char::is_whitespace)
            && name.trim() == "__cplusplus"
        {
            return GuardLine::IfdefCpp;
        }
        if let Some(cond) = dir.strip_prefix("if")
            && cond.starts_with(char::is_whitespace)
        {
            let cond_compact: String = cond.split_whitespace().collect();
            if cond_compact == "defined(__cplusplus)" || cond_compact == "defined__cplusplus" {
                return GuardLine::IfdefCpp;
            }
        }
        if dir == "endif" {
            return GuardLine::Endif;
        }
        return GuardLine::Other;
    }
    if compact == "extern\"C\"{" {
        return GuardLine::ExternCOpen;
    }
    if compact == "}" {
        return GuardLine::CloseBrace;
    }
    GuardLine::Other
}

/// Unwrap conventional whole-file header guards (`#ifndef G / #define G` and
/// `#if !defined(G) / #define G`), optionally preceded by `#pragma once`.
pub(super) fn top_level<'t>(root: Node<'t>, source: &str) -> Vec<Node<'t>> {
    let mut nodes = children(root);
    loop {
        let content: Vec<Node<'t>> = nodes
            .iter()
            .copied()
            .filter(|n| {
                !(n.kind() == "preproc_call"
                    && n.child_by_field_name("directive")
                        .is_some_and(|d| text(d, source) == "#pragma"))
            })
            .collect();
        let [guard] = content.as_slice() else {
            return nodes;
        };
        if guard.child_by_field_name("alternative").is_some() {
            return nodes;
        }
        let guard_name = if guard.kind() == "preproc_ifdef"
            && guard.child(0).is_some_and(|n| n.kind() == "#ifndef")
        {
            guard.child_by_field_name("name").map(|n| text(n, source))
        } else if guard.kind() == "preproc_if" {
            guard
                .child_by_field_name("condition")
                .and_then(|c| not_defined_name(c, source))
        } else {
            None
        };
        let Some(guard_name) = guard_name else {
            return nodes;
        };
        let inner_nodes = children(*guard);
        let define_pos = inner_nodes.iter().position(|n| {
            n.kind() == "preproc_def"
                && n.child_by_field_name("name")
                    .is_some_and(|id| text(id, source) == guard_name)
        });
        let Some(define_pos) = define_pos else {
            return nodes;
        };
        nodes = inner_nodes
            .into_iter()
            .enumerate()
            .filter(|&(i, n)| {
                i != define_pos
                    && n.kind() != "preproc_defined"
                    && !is_guard_header_child(n, *guard)
            })
            .map(|(_, n)| n)
            .collect();
    }
}

fn is_guard_header_child(node: Node<'_>, guard: Node<'_>) -> bool {
    guard.child_by_field_name("name") == Some(node)
        || guard.child_by_field_name("condition") == Some(node)
}

fn not_defined_name<'s>(cond: Node<'_>, source: &'s str) -> Option<&'s str> {
    if cond.kind() != "unary_expression" {
        return None;
    }
    let op = cond.child_by_field_name("operator")?;
    if text(op, source) != "!" {
        return None;
    }
    let arg = cond.child_by_field_name("argument")?;
    let def = if arg.kind() == "parenthesized_expression" {
        children(arg).into_iter().next()?
    } else {
        arg
    };
    if def.kind() != "preproc_defined" {
        return None;
    }
    let id = children(def)
        .into_iter()
        .find(|n| n.kind() == "identifier")?;
    Some(text(id, source))
}

pub(super) fn parse_include(node: Node<'_>, source: &str) -> Option<(String, bool)> {
    let path_node = node.child_by_field_name("path")?;
    let raw = text(path_node, source);
    match path_node.kind() {
        "string_literal" => raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .filter(|s| !s.is_empty())
            .map(|s| (s.to_owned(), true)),
        "system_lib_string" => raw
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .filter(|s| !s.is_empty())
            .map(|s| (s.to_owned(), false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FileLang, Parsers};
    use super::*;

    #[test]
    fn masks_balanced_cplusplus_extern_c_guards_preserving_lines_and_bytes() {
        let header = "#ifndef API_H\n#define API_H\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nint compute(int x);\n#ifdef __cplusplus\n}\n#endif\n#endif\n";
        let for_c = mask_cplusplus_extern_c(header, false).unwrap();
        assert_eq!(for_c.len(), header.len());
        assert_eq!(for_c.lines().count(), header.lines().count());
        assert!(!for_c.contains("extern"));
        let for_cpp = mask_cplusplus_extern_c(header, true).unwrap();
        assert_eq!(for_cpp.len(), header.len());
        assert!(for_cpp.contains("extern \"C\" {"));
        assert!(!for_cpp.contains("#ifdef __cplusplus"));
        let mut p = Parsers::new().unwrap();
        let header = super::super::Source {
            path: "api.h".to_owned(),
            text: header.to_owned(),
        };
        assert!(
            !p.parse(&header, FileLang::C)
                .unwrap()
                .0
                .root_node()
                .has_error()
        );
        assert!(
            !p.parse(&header, FileLang::Cpp)
                .unwrap()
                .0
                .root_node()
                .has_error()
        );
    }

    #[test]
    fn unbalanced_or_inverted_cplusplus_guards_are_not_masked() {
        let unbalanced = "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint f();\n";
        assert!(mask_cplusplus_extern_c(unbalanced, true).is_none());

        let inverted =
            "#ifdef __cplusplus\n}\n#endif\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n";
        assert!(mask_cplusplus_extern_c(inverted, true).is_none());
    }

    #[test]
    fn crlf_guards_preserve_exact_line_endings_and_bytes() {
        let header = "#ifdef __cplusplus\r\nextern \"C\" {\r\n#endif\r\nint f(void);\r\n#ifdef __cplusplus\r\n}\r\n#endif\r\n";
        let masked = mask_cplusplus_extern_c(header, false).unwrap();
        assert_eq!(masked.len(), header.len());
        assert_eq!(
            masked.matches("\r\n").count(),
            header.matches("\r\n").count()
        );
    }
}
