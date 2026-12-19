# Deslop Pro roadmap

**Goal** — Give a reviewer enough evidence to catch a design problem before merge, even when the change spans packages and the repository already has years of debt.

The first users we want to win over are service owners and developer productivity teams maintaining large, mixed-language repositories. A service owner needs to understand one finding in under a minute. A platform engineer needs to roll out one rule to one team, measure the results, and turn it off without disrupting other teams.

## The review experience we want

Imagine a pull request adds one call in `checkout`. That call closes a dependency cycle through two unchanged packages. The reviewer should see something like this illustrative report.

> **New module cycle** · `checkout/submit.go:42`
>
> `checkout → pricing → catalog → checkout`
>
> This change adds the first edge. Follow the other two calls at `pricing/quote.go:18` and `catalog/item.go:57`.
>
> If checkout only needs a quoted total, consider passing that value into checkout. If the dependency is intentional, record the reason in the baseline review.

The report should lead to a design decision. A reviewer can inspect every edge, identify the contribution of this change, and decide whether moving the dependency would improve the code. The same explanation should be available locally and in CI.

## Starting point

At [`673d0e8`](https://github.com/cheng315ncu/deslop-pro/commit/673d0e8), the CLI exposes 19 rules across Rust, TypeScript/JavaScript, Go, and Python. It supports scoped analysis, Rust build options, JSON, SARIF 2.1.0, and an allow file for existing findings. Rule coverage varies by language.

The [CI workflow](../.github/workflows/ci.yml) runs the [pre-commit hooks](../.pre-commit-config.yaml), tests, a [strict corpus check](../tests/slop_corpus/README.md), and a self-check. The corpus covers 12 candidate rules with 364 markers. These examples demonstrate expected behavior on known cases. We still need independent evidence of accuracy and cost on real repositories.

The [release workflow](../.github/workflows/release.yml) builds Linux x86-64 and ARM64 musl binaries and an Apple Silicon binary. It supports a rehearsal without publishing. A successful rehearsal establishes packaging readiness. A clean-machine installation from a published release is a separate milestone.

## Delivery order

All numerical targets below are proposed acceptance criteria. Publish measurements alongside the targets, including misses. Use the first benchmark to revise unrealistic budgets in a reviewed change.

| Milestone | User question | Evidence required to advance |
| --- | --- | --- |
| 1. Trial | Can I evaluate this on my service today? | A reproducible quickstart, a sample review, and a tested installation |
| 2. Accuracy | Which findings deserve my attention? | Public rule-by-language results and a reviewed error set |
| 3. Adoption | Can my team gate new debt safely? | A report-only pilot and a tested rollback |
| 4. Scale | Will this fit our pull request budget? | Reproducible timings, memory measurements, and full-scan parity |
| 5. Distribution | Can our platform team support upgrades? | Verified artifacts, compatibility tests, and a rollback exercise |

### 1. Make the first ten minutes useful

- Rewrite the README around one realistic before-and-after change. Show the code, exact command, abbreviated output, trade-off, and a legitimate counterexample. Move the full catalog into linked rule pages.
- Publish a small example repository or fixture with two revisions. The first has existing debt. The second adds one cross-package problem. Include expected text, JSON, and SARIF output.
- Give each rule a stable identifier, supported languages, trigger conditions, evidence, known limitations, and a case where a suppression is reasonable. Start with `module-cycle`, `feature-envy`, and `tramp-data`.
- Verify the documented source install and first scan on a clean machine. Once a release exists, repeat with each published binary. Show how to pin a version and remove it.

**Try the existing CLI today** in a disposable checkout with `deslop` on the path. Review the proposed allow file before adopting it. Keep the file unchanged while evaluating a change.

```sh
# On the base revision
deslop --update-allow .deslop.allow

# After applying the change under review
deslop --allow .deslop.allow --json > deslop.json
```

The CLI returns `0` for a clean check, `1` for findings, and `2` for an invocation or analysis error. A CI example must preserve that distinction when uploading reports.

**Exit test** — Three engineers unfamiliar with the project can install it, reproduce the example, explain the new finding, and rerun the check within ten minutes each. Record where they needed help.

### 2. Earn confidence in individual rules

**Start with the remaining accuracy work.** Revisit the three lower-priority findings from the earlier review. Record which still reproduce on `main` and convert confirmed cases into failing tests. For Rust `feature-envy`, test imported and cross-file `format!` definitions alongside standard formatting. Document where syntax alone cannot establish macro identity. Preserve single-owner findings and mixed-source presentation controls across languages.

Build a benchmark that a contributor can reproduce from a manifest of repository URLs, pinned revisions, licenses, commands, and toolchain versions. Begin with two public projects per language family and one mixed-language workspace. Include generated code, tests, adapters, and framework conventions. Keep a separate holdout set for validating changes.

| Measure | Method | Initial decision rule |
| --- | --- | --- |
| Precision | Two reviewers independently label sampled findings as correct, incorrect, or uncertain. Publish disagreements and sample sizes. | Require at least 95% confirmed correct across at least 100 sampled findings per rule and language pair before recommending blocking. Count uncertain cases in the denominator. |
| Missed cases | Seed known defects and replay reviewed fixes. Track detected cases over all labeled positives. | Preserve every agreed regression case. Report results separately from real-world precision. |
| Review burden | Count new findings per PR, duplicate reports, and time to understand a finding. | Start with a median of at most three comments per affected PR. Put overflow in a summary. |
| Stability | Repeat scans across checkout paths, file order, and unrelated line edits. | Identical inputs yield identical normalized output. Unrelated edits introduce no new finding identities. |

Publish a scorecard with raw counts, confidence intervals, representative mistakes, and unsupported constructs. A rule with sparse evidence stays advisory. A corpus marker change must explain the underlying behavior. Never refresh expected output solely to make CI pass.

**Exit test** — A maintainer can reproduce the scorecard from a clean checkout and explain why each pilot rule is advisory or eligible for enforcement.

### 3. Roll out one rule without inheriting all historical debt

1. **Define finding identity.** Build on existing diagnostic keys. Test file moves, symbol renames, overloads, shifted lines, and multiple findings at one location. Document when a finding is treated as new. Version any incompatible change.
2. **Make policy explicit.** Add a versioned repository configuration for rule severity, path overrides, generated files, and exclusions. Reject unknown settings. Provide a command that explains the effective policy for a path. Preserve existing CLI behavior when no configuration exists.
3. **Protect the baseline.** Compare against the trusted base revision. Show new, existing, resolved, and newly suppressed findings separately. Require a reason and owner for new exceptions in the pilot. Surface stale entries. Never rewrite the baseline in a PR check.
4. **Deliver review feedback.** Provide a minimal GitHub Actions example with read-only analysis, SARIF upload where supported, and a JSON artifact fallback. Link findings to rule pages. Group duplicate paths to the same root cause. Handle fork PRs without exposing publishing credentials.
5. **Pilot before blocking.** Run one service in report-only mode for two weeks and at least 30 PRs. Review disputed findings with the service owner. Enable one qualified rule at a time. Document how to return to advisory mode in one configuration change.

**Exit test** — Replay a PR with old debt, one new violation, one resolved issue, and a baseline edit. Only the new violation should block under the selected policy. An analysis failure must remain visible as a failed check. Verify that a rollback preserves reports and historical comparisons.

### 4. Keep monorepo analysis predictable

Measure discovery, parsing, resolution, rule execution, and serialization separately. Record runner CPU, RAM, operating system, file count, source lines, peak RSS, and p50/p95 wall time. Separate tool installation and compilation from scan time.

| Workload | Proposed budget on a 4-vCPU, 8 GiB Linux runner |
| --- | --- |
| Cold scan of 100,000 source lines | p95 under 10 seconds |
| Cold scan of 1 million source lines | p95 under 90 seconds and peak RSS under 4 GiB |
| Warm scan after a 10-file change in the same workspace | p95 under 15 seconds |

Start with profiling. If repeated parsing dominates, cache per-file summaries keyed by content, language, analyzer version, and relevant build settings. If resolution dominates, measure dependency invalidation before introducing persistent graph state.

**Correctness constraint** — A changed file can close a cycle through unchanged packages. Recompute affected dependencies before filtering the review output. Compare incremental results against a full scan after edits, deletions, renames, manifest changes, and Rust feature changes. Discard incompatible cache entries and fall back to a full scan when invalidation is uncertain.

**Exit test** — Publish a replayable benchmark report with at least 30 runs per workload. Require zero unexplained differences from full scans across the replay suite before enabling a cache by default.

### 5. Make upgrades routine for platform teams

- Publish versioned JSON and SARIF examples and test them with a small downstream consumer. Document exit codes, path conventions, rule ID stability, baseline migrations, and deprecation windows.
- Test an upgrade from the previous released version against the same repository. Report findings added, removed, or reclassified by rule. Include a command to restore the previous binary and its compatible baseline.
- Verify each downloaded archive on a clean runner, run the packaged CLI against the sample repository, and test checksum failure. Add release provenance, a software bill of materials, and documented verification steps.
- Document what the scanner reads, writes, executes, and sends over the network. Exercise offline analysis on a checkout without package managers or network access. Publish limitations for private repositories and restricted CI runners.
- Assign release and triage responsibilities before the first supported release. Include a changelog, reporting instructions, and a minimal reproduction template that does not require proprietary source.

**Exit test** — A platform engineer can verify a release, run a pinned version offline, preview an upgrade, and revert it using only the published guide.

## First three pull requests

| Order | Deliverable | Review evidence |
| --- | --- | --- |
| 1 | Two-revision example, README walkthrough, and three rule pages | A scripted replay that shows exactly one new finding and checks CLI exit codes |
| 2 | Remaining accuracy cases and Rust formatting boundaries | Minimal reproductions, before/after diagnostics, and strict corpus results |
| 3 | Benchmark manifest, runner, and first scorecard | Pinned inputs, reproducible raw results, reviewer labels, and explicit coverage gaps |

Defer additional languages, editor integrations, automatic rewrites, and a hosted dashboard until pilot feedback identifies a specific unmet need. Review this plan after each pilot. Record the measured outcome, the decision it supports, and the next experiment.
