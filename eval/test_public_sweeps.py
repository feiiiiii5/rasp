import json
import tempfile
import unittest
from pathlib import Path

import public_sweeps as sweeps

COMMIT = "0123456789abcdef0123456789abcdef01234567"


def python_row(repo="a/b", **more):
    return {
        "repo": repo,
        "commit": COMMIT,
        "files": 10,
        "seconds": {
            "check": 0.1,
            "fmt_check": 0.2,
            "lint": 0.3,
            "spell": 0.4,
            "fmt": 0.5,
            "ref_typos": 0.2,
            "ref_vulture": 1.0,
        },
        "killed": [],
        "causes": {},
        "outcome": "clean",
        **more,
    }


def infra_row(**more):
    return {
        "repo": "a/b",
        "commit": COMMIT,
        "files": 10,
        "seconds": {"lint": 1.0, "fmt": 1.0, "fmt (second run)": 9.0},
        "reference_seconds": {"typos": 1.0},
        "rewritten": 3,
        "changed_on_second_run": 2,
        "could_not_format": 1,
        "stopped": [],
        "outcome": "problems",
        **more,
    }


def jvm_row(outcome, **more):
    return {
        "repo": "a/b",
        "commit": COMMIT,
        "files": 10,
        "seconds": {"lint": 600.0, "fmt": 2.0},
        "reference_seconds": {},
        "fmt": {"rewritten": 4, "failed": 1, "second_run_changed": 5},
        "outcome": outcome,
        **more,
    }


class Commands(unittest.TestCase):
    def test_every_spelling_names_one_command(self):
        expected = {
            "fmt --check (after fmt): timeout": "fmt",
            "fmt --check: timeout": "fmt --check",
            "fmt (second run): timeout": "fmt",
            "fmt-check timed out": "fmt --check",
            "fmt2 timed out": "fmt",
            "fmt1 timed out": "fmt",
            "fmt_check": "fmt --check",
            "memory limit: lint": "lint",
            "check: signal 9": "check",
        }
        for text, command in expected.items():
            self.assertEqual(sweeps.command_of(text), command, text)

    def test_an_unknown_command_is_an_error_and_not_dropped(self):
        with self.assertRaises(ValueError):
            sweeps.command_of("teleport: timeout")


class Stops(unittest.TestCase):
    def test_high_memory_is_a_note_and_not_a_stop(self):
        self.assertEqual(sweeps.stops(["high memory: lint"]), (set(), set()))
        self.assertEqual(sweeps.stops(["memory limit: lint"]), ({"lint"}, set()))

    def test_a_signal_is_a_crash(self):
        self.assertEqual(sweeps.stops(["fmt1 exited -6"]), (set(), {"fmt"}))

    def test_a_stopped_fmt_leaves_no_result_behind(self):
        row = sweeps.normalized("infra", infra_row(stopped=["fmt: timeout"]))
        for key in sweeps.AFTER_FMT:
            self.assertIsNone(row[key], key)

    def test_a_stopped_lint_keeps_the_result_of_fmt(self):
        row = sweeps.normalized("infra", infra_row(stopped=["lint: timeout"]))
        self.assertEqual((row["refused"], row["second"]), (1, 2))

    def test_the_time_of_a_stopped_command_is_not_a_time(self):
        rows = [jvm_row(["timeout: lint"])]
        self.assertEqual(sweeps.summarize("jvm", rows, None)["limit"], 1)
        part = sweeps.part("jvm", rows)
        cells = dict(zip(part["columns"], part["rows"][0], strict=True))
        self.assertEqual((cells["lint"], cells["stopped"]), (None, "lint"))

    def test_a_crash_that_a_sweep_names_only_as_a_cause_counts(self):
        for sweep, cause, left in (
            ("cfamily", "crash-per-file", {"c_files": 10, "c_files_formatted": 7}),
            ("python", "sql-crash", {}),
        ):
            row = python_row(causes={cause: 1}, outcome="problems", **left)
            self.assertEqual(sweeps.summarize(sweep, [row], None)["crash"], 1)
            self.assertIsNone(sweeps.normalized(sweep, row)["second"])

    def test_files_that_were_not_formatted_are_not_counted(self):
        row = python_row(c_files=10, c_files_formatted=7)
        self.assertEqual(sweeps.normalized("cfamily", row)["files"], 7)


class Rows(unittest.TestCase):
    def test_what_a_sweep_did_not_record_is_not_zero(self):
        row = sweeps.normalized("python", python_row())
        self.assertIsNone(row["refused"])
        self.assertEqual(row["second"], 0)
        summary = sweeps.summarize("python", [python_row()], None)
        self.assertIsNone(summary["refused"])
        self.assertEqual(summary["second"], {"recorded": 1, "repos": 0, "files": 0})

    def test_jvm_counts_come_from_the_outcome(self):
        row = sweeps.normalized(
            "jvm", jvm_row(["java or kotlin differs from reference: 63"])
        )
        self.assertEqual((row["differ"], row["refused"], row["clean"]), (63, 1, False))

    def test_only_the_last_round_of_a_repository_counts(self):
        rows = [
            {"repo": "a/b", "round": 2, "commit": "2"},
            {"repo": "a/b", "round": 1, "commit": "1"},
        ]
        self.assertEqual([row["commit"] for row in sweeps.latest(rows)], ["2"])

    def test_a_repository_that_was_not_read_is_named(self):
        row = {"repo": "a/b", "commit": None, "kind": "css", "outcome": "error"}
        summary = sweeps.summarize("docs-css", [row], None)
        self.assertEqual((summary["repos"], summary["unread"]), (0, ["a/b"]))


class Output(unittest.TestCase):
    def test_parts_hold_every_repository_once(self):
        rows = [python_row("b/b"), python_row("A/a")]
        part = sweeps.part("python", rows)
        self.assertEqual([row[0] for row in part["rows"]], ["A/a", "b/b"])
        self.assertTrue(all(len(row) == len(part["columns"]) for row in part["rows"]))

    def test_the_file_on_disk_is_the_part(self):
        part = sweeps.part("python", [python_row("é/b")])
        with tempfile.TemporaryDirectory() as folder:
            before = sweeps.PARTS, sweeps.SUMMARY
            sweeps.PARTS = Path(folder) / "parts"
            sweeps.SUMMARY = Path(folder) / "summary.json"
            try:
                sweeps.write({"rows": 1}, {"python": part})
                text = (sweeps.PARTS / "python.json").read_text()
            finally:
                sweeps.PARTS, sweeps.SUMMARY = before
        self.assertEqual(json.loads(text), part)

    def test_the_published_files_agree_with_each_other(self):
        summary = json.loads(sweeps.SUMMARY.read_text())
        self.assertEqual([row["sweep"] for row in summary["sweeps"]], [*sweeps.SWEEPS])
        names = set()
        for row in summary["sweeps"]:
            part = json.loads((sweeps.PARTS / f"{row['sweep']}.json").read_text())
            self.assertEqual(part["columns"], sweeps.COLUMNS)
            self.assertEqual(len(part["rows"]), row["repos"])
            clean = part["columns"].index("clean")
            self.assertEqual(sum(cells[clean] for cells in part["rows"]), row["clean"])
            names.update(cells[0].lower() for cells in part["rows"])
        self.assertEqual(len(names), summary["repos"])


if __name__ == "__main__":
    unittest.main()
