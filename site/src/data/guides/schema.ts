import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Validate",
  lead: "`rasp schema validate` checks JSON, JSONC, JSON5, YAML and TOML files against JSON Schema and points each error at the line of the offending key. The schema can come from the file itself, from globs in `rasp.toml`, from typed rules you write in `rasp.toml`, or from the SchemaStore catalog. `rasp schema` on its own prints the schema of `rasp.toml`.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp schema validate` walks the project from its root, or the paths you give, and picks up every file with a data extension: `.json`, `.jsonc`, `.json5`, `.yaml`, `.yml`, `.toml`, `.webmanifest`, `.har`, `.geojson`, names ending in `rc`, and `composer.lock`. Files matched by a mapping or rule glob are picked up whatever their extension. Hidden files are included. `.gitignore` and `.ignore` are honored, and `.git`, `.rasp` and `node_modules` are always skipped.",
        "For each file it looks for a schema in this order:",
        {
          numbered: [
            "`--schema`, which applies one schema to every file and skips the rest of this list.",
            "`[[schema.mappings]]` and `[[schema.rules]]` in `rasp.toml` whose `files` globs match. A file can match several, and it is checked against each.",
            "A reference in the file: a top-level `$schema` key in JSON, YAML or TOML, a `# yaml-language-server: $schema=...` comment in YAML, or a `#:schema ...` comment in TOML. Relative paths resolve from the file's directory. Meta-schema URLs from json-schema.org are ignored. `discover = false` turns this step off.",
            "The SchemaStore catalog, when `catalog` is set: the first entry whose `fileMatch` globs match the path wins.",
          ],
        },
        "`rasp.toml` and `.rasp.toml` are also checked against rasp's own schema, whatever the steps above find, so a reference inside them is not followed.",
        "Files with no schema are skipped silently, unless you named them on the command line, in which case you get a `schema-missing` warning.",
        "Validation uses the `jsonschema` crate with format checks on, so `email`, `uri`, `date-time` and the other formats are enforced. The draft comes from the schema's own `$schema` and defaults to 2020-12; draft 4, 6, 7 and 2019-09 schemas work too. YAML files with several documents are checked document by document, and JSONC and JSON5 comments and trailing commas are accepted.",
        "Remote schemas, and every `$ref` they reach, are downloaded once and cached under `.rasp/cache/schemas` in the project. Later runs read the cache. `--refresh` downloads them again, and `--offline` never touches the network.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To check config files that already point at a schema, such as `package.json`, `tsconfig.json`, GitHub workflows, or your own service definitions.",
            "To give your own YAML or TOML config a schema without writing JSON Schema by hand, through typed rules in `rasp.toml`.",
            "In CI and pre-commit hooks, so a typo in a deploy file fails before it ships.",
          ],
        },
        "It checks structure and values, not meaning. For `.env` files use [rasp env](/docs/commands/env/). For JSON and TOML that only needs to parse, the `json-syntax` and `toml-syntax` rules in [rasp check](/docs/commands/check/) are enough.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "rasp schema validate" },
        {
          options: [
            {
              flag: "[PATHS]...",
              text: "Files or directories to validate.",
              default: "every file in the project that has a schema",
            },
            {
              flag: "--schema <SCHEMA>",
              text: "Validate every file against this schema path or URL, ignoring mappings, rules, `$schema` and the catalog.",
            },
            {
              flag: "--offline",
              text: "Never download. Remote schemas must already be in `.rasp/cache/schemas`, or the run fails.",
            },
            {
              flag: "--refresh",
              text: "Download remote schemas again instead of using the cache.",
            },
            {
              flag: "--show-values",
              text: "Print the offending value in each message. Values of secret-looking keys stay masked.",
            },
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `compact`, `json`, `sarif`, `github`, `junit` or `gitlab`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--deny-warnings",
              text: "Exit `1` on warnings, such as a named file with no schema.",
            },
            {
              flag: "-q, --quiet",
              text: "Print only the problem count, without findings or the timing line. `json`, `sarif`, `junit` and `gitlab` print in full, and `github` keeps its annotations.",
            },
            {
              flag: "--config <CONFIG>",
              text: "Use this `rasp.toml`. Its directory becomes the project root.",
            },
          ],
        },
        { h3: "rasp schema" },
        "With no subcommand, `rasp schema` prints the JSON Schema for `rasp.toml` that ships inside the binary and exits `0`.",
        "The schema is generated from the types rasp reads `rasp.toml` with, so editors that load it complete and check every key. Make `#:schema https://raw.githubusercontent.com/pulkitxm/rasp/main/schema/rasp.schema.json` the first line of `rasp.toml` to point Taplo or Even Better TOML at it.",
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings live under `[schema]` in `rasp.toml`:",
        {
          code: '[schema]\ncatalog = true\ndiscover = true\nexclude = ["fixtures/**"]\n\n[[schema.mappings]]\nfiles = ["deploy/*.yaml"]\nschema = "schemas/service.json"\n\n[[schema.rules]]\nname = "app config"\nfiles = "config/app.yaml"\nstrict = true\n\n[schema.rules.shape]\nname = "string"\nregion = "string?"\nreplicas = { type = "int", min = 1, max = 10 }\nmode = { type = "enum", values = ["blue", "green"] }',
        },
        {
          defs: [
            [
              "`catalog`",
              "`true` uses the SchemaStore catalog at `https://www.schemastore.org/api/json/catalog.json`. A string uses your own catalog from a URL or a path. Off by default.",
            ],
            [
              "`discover`",
              "Read `$schema` keys and schema comments from files. Default: `true`.",
            ],
            [
              "`exclude`",
              "Globs for files never to validate. A glob without a slash matches at any depth.",
            ],
            [
              "`[[schema.mappings]]`",
              "`files` (a glob or a list) and `schema` (a path relative to the root, or a URL).",
            ],
            [
              "`[[schema.rules]]`",
              "`name` (shown in messages), `files`, `strict` (reject unknown top-level keys) and a `shape` of typed fields. The [schema validation guide](/docs/schemas/) lists every type and option.",
            ],
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Each error names the JSON pointer of the value, what is wrong, and the schema that said so. Values are masked as `***` unless you pass `--show-values`, apart from findings in `rasp.toml` itself, which always show the value:",
        {
          code: 'services/billing.json\n       4:1  error  /port: *** is greater than the maximum of 65535 (../schemas/service.json)  schema\n\nservices/search.yaml\n       4:1  error  /owner: *** is not a "email" (../schemas/service.json)  schema\n\n✗ 2 errors and 0 warnings in 2 files\nChecked 2 files in 2ms',
        },
        {
          table: {
            head: ["Rule", "Level", "Reported when"],
            rows: [
              ["`schema`", "error", "A value does not match the schema."],
              [
                "`schema-parse`",
                "error",
                "The file does not parse, with the line of the problem.",
              ],
              [
                "`schema-load`",
                "error",
                "The schema cannot be read, downloaded or compiled.",
              ],
              [
                "`schema-missing`",
                "warning",
                "A file you named has no schema.",
              ],
            ],
          },
        },
        "The exit code is `0` without errors, `1` with errors (or warnings with `--deny-warnings`), and `2` when the run cannot start, for example when `--offline` is set and the catalog is not cached.",
      ],
    },
    {
      title: "CI and git hooks",
      blocks: [
        "The built-in `schema` task runs `rasp schema validate` in a [pipeline](/docs/pipelines/). If you use the SchemaStore catalog, cache `.rasp/cache` between CI runs so schemas are not downloaded every time.",
        "In a [pre-commit hook](/docs/hooks/), validate only the staged data files:",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "schemas"\nrun = "rasp schema validate {staged_files}"\nglob = ["*.json", "*.yaml", "*.yml", "*.toml"]',
        },
        "Staged files that no schema covers produce `schema-missing` warnings, which do not fail the hook unless you add `--deny-warnings`.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp schema validate",
              text: "Validate every file in the project that has a schema.",
            },
            {
              command: "rasp schema validate services deploy/web.yaml",
              text: "Validate a directory and one file.",
            },
            {
              command:
                "rasp schema validate config/plain.json --schema schemas/service.json",
              text: "Check a file against a schema it does not reference.",
            },
            {
              command: "rasp schema validate --show-values",
              text: "Print offending values, except for secret-looking keys.",
            },
            {
              command: "rasp schema validate --offline",
              text: "Validate with cached schemas only, for air-gapped runs.",
            },
            {
              command: "rasp schema validate --refresh",
              text: "Download remote schemas again after they change upstream.",
            },
            {
              command: "rasp schema validate --format sarif > schema.sarif",
              text: "Write a SARIF report for code scanning.",
            },
            {
              command: "rasp schema > rasp.schema.json",
              text: "Save the bundled `rasp.toml` schema to a file.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp schema validate` does the job of a JSON Schema CLI such as ajv-cli or check-jsonschema, for JSON, YAML and TOML in one run, with SchemaStore lookups and Zod-style rules on top. There is no parity suite against another validator. The engine is the Rust `jsonschema` crate.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "`$schema` is reported as an additional property",
              'A schema with `additionalProperties: false` also rejects the `$schema` key that points at it. Add `"$schema": { "type": "string" }` to its properties.',
            ],
            [
              "A file is not checked",
              "It has no schema. Name it on the command line to get a `schema-missing` warning, add a mapping, or turn on `catalog`.",
            ],
            [
              "`.raspignore` does not hide a file",
              "Schema validation reads `.gitignore` and `.ignore`, not `.raspignore`. Use `[schema] exclude`.",
            ],
            [
              "`... is not cached and --offline is set`",
              "Run once without `--offline` to fill `.rasp/cache/schemas`, or cache that directory in CI.",
            ],
            [
              "The first catalog run is slow",
              "The catalog and each matched schema are downloaded once. Later runs read the cache.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/schemas/", label: "Schema validation guide" },
    { href: "/docs/commands/env/", label: "rasp env" },
    { href: "/docs/configuration/", label: "Configuration" },
    { href: "/docs/pipelines/", label: "Pipelines" },
  ],
};

export default guide;
