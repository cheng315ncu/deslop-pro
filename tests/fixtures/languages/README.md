# Four controlled revision comparisons

From the repository root, build the CLI and replay all four projects.

```sh
cargo build --release --locked
python3 -B tests/languages/check.py target/release/deslop
```

Each subdirectory is a project you can also scan directly. With the built
CLI on your PATH, use `deslop --lang kotlin` from `kotlin/`, or use `cpp`,
`c` or `dart` from the matching directory. `--list-files --json` shows how
each physical source maps to a module. C and C++ each have eight files
including headers. Dart and Kotlin each have four.

The replay copies each project into a temporary Git repository and commits
the baseline. Dispatch already calls queue and queue calls dispatch. Screen
calls theme, which only imports or includes screen. The replay changes
theme's fallback value to a call to `draw(depth - 1)`. The full scan must
now find two cycles and `--base main` must find one, anchored on that call.
After reverting, the comparison must be clean.

The final replay combines the four projects into one 24-file workspace.
It checks four existing cycles and four new ones. A partial language update
must keep the other languages' allow entries. The mixed comparison, allow
file and SARIF report must identify the same four changes at their physical
call sites.

The script clears PATH for every scan that does not require Git. An empty
inventory, an extra finding, a misplaced line or a crash fails the replay.
CI runs it with a local build and the release workflow runs it with the
installed archive on all three platforms.
