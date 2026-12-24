---
name: rasp-config
description: Write or change rasp.toml. Use when asked to configure rasp, turn a rasp rule on or off, exclude files from rasp, or change what the rasp git hooks or CI pipeline run.
---

# Configure rasp

rasp works without a config file. Add a key only when a default does not fit, and never repeat a default.

## Find the right file

`rasp.toml` holds the rules of `rasp check`, git hooks, tasks and pipelines. Everything else stays in the config its own tool reads:

- ruff rules: `ruff.toml`, or `[tool.ruff]` in `pyproject.toml`
- oxlint rules: `.oxlintrc.json`. rasp does not read ESLint configs
- formatting: the Prettier config, `biome.json` or `.editorconfig` the project has. A key under `[fmt]` in `rasp.toml` wins over all of them
- spelling: `typos.toml`
- files no command should read: `.raspignore`, in `.gitignore` syntax

## Write it

List the rules of `rasp check` and their levels, and read about one of them:

```sh
rasp rules
rasp explain max-lines
```

Every key below is valid. Copy only the ones you need:

```toml
preset = "recommended"

[files]
exclude = ["generated/**"]

[rules]
no-crlf = "error"
max-lines = { level = "warn", max = 600 }

[[overrides]]
files = ["scripts/**"]
rules = { debug-leftovers = "off" }

[[hooks.pre-commit.commands]]
run = "rasp fmt {staged_files}"
glob = ["*.ts", "*.py"]

[tasks.test]
run = "npm test"

[pipelines.ci]
tasks = ["check", "fmt", "lint", "test"]
```

- When a rule is wrong for some files, add an `[[overrides]]` entry for those paths. Do not turn it off for the whole project.
- `preset = "strict"` turns every rule on. Ask before using it in an existing project.
- For a key that is not listed here, run `rasp schema` and look it up. rasp rejects keys it does not know.

## Check it

```sh
rasp schema validate rasp.toml
rasp tasks
rasp check
```

After changing a hook, run `rasp hooks install`.
