# Experimental language scorecard

The initial measurements used the 0.3.0 candidate at `286da82` on 2026-12-30. The final section compares later builds. Kotlin, Dart, C and C++ remain opt-in. Keep the four checks advisory. We found two false positives in Dart, and most language and rule combinations have too few examples to assess. No human review or owner acceptance is implied by the automated labels.

## Reproduce

From a clean checkout with Git, Rust and Python 3.11 or newer, run the commands below. Use a new directory for the sample checkouts. Only the fetch steps need network access after building the tool.

```sh
cargo build --release --locked
python3 -B benchmarks/test_languages.py
samples=$(mktemp -d)
python3 -B benchmarks/languages.py fetch "$samples"
RAYON_NUM_THREADS=4 python3 -B benchmarks/languages.py check "$samples" target/release/deslop --rounds 3 --output language-results.json
python3 -B benchmarks/languages.py fetch "$samples" --scale
RAYON_NUM_THREADS=4 python3 -B benchmarks/languages.py check "$samples" target/release/deslop --scale --rounds 3 --output scale-results.json
```

Use `--development` for both the first fetch and check to omit the five held-out projects. For a hosted run, select **Actions → test → Run workflow** and enable `language_samples`. The same option on **Actions → release → Run workflow** adds the samples to a three-platform packaging rehearsal. The resulting `language-results` artifact contains both JSON reports. Each pinned project is scanned without running its build. Inventories and full scans have an empty PATH. Git is available for comparisons.

## Coverage and runtime

The [manifest](languages.toml) pins revisions and license files. A separate walk of tracked filenames, using the selected extensions and documented output exclusions, found 2,451 candidates. Deslop analyzed 2,358 files (712,258 physical lines). The 93 absent paths are all plain `.h` headers. Some lack a reachable include from a selected translation unit. Others are in header-only projects with no single language selected. The JSON report lists every missing path and captures stderr warnings. Candidate coverage is an upper-bound comparison. A file can still contain unparsed or unresolved code.

All 269 full-scan findings were classified as existing by `--base HEAD`. No new, resolved or excepted findings appeared. The harness checks identities and counts across revisions and requires identical JSON within each set of three runs. See the [four controlled edits](../tests/fixtures/languages/README.md) for actual new findings.

Wall times are medians of three runs. RSS is the highest observed process peak in MiB, measured by GNU time. The paired columns give the full scan followed by the unchanged comparison. The Linux ARM64 musl binary ran with four Rayon workers pinned to CPUs 4–7. Time includes CLI startup and, for the comparison, materialization of the Git base. The samples are too small to extrapolate a one-million-line service guarantee.

| Pinned project | Set | License | Analyzed / candidates | Lines | Findings | Seconds, full / base | MiB, full / base |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| [android/architecture-samples](https://github.com/android/architecture-samples/tree/ee66e1526b84c026615df032c705842b7d2a521f) | Dev | [Apache-2.0](https://github.com/android/architecture-samples/blob/ee66e1526b84c026615df032c705842b7d2a521f/LICENSE) | 55 / 55 | 6,049 | 3 | 0.029 / 0.073 | 26.2 / 28.3 |
| [square/kotlinpoet](https://github.com/square/kotlinpoet/tree/0f21f81084abc86c406e915137b070936e2e7516) | Holdout | [Apache-2.0](https://github.com/square/kotlinpoet/blob/0f21f81084abc86c406e915137b070936e2e7516/LICENSE.txt) | 128 / 128 | 41,207 | 9 | 0.184 / 0.391 | 86.8 / 110.7 |
| [dart-lang/http](https://github.com/dart-lang/http/tree/3dff6d3baae03f091b9ca615fc281d12fd4efbfd) | Dev | [BSD-3-Clause](https://github.com/dart-lang/http/blob/3dff6d3baae03f091b9ca615fc281d12fd4efbfd/LICENSE) | 355 / 355 | 127,812 | 61 | 0.642 / 1.384 | 180.5 / 192.5 |
| [flutter/samples](https://github.com/flutter/samples/tree/6e54d9000b5d39be3e29c4938a248da570579347) | Holdout | [Apache-2.0](https://github.com/flutter/samples/blob/6e54d9000b5d39be3e29c4938a248da570579347/LICENSE) | 418 / 418 | 158,696 | 40 | 0.775 / 1.681 | 210.4 / 214.4 |
| [libuv/libuv](https://github.com/libuv/libuv/tree/5c835737a164b853ab290ba3aa33ae3a5be6e898) | Dev | [MIT](https://github.com/libuv/libuv/blob/5c835737a164b853ab290ba3aa33ae3a5be6e898/LICENSE) | 367 / 383 | 120,368 | 17 | 0.600 / 1.248 | 45.4 / 71.4 |
| [libexpat/libexpat](https://github.com/libexpat/libexpat/tree/fcdb953df4be9088f9e07ed513364329639e2a06) | Holdout | [MIT](https://github.com/libexpat/libexpat/blob/fcdb953df4be9088f9e07ed513364329639e2a06/COPYING) | 97 / 102 | 47,846 | 14 | 0.267 / 0.801 | 27.4 / 116.4 |
| [fmtlib/fmt](https://github.com/fmtlib/fmt/tree/a2d597b3260d4073e9714aca7bc02bedce138701) | Dev | [MIT](https://github.com/fmtlib/fmt/blob/a2d597b3260d4073e9714aca7bc02bedce138701/LICENSE) | 74 / 74 | 71,116 | 11 | 0.605 / 1.248 | 38.1 / 38.1 |
| [gabime/spdlog](https://github.com/gabime/spdlog/tree/c8143c8df9ba3c3034be0e8f7b0a48409d1914d1) | Holdout | [MIT](https://github.com/gabime/spdlog/blob/c8143c8df9ba3c3034be0e8f7b0a48409d1914d1/LICENSE) | 91 / 157 | 12,691 | 3 | 0.133 / 0.273 | 20.2 / 20.1 |
| [media-kit/media-kit](https://github.com/media-kit/media-kit/tree/16ea5564266ae7e6a53df62c6cff4ba69e9288d9) | Dev | [MIT](https://github.com/media-kit/media-kit/blob/16ea5564266ae7e6a53df62c6cff4ba69e9288d9/LICENSE) | 188 / 188 | 33,148 | 26 | 0.167 / 0.372 | 55.5 / 79.5 |
| [localsend/localsend](https://github.com/localsend/localsend/tree/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d) | Dev | [Apache-2.0](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/LICENSE) | 383 / 384 | 56,565 | 76 | 0.321 / 0.688 | 106.1 / 112.1 |
| [simolus3/sqlite3.dart](https://github.com/simolus3/sqlite3.dart/tree/66f5cae9c23cb46b6471432651603f14f4455d62) | Holdout | [MIT](https://github.com/simolus3/sqlite3.dart/blob/66f5cae9c23cb46b6471432651603f14f4455d62/LICENSE) | 202 / 207 | 36,760 | 9 | 0.189 / 0.415 | 71.3 / 79.3 |

The two Kotlin-only projects matched the file sets exported by [upstream v0.3.0](https://github.com/deterministic-machines/deslop-please/releases/tag/v0.3.0) with `--write-ir`. On fmt and spdlog, Pro included all 52 and 7 paths exported by upstream, respectively, plus 22 and 84 more. The three mixed repositories had no upstream Kotlin or C++ workspace at the repository root. This checks discovery only. It does not independently establish whether every additional file belongs in the project.

### Name lookup

These counts describe attempts made by each frontend before reference deduplication. They include external names, repeated lookups and incomplete type information. Language-specific differences in what gets counted preclude ranking languages by this percentage. Unknown or ambiguous targets can hide dependencies. In particular, conditional compilation, macros, library exports, generated code and missing SDKs limit the graph.

| Language | Resolved | Attempted | Share |
| --- | ---: | ---: | ---: |
| C | 24,597 | 61,122 | 40.2% |
| C++ | 3,899 | 22,034 | 17.7% |
| Dart | 88,083 | 189,181 | 46.6% |
| Kotlin | 13,075 | 45,885 | 28.5% |

## Review of reported findings

Independent physical line and immediate-directory counts agreed on all 67 layout findings within the analyzed inventory. Three agy Gemini Helium XHigh runs separately inspected the pinned sources for the 160 signature and 42 cycle findings. Two runs reviewed each of 17 overlapping cases. All overlapping labels agreed. Both readers used the same model, so correlated errors remain possible. A human reviewer still needs to audit a shared subset.

The 269 findings include 267 confirmed by the checks above and two false positives. The [review records](labels/experimental.jsonl) store the revision, lint, key, evidence digest, votes, reasons and edge counts. A site or edge change invalidates the review. The [scorer](reviews.py) counts an unreviewed finding or disagreement as uncertain. It rejects duplicate, stale or malformed labels. Uncertainty remains in the denominator. A dash indicates no sample. Rows are not pooled across languages or rules.

| Language | Rule | Findings | Confirmed | Incorrect | Uncertain | 95% Wilson lower bound | Edges confirmed |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| C | `long-file` | 15 | 15 | 0 | 0 | 79.61% | — |
| C | `wide-directory` | 7 | 7 | 0 | 0 | 64.57% | — |
| C | `boolean-trap` | 9 | 9 | 0 | 0 | 70.09% | — |
| C | `module-cycle` | 0 | 0 | 0 | 0 | — | — |
| C++ | `long-file` | 8 | 8 | 0 | 0 | 67.56% | — |
| C++ | `wide-directory` | 5 | 5 | 0 | 0 | 56.55% | — |
| C++ | `boolean-trap` | 0 | 0 | 0 | 0 | — | — |
| C++ | `module-cycle` | 1 | 1 | 0 | 0 | 20.65% | 2 / 2 |
| Dart | `long-file` | 11 | 11 | 0 | 0 | 74.12% | — |
| Dart | `wide-directory` | 16 | 16 | 0 | 0 | 80.64% | — |
| Dart | `boolean-trap` | 146 | 144 | 2 | 0 | 95.14% | — |
| Dart | `module-cycle` | 39 | 39 | 0 | 0 | 91.03% | 161 / 161 |
| Kotlin | `long-file` | 3 | 3 | 0 | 0 | 43.85% | — |
| Kotlin | `wide-directory` | 2 | 2 | 0 | 0 | 34.24% | — |
| Kotlin | `boolean-trap` | 5 | 5 | 0 | 0 | 56.55% | — |
| Kotlin | `module-cycle` | 2 | 2 | 0 | 0 | 34.24% | 4 / 4 |

A cycle was accepted when actual uses tied the reported members into a strongly connected graph. An include or import alone was insufficient. For signatures, the reviewers required a production callable with at least three positional Boolean parameters or more than seven parameters overall. Dart named parameters contribute only to the overall count.

The two false positives were [`testAll` in HTTP conformance tests](https://github.com/dart-lang/http/blob/3dff6d3baae03f091b9ca615fc281d12fd4efbfd/pkgs/http_client_conformance_tests/lib/http_client_conformance_tests.dart#L104) and [`TestRunCommandArgs` in LocalSend's test override](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/packages/localsend_isolates/rust_builder/cargokit/build_tool/lib/src/util.dart#L53). Both exceed seven parameters but serve tests inside `lib/`. Both count as incorrect here. Changing a whole library's classification based solely on a name could hide production code.

Only the Dart cycle and signature rows clear the [90% lower-bound threshold](../docs/plan.md). The score describes automated review of emitted findings. It does not measure the number of missed cycles or the usefulness of a warning to the owner. In particular, the real projects have no C cycle or C++ signature finding. The [end-to-end controls](../tests/end_to_end/languages.rs) cover both cases separately.

## Compatibility and scale

The default scans of all 12 workspaces in the [original benchmark](repositories.toml) and the Rust scan of [ZeroClaw at 33ae92c](https://github.com/zeroclaw-labs/zeroclaw/tree/33ae92cb4603c2664616a04c4e1abb7a2a175d27) had identical JSON and exit codes with the official ARM64 v0.2.1 binary and the ARM64 candidate. The earlier [TypeScript and Python measurements](README.md) cover 87 cycles. None were skipped on replay.

The separate `--scale` run requires the [original shadowing site](https://github.com/zeroclaw-labs/zeroclaw/blob/33ae92cb4603c2664616a04c4e1abb7a2a175d27/apps/zerocode/src/diff.rs#L267) and at least one million lines of Rust. It checks the full and unchanged JSON on each run and reports the host architecture, CPU allowance, time and peak RSS. The 15-second and 1-GiB targets remain advisory.

The local Linux ARM64 run pinned four Rayon workers to CPUs 8–11. It scanned 1,219 Rust files and 1,646,428 lines. Each comparison identified 2,690 existing findings. The manual CI artifact records the corresponding hosted run. Different targets can activate different Rust configurations.

| Scan | Three wall times (seconds) | Median (seconds) | Peak RSS (MiB) |
| --- | --- | ---: | ---: |
| Full | 12.01, 12.36, 12.40 | 12.36 | 780.4 |
| Against HEAD | 25.40, 23.61, 24.13 | 24.13 | 845.0 |

On this ARM64 host a clean container build with Rust 1.99.1 and dependency downloads took 35.5 seconds for the first candidate. Rebuilds used the Cargo cache. The measured `286da82` CLI is 25,530,328 bytes and the local test archive is 4,917,767 bytes. Release builds can differ with toolchain and packaging. Trust the checksum bundled with the specific release you install.

A [four-vCPU Linux x86-64 run](https://github.com/cheng315ncu/deslop-pro/actions/runs/52702050286) at `8146e11` took 23.46 s and 910.5 MiB for the full scan, then 48.70 s and 1,028.1 MiB for `--base HEAD`. That full scan averaged 14.25 s per million lines on this one checkout. The budget applies to a full scan.

A [second hosted benchmark](https://github.com/cheng315ncu/deslop-pro/actions/runs/52705169998/job/163113781419) at `66687c8` measured 27.99 s and 916.6 MiB for the full scan, or 17.00 s per million lines. Its comparison took 61.49 s and 1,044.9 MiB. Separate hosted runs can land on different hardware. Use paired measurements on the same host to assess a code change.

### Peak memory during comparisons

At [`cb4b25d`](https://github.com/cheng315ncu/deslop-pro/commit/cb4b25db7c36ea527a58ff8ca4e837a344a91021), Deslop keeps the findings and matching information and releases the working tree model before parsing the base. On the same Linux ARM64 host, each pair below used the same Rust version, CPU affinity and ZeroClaw checkout, with four workers and three runs per binary. Each row reports the median wall time and highest peak RSS for `--base HEAD`.

| Target and Rust | CPUs | Before | After (`cb4b25d`) |
| --- | --- | ---: | ---: |
| glibc · Rust 1.99.0 | 4–7 | `374f25b` · 28.01 s · 1,028.3 MiB | 27.48 s · 974.1 MiB |
| musl · Rust 1.99.1 | 8–11 | `286da82` · 24.13 s · 845.0 MiB | 24.71 s · 750.8 MiB |

Comparing the two glibc builds returned identical JSON on all 24 workspaces, including the 12 original workspaces, the 11 additional projects and ZeroClaw. The two musl builds agreed on the 11 projects' file inventories, diagnostics and scores. Times and memory vary by run.

### Parallel Rust discovery

[`36dd357`](https://github.com/cheng315ncu/deslop-pro/commit/36dd357322da806b53916164db45973b516ab49d) discovers Cargo packages in parallel and assigns workspace IDs in manifest order. On Linux ARM64, we alternated the `66687c8` and `36dd357` builds in three rounds (before/after, after/before, before/after). The glibc pair used Rust 1.99.0 and CPUs 4–7. The musl pair used Rust 1.99.1 and CPUs 8–11. Each scan used four Rayon workers. Other jobs ran on different cores. The table shows median time and maximum RSS for each group of three runs.

| Build | Full scan | Against HEAD |
| --- | ---: | ---: |
| glibc · before | 12.63 s · 842.6 MiB | 26.98 s · 1,021.7 MiB |
| glibc · after | 9.97 s · 884.8 MiB | 22.96 s · 953.2 MiB |
| musl · before | 12.22 s · 802.0 MiB | 27.58 s · 763.5 MiB |
| musl · after | 9.77 s · 730.0 MiB | 21.06 s · 781.4 MiB |

Both builds produced identical inventories, full reports and comparisons for ZeroClaw. The full and comparison times improved in both pairs. Peak RSS varied in both directions. All 24 workspace comparisons matched again on glibc. For the [new Rust discovery tests](../src/treesitter/lang/rust/discovery.rs), the expected change is limited to the test flags of files belonging to packages that share a library and module name.
