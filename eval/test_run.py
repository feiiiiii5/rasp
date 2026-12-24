import unittest

import run


class SetupErrorTest(unittest.TestCase):
    def test_a_printed_source_line_on_stdout_is_not_a_setup_error(self):
        output = '  │  "Failed to load background image: %s",\n'
        self.assertIsNone(run.setup_error("rasp", output, ""))
        self.assertIsNone(run.setup_error("biome", output, ""))

    def test_an_oxlint_config_failure_on_stdout_is_a_setup_error(self):
        output = "\x1b[31mFailed to parse oxlint configuration file.\x1b[0m\n"
        self.assertEqual(
            run.setup_error("oxlint", output, ""),
            "Failed to parse oxlint configuration file.",
        )

    def test_a_setup_error_on_stderr_is_found_for_every_tool(self):
        errors = '[error] Invalid configuration for file "x.ts"\n'
        self.assertEqual(
            run.setup_error("prettier", "", errors),
            '[error] Invalid configuration for file "x.ts"',
        )


class FileListTest(unittest.TestCase):
    def test_lock_files_rasp_never_formats_are_left_out(self):
        files = ["pnpm-lock.yaml", "web/package-lock.json", "a.yaml", "lock.json"]
        self.assertEqual(run.without_lock_files(files), ["a.yaml", "lock.json"])


if __name__ == "__main__":
    unittest.main()
