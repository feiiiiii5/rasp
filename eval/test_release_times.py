import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import release_times as times


def timed(seconds, code=0, **more):
    return {
        "s": seconds,
        "low": seconds,
        "high": seconds,
        "runs": 5,
        "exit": code,
        **more,
    }


class Choice(unittest.TestCase):
    def test_the_middle_repository_of_each_size_is_taken(self):
        rows = [{"repo": f"a/{n}", "files": n} for n in (9, 10, 20, 99, 100, 5000)]
        chosen = times.pick(rows, "files")
        self.assertEqual(chosen["small"][0]["files"], 20)
        self.assertEqual(chosen["medium"][0]["files"], 100)
        self.assertNotIn("large", chosen)

    def test_the_next_one_follows_in_the_same_order(self):
        rows = [{"repo": f"a/{n}", "files": n} for n in range(10, 15)]
        order = [row["files"] for row in times.pick(rows, "files")["small"]]
        self.assertEqual(order, [12, 13, 14, 11, 10])

    def test_the_order_of_the_rows_does_not_matter(self):
        rows = [{"repo": f"a/{n % 3}", "files": 10 + n % 5} for n in range(15)]
        self.assertEqual(times.pick(rows, "files"), times.pick(rows[::-1], "files"))

    def test_every_language_has_a_comparison(self):
        self.assertEqual(set(times.GROUPS), set(times.COMPARISONS))


class Clock(unittest.TestCase):
    def setUp(self):
        self.env = {"PATH": os.environ["PATH"]}

    def test_a_short_command_is_not_rounded_up(self):
        command = ["sleep", "0.07"]
        found = sorted(times.run_once(command, "/", self.env)[0] for _ in range(5))
        self.assertLess(found[0], 0.12)
        self.assertGreater(found[0], 0.07)

    def test_a_command_over_the_limit_is_not_a_time(self):
        before = times.LIMIT
        times.LIMIT = 0.2
        try:
            found = times.measure(["sleep", "5"], "/", self.env)
        finally:
            times.LIMIT = before
        self.assertEqual(found, {"over_s": 0.2})

    def test_a_later_run_over_the_limit_is_not_a_time(self):
        with tempfile.TemporaryDirectory() as box:
            mark = Path(box) / "mark"
            line = f"test -e {mark} && exec sleep 5; touch {mark}"
            before = times.LIMIT
            times.LIMIT = 0.3
            try:
                found = times.measure(["sh", "-c", line], "/", self.env)
            finally:
                times.LIMIT = before
        self.assertEqual(found, {"over_s": 0.3})

    def test_the_exit_code_and_last_line_are_kept(self):
        found = times.measure(["sh", "-c", "echo why; exit 3"], "/", self.env)
        self.assertEqual((found["exit"], found["said"], found["runs"]), (3, "why", 5))

    def test_the_first_run_is_cold_every_time(self):
        with tempfile.TemporaryDirectory() as home:
            folder = Path(home) / "clone"
            folder.mkdir()
            (folder / "a.txt").write_text("a")
            seen = Path(home) / "seen"
            line = f'test -e "$HOME/.cache" && echo warm >> {seen}; mkdir -p "$HOME/.cache"; echo x'
            before = times.HOME
            times.HOME = Path(home)
            (Path(home) / "tmp").mkdir()
            try:
                env = {**self.env, "HOME": home}
                times.modes("other", ["sh", "-c", line], folder, env, "a.txt")
            finally:
                times.HOME = before
            warm = seen.read_text().splitlines()
        self.assertEqual(len(warm), 11)

    def test_a_script_passes_every_name_as_it_is(self):
        names = ["a b.sh", "quote'.sh", "$HOME.sh", "é.sh", "-n.sh"]
        with tempfile.TemporaryDirectory() as box:
            command = times.script(["printf", "%s\\n"], names, Path(box))
            output = times.run_once(command, "/", self.env)[2]
        self.assertEqual(output.splitlines(), names)


class Reading(unittest.TestCase):
    def test_the_number_of_files_is_read_from_each_report(self):
        self.assertEqual(times.files_seen("Scanned 1,248 files in 388ms"), 1248)
        self.assertEqual(times.files_seen("Linted 1 file in 2ms"), 1)
        self.assertEqual(
            times.files_seen(
                "32 files would be reformatted, 6 files already formatted"
            ),
            38,
        )
        self.assertIsNone(times.files_seen("nothing"))

    def test_refused_files_are_counted_by_name(self):
        output = (
            "error: Failed to read a.ipynb: bad\n"
            "error: Failed to read a.ipynb: bad\n"
            "failed b.sh shfmt: bad\n"
            "139 files could not be formatted\n"
        )
        self.assertEqual(times.refused(output), {"a.ipynb", "b.sh"})

    def test_generated_and_vendored_files_are_left_out(self):
        for name in ("vendor/a.js", "a/dist/b.js", "a.min.js", "node_modules/a.js"):
            self.assertTrue(times.SKIPPED.search(name), name)
        for name in ("src/a.js", "distance/a.js", "src/builder.js"):
            self.assertFalse(times.SKIPPED.search(name), name)


class LeftOut(unittest.TestCase):
    def comparison(self, rasp, other):
        return {"tool": "prettier", "rasp": {"first": rasp}, "other": {"first": other}}

    def test_findings_are_no_reason(self):
        found = self.comparison(
            timed(1, 1), timed(2, 2, said="3 files need formatting")
        )
        self.assertIsNone(times.reason(found))

    def test_a_tool_that_did_not_start_is_no_comparison(self):
        setup = "[error] Cannot find package 'x' imported from y"
        found = self.comparison(timed(1), timed(0.1, 1, setup=setup))
        self.assertEqual(
            times.reason(found), "prettier needs the project's own package x"
        )
        setup = "cannot load such file -- rubocop-x"
        broken = timed(0.1, 2, setup=setup)
        self.assertEqual(
            times.reason(self.comparison(broken, broken)),
            "prettier needs the project's own package rubocop-x",
        )
        said = f"Failed to parse {times.HOME}/clones/a/.config"
        found = self.comparison(timed(1), timed(0.1, 1, setup=said))
        self.assertNotIn(str(times.HOME), times.reason(found))

    def test_a_tool_that_stops_with_the_code_for_findings_is_seen(self):
        for text, broken in (
            ("[error] Cannot find package 'x' imported from y\nmore", True),
            ("[warn] a.js\n[warn] Code style issues found", False),
        ):
            command = ["sh", "-c", 'printf "%s" "$0"; exit 1', text]
            found = times.measure(command, "/", {"PATH": os.environ["PATH"]})
            self.assertEqual("setup" in found, broken, text)

    def test_a_side_over_the_limit_is_named(self):
        found = self.comparison({"over_s": 60}, timed(1))
        self.assertEqual(times.reason(found), "rasp was stopped after 60 s")

    def test_a_crash_is_named(self):
        found = self.comparison(timed(1, -6), timed(1))
        self.assertEqual(times.reason(found), "rasp crashed")


class Written(unittest.TestCase):
    def test_the_file_holds_one_repository_a_line(self):
        data = {"date": "d", "repos": [{"repo": "a/é"}, {"repo": "b/b"}]}
        text = times.written(data)
        self.assertEqual(json.loads(text), data)
        self.assertIn('\n{"repo":"a/é"},\n{"repo":"b/b"}\n', text)


class Published(unittest.TestCase):
    @unittest.skipUnless(times.SITE.exists(), "not collected yet")
    def test_the_page_data_is_whole(self):
        data = json.loads(times.SITE.read_text())
        self.assertRegex(data["date"], r"^\d{4}-\d{2}-\d{2}$")
        self.assertTrue(all(data["versions"].values()))
        seen = {(row["group"], row["size"]) for row in data["repos"]}
        self.assertEqual(len(seen), len(data["repos"]))
        self.assertNotRegex(times.SITE.read_text(), r"/(?:srv|home|tmp|root)/")
        for row in data["repos"]:
            self.assertGreater(row["files"], 0, row["repo"])
            tools = [(found["task"], found["tool"]) for found in row["compared"]]
            self.assertEqual(tools, times.COMPARISONS[row["group"]], row["repo"])


class Collected(unittest.TestCase):
    def result(self, seen, code=0):
        first = {"s": 1.0, "exit": code}
        return {
            **dict.fromkeys(("group", "size", "repo", "commit"), "x"),
            "files": 5,
            "whole": {"check": {"first": first}},
            "compared": {
                "fmt vs a": {
                    "task": "fmt",
                    "tool": "a",
                    "rasp": {"first": {"s": 1.0, "exit": 0}, "files": seen},
                    "other": {"first": {"s": 2.0, "exit": 1}},
                }
            },
        }

    def test_both_sides_have_to_read_the_same_files(self):
        self.assertEqual(times.collected(self.result(5))["files"], 5)
        with self.assertRaises(ValueError):
            times.collected(self.result(4))

    def test_a_crash_is_never_published_as_a_time(self):
        with self.assertRaises(ValueError):
            times.collected(self.result(5, code=-6))


class Inputs(unittest.TestCase):
    def test_a_submodule_folder_and_a_link_are_not_source_files(self):
        with tempfile.TemporaryDirectory() as name:
            box = Path(name)
            for args in (["init", "-q"], ["init", "-q", "sub.cpp"]):
                subprocess.run(["git", *args], cwd=box, check=True)
            for args in (
                ["config", "user.name", "t"],
                ["config", "user.email", "t@example.com"],
                ["commit", "-q", "--allow-empty", "-m", "t"],
            ):
                subprocess.run(["git", *args], cwd=box / "sub.cpp", check=True)
            (box / "real.cpp").write_text("int a;\n")
            (box / "link.cpp").symlink_to("real.cpp")
            subprocess.run(
                ["git", "add", "."], cwd=box, check=True, capture_output=True
            )
            self.assertEqual(times.sources(box, [".cpp"]), ["real.cpp"])

    def test_no_tool_is_slowed_down_by_a_long_report(self):
        short = {
            "ruff check": "--output-format=concise",
            "rubocop lint": "emacs",
            "rubocop layout": "emacs",
        }
        for tool, option in short.items():
            self.assertIn(option, times.tool_command(tool), tool)
        self.assertEqual(times.WHOLE_TOOLS["spell"], ["typos", "--format", "brief"])


if __name__ == "__main__":
    unittest.main()
