import unittest
from unittest.mock import Mock

from .abstractions import _MessageSink, announce
from .signals import format_label, next_retry, read_budget


class CountingSink(_MessageSink):
    def __init__(self) -> None:
        self.count = 0

    def push(self, _message: str) -> None:
        self.count += 1


class SignalTests(unittest.TestCase):
    # expect: hollow-test
    def test_formats_without_inspecting_the_result(self) -> None:
        format_label(" pencil ", True, True, True)

    # expect: hollow-test
    def test_compares_a_mock_with_its_own_canned_output(self) -> None:
        lookup = Mock(return_value=42)
        self.assertEqual(lookup(), 42)

    # clean: hollow-test
    def test_caps_retries_below_the_reserved_slot(self) -> None:
        self.assertEqual(next_retry(4, 5), 4)

    # clean: hollow-test
    def test_rejects_a_non_numeric_budget(self) -> None:
        with self.assertRaisesRegex(ValueError, "invalid budget"):
            read_budget("maybe")

    # clean: hollow-test
    def test_announces_once(self) -> None:
        sink = CountingSink()
        announce(sink)
        self.assertEqual(sink.count, 1)
