---
name: rasp
description: Keep code clean with rasp. Use after editing files, before finishing a task, when asked to lint, format, spell check or fix code, or when a rasp hook reports findings.
---

# rasp

rasp is one binary that checks, formats and lints every language in this project. Prefer it over separate linters and formatters.

## When you edit files

1. Run `rasp check <paths>` on the files you changed, or `rasp check --changed` for everything changed since HEAD.
2. Run `rasp check --fix <paths>` to apply safe fixes, then check again.
3. For each remaining finding, run `rasp explain <rule>` and fix the code by hand.
4. Run `rasp fmt <paths>` to format, and `rasp lint <paths>` for Python, JavaScript and TypeScript lint rules.

## Before you finish

Run `rasp check --changed`. Do not finish while it reports errors. If a finding is a false positive, configure the rule in `rasp.toml` instead of working around it.

## Findings from hooks

rasp hooks report findings as `path:line:column rule message`, one per line, followed by `+N more` when the list is cut. Fix every listed error, then run `rasp check --changed` to see the rest.

## MCP

When the `rasp` MCP server is connected, call `context` for a project summary, `check` after edits, `fix` for safe autofixes and `explain` for a rule. Read `rasp://rules` and `rasp://config` for the rule catalog and the active configuration.

## Configuration

Settings live in `rasp.toml`. Run `rasp schema` for the full schema and `rasp rules` for every rule with its levels.
