//! How a diagnostic's key is read back: which names it lists, and where the
//! first part of a name, a file or a module, ends.

use super::Lint;

impl Lint {
    /// Whether the lint's keys start with a file's or directory's path rather
    /// than a module's name.
    pub fn keyed_by_path(self) -> bool {
        matches!(
            self,
            Lint::WideDirectory
                | Lint::LongFile
                | Lint::HollowTest
                | Lint::ParrotComment
                | Lint::SilentFallback
                | Lint::StructuralClone
                | Lint::SwallowedError
        )
    }

    /// Whether one function can hold several of the lint's findings, which
    /// their keys only number in the order they are written.
    pub fn numbers_sites(self) -> bool {
        matches!(
            self,
            Lint::SilentFallback | Lint::SwallowedError | Lint::ParrotComment
        )
    }
}

/// The names `key` lists: the members of a circle, the two ends of one of its
/// edges, the copies of a clone, or the one thing any other lint reports.
pub fn members(lint: Lint, key: &str) -> Vec<&str> {
    match lint {
        Lint::ModuleCycle | Lint::Tangle => match edge(lint, key) {
            Some((user, used)) => vec![user, used],
            None => split_members(key),
        },
        Lint::StructuralClone => key.split(" | ").collect(),
        _ => vec![key],
    }
}

/// The user and the used of a circle's edge, if `key` names one.
pub fn edge(lint: Lint, key: &str) -> Option<(&str, &str)> {
    key.split_once(" -> ").filter(|_| lint.is_circle())
}

/// The members a circle's key lists. A member's own commas are inside
/// brackets, as in `<(A, B) as Trait>::run`, and split nothing.
fn split_members(key: &str) -> Vec<&str> {
    let mut members = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (at, c) in key.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                members.push(&key[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    members.push(&key[start..]);
    members
}

/// `key` without the number of the finding among those of one name.
pub fn unnumbered(lint: Lint, key: &str) -> &str {
    let mark = if lint == Lint::ParrotComment {
        ':'
    } else {
        '#'
    };
    match key.rsplit_once(mark) {
        Some((name, number))
            if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            name
        }
        _ => key,
    }
}

/// The longest start of `name` that `known` knows and that ends where a part
/// of a path does, with what `known` says of it, and the rest of `name`.
pub fn home<T>(name: &str, known: impl Fn(&str) -> Option<T>) -> Option<(T, &str)> {
    let ends = name
        .char_indices()
        .filter(|&(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '$' | '@')))
        .map(|(at, _)| at)
        .chain([name.len()]);
    let ends: Vec<usize> = ends.collect();
    ends.into_iter()
        .rev()
        .find_map(|end| known(&name[..end]).map(|found| (found, &name[end..])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_lists_members_ends_or_copies() {
        assert_eq!(members(Lint::Tangle, "a::X,a::<(A, B) as T>::run").len(), 2);
        assert_eq!(members(Lint::ModuleCycle, "a/x -> a/y"), ["a/x", "a/y"]);
        assert_eq!(
            members(Lint::StructuralClone, "a.rs::f | b.rs::g"),
            ["a.rs::f", "b.rs::g"]
        );
        assert_eq!(members(Lint::FeatureEnvy, "a::f -> b"), ["a::f -> b"]);
    }

    #[test]
    fn a_home_is_the_longest_known_start_that_ends_at_a_boundary() {
        let known = |name: &str| {
            ["app", "app/queue"]
                .contains(&name)
                .then(|| name.to_owned())
        };
        assert_eq!(home("app/queue::push", known).unwrap().1, "::push");
        assert_eq!(home("app/queues::push", known).unwrap().1, "/queues::push");
        assert!(home("apps::push", known).is_none());
    }
}
