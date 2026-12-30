//! The lints. `module-cycle` reads which modules use which, by where code is
//! written; `tangle`, `field-leak` and `shallow-module` read the graph of
//! which things know which, wherever they are written; `wide-directory` and
//! `long-file` read how the files are laid out; `time-in-test` reads which
//! tests use the real clock.

#[path = "data_flow/boolean_trap.rs"]
mod boolean_trap;
#[path = "circles/circle.rs"]
mod circle;
mod clocks;
#[path = "circles/cycles.rs"]
mod cycles;
#[path = "data_flow/feature_envy.rs"]
mod feature_envy;
mod hollow_test;
#[path = "data_flow/junk_drawer.rs"]
mod junk_drawer;
pub mod key;
mod layout;
mod leaks;
mod parrot_comment;
mod pass_through_chain;
mod shallow;
#[path = "error_handling/silent_fallback.rs"]
mod silent_fallback;
mod speculative_abstraction;
mod structural_clone;
#[path = "error_handling/swallowed_error.rs"]
mod swallowed_error;
#[path = "circles/tangles.rs"]
mod tangles;
mod thin_wrapper;
#[path = "data_flow/tramp_data.rs"]
mod tramp_data;

use std::collections::HashSet;

use crate::graph::{Graph, ThingId};
use crate::model::{Language, Model, NodeId, NodeKind, Tree};

pub use circle::Edge;
use circle::{Tie, circle_report};

/// What a reader can hold in mind at once: seven (Miller, "The Magical Number
/// Seven, Plus or Minus Two", 1956). The members of a tangle cannot be learned
/// one at a time, so a tangle of more than seven is too much anywhere; an
/// interface of up to seven things, each with up to seven functions, is small
/// enough to need no justification. A note or a picture lists no more than
/// this either.
pub const HELD_IN_MIND: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lint {
    ModuleCycle,
    Tangle,
    FieldLeak,
    ShallowModule,
    WideDirectory,
    LongFile,
    TimeInTest,
    PassThroughChain,
    BooleanTrap,
    FeatureEnvy,
    HollowTest,
    JunkDrawer,
    ParrotComment,
    SilentFallback,
    SpeculativeAbstraction,

    StructuralClone,

    SwallowedError,
    ThinWrapper,
    TrampData,
}

impl Lint {
    pub const ALL: [Lint; 19] = [
        Lint::ModuleCycle,
        Lint::Tangle,
        Lint::FieldLeak,
        Lint::ShallowModule,
        Lint::WideDirectory,
        Lint::LongFile,
        Lint::TimeInTest,
        Lint::PassThroughChain,
        Lint::BooleanTrap,
        Lint::FeatureEnvy,
        Lint::HollowTest,
        Lint::JunkDrawer,
        Lint::ParrotComment,
        Lint::SilentFallback,
        Lint::SpeculativeAbstraction,
        Lint::StructuralClone,
        Lint::SwallowedError,
        Lint::ThinWrapper,
        Lint::TrampData,
    ];

    /// Only enable rules backed by facts a frontend actually extracts.
    pub fn supports(self, language: Language) -> bool {
        !language.experimental()
            || matches!(
                self,
                Self::ModuleCycle | Self::LongFile | Self::WideDirectory | Self::BooleanTrap
            )
    }

    pub fn name(self) -> &'static str {
        match self {
            Lint::ModuleCycle => "module-cycle",
            Lint::Tangle => "tangle",
            Lint::FieldLeak => "field-leak",
            Lint::ShallowModule => "shallow-module",
            Lint::WideDirectory => "wide-directory",
            Lint::LongFile => "long-file",
            Lint::TimeInTest => "time-in-test",
            Lint::PassThroughChain => "pass-through-chain",
            Lint::BooleanTrap => "boolean-trap",
            Lint::FeatureEnvy => "feature-envy",
            Lint::HollowTest => "hollow-test",
            Lint::JunkDrawer => "junk-drawer",
            Lint::ParrotComment => "parrot-comment",
            Lint::SilentFallback => "silent-fallback",
            Lint::SpeculativeAbstraction => "speculative-abstraction",

            Lint::StructuralClone => "structural-clone",

            Lint::SwallowedError => "swallowed-error",
            Lint::ThinWrapper => "thin-wrapper",
            Lint::TrampData => "tramp-data",
        }
    }

    pub fn parse(name: &str) -> Option<Lint> {
        Lint::ALL.into_iter().find(|lint| lint.name() == name)
    }

    /// Whether the lint reports members that depend on each other in a circle.
    pub fn is_circle(self) -> bool {
        matches!(self, Lint::ModuleCycle | Lint::Tangle)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub lint: Lint,
    /// Stable identifier used in the allow file.
    pub key: String,
    pub message: String,
    pub location: Option<Location>,
    pub notes: Vec<String>,
    pub picture: Picture,
}

/// Why a report is a problem, drawn under its notes: the shape of what it
/// found, at a size a reader takes in at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    None,
    /// Members that know each other in a circle, from its cheapest tie: each
    /// step's member knows the next step's, and the last step's the first's.
    /// `rest` says what of the whole the circle leaves out.
    Circle {
        steps: Vec<Step>,
        rest: Option<String>,
        /// Every tie between the members, those of fewest items first.
        edges: Vec<Edge>,
    },
    /// The functions that share a body. Nothing is drawn: the notes list them.
    Copies(Vec<(String, Location)>),
    /// A field, `owner`'s, and the modules whose code works on it, with how
    /// many places in each, most first; then what of its other fields is
    /// known outside, and what is kept.
    Spread {
        owner: String,
        field: String,
        modules: Vec<(usize, String)>,
        others: Vec<String>,
    },
    /// How many functions a module shows and hides, and each list it is
    /// learned by that is longer than a reader holds in mind.
    Lists {
        shown: usize,
        hidden: usize,
        lists: Vec<(String, usize)>,
    },
    /// How much there is of what has a most: a directory's files and
    /// directories, a file's lines.
    Bar {
        label: String,
        length: usize,
        most: usize,
    },
    /// A test, and what it calls of the clock, with how many times, most
    /// first.
    Calls {
        test: String,
        calls: Vec<(usize, String)>,
    },
}

/// A member of a circle, and its tie to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub member: String,
    /// Where the tie is first written.
    pub site: Location,
    /// What of the next member the code there uses: `listen uses Stream`.
    pub uses: String,
}

/// Every lint over `model`, optionally only where `scope`, a crate or module, is concerned.
pub fn check(model: &Model, scope: Option<NodeId>) -> Vec<Diagnostic> {
    let mut diagnostics = cycles::check(model, scope);
    diagnostics.extend(layout::check(model, scope));
    diagnostics.extend(boolean_trap::check(model, scope));
    if model.files.iter().any(|file| !file.language.experimental()) {
        let graph = Graph::new(model);
        diagnostics.extend(tangles::check(model, &graph, scope));
        diagnostics.extend(leaks::check(model, &graph, scope));
        diagnostics.extend(shallow::check(model, &graph, scope));
        diagnostics.extend(clocks::check(model, scope));
        diagnostics.extend(pass_through_chain::check(model, scope));
        let (drawers, junk_drawer_diagnostics) = junk_drawer::check(model, &graph, scope);
        diagnostics.extend(feature_envy::check(model, scope, &drawers));
        diagnostics.extend(hollow_test::check(model, scope));
        diagnostics.extend(junk_drawer_diagnostics);
        diagnostics.extend(parrot_comment::check(model, scope));
        diagnostics.extend(silent_fallback::check(model, scope));
        diagnostics.extend(speculative_abstraction::check(model, scope));
        diagnostics.extend(structural_clone::check(model, scope));
        diagnostics.extend(swallowed_error::check(model, scope));
        diagnostics.extend(thin_wrapper::check(model, scope));
        diagnostics.extend(tramp_data::check(model, scope));
    }
    diagnostics.sort_by(|a, b| (a.lint, &a.key, &a.location).cmp(&(b.lint, &b.key, &b.location)));
    diagnostics
}

/// Every dependency a circle could be made of, whether or not it is in one now:
/// the lint that would report it, the user and the used.
pub fn dependencies(model: &Model) -> HashSet<(Lint, String, String)> {
    let modules = cycles::dependencies(model).map(|(a, b)| (Lint::ModuleCycle, a, b));
    let graph = Graph::new(model);
    let things = tangles::dependencies(model, &graph).map(|(a, b)| (Lint::Tangle, a, b));
    modules.chain(things).collect()
}

pub fn resolve_node(model: &Model, query: &str) -> Option<NodeId> {
    let tree = &model.tree;
    let normalized = query.replace('-', "_");
    tree.ids().find(|&id| {
        tree.node(id).kind != NodeKind::Workspace
            && (tree.display(id) == query || tree.display(id) == normalized)
    })
}

/// `file:line:1`, the shape rustc writes, so terminals and editors link it.
fn clickable(location: &Location) -> String {
    format!("{}:{}:1", location.file, location.line)
}

fn in_scope(tree: &Tree, scope: Option<NodeId>, node: NodeId) -> bool {
    scope.is_none_or(|scope| tree.is_within(node, scope))
}

/// The separator a module's path uses: `/` for TypeScript, `::` for Rust.
fn separator(tree: &Tree, module: NodeId) -> &'static str {
    tree.node(module).language.map_or("::", Language::separator)
}

/// `my_crate::kinds::Ready`, `app/src/queue/Queue`: where a thing is
/// defined, and its name there.
fn full_name(model: &Model, graph: &Graph, thing: ThingId) -> String {
    let thing = &graph.things[thing.index()];
    let name = without_generics(&model.items[thing.item.index()].name);
    let separator = separator(&model.tree, thing.home);
    format!("{}{separator}{name}", model.tree.display(thing.home))
}

/// `a, b, c, +2 more`: at most [`HELD_IN_MIND`] of `names`.
fn listed(names: &[String]) -> String {
    let shown = names
        .iter()
        .take(HELD_IN_MIND)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match names.len().checked_sub(HELD_IN_MIND) {
        Some(more) if more > 0 => format!("{shown}, +{more} more"),
        _ => shown,
    }
}

/// `1 module`, `2 modules`.
fn counted(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// `<Ready as Display>`: a name with generic arguments left out.
fn without_generics(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '<' if depth > 0 || out.ends_with(|c: char| c.is_alphanumeric() || c == '_') => {
                depth += 1
            }
            '>' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            _ => out.push(c),
        }
    }
    out
}

/// The first line of `module`'s primary non-test file, if it has one.
fn module_location(model: &Model, module: NodeId) -> Option<Location> {
    model
        .files
        .iter()
        .filter(|file| !file.test && file.module == module)
        .min_by_key(|file| {
            let path = file.path.as_str();
            let name = path.rsplit('/').next().unwrap_or(path);
            let entry = path == "src/lib.rs"
                || path.ends_with("/src/lib.rs")
                || matches!(
                    name,
                    "index.ts" | "index.tsx" | "index.js" | "index.jsx" | "__init__.py"
                );
            let rank = if entry {
                0
            } else if path.ends_with("/mod.rs") || path.ends_with("src/main.rs") {
                1
            } else if path.contains("/examples/") {
                3
            } else {
                2
            };
            (rank, path)
        })
        .map(|file| Location {
            file: file.path.clone(),
            line: 1,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_its_generic_arguments() {
        assert_eq!(
            without_generics("<Vec<T> as From<(A, B)>>::from"),
            "<Vec as From>::from"
        );
        assert_eq!(without_generics("Ready::new"), "Ready::new");
    }
}
