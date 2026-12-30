# Which rules are right often enough to block

A rule may block in a language when the lower bound of the 95% Wilson interval of its precision is at least 90%. Uncertain findings count against it.

The [experimental scorecard](languages.md) covers Kotlin, Dart, C and C++. Its results and review criteria are tracked separately.

## module-cycle

Measured on 2026-12-23, every finding in 11 pinned repositories:

| Language | Findings | Correct | Incorrect | Uncertain | Precision | 95% lower bound | Edges confirmed |
| --- | --- | --- | --- | --- | --- | --- | --- |
| TypeScript | 39 | 39 | 0 | 0 | 100.0% | 91.0% | 982 of 1053 |
| Python | 48 | 48 | 0 | 0 | 100.0% | 92.6% | 783 of 799 |

**Decision** — Eligible to block in both languages, once a person has reviewed a shared subset of the labels. No second review has happened yet.

**What "correct" means** — The modules do depend on each other in a circle. It does not mean that their owner would change the design. Only a pilot can measure that.

**How findings are labeled** — `imports.py` reads the import statements with its own small resolver, not deslop's. A cycle is correct when the edges it confirms are enough to connect every member. An edge without an import, such as a method called on a returned value, stays unconfirmed. As a control, the checker was asked about 4,017 edges between members of the same cycles that deslop did not report. It confirmed 67 of them, or 1.7%.

**What this does not measure** — Cycles that deslop misses. One gap is known: [TypeScript constants](../docs/rules/module-cycle.md#limitations).

Every other rule stays advisory until it has a scorecard.

## Findings per change

The same day, consecutive first-parent commits were each compared with their parent, with all 19 rules, until a time limit was reached. Of 180 commits, 9 had new findings, with a median of 1 and at most 3. The proposed limit is a median of 3. The sample is small and favors small repositories: Django had only 4 commits in it.

Comparing each repository with itself gave no new and no resolved findings.

## Cost

Release binary pinned to 4 CPUs of an 18-core WSL2 machine, three runs each, `--json`, warm file cache. Not yet confirmed on a hosted runner.

| Checkout | Source lines | Scan | Peak RSS | `--base HEAD` | Peak RSS |
| --- | --- | --- | --- | --- | --- |
| Django | 564,000 | 2.5 s | 293 MB | 5.5 s | 350 MB |
| Playwright | 670,000 | 0.6 s | 95 MB | 1.4 s | 111 MB |

## Reproduce

Needs Python 3.11 or later, Git and about 1 GB of disk space.

```bash
cargo build --release --locked
python3 -B benchmarks/scorecard.py fetch /tmp/deslop-benchmarks
python3 -B benchmarks/scorecard.py score target/release/deslop /tmp/deslop-benchmarks
```

`score` fails when the findings differ from [`labels/module-cycle.jsonl`](labels/module-cycle.jsonl). Look at each difference before you accept it with `--write`.

To overrule a label, add it to `labels/module-cycle.toml` with your name:

```toml
[[label]]
repository = "django"
key = "the finding's key, as in the .jsonl file"
label = "incorrect"
by = "your name"
reason = "why"
```

Repositories marked `holdout` in [`repositories.toml`](repositories.toml) validate a change to a rule. Do not tune a rule on their findings.
