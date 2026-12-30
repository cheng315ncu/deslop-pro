//! `--base`: what a change added. The commit where it started and the working
//! tree are both scanned in full, because a change can close a circle through
//! files it does not touch, and the findings of the two are matched.

mod changes;
mod checkout;
mod matching;

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use changes::{Changes, Side};
use checkout::Checkout;

use crate::Error;
use crate::allow::{AllowList, Exception};
use crate::configuration::Configuration;
use crate::lint::{self, Diagnostic, Edge, Lint};
use crate::model::{Language, Model};
use crate::selection::Selection;
use crate::treesitter;

/// What a run is told to look at and how, the same on both sides.
pub struct Request<'a> {
    pub root: &'a Path,
    pub scope: Option<&'a str>,
    pub rules: &'a [Lint],
    pub languages: &'a [Language],
    pub configuration: &'a Configuration,
    pub allow: Option<&'a Path>,
}

/// The findings of the working tree against those of the base.
pub struct Comparison {
    /// What the base was asked for as, and the commit it is.
    pub revision: String,
    pub commit: String,
    pub new: Vec<Diagnostic>,
    pub existing: Vec<Diagnostic>,
    pub resolved: Vec<Diagnostic>,
    /// The new findings that the allow file lets pass.
    pub excepted: Vec<Diagnostic>,
    /// The entries the change added to the allow file.
    pub exceptions: Vec<Exception>,
    /// How many entries of the allow file nothing needs any more.
    pub fixed_allowed: usize,
}

/// The working tree facts needed after its full model has been released.
pub struct Head<'a> {
    request: Request<'a>,
    side: Side,
    findings: Vec<Diagnostic>,
    scoped: Option<HashSet<(Lint, String)>>,
    allow: AllowList,
    fixed_allowed: usize,
}

impl<'a> Request<'a> {
    pub fn check_head(self, model: &Model, selection: &Selection) -> Result<Head<'a>, Error> {
        let allow = self
            .allow
            .map(AllowList::read)
            .transpose()?
            .unwrap_or_default();
        // A finding can move into the scope from outside it, so match the
        // whole head before filtering to the requested scope.
        let findings = selection.check_everywhere();
        let in_scope = selection.has_scope().then(|| selection.check());
        let fixed_allowed = allow.fixed_count(in_scope.as_ref().unwrap_or(&findings), selection);
        let scoped = in_scope.map(|found| found.iter().map(identity).collect());
        Ok(Head {
            side: side(self.root, model),
            request: self,
            findings,
            scoped,
            allow,
            fixed_allowed,
        })
    }
}

impl Head<'_> {
    pub fn compare(self, revision: &str) -> Result<Comparison, Error> {
        Checkout::with(self.request.root, revision, |checkout| {
            self.with_base(revision, checkout)
        })
    }

    fn with_base(self, revision: &str, checkout: &Checkout) -> Result<Comparison, Error> {
        let request = self.request;
        let base_allow = match request.allow.and_then(|path| checkout.base_path(path)) {
            Some(path) => AllowList::read_if_present(&path)?,
            None => AllowList::default(),
        };
        checkout.link_dependencies(request.root, &directories(&self.side))?;

        // Without a workspace there yet, all that the head has is new.
        let base =
            treesitter::build_if_present(&checkout.root, request.configuration, request.languages)?
                .unwrap_or_default();
        let base_selection = Selection::new(&base, None, request.rules, request.languages)?;
        let found = base_selection.check_everywhere();
        let dependencies = lint::dependencies(&base);
        // A crate or module that the base does not have yet had no findings.
        let concerned: Option<HashSet<(Lint, String)>> = request.scope.map(|scope| {
            Selection::new(&base, Some(scope), request.rules, request.languages)
                .map(|scoped| scoped.check().iter().map(identity).collect())
                .unwrap_or_default()
        });
        let mut changes = Changes::new(self.side, side(&checkout.root, &base))?;
        drop(base_selection);
        drop(base);

        let mut head = self.findings;
        let matched = matching::matched(&mut changes, &mut head, found, &dependencies)?;
        let is_chosen = |chosen: &Option<HashSet<(Lint, String)>>, d: &Diagnostic| {
            chosen.as_ref().is_none_or(|set| set.contains(&identity(d)))
        };
        let (mut new, mut existing) = (Vec::new(), Vec::new());
        for (diagnostic, is_new) in head.into_iter().zip(matched.is_new) {
            if is_chosen(&self.scoped, &diagnostic) {
                let side = if is_new { &mut new } else { &mut existing };
                side.push(diagnostic);
            }
        }
        let mut resolved = matched.resolved;
        resolved.retain(|diagnostic| is_chosen(&concerned, diagnostic));

        let allow = self.allow;
        let (added, exceptions) = allow.added_since(&base_allow);
        let (excepted, new) = new
            .into_iter()
            .partition(|diagnostic| is_excepted(diagnostic, &allow, &added));
        let mut comparison = Comparison {
            revision: revision.to_owned(),
            commit: checkout.commit.clone(),
            new,
            existing,
            resolved,
            excepted,
            exceptions,
            fixed_allowed: self.fixed_allowed,
        };
        for diagnostic in &mut comparison.new {
            report_unexcepted(diagnostic, &allow, &added);
        }
        Ok(comparison)
    }
}

/// Whether the allow file lets the new `diagnostic` pass. An entry for all of
/// a circle's members lets a new edge pass only if the change added the entry
/// too; one from before is about the circle as it was then.
fn is_excepted(diagnostic: &Diagnostic, allow: &AllowList, added: &AllowList) -> bool {
    let mut new_edges = new_edges(diagnostic).peekable();
    if new_edges.peek().is_none() {
        return allow.allows(diagnostic);
    }
    new_edges.all(|edge| excepts_edge(diagnostic.lint, edge, allow, added))
}

fn excepts_edge(lint: Lint, edge: &Edge, allow: &AllowList, added: &AllowList) -> bool {
    allow.has_edge(lint, edge) || added.allows_edge(lint, edge)
}

fn new_edges(diagnostic: &Diagnostic) -> impl Iterator<Item = &Edge> {
    diagnostic
        .edges()
        .iter()
        .filter(|edge| edge.new == Some(true))
}

/// Reports a circle by the new edges that no entry lets pass.
fn report_unexcepted(diagnostic: &mut Diagnostic, allow: &AllowList, added: &AllowList) {
    let lint = diagnostic.lint;
    let left: HashSet<String> = new_edges(diagnostic)
        .filter(|edge| !excepts_edge(lint, edge, allow, added))
        .map(Edge::key)
        .collect();
    if left.len() < new_edges(diagnostic).count() {
        diagnostic.report_edges("this change adds", |edge| left.contains(&edge.key()));
    }
}

fn identity(diagnostic: &Diagnostic) -> (Lint, String) {
    (diagnostic.lint, diagnostic.key.clone())
}

fn side(root: &Path, model: &Model) -> Side {
    let tree = &model.tree;
    let named = |id| (id != tree.root()).then(|| tree.display(id));
    Side {
        root: root.to_path_buf(),
        files: model
            .files
            .iter()
            .map(|file| (file.path.clone(), tree.display(file.module)))
            .collect(),
        modules: tree
            .ids()
            .filter_map(|id| Some((named(id)?, tree.parent(id).and_then(named))))
            .collect(),
    }
}

/// Each directory above a file, relative to the root, which is `""`.
fn directories(side: &Side) -> Vec<PathBuf> {
    let above: BTreeSet<&Path> = side
        .files
        .keys()
        .flat_map(|file| Path::new(file).ancestors().skip(1))
        .collect();
    above.into_iter().map(Path::to_path_buf).collect()
}
