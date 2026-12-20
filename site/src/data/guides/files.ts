import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Search and count",
  lead: "`rasp files` finds files and directories by name. It is a port of fd 10.5.2 built into rasp, with every fd flag and the same results, so you can search by regex, glob, extension, type, size or age and run a command on each match. On Windows, paths print with `/`, as in every rasp command; `--path-separator` still overrides it.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp files` walks the current directory, or the paths you give, in parallel and prints every entry whose name matches the pattern. With no pattern, every entry matches. The pattern is a regular expression unless you pass `--glob`, `--fixed-strings` or `--exact`.",
        "By default the pattern is matched against the file or directory name only. `--full-path` matches it against the whole absolute path instead.",
        "Matching is smart case: a pattern in lowercase matches any case, and a pattern with an uppercase letter is case sensitive. `-i` and `-s` force one or the other.",
        "The walk skips hidden entries and anything matched by `.gitignore` (inside a git repository), `.ignore`, `.fdignore`, `.raspignore`, and the global ignore files `fd/ignore` and `rasp/ignore` in your config directory (`~/.config` on Linux and macOS, `%APPDATA%` on Windows). Ignore files in parent directories apply too.",
        "`rasp files` does not read `rasp.toml`. Results are printed as they are found, so their order can change between runs. Use `--list-details` or pipe to `sort` when you need a stable order.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To find files by name, extension, type, size or modification time.",
            "To run a command on every match, one at a time with `--exec` or all at once with `--exec-batch`.",
            "To build file lists for scripts that respect the same ignore rules as the rest of rasp.",
          ],
        },
        "To search inside files, use [rasp grep](/docs/commands/grep/). To count lines, use [rasp loc](/docs/commands/loc/).",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Pattern" },
        {
          options: [
            {
              flag: "[pattern]",
              text: "A regular expression, or a glob with `--glob`. If it starts with a dash, put `--` first.",
              default: "match everything",
            },
            {
              flag: "[path]...",
              text: "Directories to search. When you give paths, the pattern must come first.",
              default: "the current directory",
            },
            {
              flag: "-g, --glob",
              text: "Treat the pattern as a glob, such as `'*.test.ts'`.",
            },
            {
              flag: "--regex",
              text: "Treat the pattern as a regex. This is the default and overrides `--glob`.",
            },
            {
              flag: "-F, --fixed-strings",
              text: "Treat the pattern as literal text, matched as a substring.",
            },
            {
              flag: "--exact",
              text: "Treat the pattern as literal text that must match the whole name.",
            },
            {
              flag: "--and <pattern>",
              text: "Add another pattern that must also match. Repeat it for more.",
            },
            {
              flag: "-p, --full-path",
              text: "Match against the full absolute path, not only the name.",
            },
            {
              flag: "-s, --case-sensitive / -i, --ignore-case",
              text: "Force case sensitive or case insensitive matching.",
              default: "smart case",
            },
          ],
        },
        { h3: "Filters" },
        {
          options: [
            {
              flag: "-e, --extension <ext>",
              text: "Only entries with this extension. Repeat it for more.",
            },
            {
              flag: "-t, --type <filetype>",
              text: "Only entries of a type: `f` file, `d` directory, `l` symlink, `x` executable, `e` empty, `s` socket, `p` pipe, `b` block device, `c` character device. Repeat it to allow several.",
            },
            {
              flag: "-E, --exclude <glob>",
              text: "Skip entries that match a glob. This wins over every other rule. Repeat it for more.",
            },
            {
              flag: "-S, --size <size>",
              text: "Filter by size, such as `+1m` (at least 1 MB), `-10k` (at most 10 KB) or `500b` (exactly).",
            },
            {
              flag: "--changed-within <date|dur>",
              text: "Only entries modified after a date or within a duration, such as `2weeks` or `2026-01-01`.",
            },
            {
              flag: "--changed-before <date|dur>",
              text: "Only entries modified before a date or longer ago than a duration.",
            },
            {
              flag: "-o, --owner <user:group>",
              text: "Filter by owner and group. Prefix a side with `!` to exclude it.",
            },
            {
              flag: "-d, --max-depth <depth>",
              text: "Descend at most this many levels.",
            },
            {
              flag: "--min-depth <depth> / --exact-depth <depth>",
              text: "Only show entries at least, or exactly, this deep.",
            },
            {
              flag: "--prune",
              text: "Do not descend into directories that match.",
            },
            {
              flag: "--ignore-contain <name>",
              text: "Skip directories that contain an entry with this name.",
            },
          ],
        },
        { h3: "Hidden and ignored files" },
        {
          options: [
            {
              flag: "-H, --hidden",
              text: "Include hidden files and directories.",
            },
            {
              flag: "-I, --no-ignore",
              text: "Include entries matched by `.gitignore`, `.ignore`, `.fdignore`, `.raspignore` or the global ignore file.",
            },
            {
              flag: "--no-ignore-vcs",
              text: "Include entries matched only by `.gitignore`.",
            },
            {
              flag: "--no-ignore-parent",
              text: "Do not read ignore files in parent directories.",
            },
            {
              flag: "--no-require-git",
              text: "Honor `.gitignore` even outside a git repository.",
            },
            {
              flag: "-u, --unrestricted",
              text: "Include hidden and ignored entries. The same as `--hidden --no-ignore`.",
            },
            {
              flag: "--ignore-file <path>",
              text: "Add an ignore file in `.gitignore` syntax.",
            },
            { flag: "-L, --follow", text: "Follow symlinked directories." },
            {
              flag: "--one-file-system",
              text: "Do not cross into another file system.",
            },
          ],
        },
        { h3: "Output" },
        {
          options: [
            { flag: "-a, --absolute-path", text: "Print absolute paths." },
            {
              flag: "-l, --list-details",
              text: "Print a long listing like `ls -l`, in a stable order.",
            },
            {
              flag: "--format <fmt>",
              text: "Print each result with a template, using the same placeholders as `--exec`.",
            },
            {
              flag: "-0, --print0",
              text: "Separate results with NUL bytes, for `xargs -0`.",
            },
            {
              flag: "--max-results <count>, -1",
              text: "Stop after this many results, or after the first.",
            },
            {
              flag: "-q, --quiet",
              text: "Print nothing. Exit `0` if anything matched and `1` if not.",
            },
            {
              flag: "-c, --color <when>",
              text: "`auto`, `always` or `never`. Colors follow `LS_COLORS`.",
              default: "`auto`",
            },
            {
              flag: "--strip-cwd-prefix[=<when>]",
              text: "Control the `./` prefix that `--exec`, `--exec-batch` and `--print0` add to relative paths.",
            },
          ],
        },
        { h3: "Running commands" },
        {
          options: [
            {
              flag: "-x, --exec <cmd>...",
              text: "Run a command for each result, in parallel. Put it last. Placeholders: `{}` path, `{/}` basename, `{//}` parent directory, `{.}` path without extension, `{/.}` basename without extension.",
            },
            {
              flag: "-X, --exec-batch <cmd>...",
              text: "Run a command once with every result as arguments.",
            },
            {
              flag: "--batch-size <size>",
              text: "Split `--exec-batch` into runs of at most this many arguments.",
              default: "`0`, no limit",
            },
            {
              flag: "-j, --threads <num>",
              text: "Threads for searching and running commands.",
              default: "the number of CPU cores, up to 64",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "`rasp files` has no table in `rasp.toml`. Control it with ignore files:",
        {
          list: [
            "`.raspignore` hides paths from `rasp files` and from every other rasp command.",
            "`.fdignore` hides paths from `rasp files` and `fd` only.",
            "`~/.config/rasp/ignore` or `~/.config/fd/ignore` hides paths in every project on your machine.",
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Each result is printed on its own line, relative to the current directory. Directories end with a slash:",
        {
          code: "$ rasp files\nsrc/\nsrc/cart.py\nsrc/cart.ts\nsrc/checkout.ts\ntests/\ntests/cart.test.ts\nFound 6 files in 5ms",
        },
        "The last line goes to stderr and only when stderr is a terminal, so `rasp files | xargs ...` and redirects get the paths alone. `--quiet` drops it.",
        {
          table: {
            head: ["Code", "Meaning"],
            rows: [
              [
                "`0`",
                "The search ran. This includes a search that found nothing, unless you pass `--quiet`.",
              ],
              [
                "`1`",
                "An error, such as an invalid regex, or no results with `--quiet`.",
              ],
              ["`2`", "An unknown flag or a bad argument."],
            ],
          },
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp files cart",
              text: "Find every file and directory whose name contains `cart`.",
            },
            {
              command: "rasp files -g '*.test.ts'",
              text: "Find test files with a glob.",
            },
            { command: "rasp files -e py", text: "List every Python file." },
            { command: "rasp files -t d", text: "List directories only." },
            {
              command: "rasp files -H ci",
              text: "Include hidden paths, such as `.github/workflows/ci.yml`.",
            },
            {
              command: "rasp files -u -e txt",
              text: "Include files that `.gitignore` or `.raspignore` hide.",
            },
            {
              command: "rasp files -p 'src/.*\\.ts$'",
              text: "Match against the full path to find TypeScript files under `src`.",
            },
            {
              command: "rasp files -E tests -e ts",
              text: "Find TypeScript files outside `tests`.",
            },
            {
              command: "rasp files -e ts --format '{/.}'",
              text: "Print only the base name of each match, without its extension.",
            },
            {
              command: "rasp files -e ts -X wc -l",
              text: "Count lines in every TypeScript file with one `wc` call.",
            },
            {
              command: "rasp files -0 -e ts | xargs -0 echo",
              text: "Pass results safely to `xargs`, even with spaces in names.",
            },
            {
              command: "rasp files cart --changed-within 1h",
              text: "Find matching files modified in the last hour.",
            },
            {
              command: "rasp files -q cart && echo found",
              text: "Use the exit code to check whether anything matches.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp files` replaces fd. It is a port of fd 10.5.2 with every flag, and CI runs a parity suite that executes the real fd 10.5.2 on the same fixture for each flag and compares the sorted results and exit codes. A separate test checks that `.raspignore` is honored.",
        "The differences from fd are intended: `.raspignore` is read next to `.fdignore`, `rasp/ignore` is read next to `fd/ignore`, and help and errors name `rasp files`.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "A file is missing from the results",
              "It is probably hidden or ignored. Try `-H`, then `-u`. Check `.raspignore` and your global ignore file.",
            ],
            [
              "Results come out in a different order",
              "The walk is parallel. Pipe to `sort`, or use `-l` for a stable listing.",
            ],
            [
              "`[rasp error]: regex parse error`",
              "The pattern is not a valid regex. Use `-F` or `--exact` for literal text, or `-g` for a glob.",
            ],
            [
              "There is no `--json` flag",
              "fd has none either. Use `--format`, `-0` or `--exec` to shape the output.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/grep/", label: "rasp grep" },
    { href: "/docs/commands/loc/", label: "rasp loc" },
    { href: "/docs/raspignore/", label: ".raspignore" },
  ],
};

export default guide;
