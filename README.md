# deslop-pro

[![slop](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fcheng315ncu%2Fdeslop-pro%2Fbadges%2Fslop.json)](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml?query=branch%3Amain)
[![test](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml?query=branch%3Amain)

Deslop Pro checks Rust, TypeScript, JavaScript, Go and Python for design problems by default. You can opt into [Kotlin, Dart, C and C++](docs/language-support.md) in the 0.3.0 source tree. It applies the idea of deep modules with narrow interfaces from [*A Philosophy of Software Design*](https://www.amazon.com/Philosophy-Software-Design-John-Ousterhout/dp/1732102201).

Deslop Pro is an independent MIT-licensed continuation of [deslop-please](https://github.com/deterministic-machines/deslop-please).

## Install

Download a [released binary](https://github.com/cheng315ncu/deslop-pro/releases/latest) for Linux x86-64, Linux ARM64 or Apple Silicon.

```bash
curl -fsSL https://raw.githubusercontent.com/cheng315ncu/deslop-pro/main/install.sh | sh
```

It installs to `~/.local/bin`. Set `DESLOP_VERSION=0.2.1` to pin a version and `DESLOP_INSTALL_DIR` to choose another directory. To uninstall, delete the `deslop` file.

To build from source or run with Nix, use one of these commands.

```bash
cargo install --locked --git https://github.com/cheng315ncu/deslop-pro deslop-pro
nix run github:cheng315ncu/deslop-pro
```

## Run a scan

Run `deslop` in your project root. To narrow the scan, combine a package or module name with `--lang` and one or more `--rule` flags.

```bash
deslop --lang ts --rule module-cycle
```

For Android, Flutter or native projects, use a 0.3.0 build. Run `cargo build --release --locked` in this checkout and use the resulting `target/release/deslop` binary in your project root. The v0.2.1 installer supports the default languages only.

```bash
deslop --lang kotlin --list-files --json
deslop --lang dart --rule module-cycle --base origin/main
deslop --lang c,cpp --json
deslop --lang kotlin,dart,c,cpp --list-files
```

These four experimental languages support `module-cycle`, `long-file`, `wide-directory` and `boolean-trap`. Keep them advisory while you check coverage. The [sample projects](tests/fixtures/languages/README.md) demonstrate how one new call changes a comparison.

Browse the [19 rules and examples](docs/rules/README.md). The CLI exits with `0` for a clean scan, `1` for findings and `2` for an error.

## See what a change added

Your repository can have years of debt. `--base` reports only what your change adds:

```bash
deslop --base origin/main
```

```text
error[module-cycle]: 3 modules in `shop/src` use each other in a circle
  --> src/checkout/submit.ts:9:1
  = note: members: catalog, checkout, pricing
  = note: this change adds 1 of the 3 edges: `checkout` → `pricing`
  = note: src/checkout/submit.ts:9:1: `checkout` uses `pricing` by 1 item: quote
  = note: src/catalog/item.ts:4:1: `catalog` uses `checkout` by 1 item: defaultCurrency
  = note: src/pricing/quote.ts:4:1: `pricing` uses `catalog` by 1 item: priceOf

deslop: 1 new error, 1 existing since 1d2fa2871b4d, well done!
```

The change touched only `submit.ts`. The call it adds closes a cycle through two files it left alone, and the report points at that call. The last note and the drawing are left out here. From a clone of this repository, run [the example](tests/fixtures/new_module_cycle/) with a temporary installation of the latest release.

```bash
tests/fixtures/new_module_cycle/replay.sh
```

- [What counts as new](docs/comparison.md), and how to record an exception
- [A GitHub Actions workflow](docs/examples/deslop.yml) that starts in report-only mode
- [How often the rules are right](benchmarks/README.md)

## Record exceptions

Review each entry before committing the allow file.

```bash
deslop --update-allow .deslop.allow
deslop --allow .deslop.allow
```

Write the reason for an entry in a comment directly above it. Updates keep it. For pull requests, prefer [`--base`](docs/comparison.md).

## Project resources

- [Development, tests and releases](docs/development.md)
- [Language selection, coverage and limitations](docs/language-support.md)
- [Experimental language measurements](benchmarks/languages.md)
- [Engineering plan and delivery status](Plan.md)
- [Roadmap and pilot criteria](docs/plan.md)
- [MIT license](LICENSE)
