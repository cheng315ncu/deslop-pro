#!/usr/bin/env python3
"""Replay one existing and one new cycle for each opt-in frontend using a shipped binary."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures" / "languages"
CASES = {
    "kotlin": ("src/main/kotlin/theme/Api.kt", 4, 4),
    "cpp": ("theme/api.cpp", 4, 8),
    "c": ("theme/api.c", 4, 8),
    "dart": ("lib/theme.dart", 3, 4),
}


def require(ok, description):
    if not ok:
        raise SystemExit(f"language replay failed: {description}")


def replay(binary, languages):
    language = ",".join(languages)
    count = len(languages)
    owner_counts = {lang: CASES[lang][2] for lang in languages}
    edits = {
        (f"{lang}/{path}" if count > 1 else path): line
        for lang, (path, line, _) in CASES.items()
        if lang in languages
    }
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "example"
        shutil.copytree(FIXTURES if count > 1 else FIXTURES / language, root)

        def git(*args):
            subprocess.run(
                [
                    "git",
                    "-c",
                    "user.name=Replay",
                    "-c",
                    "user.email=replay@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                    *args,
                ],
                cwd=root,
                check=True,
                stdout=subprocess.DEVNULL,
            )

        def scan(status, *flags, selected=language):
            # Git alone needs PATH. All other scans must work with no host toolchain.
            env = dict(os.environ)
            if "--base" not in flags:
                env["PATH"] = ""
            output = (
                [] if "--update-allow" in flags or "--sarif" in flags else ["--json"]
            )
            run = subprocess.run(
                [binary, "--lang", selected, *output, *flags],
                cwd=root,
                env=env,
                check=False,
                text=True,
                capture_output=True,
                timeout=30,
            )
            require(
                run.returncode == status,
                f"{selected} {flags} exited {run.returncode}, expected {status}\n{run.stderr}\n{run.stdout}",
            )
            if "--update-allow" not in flags:
                return json.loads(run.stdout)
            return None

        git("init", "--quiet", "-b", "main")
        git("add", "-A")
        git("commit", "--quiet", "-m", "base")
        files = scan(0, "--list-files")
        require(
            files["count"]
            == len(files["files"])
            == len({f["path"] for f in files["files"]})
            and Counter(f["language"] for f in files["files"]) == owner_counts,
            f"{language} inventory {files}",
        )
        original = scan(1)
        require(original["count"] == count, f"{language} baseline cycles")
        require(
            scan(0, "--base", "main")["count"] == 0,
            f"{language} existing cycle resurfaced",
        )

        if count > 1:
            scan(0, "--update-allow", ".allow")
            baseline = (root / ".allow").read_bytes()
            for lang in languages:
                scan(0, "--update-allow", ".allow", selected=lang)
                require(
                    (root / ".allow").read_bytes() == baseline,
                    f"{lang} changed shared exceptions",
                )

        for change in edits:
            source = root / change
            before = source.read_text(encoding="utf-8")
            require(before.count(" 1") == 1, f"{change} missing edit site")
            source.write_text(
                before.replace(" 1", " draw(depth - 1)", 1), encoding="utf-8"
            )
        full = scan(1)
        require(
            full["count"] == len(full["diagnostics"]) == 2 * count
            and all(
                d["lint"] == "module-cycle" and len(d["edges"]) == 2
                for d in full["diagnostics"]
            ),
            f"{language} expected {2 * count} two-way cycles",
        )
        delta = scan(1, "--base", "main", "--rule", "module-cycle")
        require(
            delta["count"] == len(delta["diagnostics"]) == count
            and {d["file"]: d["line"] for d in delta["diagnostics"]} == edits,
            f"{language} new cycle sites {delta}",
        )
        if count > 1:
            verify_mixed(scan, original, full, delta, edits)

        git("restore", ".")
        require(scan(0, "--base", "main")["count"] == 0, f"{language} reverted change")
        sites = ", ".join(f"{path}:{line}" for path, line in edits.items())
        print(
            f"{language}: {files['count']} files, {count} existing, {count} new at {sites}, 0 new after revert"
        )


def verify_mixed(scan, original, full, delta, edits):
    def keys(report):
        return {(d["lint"], d["key"]) for d in report["diagnostics"]}

    allowed = scan(1, "--allow", ".allow")
    require(
        allowed["count"] == len(edits)
        and keys(allowed) == keys(delta) == keys(full) - keys(original),
        "mixed allow entries disagree with the revision comparison",
    )
    results = scan(1, "--base", "main", "--sarif")["runs"][0]["results"]
    sites = [r["locations"][0]["physicalLocation"] for r in results]
    require(
        len(sites) == len(edits)
        and {s["artifactLocation"]["uri"]: s["region"]["startLine"] for s in sites}
        == edits,
        "mixed SARIF and JSON locations disagree",
    )


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(f"usage: {sys.argv[0]} path/to/deslop")
    executable = Path(sys.argv[1]).resolve(strict=True)
    for name in CASES:
        replay(executable, [name])
    replay(executable, list(CASES))
