#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    pub(crate) binaries: Vec<String>,
    pub(crate) optional_binaries: Vec<String>,
    pub(crate) files: Vec<String>,
    pub(crate) packages: Vec<String>,
    pub(crate) configs: Vec<(String, String)>,
    pub(crate) patterns: Vec<String>,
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

fn tokenize(script: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut has_token = false;
    let mut chars = script.chars().peekable();
    let mut quote: Option<char> = None;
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
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
            }
            '\n' | ';' | '&' | '|' | '(' | ')' | '`' => {
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
            }
            '$' if chars.peek() == Some(&'(') => {
                flush(&mut token, &mut has_token, &mut current);
                commands.push(std::mem::take(&mut current));
            }
            '>' | '<' => {
                flush(&mut token, &mut has_token, &mut current);
                while chars.peek() == Some(&' ') {
                    _ = chars.next();
                }
                while chars
                    .peek()
                    .is_some_and(|n| !n.is_whitespace() && !matches!(n, ';' | '&' | '|'))
                {
                    _ = chars.next();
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
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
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
    "-w",
    "--watch",
    "--exec",
    "-x",
    "--ext",
    "-f",
];

pub(crate) fn parse(script: &str) -> Parsed {
    let mut parsed = Parsed::default();
    for command in tokenize(script) {
        command_into(&command, &mut parsed, 0);
    }
    parsed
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
                command_into(
                    args.get(index..).unwrap_or(&[]),
                    &mut Parsed::default(),
                    depth + 1,
                );
            }
        }
        "npm" | "pnpm" | "yarn" => {
            parsed.binaries.push(binary.to_owned());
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
                Some("node") if binary == "yarn" => {
                    if let Some(file) = positional.get(1).filter(|f| is_script_file(f)) {
                        parsed.files.push((*file).clone());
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
                    for command in tokenize(arg) {
                        command_into(&command, parsed, depth + 1);
                    }
                }
            }
        }
        _ => parsed.binaries.push(binary.to_owned()),
    }
}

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
    args.iter()
        .zip(before)
        .filter(|(arg, before)| {
            !arg.starts_with('-')
                && !arg.contains('*')
                && !is_script_file(arg)
                && !MOCHA_VALUES.contains(before)
        })
        .map(|(arg, _)| {
            let folder = arg.trim_end_matches('/');
            format!("{folder}/{}", if deep { "**/*" } else { "*" })
        })
        .collect()
}

fn file_args(binary: &str, args: &[String], parsed: &mut Parsed) {
    if binary == "mocha" {
        parsed.patterns.extend(mocha_folders(args));
    }
    if FILE_RUNNERS.contains(&binary) {
        for arg in args.iter().filter(|arg| !arg.starts_with('-')) {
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
            if matches!(
                flag,
                "-r" | "--require" | "--import" | "--loader" | "--experimental-loader"
            ) {
                loader(value, parsed);
            }
            index += 1;
            continue;
        }
        if arg.starts_with('-') {
            let takes = VALUE_FLAGS.contains(&arg.as_str());
            if takes && let Some(value) = args.get(index + 1) {
                if matches!(
                    arg.as_str(),
                    "-r" | "--require" | "--import" | "--loader" | "--experimental-loader"
                ) {
                    loader(value, parsed);
                } else if binary == "nodemon" && matches!(arg.as_str(), "--exec" | "-x") {
                    for command in tokenize(value) {
                        command_into(&command, parsed, depth + 1);
                    }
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
        if arg == "watch" && binary != "bun" {
            index += 1;
            continue;
        }
        if is_script_file(arg) {
            parsed.files.push(arg.clone());
        } else if binary == "bun"
            && !matches!(
                arg.as_str(),
                "test"
                    | "install"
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
