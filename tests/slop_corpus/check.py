"""Check a candidate against the slop corpus with standard-library Python."""

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys


EXISTING = frozenset({
    "module-cycle", "tangle", "field-leak", "shallow-module", "wide-directory", "long-file"
})
CANDIDATES = {
    "pass-through-chain", "thin-wrapper", "junk-drawer", "speculative-abstraction",
    "feature-envy", "swallowed-error", "silent-fallback", "tramp-data",
    "boolean-trap", "parrot-comment", "hollow-test", "structural-clone",
}
SOURCE = {".rs", ".go", ".py", ".js", ".ts"}
MARKER = re.compile(r"^\s*(?://|#)\s*(expect|clean):\s*([a-z-]+)((?:\s+\w+=[\w-]+)*)\s*$")
LOCATION = re.compile(r"(?<![\w/.-])([\w./-]+\.(?:rs|go|py|js|ts)):(\d+)\b")
FUNCTION = re.compile(r"\b(?:fn|func|def|function)\s+|\)\s*(?:[:{]|->)")
BRACE_TOKEN = re.compile(r'//[^\n]*|/\*[\s\S]*?\*/|"(?:\\.|[^"\\])*"|\x60[^\x60]*\x60|[{}]')


@dataclass(frozen=True)
class Marker:
    file: str
    line: int
    end: int
    positive: bool
    rule: str
    metadata: dict[str, str]


def declaration_end(lines, index, suffix):
    if suffix == ".py":
        indent = len(lines[index]) - len(lines[index].lstrip())
        for row in range(index + 1, len(lines)):
            line = lines[row]
            if line.strip() and not line.lstrip().startswith("#") and (
                len(line) - len(line.lstrip()) <= indent
            ):
                return row
        return len(lines)

    depth = 0
    opened = False
    tail = "\n".join(lines[index:])
    for token in BRACE_TOKEN.finditer(tail):
        if token.group() == "{":
            depth += 1
            opened = True
        elif token.group() == "}":
            depth -= 1
            if opened and depth == 0:
                return index + tail.count("\n", 0, token.start()) + 1
    return index + 1


def read_markers(root):
    for folder, subdirs, names in os.walk(root):
        subdirs[:] = sorted(name for name in subdirs if name not in {
            ".git", "node_modules", "target", "__pycache__"
        })
        for name in sorted(names):
            path = Path(folder, name)
            if path.suffix not in SOURCE:
                continue
            file = path.relative_to(root).as_posix()
            lines = path.read_text(encoding="utf-8").splitlines()
            for index, line in enumerate(lines):
                match = MARKER.fullmatch(line)
                if not match:
                    continue
                status, rule, raw_metadata = match.groups()
                target = index + 1
                while target < len(lines):
                    candidate = lines[target].lstrip()
                    if candidate.startswith("#["):
                        while target < len(lines) and "]" not in lines[target]:
                            target += 1
                    elif candidate and not (
                        MARKER.fullmatch(candidate) or candidate.startswith("@")
                    ):
                        break
                    target += 1
                if target >= len(lines):
                    raise ValueError(f"{file}:{index + 1} marker has no following anchor")
                end = target + 1
                if rule in {"swallowed-error", "silent-fallback"} and FUNCTION.search(lines[target]):
                    end = declaration_end(lines, target, path.suffix)
                metadata = dict(field.split("=", 1) for field in raw_metadata.split())
                if metadata.keys() - {"param", "arity", "group"}:
                    raise ValueError(f"{file}:{index + 1} unknown marker metadata")
                yield Marker(file, target + 1, end, status == "expect", rule, metadata)


def matches(marker, diagnostic, locations):
    if marker.rule != diagnostic["lint"]:
        return False
    description = " ".join([diagnostic["message"], *diagnostic.get("notes", [])])
    for field in ("param", "arity"):
        if field in marker.metadata and not re.search(
            rf"\b{field}={re.escape(marker.metadata[field])}(?![\w-])", description
        ):
            return False
    for file, line in locations:
        same_file = marker.file == file
        if marker.rule == "junk-drawer":
            if same_file or (
                file.endswith(".go") and marker.file.endswith(".go")
                and Path(file).parent == Path(marker.file).parent
            ):
                return True
        if same_file and marker.line <= line <= marker.end:
            return True
    return False


def check(markers, diagnostics, selected):
    failures = []
    unmarked = []
    by_rule = defaultdict(list)
    covered = set()
    groups = defaultdict(list)
    for index, diagnostic in enumerate(diagnostics):
        rule = diagnostic["lint"]
        if rule in EXISTING:
            failures.append(f"existing lint {rule} reported {diagnostic['key']}")
        if rule not in selected:
            continue
        locations = {(file, int(line)) for note in diagnostic.get("notes", [])
                     for file, line in LOCATION.findall(note)}
        if diagnostic.get("file") is not None and diagnostic.get("line") is not None:
            locations.add((diagnostic["file"], diagnostic["line"]))
        by_rule[rule].append((index, diagnostic, locations))

    missing_rules = selected - {marker.rule for marker in markers}
    failures.extend(f"no corpus markers for {rule}" for rule in sorted(missing_rules))
    for marker in markers:
        if marker.rule not in selected:
            continue
        matching = {
            index for index, diagnostic, locations in by_rule[marker.rule]
            if matches(marker, diagnostic, locations)
        }
        prefix = f"{marker.file}:{marker.line} {marker.rule}"
        if marker.positive:
            if not matching:
                failures.append(f"{prefix} expected a diagnostic")
            covered.update(matching)
            group = marker.metadata.get("group")
            # The corpus places the markers of each forwarding chain in one source file.
            if marker.rule == "pass-through-chain":
                group = marker.file
            if group:
                groups[marker.rule, group].append(matching)
        elif matching:
            failures.append(f"{prefix} expected a clean anchor")

    for (rule, group), anchors in sorted(groups.items()):
        if len(anchors) < 2 or not set.intersection(*anchors):
            failures.append(f"{rule} group {group} did not share a diagnostic")

    for entries in by_rule.values():
        for index, diagnostic, _ in entries:
            if index not in covered:
                unmarked.append(
                    f"unmarked {diagnostic['lint']} {diagnostic['key']} "
                    f"at {diagnostic.get('file')}:{diagnostic.get('line')}"
                )
    return failures, unmarked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--rule", action="append", help="limit to a rule (repeatable)")
    parser.add_argument("--strict", action="store_true", help="fail on unmarked findings")
    args = parser.parse_args()
    selected = set(args.rule or CANDIDATES)
    corpus = args.corpus.resolve()
    markers = list(read_markers(corpus))
    if not markers:
        parser.error(f"no markers found under {corpus}")
    result = subprocess.run(
        [str(args.binary.resolve()), "--json"], cwd=corpus,
        env={**os.environ, "PATH": ""}, capture_output=True, text=True, check=False,
    )
    if result.returncode not in {0, 1}:
        parser.exit(2, f"linter exited {result.returncode}\n{result.stderr}")
    try:
        report = json.loads(result.stdout)
        diagnostics = report["diagnostics"]
        if report["count"] != len(diagnostics) or report["ok"] != (result.returncode == 0):
            raise ValueError("linter status disagrees with its JSON diagnostics")
        failures, unmarked = check(markers, diagnostics, selected)
    except (ValueError, KeyError, TypeError) as error:
        parser.exit(2, f"invalid linter report: {error}\n")
    counts = Counter(marker.rule for marker in markers if marker.rule in selected)
    findings = Counter(diagnostic["lint"] for diagnostic in diagnostics)
    for rule in sorted(selected):
        print(f"{rule}: {counts[rule]} markers, {findings[rule]} diagnostics")
    for finding in [*failures, *unmarked]:
        print(finding, file=sys.stderr)
    print(f"{sum(counts.values())} markers, {len(failures)} mismatches and {len(unmarked)} unmarked findings")
    return bool(failures or (args.strict and unmarked))


if __name__ == "__main__":
    sys.exit(main())
