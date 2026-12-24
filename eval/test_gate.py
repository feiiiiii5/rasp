import collections
import unittest

import gate

LOST = {"class": "lost finding", "command": "lint", "rule": "F401", "detail": "1 lost"}
PANIC = {"class": "panic", "command": "fmt", "detail": "panicked"}


def result(name, *failures):
    return {"name": name, "failures": list(failures)}


class LostFindingsTest(unittest.TestCase):
    def test_a_finding_the_new_build_misses_is_lost(self):
        before = collections.Counter(
            {("F401", "a.py", 1): 1, ("F401", "b.py", 4): 2, ("E501", "a.py", 9): 1}
        )
        after = collections.Counter({("F401", "b.py", 4): 1, ("E501", "a.py", 9): 1})
        self.assertEqual(
            gate.lost_findings(before, after),
            {"F401": {"count": 2, "examples": ["a.py:1", "b.py:4"]}},
        )

    def test_an_added_finding_is_not_lost(self):
        self.assertEqual(
            gate.lost_findings(
                collections.Counter(), collections.Counter({("F401", "a.py", 1): 1})
            ),
            {},
        )

    def test_a_report_without_diagnostics_is_unreadable(self):
        self.assertIsNone(gate.findings(None))
        self.assertIsNone(gate.findings({"summary": {}}))


class JudgeTest(unittest.TestCase):
    def test_a_new_failure_fails_and_a_known_one_does_not(self):
        known = [
            {
                "repo": "a/a",
                "class": "lost finding",
                "command": "lint",
                "rule": "F401",
                "issue": 7,
            }
        ]
        verdict = gate.judge([result("a/a", LOST, PANIC)], known, ["a/a"])
        self.assertEqual([row["class"] for row in verdict["new"]], ["panic"])
        self.assertEqual([row["issue"] for row in verdict["known"]], [7])
        self.assertEqual(verdict["gone"], [])

    def test_a_known_failure_covers_one_repo_command_and_rule(self):
        known = [
            {
                "repo": "a/a",
                "class": "lost finding",
                "command": "lint",
                "rule": "E501",
                "issue": 7,
            },
            {"repo": "b/b", "class": "panic", "command": "fmt", "issue": 8},
        ]
        verdict = gate.judge([result("a/a", LOST, PANIC)], known, ["a/a"])
        self.assertEqual(len(verdict["new"]), 2)
        self.assertEqual([entry["issue"] for entry in verdict["gone"]], [7])

    def test_a_known_failure_without_a_repo_covers_every_repo(self):
        known = [
            {
                "class": "lost finding",
                "command": "lint",
                "rule": "F401",
                "issue": 7,
            }
        ]
        verdict = gate.judge(
            [result("a/a", LOST), result("b/b", LOST, PANIC)], known, ["a/a", "b/b"]
        )
        self.assertEqual([row["class"] for row in verdict["new"]], ["panic"])
        self.assertEqual([row["repo"] for row in verdict["known"]], ["a/a", "b/b"])

    def test_a_repo_without_a_result_fails(self):
        verdict = gate.judge([result("a/a")], [], ["a/a", "b/b"])
        self.assertEqual(
            [(row["repo"], row["class"]) for row in verdict["new"]],
            [("b/b", "no result")],
        )

    def test_the_report_names_the_repo_rule_and_issue(self):
        text = gate.markdown(
            {
                "repos": 2,
                "new": [{"repo": "a/a", **LOST}],
                "known": [{"repo": "b/b", **PANIC, "issue": 8}],
                "gone": [],
            }
        )
        self.assertIn("| a/a | lost finding | `lint` | F401 1 lost |", text)
        self.assertIn("| b/b: panic | `fmt` | #8 |", text)


class ManifestTest(unittest.TestCase):
    def test_shards_cover_every_repo_once(self):
        repos, _ = gate.load()
        names = [repo["name"] for n in range(1, 5) for repo in gate.shard(repos, n, 4)]
        self.assertEqual(sorted(names), sorted(repo["name"] for repo in repos))
        self.assertEqual(len(set(names)), len(names))

    def test_every_repo_is_pinned_and_every_known_failure_has_an_issue(self):
        repos, known = gate.load()
        for repo in repos:
            self.assertRegex(repo["commit"], r"^[0-9a-f]{40}$")
            self.assertEqual(repo["url"], f"https://github.com/{repo['name']}")
        names = {repo["name"] for repo in repos}
        for entry in known:
            self.assertIn(entry.get("repo"), {None, *names})
            self.assertIsInstance(entry["issue"], int)


if __name__ == "__main__":
    unittest.main()


class RunTest(unittest.TestCase):
    def test_a_repo_that_breaks_the_gate_is_a_failure_and_the_shard_goes_on(self):
        import json
        import subprocess
        import tempfile
        from pathlib import Path
        from types import SimpleNamespace
        from unittest import mock

        repos = [
            {"name": "a/broken", "url": "u", "commit": "1"},
            {"name": "b/fine", "url": "u", "commit": "2"},
        ]

        def check(repo, baseline):
            if repo["name"] == "a/broken":
                raise subprocess.TimeoutExpired(["rasp", "lint"], 600)
            return []

        with tempfile.TemporaryDirectory() as out:
            args = SimpleNamespace(
                manifest="any.toml", shard="1/1", only=None, out=out, baseline="old"
            )
            with (
                mock.patch.object(gate, "load", return_value=(repos, [])) as load,
                mock.patch.object(gate, "check", side_effect=check),
            ):
                gate.cmd_run(args)
            load.assert_called_once_with(Path("any.toml"))
            broken = json.loads(
                (Path(out) / f"{gate.run.slug('a/broken')}.json").read_text()
            )
            fine = json.loads(
                (Path(out) / f"{gate.run.slug('b/fine')}.json").read_text()
            )
        self.assertEqual(
            [failure["class"] for failure in broken["failures"]], ["gate error"]
        )
        self.assertIn("TimeoutExpired", broken["failures"][0]["detail"])
        self.assertEqual(fine["failures"], [])

    def test_the_wide_manifest_has_every_repo_pinned(self):
        from pathlib import Path

        repos, known = gate.load(Path(gate.__file__).with_name("repos.toml"))
        self.assertGreater(len(repos), 500)
        self.assertEqual(known, [])
        self.assertTrue(all(len(repo["commit"]) == 40 for repo in repos))
        self.assertEqual(len({repo["name"] for repo in repos}), len(repos))
