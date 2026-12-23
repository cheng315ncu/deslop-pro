# What a change added

```bash
deslop --base origin/main
```

`--base <revision>` reports only what your change added. It scans two versions of the workspace in full and matches their findings:

- **Base** — the commit where `<revision>` and `HEAD` parted, so fixes and debt that others merged since are not yours.
- **Head** — your working tree, with uncommitted files.

The exit code is `0` when nothing is new, `1` when something is and `2` when the run failed. JSON lists the existing and resolved findings under `comparison`; SARIF holds the new ones only.

JSON output has a `schema_version`. It changes when a field goes or changes its meaning, not when one is added.

## When a finding is new

A finding is **existing** when one of these matches it to a finding of the same rule in the base. The first that fits is used, and each base finding is used once.

1. Its line is unchanged, whatever was added around it.
2. It has the same name and the same line of code.
3. It has the same name, and its line was edited in place.
4. It has the same name, for rules that report a function, type, module or file once. A leaked field that leaks in one more place is not new.
5. The same code under the same name is now in another file or module, and is gone from the old one. `pub` and `export` may change.
6. It is the same declaration under another name.

Renamed files, directories and packages keep their names from the base. A file counts as renamed when it shares at least half its lines with one that is gone.

Anything else is **new**. In particular:

- A copy is new. The original still matches.
- Fixing one discarded error and adding another elsewhere in the function is one resolved and one new.
- A function that is renamed and moved in one change is new.

## Cycles

`module-cycle` and `tangle` compare edges, not whole cycles. A dependency that the base does not have and that is part of a cycle now is new, even when the cycle is years old. The report points at that edge and marks it `"new": true` in JSON. Removing edges never makes a cycle new.

## Exceptions

With `--allow <path>`, an entry in the allow file lets a new finding pass. Write the reason and an owner directly above it:

```text
# owner: checkout. The quote service moves out in March.
module-cycle shop/src/checkout -> shop/src/pricing
```

Entries that the change itself added are listed as new exceptions, with their reasons, so a reviewer approves them knowingly. They do not fail the check.

An entry that lists a cycle's members (`module-cycle a,b,c`), as earlier versions wrote, covers new edges only in the change that adds it. `--update-allow` replaces it with one entry per edge.

## The allow file

`--allow` and `--update-allow` can be combined with a crate or module, `--rule` and `--lang`. Such a run neither removes nor counts as fixed the entries outside its selection. An update keeps every comment, except the reason of an entry that is fixed, which it prints.

Without `--base`, entries match by name only. Several findings of one function are numbered, so adding one above another, or moving a function to another file, reports old debt. Use `--base` for pull requests. In such a run, an edge with `"new": true` in JSON is one that the allow file does not list.

## Requirements

- **Git and history.** The base commit must be in the clone. In GitHub Actions, set `fetch-depth: 0`.
- **Installed packages.** TypeScript packages of one workspace find each other through `node_modules`. The base borrows yours, so install once, before the scan.
- **Generated files.** The base has only what Git tracks. A generated file that is not ignored counts as added.

The base is written to a temporary directory and removed afterwards. Your index and working tree are only read, and no Git hook or filter runs. In a partial clone, Git first fetches the base's missing files.
