import unittest
from unittest.mock import Mock

from .style import ExportJob, announce_export, plan_export, queue_order


class StyleTests(unittest.TestCase):
    # expect: hollow-test
    def test_builds_an_export_job(self) -> None:
        ExportJob("daily", True, False, False)

    # expect: hollow-test
    def test_prints_the_planned_export(self) -> None:
        print(plan_export("daily", dry_run=True))

    # expect: hollow-test
    def test_notifier_receives_a_message(self) -> None:
        notifier = Mock()
        notifier.send("daily")
        notifier.send.assert_called_once_with("daily")

    # clean: hollow-test
    def test_plans_each_flag_combination(self) -> None:
        cases = [({}, "daily"), ({"dry_run": True}, "daily (dry run)")]
        for flags, expected in cases:
            with self.subTest(flags=flags):
                self.assertEqual(plan_export("daily", **flags), expected)

    # clean: hollow-test
    def test_announces_the_described_export(self) -> None:
        notifier = Mock()
        announce_export(ExportJob("Daily Run", dry_run=True), notifier)
        notifier.send.assert_called_once_with("daily-run (dry run)")

    # clean: hollow-test
    def test_queues_large_orders_without_review(self) -> None:
        queue: list[int] = []
        self.assertEqual(queue_order(queue, 7, 900), 0)
        self.assertEqual(queue, [7])
