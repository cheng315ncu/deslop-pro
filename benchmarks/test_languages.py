"""Offline checks for the experimental language scorecard."""

import json
import tempfile
import tomllib
import unittest
from pathlib import Path

from languages import HERE, group, layout, scale_inventory, scores, validate_delta
from reviews import assess, evidence, load_reviews
from scorecard import wilson


def vote(reader, label):
    return {
        "by": reader,
        "label": label,
        "reason": "checked both edges",
        "confirmed_edges": 2 if label == "correct" else 0,
        "incorrect_edges": 2 if label == "incorrect" else 0,
        "uncertain_edges": 2 if label == "uncertain" else 0,
    }


class ReviewTests(unittest.TestCase):
    def setUp(self):
        self.finding = {
            "language": "c",
            "rule": "module-cycle",
            "file": "a/x.c",
            "line": 2,
            "key": "a,b",
            "edges": [
                {"from": "a", "to": "b", "items": ["f", "g"]},
                {"from": "b", "to": "a", "items": ["x"]},
            ],
        }
        self.repo = {"name": "example", "revision": "abc"}
        self.entry = {
            "repository": "example",
            "revision": "abc",
            "rule": "module-cycle",
            "key": "a,b",
            "evidence": evidence(self.finding),
            "reviews": [vote("one", "correct")],
        }

    def test_disagreement_and_no_review_preserve_denominators(self):
        self.entry["reviews"].append(vote("two", "incorrect"))
        for entry in (self.entry, None):
            review = assess(self.finding, entry)
            self.assertEqual(
                (review["label"], review["uncertain_edges"]), ("uncertain", 2)
            )
            self.assertEqual(review["confirmed_edges"], 0)

    def test_double_review_does_not_double_count_edges(self):
        self.entry["reviews"].append(vote("two", "correct"))
        self.finding["edges"].reverse()
        self.assertEqual(assess(self.finding, self.entry)["confirmed_edges"], 2)

    def test_changed_edges_and_miscounted_votes_fail(self):
        self.finding["edges"][0]["items"].append("added")
        with self.assertRaisesRegex(ValueError, "changed review"):
            assess(self.finding, self.entry)
        self.entry["evidence"] = evidence(self.finding)
        self.entry["reviews"][0]["confirmed_edges"] = 1
        with self.assertRaisesRegex(ValueError, "edge count"):
            assess(self.finding, self.entry)

    def test_invalid_pins_duplicate_sites_and_bad_votes_fail(self):
        invalid = [
            [self.entry, self.entry],
            [dict(self.entry, revision="def")],
            [dict(self.entry, reviews=[])],
            [dict(self.entry, reviews=[vote("one", "correct")] * 2)],
            [dict(self.entry, reviews=[vote("one", "other")])],
        ]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "labels.jsonl"
            for entries in invalid:
                path.write_text("\n".join(map(json.dumps, entries)))
                with self.assertRaises(ValueError):
                    load_reviews(path, [self.repo])

    def test_committed_reviews_are_well_formed_and_pinned(self):
        repos = tomllib.loads((HERE / "languages.toml").read_text())["repository"]
        self.assertEqual(len(repos), len({r["name"] for r in repos}))
        for repo in repos:
            self.assertRegex(repo["revision"], r"^[a-f0-9]{40}$")
        self.assertTrue(load_reviews(HERE / "labels/experimental.jsonl", repos))


class ScoreTests(unittest.TestCase):
    def test_scale_requires_the_original_reproducer_and_a_large_checkout(self):
        repo = {"name": "large", "required_file": "diff.rs", "minimum_lines": 10}
        self.assertEqual(scale_inventory(repo, {"diff.rs": {"lines": 10}}), 10)
        for files in ({"diff.rs": {"lines": 9}}, {"other.rs": {"lines": 10}}):
            with self.assertRaises(SystemExit):
                scale_inventory(repo, files)

    def test_unknowns_count_against_the_lower_bound(self):
        cases = [
            {"language": "cpp", "rule": "module-cycle", "label": label}
            for label in ["correct", "uncertain", "incorrect"]
        ]
        rows = {(r["language"], r["rule"]): r for r in scores([{"diagnostics": cases}])}
        row = rows["cpp", "module-cycle"]
        self.assertEqual(row["findings"], 3)
        self.assertAlmostEqual(row["lower_95"], wilson(1, 3), places=4)
        self.assertIsNone(rows["c", "module-cycle"]["lower_95"])
        self.assertEqual(wilson(0, 1), 0)

    def test_mixed_directory_is_not_attributed_to_one_language(self):
        files = {"a/b.c": {"language": "c"}, "a/b.hpp": {"language": "cpp"}}
        self.assertEqual(group({"lint": "wide-directory", "key": "a/"}, files), "mixed")

    def test_physical_file_and_directory_thresholds(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            files = {}
            for i in range(16):
                name = f"{i}.kt"
                (root / name).write_bytes(b"\n" * 2000 + (b"x" if i == 15 else b""))
                files[name] = {"lines": 2000 + int(i == 15)}
                if i == 14:
                    self.assertFalse(any(layout(root, files).values()))
            self.assertEqual(
                layout(root, files), {"long-file": {"15.kt"}, "wide-directory": {"./"}}
            )
            files["15.kt"]["lines"] = 2000
            with self.assertRaises(SystemExit):
                layout(root, files)

    def test_unchanged_head_cannot_lose_or_replace_a_finding(self):
        finding = {"lint": "module-cycle", "key": "a,b"}
        repo = {"name": "example", "revision": "abc"}
        report = {"count": 1, "diagnostics": [finding]}
        comparison = {
            "commit": "abc",
            "existing": [finding],
            "resolved": [],
            "excepted": [],
            "new_exceptions": [],
        }
        delta = {"count": 0, "diagnostics": [], "comparison": comparison}
        validate_delta(repo, report, delta)
        for change in (
            {"existing": []},
            {"existing": [dict(finding, key="b,c")]},
            {"resolved": [finding]},
            {"commit": "def"},
        ):
            with self.assertRaises(SystemExit):
                validate_delta(
                    repo, report, dict(delta, comparison={**comparison, **change})
                )


if __name__ == "__main__":
    unittest.main()
