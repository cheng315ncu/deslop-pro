# Deslop Pro roadmap

**Goal** — Give a reviewer enough evidence to catch a design problem before merge, even when the change spans packages and the repository already has years of debt.

**First users** — Service owners and developer productivity teams maintaining large, mixed-language repositories. A service owner should understand one finding in under a minute. A platform engineer should be able to turn on one rule for one team, measure it, and turn it off again.

**Next step** — Have a second reviewer check a shared subset of the [module-cycle labels](../benchmarks/README.md). Keep the rule advisory until reviewers resolve disagreements. In parallel, run the ten-minute trial and sample the four highest-volume rules.

## Language support

[Version 0.2.1](https://github.com/cheng315ncu/deslop-pro/releases/tag/v0.2.1) fixed Rust shadowing crashes in both error-handling rules. The 0.3.0 candidate adds [explicit selection for Kotlin, Dart, C and C++](language-support.md) and a file inventory. These languages run four advisory checks. Review the [replay results and limitations](../benchmarks/languages.md) before evaluating a rule on a team. The [engineering plan](../Plan.md) tracks separate release and default-enablement decisions.

## Shipped in v0.2.0

- [Prebuilt binaries](https://github.com/cheng315ncu/deslop-pro/releases/tag/v0.2.0) for Linux x86-64, Linux ARM64 and Apple Silicon. The [release workflow](https://github.com/cheng315ncu/deslop-pro/blob/v0.2.0/.github/workflows/release.yml) tests installation and checksum failures.
- [Revision comparison](comparison.md) with edge-level cycle detection, moved-code matching, scoped allow files and rule selection. The [TypeScript example](../tests/fixtures/new_module_cycle/) shows the new call in checkout that closes a cycle through pricing and catalog.
- [Regression tests](../tests/end_to_end/comparison.rs) for the comparison and exceptions, a [strict corpus check](../tests/slop_corpus/README.md) and a first [accuracy scorecard](../benchmarks/README.md).

## Historical measurements

These figures were recorded on 2026-12-23 at `c45515f`. Repeat the measurements before treating them as a release baseline.

**Speed is not the bottleneck** — Release binary pinned to 4 CPUs of an 18-core WSL2 machine, three runs each, `--json` output, warm file cache:

| Checkout | Source lines | Wall time | Peak RSS | Findings |
| --- | --- | --- | --- | --- |
| Go standard library | 2.4 million | 3.9–4.1 s | 702 MB | 2,585 |
| Mixed Python, TypeScript and Go project | 977,000 | 5.6–5.7 s | 375 MB | 3,750 |

**Volume is** — In the mixed project, `hollow-test`, `time-in-test`, `boolean-trap` and `swallowed-error` produce 3,199 of the 3,750 findings. `feature-envy` produces 14 and `module-cycle` 11.

Use TypeScript, JavaScript or Python for cycle pilots. The Go compiler already rejects import cycles between packages.

## Delivery order

Numerical targets are proposals. Publish measurements next to them, including misses.

| Milestone | User question | Evidence required to advance |
| --- | --- | --- |
| 1. Trial | Can I evaluate this today? | A published release and a scripted two-revision example |
| 2. Trustworthy diff | Does it report exactly what my change added? | The mixed-change regression test passes |
| 3. Accuracy | Which rules deserve to block? | A reproducible scorecard for the pilot rules |
| 4. Pilot | Can my team gate new debt safely? | A report-only pilot and a tested rollback |
| 5. Supported upgrades | Can a platform team depend on this? | Compatibility tests and an upgrade rehearsal |

Milestones 2 and 3 can run in parallel. Milestone 4 needs both.

### 1. Make the first ten minutes useful

The [quick start](../README.md) and scripted example are available.

**Exit test** — A script installs the release and replays the example with exactly one new finding. Then three engineers unfamiliar with the project do the same and explain the finding within ten minutes each. Record where they needed help.

### 2. Report exactly what a change added

Keep the [matching rules](comparison.md) and the [expected text, JSON and SARIF](../tests/fixtures/new_module_cycle/expected/) aligned when comparison behavior changes. Add per-path configuration only if the pilot needs it.

**Exit test** — Replay a change with old debt, one new violation, one new edge in an old cycle, one resolved finding, one moved function and an edited allow file. Only the violation and the new edge fail the check. The edited entry appears as a new exception.

### 3. Earn confidence in the pilot rules

The [first scorecard](../benchmarks/README.md) covers TypeScript and Python. Review the labels independently, publish disagreements and reserve additional repositories for validating changes. Keep the [known limitations of formatted returns](rules/feature-envy.md#limitations) in the regression review.

| Measure | Method | Initial decision rule |
| --- | --- | --- |
| Precision | Label findings as correct, incorrect or uncertain. Uncertain counts against the rule. A second reviewer labels a shared subset, and disagreements are published. | A rule and language pair may block when the lower bound of its 95% Wilson interval is at least 90%. That means 35 of 35 or 96 of 100. |
| Missed cases | Seed known defects and replay reviewed fixes. | Every agreed regression case stays detected. |
| Review burden | Count new findings per historical pull request using milestone 2. | Median of at most three per affected pull request. |
| Stability | Repeat scans across checkout paths and unrelated edits. | Identical input gives identical output. Unrelated edits create no new findings. |

Do not try to label all 19 rules in every language. At 100 samples each, that is up to 7,600 labels before a second reviewer. Work in this order:

1. `module-cycle` in TypeScript and Python, the first blocking candidate. It is rare, so label every finding.
2. The four high-volume rules, by random sample. They decide whether the default output is readable.
3. `feature-envy` and `tramp-data`, including the documented formatting cases.

Everything else stays advisory. Never refresh expected output solely to make CI pass.

**Exit test** — A maintainer can reproduce the scorecard from a clean checkout and explain why each pilot rule is advisory or eligible to block.

### 4. Pilot one rule with one team

- Use the [report-only workflow](examples/deslop.yml). Confirm that fork pull requests retain their reports and that exit code 2 always fails the job.
- Run one service in report-only mode for at least two weeks and 30 pull requests. Review disputed findings with the service owner.
- Enable blocking for one qualified rule. Returning to report-only must take a one-line change.

**Stop or rework** if the owner disputes more than one in ten new findings, or if nobody changes a design because of a report. Either result means more accuracy or explanation work, not more rollout.

**Exit test** — The team keeps the rule on after the pilot, and a rehearsed rollback preserves earlier reports.

### 5. Make upgrades routine

- Test JSON and SARIF examples with a small downstream consumer. Document rule ID stability, path conventions and deprecation windows.
- Before each release, scan the benchmark repositories with the previous and new versions. Publish findings added and removed by rule.
- Add build provenance and a software bill of materials.
- Document what the scanner reads, writes and executes, and test it without network access.
- Name who handles releases and triage. Add a changelog and a reproduction template that needs no proprietary source.

**Exit test** — A platform engineer can verify a release, run it offline, preview an upgrade and revert it using only the published guide.

## Keep it fast

The [manual language benchmark](../benchmarks/languages.md) records wall time, peak RSS, line count and runner for a pinned ZeroClaw checkout. On a 4-vCPU Linux runner, a full scan of 1 million lines should take under 15 seconds and 1 GiB. Two hosted runs on 1.65 million Rust lines measured 14.25 and 17.00 seconds per million, with full-scan peaks of 910.5 and 916.6 MiB. Keep the target advisory while measuring variance across machines and projects. Track the two-revision comparison separately.

Do not build a cache or incremental analysis until a real repository misses the budget. Invalidation is risky because a changed file can close a cycle through unchanged ones. If a cache becomes necessary, require identical results to a full scan across edits, deletions, renames and manifest changes.
