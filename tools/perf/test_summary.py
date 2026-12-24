"""Tests for summary.py: python -m unittest tools/perf/test_summary.py"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import summary  # noqa: E402


def write(data, month, rows):
    logs = os.path.join(data, "cache", "logs")
    os.makedirs(logs, exist_ok=True)
    with open(os.path.join(logs, f"perf-{month}.jsonl"), "a", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")


class Summary(unittest.TestCase):
    def test_groups_by_what_screen_and_source_over_every_month(self):
        with tempfile.TemporaryDirectory() as data:
            write(data, "2026-11", [
                {"at": "2026-11-26T10:00:00.000+08:00", "what": "preview", "ms": 30, "source": "library"},
                {"at": "2026-11-26T10:00:01.000+08:00", "what": "preview", "ms": 50, "source": "library"},
                {"at": "2026-11-26T10:00:02.000+08:00", "what": "preview", "ms": 2, "source": "memory"},
            ])
            write(data, "2026-12", [
                {"at": "2026-12-01T09:00:00.000+08:00", "what": "screen", "ms": 400, "source": "catalog", "screen": "cull"},
                "not json",
            ])
            rows = summary.table(summary.load(data))
            self.assertEqual(rows, [
                ("preview", "", "library", 2, 40, 50),
                ("preview", "", "memory", 1, 2, 2),
                ("screen", "cull", "catalog", 1, 400, 400),
            ])

    def test_a_time_range_keeps_only_its_measures(self):
        with tempfile.TemporaryDirectory() as data:
            write(data, "2026-11", [
                {"at": "2026-11-26T09:59:59.000+08:00", "what": "raw", "ms": 900, "source": "library"},
                {"at": "2026-11-26T10:30:00.000+08:00", "what": "raw", "ms": 800, "source": "library"},
                {"at": "2026-11-26T12:00:00.000+08:00", "what": "raw", "ms": 700, "source": "library"},
            ])
            rows = summary.table(summary.load(data, since="2026-11-26T10:00", until="2026-11-26T11:00"))
            self.assertEqual(rows, [("raw", "", "library", 1, 800, 800)])

    def test_an_option_with_no_value_exits_2(self):
        with self.assertRaises(SystemExit) as e:
            summary.main(["somewhere", "--since"])
        self.assertEqual(e.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
