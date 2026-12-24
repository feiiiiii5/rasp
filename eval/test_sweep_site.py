import json
import tempfile
import unittest
from pathlib import Path

import sweep_site

SUMMARY = {
    "repos": 2,
    "clean_repos": 1,
    "stability": {"timeout": {"lint": ["example/big"]}},
    "unformattable": {"example/big": ["a.json", "b.html"]},
    "inventory": {"configs": {"prettier": 1}},
    "findings": {"fmt_files": 3},
}


def stored(name, exit_code, classes, differing):
    return {
        "name": name,
        "stability": {
            "commands": {"fmt --check": {"exit": exit_code, "classes": classes}},
            "idempotence": {"idempotent": True},
            "parity": {
                "prettier": {
                    "differ": len(differing),
                    "differ_examples": differing[:20],
                }
            },
        },
    }


class SweepSiteTest(unittest.TestCase):
    def test_recounting_drops_lock_files_and_panics_of_other_tools(self):
        cases = (
            (2, ["panic"], ["pnpm-lock.yaml"], []),
            (101, ["panic"], [], [("panic", "fmt --check")]),
            (0, [], ["pnpm-lock.yaml", "a.ts"], [("parity diff", "prettier")]),
            (0, [], ["yarn.lock"] * 21, [("parity diff", "prettier")]),
        )
        for exit_code, classes, differing, expected in cases:
            result = stored("example/one", exit_code, list(classes), differing)
            failures = sweep_site.recounted(result)["failures"]
            self.assertEqual([(f["class"], f["command"]) for f in failures], expected)

    def test_entry_keeps_counts_and_links_the_run(self):
        made = sweep_site.entry(SUMMARY, 1, 123, "2026-12-21", "abc1234")
        self.assertEqual(made["run"]["url"], f"{sweep_site.REPO}/actions/runs/123")
        self.assertEqual(made["unformattable"], {"example/big": 2})
        self.assertEqual(made["stability"], SUMMARY["stability"])
        self.assertEqual((made["repos"], made["clean_repos"]), (2, 1))

    def test_update_replaces_a_group_and_keeps_the_others_in_order(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "sweep.json"
            for group, repos in ((2, 5), (1, 2), (2, 7)):
                summary = dict(SUMMARY, repos=repos)
                sweep_site.update(out, sweep_site.entry(summary, group, 1, "d", "c"))
            groups = json.loads(out.read_text())["groups"]
            self.assertEqual(
                [(g["group"], g["repos"]) for g in groups], [(1, 2), (2, 7)]
            )


if __name__ == "__main__":
    unittest.main()
