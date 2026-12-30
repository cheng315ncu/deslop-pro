#!/usr/bin/env python3
"""Measures how often a rule is right on pinned public repositories.

    python3 benchmarks/scorecard.py fetch <directory>
    python3 benchmarks/scorecard.py score <deslop> <directory> [--write]

`fetch` gets the repositories of `repositories.toml` at their revisions.
`score` scans them for module cycles, checks each cycle against the imports in
the source, adds the labels a reviewer gave in `labels/module-cycle.toml`, and
prints the scorecard. `--write` replaces `labels/module-cycle.jsonl`, the
findings with their labels.
"""

import concurrent.futures
import json
import math
import pathlib
import subprocess
import sys
import tomllib
from collections import Counter

import imports

HERE = pathlib.Path(__file__).parent
FINDINGS = HERE / "labels" / "module-cycle.jsonl"
REVIEWED = HERE / "labels" / "module-cycle.toml"


def repositories():
    return tomllib.loads((HERE / "repositories.toml").read_text())["repository"]


def git(directory, *arguments):
    subprocess.run(["git", "-C", directory, *arguments], check=True, stdout=subprocess.DEVNULL)


def fetch(repository, root):
    directory = root / repository["name"]
    if not directory.exists():
        directory.mkdir(parents=True)
        git(directory, "init", "--quiet")
        git(directory, "remote", "add", "origin", repository["url"])
    git(directory, "fetch", "--quiet", "--depth", "1", "origin", repository["revision"])
    git(directory, "checkout", "--quiet", "--detach", repository["revision"])


def circle(members, edges):
    """Whether every one of `members` reaches every other by `edges`."""
    def reached(start, step):
        seen, left = {start}, [start]
        while left:
            for next_ in step.get(left.pop(), ()):
                if next_ not in seen:
                    seen.add(next_)
                    left.append(next_)
        return seen

    forward, backward = {}, {}
    for a, b in edges:
        forward.setdefault(a, []).append(b)
        backward.setdefault(b, []).append(a)
    start = members[0]
    return reached(start, forward) >= set(members) and reached(start, backward) >= set(members)


def check(repository, workspace, root, tool):
    """The module cycles of a workspace, each with what the imports say of it."""
    directory = (root / repository["name"] / workspace).resolve()
    head = subprocess.run(["git", "-C", directory, "rev-parse", "HEAD"], capture_output=True, text=True)
    if head.stdout.strip() != repository["revision"]:
        sys.exit(f"{directory} is not at {repository['revision']}: run `fetch`")
    scan = subprocess.run([tool, "--rule", "module-cycle", "--json"], cwd=directory, capture_output=True, text=True)
    if scan.returncode not in (0, 1):
        sys.exit(f"{directory}: {scan.stderr}")
    readers, rows, skipped = {}, [], Counter()
    for finding in json.loads(scan.stdout)["diagnostics"]:
        source = finding.get("file") or ""
        if source.endswith(".py"):
            language = "python"
        elif source.endswith(imports.SOURCE):
            language = "typescript"
        else:
            skipped[pathlib.Path(source).suffix or "<no extension>"] += 1
            continue
        if language not in readers:
            readers[language] = (imports.Python if language == "python" else imports.TypeScript)(directory)
        reader = readers[language]
        separator = "." if language == "python" else "/"
        confirmed, unconfirmed = [], []
        for edge in finding["edges"]:
            targets = reader.targets(directory / edge["file"])
            known = any(imports.inside(target, edge["to"], separator) for target in targets)
            (confirmed if known else unconfirmed).append((edge["from"], edge["to"]))
        members = sorted({edge["from"] for edge in finding["edges"]})
        rows.append({
            "repository": repository["name"],
            "workspace": workspace,
            "language": language,
            "holdout": repository.get("holdout", False),
            "key": finding["key"],
            "members": len(members),
            "edges": len(finding["edges"]),
            "confirmed_edges": len(confirmed),
            "unconfirmed": [f"{a} -> {b}" for a, b in unconfirmed],
            "label": "correct" if circle(members, confirmed) else "uncertain",
            "by": "imports",
        })
    return rows, skipped


def wilson(right, total):
    """The lower bound of the 95% Wilson score interval."""
    if not total:
        return 0.0
    z = 1.959964
    share = right / total
    middle = share + z * z / (2 * total)
    spread = z * math.sqrt(share * (1 - share) / total + z * z / (4 * total * total))
    return max(0.0, (middle - spread) / (1 + z * z / total))


def score(tool, root, write):
    tool = str(pathlib.Path(tool).resolve())
    jobs = [(r, w, root, tool) for r in repositories() for w in r.get("workspaces", ["."])]
    with concurrent.futures.ProcessPoolExecutor(4) as pool:
        batches = list(pool.map(check, *zip(*jobs)))
    rows = [row for found, _ in batches for row in found]
    skipped = sum((missing for _, missing in batches), Counter())
    print(f"Import verifier: {len(rows)} scored, {skipped.total()} skipped {dict(skipped)}", file=sys.stderr)
    reviewed = tomllib.loads(REVIEWED.read_text()).get("label", []) if REVIEWED.exists() else []
    for label in reviewed:
        row = next((r for r in rows if (r["repository"], r["key"]) == (label["repository"], label["key"])), None)
        if row is None:
            sys.exit(f"no finding for the label of {label['repository']}: {label['key']}")
        row.update(label=label["label"], by=label["by"], reason=label["reason"])
    text = "".join(json.dumps(row) + "\n" for row in rows)
    if write:
        FINDINGS.write_text(text)
    elif text != FINDINGS.read_text():
        sys.exit(f"the findings differ from {FINDINGS}: review them, then run with --write")

    print("| Language | Findings | Correct | Incorrect | Uncertain | Precision | 95% lower bound | Edges confirmed |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- |")
    for language in ["typescript", "python"]:
        some = [row for row in rows if row["language"] == language]
        count = {label: sum(row["label"] == label for row in some) for label in ["correct", "incorrect", "uncertain"]}
        right, total = count["correct"], len(some)
        edges = sum(row["edges"] for row in some)
        confirmed = sum(row["confirmed_edges"] for row in some)
        print(
            f"| {language} | {total} | {right} | {count['incorrect']} | {count['uncertain']} "
            f"| {right / max(total, 1):.1%} | {wilson(right, total):.1%} | {confirmed} of {edges} |"
        )
    for row in rows:
        if row["label"] != "correct":
            print(f"{row['label']}: {row['repository']} {row['key'][:100]} {row['unconfirmed'][:4]}", file=sys.stderr)


def main():
    match sys.argv[1:]:
        case ["fetch", root]:
            with concurrent.futures.ThreadPoolExecutor(4) as pool:
                list(pool.map(lambda r: fetch(r, pathlib.Path(root)), repositories()))
        case ["score", tool, root, *rest] if rest in ([], ["--write"]):
            score(tool, pathlib.Path(root), bool(rest))
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
