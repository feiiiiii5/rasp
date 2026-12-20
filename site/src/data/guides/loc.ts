import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Search and count",
  lead: "`rasp loc` counts files, lines, code, comments and blank lines per language. It is a port of tokei 15 built into rasp, so it takes the same flags, reads the same config files and prints the same numbers. On Windows, file names print with `/`, as in every rasp command.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp walks the paths you give it, or the current directory, in parallel. Each file is matched to a language by its extension, file name or shebang, then read line by line with that language's comment and string syntax. A line with any code on it counts as code, a line that only holds a comment counts as a comment, and an empty line counts as a blank.",
        "Code embedded in another language, such as a TypeScript fence in Markdown or a script block in HTML, is counted under the host language and listed as a child of it. `--compact` hides those children.",
        "Ignore files are honored the way tokei honors them: `.gitignore`, `.ignore`, `.tokeignore` and `.raspignore`, in the directory and in parent directories. Hidden files are skipped unless you pass `--hidden`.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To see how big a project is and which languages it is made of.",
            "To track code size over time in CI, using `--output json` and comparing runs.",
            "To feed per-file counts to another tool with `--streaming json`.",
          ],
        },
        "It does not measure complexity or find duplicated code. Use it for size, not quality.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Choosing files" },
        {
          options: [
            {
              flag: "[input]...",
              text: "Files or directories to count.",
              default: "the current directory",
            },
            {
              flag: "-e, --exclude <EXCLUDE>",
              text: "Skip files and directories that match a gitignore-style pattern. Repeat it for more patterns.",
            },
            {
              flag: "-t, --types <TYPES>",
              text: "Only count these languages, separated by commas, such as `-t TypeScript,Python`. Names are the ones `--languages` prints.",
            },
            {
              flag: "--hidden",
              text: "Count hidden files and directories too.",
            },
            {
              flag: "--no-ignore",
              text: "Ignore no files at all. Implies the three flags below.",
            },
            {
              flag: "--no-ignore-parent",
              text: "Do not read ignore files from parent directories.",
            },
            {
              flag: "--no-ignore-dot",
              text: "Do not read `.ignore`, `.raspignore` and `.tokeignore` files.",
            },
            {
              flag: "--no-ignore-vcs",
              text: "Do not read `.gitignore` and other version control ignore files.",
            },
          ],
        },
        { h3: "Shaping the output" },
        {
          options: [
            {
              flag: "-f, --files",
              text: "List every file under its language with its own counts.",
            },
            {
              flag: "-s, --sort <SORT>",
              text: "Sort languages by `files`, `lines`, `blanks`, `code` or `comments`, largest first.",
            },
            {
              flag: "-r, --rsort <RSORT>",
              text: "Sort by the same columns, smallest first.",
            },
            {
              flag: "-C, --compact",
              text: "Do not print the embedded languages under each language.",
            },
            {
              flag: "-n, --num-format <NUM_FORMAT>",
              text: "Print numbers as `plain` (1234), `commas` (1,234), `dots` (1.234) or `underscores` (1_234). Not allowed with `--output`.",
              default: "`plain`",
            },
            {
              flag: "-c, --columns <COLUMNS>",
              text: "Set the width of the terminal table.",
            },
            {
              flag: "-v, --verbose",
              text: "Repeat to log more. Once prints files with an unknown extension.",
            },
          ],
        },
        { h3: "Machine output" },
        {
          options: [
            {
              flag: "-o, --output <OUTPUT>",
              text: "Print the whole result as `json` or `yaml` instead of a table.",
            },
            {
              flag: "--streaming <STREAMING>",
              text: "Print one record per file as it is counted, as `simple` columns or `json` lines. Use it for very large trees or to pipe into other tools.",
            },
            {
              flag: "-i, --input <file_input>",
              text: "Load a result saved with `--output`, from a path or from `stdin`, and add it to this run.",
            },
            {
              flag: "-l, --languages",
              text: "Print every supported language with its extensions, then exit.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings go in a `[loc]` table in `rasp.toml`. Flags on the command line win over it. rasp also reads `tokei.toml` or `.tokeirc` from the current directory, your home directory and your config directory, so an existing tokei setup keeps working. `[loc]` wins over those files.",
        {
          code: '[loc]\nexclude = ["vendor", "*.generated.ts"]\ntypes = ["TypeScript", "Python", "Rust"]\nsort = "code"\nhidden = false\ntreat_doc_strings_as_comments = true',
        },
        {
          defs: [
            [
              "`exclude`",
              "Patterns to skip, like `--exclude`. Added to the ones you pass on the command line.",
            ],
            ["`types`", "Languages to count, like `--types`."],
            [
              "`sort`",
              "Default sort column: `files`, `lines`, `blanks`, `code` or `comments`.",
            ],
            ["`hidden`", "Count hidden files, like `--hidden`."],
            ["`columns`", "Table width, like `--columns`."],
            [
              "`no_ignore`, `no_ignore_parent`, `no_ignore_dot`, `no_ignore_vcs`",
              "The same as the matching flags.",
            ],
            [
              "`treat_doc_strings_as_comments`",
              "Count documentation strings as comments instead of code, as tokei does with the same key.",
            ],
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "The default output is a table with one row per language and a total. In a small project with one TypeScript file, one Python file and a README it looks like this:",
        {
          code: "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n Language              Files        Lines         Code     Comments       Blanks\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n Markdown                  1            7            0            5            2\n Python                    1            4            3            1            0\n TypeScript                1            6            4            1            1\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\n Total                     3           17            7            7            3\n━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━\nCounted 3 files in 4ms",
        },
        "The last line, with the file count and how long it took, goes to stderr and only when stderr is a terminal, so a redirected table stays the same. `--output` formats and `--streaming` never print it.",
        "`--output json` prints an object keyed by language. Each value has `code`, `comments`, `blanks`, a `reports` array with one entry per file, and `children` for embedded languages. A `Total` key sums them all.",
        "The exit code is `0` on success. A path that does not exist prints `Error: 'nope' not found.` and exits `1`.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp loc", text: "Count the whole project." },
            {
              command: "rasp loc src -f -s code",
              text: "List every file under `src`, biggest languages first.",
            },
            {
              command: "rasp loc -t TypeScript,Python -C",
              text: "Count only TypeScript and Python, without embedded code.",
            },
            {
              command: "rasp loc -e tests -e '*.snap'",
              text: "Leave tests and snapshots out of the count.",
            },
            {
              command: "rasp loc -o json > loc.json",
              text: "Save the counts as JSON for a CI artifact or a later comparison.",
            },
            {
              command:
                "rasp loc --streaming json | jq -s 'sort_by(.stats.stats.code) | reverse | .[0:10] | map(.stats.name)'",
              text: "Stream one JSON line per file and print the ten files with the most code.",
            },
            {
              command: "rasp loc -n commas",
              text: "Print large numbers with thousands separators.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp loc` replaces tokei. It is a port of tokei 15 with every flag, every language and the same output, checked in CI by a parity suite that runs the real `tokei` 15.0.0 on the same fixtures and compares the results. If you call tokei in scripts, `rasp loc` takes the same arguments.",
        "The one addition is that `.raspignore` files and the `[loc]` table in `rasp.toml` apply, so the count skips what the rest of rasp skips.",
      ],
    },
  ],
  related: [
    { href: "/docs/commands/grep/", label: "rasp grep" },
    { href: "/docs/commands/files/", label: "rasp files" },
    { href: "/docs/raspignore/", label: ".raspignore" },
    { href: "/docs/configuration/", label: "Configuration" },
  ],
};

export default guide;
