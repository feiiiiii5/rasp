use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    pub(crate) binaries: Vec<String>,
    pub(crate) optional_binaries: Vec<String>,
    pub(crate) tools: Vec<String>,
    pub(crate) files: Vec<String>,
    pub(crate) packages: Vec<String>,
    pub(crate) configs: Vec<(String, String)>,
    patterns: Vec<String>,
    pub(crate) commands: Vec<Vec<String>>,
}

const RUNNERS: &[&str] = &[
    "node",
    "bun",
    "tsx",
    "ts-node",
    "ts-node-esm",
    "ts-node-dev",
    "deno",
    "vite-node",
    "esno",
    "esrun",
    "jiti",
    "babel-node",
    "nodemon",
    "zx",
    "sucrase-node",
    "node-dev",
];

const MANAGER_WORDS: &[&str] = &[
    "add",
    "approve-builds",
    "audit",
    "bin",
    "cache",
    "cat-file",
    "cat-index",
    "check",
    "config",
    "constraints",
    "create",
    "dedupe",
    "deploy",
    "dlx",
    "doctor",
    "env",
    "exec",
    "explain",
    "fetch",
    "find-hash",
    "generate-lock-entry",
    "global",
    "help",
    "i",
    "ignored-builds",
    "import",
    "info",
    "init",
    "install",
    "licenses",
    "link",
    "list",
    "login",
    "logout",
    "ls",
    "npm",
    "outdated",
    "owner",
    "pack",
    "patch",
    "patch-commit",
    "patch-remove",
    "plugin",
    "policies",
    "prune",
    "publish",
    "rebuild",
    "remove",
    "rm",
    "root",
    "run",
    "search",
    "self-update",
    "server",
    "set",
    "setup",
    "stage",
    "start",
    "store",
    "tag",
    "team",
    "test",
    "uninstall",
    "unlink",
    "unplug",
    "up",
    "update",
    "upgrade",
    "upgrade-interactive",
    "version",
    "versions",
    "view",
    "why",
    "workspace",
    "workspaces",
    "x",
];

const ELSEWHERE: &[&str] = &[
    "--cwd",
    "--dir",
    "--filter",
    "--filter-prod",
    "--recursive",
    "-C",
    "-F",
    "-r",
];

const WRAPPERS: &[&str] = &[
    "cross-env",
    "dotenv",
    "env-cmd",
    "dotenvx",
    "infisical",
    "op",
    "doppler",
    "with-env",
    "time",
    "nice",
    "nohup",
    "exec",
    "env",
];

const CONFIG_FLAGS: &[&str] = &[
    "-c",
    "--config",
    "--config-file",
    "--config-path",
    "--configFile",
    "--knexfile",
    "--options",
];

const FILE_RUNNERS: &[&str] = &[
    "ava", "esbuild", "jasmine", "karma", "mocha", "parcel", "stryker", "tsdown", "tsup", "wdio",
];

const SHELL: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "until", "case", "esac",
    "in", "function", "select", "{", "}", "[", "[[", "]]", "]", "!", "(", ")", "test", "set",
    "unset", "source", ".", "return", "shift", "trap", "wait", "read", "printf", "true", "false",
    "sleep", "exit", "export", "local", "eval", "cd", "echo",
];

const LEADING: &[&str] = &[
    "!", "do", "elif", "else", "if", "then", "until", "while", "{",
];

const NESTED_QUOTES: u8 = 6;

type Letters<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn backticked(chars: &mut Letters<'_>) -> Option<String> {
    let mut out = String::new();
    loop {
        let c = chars.next()?;
        if c == '`' {
            return Some(out);
        }
        if c == '\\' && chars.peek() == Some(&'`') {
            out.extend(chars.next());
        } else {
            out.push(c);
        }
    }
}

fn substituted(chars: &mut Letters<'_>) -> Option<String> {
    let mut open = Vec::new();
    let mut out = String::new();
    loop {
        let c = chars.next()?;
        let within = open.last() == Some(&'"');
        match c {
            ')' if open.is_empty() => return Some(out),
            '"' if within => _ = open.pop(),
            ')' if !within => _ = open.pop(),
            '"' => open.push('"'),
            '(' if !within || out.ends_with('$') => open.push('('),
            '\'' if !within => {
                out.push(c);
                out.extend(chars.by_ref().take_while(|next| *next != '\''));
            }
            '\\' => {
                out.push(c);
                out.extend(chars.next());
                continue;
            }
            '#' if !within && out.chars().next_back().is_none_or(char::is_whitespace) => {
                while chars.next_if(|next| *next != '\n').is_some() {}
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
}

fn skip_word(chars: &mut Letters<'_>) {
    while chars.next_if_eq(&' ').is_some() {}
    while chars
        .next_if(|next| !next.is_whitespace() && !matches!(next, ';' | '&' | '|'))
        .is_some()
    {}
}

fn arithmetic(chars: &mut Letters<'_>, tries: &mut u8) -> Option<String> {
    let mut ahead = chars.clone();
    _ = ahead.next();
    if *tries == 0 || ahead.peek() != Some(&'(') {
        return None;
    }
    let inner = substituted(&mut ahead);
    if inner.is_none() {
        *tries = 0;
    }
    let inner = inner.filter(|inner| is_arithmetic(inner));
    if inner.is_some() {
        *chars = ahead;
    } else {
        *tries = tries.saturating_sub(1);
    }
    inner
}

fn redirected(chars: &mut Letters<'_>, tries: &mut u8) -> String {
    let mut target = String::new();
    _ = chars.next_if(|next| matches!(next, '&' | '|' | '>'));
    while chars.next_if_eq(&' ').is_some() {}
    while let Some(c) = chars.next_if(|next| {
        !next.is_whitespace() && !matches!(next, ';' | '&' | '|' | '(' | ')' | '<' | '>')
    }) {
        target.push(c);
        let mut ahead = chars.clone();
        if matches!(c, '"' | '\'') {
            let text: String = ahead
                .by_ref()
                .take_while(|next| *next != c && *next != '\n')
                .collect();
            let closed = chars.clone().nth(text.chars().count()) == Some(c);
            if closed {
                target.push_str(&text);
                *chars = ahead;
            }
        } else if c == '$' && *tries > 0 && ahead.next() == Some('(') {
            if let Some(inner) = substituted(&mut ahead) {
                target.push('(');
                target.push_str(&inner);
                target.push(')');
                *chars = ahead;
            } else {
                *tries = 0;
            }
        }
    }
    target
}

fn is_arithmetic(inner: &str) -> bool {
    let mut open = 0_usize;
    let closes = inner.bytes().position(|byte| {
        match byte {
            b'(' => open += 1,
            b')' => open = open.saturating_sub(1),
            _ => {}
        }
        open == 0
    });
    inner.starts_with('(') && closes.is_some_and(|end| end + 1 == inner.len())
}

fn substitutions(text: &str, depth: u8) -> Vec<Vec<String>> {
    if !text.contains("$(") {
        return Vec::new();
    }
    let mut commands =
        quoted_commands(&format!("\"{}\"", text.replace('"', " ")), depth + 1, TRIES);
    drop(commands.pop());
    commands
}

const TRIES: u8 = 100;

fn quoted_commands(script: &str, depth: u8, mut tries: u8) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut chars = script.chars().peekable();
    let mut quote: Option<char> = None;
    let plain = tries == 0;
    let flush = |token: &mut String, has: &mut bool, current: &mut Vec<String>| {
        if *has {
            current.push(std::mem::take(token));
            *has = false;
        }
    };
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            } else if q == '"'
                && depth < NESTED_QUOTES
                && tries > 0
                && (c == '`' || c == '$' && chars.peek() == Some(&'('))
            {
                token.push('$');
                let mut ahead = chars.clone();
                let inner = if c == '`' {
                    backticked(&mut ahead)
                } else {
                    _ = ahead.next();
                    substituted(&mut ahead)
                };
                if inner.is_none() {
                    tries = 0;
                }
                if let Some(inner) = inner {
                    chars = ahead;
                    if is_arithmetic(&inner) {
                        commands.extend(substitutions(&inner, depth));
                    } else {
                        commands.push(vec![QUOTED.to_owned()]);
                        commands.extend(quoted_commands(&inner, depth + 1, tries));
                        commands.push(vec![")".to_owned()]);
                    }
                }
            } else if c == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    token.push(next);
                }
            } else {
                token.push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                has_token = true;
            }
            '\\' => {
                if let Some(next) = chars.next()
                    && next != '\n'
                {
                    token.push(next);
                    has_token = true;
                }
            }
            ' ' | '\t' => flush(&mut token, &mut has_token, &mut current),
            '#' if !has_token => {
                while chars.next_if(|next| *next != '\n').is_some() {}
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
            }
            '&' if !plain && chars.peek() == Some(&'>') => {}
            '\n' | ';' | '&' | '|' | '`' => {
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
                let doubled = c == '&' && chars.next_if_eq(&c).is_some();
                if !plain && !doubled && matches!(c, '\n' | ';' | '&') {
                    commands.push(vec![c.to_string()]);
                }
            }
            '(' | ')' => {
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
                commands.push(vec![c.to_string()]);
            }
            '$' if chars.peek() == Some(&'(') => {
                if let Some(inner) = arithmetic(&mut chars, &mut tries) {
                    commands.extend(substitutions(&inner, depth));
                    token.push('$');
                    has_token = true;
                    continue;
                }
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
            }
            '>' | '<' => {
                if !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit()) {
                    token.clear();
                    has_token = false;
                }
                flush(&mut token, &mut has_token, &mut current);
                if plain {
                    skip_word(&mut chars);
                } else {
                    let target = redirected(&mut chars, &mut tries);
                    commands.extend(substitutions(&target, depth));
                }
            }
            _ => {
                token.push(c);
                has_token = true;
            }
        }
    }
    flush(&mut token, &mut has_token, &mut current);
    commands.push(current);
    commands.retain(|c| !c.is_empty());
    commands
}

fn is_script_file(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    [".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts", ".tsx"]
        .iter()
        .any(|ext| lower.ends_with(ext))
        && !arg.contains(['*', '$', '{'])
}

fn package_of(arg: &str) -> Option<String> {
    if arg.starts_with('.') || arg.starts_with('/') || arg.contains(['$', '*']) {
        return None;
    }
    super::package_name(arg)
}

fn strip_version(name: &str) -> &str {
    match name.rfind('@') {
        Some(at) if at > 0 => name.get(..at).unwrap_or(name),
        _ => name,
    }
}

const VALUE_FLAGS: &[&str] = &[
    "--tsconfig",
    "--tsconfig-override",
    "--input-type",
    "--unhandled-rejections",
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "--disable-warning",
    "--test-concurrency",
    "--test-name-pattern",
    "--test-reporter",
    "--test-reporter-destination",
    "--test-skip-pattern",
    "--test-timeout",
    "-e",
    "--eval",
    "-p",
    "--print",
    "--env-file",
    "--conditions",
    "-C",
    "--inspect-port",
    "--max-old-space-size",
    "--title",
    "--watch-path",
    "--config",
    "-c",
    "--cwd",
    "--exec",
    "-x",
    "--ext",
    "-f",
];

const TS_NODE_VALUES: &[&str] = &[
    "-O",
    "-P",
    "--compiler-options",
    "--compilerOptions",
    "--project",
];

const FOLDER_LENGTH: usize = 400;

const TEST_FILTERS: usize = 100;

pub(crate) fn parse(script: &str) -> Parsed {
    let mut parsed = Parsed::default();
    commands_into(script, &mut parsed, 0);
    parsed
}

fn without_here_docs(script: &str) -> String {
    let mut lines = script.split('\n');
    let mut kept = Vec::new();
    let mut tries = TRIES;
    while let Some(line) = lines.next() {
        kept.push(line);
        let Some((_, end)) = line.split_once("<<").filter(|_| tries > 0) else {
            continue;
        };
        let end = end.trim_start_matches(['-', ' ', '"', '\'', '\\']);
        let length = end
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        let end = end.get(..length).unwrap_or_default();
        let mut ahead = lines.clone();
        if !end.is_empty() && ahead.any(|line| line.trim() == end) {
            lines = ahead;
        } else {
            tries -= 1;
        }
    }
    kept.join("\n")
}

fn commands_into(script: &str, parsed: &mut Parsed, depth: u8) {
    if depth >= 2 || !script.contains(['$', '`', '<', '>']) {
        follow(quoted_commands(script, 0, TRIES), parsed, depth);
        return;
    }
    let commands = quoted_commands(&without_here_docs(script), 0, TRIES);
    follow(commands, parsed, depth);
    let mut found = Parsed::default();
    follow(quoted_commands(script, 0, 0), &mut found, depth);
    parsed.extend(found.with_optional_binaries());
}

fn enter(folder: &mut String, target: &str) {
    if target.starts_with(['/', '-', '~'])
        || target.contains('$')
        || folder.len() + target.len() > FOLDER_LENGTH
    {
        folder.clear();
    } else {
        *folder = format!("{folder}{}/", target.trim_end_matches('/'));
    }
}

const QUOTED: &str = "$(";

const FOLDERS: usize = 12;

const LEVELS: usize = 50;

#[derive(Clone, Default)]
struct Place {
    folder: String,
    start: String,
    unbranched: String,
    reached: Vec<String>,
    quoted: bool,
}

#[derive(Default)]
struct Places {
    now: Place,
    outside: Vec<Place>,
    deeper: usize,
    before: Vec<String>,
}

impl Places {
    fn step(&mut self, word: &str) {
        let now = &mut self.now;
        match word {
            "\n" | ";" => now.start.clone_from(&now.folder),
            "&" => now.folder.clone_from(&now.start),
            "if" => self.before.push(now.folder.clone()),
            "elif" | "else" => now.folder = self.before.last().cloned().unwrap_or_default(),
            "fi" => now.folder = self.before.pop().unwrap_or_default(),
            "(" | QUOTED if self.outside.len() < LEVELS => {
                self.outside.push(now.clone());
                now.start.clone_from(&now.folder);
                now.quoted |= word == QUOTED;
            }
            "(" | QUOTED => self.deeper += 1,
            ")" if self.deeper > 0 => self.deeper -= 1,
            ")" => *now = self.outside.pop().unwrap_or_else(|| now.clone()),
            _ => {}
        }
    }

    fn candidates(&self) -> Vec<String> {
        let mut folders = self.now.reached.clone();
        for folder in [&self.now.folder, &self.now.unbranched] {
            if !folder.is_empty() && !folders.contains(folder) {
                folders.push(folder.clone());
            }
        }
        folders
    }

    fn enter(&mut self, target: &str) {
        enter(&mut self.now.folder, target);
        enter(&mut self.now.unbranched, target);
        let mut entered = if self.now.reached.len() * 3 < FOLDERS {
            self.now.reached.clone()
        } else {
            Vec::new()
        };
        entered.push(String::new());
        for folder in &mut entered {
            enter(folder, target);
        }
        entered.extend([self.now.folder.clone(), self.now.unbranched.clone()]);
        for folder in entered {
            if !folder.is_empty() && !self.now.reached.contains(&folder) {
                self.now.reached.push(folder);
            }
        }
        let extra = self.now.reached.len().saturating_sub(FOLDERS);
        self.now.reached.drain(..extra).for_each(drop);
    }
}

fn follow(commands: Vec<Vec<String>>, parsed: &mut Parsed, depth: u8) {
    let mut places = Places::default();
    let mut seen: HashSet<(Vec<String>, Vec<String>)> = HashSet::new();
    let branches = commands
        .iter()
        .filter_map(|command| command.first())
        .any(|word| {
            LEADING.contains(&word.as_str())
                || matches!(word.as_str(), "[" | "[[" | "test" | "case" | "&")
        });
    for mut command in commands {
        places.step(command.first().map_or("", String::as_str));
        let lead = command
            .iter()
            .take_while(|word| LEADING.contains(&word.as_str()));
        let lead = lead.count();
        let command = command.split_off(lead);
        match command.first().map_or("", String::as_str) {
            "(" | ")" | "&" | ";" | "\n" | QUOTED => {}
            "cd" => places.enter(command.get(1).map_or("~", String::as_str)),
            _ => {
                let folders = if branches {
                    places.candidates()
                } else {
                    vec![places.now.folder.clone()]
                };
                let run = (folders, command);
                if seen.insert(run.clone()) {
                    let mut found = Parsed::default();
                    command_into(&run.1, &mut found, depth);
                    if lead > 0 || places.now.quoted {
                        found = found.with_optional_binaries();
                    }
                    found.move_into(&run.0, branches);
                    if !found.patterns.is_empty() {
                        found.commands.push(std::mem::take(&mut found.patterns));
                    }
                    parsed.extend(found);
                }
            }
        }
    }
}

impl Parsed {
    fn move_into(&mut self, folders: &[String], stays: bool) {
        if folders.iter().all(String::is_empty) {
            return;
        }
        let inside = |name: &String| {
            let (sign, body) = signed(name);
            let folders = folders.iter().filter(|_| !body.starts_with('/'));
            let moved: Vec<String> = folders
                .map(|folder| format!("{sign}{folder}{body}"))
                .collect();
            moved
        };
        let files: Vec<String> = self.files.iter().flat_map(inside).collect();
        self.files
            .retain(|name| stays || is_script_file(name) || name.starts_with('/'));
        self.files.extend(files);
        for patterns in self.commands.iter_mut().chain([&mut self.patterns]) {
            let moved: Vec<String> = patterns.iter().flat_map(inside).collect();
            patterns.retain(|pattern| stays || signed(pattern).1.starts_with('/'));
            patterns.extend(moved);
        }
        let configs: Vec<(String, String)> = self
            .configs
            .iter()
            .flat_map(|(binary, file)| {
                let files = inside(file).into_iter();
                files.map(|file| (binary.clone(), file)).collect::<Vec<_>>()
            })
            .collect();
        self.configs.extend(configs);
    }

    fn with_optional_binaries(mut self) -> Self {
        self.optional_binaries.append(&mut self.binaries);
        self
    }

    fn extend(&mut self, other: Self) {
        self.binaries.extend(other.binaries);
        self.optional_binaries.extend(other.optional_binaries);
        self.tools.extend(other.tools);
        self.files.extend(other.files);
        self.packages.extend(other.packages);
        self.configs.extend(other.configs);
        self.patterns.extend(other.patterns);
        self.commands.extend(other.commands);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one match over every known command shape"
)]
fn command_into(tokens: &[String], parsed: &mut Parsed, depth: u8) {
    if depth > 6 {
        return;
    }
    let mut rest = tokens;
    while let Some(first) = rest.first() {
        if first.contains('=') && !first.starts_with('-') && !first.starts_with('=') {
            node_options(first, parsed, depth);
            rest = rest.get(1..).unwrap_or(&[]);
        } else {
            break;
        }
    }
    let Some(binary) = rest.first() else {
        return;
    };
    let args = rest.get(1..).unwrap_or(&[]);
    let binary = binary
        .strip_prefix("./node_modules/.bin/")
        .or_else(|| binary.strip_prefix("node_modules/.bin/"))
        .unwrap_or(binary);
    if binary.is_empty()
        || binary.starts_with('-')
        || binary.contains(['$', '=', '`', '{'])
        || SHELL.contains(&binary)
    {
        return;
    }
    if binary.contains('/') {
        if is_script_file(binary) {
            parsed.files.push(binary.to_owned());
        }
        return;
    }
    if WRAPPERS.contains(&binary) {
        parsed.binaries.push(binary.to_owned());
        let start = args
            .iter()
            .position(|a| a == "--")
            .map(|i| i + 1)
            .or_else(|| {
                let mut index = 0;
                while let Some(arg) = args.get(index) {
                    if arg.starts_with('-') {
                        index += if arg.contains('=')
                            || !matches!(
                                arg.as_str(),
                                "-e" | "-f"
                                    | "-c"
                                    | "--file"
                                    | "--environments"
                                    | "-r"
                                    | "--env"
                                    | "--project"
                                    | "--config"
                            ) {
                            1
                        } else {
                            2
                        };
                    } else if arg.contains('=') {
                        index += 1;
                    } else {
                        break;
                    }
                }
                Some(index)
            })
            .unwrap_or(0);
        for setting in args.iter().take(start) {
            node_options(setting, parsed, depth);
        }
        command_into(args.get(start..).unwrap_or(&[]), parsed, depth + 1);
        return;
    }
    file_args(binary, args, parsed);
    match binary {
        "npx" | "bunx" | "pnpx" => {
            let mut index = 0;
            while let Some(arg) = args.get(index) {
                if arg == "-p" || arg == "--package" {
                    if let Some(pkg) = args.get(index + 1) {
                        parsed.optional_binaries.push(strip_version(pkg).to_owned());
                    }
                    index += 2;
                } else if arg == "-c" || arg == "--call" {
                    if let Some(script) = args.get(index + 1) {
                        commands_into(script, parsed, depth + 1);
                    }
                    return;
                } else if arg.starts_with('-') {
                    index += 1;
                } else {
                    break;
                }
            }
            if let Some(target) = args.get(index) {
                let name = strip_version(target);
                if name.starts_with('@') {
                    parsed.packages.push(name.to_owned());
                }
                parsed
                    .optional_binaries
                    .push(name.rsplit('/').next().unwrap_or(name).to_owned());
                let mut found = Parsed::default();
                command_into(args.get(index..).unwrap_or(&[]), &mut found, depth + 1);
                parsed.files.extend(found.files);
                parsed.patterns.extend(found.patterns);
                parsed.commands.extend(found.commands);
                parsed.configs.extend(found.configs);
                parsed.packages.extend(found.packages);
            }
        }
        "c8" | "nyc" => {
            parsed.binaries.push(binary.to_owned());
            let loaded = |index: usize| {
                let flag = index.checked_sub(1).and_then(|before| args.get(before));
                flag.is_some_and(|flag| loads("node", flag))
            };
            let runner = args
                .iter()
                .enumerate()
                .position(|(index, arg)| (starts_files(arg) || arg == "npx") && !loaded(index));
            if let Some(start) = runner {
                command_into(args.get(start..).unwrap_or(&[]), parsed, depth + 1);
            } else {
                let file = args.iter().find(|arg| is_script_file(arg));
                parsed.files.extend(file.cloned());
            }
        }
        "cross-env-shell" => {
            parsed.binaries.push(binary.to_owned());
            let settings = args.iter().take_while(|arg| is_setting(arg));
            let (settings, rest) = args.split_at(settings.count());
            for setting in settings {
                node_options(setting, parsed, depth);
            }
            match rest {
                [script, ..] if script.contains(' ') => commands_into(script, parsed, depth + 1),
                _ => command_into(rest, parsed, depth + 1),
            }
        }
        "start-server-and-test" => {
            parsed.binaries.push(binary.to_owned());
            for arg in args.iter().filter(|arg| arg.contains(' ')) {
                commands_into(arg, parsed, depth + 1);
            }
        }
        "npm" | "pnpm" | "yarn" => {
            parsed.binaries.push(binary.to_owned());
            if binary != "npm" {
                let mut words = args
                    .iter()
                    .enumerate()
                    .filter(|(_, arg)| !arg.starts_with('-') && *arg != "dlx" && *arg != "run");
                let first = words.next().map(|(start, arg)| (start, strip_version(arg)));
                let first = first.filter(|(_, arg)| !MANAGER_WORDS.contains(arg));
                if !args.iter().any(|arg| {
                    ELSEWHERE.contains(&arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag))
                }) {
                    parsed.tools.extend(first.map(|(_, arg)| arg.to_owned()));
                }
                if let Some((start, _)) =
                    first.filter(|(_, arg)| starts_files(arg) || WRAPPERS.contains(arg))
                {
                    let mut command = args.get(start..).unwrap_or(&[]).to_vec();
                    if let Some(first) = command.first_mut() {
                        *first = strip_version(first).to_owned();
                    }
                    let mut found = Parsed::default();
                    command_into(&command, &mut found, depth + 1);
                    parsed.extend(found.with_optional_binaries());
                }
            }
            let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
            match positional.first().map(|s| s.as_str()) {
                Some("exec" | "x") => {
                    if let Some(index) = args.iter().position(|a| a == "exec" || a == "x") {
                        command_into(args.get(index + 1..).unwrap_or(&[]), parsed, depth + 1);
                    }
                }
                Some("dlx") => {
                    if let Some(target) = positional.get(1) {
                        parsed
                            .optional_binaries
                            .push(strip_version(target).to_owned());
                    }
                }
                _ => {}
            }
        }
        _ if RUNNERS.contains(&binary) => {
            parsed.binaries.push(binary.to_owned());
            runner_args(binary, args, parsed, depth);
        }
        "concurrently" | "npm-run-all" | "run-p" | "run-s" | "npm-run-all2" => {
            parsed.binaries.push(binary.to_owned());
            if binary == "concurrently" {
                for arg in args
                    .iter()
                    .filter(|a| !a.starts_with('-') && a.contains(' '))
                {
                    commands_into(arg, parsed, depth + 1);
                }
            }
        }
        _ => {
            parsed.binaries.push(binary.to_owned());
            for arg in args {
                if arg
                    .split_once(' ')
                    .is_some_and(|(first, _)| RUNNERS.contains(&first))
                {
                    let mut found = Parsed::default();
                    commands_into(arg, &mut found, depth + 1);
                    parsed.extend(found.with_optional_binaries());
                }
            }
        }
    }
}

fn is_setting(arg: &str) -> bool {
    arg.split_once('=')
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains([' ', '/', '-']))
}

fn node_options(assignment: &str, parsed: &mut Parsed, depth: u8) {
    if let Some(options) = assignment.strip_prefix("NODE_OPTIONS=") {
        let words: Vec<String> = options
            .split_whitespace()
            .filter(|word| !word.starts_with('$'))
            .map(str::to_owned)
            .collect();
        runner_args("node", &words, parsed, depth);
    }
}

fn starts_files(arg: &str) -> bool {
    let arg = arg
        .strip_prefix("./")
        .unwrap_or(arg)
        .strip_prefix("node_modules/.bin/")
        .unwrap_or(arg);
    RUNNERS.contains(&arg) || FILE_RUNNERS.contains(&arg)
}

fn loads(binary: &str, flag: &str) -> bool {
    matches!(
        flag,
        "-r" | "--require" | "--import" | "--loader" | "--experimental-loader"
    ) || binary == "bun" && flag == "--preload"
}

const BABEL_NODE_VALUES: &[&str] = &["--extensions", "--plugins", "--presets", "-b"];

const TSX_VALUES: &[&str] = &["--exclude", "--ignore", "--include"];

const MOCHA_VALUES: &[&str] = &[
    "--config",
    "--exclude",
    "--extension",
    "--fgrep",
    "--file",
    "--global",
    "--globals",
    "--grep",
    "--ignore",
    "--jobs",
    "--node-option",
    "--package",
    "--reporter",
    "--reporter-option",
    "--reporter-options",
    "--require",
    "--retries",
    "--slow",
    "--timeout",
    "--timeouts",
    "--ui",
    "--watch-files",
    "--watch-ignore",
    "-R",
    "-O",
    "-f",
    "-g",
    "-j",
    "-n",
    "-r",
    "-s",
    "-t",
    "-u",
];

fn mocha_folders(args: &[String]) -> Vec<String> {
    let deep = args.iter().any(|arg| arg == "--recursive");
    let before = std::iter::once("").chain(args.iter().map(String::as_str));
    let named: Vec<&String> = args
        .iter()
        .zip(before)
        .filter(|(arg, before)| !arg.starts_with(['-', '!']) && !MOCHA_VALUES.contains(before))
        .map(|(arg, _)| arg)
        .collect();
    if deep && named.is_empty() {
        return vec!["test/**/*".to_owned()];
    }
    named
        .iter()
        .filter(|arg| !arg.contains('*') && !is_script_file(arg))
        .map(|arg| {
            let folder = arg.trim_end_matches('/');
            format!("{folder}/{}", if deep { "**/*" } else { "*" })
        })
        .collect()
}

fn file_args(binary: &str, args: &[String], parsed: &mut Parsed) {
    if binary == "mocha" {
        parsed.patterns.extend(mocha_folders(args));
        let next = args.iter().skip(1).map(String::as_str);
        for (arg, next) in args.iter().zip(next.chain([""])) {
            let (flag, value) = arg.split_once('=').unwrap_or((arg, next));
            if matches!(flag, "-r" | "--require" | "--file") {
                loader(value, parsed);
                parsed.files.push(value.to_owned());
            }
        }
    }
    if FILE_RUNNERS.contains(&binary) {
        let named = args.iter().filter(|arg| !arg.starts_with('-'));
        for arg in named.filter(|arg| binary != "mocha" || !arg.starts_with('!')) {
            if arg.contains('*') {
                parsed.patterns.push(arg.clone());
            } else if arg.ends_with('/') {
                parsed.patterns.push(format!("{arg}*"));
            }
        }
    }
    let mut push = |value: &str| {
        parsed.configs.push((binary.to_owned(), value.to_owned()));
    };
    let mut previous = "";
    for arg in args {
        if let Some((flag, value)) = arg.split_once('=')
            && CONFIG_FLAGS.contains(&flag)
        {
            push(value);
        } else if !arg.starts_with('-')
            && (CONFIG_FLAGS.contains(&previous)
                || (FILE_RUNNERS.contains(&binary) && is_script_file(arg)))
        {
            push(arg);
        }
        previous = arg;
    }
}

fn runner_args(binary: &str, args: &[String], parsed: &mut Parsed, depth: u8) {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if let Some((flag, value)) = arg.split_once('=')
            && flag.starts_with('-')
        {
            if loads(binary, flag) {
                loader(value, parsed);
            } else if flag == "--test-reporter" && is_script_file(value) {
                parsed.files.push(value.to_owned());
            }
            index += 1;
            continue;
        }
        if arg.starts_with('-') {
            let takes = VALUE_FLAGS.contains(&arg.as_str())
                || loads(binary, arg)
                || binary == "nodemon" && matches!(arg.as_str(), "-w" | "--watch")
                || binary == "tsx" && TSX_VALUES.contains(&arg.as_str())
                || binary == "babel-node" && BABEL_NODE_VALUES.contains(&arg.as_str())
                || binary.starts_with("ts-node") && TS_NODE_VALUES.contains(&arg.as_str());
            if takes && let Some(value) = args.get(index + 1) {
                if loads(binary, arg) {
                    loader(value, parsed);
                } else if arg == "--test-reporter" && is_script_file(value) {
                    parsed.files.push(value.clone());
                } else if binary == "nodemon" && matches!(arg.as_str(), "--exec" | "-x") {
                    commands_into(value, parsed, depth + 1);
                }
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if matches!(binary, "bun" | "deno") && matches!(arg.as_str(), "run" | "--bun" | "x") {
            if arg == "x" {
                if let Some(target) = args.get(index + 1) {
                    parsed
                        .optional_binaries
                        .push(strip_version(target).to_owned());
                }
                return;
            }
            index += 1;
            continue;
        }
        if arg.contains("node_modules/.bin/") {
            command_into(args.get(index..).unwrap_or(&[]), parsed, depth + 1);
            return;
        }
        if matches!(arg.as_str(), "watch" | "inspect") && binary != "bun" {
            if !matches!(
                (binary, arg.as_str()),
                ("tsx", "watch") | ("node", "inspect")
            ) {
                parsed.files.push(arg.clone());
            }
            index += 1;
            continue;
        }
        if binary == "bun" && arg == "test" {
            if !args.iter().take(index).any(|arg| arg == "run") {
                bun_tests(args.get(index + 1..).unwrap_or(&[]), parsed);
            }
            return;
        }
        if matches!(binary, "node" | "tsx") && args.iter().take(index).any(|arg| arg == "--test") {
            for arg in args
                .iter()
                .skip(index)
                .filter(|arg| !arg.starts_with(['-', '!']))
            {
                if arg.contains(['*', '{']) {
                    parsed.patterns.push(arg.clone());
                } else {
                    parsed.files.push(arg.clone());
                }
            }
            return;
        }
        let mut rest = args.iter().skip(index + 1);
        let follows = index > 0 && rest.any(|arg| !arg.starts_with('-'));
        if follows && arg.bytes().all(|byte| byte.is_ascii_digit()) {
            index += 1;
            continue;
        }
        let has_extension = Path::new(arg).extension().is_some();
        let plain = !has_extension && !arg.contains(['*', '$', '{']);
        if is_script_file(arg)
            || plain && (!matches!(binary, "bun" | "deno") || arg.starts_with('.'))
        {
            parsed.files.push(arg.clone());
        } else if binary == "bun"
            && !matches!(
                arg.as_str(),
                "install"
                    | "add"
                    | "remove"
                    | "build"
                    | "init"
                    | "create"
                    | "upgrade"
                    | "pm"
                    | "link"
                    | "outdated"
                    | "update"
                    | "publish"
                    | "patch"
            )
        {
            command_into(args.get(index..).unwrap_or(&[]), parsed, depth + 1);
        }
        return;
    }
}

pub(crate) fn signed(pattern: &str) -> (&str, &str) {
    pattern
        .strip_prefix('!')
        .map_or(("", pattern), |body| ("!", body))
}

const BUN_TESTS: &str = "{.,_}{test,spec}.{js,jsx,cjs,mjs,ts,tsx,cts,mts}";

fn bun_tests(args: &[String], parsed: &mut Parsed) {
    let mut before = "";
    let mut valued = false;
    let mut named = Vec::new();
    for arg in args {
        if !arg.starts_with('-') {
            if before == "--preload" {
                loader(arg, parsed);
            }
            valued |= before.starts_with('-');
            named.push(arg.as_str());
        }
        before = arg;
    }
    if valued
        || named.is_empty()
        || named.len() > TEST_FILTERS
        || named.iter().any(|name| *name == "." || name.contains('$'))
    {
        parsed.patterns.push(format!("**/*{BUN_TESTS}"));
        return;
    }
    for name in named {
        if name.contains(['*', '{', '?']) {
            parsed.patterns.push(name.to_owned());
        } else if name.starts_with(['.', '/']) {
            let path = name.trim_start_matches("./").trim_end_matches('/');
            parsed.patterns.push(if is_script_file(path) {
                path.to_owned()
            } else if path.is_empty() {
                format!("**/*{BUN_TESTS}")
            } else {
                format!("{path}/**/*{BUN_TESTS}")
            });
        } else if is_script_file(name) {
            parsed.patterns.push(format!("**/*{name}"));
        } else {
            parsed.patterns.push(format!("**/*{name}*{BUN_TESTS}"));
            parsed.patterns.push(format!("**/*{name}*/**/*{BUN_TESTS}"));
            if [".test", "_test", ".spec", "_spec"]
                .iter()
                .any(|end| name.contains(end))
            {
                parsed
                    .patterns
                    .push(format!("**/*{name}*.{{js,jsx,cjs,mjs,ts,tsx,cts,mts}}"));
            }
        }
    }
}

fn loader(value: &str, parsed: &mut Parsed) {
    if is_script_file(value) || value.starts_with('.') {
        parsed.files.push(value.to_owned());
    } else if let Some(pkg) = package_of(value) {
        parsed.packages.push(pkg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        let p =
            parse("tsc && NODE_ENV=1 node -r dotenv/config scripts/build.ts --flag | tee out.log");
        assert_eq!(p.binaries, ["tsc", "node", "tee"], "binaries");
        assert_eq!(p.files, ["scripts/build.ts"], "files");
        assert_eq!(p.packages, ["dotenv"], "loader packages");
        let p = parse("cross-env A=1 vitest run && npx -y prettier@3 --check .");
        assert_eq!(p.binaries, ["cross-env", "vitest"], "wrapper");
        assert_eq!(p.optional_binaries, ["prettier"], "npx");
        let p = parse("bun scripts/with-env.ts turbo build");
        assert_eq!(p.files, ["scripts/with-env.ts"], "bun file");
        let p = parse("concurrently \"next dev\" 'tsx watch src/server.ts'");
        assert_eq!(p.binaries, ["concurrently", "next", "tsx"], "concurrently");
        assert_eq!(p.files, ["src/server.ts"], "nested file");
    }
}
