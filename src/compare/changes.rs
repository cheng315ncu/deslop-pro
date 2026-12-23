//! What a change did to the files: which file, module and line of the base
//! each one of the head was.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use similar::{Algorithm, DiffOp, capture_diff_slices};

use crate::Error;
use crate::lint::{Lint, Location, key};

/// The files and modules of one side.
#[derive(Debug, Default)]
pub struct Side {
    pub root: PathBuf,
    /// By path, the full name of the module that the file is or is in.
    pub files: BTreeMap<String, String>,
    /// By full name, the parent's.
    pub modules: HashMap<String, Option<String>>,
}

/// Where a line of the head was in the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// It is this line, unchanged but for its indentation.
    Line(u32),
    /// It took the place of these lines, the last not included.
    Replaced(u32, u32),
    /// Nothing was there.
    Added,
}

pub struct Changes {
    head: Side,
    base: Side,
    /// By the head's paths and module names, the base's, where they differ.
    files: HashMap<String, String>,
    modules: HashMap<String, String>,
    /// By the head's path, the origin of each line.
    origins: HashMap<String, Vec<Origin>>,
}

impl Changes {
    pub fn new(head: Side, base: Side) -> Result<Changes, Error> {
        let files = renamed_files(&head, &base)?;
        let modules = renamed_modules(&head, &base, &files);
        Ok(Changes {
            head,
            base,
            files,
            modules,
            origins: HashMap::new(),
        })
    }

    /// The part of the head's `name` after the file or module it starts with.
    pub fn head_tail<'a>(&'a self, lint: Lint, name: &'a str) -> &'a str {
        self.head.tail(lint, name)
    }

    /// The part of the base's `name` after the file or module it starts with.
    pub fn base_tail<'a>(&'a self, lint: Lint, name: &'a str) -> &'a str {
        self.base.tail(lint, name)
    }

    /// The text of the head's line at `location`, but for its indentation.
    pub fn head_line(&self, location: &Location) -> Result<String, Error> {
        self.head.line(location)
    }

    /// The text of the base's line at `location`, but for its indentation.
    pub fn base_line(&self, location: &Location) -> Result<String, Error> {
        self.base.line(location)
    }

    /// The base's path of the head's file.
    pub fn base_file<'a>(&'a self, path: &'a str) -> &'a str {
        self.files.get(path).map_or(path, String::as_str)
    }

    /// The base's path of the head's directory `path`, which ends in `/`: where
    /// all its files came from.
    fn base_directory(&self, path: &str) -> String {
        if self.base.files.keys().any(|file| file.starts_with(path)) {
            return path.to_owned();
        }
        let mut inside = self.files.iter().filter_map(|(new, old)| {
            let rest = new.strip_prefix(path)?;
            old.strip_suffix(rest)
        });
        match inside.next() {
            Some(first) if inside.all(|other| other == first) => first.to_owned(),
            _ => path.to_owned(),
        }
    }

    /// `name`, which starts with a module's name, as the base would write it.
    pub fn base_name(&self, name: &str) -> String {
        match self.head.module_home(name) {
            Some((module, rest)) => {
                let module = self.modules.get(module).map_or(module, String::as_str);
                format!("{module}{rest}")
            }
            None => name.to_owned(),
        }
    }

    /// `name`, which starts with a path, as the base would write it.
    pub fn base_path_name(&self, name: &str) -> String {
        if name.ends_with('/') {
            return self.base_directory(name);
        }
        match self.head.file_home(name) {
            Some((file, rest)) => format!("{}{rest}", self.base_file(file)),
            None => name.to_owned(),
        }
    }

    /// Where the head's line at `location` was.
    pub fn origin(&mut self, location: &Location) -> Result<Origin, Error> {
        if !self.origins.contains_key(&location.file) {
            let origins = self.line_origins(&location.file)?;
            self.origins.insert(location.file.clone(), origins);
        }
        let line = location.line.saturating_sub(1) as usize;
        let origins = &self.origins[&location.file];
        Ok(origins.get(line).copied().unwrap_or(Origin::Added))
    }

    fn line_origins(&self, path: &str) -> Result<Vec<Origin>, Error> {
        let head = self.head.read(path)?;
        let base = self.base.read(self.base_file(path))?;
        let head: Vec<&str> = head.lines().map(str::trim).collect();
        let base: Vec<&str> = base.lines().map(str::trim).collect();
        let mut origins = vec![Origin::Added; head.len()];
        for op in capture_diff_slices(Algorithm::Patience, &base, &head) {
            match op {
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    for at in 0..len {
                        origins[new_index + at] = Origin::Line((old_index + at + 1) as u32);
                    }
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    let replaced =
                        Origin::Replaced((old_index + 1) as u32, (old_index + old_len + 1) as u32);
                    origins[new_index..new_index + new_len].fill(replaced);
                }
                DiffOp::Insert { .. } | DiffOp::Delete { .. } => {}
            }
        }
        Ok(origins)
    }
}

impl Side {
    fn module_home<'a>(&'a self, name: &'a str) -> Option<(&'a str, &'a str)> {
        key::home(name, |start| {
            let known = self.modules.get_key_value(start);
            known.map(|(module, _)| module.as_str())
        })
    }

    fn file_home<'a>(&'a self, name: &'a str) -> Option<(&'a str, &'a str)> {
        key::home(name, |start| {
            let known = self.files.get_key_value(start);
            known.map(|(file, _)| file.as_str())
        })
    }

    fn tail<'a>(&'a self, lint: Lint, name: &'a str) -> &'a str {
        let home = if lint.keyed_by_path() {
            self.file_home(name)
        } else {
            self.module_home(name)
        };
        home.map_or(name, |(_, rest)| rest)
    }

    fn line(&self, location: &Location) -> Result<String, Error> {
        let text = self.read(&location.file)?;
        let line = text
            .lines()
            .nth(location.line.saturating_sub(1) as usize)
            .unwrap_or("");
        Ok(line.trim().to_owned())
    }

    /// The text of the file at `path`; a file that is only on the other side
    /// has none.
    fn read(&self, path: &str) -> Result<String, Error> {
        if !self.files.contains_key(path) {
            return Ok(String::new());
        }
        let path = self.root.join(path);
        let bytes = std::fs::read(&path)
            .map_err(|e| Error::new(format!("cannot read `{}`: {e}", path.display())))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// The most pairs of files compared line by line to find a rename; past it,
/// only files of the same name are, as Git limits its own search.
const MOST_PAIRS: usize = 40_000;

/// The files only the head has that share at least half their lines with one
/// only the base has: the most alike first, each used once.
fn renamed_files(head: &Side, base: &Side) -> Result<HashMap<String, String>, Error> {
    let only = |one: &Side, other: &Side| -> Result<Vec<(String, Lines)>, Error> {
        one.files
            .keys()
            .filter(|path| !other.files.contains_key(*path))
            .map(|path| Ok((path.clone(), Lines::of(&one.read(path)?))))
            .collect()
    };
    let (added, removed) = (only(head, base)?, only(base, head)?);
    let few = added.len() * removed.len() <= MOST_PAIRS;
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    let mut pairs = Vec::new();
    for (new, new_lines) in &added {
        for (old, old_lines) in &removed {
            let same_name = name(new) == name(old);
            if Path::new(new).extension() != Path::new(old).extension() || !(few || same_name) {
                continue;
            }
            let alike = new_lines.likeness(old_lines);
            if alike >= 50 {
                pairs.push((alike, same_name, new, old));
            }
        }
    }
    pairs.sort_by(|a, b| (b.0, b.1, a.2, a.3).cmp(&(a.0, a.1, b.2, b.3)));
    let mut renamed = HashMap::new();
    let mut taken = std::collections::HashSet::new();
    for (_, _, new, old) in pairs {
        if !renamed.contains_key(new) && taken.insert(old) {
            renamed.insert(new.clone(), old.clone());
        }
    }
    Ok(renamed)
}

/// How often each line with a word in it is in a file.
struct Lines {
    counts: HashMap<String, usize>,
    total: usize,
}

impl Lines {
    fn of(text: &str) -> Lines {
        let mut counts = HashMap::new();
        let mut total = 0;
        let telling = text
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(char::is_alphanumeric));
        for line in telling {
            *counts.entry(line.to_owned()).or_default() += 1;
            total += 1;
        }
        Lines { counts, total }
    }

    /// The share of the two files' lines that are in both, in percent.
    fn likeness(&self, other: &Lines) -> usize {
        let shared: usize = self
            .counts
            .iter()
            .filter_map(|(line, &count)| Some(count.min(*other.counts.get(line)?)))
            .sum();
        // Two files with no telling line, such as empty `__init__.py`, are not
        // known to be one.
        (200 * shared)
            .checked_div(self.total + other.total)
            .unwrap_or(0)
    }
}

/// By the head's name, the base's, of each module that a file on both sides
/// shows to be the same, and of each module inside one.
fn renamed_modules(
    head: &Side,
    base: &Side,
    files: &HashMap<String, String>,
) -> HashMap<String, String> {
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    for (path, new) in &head.files {
        // A package can take another name and leave its files where they are.
        let Some(old) = base.files.get(files.get(path).unwrap_or(path)) else {
            continue;
        };
        let mut ends = Some((new.clone(), old.clone()));
        while let Some((new, old)) = ends.take() {
            // A module that both sides have is itself, whatever moved into it.
            if base.modules.contains_key(&new)
                || head.modules.contains_key(&old)
                || renamed.contains_key(&new)
            {
                break;
            }
            let parents = (head.modules[&new].clone(), base.modules[&old].clone());
            renamed.insert(new, old);
            if let (Some(new), Some(old)) = parents {
                ends = Some((new, old));
            }
        }
    }
    let mut all: HashMap<String, String> = renamed.clone().into_iter().collect();
    for module in head.modules.keys() {
        if base.modules.contains_key(module) || renamed.contains_key(module) {
            continue;
        }
        let mut above = head.modules[module].clone();
        while let Some(parent) = above {
            if let Some(old) = renamed.get(&parent) {
                all.insert(module.clone(), format!("{old}{}", &module[parent.len()..]));
                break;
            }
            above = head.modules[&parent].clone();
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(modules: &[(&str, Option<&str>)], files: &[(&str, &str)]) -> Side {
        let own = |text: &str| text.to_owned();
        Side {
            root: PathBuf::new(),
            files: files.iter().map(|(p, m)| (own(p), own(m))).collect(),
            modules: modules
                .iter()
                .map(|(name, parent)| (own(name), parent.map(own)))
                .collect(),
        }
    }

    #[test]
    fn a_renamed_directory_renames_its_modules_and_those_inside() {
        let base = side(
            &[
                ("a", None),
                ("a/old", Some("a")),
                ("a/old/f", Some("a/old")),
            ],
            &[("old/f.ts", "a/old/f")],
        );
        let head = side(
            &[
                ("a", None),
                ("a/new", Some("a")),
                ("a/new/f", Some("a/new")),
                ("a/new/g", Some("a/new")),
            ],
            &[("new/f.ts", "a/new/f"), ("new/g.ts", "a/new/g")],
        );
        let files = HashMap::from([("new/f.ts".to_owned(), "old/f.ts".to_owned())]);
        let modules = renamed_modules(&head, &base, &files);
        assert_eq!(modules["a/new"], "a/old");
        assert_eq!(modules["a/new/f"], "a/old/f");
        assert_eq!(modules["a/new/g"], "a/old/g");
        assert!(!modules.contains_key("a"));
    }

    #[test]
    fn files_are_as_alike_as_the_lines_they_share() {
        let one = Lines::of("fn a() {\n}\nfn b() {\n}\n");
        assert_eq!(one.likeness(&Lines::of("fn a() {\n}\n")), 66);
        assert_eq!(one.likeness(&Lines::of("}\n}\n")), 0);
        assert_eq!(Lines::of("").likeness(&Lines::of("")), 0);
    }
}
