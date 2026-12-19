# Verify the slop corpus

Run the same check as CI from the repository root. It requires Python 3.9+
and uses only the standard library.

```sh
cargo build --release --locked --bin deslop
python3 -B tests/slop_corpus/check.py target/release/deslop tests/fixtures/slop_corpus --strict
```

The verifier runs `deslop --json` in the fixture with an empty `PATH`.
By default it checks all 12 candidate rules. Repeat `--rule NAME` to focus on
specific rules. The six original lints must always stay clean.

Each row counts markers and diagnostics separately. A single diagnostic
can cover several grouped anchors. Failures include the rule and source
location when available.

- Exit 0 means all selected markers matched.
- Exit 1 means an expected diagnostic was missing, a clean anchor fired,
  a group failed to share a diagnostic, a selected rule had no markers,
  or an original lint fired. With `--strict`, unmarked findings also fail.
- Exit 2 indicates an invocation or linter report error.

To investigate a new finding, omit `--strict` locally to list unmarked
diagnostics without failing on them. Check the fixture's intent before
adding a marker. Put `expect: RULE` or `clean: RULE` in a source comment
above the relevant declaration. Add `param=NAME` for a specific parameter.
When adding a candidate rule, update `CANDIDATES` in `check.py` and include
both positive and clean examples.

## Origins

The [fixture](../fixtures/slop_corpus/) originated in deslop-please commit
`89e7240f8bbe17230a41b54682d076425d57d6f7` on `slop-corpus`. Its README
describes the original CLI. The matcher came from commit
`140f91b08cae804957ca78ffbe32b88740c2e8b1` on `test/slop-corpus-markers`.
