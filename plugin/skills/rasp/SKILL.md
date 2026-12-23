---
name: rasp
description: Keep code clean with rasp. Use after editing files, before finishing a task, when asked to lint, format, spell check or fix code, or when a rasp hook reports findings.
---

# rasp

rasp is one binary that checks, formats and lints every language in this project. Prefer it over separate linters and formatters.

## When you edit files

Run these on the files you changed, with their paths in place of `--changed`, or as they are for everything changed since HEAD:

```sh
rasp lint --fix --changed
rasp check --fix --changed
rasp fmt --changed
```

All three write files and apply only safe fixes. Each command prints what is left.

## Fix what is left

Findings read `path:line:column rule message`. The rule id says which command found it and how to look it up:

- `ruff/F401` comes from `rasp lint`. Explain it with `rasp lint --explain F401`.
- `oxlint/eslint/no-debugger` comes from `rasp lint`. The message says what to change.
- An id with no slash, such as `debug-leftovers`, comes from `rasp check`. Explain it with `rasp explain debug-leftovers`.

Fix the code by hand. If a finding is a deliberate exception, silence that one line and that one rule, and tell the user:

- `rasp check`: a comment with `rasp-ignore debug-leftovers`
- `ruff`: `# noqa: F401`
- `oxlint`: `// oxlint-disable-next-line no-debugger` on the line above

To change a rule for more than one line, use the `rasp-config` skill. Do not turn a rule off to finish a task.

## Before you finish

Do not finish while any of these reports an error:

```sh
rasp fmt --check --changed
rasp lint --changed
rasp check --changed
```

rasp hooks report the same findings, and end with `+N more` when the list is cut. Fix every listed error, then run these commands to see the rest.

## MCP

When the `rasp` MCP server is connected, use its tools instead of the commands above. Call `context` for a project summary. After edits call `check`, `lint` and `format` with the `paths` you changed, or with `changed: true`. `fix`, `format` and `lint` with `fix: true` write files: pass `dry_run: true` first to see the diff. Call `spell` and `deadcode` when asked about misspellings or unused code, `audit` when asked about the speed, accessibility or SEO of a site (build it first), and `explain` for a rule. Read `rasp://rules` and `rasp://config` for the rule catalog and the active configuration.
