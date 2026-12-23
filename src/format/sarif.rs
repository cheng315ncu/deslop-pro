//! SARIF v2.1.0 diagnostic formatting for CI and static analysis aggregators
//! (GitHub Code Scanning, SonarQube, reviewdog, etc.).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::lint::{Diagnostic, Edge, Lint, Location, Picture, key};
use crate::{Error, TOOL};

const SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const VERSION: &str = "2.1.0";

/// `root` is where the files are that the locations are relative to.
pub fn render(root: &Path, diagnostics: &[Diagnostic]) -> Result<String, Error> {
    let rules: Vec<Value> = Lint::ALL.into_iter().map(rule_descriptor).collect();
    let results: Vec<Value> = diagnostics
        .iter()
        .zip(fingerprints(root, diagnostics)?)
        .map(|(diagnostic, fingerprint)| result_json(diagnostic, &fingerprint))
        .collect();

    let out = json!({
        "$schema": SCHEMA,
        "version": VERSION,
        "runs": [
            {
                "tool": {
                    "driver": {
                        "name": TOOL,
                        "version": env!("CARGO_PKG_VERSION"),
                        "informationUri": env!("CARGO_PKG_REPOSITORY"),
                        "rules": rules,
                    }
                },
                "results": results,
            }
        ]
    });

    Ok(serde_json::to_string_pretty(&out).expect("diagnostics serialize to SARIF") + "\n")
}

fn rule_descriptor(lint: Lint) -> Value {
    json!({
        "id": lint.name(),
        "shortDescription": {
            "text": short_description(lint),
        },
        "defaultConfiguration": {
            "level": "error",
        },
    })
}

fn rule_index(lint: Lint) -> usize {
    Lint::ALL
        .iter()
        .position(|&candidate| candidate == lint)
        .expect("every lint is listed in Lint::ALL")
}

fn short_description(lint: Lint) -> &'static str {
    match lint {
        Lint::ModuleCycle => "Modules depend on each other in a cycle",
        Lint::Tangle => {
            "Items depend on each other in a cycle across modules or beyond what fits in mind"
        }
        Lint::FieldLeak => "A struct field is manipulated outside its owning type",
        Lint::ShallowModule => {
            "A module exposes too much of its interface relative to what it hides"
        }
        Lint::WideDirectory => "A directory holds too many files and subdirectories",
        Lint::LongFile => "A source file exceeds the maximum line count",
        Lint::TimeInTest => "A test waits for real time to pass or reads the real clock",
        Lint::PassThroughChain => "A function delegates through several forwarding layers",
        Lint::BooleanTrap => "A signature has many positional booleans or parameters",
        Lint::FeatureEnvy => "A function works mostly with one foreign type or module",
        Lint::HollowTest => "A test has no assertion tied to the behavior it exercises",
        Lint::JunkDrawer => "Externally used entities have little in common",
        Lint::ParrotComment => "A comment repeats the adjacent statement",
        Lint::SilentFallback => "A broad error path substitutes a default value",
        Lint::SpeculativeAbstraction => "An internal contract has at most one implementation",

        Lint::StructuralClone => "Long functions repeat the same normalized body",

        Lint::SwallowedError => "An error is discarded or its handler takes no corrective action",
        Lint::ThinWrapper => "A type mostly exposes or forwards its fields",
        Lint::TrampData => "A parameter passes unchanged through several calls",
    }
}

/// What GitHub tells findings of two uploads apart by, for each diagnostic. The
/// upload action hashes the text around the line unless a file brings its own,
/// and then an edit nearby makes an old finding new. A key does not change with
/// the text; where it only numbers the findings of a function, the finding's own
/// line takes the number's place.
fn fingerprints(root: &Path, diagnostics: &[Diagnostic]) -> Result<Vec<String>, Error> {
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let mut texts: HashMap<&str, String> = HashMap::new();
    let mut all = Vec::new();
    for diagnostic in diagnostics {
        let new: Vec<String> = diagnostic
            .edges()
            .iter()
            .filter(|edge| edge.new == Some(true))
            .map(Edge::key)
            .collect();
        let identity = match &diagnostic.location {
            Some(location) if diagnostic.lint.numbers_sites() => {
                let text = match texts.entry(&location.file) {
                    Entry::Occupied(read) => read.into_mut(),
                    Entry::Vacant(unread) => {
                        let path = root.join(&location.file);
                        let bytes = std::fs::read(&path)
                            .map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
                        unread.insert(String::from_utf8_lossy(&bytes).into_owned())
                    }
                };
                let line = text.lines().nth(location.line.saturating_sub(1) as usize);
                let name = key::unnumbered(diagnostic.lint, &diagnostic.key);
                format!("{name}\n{}", line.unwrap_or("").trim())
            }
            _ if !new.is_empty() => new.join("\n"),
            _ => diagnostic.key.clone(),
        };
        let hash = fnv1a(&format!("{}\n{identity}", diagnostic.lint.name()));
        let count = seen.entry(hash).or_default();
        *count += 1;
        all.push(format!("{hash:016x}:{count}"));
    }
    Ok(all)
}

/// FNV-1a: the same in every release, unlike the standard library's hashes.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn result_json(diagnostic: &Diagnostic, fingerprint: &str) -> Value {
    let mut message = diagnostic.message.clone();
    for note in &diagnostic.notes {
        message.push('\n');
        message.push_str(note);
    }

    let mut out = json!({
        "ruleId": diagnostic.lint.name(),
        "ruleIndex": rule_index(diagnostic.lint),
        "level": "error",
        "message": {
            "text": message,
        },
        "partialFingerprints": {
            // Keep the fingerprint property stable for existing SARIF consumers.
            "deslop-please/v1": diagnostic.key,
            "primaryLocationLineHash": fingerprint,
        },
    });

    if let Some(location) = &diagnostic.location {
        out["locations"] = json!([location_json(location)]);
    }

    if let Picture::Circle { steps, .. } = &diagnostic.picture
        && !steps.is_empty()
    {
        let related: Vec<Value> = steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let mut entry = location_json(&step.site);
                entry["id"] = json!(index + 1);
                entry["message"] = json!({
                    "text": format!("`{}`: {}", step.member, step.uses),
                });
                entry
            })
            .collect();
        out["relatedLocations"] = json!(related);
    }

    out
}

fn location_json(location: &Location) -> Value {
    json!({
        "physicalLocation": {
            "artifactLocation": {
                "uri": artifact_uri(&location.file),
            },
            "region": {
                "startLine": location.line.max(1),
                "startColumn": 1,
            },
        }
    })
}

fn artifact_uri(file: &str) -> String {
    let mut uri = String::with_capacity(file.len());
    for byte in file.bytes() {
        match byte {
            b'/' | b'\\' => uri.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(byte));
            }
            _ => write!(uri, "%{byte:02X}").expect("writing to a String"),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lint::Step;

    #[test]
    fn complete_inventory_has_distinct_ids_and_matching_result_indices() {
        let expected = [
            "module-cycle",
            "tangle",
            "field-leak",
            "shallow-module",
            "wide-directory",
            "long-file",
            "time-in-test",
            "pass-through-chain",
            "boolean-trap",
            "feature-envy",
            "hollow-test",
            "junk-drawer",
            "parrot-comment",
            "silent-fallback",
            "speculative-abstraction",
            "structural-clone",
            "swallowed-error",
            "thin-wrapper",
            "tramp-data",
        ];
        let diagnostics: Vec<_> = Lint::ALL
            .iter()
            .map(|&lint| Diagnostic {
                lint,
                key: lint.name().into(),
                message: "test".into(),
                location: None,
                notes: vec![],
                picture: Picture::None,
            })
            .collect();
        let value: Value =
            serde_json::from_str(&render(Path::new(""), &diagnostics).unwrap()).unwrap();
        let rules = value["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .unwrap();
        let results = value["runs"][0]["results"].as_array().unwrap();
        assert_eq!(rules.len(), expected.len());
        assert_eq!(results.len(), expected.len());
        for (index, name) in expected.iter().enumerate() {
            assert_eq!(rules[index]["id"], *name);
            assert_eq!(results[index]["ruleId"], *name);
            assert_eq!(results[index]["ruleIndex"], index);
            assert_eq!(Lint::parse(name), Some(Lint::ALL[index]));
        }
    }

    #[test]
    fn artifact_paths_are_relative_uris() {
        for (file, expected) in [
            ("src/plain.rs", "src/plain.rs"),
            ("src/course notes.rs", "src/course%20notes.rs"),
            ("src/course#notes.rs", "src/course%23notes.rs"),
            ("src/already%20.rs", "src/already%2520.rs"),
            ("src\\caf\u{e9}.rs", "src/caf%C3%A9.rs"),
        ] {
            let value = location_json(&Location {
                file: file.into(),
                line: 1,
            });
            assert_eq!(
                value["physicalLocation"]["artifactLocation"]["uri"], expected,
                "{file}",
            );
        }
    }

    #[test]
    fn empty_diagnostics_emit_valid_sarif_envelope_with_all_rules() {
        let rendered = render(Path::new(""), &[]).unwrap();
        let value: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(value["$schema"], SCHEMA);
        assert_eq!(value["version"], VERSION);
        let runs = value["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 1);
        let driver = &runs[0]["tool"]["driver"];
        assert_eq!(driver["name"], TOOL);
        assert_eq!(driver["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(driver["informationUri"], env!("CARGO_PKG_REPOSITORY"));
        assert_eq!(driver["rules"].as_array().unwrap().len(), Lint::ALL.len());
        assert_eq!(runs[0]["results"], json!([]));
    }

    #[test]
    fn diagnostic_maps_rule_location_fingerprint_notes_and_related_locations() {
        let diag = Diagnostic {
            lint: Lint::ModuleCycle,
            key: "net::kinds,net::socket".into(),
            message: "2 modules in `net` use each other in a circle".into(),
            location: Some(Location {
                file: "src\\kinds.rs".into(),
                line: 10,
            }),
            notes: vec!["src/kinds.rs:10:1: `kinds` uses `socket` by 1 item: LIMIT".into()],
            picture: Picture::Circle {
                steps: vec![
                    Step {
                        member: "kinds".into(),
                        site: Location {
                            file: "src/kinds.rs".into(),
                            line: 10,
                        },
                        uses: "Stream::new uses LIMIT".into(),
                    },
                    Step {
                        member: "socket".into(),
                        site: Location {
                            file: "src/socket.rs".into(),
                            line: 5,
                        },
                        uses: "listen uses Stream".into(),
                    },
                ],
                rest: None,
                edges: vec![],
            },
        };

        let value: Value = serde_json::from_str(&render(Path::new(""), &[diag]).unwrap()).unwrap();
        let result = &value["runs"][0]["results"][0];
        assert_eq!(result["ruleId"], "module-cycle");
        assert_eq!(result["ruleIndex"], 0);
        assert_eq!(result["level"], "error");
        assert_eq!(
            result["message"]["text"],
            "2 modules in `net` use each other in a circle\n\
             src/kinds.rs:10:1: `kinds` uses `socket` by 1 item: LIMIT"
        );
        assert_eq!(
            result["partialFingerprints"]["deslop-please/v1"],
            "net::kinds,net::socket"
        );
        assert_eq!(
            result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "src/kinds.rs"
        );
        assert_eq!(
            result["locations"][0]["physicalLocation"]["region"]["startLine"],
            10
        );
        let related = result["relatedLocations"].as_array().unwrap();
        assert_eq!(related.len(), 2);
        assert_eq!(related[0]["id"], 1);
        assert_eq!(
            related[1]["physicalLocation"]["artifactLocation"]["uri"],
            "src/socket.rs"
        );
    }

    #[test]
    fn diagnostic_without_location_omits_locations_field() {
        let diag = Diagnostic {
            lint: Lint::ShallowModule,
            key: "app::store".into(),
            message: "`app::store` is shallow".into(),
            location: None,
            notes: vec![],
            picture: Picture::Lists {
                shown: 9,
                hidden: 2,
                lists: vec![],
            },
        };

        let value: Value = serde_json::from_str(&render(Path::new(""), &[diag]).unwrap()).unwrap();
        let result = &value["runs"][0]["results"][0];
        assert!(result.get("locations").is_none());
        assert!(result.get("relatedLocations").is_none());
        assert_eq!(result["ruleIndex"], rule_index(Lint::ShallowModule));
    }
}
