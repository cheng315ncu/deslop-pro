"""Measure opt-in frontends against pinned projects. Nothing in a project is built or executed."""

import argparse
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from reviews import COUNTS, assess, load_reviews
from scorecard import fetch, wilson

HERE = Path(__file__).resolve().parent
EXTENSIONS = {
    "kotlin": {".kt"},
    "dart": {".dart"},
    "c": {".c", ".h"},
    "cpp": {".cpp", ".cc", ".cxx", ".hpp", ".hh", ".hxx", ".h"},
}
IGNORED = {
    "target",
    "build",
    "out",
    "node_modules",
    "vendor",
    "Pods",
    "CMakeFiles",
    "cmake-build-debug",
    "cmake-build-release",
}
RULES = ("long-file", "wide-directory", "boolean-trap", "module-cycle")


def git(root, *args):
    return subprocess.check_output(["git", "-C", root, *args], text=True)


def tracked(root, languages):
    """Independent upper bound. Includes unreferenced plain headers."""
    extensions = set.union(*(EXTENSIONS[lang] for lang in languages))
    for name in git(root, "ls-files", "-z").split("\0"):
        path = Path(name)
        if path.suffix not in extensions or name.endswith((".g.dart", ".freezed.dart")):
            continue
        if any(part.startswith(".") for part in path.parts):
            continue
        parents = path.parts[:-1]
        if path.suffix == ".dart" and "lib" in parents:
            parents = parents[: parents.index("lib")]
        if path.suffix == ".kt" and "src" in parents:
            for index, directory in enumerate(parents):
                if index > parents.index("src") and directory in {"kotlin", "java"}:
                    parents = parents[:index]
                    break
        if not (set(parents) & IGNORED) and not (root / path).is_symlink():
            yield name


def run(tool, root, languages, *extra):
    command = [tool, "--lang", languages, "--json", *extra]
    env = os.environ.copy()
    if "--base" not in extra:
        env["PATH"] = ""
    rss = None
    with tempfile.TemporaryDirectory() as tmp:
        stats = Path(tmp) / "rss"
        if sys.platform.startswith("linux") and Path("/usr/bin/time").is_file():
            command = ["/usr/bin/time", "-f", "%M", "-o", stats, *command]
        start = time.monotonic()
        proc = subprocess.run(
            command,
            cwd=root,
            env=env,
            timeout=300,
            capture_output=True,
            check=False,
            text=True,
        )
        elapsed = time.monotonic() - start
        if proc.returncode not in (0, 1):
            sys.exit(f"{root}: {proc.stderr}")
        report = json.loads(proc.stdout)
        expected = int(bool(report["count"]) and "--list-files" not in extra)
        if proc.returncode != expected:
            sys.exit(
                f"{root}: exit {proc.returncode} does not match JSON count {report['count']}"
            )
        if stats.exists():
            rss = int(stats.read_text().splitlines()[-1])
    return report, elapsed, rss, proc.stderr.splitlines()


def measure(tool, root, languages, rounds, *extra):
    wall, memory = [], []
    previous = None
    for _ in range(rounds):
        report, seconds, rss, _ = run(tool, root, languages, *extra)
        if previous is not None and report != previous:
            sys.exit(f"{root}: nondeterministic report for {extra}")
        previous = report
        wall.append(seconds)
        if rss is not None:
            memory.append(rss)
    return previous, {
        "median_s": round(statistics.median(wall), 4),
        "peak_kib": max(memory, default=None),
        "times_s": [round(n, 4) for n in wall],
    }


def layout(root, files):
    """Check layout independently within the analyzed inventory."""
    wide = defaultdict(set)
    long = set()
    for name, entry in files.items():
        data = (root / name).read_bytes()
        lines = data.count(b"\n") + int(bool(data) and not data.endswith(b"\n"))
        if lines != entry["lines"]:
            sys.exit(f"{name}: {entry['lines']} lines reported, counted {lines}")
        if lines > 2000:
            long.add(name)
        parts = name.split("/")
        for i, part in enumerate(parts):
            directory = "/".join(parts[:i]) or "."
            wide[directory + "/"].add(part)
    return {
        "long-file": long,
        "wide-directory": {key for key, names in wide.items() if len(names) > 15},
    }


def group(finding, files):
    if finding["lint"] == "wide-directory":
        directory = finding["key"].removeprefix("./")
        languages = {
            entry["language"]
            for name, entry in files.items()
            if name.startswith(directory)
        }
    else:
        paths = [finding["file"], *(edge["file"] for edge in finding.get("edges", []))]
        languages = {files[path]["language"] for path in paths}
    return languages.pop() if len(languages) == 1 else "mixed"


def validate_delta(repo, report, delta):
    comparison = delta["comparison"]
    expected = Counter((d["lint"], d["key"]) for d in report["diagnostics"])
    existing = Counter((d["lint"], d["key"]) for d in comparison["existing"])
    if (
        report["count"] != expected.total()
        or delta["count"]
        or delta["diagnostics"]
        or comparison["commit"] != repo["revision"]
        or comparison["resolved"]
        or comparison["excepted"]
        or comparison["new_exceptions"]
        or expected != existing
    ):
        sys.exit(
            f"{repo['name']}: --base HEAD did not preserve the full set of findings"
        )


def workspace(repo, args):
    root = (args.directory / repo["name"]).resolve()
    if git(root, "rev-parse", "HEAD").strip() != repo["revision"] or git(
        root, "status", "--porcelain"
    ):
        sys.exit(f"{root}: use an unmodified checkout at {repo['revision']}")
    if not (root / repo["license_file"]).is_file():
        sys.exit(f"{root}: cannot find the pinned license")
    languages = repo["languages"]
    inventory, _, _, warnings = run(args.tool, root, languages, "--list-files")
    files = {row["path"]: row for row in inventory["files"]}
    if (
        len(files) != inventory["count"]
        or len(files) != len(inventory["files"])
        or not files
    ):
        sys.exit(f"{root}: empty or duplicate inventory")
    required = set(languages.split(","))
    actual = {row["language"] for row in files.values()}
    if required != actual:
        sys.exit(f"{root}: requested {required}, got {actual}")
    return root, files, warnings


def measure_both(repo, args, root):
    report, full = measure(args.tool, root, repo["languages"], args.rounds)
    delta, base = measure(
        args.tool, root, repo["languages"], args.rounds, "--base", "HEAD"
    )
    validate_delta(repo, report, delta)
    return report, full, base


def scale_inventory(repo, files):
    lines = sum(row["lines"] for row in files.values())
    if repo["required_file"] not in files or lines < repo["minimum_lines"]:
        sys.exit(f"{repo['name']}: incomplete scale inventory ({lines} lines)")
    return lines


def check_scale(repo, args):
    root, files, warnings = workspace(repo, args)
    lines = scale_inventory(repo, files)
    report, full, base = measure_both(repo, args, root)
    print(
        f"{repo['name']}: {len(files)} files, {lines} lines, {report['count']} findings, "
        f"{full['median_s']}s full, {base['median_s']}s compared"
    )
    return {
        "name": repo["name"],
        "revision": repo["revision"],
        "machine": platform.machine(),
        "os": platform.system(),
        "cpus": len(os.sched_getaffinity(0))
        if hasattr(os, "sched_getaffinity")
        else os.cpu_count(),
        "rayon_threads": os.environ.get("RAYON_NUM_THREADS"),
        "files": len(files),
        "lines": lines,
        "required_file": repo["required_file"],
        "existing": report["count"],
        "full": full,
        "base_head": base,
        "warnings": warnings,
    }


def check(repo, args, reviews):
    root, files, warnings = workspace(repo, args)
    required = set(repo["languages"].split(","))
    available = set(tracked(root, required))
    if extra := files.keys() - available:
        sys.exit(f"{root}: unexpected files {sorted(extra)[:3]}")
    lookups = {lang: Counter() for lang in required}
    for row in files.values():
        stats = row["lookups"]
        if not stats or not 0 <= stats["resolved"] <= stats["attempted"]:
            sys.exit(f"{root}: invalid resolution counters for {row['path']}")
        lookups[row["language"]].update(stats)
    report, full, base = measure_both(repo, args, root)
    checks = layout(root, files)
    findings = []
    for diagnostic in report["diagnostics"]:
        rule, key = diagnostic["lint"], diagnostic["key"]
        if rule not in RULES:
            sys.exit(f"{root}: unexpected rule {rule}")
        record = {
            "language": group(diagnostic, files),
            "rule": rule,
            "key": key,
            "file": diagnostic.get("file"),
            "line": diagnostic.get("line"),
        }
        if rule in checks:
            if key not in checks[rule]:
                sys.exit(f"{root}: spurious or duplicate {rule} {key}")
            checks[rule].remove(key)
            record.update(label="correct", by="physical layout")
        else:
            reviewed = reviews.pop((repo["name"], rule, key), None)
            if "edges" in diagnostic:
                record["edges"] = diagnostic["edges"]
            record.update(assess(record, reviewed))
        findings.append(record)
    if any(checks.values()):
        sys.exit(f"{root}: missing layout findings {checks}")
    return {
        "name": repo["name"],
        "revision": repo["revision"],
        "holdout": repo["holdout"],
        "files": len(files),
        "tracked": len(available),
        "skipped": sorted(available - files.keys()),
        "lines": sum(row["lines"] for row in files.values()),
        "lookups": lookups,
        "full": full,
        "base_head": base,
        "existing": report["count"],
        "diagnostics": findings,
        "warnings": [w for w in warnings if not w.startswith("deslop: experimental ")],
    }


def scores(results):
    counts = defaultdict(Counter)
    edges = defaultdict(Counter)
    for result in results:
        for row in result["diagnostics"]:
            key = row["language"], row["rule"]
            counts[key][row["label"]] += 1
            edges[key].update({k: row.get(k, 0) for k in COUNTS})
    for language in sorted(set(EXTENSIONS) | {lang for lang, _ in counts}):
        for rule in RULES:
            cases = counts[language, rule]
            n = cases.total()
            yield {
                "language": language,
                "rule": rule,
                "findings": n,
                "correct": cases["correct"],
                "incorrect": cases["incorrect"],
                "uncertain": cases["uncertain"],
                **{k: edges[language, rule][k] for k in COUNTS},
                "lower_95": round(wilson(cases["correct"], n), 4) if n else None,
            }


def main():
    config = tomllib.loads((HERE / "languages.toml").read_text())
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["fetch", "check"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("tool", type=Path, nargs="?")
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument(
        "--development",
        action="store_true",
        help="leave holdout repositories untouched",
    )
    parser.add_argument(
        "--scale",
        action="store_true",
        help="run the large Rust regression separately from the precision scorecard",
    )
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    repos = [
        r for r in config["repository"] if not args.development or not r["holdout"]
    ]
    if args.scale:
        repos = [config["scale"]]
    if args.action == "fetch":
        with ThreadPoolExecutor(3) as pool:
            list(pool.map(lambda repo: fetch(repo, args.directory), repos))
        return
    if not args.tool or args.rounds < 1:
        parser.error("check requires an executable and at least one round")
    args.tool = args.tool.resolve(strict=True)
    if args.scale:
        result = check_scale(config["scale"], args)
        if args.output:
            args.output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
        return
    names = {repo["name"] for repo in repos}
    all_reviews = load_reviews(HERE / "labels/experimental.jsonl", config["repository"])
    reviews = {k: entry for k, entry in all_reviews.items() if k[0] in names}
    results = []
    for repo in repos:
        result = check(repo, args, reviews)
        results.append(result)
        print(
            f"{result['name']}: {result['files']}/{result['tracked']} files, "
            f"{len(result['diagnostics'])} findings, {result['full']['median_s']}s full, "
            f"{result['base_head']['median_s']}s compared",
            flush=True,
        )
    if reviews:
        sys.exit(f"stale reviews: {list(reviews)}")
    summary = list(scores(results))
    for row in summary:
        print(
            f"{row['language']} {row['rule']}: {row['correct']}/{row['findings']} confirmed, "
            f"{row['incorrect']} incorrect, {row['uncertain']} uncertain, 95% lower bound {row['lower_95']}"
        )
    if args.output:
        args.output.write_text(
            json.dumps(
                {"projects": results, "scores": summary}, indent=2, sort_keys=True
            )
            + "\n"
        )


if __name__ == "__main__":
    main()
