//! Architectural linter for multi-language workspaces.

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod allow;
mod compare;
mod configuration;
mod format;
mod graph;
mod lint;
mod model;
mod selection;
mod treesitter;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use allow::AllowList;
use compare::Request;
use configuration::Configuration;
use format::Report;
use lint::Lint;
use model::Language;
use selection::Selection;

pub const TOOL: &str = env!("CARGO_BIN_NAME");

#[derive(Debug)]
pub struct Error(String);

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
    Sarif,
}

struct Options {
    scope: Option<String>,
    allow: Option<PathBuf>,
    update_allow: Option<PathBuf>,
    /// The revision to compare with.
    base: Option<String>,
    /// The rules to run; every one, if empty.
    rules: Vec<Lint>,
    format: OutputFormat,
    list_files: bool,
    /// The languages to read; every one the workspace has, if empty.
    languages: Vec<Language>,
    configuration: Configuration,
}

fn usage() -> String {
    let lints = lint_names();
    let languages = Language::ALL
        .iter()
        .map(|lang| lang.name())
        .collect::<Vec<_>>()
        .join("|");
    let aliases = Language::ALL
        .iter()
        .map(|lang| {
            let mut label = lang.name().to_owned();
            if !lang.aliases().is_empty() {
                label.push_str(&format!(" ({})", lang.aliases().join(", ")));
            }
            if lang.experimental() {
                label.push_str(" [experimental]");
            }
            label
        })
        .collect::<Vec<_>>()
        .join("\n                               ");
    format!(
        "\
usage: {TOOL} [crate_or_mod] [--base <revision>] [--rule <rule>]
       [--allow <path>] [--update-allow <path>]
       [--lang <{languages}>] [--target <triple>]
       [-F, --features <features>] [--all-features] [--no-default-features]
       [--list-files] [--json | --sarif]

By default scans Rust, TypeScript/JavaScript, Go and Python.
Experimental languages require --lang and support module-cycle, long-file,
wide-directory and boolean-trap.

Rules:
{lints}

options:
  <crate_or_mod>               check only one crate, package, or module
  --base <revision>            report only what the change since <revision> added:
                               scans the commit where <revision> and HEAD parted
                               and the working tree, both in full (needs Git)
  --rule <rule>                run only this lint; may be given more than once
  --allow <path>               suppress listed existing debt; new errors still fail
  --update-allow <path>        write current diagnostics to <path>; entries outside
                               the chosen crate, rules and languages stay
  --lang <lang>                limit the scan to the selected languages (repeatable)
                               {aliases}
  --list-files                 list selected source files and exit (supports --json)
  --json                       write diagnostics or the file list as JSON to stdout
  --sarif                      write diagnostics as SARIF 2.1.0 to stdout
  -V, --version                print the version and exit
  -h, --help                   print this help and exit

Rust configuration, as `cargo check --workspace` takes it:
  --target <triple>            check for the target triple, not the host's
  -F, --features <features>    space or comma separated list of features to
                               activate; may be given more than once
  --all-features               activate all features of every member
  --no-default-features        do not activate the `default` feature

A run checks one Rust configuration: the host's target with default features,
unless these flags or `RUSTFLAGS` / `CARGO_ENCODED_RUSTFLAGS` choose another.
Code behind a `cfg` that it leaves off, such as a `#[cfg(windows)]` module on
Linux, is not checked: run once for each configuration that matters.

A flag's value is the next word, or follows `=`: `--target=<triple>`.

Exits with 0 if nothing is reported, 1 if something is, and 2 if the run failed.
"
    )
}

/// The lints' names, as lines of the usage.
fn lint_names() -> String {
    let names = Lint::ALL.map(Lint::name);
    let lines: Vec<String> = names
        .chunks(5)
        .map(|names| format!("  {}", names.join(", ")))
        .collect();
    lines.join(",\n")
}

/// The flags, and whether each takes a value. `-F` is `--features`.
const FLAGS: [(&str, bool); 12] = [
    ("--base", true),
    ("--rule", true),
    ("--allow", true),
    ("--update-allow", true),
    ("--lang", true),
    ("--target", true),
    ("--features", true),
    ("--all-features", false),
    ("--no-default-features", false),
    ("--list-files", false),
    ("--json", false),
    ("--sarif", false),
];

/// Reads the command line as cargo reads its own: a flag's value is the next
/// word, or follows `=` in the flag's own (`--target=<triple>`, `-F=a,b`) or
/// `-F` (`-Fa,b`); only `--target`, `--features`, `--lang` and `--rule` may be
/// given more than once.
fn parse_arguments(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options {
        scope: None,
        allow: None,
        update_allow: None,
        base: None,
        rules: Vec::new(),
        format: OutputFormat::Text,
        list_files: false,
        languages: Vec::new(),
        configuration: Configuration::default(),
    };
    let mut given = Vec::new();
    let mut words = arguments.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            if options.scope.replace(word.to_owned()).is_some() {
                return Err(format!("unexpected argument '{word}'"));
            }
            continue;
        }
        let (flag, attached) = split_flag(word);
        let Some(&(flag, takes_value)) = FLAGS.iter().find(|(name, _)| *name == flag) else {
            return Err(format!("unexpected argument '{word}'"));
        };
        if given.contains(&flag) && !matches!(flag, "--target" | "--features" | "--lang" | "--rule")
        {
            return Err(format!("'{flag}' cannot be given more than once"));
        }
        given.push(flag);
        let value = match (takes_value, attached) {
            (true, Some(value)) => value,
            (true, None) => words
                .next_if(|next| !next.starts_with('-'))
                .ok_or_else(|| format!("'{flag}' needs a value"))?,
            (false, Some(value)) => return Err(format!("'{flag}' takes no value: '{value}'")),
            (false, None) => "",
        };
        let configuration = &mut options.configuration;
        match flag {
            "--allow" => {
                if value.is_empty() {
                    return Err("'--allow' needs a path".to_owned());
                }
                options.allow = Some(PathBuf::from(value));
            }
            "--update-allow" => {
                if value.is_empty() {
                    return Err("'--update-allow' needs a path".to_owned());
                }
                options.update_allow = Some(PathBuf::from(value));
            }
            "--base" => {
                if value.is_empty() {
                    return Err("'--base' needs a revision".to_owned());
                }
                options.base = Some(value.to_owned());
            }
            "--rule" => {
                if value.is_empty() {
                    return Err("'--rule' needs a rule".to_owned());
                }
                for name in value.split(',').filter(|name| !name.is_empty()) {
                    let rule = Lint::parse(name).ok_or_else(|| {
                        format!("'{name}' is not a rule: use one of\n{}", lint_names())
                    })?;
                    if !options.rules.contains(&rule) {
                        options.rules.push(rule);
                    }
                }
            }
            "--lang" => {
                if value.is_empty() {
                    return Err("'--lang' needs a language".to_owned());
                }
                for name in value.split(',').filter(|name| !name.is_empty()) {
                    let language = Language::parse(name).ok_or_else(|| {
                        format!(
                            "'{name}' is not a language: use {}",
                            Language::ALL
                                .iter()
                                .map(|lang| lang.name())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })?;
                    if !options.languages.contains(&language) {
                        options.languages.push(language);
                    }
                }
            }
            "--target" => configuration.target(value)?,
            "--features" => configuration.features(value),
            "--all-features" => configuration.all_features(),
            "--no-default-features" => configuration.no_default_features(),
            "--list-files" => options.list_files = true,
            "--json" => {
                if options.format == OutputFormat::Sarif {
                    return Err("'--json' and '--sarif' cannot be given together".to_owned());
                }
                options.format = OutputFormat::Json;
            }
            "--sarif" => {
                if options.format == OutputFormat::Json {
                    return Err("'--json' and '--sarif' cannot be given together".to_owned());
                }
                options.format = OutputFormat::Sarif;
            }
            _ => unreachable!("{flag} has no meaning"),
        }
    }
    if options.list_files
        && let Some(flag) = ["--base", "--allow", "--update-allow", "--sarif"]
            .into_iter()
            .find(|flag| given.contains(flag))
    {
        return Err(format!(
            "'--list-files' and '{flag}' cannot be given together"
        ));
    }
    if options.allow.is_some() && options.update_allow.is_some() {
        return Err("'--allow' and '--update-allow' cannot be given together".to_owned());
    }
    if options.base.is_some() && options.update_allow.is_some() {
        return Err("'--base' and '--update-allow' cannot be given together".to_owned());
    }
    if options.update_allow.is_some() {
        match options.format {
            OutputFormat::Text => {}
            OutputFormat::Json => {
                return Err("'--json' and '--update-allow' cannot be given together".to_owned());
            }
            OutputFormat::Sarif => {
                return Err("'--sarif' and '--update-allow' cannot be given together".to_owned());
            }
        }
    }
    Ok(options)
}

/// The flag `word` names, and the value written in it: `--target=<triple>`,
/// and `-F<features>` or `-F=<features>`.
fn split_flag(word: &str) -> (&str, Option<&str>) {
    if let Some(value) = word.strip_prefix("-F") {
        let value = (!value.is_empty()).then(|| value.strip_prefix('=').unwrap_or(value));
        return ("--features", value);
    }
    match word.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (word, None),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if matches!(
        arguments.as_slice(),
        [help] if help == "-h" || help == "--help" || help == "help"
    ) {
        print!("{}", usage());
        return ExitCode::SUCCESS;
    }
    if matches!(
        arguments.as_slice(),
        [version] if version == "-V" || version == "--version" || version == "version"
    ) {
        println!("{TOOL} {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let options = match parse_arguments(&arguments) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{TOOL}: {message}");
            eprint!("{}", usage());
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{TOOL}: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(options: Options) -> Result<bool, Error> {
    let directory = std::env::current_dir()
        .map_err(|e| Error::new(format!("cannot read current directory: {e}")))?;
    let root = treesitter::workspace_root(&directory, &options.languages);
    let model = treesitter::build(&root, &options.configuration, &options.languages)?;
    let scope = options.scope.as_deref();
    let selection =
        Selection::new(&model, scope, &options.rules, &options.languages)?.at_root(&root);

    selection.report_coverage()?;
    if options.list_files {
        selection.list_files(options.format == OutputFormat::Json);
        return Ok(true);
    }
    if let Some(path) = &options.update_allow {
        update_allow(path, &selection)?;
        return Ok(true);
    }
    let allow_path = options
        .allow
        .as_ref()
        .map(|path| path.display().to_string());
    let report = match &options.base {
        Some(revision) => {
            let request = Request {
                root: &root,
                scope,
                rules: &options.rules,
                languages: &options.languages,
                configuration: &options.configuration,
                allow: options.allow.as_deref(),
            };
            let head = request.check_head(&model, &selection)?;
            // Keep only the data needed for matching while building the base.
            drop(selection);
            drop(model);
            let comparison = head.compare(revision)?;
            Report::compared(root, comparison, allow_path)
        }
        None => checked(root, &options, &selection, allow_path)?,
    };
    match options.format {
        OutputFormat::Text => print!("{}", format::render(&report)),
        OutputFormat::Json => print!("{}", format::render_json(&report)),
        OutputFormat::Sarif => print!("{}", format::render_sarif(&report)?),
    }
    Ok(report.reported.is_empty())
}

fn checked(
    root: PathBuf,
    options: &Options,
    selection: &Selection,
    allow_path: Option<String>,
) -> Result<Report, Error> {
    let mut reported = selection.check();
    let mut fixed_allowed = 0;
    if let Some(path) = &options.allow {
        let allow = AllowList::read(path)?;
        fixed_allowed = allow.fixed_count(&reported, selection);
        reported.retain(|diagnostic| !allow.allows(diagnostic));
        for diagnostic in &mut reported {
            allow.report_unlisted(diagnostic);
        }
    }
    Ok(Report {
        root,
        reported,
        fixed_allowed,
        allow_path,
        comparison: None,
    })
}

fn update_allow(path: &Path, selection: &Selection) -> Result<(), Error> {
    let mut allow = AllowList::read_if_present(path)?;
    let update = allow.update(&selection.check(), selection);
    allow.write(path)?;
    let kept = update.written - update.selected;
    let others = if kept == 0 {
        String::new()
    } else {
        format!(", and left {kept} outside this run's selection")
    };
    eprintln!(
        "{TOOL}: wrote {} entries to {}{others}",
        update.selected,
        path.display()
    );
    for reason in update.dropped_reasons {
        eprintln!("{TOOL}: fixed, and dropped with its reason: {reason}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Options, String> {
        let arguments: Vec<String> = words.iter().map(|&word| word.to_owned()).collect();
        parse_arguments(&arguments)
    }

    fn configuration(words: &[&str]) -> Configuration {
        parsed(words).unwrap().configuration
    }

    #[test]
    fn no_flags_choose_the_default_configuration() {
        let options = parsed(&["my-crate"]).unwrap();
        assert_eq!(options.scope.as_deref(), Some("my-crate"));
        assert_eq!((options.allow, options.update_allow), (None, None));
        assert_eq!(options.format, OutputFormat::Text);
        assert!(options.configuration.is_default());
    }

    #[test]
    fn a_value_follows_its_flag_or_an_equals_sign_in_it() {
        let spaced = [
            "my-crate",
            "--allow",
            "a.allow",
            "--target",
            "aarch64-apple-darwin",
        ];
        let joined = [
            "--allow=a.allow",
            "--target=aarch64-apple-darwin",
            "my-crate",
        ];
        for words in [&spaced[..], &joined[..]] {
            let options = parsed(words).unwrap();
            assert_eq!(options.scope.as_deref(), Some("my-crate"));
            assert_eq!(options.allow, Some(PathBuf::from("a.allow")));
            assert_eq!(
                options.configuration.to_string(),
                "--target aarch64-apple-darwin"
            );
        }
        for words in [
            &["--update-allow", "b.allow"][..],
            &["--update-allow=b.allow"],
        ] {
            let options = parsed(words).unwrap();
            assert_eq!(options.update_allow, Some(PathBuf::from("b.allow")));
        }
    }

    #[test]
    fn features_are_written_as_cargo_takes_them() {
        let expected = configuration(&["--features", "a,b"]);
        for words in [
            &["--features", "a b"][..],
            &["--features= a , b "],
            &["--features", "a", "--features", "b"],
            &["-F", "a", "-Fb"],
            &["-F=a,b"],
        ] {
            assert_eq!(configuration(words), expected, "{words:?}");
        }
        assert!(configuration(&["--features="]).is_default());
        assert_eq!(
            configuration(&["--no-default-features", "--all-features"]).to_string(),
            "--all-features --no-default-features"
        );
    }

    #[test]
    fn languages_are_named_by_flag_aliases() {
        assert!(parsed(&["my-crate"]).unwrap().languages.is_empty());
        assert_eq!(
            parsed(&["--lang=javascript"]).unwrap().languages,
            [Language::TypeScript]
        );
        let both = parsed(&["--lang", "rs,ts"]).unwrap();
        assert_eq!(both.languages, [Language::Rust, Language::TypeScript]);
        assert_eq!(
            parsed(&["--lang", "rust", "--lang", "rs"])
                .unwrap()
                .languages,
            [Language::Rust]
        );
        assert_eq!(
            parsed(&["--lang=golang,py"]).unwrap().languages,
            [Language::Go, Language::Python]
        );
        assert_eq!(
            parsed(&["--lang", "go", "--lang", "python"])
                .unwrap()
                .languages,
            [Language::Go, Language::Python]
        );
    }

    #[test]
    fn rules_are_named_as_reports_name_them() {
        assert!(parsed(&[]).unwrap().rules.is_empty());
        let rules = parsed(&["--rule", "tangle,module-cycle", "--rule=tangle"]);
        assert_eq!(rules.unwrap().rules, [Lint::Tangle, Lint::ModuleCycle]);
    }

    #[test]
    fn json_and_sarif_flags_are_parsed() {
        let options = parsed(&["--json", "my-crate"]).unwrap();
        assert_eq!(options.format, OutputFormat::Json);
        assert_eq!(options.scope.as_deref(), Some("my-crate"));
        assert!(parsed(&["--json", "--json"]).is_err());

        let options = parsed(&["--sarif", "my-crate"]).unwrap();
        assert_eq!(options.format, OutputFormat::Sarif);
        assert_eq!(options.scope.as_deref(), Some("my-crate"));
        assert!(parsed(&["--sarif", "--sarif"]).is_err());
        assert!(parsed(&["--json", "--sarif"]).is_err());
        assert!(parsed(&["--sarif", "--json"]).is_err());
    }

    #[test]
    fn two_targets_are_an_error() {
        let two = [
            "--target",
            "aarch64-apple-darwin",
            "--target=x86_64-pc-windows-msvc",
        ];
        let error = parsed(&two).err().unwrap();
        assert!(error.contains("one target per run"), "{error}");
        let same = [
            "--target",
            "aarch64-apple-darwin",
            "--target=aarch64-apple-darwin",
        ];
        assert_eq!(
            configuration(&same).to_string(),
            "--target aarch64-apple-darwin"
        );
    }

    #[test]
    fn invalid_flags_are_an_error() {
        for words in [
            &["--target"][..],
            &["--target="],
            &["--features"],
            &["--target", "--features", "a"],
            &["--all-features", "--all-features"],
            &["--no-default-features=true"],
            &["--allow", "a", "--allow", "b"],
            &["--allow", "a", "--update-allow", "b"],
            &["--allow="],
            &["--update-allow="],
            &["--json", "--update-allow", "a"],
            &["--sarif", "--update-allow", "a"],
            &["--sarif=true"],
            &["--release"],
            &["-p", "my-crate"],
            &["my-crate", "other-crate"],
            &["--backend", "tree-sitter"],
            &["--lang"],
            &["--lang="],
            &["--lang", "cobol"],
            &["--lang", "auto"],
            &["--rule"],
            &["--rule="],
            &["--rule", "god-class"],
            &["--base"],
            &["--base="],
            &["--base", "a", "--base", "b"],
            &["--base", "a", "--update-allow", "b"],
        ] {
            assert!(parsed(words).is_err(), "{words:?}");
        }
    }
}
