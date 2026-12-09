# Verify the slop corpus

From the repository root, build the local CLI and check all 12 candidate lints:

```sh
cargo build --release --locked --bin deslop
python3 -B tests/slop_corpus/check.py target/release/deslop tests/fixtures/slop_corpus \
  --rule pass-through-chain --rule thin-wrapper --rule junk-drawer \
  --rule speculative-abstraction --rule feature-envy --rule swallowed-error \
  --rule silent-fallback --rule tramp-data --rule boolean-trap \
  --rule parrot-comment --rule hollow-test --rule structural-clone
```

The verifier uses Python 3's standard library and runs `deslop --json` in the
fixture with an empty `PATH`. It checks expected diagnostics, clean controls,
and grouped anchors. Diagnostics from the six original lints also count as
mismatches. Unmarked candidate diagnostics are reported for review and do not
affect the exit status. Exit status 0 means all checks matched, 1 means there
were mismatches, and 2 means the invocation or linter report was invalid.

The fixture is preserved from `deslop-please` commit
`89e7240f8bbe17230a41b54682d076425d57d6f7` on `slop-corpus`. Its README
describes the original CLI. The matcher comes from commit
`140f91b08cae804957ca78ffbe32b88740c2e8b1` on `test/slop-corpus-markers`.
