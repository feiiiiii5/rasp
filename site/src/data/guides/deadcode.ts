import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp deadcode` finds code and dependencies that nothing uses: unused files, exports, types and dependencies in JavaScript and TypeScript, dead functions, classes and imports plus undeclared or unused dependencies in Python, and unused crates in Rust. It follows knip, vulture, deptry and cargo-machete, reads their config files, and can remove what it finds.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp looks at the project root, or the first directory you pass, and picks the languages to analyze from the files it finds there. Use `--lang` to choose them yourself.",
        {
          table: {
            head: ["Language", "Turned on by", "What it does", "Follows"],
            rows: [
              [
                "JavaScript and TypeScript",
                "`package.json`",
                "Builds the import graph from the entry files and reports what the graph never reaches.",
                "knip",
              ],
              [
                "Python",
                "`pyproject.toml`, `setup.py`, `setup.cfg` or `requirements*.txt`",
                "Reports unused code with a confidence score, then checks imports against declared dependencies.",
                "vulture and deptry",
              ],
              [
                "Rust",
                "`Cargo.toml`",
                "Searches each crate's sources for every dependency in its manifest.",
                "cargo-machete",
              ],
            ],
          },
        },
        "When the directory has none of those files, rasp looks in its subfolders, skipping what `.gitignore`, `.raspignore` and the default excludes (`node_modules`, virtualenvs, build output) leave out. Each language's shallowest folders with a manifest, such as `web/package.json` or `api/pyproject.toml`, are analyzed as separate projects, and rasp never looks inside a project it found, so a nested `package.json` stays with its parent or its workspaces. Paths stay relative to where you ran rasp. With no manifest anywhere, loose `.py` files are analyzed as one Python project.",
        "A `.py` file you pass is analyzed as Python even without a manifest. If nothing is found, rasp prints `nothing to analyze` with the files it looked for on stderr, reports no issues and exits `0`, so a shared pipeline still passes on a docs-only repository.",
        { h3: "JavaScript and TypeScript" },
        "Every workspace in the repository is analyzed together. rasp parses each file, resolves its imports, and walks the graph from the entry files. Entry files come from `package.json` (`main`, `bin`, `exports` and the scripts), from common names such as `index` and `main`, and from more than 220 built-in plugins for frameworks and tools. A plugin turns on when a workspace lists its package, so Next.js, Vite or Vitest entry files count only when those packages are dependencies.",
        "Anything the walk does not reach is reported. These are the issue types, the same keys knip uses:",
        {
          table: {
            head: ["Key", "Title in the output", "Meaning"],
            rows: [
              [
                "`files`",
                "Unused files",
                "A project file no entry file reaches.",
              ],
              [
                "`dependencies`",
                "Unused dependencies",
                "A package in `dependencies` that no file imports and no script runs.",
              ],
              [
                "`devDependencies`",
                "Unused devDependencies",
                "The same for `devDependencies`.",
              ],
              [
                "`optionalPeerDependencies`",
                "Referenced optional peerDependencies",
                "An optional peer dependency that code imports while `dependencies` and `devDependencies` leave it out, so an install without it breaks.",
              ],
              [
                "`unlisted`",
                "Unlisted dependencies",
                "A package that code imports but `package.json` does not list.",
              ],
              [
                "`binaries`",
                "Unlisted binaries",
                "A binary a script runs that no installed dependency provides.",
              ],
              [
                "`unresolved`",
                "Unresolved imports",
                "An import that resolves to nothing.",
              ],
              [
                "`exports`",
                "Unused exports",
                "An export that no other module imports.",
              ],
              [
                "`types`",
                "Unused exported types",
                "An exported type or interface that nothing imports.",
              ],
              [
                "`enumMembers`",
                "Unused exported enum members",
                "An enum member nothing reads.",
              ],
              [
                "`duplicates`",
                "Duplicate exports",
                "One value exported under more than one name.",
              ],
              [
                "`namespaceMembers`",
                "Unused exported namespace members",
                "Unused members of an exported namespace.",
              ],
              [
                "`nsExports`, `nsTypes`",
                "Exports in used namespace, Exported types in used namespace",
                "Unused exports of a module imported as a namespace. Off unless you include them, and including them keeps every default type on.",
              ],
              [
                "`cycles`",
                "Circular dependencies",
                "Import cycles. Off unless you include them, and reported as warnings.",
              ],
            ],
          },
        },
        "Files that a used file loads with `import.meta.glob(...)`, `require.context(...)` or an import such as `./*_controller.js` are used.",
        "Scripts are read command by command, in `package.json`, git hooks and GitHub workflows. rasp follows `cd` and `working-directory`, looks behind `npx`, yarn, pnpm, `c8` and `nyc`, reads `$( )` and quoted commands, and knows which files `node --test`, `bun test`, `tsx --test`, Mocha and Karma load. When a script branches, a file counts as used in every folder that it may run in.",
        "Path aliases come from `tsconfig.json`, from the `alias` setting of a bundler config, from `moduleNameMapper` in a Jest config, and from `paths` in the knip config. rasp also reads them from the files those configs import.",
        "rasp needs no `node_modules`. Without it, the lockfile and a built-in list say which package a command comes from. `--fix` then keeps a dependency that the lockfile does not describe, and says so.",
        "Exports of entry files are not reported by default, since other packages or tools use them. `--include-entry-exports` reports them too.",
        { h3: "Python" },
        "rasp parses every Python file under the paths you pass, or the project root, and applies vulture's rules. Each finding has a vulture code and a confidence: 100% for code after `return`, `raise`, `break` or `continue`, 90% for unused imports, and 60% for functions, classes, methods, attributes, properties and variables, which other code might reach in ways a static scan cannot see. The standard library whitelists that vulture ships are built in.",
        {
          table: {
            head: ["Code", "Finding"],
            rows: [
              ["`V101`", "unused attribute"],
              ["`V102`", "unused class"],
              ["`V103`", "unused function"],
              ["`V104`", "unused import"],
              ["`V105`", "unused method"],
              ["`V106`", "unused property"],
              ["`V107`", "unused variable"],
              ["`V201`", "unreachable code"],
            ],
          },
        },
        "A `# noqa` comment on the line silences every finding there, and `# noqa: V103` silences one code. `F401` and `F841` work as aliases for `V104` and `V107`, as in vulture.",
        "Then the dependency checks run, like deptry. rasp reads the dependencies declared in `pyproject.toml` (PEP 621 dependencies and optional dependencies, dependency groups, the Poetry, uv and PDM tables, and the files named by `[tool.setuptools.dynamic]`) or, when there are none, in `requirements.in` or `requirements.txt` and the dev requirements files, and compares them with the imports in your code:",
        {
          defs: [
            [
              "`DEP001`",
              "A module is imported but no declared dependency provides it.",
            ],
            ["`DEP002`", "A dependency is declared but never imported."],
            [
              "`DEP003`",
              "A module is imported that only arrives as a dependency of another package.",
            ],
            ["`DEP004`", "A dev dependency is imported by regular code."],
            [
              "`DEP005`",
              "A dependency is declared that is part of the Python standard library.",
            ],
          ],
        },
        { h3: "Rust" },
        "rasp reads `Cargo.toml`, including every member of a Cargo workspace, and searches each crate's `.rs` files for uses of each dependency, the way cargo-machete does. It needs no build and no nightly toolchain. Dependencies listed under `ignored` in `[package.metadata.cargo-machete]`, `[workspace.metadata.cargo-machete]`, or the same tables for cargo-udeps and cargo-shear, are skipped.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "Before a release or a cleanup, to find files, exports and packages you can delete.",
            "In CI, to stop new unused dependencies and exports from landing.",
            "After a refactor, to catch the helpers and imports the old code left behind.",
            "When `package.json`, `pyproject.toml` or `Cargo.toml` has drifted from what the code imports.",
          ],
        },
        "It is a static scan. Code reached only through dynamic imports, reflection, string lookups or a framework convention rasp does not know about can be reported by mistake. Review the results before you delete anything, and start Python runs at a higher `--min-confidence`.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Scope and output" },
        {
          options: [
            {
              flag: "[PATHS]...",
              text: "Directories or files to analyze. For Python, extra `.py` files given here act as whitelists.",
              default: "the project root",
            },
            {
              flag: "--lang <LANG>",
              text: "Languages to analyze, comma separated: `js`, `python`, `rust`.",
              default: "every language found",
            },
            {
              flag: "--reporter <REPORTER>",
              text: "Output format: `symbols`, `compact`, `json`, `markdown`, `codeclimate`, `github-actions` or `whitelist`. See below.",
              default: "`symbols`",
            },
            {
              flag: "--stats",
              text: "Print file, workspace and plugin counts and timings to stderr.",
            },
          ],
        },
        { h3: "Exit code" },
        {
          options: [
            {
              flag: "--no-exit-code",
              text: "Exit `0` even when issues are found.",
            },
            {
              flag: "--max-issues <N>",
              text: "Exit `0` while the number of issues is at most `N`. Use it to hold a baseline while you clean up.",
            },
          ],
        },
        { h3: "Fixing" },
        {
          options: [
            {
              flag: "--fix",
              text: "Remove unused exports and unused dependencies in place. For JS and TS this drops the `export` keyword and removes entries from `package.json`. For Rust it removes entries from `Cargo.toml`. Python findings are never fixed.",
            },
            {
              flag: "--fix-type <TYPE>",
              text: "Only apply these JS fixes, comma separated: `exports`, `types`, `dependencies`, `devDependencies`, `files`.",
            },
            {
              flag: "--allow-remove-files",
              text: "Let `--fix` delete unused files. Without it, files are never deleted.",
            },
          ],
        },
        { h3: "JavaScript and TypeScript" },
        {
          options: [
            {
              flag: "--production",
              text: "Analyze production code only: production entry files, no tests, and no `devDependencies`.",
            },
            {
              flag: "--strict",
              text: "Count only the dependencies listed in each workspace itself, not those inherited from the root.",
            },
            {
              flag: "--include-entry-exports",
              text: "Report unused exports of entry files too.",
            },
            {
              flag: "-W, --workspace <NAME>",
              text: "Only report issues for one workspace, by package name or directory.",
            },
            {
              flag: "--include <TYPE>",
              text: "Report only these issue types, comma separated, using the keys in the table above.",
            },
            { flag: "--exclude <TYPE>", text: "Skip these issue types." },
            {
              flag: "--dependencies",
              text: "Report only dependency issues: `dependencies`, `devDependencies`, `optionalPeerDependencies`, `unlisted`, `binaries` and `unresolved`.",
            },
            {
              flag: "--exports",
              text: "Report only export issues: `exports`, `types`, `enumMembers`, `duplicates` and the namespace variants.",
            },
            { flag: "--files", text: "Report only unused files." },
            {
              flag: "-c, --config <FILE>",
              text: "Use this knip config instead of the one found in the project root.",
            },
          ],
        },
        { h3: "Python" },
        {
          options: [
            {
              flag: "--min-confidence <N>",
              text: "Only report unused code with at least this confidence, from 0 to 100. Dependency findings are not filtered.",
              default: "`0`",
            },
            {
              flag: "--sort-by-size",
              text: "Sort unused code by size and print the line count of each finding.",
            },
            {
              flag: "--make-whitelist",
              text: "Print a whitelist of the current findings instead of a report. Dependency checks are skipped.",
            },
            {
              flag: "--ignore-names <PATTERN>",
              text: "Names to ignore, as fnmatch patterns such as `visit_*`. Comma separated.",
            },
            {
              flag: "--ignore-decorators <PATTERN>",
              text: "Ignore functions and classes with these decorators, such as `@app.route`.",
            },
            {
              flag: "--exclude-path <PATTERN>",
              text: "Paths to skip, as fnmatch patterns. A pattern with no wildcard matches anywhere in the path.",
            },
            {
              flag: "--no-deps",
              text: "Skip the deptry style dependency checks.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "`rasp deadcode` has no table in `rasp.toml`. It reads the config files of the tools it follows, so an existing setup keeps working and you can switch back and forth.",
        { h3: "knip config for JavaScript and TypeScript" },
        "rasp reads the first of `knip.json`, `knip.jsonc`, `.knip.json`, `.knip.jsonc`, `knip.ts`, `knip.js`, `knip.config.ts` and `knip.config.js` in the project root, or the `knip` key in `package.json`. TypeScript and JavaScript configs are read statically from the exported object, so they must be a plain object literal.",
        {
          title: "knip.json",
          code: '{\n  "entry": ["src/index.ts", "scripts/*.ts"],\n  "project": ["src/**/*.ts", "scripts/**/*.ts"],\n  "ignore": ["src/legacy.ts"],\n  "ignoreDependencies": ["chalk"],\n  "rules": { "types": "warn", "enumMembers": "off" }\n}',
        },
        {
          defs: [
            ["`entry`", "Extra entry files, as globs."],
            [
              "`project`",
              "The files that belong to the project. Files outside it are never reported as unused.",
            ],
            ["`ignore`", "Files to leave out of every report."],
            [
              "`ignoreDependencies`, `ignoreBinaries`, `ignoreUnresolved`, `ignoreMembers`",
              "Names to leave out of those issue types.",
            ],
            [
              "`ignoreExportsUsedInFile`",
              "Do not report an export that its own file uses.",
            ],
            ["`includeEntryExports`", "The same as `--include-entry-exports`."],
            ["`paths`", "Import aliases, like tsconfig `paths`."],
            [
              "`workspaces`",
              "Per workspace settings, keyed by directory, with the same keys.",
            ],
            ["`ignoreWorkspaces`", "Workspaces to skip."],
            [
              "`include`, `exclude`",
              "Issue types to report or skip, like the flags.",
            ],
            [
              "`rules`",
              'A level per issue type: `"error"`, `"warn"` or `"off"`. Warnings are printed but do not fail the run.',
            ],
            ["`ignoreIssues`", "Issue types to skip per file glob."],
            [
              "plugin keys such as `next` or `vitest`",
              "`false` turns a plugin off. An object with `config`, `entry` or `project` replaces its globs.",
            ],
          ],
        },
        "With the config above, `src/legacy.ts` and `chalk` drop out of the report, and the unused type becomes a warning:",
        {
          code: "::error file=src/price.ts,line=5,col=17,title=Unused exports::parsePrice\n::warning file=src/price.ts,line=9,col=13,title=Unused exported types::Currency\n::error file=src/price.ts,line=11,col=13,title=Unused exports::Region\n::error file=package.json,line=7,col=22,title=Unused dependencies::left-pad",
        },
        { h3: "pyproject.toml for Python" },
        {
          title: "pyproject.toml",
          code: '[tool.vulture]\nmin_confidence = 70\nignore_names = ["legacy_*"]\nignore_decorators = ["@app.route"]\nexclude = ["migrations"]\npaths = ["app"]\n\n[tool.deptry]\nknown_first_party = ["app"]\nignore = ["DEP003"]\nextend_exclude = ["scripts"]\n\n[tool.deptry.per_rule_ignores]\nDEP001 = ["yaml"]\n\n[tool.deptry.package_module_name_map]\npyyaml = "yaml"',
        },
        {
          defs: [
            [
              "`[tool.vulture]` `min_confidence`, `ignore_names`, `ignore_decorators`, `exclude`, `paths`",
              "Defaults for the matching options. A flag on the command line replaces the value from the file.",
            ],
            [
              "`[tool.deptry]` `known_first_party`",
              "Your own modules, so importing them is never `DEP001`.",
            ],
            ["`ignore`", "Rules to turn off, such as `DEP003`."],
            [
              "`exclude`, `extend_exclude`",
              "Paths to skip in the dependency checks. `exclude` replaces the defaults, `extend_exclude` adds to them.",
            ],
            ["`per_rule_ignores`", "Package names to leave out of one rule."],
            [
              "`optional_dependencies_dev_groups`, `non_dev_dependency_groups`",
              "Optional dependency groups that hold dev dependencies, and dependency groups that hold regular ones.",
            ],
            [
              "`requirements_files`, `requirements_files_dev`",
              "The requirements files to read instead of the default ones.",
            ],
            [
              "`ignore_notebooks`, `experimental_namespace_package`",
              "Leave notebooks out, and count a folder as your own when Python files are only in its subfolders.",
            ],
            [
              "`package_module_name_map`",
              "Maps a distribution to the modules it provides, for packages whose import name differs.",
            ],
          ],
        },
        { h3: "Cargo.toml for Rust" },
        {
          title: "Cargo.toml",
          code: '[package.metadata.cargo-machete]\nignored = ["serde"]',
        },
        "A crate listed in `ignored` is never reported, which is how you keep a dependency that is only used by a macro or a build script rasp cannot see.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "These examples come from a small TypeScript package with an orphan file, an unused export, an unused type, an unused dependency and an import of a package it does not list, a Python package with an unused import and dead code, and a Rust crate with two unused dependencies.",
        { h3: "symbols (default)" },
        {
          code: "Unused files (1)\nsrc/legacy.ts\nUnused dependencies (1)\nleft-pad  package.json:7:22\nUnlisted dependencies (1)\nchalk  src/index.ts:3:19\nUnused exports (2)\nparsePrice  function  src/price.ts:5:17\nRegion      enum      src/price.ts:11:13\nUnused exported types (1)\nCurrency  type  src/price.ts:9:13",
        },
        "Python and Rust findings print one per line, in vulture's format:",
        {
          code: "app/cart.py:1: unused import 'os' (90% confidence)\napp/cart.py:10: unused function 'legacy_total' (60% confidence)\napp/cart.py:15: unreachable code after 'return' (100% confidence)\napp/cart.py:18: unused class 'Cart' (60% confidence)\napp/cart.py:21: unused attribute 'discount' (60% confidence)\napp/cart.py:23: unused method 'add' (60% confidence)\napp/cart.py:27: unused function 'fetch' (60% confidence)\napp/cart.py:3:8: DEP001 'yaml' imported but missing from the dependency definitions\npyproject.toml:4: DEP002 'click' defined as a dependency but not used in the codebase",
        },
        {
          code: "Cargo.toml:8: unused-dependency unused dependency 'serde' in [dependencies]\nCargo.toml:12: unused-dependency unused dependency 'tempfile' in [dev-dependencies]",
        },
        { h3: "compact" },
        "JS issues are grouped by file on one line. Python and Rust lines are the same as `symbols`.",
        {
          code: "Unused files (1)\nsrc/legacy.ts: src/legacy.ts\nUnused dependencies (1)\npackage.json: left-pad\nUnlisted dependencies (1)\nsrc/index.ts: chalk\nUnused exports (1)\nsrc/price.ts: parsePrice, Region\nUnused exported types (1)\nsrc/price.ts: Currency",
        },
        { h3: "json" },
        "One object with a key per language. The `js` value has knip's JSON shape: an `issues` array with one row per file and a list per issue type, each item with `name`, `line`, `col` and `pos`. The `python` and `rust` values are arrays of findings:",
        {
          code: '{\n  "rust": [\n    {\n      "file": "Cargo.toml",\n      "line": 8,\n      "col": null,\n      "last_line": 8,\n      "code": "unused-dependency",\n      "kind": "dependencies",\n      "name": "serde",\n      "message": "unused dependency \'serde\' in [dependencies]",\n      "confidence": null\n    }\n  ]\n}',
        },
        { h3: "markdown" },
        "A report with a heading and table per issue type, for a pull request comment or a job summary:",
        {
          lang: "markdown",
          code: "# Dead code report\n\n## rust (2)\n\n| Name | Kind | Location | Confidence |\n| :--- | :--- | :--- | :--- |\n| serde | dependencies | Cargo.toml:8 | - |\n| tempfile | dev-dependencies | Cargo.toml:12 | - |",
        },
        { h3: "codeclimate" },
        "A Code Climate JSON array that GitLab reads as a code quality report. JS errors are `major` and warnings `minor`. Python and Rust findings are `major`.",
        {
          code: '[\n  {\n    "type": "issue",\n    "check_name": "V201",\n    "description": "unreachable code after \'return\'",\n    "categories": [\n      "Bug Risk"\n    ],\n    "location": {\n      "path": "app/cart.py",\n      "lines": {\n        "begin": 15,\n        "end": 15\n      }\n    },\n    "fingerprint": "e29213902a7660d1627336a2dd261817",\n    "severity": "major"\n  }\n]',
        },
        { h3: "github-actions" },
        "Workflow commands that GitHub turns into annotations on the pull request:",
        {
          code: "::error file=src/legacy.ts,title=Unused files::src/legacy.ts\n::error file=src/price.ts,line=5,col=17,title=Unused exports::parsePrice\n::error file=src/index.ts,line=3,col=19,title=Unlisted dependencies::chalk\n::error file=package.json,line=7,col=22,title=Unused dependencies::left-pad\n::error file=Cargo.toml,line=8,endLine=8,title=unused-dependency::unused dependency 'serde' in [dependencies]",
        },
        { h3: "whitelist" },
        "A Python file that names every finding, so vulture style analysis treats them as used. `--make-whitelist` writes the same file without the unused dependency lines. In a project with other languages, add `--lang python` so the output stays valid Python.",
        {
          title: "whitelist.py",
          code: "os  # unused import (app/cart.py:1)\nlegacy_total  # unused function (app/cart.py:10)\n# unreachable code after 'return' (app/cart.py:15)\nCart  # unused class (app/cart.py:18)\n_.discount  # unused attribute (app/cart.py:21)\n_.add  # unused method (app/cart.py:23)\nfetch  # unused function (app/cart.py:27)\nyaml  # unused dependency (app/cart.py:3)\nclick  # unused dependency (pyproject.toml:4)",
        },
        { h3: "Exit codes" },
        {
          table: {
            head: ["Code", "Meaning"],
            rows: [
              [
                "`0`",
                "No issues, or only warnings, or no more than `--max-issues`, or `--no-exit-code` was given, or `--fix` ran.",
              ],
              ["`1`", "Issues were found."],
              [
                "`2`",
                "rasp could not run: a path that does not exist, or a config it cannot parse.",
              ],
            ],
          },
        },
        "With `--fix`, the report still lists what was found before the fix, rasp prints a line such as `rasp deadcode: removed 3 exports, 1 dependencies and 0 files` to stderr, and the exit code is `0`.",
      ],
    },
    {
      title: "Fixing",
      blocks: [
        "Run `--fix` on a clean git tree so you can review the result with `git diff`. In the TypeScript example it turned the unused exports into local declarations and dropped `left-pad`:",
        {
          lang: "diff",
          code: '-export function parsePrice(text: string) {\n+function parsePrice(text: string) {\n\n-export type Currency = "USD" | "EUR";\n+type Currency = "USD" | "EUR";\n\n-export enum Region {\n+enum Region {',
        },
        {
          callout:
            "`--fix` rewrites `package.json` with each object on its own lines, so a compact manifest comes back expanded. Run `rasp fmt package.json` afterwards if your formatter prefers another layout.",
        },
        "Unlisted dependencies, unresolved imports and Python findings are never changed. Files are deleted only with `--allow-remove-files`, and `--fix-type files --allow-remove-files` deletes them without the other JavaScript fixes. Rust fixes still apply; add `--lang js` to leave `Cargo.toml` alone.",
      ],
    },
    {
      title: "CI",
      blocks: [
        "`rasp deadcode` is not a built-in pipeline step. Add it as a task in `rasp.toml` so `rasp run` runs it with your other checks:",
        {
          code: '[tasks.deadcode]\nrun = "rasp deadcode --reporter github-actions"\ninputs = ["src/**", "package.json", "Cargo.toml", "pyproject.toml"]\n\n[pipelines.ci]\ntasks = ["check", "deadcode"]',
        },
        {
          code: "rasp run ci pipeline: 2 tasks, up to 14 at once\n✓ check 34ms\n✗ deadcode failed, exit 1, 36ms\n  ::error file=Cargo.toml,line=8,endLine=8,title=unused-dependency::unused dependency 'serde' in [dependencies]\n  ::error file=Cargo.toml,line=12,endLine=12,title=unused-dependency::unused dependency 'tempfile' in [dev-dependencies]\n✗ pipeline ci: 1 passed (0 cached), 1 failed, 0 skipped in 39ms",
        },
        "In GitHub Actions, `--reporter github-actions` puts each issue on the changed line. In GitLab, write `--reporter codeclimate` to a file and publish it as a `codequality` report. On a project with existing dead code, start with `--max-issues` set to today's count and lower it as you clean up.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp deadcode",
              text: "Analyze every language in the project.",
            },
            {
              command: "rasp deadcode --lang js --dependencies",
              text: "Check only that `package.json` matches what the code imports.",
            },
            {
              command: "rasp deadcode --lang js --production --strict",
              text: "Check production code only, with each workspace held to its own dependencies.",
            },
            {
              command: "rasp deadcode -W @acme/ui",
              text: "Report issues for one workspace of a monorepo.",
            },
            {
              command:
                "rasp deadcode --lang js --reporter json > deadcode.json",
              text: "Save knip compatible JSON for another tool.",
            },
            {
              command: "rasp deadcode --fix --fix-type exports,types",
              text: "Remove only unused `export` keywords, leaving dependencies and files alone.",
            },
            {
              command: "rasp deadcode --fix --allow-remove-files",
              text: "Remove unused exports and dependencies and delete unused files.",
            },
            {
              command: "rasp deadcode --lang python --min-confidence 80",
              text: "Report only Python findings vulture is most sure about.",
            },
            {
              command:
                "rasp deadcode --lang python --make-whitelist > whitelist.py",
              text: "Accept the current Python findings. The whitelist is picked up on the next run because it sits in the project.",
            },
            {
              command:
                "rasp deadcode --lang python --ignore-names 'visit_*' --ignore-decorators '@app.route'",
              text: "Skip visitor methods and route handlers that a framework calls.",
            },
            {
              command: "rasp deadcode --lang rust --fix",
              text: "Remove unused crates from `Cargo.toml`.",
            },
            {
              command: "rasp deadcode --max-issues 40",
              text: "Pass CI while there are 40 issues or fewer.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        {
          table: {
            head: ["Tool", "rasp equivalent", "How parity is checked"],
            rows: [
              [
                "knip",
                "`rasp deadcode --lang js`",
                "CI runs knip 6.56.2 with `--reporter json` on a single package and on a monorepo fixture and requires the same set of issues, with nothing reported by only one side.",
              ],
              [
                "vulture",
                "`rasp deadcode --lang python --no-deps`",
                "CI runs vulture 2.16 with default options, `--min-confidence 80` and `--sort-by-size` and requires identical output lines.",
              ],
              [
                "deptry",
                "the Python dependency checks",
                "Tested on fixtures for every rule except `DEP003`, and compared with deptry 0.25.1 on real projects. There is no automated comparison in CI.",
              ],
              [
                "cargo-machete",
                "`rasp deadcode --lang rust`",
                "Tested on a fixture for reporting and for `--fix`. There is no automated comparison with cargo-machete itself.",
              ],
            ],
          },
        },
        "One difference from the original tools: rasp exits `1` when vulture would exit `3`. A comment `# deptry: ignore` or `# deptry: ignore[DEP001]` on the line of an import turns the dependency checks off for it.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "Every binary in a script is reported as unlisted",
              "rasp finds the binaries a package provides in `node_modules`. Install dependencies before you run it, as you would for knip.",
            ],
            [
              "Files of a nested package are not checked",
              "A folder with its own `package.json` that lists dependencies or scripts is a separate project unless the root names it in `workspaces`. knip reports all its files as unused there. Run `rasp deadcode` in that folder, or add it to `workspaces`.",
            ],
            [
              "A test or config file is reported as unused",
              "Its plugin is off because the workspace does not list the package, or the file does not match the plugin's globs. Add the file to `entry` in your knip config.",
            ],
            [
              "A script of a Rails app is reported as unused",
              "In a folder with `config/application.rb` or `bin/rails`, the files directly in `app/javascript`, its `packs` and `entrypoints` folders, Stimulus controllers and the scripts of the asset pipeline are entry files. With `config/importmap.rb` every file in `app/javascript` is one. Add any other script that a view loads to `entry`.",
            ],
            [
              "An export that a framework uses is reported",
              "Add the file to `entry`, or set `includeEntryExports` per workspace. Exports of entry files are not reported by default.",
            ],
            [
              "A script of a PHP project is missing from the report",
              "In a project with a `composer.json` or a `.php` file at its root, pages load scripts that no other script imports. A module that a PHP file, a template or a `block.json` names is an entry file. A script without any import, export or top-level `require` is not reported, and neither are the files in `public` and `vendor`.",
            ],
            [
              "Python reports a function called by name or by a framework",
              "Use `--ignore-names`, `--ignore-decorators`, a `# noqa: V103` comment or a whitelist file.",
            ],
            [
              "`DEP001` for a package you did declare",
              "The import name differs from the distribution name. Map it with `package_module_name_map`.",
            ],
            [
              "`--lang python` prints nothing in a JS project",
              "Detection is skipped when you pass `--lang`, but Python still needs `.py` files under the paths you give.",
            ],
            [
              "`nothing to analyze`",
              "Neither the directory nor its subfolders have a `package.json`, Python project file, `.py` file or `Cargo.toml` that is not ignored. Pass the project folder or run from it.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/monorepos/", label: "Monorepos" },
    { href: "/docs/pipelines/", label: "Pipelines" },
    { href: "/docs/ci/", label: "CI" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
  ],
};

export default guide;
