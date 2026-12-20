import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Hooks and monorepos",
  lead: "`rasp hooks` runs your git hooks from `[hooks.<name>]` tables in `rasp.toml`. It installs small hook scripts, runs commands on the staged files only, stages what formatters fix, checks commit messages, and imports an existing husky, lefthook, pre-commit, simple-git-hooks or lint-staged setup.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp hooks install` writes one short shell script per configured hook into the directory git reads hooks from. It asks git for that directory, so it follows `core.hooksPath` and linked worktrees. Each script finds rasp and calls `rasp hooks run <hook>` with the arguments git passed. The script tries `$RASP_BIN` first, then the absolute path of the rasp binary that installed it, then `rasp` on `PATH`. If none is found it prints `rasp: not found on PATH, skipping the <hook> hook` and lets git continue.",
        "Every script rasp writes contains the line `: rasp-managed-hook`. That marker is how rasp tells its own scripts apart from hooks written by you or another tool. It only overwrites or removes scripts that carry the marker.",
        "When git runs a hook, rasp reads `rasp.toml` from the repository root, finds the matching table and runs its commands with `sh -c` from the repository root, or from a command's `root` when it sets one, with the directory of the running rasp added to the end of `PATH` when it is not already there, so a command such as `rasp fmt {staged_files}` works even when rasp was found through `$RASP_BIN` or its install path. On Windows it uses the `sh.exe` that ships with Git. File placeholders such as `{staged_files}` are replaced with shell-quoted paths, and a command whose file list ends up empty is skipped.",
        "On pre-commit, rasp hides unstaged edits in partially staged files before the commands run, so they only see what you are about to commit. After the commands pass it stages the files they changed and puts your unstaged edits back.",
        "On commit-msg, rasp checks the message itself before running any commands: the conventional commit format if you turned it on, em-dashes at the level of the `no-em-dash` rule, and AI attribution lines, which are errors by default.",
        "A hook that has no table in `rasp.toml` does nothing and exits `0`.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "You want formatting, linting and policy checks on every commit without installing Node or Python hook managers.",
            "You want commit messages checked for the conventional format.",
            "You are moving off husky, lefthook or pre-commit and want one config file.",
          ],
        },
        "Hooks only run on machines where someone ran `rasp hooks install`, and `git commit --no-verify` bypasses them. Keep the same checks in CI. See [CI](/docs/ci/).",
      ],
    },
    {
      title: "Subcommands and options",
      blocks: [
        { h3: "rasp hooks install" },
        "Writes a script for every `[hooks.<name>]` table and removes rasp scripts for hooks you no longer configure. It prints one line per hook:",
        {
          code: "installed commit-msg -> .git/hooks/commit-msg\ninstalled pre-commit -> .git/hooks/pre-commit",
        },
        "If a hook file already exists and rasp did not write it, install leaves it alone, names it, and exits `1`.",
        {
          options: [
            {
              flag: "--force",
              text: "Move hooks that rasp did not write to `<hook>.pre-rasp` and install over them. `rasp hooks uninstall` moves them back.",
            },
          ],
        },
        { h3: "rasp hooks uninstall" },
        "Removes every script that carries the rasp marker and restores any `.pre-rasp` backup. Hooks written by other tools are not touched.",
        { h3: "rasp hooks run" },
        "Runs one hook now, exactly as git would. Use it to try a hook without committing, or in CI.",
        {
          options: [
            {
              flag: "<HOOK>",
              text: "The hook name, such as `pre-commit` or `commit-msg`.",
            },
            {
              flag: "[ARGS]...",
              text: "The arguments git passes to that hook. commit-msg takes the path of the message file.",
            },
            {
              flag: "--all-files",
              text: "Use every tracked file for `{files}` and for commands that filter with `glob`, `exclude`, `regex` or `root` but use no placeholder. Fixed files are not staged in this mode. `{staged_files}`, `{push_files}` and `{all_files}` keep their meaning.",
            },
          ],
        },
        { h3: "rasp hooks list" },
        "Shows each configured hook, whether its script is installed, whether it runs in parallel, and its commands with their globs and roots.",
        {
          options: [
            {
              flag: "--json",
              text: "Print `hooks_dir` and a `hooks` array with `hook`, `installed`, `parallel`, `fail_fast` and each command's `name`, `run`, `glob`, `exclude` and `root`.",
            },
          ],
        },
        { h3: "rasp hooks migrate" },
        "Reads `.husky/`, `lefthook.yml`, `.pre-commit-config.yaml`, simple-git-hooks and lint-staged configs and appends equivalent `[hooks]` tables to `rasp.toml`. It refuses to write if `rasp.toml` already has `[hooks]`. Known tools are mapped to rasp commands. See [Migrating](/docs/hooks/#migrating) for what is imported.",
        {
          options: [
            {
              flag: "--dry-run",
              text: "Print the tables instead of writing them. Notes go to stderr.",
            },
            {
              flag: "--remove-sources",
              text: "After writing, delete the old configs, remove the `lint-staged` and `simple-git-hooks` keys and the husky `prepare` script from package.json, and unset a `core.hooksPath` that husky set. A `.pre-commit-config.yaml` is kept while a hook still runs through pre-commit.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Each git hook gets a table named after it. Commands go in an array of tables under it.",
        {
          code: '[hooks.pre-commit]\nparallel = false\nfail_fast = true\n\n[[hooks.pre-commit.commands]]\nname = "format"\nrun = "rasp fmt {staged_files}"\n\n[[hooks.pre-commit.commands]]\nname = "python"\nrun = "rasp lint --fix {staged_files}"\nglob = "*.py"\n\n[hooks.commit-msg]\nconventional = { types = ["feat", "fix", "docs", "chore"], max_subject = 72 }\n\n[[hooks.pre-push.commands]]\nname = "test"\nrun = "cargo test"\nskip = ["merge", "rebase"]',
        },
        "The main hook keys are `parallel`, `fail_fast`, `stash_unstaged`, `stage_fixed`, `conventional`, `em_dash`, `ai_attribution`, `ai_attribution_allow` and `commands`. Each command takes `run`, `name`, `glob`, `exclude`, `regex`, `exclude_regex`, `root`, `env`, `stage_fixed` and `skip`. The [Git hooks guide](/docs/hooks/#configuration-reference) explains every key with its default, and the file placeholders.",
        "Table names must be real git hook names. A typo such as `[hooks.pre_commit]` stops every rasp command with an error that says it is not a git hook and lists the valid names, and `rasp schema validate` and editors using the rasp.toml schema flag it on its line.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "`rasp hooks run` prints to stderr. Sequential commands print their own output as they run. Parallel commands print their output together after they finish. A summary follows with `pass`, `fail`, `skip` or `stop` per command, the number of files that were staged again, and the total time:",
        {
          code: "rasp hooks pre-commit\n> format\nformatted src/math.ts  +3 -1\n✓ formatted 1 file\nScanned 2 files in 17ms\n> check\n✓ no problems\nChecked 3 files in 20ms\n  pass format 104ms\n  pass check 62ms\n  restaged 1 fixed file\n  196ms",
        },
        "When a command fails and `fail_fast` is on, the commands after it show as `stop ... (not run after a failure)`.",
        {
          table: {
            head: ["Exit code", "Meaning"],
            rows: [
              [
                "`0`",
                "Every command passed or was skipped, the message is valid, or the hook is not configured.",
              ],
              [
                "`1`",
                "A command failed, the commit message has an error, unstaged changes could not be restored, or `install` found hooks it would not overwrite.",
              ],
              [
                "`2`",
                "rasp could not run: not inside a git work tree, an invalid `rasp.toml`, an unknown hook name during install or list, or a leftover patch from an earlier run.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "Skipping hooks",
      blocks: [
        {
          defs: [
            [
              "`RASP_SKIP_HOOKS=1`",
              "Skip every hook. `true`, `all` and `*` do the same.",
            ],
            ["`RASP_SKIP_HOOKS=pre-push`", "Skip one hook by name."],
            [
              "`RASP_SKIP_HOOKS=format,test`",
              "Skip commands by their `name`. Hook names and command names can be mixed in one list.",
            ],
            [
              "`git commit --no-verify`",
              "Git's own switch, which skips pre-commit and commit-msg.",
            ],
          ],
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp hooks install",
              text: "Install every hook configured in `rasp.toml`. Run it again after you add or remove a hook table.",
            },
            {
              command: "rasp hooks list",
              text: "See which hooks are configured and which are installed.",
            },
            {
              command: "rasp hooks run pre-commit",
              text: "Run the pre-commit hook on what is staged right now, without committing.",
            },
            {
              command: "rasp hooks run --all-files pre-commit",
              text: "Run pre-commit over every tracked file. Commands must use `{files}` for this to change their file list.",
            },
            {
              command: "rasp hooks run commit-msg .git/COMMIT_EDITMSG",
              text: "Check the message of the last commit attempt.",
            },
            {
              command: "rasp hooks migrate --dry-run",
              text: "Preview how your husky, lefthook or pre-commit setup maps to `rasp.toml`.",
            },
            {
              command:
                "rasp hooks migrate --remove-sources\nrasp hooks install --force",
              text: "Import the old setup, delete it, and replace the old hook scripts.",
            },
            {
              command: "RASP_SKIP_HOOKS=test git push",
              text: "Push without running the command named `test`.",
            },
            {
              command: "rasp hooks uninstall",
              text: "Remove rasp's hook scripts and restore whatever was there before.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp hooks` replaces husky, lefthook, pre-commit, simple-git-hooks and lint-staged. It covers the parts of each that projects use day to day: per-hook command lists, globs, parallel runs, staged-file placeholders, partial staging like lint-staged, restaging fixed files, and skip conditions. It does not download hook repositories the way pre-commit does. Remote pre-commit hooks that rasp cannot map stay as `pre-commit run <id>` commands, so they still need pre-commit installed.",
        "Behavior is covered by the integration tests in `tests/hooks.rs`, including worktrees, `core.hooksPath` and every migration source.",
      ],
    },
    {
      title: "Troubleshooting",
      blocks: [
        {
          defs: [
            [
              "`kept existing hooks not written by rasp`",
              "Another tool owns that hook file. Run `rasp hooks migrate` to import it, or `rasp hooks install --force` to back it up and replace it.",
            ],
            [
              "`could not restore unstaged changes`",
              "A command changed lines that your unstaged edits touch or sit right next to, so git cannot place the edits safely. The commit is aborted and your unstaged edits are saved in `.git/rasp-unstaged.patch`. Apply them with `git apply --3way .git/rasp-unstaged.patch`, resolve any conflict, then delete the file.",
            ],
            [
              "`a previous hook run left unstaged changes`",
              "The patch file from the case above still exists. rasp will not run hooks until you apply it with `git apply --3way` and delete it.",
            ],
            [
              "`rasp: not found on PATH, skipping the pre-commit hook`",
              "The binary moved since you installed. Put rasp on `PATH`, set `RASP_BIN`, or run `rasp hooks install` again.",
            ],
            [
              "`no matching files`",
              "The command's placeholder or filters matched nothing, so it was skipped. This is expected when you commit only files of other types.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/hooks/", label: "Git hooks guide" },
    { href: "/docs/commands/fmt/", label: "rasp fmt" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
    { href: "/docs/commands/check/", label: "rasp check" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
