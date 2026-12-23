//! The base revision, written to a temporary directory. The files come
//! straight from Git's objects: the index and the working tree are only read, and
//! no hook or filter runs. Only a partial clone gets the objects it lacks.

use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::Error;

pub struct Checkout {
    /// Where the repository's root is in the base.
    copy: PathBuf,
    /// Where the workspace's root is in the base.
    pub root: PathBuf,
    /// The commit compared with, in full.
    pub commit: String,
    repository: PathBuf,
}

impl Checkout {
    /// What `compare` makes of the files of the commit where `revision` and
    /// `HEAD` parted, in the repository that holds the workspace at `root`.
    /// They are gone when this returns, whether it worked or not.
    pub fn with<T>(
        root: &Path,
        revision: &str,
        compare: impl FnOnce(&Checkout) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let repository = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?);
        let inside = canonical(root)?
            .strip_prefix(canonical(&repository)?)
            .map_err(|_| {
                Error::new(format!(
                    "the workspace `{}` is not inside the Git repository `{}`",
                    root.display(),
                    repository.display()
                ))
            })?
            .to_path_buf();
        let commit = merge_base(root, revision)?;
        let temporary = temporary_directory()?;
        // A package with no name takes its directory's, so that stays the same.
        let copy = temporary.join(repository.file_name().unwrap_or("repository".as_ref()));
        let checkout = Checkout {
            root: copy.join(inside),
            copy,
            commit,
            repository,
        };
        let compared = checkout.fill(root).and_then(|()| compare(&checkout));
        let removed = std::fs::remove_dir_all(&temporary)
            .map_err(|e| Error::new(format!("cannot remove `{}`: {e}", temporary.display())));
        let compared = compared?;
        removed?;
        Ok(compared)
    }

    fn fill(&self, root: &Path) -> Result<(), Error> {
        // `.gitignore` files count only inside a repository.
        make_directory(&self.copy.join(".git/info"))?;
        self.fetch_missing()?;
        self.write_files()?;
        let exclude = git(root, &["rev-parse", "--git-path", "info/exclude"])?;
        let exclude = root.join(exclude);
        if exclude.is_file() {
            std::fs::copy(&exclude, self.copy.join(".git/info/exclude"))
                .map_err(|e| Error::new(format!("{}: {e}", exclude.display())))?;
        }
        Ok(())
    }

    /// `path` of the working tree, in the base; none outside the repository.
    pub fn base_path(&self, path: &Path) -> Option<PathBuf> {
        let parent = path.parent().filter(|parent| parent != &Path::new(""));
        let directory = canonical(parent.unwrap_or(Path::new("."))).ok()?;
        let repository = canonical(&self.repository).ok()?;
        let inside = directory.strip_prefix(repository).ok()?;
        Some(self.copy.join(inside).join(path.file_name()?))
    }

    /// In a partial clone, gets the commit's missing files at once. Git would
    /// get each when it is read, in a request of its own.
    fn fetch_missing(&self) -> Result<(), Error> {
        let settings = output(&self.repository, &["config", "--list", "--name-only", "-z"])?;
        let settings = String::from_utf8_lossy(&settings).into_owned();
        let remote = settings.split('\0').find_map(|name| {
            name.strip_prefix("remote.")?
                .strip_suffix(".promisor")
                .map(str::to_owned)
        });
        let Some(remote) = remote else { return Ok(()) };
        let objects = [
            "rev-list",
            "--objects",
            "--no-object-names",
            "--no-walk",
            "--missing=print",
            &self.commit,
        ];
        let objects = git(&self.repository, &objects)?;
        let missing: Vec<&str> = objects
            .lines()
            .filter_map(|line| line.strip_prefix('?'))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let mut fetch = command(&self.repository)
            .args(["-c", "fetch.negotiationAlgorithm=noop", "fetch", "--quiet"])
            .args(["--no-tags", "--no-write-fetch-head", "--filter=blob:none"])
            .args(["--recurse-submodules=no", "--stdin", &remote])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(cannot_run_git)?;
        let mut asked = fetch.stdin.take().expect("a piped stdin");
        let sent = asked.write_all((missing.join("\n") + "\n").as_bytes());
        drop(asked);
        let ended = fetch.wait().map_err(cannot_run_git)?;
        if sent.is_err() || !ended.success() {
            return Err(Error::new(format!(
                "cannot fetch {} files of the base from `{remote}`",
                missing.len()
            )));
        }
        Ok(())
    }

    fn write_files(&self) -> Result<(), Error> {
        let listed = output(
            &self.repository,
            &["ls-tree", "-r", "-z", "--full-tree", &self.commit],
        )?;
        let mut entries = Vec::new();
        for entry in listed.split(|&byte| byte == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            // `<mode> blob <object>\t<path>`; a submodule is a `commit`.
            let parsed = entry.split_once('\t').and_then(|(about, path)| {
                let mut about = about.split(' ');
                Some((about.next()?, about.next()?, about.next()?, path))
            });
            if let Some((mode, "blob", object, path)) = parsed {
                // Git makes no such commit, but someone else can.
                if path.split('/').any(|part| part == ".." || part == ".git") {
                    return Err(Error::new(format!(
                        "the base has a file outside its directory: `{path}`"
                    )));
                }
                entries.push((mode == "120000", object.to_owned(), self.copy.join(path)));
            }
        }
        let mut batch = command(&self.repository)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(cannot_run_git)?;
        let mut asked = BufWriter::new(batch.stdin.take().expect("a piped stdin"));
        let read = std::thread::scope(|scope| {
            // Close stdout before joining the writer. On a file error Git may
            // be blocked sending blobs while the writer waits to send IDs.
            let mut answers = BufReader::new(batch.stdout.take().expect("a piped stdout"));
            let entries = &entries;
            scope.spawn(move || {
                for (_, object, _) in entries {
                    // A closed pipe shows up as a short answer below.
                    if writeln!(asked, "{object}").is_err() {
                        break;
                    }
                }
            });
            entries.iter().try_for_each(|(link, _, path)| {
                let content = next_object(&mut answers)?;
                make_directory(path.parent().expect("a file is in a directory"))?;
                write_entry(path, &content, *link)
                    .map_err(|e| Error::new(format!("{}: {e}", path.display())))
            })
        });
        let ended = batch.wait().map_err(cannot_run_git)?;
        read?;
        if ended.success() {
            Ok(())
        } else {
            Err(Error::new("git cat-file failed"))
        }
    }

    /// Gives the base the installed dependencies of the working tree, by which
    /// TypeScript packages of one workspace import each other. A link to a
    /// workspace package leads to the base's own copy of it.
    pub fn link_dependencies(&self, root: &Path, directories: &[PathBuf]) -> Result<(), Error> {
        let from = canonical(root)?;
        for directory in directories {
            let installed = root.join(directory).join("node_modules");
            let target = self.root.join(directory);
            if !installed.is_dir() || !target.is_dir() {
                continue;
            }
            // A directory in the working tree may have been a symlink in the
            // base. Never create node_modules through such a link.
            let modules = target.join("node_modules");
            if target
                .ancestors()
                .take_while(|path| *path != self.copy)
                .any(Path::is_symlink)
                || modules.exists()
                || modules.is_symlink()
            {
                continue;
            }
            self.link_packages(&from, &installed, &modules)?;
        }
        Ok(())
    }

    fn link_packages(&self, root: &Path, installed: &Path, target: &Path) -> Result<(), Error> {
        make_directory(target)?;
        let unreadable = |e: std::io::Error| Error::new(format!("{}: {e}", installed.display()));
        for entry in std::fs::read_dir(installed).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let (path, name) = (entry.path(), entry.file_name());
            if name.to_string_lossy().starts_with('@') && path.is_dir() {
                self.link_packages(root, &path, &target.join(name))?;
                continue;
            }
            // A link to nothing resolves to nothing on either side.
            if !path.exists() {
                continue;
            }
            let real = canonical(&path)?;
            let member = real
                .strip_prefix(root)
                .ok()
                .filter(|inside| !inside.iter().any(|part| part == "node_modules"));
            let source = member.map_or(real.clone(), |inside| self.root.join(inside));
            link(&source, &target.join(name)).map_err(unreadable)?;
        }
        Ok(())
    }
}

/// Where `revision` and `HEAD` parted. The change is what came after it, not
/// what others added to `revision` since.
fn merge_base(root: &Path, revision: &str) -> Result<String, Error> {
    let commit = format!("{revision}^{{commit}}");
    let commit = git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ],
    )
    .map_err(|_| {
        Error::new(format!(
            "`{revision}` is not a commit of this repository; fetch it first"
        ))
    })?;
    git(root, &["merge-base", &commit, "HEAD"]).map_err(|_| {
        Error::new(format!(
            "`{revision}` and `HEAD` have no common commit here; a shallow clone needs its \
             history (`git fetch --unshallow`, or `fetch-depth: 0` in actions/checkout)"
        ))
    })
}

fn next_object(answers: &mut impl BufRead) -> Result<Vec<u8>, Error> {
    let broken = |what: &str| Error::new(format!("git cat-file: {what}"));
    let mut header = String::new();
    answers
        .read_line(&mut header)
        .map_err(|e| broken(&e.to_string()))?;
    // `<object> blob <size>`, or `<object> missing` in a partial clone.
    let size: usize = header
        .trim_end()
        .rsplit_once(" blob ")
        .and_then(|(_, size)| size.parse().ok())
        .ok_or_else(|| broken(header.trim_end()))?;
    let mut content = vec![0; size + 1];
    answers
        .read_exact(&mut content)
        .map_err(|e| broken(&e.to_string()))?;
    content.pop();
    Ok(content)
}

fn write_entry(path: &Path, content: &[u8], is_link: bool) -> std::io::Result<()> {
    if is_link {
        return link(Path::new(&*String::from_utf8_lossy(content)), path);
    }
    std::fs::write(path, content)
}

#[cfg(unix)]
fn link(source: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(source, target)
}

/// Links need a privilege on Windows. The scan does not follow a link inside
/// the workspace, and without `node_modules` an import resolves to nothing.
#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> std::io::Result<()> {
    Ok(())
}

fn command(directory: &Path) -> Command {
    let mut git = Command::new("git");
    git.arg("-C").arg(directory);
    // A filter of the user's Git configuration must not wait for an answer.
    git.env("GIT_TERMINAL_PROMPT", "0");
    git
}

/// What `git arguments` writes, without the newline at its end.
fn git(directory: &Path, arguments: &[&str]) -> Result<String, Error> {
    let text = output(directory, arguments)?;
    Ok(String::from_utf8_lossy(&text).trim_end().to_owned())
}

fn output(directory: &Path, arguments: &[&str]) -> Result<Vec<u8>, Error> {
    let output = command(directory)
        .args(arguments)
        .output()
        .map_err(cannot_run_git)?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(Error::new(format!(
        "git {}: {}",
        arguments[0],
        error.trim()
    )))
}

fn cannot_run_git(error: std::io::Error) -> Error {
    Error::new(format!("`--base` needs Git: {error}"))
}

fn canonical(path: &Path) -> Result<PathBuf, Error> {
    std::fs::canonicalize(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))
}

fn make_directory(path: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(path).map_err(|e| Error::new(format!("{}: {e}", path.display())))
}

/// A new directory that only this user can read.
fn temporary_directory() -> Result<PathBuf, Error> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "{}-base-{}-{next}",
            crate::TOOL,
            std::process::id()
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(Error::new(format!("{}: {error}", path.display()))),
        }
    }
}
