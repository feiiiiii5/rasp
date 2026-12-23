import base64
import hashlib
import io
import json
import tarfile
import unittest
from collections import Counter

import markup


def archive(files):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w:gz") as tar:
        for name, text in files.items():
            member = tarfile.TarInfo(f"package/{name}")
            member.size = len(text)
            tar.addfile(member, io.BytesIO(text.encode()))
    return out.getvalue()


class Packages(unittest.TestCase):
    def test_every_recorded_package_has_a_version_and_a_digest(self):
        packages = list(markup.recorded(json.loads(markup.PACKAGES.read_text())))
        self.assertEqual({package["kind"] for package in packages}, {*markup.ENDINGS})
        for package in packages:
            self.assertRegex(package["version"], r"^\d")
            self.assertRegex(package["integrity"], "^sha512-")

    def test_only_sources_of_the_kind_are_taken(self):
        self.assertTrue(markup.is_wanted("styles", "package/a.scss", 10))
        self.assertFalse(markup.is_wanted("styles", "package/a.min.css", 10))
        self.assertFalse(markup.is_wanted("styles", "package/a.vue", 10))
        self.assertFalse(markup.is_wanted("styles", "package/../a.css", 10))
        self.assertFalse(markup.is_wanted("styles", "package/a.css", 10**6))

    def test_a_file_that_two_packages_hold_is_taken_once(self):
        first = {"kind": "vue", "name": "@a/b", "version": "1.0.0"}
        second = {"kind": "vue", "name": "c", "version": "2.0.0"}
        archives = [
            (first, archive({"src/A.vue": "a", "read.me": "x"})),
            (second, archive({"A.vue": "a", "B.vue": "b"})),
        ]
        found = [str(path) for path, _ in markup.selected(archives)]
        self.assertEqual(found, ["vue/@a+b@1.0.0/src/A.vue", "vue/c@2.0.0/B.vue"])

    def test_other_content_does_not_match(self):
        digest = base64.b64encode(hashlib.sha512(b"a").digest()).decode()
        self.assertTrue(markup.matches(b"a", f"sha512-{digest}"))
        self.assertFalse(markup.matches(b"b", f"sha512-{digest}"))

    def test_a_page_prettier_refuses_is_not_a_difference(self):
        ours = {"a.css": b"1", "b.css": b"2", "c.css": b"3"}
        count = markup.identical(ours, {"a.css": b"1", "b.css": b"3"})
        expected = {"same": 1, "different": 1, "refused by Prettier": 1}
        self.assertEqual(count, {".css": expected})

    def test_a_member_that_leaves_its_folder_is_not_taken(self):
        for name in ("package//tmp/a.vue", "package/../a.vue", "package/a/../../b.vue"):
            self.assertFalse(markup.is_wanted("vue", name, 1), name)
        data = archive({"/tmp/a.vue": "x", "b.vue": "y"})
        self.assertEqual([name for name, _ in markup.files_of("vue", data)], ["b.vue"])

    def test_a_run_that_did_not_finish_is_not_judged(self):
        lines = ["failed a.css  Syntax error", "Scanned 2 files in 1ms"]
        self.assertEqual(markup.refused_files(2, lines), 1)
        for status, printed in ((-6, lines), (2, lines[:1]), (2, [])):
            with self.assertRaises(SystemExit):
                markup.refused_files(status, printed)

    def test_the_summary_adds_up_every_ending(self):
        rows = [
            (".css", Counter(same=2, different=1)),
            (".svelte", Counter(same=3, **{"refused by Prettier": 1})),
        ]
        text = markup.summary(rows, 2, 0)
        self.assertIn("rasp refused them: 2", text)
        self.assertIn("| `.svelte` | 3 | 0 | 1 |", text)
        self.assertIn("| all | 5 | 1 | 1 |", text)
        self.assertIn("Changed by a second run: 0", text)


if __name__ == "__main__":
    unittest.main()
