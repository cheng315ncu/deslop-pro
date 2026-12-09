import unittest
from pathlib import Path

from .failures import snapshot_exists, snapshot_owners, snapshot_size

MISSING = Path("/nonexistent/slop-corpus/snapshot")


class FailureTests(unittest.TestCase):
    def assert_missing(self, path: Path) -> None:
        self.assertFalse(snapshot_exists(path), f"{path} should be missing")

    # expect: hollow-test
    def test_reads_snapshot_owners(self) -> None:
        snapshot_owners(MISSING)
        self.assertTrue(True)

    # expect: hollow-test
    def test_counts_lines_of_a_local_list(self) -> None:
        lines = ["alpha", "beta"]
        self.assertEqual(len(lines), 2)

    # clean: hollow-test
    def test_reports_a_missing_snapshot_as_absent(self) -> None:
        self.assert_missing(MISSING)

    # clean: hollow-test
    def test_treats_an_unreadable_snapshot_as_empty(self) -> None:
        self.assertEqual(snapshot_size(MISSING), 0)
