---
name: rasp-setup
description: Set rasp up in a repository, or move a repository to rasp from ESLint, Prettier, Biome, Ruff, Black, isort, Flake8, husky, lint-staged, lefthook or pre-commit. Use when asked to add, adopt or migrate to rasp.
---

# Set rasp up

Do not start by writing a `rasp.toml`: rasp works without one. Do not delete an old tool or its config until rasp gives the same answer and the user agrees.

## 1. See what rasp finds

These change nothing:

```sh
rasp check
rasp lint
rasp fmt --check
```

## 2. Keep the configs rasp reads

Leave these where they are, and do not copy them into `rasp.toml`:

- `rasp fmt` reads Prettier configs, the formatter settings in `biome.json`, and `.editorconfig`
- `rasp fmt` and `rasp lint` read `ruff.toml` and `[tool.ruff]`
- `rasp lint` reads `.oxlintrc.json`
- `rasp spell` reads `typos.toml`

## 3. Import the configs rasp does not read

ESLint settings go to `.oxlintrc.json`. Black, isort and Flake8 settings go to ruff's config:

```sh
rasp config migrate --dry-run
rasp config migrate
```

- Tell the user about every line that says `not imported`.
- An `eslint.config.*` file needs Node and the project's dependencies installed first.
- Lint rules in `biome.json` are not imported. Add the oxlint rule with the same meaning to `.oxlintrc.json` for each one, and list the ones that have none.

## 4. Compare

Run the old tool and rasp on the same commit and explain each difference. Commit a first `rasp fmt` of the whole repository on its own, and only when the user wants it.

## 5. Move git hooks

Only when the project has hooks. Show the user the tables the first command prints. The second one writes them to `rasp.toml` and deletes the old hook config, so run it once the user agrees:

```sh
rasp hooks migrate --dry-run
rasp hooks migrate --remove-sources
rasp hooks install
rasp hooks list
```

## 6. Move CI

`rasp run ci` runs the `check`, `fmt` and `lint` tasks. Make it pass before you add a workflow for GitHub Actions:

```sh
rasp run ci
rasp init --ci github
```

## 7. Remove the old tools

When the user agrees, delete the old configs that were fully imported:

```sh
rasp config migrate --remove-sources
```

Then remove the old packages, scripts and CI jobs by hand, and run `rasp run ci` again.
