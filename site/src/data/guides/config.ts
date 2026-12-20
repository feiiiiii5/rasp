import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Setup",
  lead: "`rasp config migrate` imports ESLint, Black, isort and Flake8 settings into the configs rasp reads: `.oxlintrc.json` for `rasp lint` on JavaScript and TypeScript, and ruff's config for `rasp fmt` and `rasp lint` on Python. It lists every setting it read, says which ones it could not import and why, and can delete each old config once everything in it was imported.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp works on the root of the git repository you run it in. It reads every old config it finds, works out the new files, and only then writes, so a config it cannot parse stops the run before anything changes.",
        { h3: "ESLint" },
        "rasp reads `.eslintrc.yaml`, `.eslintrc.yml`, `.eslintrc.json`, `.eslintrc` or the `eslintConfig` key in `package.json`, in the order ESLint itself prefers them, and writes `.oxlintrc.json`:",
        {
          list: [
            "Rule levels (`0`, `1`, `2`, `off`, `warn`, `error`) and options. Rule names are resolved the way oxlint resolves them, so `@typescript-eslint/no-explicit-any` becomes `typescript/no-explicit-any` and `react-hooks/exhaustive-deps` becomes `react/exhaustive-deps`.",
            "`plugins`, mapped to oxlint's built-in plugins, and the plugins that imported rules need. When any are needed, oxlint's default plugins are listed too, because a `plugins` list replaces them.",
            "`env`, `globals`, `ignorePatterns`, and `overrides` with their `files`, `excludedFiles`, `rules`, `env`, `globals` and `plugins`.",
            "`settings` for `react`, `jsx-a11y`, `next`, `jsdoc` and `vitest`, the plugins oxlint reads settings for.",
          ],
        },
        "Rules oxlint does not implement, plugins it has no version of, and shared configs in `extends` are named as not imported. `eslint:recommended` and `prettier` are left out, because oxlint's default correctness rules and `rasp fmt` take their place.",
        "An `eslint.config.*` file is JavaScript, which only Node can evaluate. When `npx` is on your `PATH`, rasp runs `npx @oxlint/migrate`, pinned to the oxlint version rasp bundles, with `--js-plugins=false --details`, and writes what it produces. Without Node it prints that exact command. A `.eslintrc.js` or `.eslintrc.cjs` file is named with the command that turns it into a flat config first.",
        { h3: "Black, isort and Flake8" },
        "rasp writes Python settings to `.ruff.toml` or `ruff.toml` when one exists, otherwise to `[tool.ruff]` in `pyproject.toml`, and creates `ruff.toml` when there is no `pyproject.toml`. It edits the file in place, so other tables, comments and formatting stay as they were.",
        {
          table: {
            head: ["Read from", "Imported"],
            rows: [
              [
                "`[tool.black]` in `pyproject.toml`",
                '`line-length`, the oldest `target-version`, `skip-string-normalization` as `quote-style = "preserve"`, `skip-magic-trailing-comma`, `preview`, and `exclude`, `extend-exclude` and `force-exclude` when the pattern is a list of plain paths',
              ],
              [
                "`.isort.cfg`, `[tool.isort]`, or `[isort]` in `setup.cfg` or `tox.ini`",
                "The `known-*` lists, `extra-standard-library`, `force-single-line`, `force-sort-within-sections`, `combine-as-imports`, `order-by-type`, `lines-after-imports`, `no-lines-before`, `sections` as `section-order`, `default-section`, `add-imports` as `required-imports`, `src-paths` as `src` and the other options ruff's import sorting supports",
              ],
              [
                "`[flake8]` in `setup.cfg`, `tox.ini` or `.flake8`",
                "`max-line-length`, `max-doc-length`, `select`, `extend-select`, `ignore` and `extend-ignore`, `per-file-ignores`, `exclude`, `max-complexity`, `docstring-convention`, the flake8-quotes settings, `application-import-names` and `builtins`",
              ],
            ],
          },
        },
        "Flake8 codes are checked against ruff's own rule list, including the codes of the Flake8 plugins ruff implements, such as `B` for flake8-bugbear and `SIM` for flake8-simplify. Codes ruff does not have are named as not imported. Without a `select`, Flake8's defaults `E`, `F` and `W` are written, and `C90` when `max-complexity` is set.",
        "Black's line length sets ruff's `line-length`. Flake8's `max-line-length` goes to `[lint.pycodestyle]` only when it differs from that, so the formatter and the linter keep the widths they had. When neither Black nor ruff's config sets a width, Flake8's becomes `line-length`.",
        { h3: "What the output says" },
        "Each old config gets a line naming the file the settings went to, then:",
        {
          defs: [
            ["imported", "Written, or already set to the same value."],
            [
              "left out",
              "Nothing needs to carry over, such as Black's `required-version` or isort's `black` profile, which ruff already follows.",
            ],
            [
              "not imported",
              "Lost if you delete the old config: ruff or oxlint has no equivalent, or the new config already sets a different value. rasp never overwrites a value that is already there.",
            ],
          ],
        },
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "When you move a repository from ESLint, Black, isort or Flake8 to rasp. See [Switch an existing repo to rasp](/docs/switching/) for the whole move.",
            "When you want to see which of your ESLint rules or Flake8 plugins rasp cannot run before you commit to the switch: `--dry-run` writes nothing.",
          ],
        },
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "--dry-run",
              text: "Print the changes as a unified diff on stdout and the report on stderr, and write nothing.",
            },
            {
              flag: "--remove-sources",
              text: "Delete each old config, or its table or section in a shared file such as `pyproject.toml`, `setup.cfg` or the `eslintConfig` key in `package.json`, once every setting in it was imported. A config with a setting that was not imported is kept. An `eslint.config.*` file is never deleted.",
            },
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "On a repository with Flake8 and isort settings in `setup.cfg`:",
        {
          code: '$ rasp config migrate --remove-sources\n[flake8] in setup.cfg -> ruff.toml\n  imported line-length = 79, lint.mccabe.max-complexity = 12, lint.select = ["E", "F", "W", "C90", "B"], lint.per-file-ignores."__init__.py" = ["F401"], lint.pydocstyle.convention = "google"\n  left out select E: 41 of its 59 ruff rules are preview rules; set preview = true to run them\n  left out select W: 1 of its 7 ruff rules are preview rules; set preview = true to run them\n  left out select B: 4 of its 43 ruff rules are preview rules; set preview = true to run them\n  not imported select B950: ruff does not implement it\n[isort] in setup.cfg -> ruff.toml\n  imported lint.isort.known-first-party = ["shop"]\n  left out line-length = 79: ruff wraps imports at line-length\nremoved [isort] from setup.cfg\nkept [flake8] in setup.cfg: 1 setting not imported\nMigrated 2 configs in 29ms',
        },
        {
          code: 'line-length = 79\n\n[lint]\nselect = ["E", "F", "W", "C90", "B"]\n\n[lint.mccabe]\nmax-complexity = 12\n\n[lint.per-file-ignores]\n"__init__.py" = ["F401"]\n\n[lint.pydocstyle]\nconvention = "google"\n\n[lint.isort]\nknown-first-party = ["shop"]',
          lang: "toml",
          title: "ruff.toml",
        },
        "On an `.eslintrc.json` that extends a React preset:",
        {
          code: "$ rasp config migrate --remove-sources\n.eslintrc.json -> .oxlintrc.json\n  imported env browser, rules no-debugger, eqeqeq, react/exhaustive-deps, plugins react\n  left out root: oxlint does not need it\n  left out extends eslint:recommended: oxlint runs its correctness rules by default, which cover most of it\n  not imported extends plugin:react/recommended: the preset's rules are not expanded; the react plugin is on, so set the rules you rely on\n  not imported rule no-restricted-syntax: oxlint does not implement it\nkept .eslintrc.json: 2 settings not imported\nMigrated 1 config in 19ms",
        },
        "Every run ends with how many configs it migrated and how long it took; with `--dry-run` that line goes to stderr, and only when stderr is a terminal. With no old config, it prints `Found no ESLint, Black, isort or Flake8 config to migrate` and the time. It exits `0` when it ran, including when some settings were not imported, and `2` with a `rasp:` message when a config cannot be parsed, `.oxlintrc.json` has comments that rewriting it would lose, or `@oxlint/migrate` fails. In those cases nothing is written.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "Shared configs in ESLint's `extends`, such as `airbnb` or `plugin:react/recommended`, are not expanded, because they are JavaScript packages. Copy the rules you rely on into `rules`, or convert to a flat config and let `@oxlint/migrate` expand them.",
            "Black's exclude patterns are regular expressions and ruff's are globs. A pattern that is a list of plain paths, such as `/(\\.venv|build)/`, becomes `extend-exclude` entries; any other pattern is named as not imported.",
            "Several of ruff's pycodestyle rules, mostly whitespace rules that `rasp fmt` fixes anyway, are preview rules. The output counts them for each selected group; set `preview = true` under `[tool.ruff.lint]` if you want them.",
            "If `.oxlintrc.json` has comments, rasp stops rather than lose them. Move it aside, run `rasp config migrate --dry-run`, and merge by hand.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/switching/", label: "Switch an existing repo to rasp" },
    { href: "/docs/maintaining-config/", label: "Keeping config healthy" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
    { href: "/docs/commands/fmt/", label: "rasp fmt" },
    { href: "/docs/commands/hooks/", label: "rasp hooks" },
  ],
};

export default guide;
