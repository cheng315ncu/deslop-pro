# deslop-pro

[![slop](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fcheng315ncu%2Fdeslop-pro%2Fbadges%2Fslop.json)](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml?query=branch%3Amain)
[![test](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/cheng315ncu/deslop-pro/actions/workflows/ci.yml?query=branch%3Amain)

An opinionated linter to remove sloppy code. It follows [*A Philosophy of Software Design*](https://www.amazon.com/Philosophy-Software-Design-John-Ousterhout/dp/1732102201): 
**deep** modules, **narrow** interfaces. 


Deslop Pro is an independent MIT-licensed continuation of [deslop-please](https://github.com/deterministic-machines/deslop-please).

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

The change touched only `submit.ts`. The call it adds closes a cycle through two files it left alone, and the report points at that call. The last note and the drawing are left out here. Replay it with [this example](tests/fixtures/new_module_cycle/):

```bash
tests/fixtures/new_module_cycle/replay.sh target/release/deslop
```

- [What counts as new](docs/comparison.md), and how to record an exception
- [A GitHub Actions workflow](docs/examples/deslop.yml) that starts in report-only mode
- [How often the rules are right](benchmarks/README.md)
- [Language support and experimental grammars](docs/language-support.md)

## Install

Install the `deslop` command from source or run it with Nix.

```bash
cargo install --locked --git https://github.com/cheng315ncu/deslop-pro deslop-pro
nix run github:cheng315ncu/deslop-pro
```

Once a GitHub release is published, download a prebuilt Linux or Apple Silicon binary.

```bash
curl -fsSL https://raw.githubusercontent.com/cheng315ncu/deslop-pro/main/install.sh | sh
```

It installs to `~/.local/bin`. Set `DESLOP_VERSION=0.2.1` to pin a version and `DESLOP_INSTALL_DIR` to choose another directory. To uninstall, delete the `deslop` file.

Supports Rust, TypeScript, JavaScript, Go and Python. More languages are welcome as long as they have a [`tree-sitter`](https://tree-sitter.github.io/tree-sitter/) grammar.

```bash
> deslop

error[field-leak]: `RunQueue::items` is known outside `RunQueue`: 4 places in 2 modules
  --> src/sched/policy.rs:7:1
  = note: src/sched/policy.rs:7:1: `runqueue::sched::policy::admit`
  = note: src/sched/policy.rs:12:1: `runqueue::sched::policy::next`
  = note: src/sched/report.rs:4:1: `runqueue::sched::report::backlog`
  = note: src/sched/report.rs:8:1: `runqueue::sched::report::drained`
    runqueue::queue::ring::RunQueue
      items ◀━┳━ 2  runqueue::sched::policy
              ┗━ 2  runqueue::sched::report
      also known outside: head
      kept: limit

deslop: 65535 errors, well done!
```

Pass `--lang` to check one language (`rust`, `typescript`/`ts`/`js`, `go`, `python`/`py`):

```bash
deslop --lang ts
```

Pass `--rule` to run one rule, such as `deslop --rule module-cycle`. A crate or module name as the first argument checks only that part.

`junk-drawer` reports modules with at least eight disconnected groups of entities that callers use from at least two other modules. A shared type or helper can connect the entities into one group.

`speculative-abstraction` reports internal contracts such as a private trait backed by only one type. Concrete test doubles count as implementations, and public contracts are exempt.

`thin-wrapper` reports types such as a facade with four public methods, three of which simply read fields or forward calls.

### It's not my fault 

Sure, let's just mute them:

```bash
deslop --update-allow .deslop.allow
deslop --allow .deslop.allow
```

Write the reason for an entry in a comment directly above it. Updates keep it. For pull requests, prefer [`--base`](docs/comparison.md).

### Add to your `AGENTS.md`

```markdown
-  Run [`deslop`](https://github.com/cheng315ncu/deslop-pro) to check for sloppy code structure.
-  Errors flagged by `deslop` must be fixed from first principles, don't do mechanical moves to hide them.
    - `module-cycle` & `tangle`: what is the indented layer of abstraction? Which module should be at which layer?
    - `field-leak` & `shallow-module`: Why we have these fields/functions at all? What are the patterns of use? Can they be hidden behind a narrow interface? Don't fix each leak one at a time, fix them holistically.
    - `time-in-test`: what is the test waiting for? Wait for that itself, or pass the clock in and let the test set it.
    - Draw a diagram to help user understand the before and proposed after structure.
```

## Why they are sloppy 

They are really just one single idea: **deep** modules, **narrow** interfaces.

Deep modules hide the details from you and your agents, so you only need to care about the narrow interface.

### module-cycle

Modules that use each other in a circle cannot be read, tested or moved one at a time. [Trigger, limitations and exceptions](docs/rules/module-cycle.md)

![module-cycle: before, modules kinds and socket use each other, though listen, Stream::new and BACKLOG_MOST only form a chain; after, BACKLOG_MOST moves into kinds and only socket uses kinds](docs/module-cycle.svg)


### tangle

![tangle: before, Tasks in kernel and Timers in its child module timers know each other, with no module cycle; after, tick in kernel calls both and Timers no longer knows Tasks](docs/tangle.svg)

### field-leak

![field-leak: before, functions in sched push to, index and bump the items and head of RunQueue; after, they call push, pop and backlog, and only RunQueue works on its fields](docs/field-leak.svg)

### shallow-module


![shallow-module: before, app calls 9 of the 15 functions of store; after, it calls new, load and summary, and the rest are hidden behind them](docs/shallow-module.svg)

### time-in-test

A test that sleeps or reads the clock is guessing at a timing the interface doesn't tell it.

![time-in-test: before, the test drains starts its work and sleeps 100 ms, hoping the work is done; after, it joins the thread the work runs on and waits exactly as long as the work takes](docs/time-in-test.svg)
### pass-through-chain

`quote → calculate → total` adds two forwarding calls before `total` does the work. The report names every step. A single forwarder, or a function that checks the input before it delegates, does not start a chain.

### boolean-trap

A signature with three or more positional booleans or eight or more parameters
is hard to read at the call site. Give related flags names in an options type,
for example `export(path, ExportOptions { overwrite: true, ..Default::default() })`.

### feature-envy

A function that adds together four distinct measurements from another module and uses none of its own module's items may belong with those measurements. The rule requires at least four distinct items from that target and two thirds of the function's distinct uses to point there. Repeated uses of one member count once. [Trigger, limitations and exceptions](docs/rules/feature-envy.md)

### hollow-test

A test should check behavior it actually exercises. For example, calling `total(3)` and asserting `true` passes even if `total` returns the wrong value. Assert the result instead, as in `assert_eq!(total(3), 4)`. Recognized test assertions may also check a production error or a mock that production code uses.

### parrot-comment

Adjacent comments such as `// Increment retry count.` above
`retry_count += increment;` repeat what readers can already see. Use a
comment to explain why the scheduler needs that retry.

### silent-fallback

A broad error path substitutes a default and hides the failure. For example, `text.parse::<u32>().ok().unwrap_or(0)` makes invalid input indistinguishable from a valid zero. Return the parse error or handle the specific failure that makes a default appropriate.

### structural-clone

Long functions in different files that repeat the same operators, control
flow, and external references tend to drift as their copies change. A pair
of 25-line ledger calculations with renamed locals and different limits can
usually share one calculation that takes the limit as an input.

### swallowed-error

A fallible operation loses its error when it is assigned to a discard pattern, or when its handler only logs or exits. For example, `let _ = text.parse::<u32>();` discards the parse error. Return the error with `?` or handle it where you have enough context to recover.

### tramp-data

`draft(options) → arrange(settings) → layout(config) → print(config)` carries one parameter through three calls before the last function uses it. Each call must resolve to a workspace function, and the intervening functions must pass the value unchanged. Other arguments can change on the way.

## Development

With Rust, rustfmt, Clippy and pre-commit 4.x on your PATH, run these
commands once per clone. Git worktrees share the hook.

```sh
pre-commit install --allow-missing-config
pre-commit run --all-files
```

Commits check Rust formatting, Clippy, installer syntax and hook configuration
when relevant files change. The first Clippy run builds dependencies.
GitHub Actions runs all hooks on pull requests and pushes to `main`,
then builds the musl target, tests the CLI and runs it on this repository.

Run `cargo test --release --locked` and the [corpus check](tests/slop_corpus/README.md)
when changing a lint. CI checks expected diagnostics, clean examples and
unmarked findings across all 12 candidate rules. When a change to a report is
intended, `UPDATE_EXPECTED=1 cargo test --release` rewrites the example's expected
output; review the diff.

## Releases

Run **Actions → release → Run workflow** to test CI and download the three
archives and SHA-256 files without publishing. Pull requests changing the
release workflow or installer also exercise packaging.

To publish, merge the version bump in `Cargo.toml` and `Cargo.lock` into
`main`, then push a matching `v<version>` tag. CI and all three native
binary checks must pass before publication. GitHub Releases receives
Linux x86-64 and ARM64 musl builds and an Apple Silicon build.

Set `CARGO_REGISTRY_TOKEN` in the `release` environment or repository
secrets to publish `deslop-pro` to crates.io first. A registry publish
failure blocks the GitHub release. Without the token only GitHub binaries
are published.

## License

MIT
