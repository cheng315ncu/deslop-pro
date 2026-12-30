#!/usr/bin/env python3
"""Replay one existing and one new cycle for each opt-in frontend using a shipped binary."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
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


def replay(binary, language, change, line, file_count):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "example"
        shutil.copytree(FIXTURES / language, root)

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

        def scan(status, *flags):
            # Git alone needs PATH. All other scans must work with no host toolchain.
            env = dict(os.environ)
            if "--base" not in flags:
                env["PATH"] = ""
            run = subprocess.run(
                [binary, "--lang", language, "--json", *flags],
                cwd=root,
                env=env,
                check=False,
                text=True,
                capture_output=True,
                timeout=30,
            )
            require(
                run.returncode == status,
                f"{language} {flags} exited {run.returncode}, expected {status}\n{run.stderr}\n{run.stdout}",
            )
            return json.loads(run.stdout)

        git("init", "--quiet", "-b", "main")
        git("add", "-A")
        git("commit", "--quiet", "-m", "base")
        files = scan(0, "--list-files")
        require(
            files["count"] == len(files["files"]) == file_count,
            f"{language} inventory {files}",
        )
        require(
            all(f["language"] == language for f in files["files"]),
            f"{language} ownership",
        )
        require(scan(1)["count"] == 1, f"{language} expected an existing cycle")
        require(
            scan(0, "--base", "main")["count"] == 0,
            f"{language} existing cycle resurfaced",
        )

        source = root / change
        before = source.read_text(encoding="utf-8")
        require(before.count(" 1") == 1, f"{language} missing edit site")
        source.write_text(before.replace(" 1", " draw(depth - 1)", 1), encoding="utf-8")
        full = scan(1)
        require(full["count"] == 2, f"{language} expected two full-scan cycles")
        require(
            all(
                d["lint"] == "module-cycle" and len(d["edges"]) == 2
                for d in full["diagnostics"]
            ),
            f"{language} expected two two-way cycles",
        )
        delta = scan(1, "--base", "main", "--rule", "module-cycle")
        require(delta["count"] == 1, f"{language} introduced cycle {delta}")
        report = delta["diagnostics"][0]
        require(
            (report["file"], report["line"]) == (change, line),
            f"{language} incorrect call site {report}",
        )
        source.write_text(before, encoding="utf-8")
        require(scan(0, "--base", "main")["count"] == 0, f"{language} reverted change")
        print(
            f"{language}: {file_count} files, 1 existing cycle, 1 new at {change}:{line}, 0 new after revert"
        )


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(f"usage: {sys.argv[0]} path/to/deslop")
    for name, case in CASES.items():
        replay(Path(sys.argv[1]).resolve(strict=True), name, *case)
