import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Hooks and monorepos",
  lead: "`rasp new package` creates a new package in your monorepo from a TypeScript, Python or Rust template and registers it in the workspace config. It picks the template, the directory and the name scope from what the workspace already has, so the new package looks like its neighbors.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp loads the workspace the same way [rasp workspaces](/docs/commands/workspaces/) does. Then it decides four things:",
        {
          numbered: [
            "The template. With `--template` it uses that. Otherwise it infers one: `ts` for a pnpm, npm, yarn or bun workspace, `rust` for a Cargo workspace, `py` for a uv workspace. If the workspace has more than one of these, you must pass `--template`.",
            "The name. For `ts`, a name without a scope gets the scope most packages share, so `icons` becomes `@acme/icons` in a workspace of `@acme/*` packages. Rust and Python names cannot contain a slash.",
            "The directory. With `--dir` it uses that path, relative to the workspace root. Otherwise it takes the first member pattern that ends in `/*` or `/**`, such as `packages/*`, and puts the package there. With no such pattern it uses `packages/<name>` for `ts` and `py`, and `crates/<name>` for `rust`.",
            "Whether to register it. If the directory already matches the member globs, the config is left alone. Otherwise the directory is added to pnpm-workspace.yaml, package.json `workspaces`, Cargo.toml `[workspace] members` or `[tool.uv.workspace] members`.",
          ],
        },
        "It refuses to run when a package with the same name exists, or when the target directory exists and is not empty.",
      ],
    },
    {
      title: "Templates",
      blocks: [
        {
          table: {
            head: ["Template", "Files", "Details"],
            rows: [
              [
                "`ts`",
                "`package.json`, `tsconfig.json`, `src/index.ts`",
                "A private ES module with `exports` and `types` pointing at `src/index.ts`. The tsconfig extends the root `tsconfig.base.json` or `tsconfig.json` when one exists, and otherwise sets strict ES2022 options with bundler resolution.",
              ],
              [
                "`rust`",
                "`Cargo.toml`, `src/lib.rs`",
                "A library crate. `version` and `edition` use `.workspace = true` when `[workspace.package]` sets them, or fall back to `0.1.0` and `2024`. `license`, `rust-version`, `repository` and `authors` are inherited when the workspace sets them. `lib.rs` has one constant and one test.",
              ],
              [
                "`py`",
                "`pyproject.toml`, `src/<module>/__init__.py`, `src/<module>/py.typed`",
                "A hatchling project with the root's `requires-python`, or `>=3.10` when the root has none. The module name is the package name with dashes turned into underscores.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "<NAME>",
              text: "The package name, such as `web` or `@acme/web`.",
            },
            {
              flag: "--template <TEMPLATE>",
              text: "`ts`, `py` or `rust`.",
              default: "inferred from the workspace",
            },
            {
              flag: "--dir <DIR>",
              text: "Where to create the package, relative to the workspace root.",
              default:
                "the first `dir/*` member pattern, then `packages/` or `crates/`",
            },
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "rasp prints the package name and directory, every file it wrote, and what it did with the workspace config:",
        {
          code: "created @acme/icons in packages/icons\n  packages/icons/package.json\n  packages/icons/tsconfig.json\n  packages/icons/src/index.ts\npackages/icons is already covered by the workspace globs",
        },
        {
          code: "created @acme/docs in tools/docs\n  tools/docs/package.json\n  tools/docs/tsconfig.json\n  tools/docs/src/index.ts\nadded tools/docs to pnpm-workspace.yaml",
        },
        "The exit code is `0` on success and `2` on any error, such as a duplicate name, a non-empty directory or a workspace that does not match the template.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp new package icons",
              text: "Create a package with the inferred template, scope and directory.",
            },
            {
              command: "rasp new package @acme/forms --template ts",
              text: "Create a TypeScript package with an explicit scope, which you need in a mixed workspace.",
            },
            {
              command: "rasp new package docs --dir tools/docs",
              text: "Create a package outside the member globs. rasp adds `tools/docs` to the workspace config.",
            },
            {
              command: "rasp new package parser --template rust",
              text: "Create a library crate in the Cargo workspace.",
            },
            {
              command: "rasp new package data-tools --template py",
              text: "Create a uv workspace member with the module `data_tools`.",
            },
          ],
        },
        "Run `rasp workspaces` afterwards to see the new package in the graph.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "`this workspace mixes several package managers`",
              "The workspace has more than one of JS, Cargo and uv. Pass `--template`.",
            ],
            [
              "`this workspace has no Cargo workspace config to add the package to`",
              "The template you chose has no matching workspace in this repository. Add the workspace config first, or pick another template.",
            ],
            [
              "`the workspace already has a package named ...`",
              "Pick another name. The check uses the full name, including the scope rasp would add.",
            ],
            [
              "`... already exists and is not empty`",
              "Choose another `--dir`, or empty the directory.",
            ],
          ],
        },
        "Go and Nx workspaces are read by rasp but cannot get new packages this way. Dependencies are not added for you; edit the new manifest after it is created.",
      ],
    },
  ],
  related: [
    { href: "/docs/monorepos/", label: "Monorepos" },
    { href: "/docs/commands/workspaces/", label: "rasp workspaces" },
  ],
};

export default guide;
