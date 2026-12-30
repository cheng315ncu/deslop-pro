# Development and releases

Run commands from the repository root.

| Area | Where to start |
| --- | --- |
| CLI and rule selection | [main.rs](../src/main.rs), [selection.rs](../src/selection.rs) |
| Parsing and workspace model | [treesitter](../src/treesitter/), [model.rs](../src/model.rs) |
| Rules and dependency analysis | [lint](../src/lint/), [graph](../src/graph/) |
| Revision comparison and exceptions | [compare](../src/compare/), [allow.rs](../src/allow.rs) |
| Text, JSON and SARIF | [format](../src/format/) |
| CLI regression tests and sample projects | [end_to_end](../tests/end_to_end/), [fixtures](../tests/fixtures/) |
| Accuracy measurements | [benchmarks](../benchmarks/README.md) |

Regenerate the [rule illustrations](rules/README.md) with `python3 docs/figures/figures.py`. Review the SVG changes alongside the generator.

## Local checks

With Rust, rustfmt, Clippy and pre-commit 4.x on your PATH, run these
commands once per clone. Git worktrees share the hook.

```sh
pre-commit install --allow-missing-config
pre-commit run --all-files
```

Commits check Rust formatting, Clippy, shell syntax and hook configuration
when relevant files change. The first Clippy run builds dependencies.
GitHub Actions runs all hooks on pull requests and pushes to `main`,
then builds the musl target, tests the CLI and runs it on this repository.

Run `cargo test --release --locked` and the [corpus check](../tests/slop_corpus/README.md)
when changing a lint. CI checks expected diagnostics, clean examples and
unmarked findings across all 12 candidate rules. When a change to a report is
intended, `UPDATE_EXPECTED=1 cargo test --release` rewrites the example's expected
output; review the diff.

## Guidance for coding agents

For a project using Deslop Pro, consider adding this to its `AGENTS.md`.

> Run `deslop --base origin/main` and explain each new finding. For cycles, check which module should own the dependency. For field leaks, group operations behind the type that owns the data. For timing-dependent tests, wait for the event or inject a clock. Show a before-and-after diagram when it helps explain a change.

## Releases

Run **Actions → release → Run workflow** to test CI and download the three
archives and SHA-256 files without publishing. Pull requests changing the
release workflow or installer also exercise packaging.

To publish, merge the version bump in `Cargo.toml` and `Cargo.lock` into
`main`, then push a matching `v<version>` tag. CI installs each native archive, replays the example and checks that a corrupt download leaves a working installation intact. It downloads and verifies the uploaded archives before publication. After publication, Linux CI installs the tagged release from GitHub and repeats the example. GitHub Releases receives
Linux x86-64 and ARM64 musl builds and an Apple Silicon build.

Set `CARGO_REGISTRY_TOKEN` in the `release` environment or repository
secrets to publish `deslop-pro` to crates.io first. A registry publish
failure blocks the GitHub release. Without the token only GitHub binaries
are published.
