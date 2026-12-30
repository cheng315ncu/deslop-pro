# Language support

The CLI loads Rust, TypeScript (including JavaScript), Go and Python projects. Use
`deslop --help` to see the registered names and aliases. Repeat `--lang` to narrow
a scan. A registered frontend can be restricted to explicit selection while it
is being evaluated.

## Rule coverage

All four current frontends feed the same 19 checks. This table describes what
each group needs. A check running does not guarantee that every construct is
recognized. See the [accuracy measurements](../benchmarks/README.md) before
gating a change.

| Checks | Required evidence and limitations |
| --- | --- |
| `long-file`, `wide-directory` | Discovered source files and directories. Generated or excluded files change the counts. |
| `module-cycle`, `tangle` | Resolved dependencies. Go rejects package import cycles at compile time. See [cycle limitations](rules/module-cycle.md). |
| `field-leak`, `shallow-module`, `junk-drawer`, `thin-wrapper` | Ownership, member visibility and observed uses. Unresolved receivers limit coverage. |
| `feature-envy`, `pass-through-chain`, `tramp-data` | Resolved owners and argument flow. See [formatted returns](rules/feature-envy.md). |
| `boolean-trap`, `speculative-abstraction` | Signatures and declared contracts. Untyped JavaScript lacks TypeScript interfaces. An untyped positional flag without a boolean default may be missed. |
| `parrot-comment`, `structural-clone` | Comments and syntax patterns. Clones are compared within language groups. |
| `time-in-test`, `hollow-test` | Recognized tests, clocks and assertions. A custom framework may require new patterns. |
| `silent-fallback`, `swallowed-error` | Explicit error paths. Rust and Go have dedicated scanners. Python and TypeScript use handler patterns. |

## Candidate grammars

The [grammar tests](../tests/grammar.rs) check Kotlin, C++, C and Dart with
the same Tree-sitter dependencies and lockfile as the CLI.

```sh
cargo test --release --locked --test grammar
```

After the first dependency fetch, add `--offline` to repeat locally. The suite
checks valid input, malformed input, query compilation and declaration names.
Pull requests and manual CI runs exercise the three native release targets.

Before enabling a candidate, test discovery, cross-file binding, an ambiguous
reference, a two-revision cycle, scoped exceptions and machine-readable output.
Document verified rules and skipped checks per language. Keep experimental
frontends opt-in until mixed workspaces have been tested.
