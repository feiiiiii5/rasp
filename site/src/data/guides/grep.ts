import type { CommandGuide } from "../commands";
import { version } from "../site";

const guide: CommandGuide = {
  group: "Search and count",
  lead: "`rasp grep` searches file contents with a regular expression. It is ripgrep 16 compiled into rasp, with ripgrep's own engine and flag parser, so every `rg` flag works and the output is the same. The only differences are that `.raspignore` files are honored, so a search skips what the rest of rasp skips, and that paths print with `/` on Windows too, as in every rasp command; `--path-separator` still overrides it.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp grep` hands its arguments to the ripgrep 16.0.0 code built into the binary. Nothing is translated or reinterpreted: the pattern syntax, flag names, defaults, output and exit codes are ripgrep's. `rasp grep --help` prints ripgrep's own help, and `rasp grep -V` prints `rasp grep " +
          version +
          " (ripgrep 16.0.0)`.",
        "The search walks the current directory, or the paths you give, in parallel. It skips hidden files and directories, binary files, and anything matched by `.gitignore`, `.ignore`, `.rgignore` or `.raspignore`, including those files in parent directories. A path you name on the command line is always searched, even if an ignore rule matches it.",
        "Patterns use Rust regex syntax by default. `-P` switches to PCRE2 for look-around and backreferences. A pattern with no uppercase letters is still case sensitive unless you pass `-i` or `-S`.",
        "`rasp grep` does not read `rasp.toml`. It reads a ripgrep config file from `RIPGREP_CONFIG_PATH` exactly like `rg` does, and `--no-config` turns that off.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To search code from the terminal, in scripts or in CI, without installing ripgrep separately.",
            "When you want the search to skip the same fixtures and generated files that `rasp check` skips, through `.raspignore`.",
            "To list the files a search would cover with `--files`, or to get machine-readable results with `--json`.",
          ],
        },
        "To find files by name rather than by content, use [rasp files](/docs/commands/files/). To enforce that a pattern never appears, write a `[[custom]]` rule in [rasp.toml](/docs/configuration/) so `rasp check` reports it on every run.",
      ],
    },
    {
      title: "Options",
      blocks: [
        "Every ripgrep 16 flag is available. The ones you will reach for most are below, grouped the way `rasp grep -h` groups them. The full list is in the reference at the bottom of this page.",
        { h3: "What to search for" },
        {
          options: [
            {
              flag: "PATTERN",
              text: "A regular expression. To search for a pattern that starts with a dash, use `-e` or put `--` first.",
            },
            {
              flag: "-e, --regexp=PATTERN",
              text: "Add a pattern. Repeat it to search for several patterns at once.",
            },
            {
              flag: "-f, --file=PATTERNFILE",
              text: "Read patterns from a file, one per line. `-` reads them from stdin.",
            },
            {
              flag: "-F, --fixed-strings",
              text: "Treat patterns as literal text, not regular expressions.",
            },
            { flag: "-i, --ignore-case", text: "Match regardless of case." },
            {
              flag: "-S, --smart-case",
              text: "Match regardless of case unless the pattern has an uppercase letter.",
            },
            { flag: "-w, --word-regexp", text: "Only match whole words." },
            { flag: "-x, --line-regexp", text: "Only match whole lines." },
            {
              flag: "-v, --invert-match",
              text: "Print lines that do not match.",
            },
            {
              flag: "-U, --multiline",
              text: "Let a match span more than one line.",
            },
            {
              flag: "-P, --pcre2",
              text: "Use the PCRE2 engine, for look-around and backreferences.",
            },
          ],
        },
        { h3: "Which files to search" },
        {
          options: [
            {
              flag: "PATH...",
              text: "Files or directories to search.",
              default: "the current directory",
            },
            {
              flag: "-g, --glob=GLOB",
              text: "Only search paths that match the glob. Prefix it with `!` to exclude instead, as in `-g '!tests/**'`. Repeat it for more globs.",
            },
            {
              flag: "-t, --type=TYPE",
              text: "Only search files of a type, such as `ts`, `py` or `rust`. `--type-list` prints every type.",
            },
            { flag: "-T, --type-not=TYPE", text: "Skip files of a type." },
            {
              flag: "-., --hidden",
              text: "Search hidden files and directories too. This includes `.git`, so pair it with `-g '!.git'`.",
            },
            { flag: "--no-ignore", text: "Do not use any ignore file." },
            {
              flag: "--no-ignore-dot",
              text: "Do not use `.ignore`, `.rgignore` or `.raspignore` files.",
            },
            {
              flag: "--no-ignore-vcs",
              text: "Do not use `.gitignore` and other version control ignore files.",
            },
            {
              flag: "-u, --unrestricted",
              text: "Turn off smart filtering one step at a time: `-u` ignores ignore files, `-uu` also searches hidden files, `-uuu` also searches binary files.",
            },
            {
              flag: "-d, --max-depth=NUM",
              text: "Descend at most NUM directories.",
            },
            {
              flag: "--max-filesize=NUM",
              text: "Skip files larger than NUM, such as `1M`.",
            },
            {
              flag: "-z, --search-zip",
              text: "Search inside compressed files such as `.gz`, `.bz2`, `.xz` and `.zst`, using the matching decompression program on your `PATH`, as ripgrep does.",
            },
          ],
        },
        { h3: "What to print" },
        {
          options: [
            {
              flag: "-n, --line-number",
              text: "Show line numbers. This is the default in a terminal and off when output is piped.",
            },
            {
              flag: "-A, -B, -C NUM",
              text: "Show NUM lines after, before, or around each match.",
            },
            {
              flag: "-o, --only-matching",
              text: "Print only the matched text.",
            },
            {
              flag: "-r, --replace=TEXT",
              text: "Print matches with this text in place of the match. Files are never changed. `$1` and `${name}` insert capture groups.",
            },
            {
              flag: "-l, --files-with-matches",
              text: "Print only the paths of files that match.",
            },
            {
              flag: "--files-without-match",
              text: "Print only the paths of files that do not match.",
            },
            {
              flag: "-c, --count",
              text: "Print the number of matching lines per file.",
            },
            {
              flag: "--count-matches",
              text: "Print the number of matches per file.",
            },
            {
              flag: "--json",
              text: "Print results as JSON Lines: `begin`, `match`, `context`, `end` and `summary` messages.",
            },
            {
              flag: "--vimgrep",
              text: "Print `path:line:column:text`, one line per match.",
            },
            {
              flag: "--sort=SORTBY",
              text: "Sort results by `path`, `modified`, `accessed` or `created`. This makes the search single threaded.",
            },
            {
              flag: "-q, --quiet",
              text: "Print nothing. Use the exit code to learn whether anything matched.",
            },
            {
              flag: "--stats",
              text: "Print totals at the end: matches, files searched and time spent.",
            },
          ],
        },
        { h3: "Other behaviors" },
        {
          options: [
            {
              flag: "--files",
              text: "Print each file that would be searched, without searching it.",
            },
            {
              flag: "--type-list",
              text: "Print every file type with its globs.",
            },
            {
              flag: "--no-config",
              text: "Do not read the file in `RIPGREP_CONFIG_PATH`.",
            },
            { flag: "-j, --threads=NUM", text: "Set the number of threads." },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "`rasp grep` has no table in `rasp.toml`. It is configured the way ripgrep is:",
        {
          list: [
            "Put default flags in a file, one per line, and point `RIPGREP_CONFIG_PATH` at it. An existing ripgrep config works unchanged.",
            "Add paths to `.raspignore` to hide them from `rasp grep` and from the rest of rasp. Use `.rgignore` for paths only searches should skip.",
          ],
        },
        { code: "--smart-case\n--glob=!*.min.js\n--max-columns=200" },
        "With that file saved as `~/.config/ripgreprc` and `RIPGREP_CONFIG_PATH` set to its path, every `rasp grep` run uses smart case, skips minified files and trims very long lines.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "In a terminal, matches are grouped under each file name with line numbers and colors. When the output is piped or redirected, each match is printed on one line as `path:text`, which is easy to feed to other tools:",
        {
          code: "$ rasp grep TODO\nsrc/cart.ts:  // TODO: handle discounts\nsrc/cart.py:    # TODO: rounding\nFound 2 matches in 2 files in 7ms",
        },
        "The last line goes to stderr and only when stderr is a terminal, so piped and redirected output holds the matches alone. `--quiet` and `--json` drop it.",
        "The exit codes are ripgrep's:",
        {
          table: {
            head: ["Code", "Meaning"],
            rows: [
              ["`0`", "At least one match was found."],
              ["`1`", "Nothing matched."],
              [
                "`2`",
                "An error happened, such as an invalid pattern. The error is printed on stderr.",
              ],
            ],
          },
        },
        "Because exit code `1` means no match, a CI step that must fail when a pattern is found should invert the result, as in the recipes below.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: 'rasp grep "fn main"',
              text: "Search the whole project for a pattern.",
            },
            {
              command: "rasp grep -n total src",
              text: "Search only `src`, with line numbers even when piped.",
            },
            {
              command: "rasp grep -wi todo -t py",
              text: "Find the word TODO in Python files in any case.",
            },
            {
              command: "rasp grep -F 'a + b'",
              text: "Search for literal text that contains regex characters.",
            },
            {
              command: "rasp grep -l total -t ts",
              text: "List the TypeScript files that mention `total`.",
            },
            {
              command: "rasp grep -c total -g '!tests/**'",
              text: "Count matching lines per file, leaving tests out.",
            },
            {
              command: "rasp grep -C1 console.log",
              text: "Show one line of context around each match.",
            },
            {
              command: "rasp grep -P '(?<=return )total'",
              text: "Use PCRE2 look-behind to match `total` only after `return`.",
            },
            {
              command: "rasp grep -o 'TODO: \\w+' -r 'FIXME'",
              text: "Preview a rename by printing each match with replacement text. No file is changed.",
            },
            {
              command: "rasp grep --hidden -g '!.git' -l push",
              text: "Include hidden files such as `.github/workflows`, but not the `.git` directory.",
            },
            {
              command:
                "rasp grep --json console | jq -c 'select(.type == \"match\") | .data.path.text'",
              text: "Get the path of every match from the JSON Lines output.",
            },
            {
              command: "! rasp grep -q 'debugger' src",
              text: "Fail a CI step when the pattern appears anywhere under `src`.",
            },
            {
              command: "rasp grep --files | wc -l",
              text: "Count the files a search would cover after every ignore rule.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp grep` replaces `rg`. It runs ripgrep 16.0.0's search engine and flag parser, and CI runs a parity suite that executes the real ripgrep 16.0.0 release on the same fixtures and compares the output byte for byte. The fixtures cover ignore files at every level, hidden and binary files, Unicode, CRLF and NUL data, multiline, context, replacement, sorting, JSON output and file size filters.",
        "The single intended difference is `.raspignore`. Where ripgrep reads `.rgignore`, `rasp grep` reads both `.rgignore` and `.raspignore`. If you need ripgrep's exact file set, pass `--no-ignore-dot` together with an `.ignore` file, or remove the `.raspignore` entries you do not want.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "A file you expect is not searched",
              "Run `rasp grep --files` to see what is searched, then `rasp grep --debug PATTERN` to see which ignore rule skipped the file. Check `.raspignore` as well as `.gitignore`.",
            ],
            [
              "`--hidden` finds matches in `.git`",
              "That is ripgrep's behavior. Add `-g '!.git'`.",
            ],
            [
              "`rg: regex parse error`",
              "The pattern is not a valid regex. Escape special characters or pass `-F` to search for literal text. Errors keep ripgrep's `rg:` prefix.",
            ],
            [
              "No colors or headings in CI",
              "Output is plain when it is not a terminal. Pass `--color=always --heading -n` or `-p` to force the terminal layout.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/files/", label: "rasp files" },
    { href: "/docs/commands/loc/", label: "rasp loc" },
    { href: "/docs/raspignore/", label: ".raspignore" },
    { href: "/docs/configuration/", label: "Configuration and custom rules" },
  ],
};

export default guide;
