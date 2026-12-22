#!/usr/bin/env python3
import argparse
import json
import os
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

EVAL_DIR = Path(__file__).resolve().parent
ROOT = EVAL_DIR.parent
CACHE = Path(os.environ.get("RASP_EVAL_CACHE", Path.home() / ".cache" / "rasp-eval"))
TOOLS = CACHE / "tools"
JS_BIN = TOOLS / "js" / "node_modules" / ".bin"
PY_BIN = TOOLS / "py" / "bin"
RESULTS = EVAL_DIR / "results"
TIMEOUT = int(os.environ.get("RASP_EVAL_TIMEOUT", "600"))
MAX_FILE_LIST_BYTES = 500_000
SAME_FILES = {
    "fmt-prettier": "the files `prettier --check .` checks: every file outside node_modules, .gitignore and .prettierignore that prettier infers a parser for, listed with prettier's own `getFileInfo`",
    "fmt-biome": "the files `biome format .` processes, from its `--verbose` list",
    "fmt-python": "the `.py` and `.pyi` files `ruff check --show-files` lists",
    "lint-eslint": "the files ESLint lints with the benchmark config, listed with ESLint's own `calculateConfigForFile`",
    "lint-oxlint": "the files `oxlint .` lints, from `oxlint --debug=files`",
    "lint-python": "the `.py` and `.pyi` files `ruff check --show-files` lists",
}
WHOLE_REPOSITORY = "each tool's default run over the whole repository"
TAIL_LINES = 40
ANSI = re.compile(r"\x1b\[[0-9;]*m")
SETUP_ERROR = re.compile(
    r"Cannot find (?:package|module) '[^']+' imported from|ERR_MODULE_NOT_FOUND|Couldn't resolve|Failed to (?:load|parse)|Invalid configuration"
)
STDOUT_SETUP_ERRORS = {"oxlint"}
PRETTIER_PACKAGE = re.compile(
    r"""["'`]((?:@[a-z0-9][\w.-]*/)?(?:[a-z0-9][\w.-]*-)?prettier-[\w.-]+|@[a-z0-9][\w.-]*/prettier(?:-[\w.-]+)?)(?:/[^"'`]*)?["'`]"""
)

JS_PACKAGES = {
    "prettier": ["prettier@3.10.3"],
    "biome": ["@biomejs/biome@2.6.11"],
    "eslint": ["eslint@10.17.0", "@eslint/js@10.0.1", "typescript-eslint@8.76.0"],
    "oxlint": ["oxlint@1.98.0"],
    "knip": ["knip@6.56.2", "typescript@6.0.3"],
}
PY_PACKAGES = {
    "ruff": ["ruff==0.17.7"],
    "black": ["black==26.12.0"],
    "flake8": ["flake8==7.5.0"],
}
BINARY_RELEASES = {
    "rg": "https://github.com/BurntSushi/ripgrep/releases/download/16.0.0/ripgrep-16.0.0-x86_64-unknown-linux-musl.tar.gz",
    "fd": "https://github.com/sharkdp/fd/releases/download/v10.5.2/fd-v10.5.2-x86_64-unknown-linux-musl.tar.gz",
    "typos": "https://github.com/crate-ci/typos/releases/download/v1.52.2/typos-v1.52.2-x86_64-unknown-linux-musl.tar.gz",
    "tokei": "https://github.com/XAMPPRocky/tokei/releases/download/v12.1.2/tokei-x86_64-unknown-linux-musl.tar.gz",
    "rasp": "https://github.com/pulkitxm/rasp/releases/latest/download/rasp-x86_64-unknown-linux-musl.tar.xz",
}

STACKS = {
    "classic": {
        "js": ["prettier", "eslint"],
        "py": ["black", "flake8"],
        "any": ["typos"],
    },
    "modern": {"js": ["biome", "oxlint"], "py": ["ruff"], "any": ["typos"]},
}

CONFIG_PATTERNS = {
    "prettier": [
        r"^\.prettierrc(\..+)?$",
        r"^prettier\.config\.\w+$",
        r"^\.prettierignore$",
    ],
    "biome": [r"^biome\.jsonc?$"],
    "eslint": [r"^\.eslintrc(\..+)?$", r"^eslint\.config\.\w+$", r"^\.eslintignore$"],
    "oxlint": [r"^\.oxlintrc\.json$", r"^oxlint\.config\.\w+$"],
    "ruff": [r"^\.?ruff\.toml$"],
    "flake8": [r"^\.flake8$"],
    "typos": [r"^_?\.?typos\.toml$"],
    "knip": [r"^\.?knip\.jsonc?$", r"^knip\.(config\.)?(ts|js|mjs)$"],
    "ripgrep": [r"^\.rgignore$"],
    "fd": [r"^\.fdignore$"],
    "tokei": [r"^\.?tokeignore$", r"^\.?tokeirc$", r"^tokei\.toml$"],
}
PYPROJECT_SECTIONS = {"ruff": "tool.ruff", "black": "tool.black", "typos": "tool.typos"}
SKIP_DIRS = {
    ".git",
    "node_modules",
    "vendor",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
}

JS_LANGS = {"JavaScript", "TypeScript", "JSX", "TSX", "Vue", "Svelte", "Astro"}


def rasp_binary():
    found = os.environ.get("RASP_BIN")
    if found:
        return found
    for candidate in [
        ROOT / "target" / "release" / "rasp",
        CACHE / "target" / "release" / "rasp",
    ]:
        if candidate.exists():
            return str(candidate)
    sys.exit("build rasp first: cargo build --release, or set RASP_BIN")


def load_manifest():
    return tomllib.loads((EVAL_DIR / "repos.toml").read_text())["repo"]


def slug(name):
    return name.replace("/", "__")


def sh(cmd, cwd=None, env=None, check=True):
    return subprocess.run(
        cmd, cwd=cwd, env=env, check=check, capture_output=True, text=True
    )


def clone(repo):
    dest = CACHE / "repos" / slug(repo["name"])
    marker = dest / ".git" / "rasp-eval-commit"
    if marker.exists() and marker.read_text().strip() == repo["commit"]:
        return dest
    if dest.exists():
        shutil.rmtree(dest)
    dest.mkdir(parents=True)
    sh(["git", "init", "-q"], cwd=dest)
    sh(["git", "remote", "add", "origin", repo["url"]], cwd=dest)
    sh(["git", "fetch", "-q", "--depth", "1", "origin", repo["commit"]], cwd=dest)
    sh(
        ["git", "-c", "advice.detachedHead=false", "checkout", "-q", "FETCH_HEAD"],
        cwd=dest,
    )
    marker.write_text(repo["commit"])
    return dest


def languages(path):
    out = sh(["tokei", "--output", "json"], cwd=path, check=False).stdout
    data = json.loads(out or "{}")
    files = {
        lang: len(info.get("reports", []))
        for lang, info in data.items()
        if lang != "Total"
    }
    total = data.get("Total", {})
    return {
        "files": files,
        "code": total.get("code", 0),
        "js": sum(n for lang, n in files.items() if lang in JS_LANGS) > 0,
        "py": files.get("Python", 0) > 0,
    }


def config_files(path):
    found = {}
    for current, dirs, names in os.walk(path):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        rel = Path(current).relative_to(path)
        for name in names:
            for tool, patterns in CONFIG_PATTERNS.items():
                if any(re.match(p, name) for p in patterns):
                    found.setdefault(tool, []).append(str(rel / name))
            if name == "pyproject.toml":
                text = (Path(current) / name).read_text(errors="ignore")
                for tool, section in PYPROJECT_SECTIONS.items():
                    if re.search(r"^\[" + re.escape(section) + r"[\].]", text, re.M):
                        found.setdefault(tool, []).append(f"{rel / name} [{section}]")
            if name == "setup.cfg" or name == "tox.ini":
                text = (Path(current) / name).read_text(errors="ignore")
                if re.search(r"^\[flake8\]", text, re.M):
                    found.setdefault("flake8", []).append(f"{rel / name} [flake8]")
            if name == "package.json":
                try:
                    pkg = json.loads((Path(current) / name).read_text(errors="ignore"))
                except json.JSONDecodeError:
                    continue
                for key in ("prettier", "eslintConfig", "knip"):
                    if isinstance(pkg, dict) and key in pkg:
                        tool = "eslint" if key == "eslintConfig" else key
                        found.setdefault(tool, []).append(f"{rel / name} [{key}]")
    return found


def package_name(spec):
    if spec.startswith((".", "/")):
        return None
    parts = spec.split("/")
    return "/".join(parts[:2]) if spec.startswith("@") else parts[0]


def prettier_packages(path, configs):
    names, ranges = set(), {}
    for entry in configs:
        file = path / entry.split(" [")[0]
        text = file.read_text(errors="ignore")
        if file.name == "package.json":
            try:
                value = json.loads(text).get("prettier")
            except (json.JSONDecodeError, AttributeError):
                continue
            if isinstance(value, str):
                names.add(package_name(value))
                continue
            text = json.dumps(value)
        names.update(package_name(m) for m in PRETTIER_PACKAGE.findall(text))
    names.discard(None)
    for manifest in path.rglob("package.json"):
        if "node_modules" in manifest.parts:
            continue
        try:
            pkg = json.loads(manifest.read_text(errors="ignore"))
        except json.JSONDecodeError:
            continue
        for key in ("devDependencies", "dependencies"):
            for name, spec in (
                (pkg.get(key) or {}).items() if isinstance(pkg, dict) else []
            ):
                if (
                    name in names
                    and isinstance(spec, str)
                    and re.match(r"^[\^~]?\d", spec)
                ):
                    ranges.setdefault(name, spec)
    return [
        f"{name}@{ranges[name]}" if name in ranges else name for name in sorted(names)
    ]


def remove_prettier_packages(path):
    for leftover in ("node_modules", "package.json", "package-lock.json"):
        target = path.parent / leftover
        if target.is_dir():
            shutil.rmtree(target, ignore_errors=True)
        else:
            target.unlink(missing_ok=True)


def install_prettier_packages(path, configs):
    packages = prettier_packages(path, configs)
    remove_prettier_packages(path)
    if not packages:
        return None
    (path.parent / "package.json").write_text('{"private": true}\n')
    installed, failed = [], {}
    for package in packages:
        proc = sh(
            [
                "npm",
                "install",
                "--no-audit",
                "--no-fund",
                "--ignore-scripts",
                "--prefix",
                str(path.parent),
                package,
            ],
            check=False,
        )
        if proc.returncode == 0:
            installed.append(package)
        else:
            reasons = [
                line
                for line in proc.stderr.splitlines()
                if line.startswith("npm error") and "log of this run" not in line
            ]
            failed[package] = tail("\n".join(reasons[:2]))
    return {"installed": installed, "failed": failed}


def eslint_config():
    target = TOOLS / "js" / "eslint.config.mjs"
    target.write_text(
        "import js from '@eslint/js';\n"
        "import tseslint from 'typescript-eslint';\n"
        "export default tseslint.config(\n"
        "  { ignores: ['**/node_modules/**', '**/dist/**', '**/build/**', '**/vendor/**', '**/*.min.js'] },\n"
        "  js.configs.recommended,\n"
        "  ...tseslint.configs.recommended,\n"
        ");\n"
    )
    return str(target)


def relative(files, path):
    return [
        os.path.relpath(file, path) if os.path.isabs(file) else file
        for file in (line.strip() for line in files)
        if file
    ]


LOCK_FILES = {
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "deno.lock",
    "composer.lock",
    "Pipfile.lock",
    "flake.lock",
    "Cargo.lock",
    "poetry.lock",
    "uv.lock",
    "pdm.lock",
}


def without_lock_files(files):
    return [file for file in files if Path(file).name not in LOCK_FILES]


def python_files(path):
    out = sh(
        [str(PY_BIN / "ruff"), "check", "--show-files", "."], cwd=path, check=False
    ).stdout
    return [
        file
        for file in relative(out.splitlines(), path)
        if Path(file).suffix in (".py", ".pyi")
    ]


def node_files(tool, path):
    script = TOOLS / "js" / "list-files.mjs"
    shutil.copyfile(Path(__file__).with_name("list-files.mjs"), script)
    return without_lock_files(
        relative(
            sh(
                ["node", str(script), tool, str(path), eslint_config()], cwd=path
            ).stdout.splitlines(),
            path,
        )
    )


def biome_files(path):
    out = sh(
        [
            str(JS_BIN / "biome"),
            "format",
            "--verbose",
            "--colors=off",
            "--max-diagnostics=0",
            "--files-ignore-unknown=true",
            ".",
        ],
        cwd=path,
        check=False,
    )
    lines = (out.stdout + out.stderr).splitlines()
    start = next(
        (n for n, line in enumerate(lines) if "Files processed:" in line), None
    )
    if start is None:
        out.check_returncode()
        return []
    files = []
    for line in lines[start + 1 :]:
        if not line.strip():
            continue
        match = re.match(r"^\s+- (.+)$", line)
        if not match:
            break
        files.append(match.group(1))
    return relative(files, path)


def oxlint_files(path):
    out = sh([str(JS_BIN / "oxlint"), "--debug=files", "."], cwd=path)
    return relative(out.stdout.splitlines(), path)


def file_lists(info, path):
    listers = {}
    if info["js"]:
        listers["fmt-prettier"] = lambda: node_files("prettier", path)
        listers["fmt-biome"] = lambda: biome_files(path)
        listers["lint-eslint"] = lambda: node_files("eslint", path)
        listers["lint-oxlint"] = lambda: oxlint_files(path)
    if info["py"]:
        listers["fmt-python"] = lambda: python_files(path)
        listers["lint-python"] = listers["fmt-python"]
    lists, errors = {}, {}
    for task, lister in listers.items():
        try:
            lists[task] = lister()
        except subprocess.CalledProcessError as error:
            text = f"{error.stderr or ''}\n{error.stdout or ''}"
            lines = [line for line in ANSI.sub("", text).splitlines() if line.strip()]
            reason = setup_line(text) or (
                lines[-1] if lines else f"exit {error.returncode}"
            )
            errors[task] = f"listing its files failed: {tail(reason)}"
    return lists, errors


def with_files(cmd, files, scripts):
    script = scripts / f"{len(list(scripts.iterdir()))}.sh"
    script.write_text(
        "exec " + " ".join(shlex.quote(arg) for arg in [*cmd, *files]) + "\n"
    )
    return ["sh", str(script)]


def spec(cmd, env=None, fresh=()):
    return {"cmd": cmd, "env": env or {}, "fresh": list(fresh)}


def cold(pairs, scratch):
    black_cache = str(scratch / "black-cache")
    out = {}
    for task, tools in pairs.items():
        out[task] = {}
        for tool, cmd in tools.items():
            if tool == "rasp":
                out[task][tool] = spec(cmd, {"RASP_NO_CACHE": "1"})
            elif tool == "black":
                out[task][tool] = spec(
                    cmd, {"BLACK_CACHE_DIR": black_cache}, [black_cache]
                )
            else:
                out[task][tool] = spec(cmd)
    return out


def same_file_commands(rasp):
    ruff = str(PY_BIN / "ruff")
    return {
        "fmt-prettier": {
            "rasp": [rasp, "fmt", "--check"],
            "prettier": [str(JS_BIN / "prettier"), "--check"],
        },
        "fmt-biome": {
            "rasp": [rasp, "fmt", "--check"],
            "biome": [str(JS_BIN / "biome"), "format", "--files-ignore-unknown=true"],
        },
        "fmt-python": {
            "rasp": [rasp, "fmt", "--check", "--force-exclude"],
            "ruff format": [ruff, "format", "--check", "--no-cache", "--force-exclude"],
            "black": [str(PY_BIN / "black"), "--check", "--quiet"],
        },
        "lint-eslint": {
            "rasp": [rasp, "lint"],
            "eslint": [
                str(JS_BIN / "eslint"),
                "--config",
                eslint_config(),
                "--no-warn-ignored",
            ],
        },
        "lint-oxlint": {
            "rasp": [rasp, "lint"],
            "oxlint": [str(JS_BIN / "oxlint")],
        },
        "lint-python": {
            "rasp": [rasp, "lint", "--force-exclude"],
            "ruff check": [ruff, "check", "--quiet", "--no-cache", "--force-exclude"],
            "flake8": [str(PY_BIN / "flake8"), "--quiet"],
        },
    }


def commands(info, lists=None, scripts=None):
    rasp = rasp_binary()
    pairs = {
        "check": {"rasp": [rasp, "check"]},
        "fmt": {"rasp": [rasp, "fmt", "--check", "."]},
        "lint": {"rasp": [rasp, "lint"]},
        "spell": {"rasp": [rasp, "spell"], "typos": ["typos"]},
        "grep": {"rasp": [rasp, "grep", "TODO|FIXME"], "rg": ["rg", "TODO|FIXME"]},
        "files": {"rasp": [rasp, "files"], "fd": ["fd"]},
        "loc": {"rasp": [rasp, "loc"], "tokei": ["tokei"]},
    }
    if info["js"]:
        pairs["fmt"]["prettier"] = [str(JS_BIN / "prettier"), "--check", "."]
        pairs["fmt"]["biome"] = [
            str(JS_BIN / "biome"),
            "format",
            "--files-ignore-unknown=true",
            ".",
        ]
        pairs["lint"]["eslint"] = [
            str(JS_BIN / "eslint"),
            "--config",
            eslint_config(),
            "--no-warn-ignored",
            ".",
        ]
        pairs["lint"]["oxlint"] = [str(JS_BIN / "oxlint"), "."]
    if info["py"]:
        pairs["fmt"]["ruff format"] = [
            str(PY_BIN / "ruff"),
            "format",
            "--check",
            "--no-cache",
            ".",
        ]
        pairs["fmt"]["black"] = [str(PY_BIN / "black"), "--check", "--quiet", "."]
        pairs["lint"]["ruff check"] = [
            str(PY_BIN / "ruff"),
            "check",
            "--quiet",
            "--no-cache",
            ".",
        ]
        pairs["lint"]["flake8"] = [str(PY_BIN / "flake8"), "--quiet", "."]
    for task, files in (lists or {}).items():
        if files:
            pairs[task] = {
                tool: with_files(cmd, files, scripts)
                for tool, cmd in same_file_commands(rasp)[task].items()
            }
    return cold(pairs, scripts or Path(tempfile.gettempdir()))


def empty(dirs):
    for directory in dirs:
        shutil.rmtree(directory, ignore_errors=True)
        Path(directory).mkdir(parents=True)


def run_env(extra):
    return {**os.environ, **extra}


def setup_line(text):
    return next(
        (
            line.strip()
            for line in ANSI.sub("", text).splitlines()
            if SETUP_ERROR.search(line)
        ),
        None,
    )


def setup_error(tool, output, errors):
    return setup_line(errors) or (
        setup_line(output) if tool in STDOUT_SETUP_ERRORS else None
    )


def tail(text):
    lines = (
        ANSI.sub("", text)
        .replace(str(CACHE), "$RASP_EVAL_CACHE")
        .splitlines()[-TAIL_LINES:]
    )
    return "\n".join(line[:300] for line in lines)


def probe(tool, cmd, cwd, env=None, fresh=()):
    empty(fresh)
    with (
        tempfile.NamedTemporaryFile("r", suffix=".time") as out,
        tempfile.TemporaryFile() as stdout,
        tempfile.TemporaryFile() as stderr,
    ):
        start = time.perf_counter()
        try:
            proc = subprocess.run(
                [
                    "/usr/bin/time",
                    "-f",
                    "%M",
                    "-o",
                    out.name,
                    "timeout",
                    str(TIMEOUT),
                    *cmd,
                ],
                cwd=cwd,
                env=run_env(env or {}),
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
            )
        finally:
            elapsed = time.perf_counter() - start
        lines = [
            line
            for line in Path(out.name).read_text().splitlines()
            if line.strip().isdigit()
        ]
        rss_kb = int(lines[-1]) if lines else None
        stdout.seek(0)
        stderr.seek(0)
        output = stdout.read().decode(errors="replace")
        errors = stderr.read().decode(errors="replace")
    code = proc.returncode
    status = "ok"
    if code == 124:
        status = "timeout"
    elif code not in (0, 1) and not (code == 2 and Path(cmd[0]).name == "typos"):
        status = "error"
    result = {
        "exit": code,
        "status": status,
        "probe_s": elapsed,
        "rss_mb": rss_kb / 1024 if rss_kb else None,
        "stderr": errors.replace(str(CACHE), "$RASP_EVAL_CACHE")[-400:],
    }
    if code != 0:
        result["stdout_tail"] = tail(output)
        result["stderr_tail"] = tail(errors)
        setup = setup_error(tool, output, errors)
        if setup:
            result["setup_error"] = tail(setup)
            result["status"] = "error"
    return result


def prepare_args(fresh):
    if not fresh:
        return []
    script = " && ".join(
        f"rm -rf {shlex.quote(d)} && mkdir -p {shlex.quote(d)}" for d in fresh
    )
    return ["--prepare", shlex.join(["sh", "-c", script])]


def hyperfine(cmd, cwd, probe_s, env=None, fresh=()):
    runs = 10 if probe_s < 0.5 else 5 if probe_s < 5 else 3
    with tempfile.NamedTemporaryFile("r", suffix=".json") as out:
        subprocess.run(
            [
                "hyperfine",
                "-N",
                "-i",
                "--style",
                "none",
                "--warmup",
                "0" if runs == 1 else "1",
                "--runs",
                str(runs),
                *prepare_args(fresh),
                "--export-json",
                out.name,
                subprocess.list2cmdline(cmd),
            ],
            cwd=cwd,
            env=run_env(env or {}),
            check=True,
            capture_output=True,
        )
        result = json.loads(Path(out.name).read_text())["results"][0]["summary"]
    wall = result["time_wall_clock"]
    measured = {
        "median_s": wall["median"],
        "mean_s": wall["mean"],
        "stddev_s": wall.get("stddev"),
        "runs": runs,
    }
    memory = result.get("memory_peak_resident")
    if memory:
        measured["rss_mb"] = memory["max"] / 1024 / 1024
    return measured


def bench_repo(name, path, meta):
    info = languages(path)
    result = {
        **meta,
        "name": name,
        "languages": info["files"],
        "code_lines": info["code"],
        "has_js": info["js"],
        "has_py": info["py"],
        "config_files": config_files(path),
        "commands": {},
    }
    if info["js"]:
        setup = install_prettier_packages(
            path, result["config_files"].get("prettier", [])
        )
        if setup:
            result["prettier_packages"] = setup
    scripts = Path(tempfile.mkdtemp(prefix="rasp-eval-scripts-", dir=CACHE))
    lists, skipped = file_lists(info, path)
    result["file_lists"] = {
        task: {"files": len(files), "source": SAME_FILES[task]}
        for task, files in lists.items()
    }
    for task, files in list(lists.items()):
        listed = sum(len(shlex.quote(file)) + 1 for file in files)
        if listed > MAX_FILE_LIST_BYTES:
            skipped[task] = (
                f"{len(files)} files make a {listed:,} byte command line, over the {MAX_FILE_LIST_BYTES:,} byte limit"
            )
            del lists[task]
    if skipped:
        result["skipped"] = skipped
    try:
        measure_commands(result, commands(info, lists, scripts), path)
    finally:
        shutil.rmtree(scripts, ignore_errors=True)
        remove_prettier_packages(path)
    for task in result.get("skipped", {}):
        result["commands"][task] = {}
    return result


REPEAT_TASKS = ("check", "fmt", "lint", "spell")


def timed_run(tool, command, path, env, fresh=()):
    measured = probe(tool, command, path, env, fresh)
    if measured["status"] == "ok" and measured["probe_s"] >= 10:
        measured.update(
            {
                "median_s": measured["probe_s"],
                "mean_s": measured["probe_s"],
                "stddev_s": None,
                "runs": 1,
            }
        )
    elif measured["status"] == "ok":
        measured.update(hyperfine(command, path, measured["probe_s"], env, fresh))
    else:
        measured["median_s"] = None
    return measured


def repeat_run(command, path):
    cache = Path(tempfile.mkdtemp(prefix="rasp-eval-repeat-", dir=CACHE))
    env = {"RASP_CACHE_DIR": str(cache)}
    try:
        prime = probe("rasp", command, path, env)
        measured = timed_run("rasp", command, path, env)
        measured["prime_s"] = prime["probe_s"]
    finally:
        shutil.rmtree(cache, ignore_errors=True)
    return measured


def reset(path):
    subprocess.run(["git", "checkout", "-q", "--", "."], cwd=path, capture_output=True)
    subprocess.run(
        ["git", "clean", "-qfdx", "-e", ".git"], cwd=path, capture_output=True
    )


def measure_commands(result, pairs, path):
    for task, tools in pairs.items():
        result["commands"][task] = {}
        for tool, command in tools.items():
            measured = timed_run(
                tool, command["cmd"], path, command["env"], command["fresh"]
            )
            reset(path)
            if tool == "rasp" and task in REPEAT_TASKS:
                measured["repeat"] = repeat_run(command["cmd"], path)
                reset(path)
            result["commands"][task][tool] = measured
            repeat = measured.get("repeat", {}).get("median_s")
            print(
                f"  {task:11} {tool:12} {measured['status']:8} {measured.get('median_s') or 0:8.3f}s"
                + (f"  repeat run {repeat:8.3f}s" if repeat is not None else ""),
                flush=True,
            )


def cmd_pin(_):
    text = (EVAL_DIR / "repos.toml").read_text()
    for repo in load_manifest():
        sha = sh(["git", "ls-remote", repo["url"], "HEAD"]).stdout.split()[0]
        text = text.replace(repo["commit"], sha)
    (EVAL_DIR / "repos.toml").write_text(text)


def cmd_bench(args):
    out_dir = Path(args.out) if args.out else RESULTS / "repos"
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir.parent / "environment.json").write_text(
        json.dumps(environment(), indent=1) + "\n"
    )
    if args.local:
        targets = [
            (Path(p).name, Path(p).resolve(), {"category": "local"}) for p in args.local
        ]
    else:
        repos = load_manifest()
        if args.only:
            repos = [r for r in repos if r["name"] in args.only]
        targets = []
        for repo in repos:
            targets.append(
                (
                    repo["name"],
                    None,
                    {
                        key: repo[key]
                        for key in (
                            "category",
                            "language",
                            "stars",
                            "group",
                            "url",
                            "commit",
                        )
                        if key in repo
                    },
                )
            )
    for index, (name, path, meta) in enumerate(targets, 1):
        dest = out_dir / f"{slug(name)}.json"
        if dest.exists() and not args.force:
            continue
        print(f"[{index}/{len(targets)}] {name}", flush=True)
        if args.local:
            work = Path(tempfile.mkdtemp(prefix="rasp-eval-local-"))
            subprocess.run(
                ["git", "clone", "-q", "--no-hardlinks", str(path), str(work / "repo")],
                check=True,
            )
            path = work / "repo"
        else:
            repo = next(r for r in load_manifest() if r["name"] == name)
            try:
                path = clone(repo)
            except subprocess.CalledProcessError as error:
                print(f"  clone failed: {error.stderr}", flush=True)
                continue
        try:
            dest.write_text(json.dumps(bench_repo(name, path, meta), indent=1) + "\n")
        finally:
            if args.local:
                shutil.rmtree(path.parent, ignore_errors=True)
            elif not args.keep:
                shutil.rmtree(path, ignore_errors=True)


def dir_size(path):
    return sum(
        f.stat().st_size
        for f in Path(path).rglob("*")
        if f.is_file() and not f.is_symlink()
    )


def timed(cmd, **kwargs):
    start = time.perf_counter()
    subprocess.run(cmd, check=True, capture_output=True, **kwargs)
    return time.perf_counter() - start


def measure_npm(tool, packages, scratch):
    cache = scratch / f"npm-cache-{tool}"
    result = {}
    for phase in ("cold", "cached"):
        work = scratch / f"npm-{tool}-{phase}"
        work.mkdir()
        (work / "package.json").write_text('{"private":true}')
        result[f"install_{phase}_s"] = timed(
            [
                "npm",
                "install",
                "--no-audit",
                "--no-fund",
                "--cache",
                str(cache),
                *(["--prefer-offline"] if phase == "cached" else []),
                *packages,
            ],
            cwd=work,
        )
    modules = work / "node_modules"
    result["installed_bytes"] = dir_size(modules)
    listed = subprocess.run(
        ["npm", "ls", "--all", "--parseable"], cwd=work, capture_output=True, text=True
    ).stdout.split()
    result["dependencies"] = len(set(listed)) - 1 - len(packages)
    return result


def measure_pip(tool, packages, scratch):
    cache = scratch / f"pip-cache-{tool}"
    result = {}
    for phase in ("cold", "cached"):
        venv = scratch / f"venv-{tool}-{phase}"
        subprocess.run([sys.executable, "-m", "venv", str(venv)], check=True)
        site = next(venv.glob("lib/python*/site-packages"))
        before_bytes = dir_size(site)
        before = {p.name for p in site.glob("*.dist-info")}
        result[f"install_{phase}_s"] = timed(
            [
                str(venv / "bin" / "pip"),
                "install",
                "-q",
                "--cache-dir",
                str(cache),
                *packages,
            ]
        )
    result["installed_bytes"] = (
        dir_size(site)
        - before_bytes
        + sum(
            f.stat().st_size
            for f in (venv / "bin").iterdir()
            if f.is_file()
            and f.name not in ("python", "python3", "pip", "pip3")
            and not f.is_symlink()
        )
    )
    result["dependencies"] = len(
        {p.name for p in site.glob("*.dist-info")} - before
    ) - len(packages)
    return result


def measure_binary(tool, url, scratch):
    work = scratch / f"bin-{tool}"
    work.mkdir()
    archive = work / Path(url).name
    result = {"install_cold_s": timed(["curl", "-fsSL", "-o", str(archive), url])}
    result["install_cold_s"] += timed(["tar", "xf", str(archive), "-C", str(work)])
    start = time.perf_counter()
    shutil.copy(archive, work / "restored")
    subprocess.run(["tar", "xf", str(work / "restored"), "-C", str(work)], check=True)
    result["install_cached_s"] = time.perf_counter() - start
    exe = "rasp" if tool == "rasp" else tool
    binaries = [p for p in work.rglob(exe) if p.is_file()]
    result["installed_bytes"] = binaries[0].stat().st_size if binaries else None
    result["dependencies"] = 0
    return result


def cmd_toolchain(_):
    scratch = Path(tempfile.mkdtemp(prefix="rasp-eval-toolchain-"))
    tools = {}
    try:
        for tool, packages in JS_PACKAGES.items():
            print(f"npm {tool}", flush=True)
            tools[tool] = {
                "ecosystem": "npm",
                "packages": packages,
                **measure_npm(tool, packages, scratch),
            }
        for tool, packages in PY_PACKAGES.items():
            print(f"pip {tool}", flush=True)
            tools[tool] = {
                "ecosystem": "pip",
                "packages": packages,
                **measure_pip(tool, packages, scratch),
            }
        for tool, url in BINARY_RELEASES.items():
            print(f"binary {tool}", flush=True)
            tools[tool] = {
                "ecosystem": "binary",
                "packages": [url],
                **measure_binary(tool, url, scratch),
            }
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    tools["rasp"]["installed_bytes"] = Path(rasp_binary()).stat().st_size
    RESULTS.mkdir(parents=True, exist_ok=True)
    (RESULTS / "toolchain.json").write_text(json.dumps(tools, indent=1) + "\n")


def median(values):
    values = [v for v in values if v is not None]
    return statistics.median(values) if values else None


def geomean(values):
    values = [v for v in values if v]
    return statistics.geometric_mean(values) if values else None


def stack_tools(stack, repo):
    tools = list(STACKS[stack]["any"])
    if repo["has_js"]:
        tools += STACKS[stack]["js"]
    if repo["has_py"]:
        tools += STACKS[stack]["py"]
    return tools


TOOL_COMMANDS = {
    "prettier": [("fmt", "prettier")],
    "biome": [("fmt", "biome")],
    "eslint": [("lint", "eslint")],
    "oxlint": [("lint", "oxlint")],
    "black": [("fmt", "black")],
    "flake8": [("lint", "flake8")],
    "ruff": [("fmt", "ruff format"), ("lint", "ruff check")],
    "typos": [("spell", "typos")],
}
RASP_CI = [("check", "rasp"), ("fmt", "rasp"), ("lint", "rasp"), ("spell", "rasp")]


def run_time(repo, pairs, repeat=False):
    total = 0.0
    for task, tool in pairs:
        entry = repo["commands"].get(task, {}).get(tool)
        if entry and repeat:
            entry = entry.get("repeat")
        if not entry or entry.get("median_s") is None:
            return None
        total += entry["median_s"]
    return total


def ci_times(repo, toolchain):
    out = {}
    for stack in STACKS:
        tools = stack_tools(stack, repo)
        pairs = [pair for tool in tools for pair in TOOL_COMMANDS[tool]]
        runtime = run_time(repo, pairs)
        if runtime is None:
            out[stack] = None
            continue
        out[stack] = {
            "tools": tools,
            "run_s": runtime,
            "cold_s": runtime + sum(toolchain[t]["install_cold_s"] for t in tools),
            "cached_s": runtime + sum(toolchain[t]["install_cached_s"] for t in tools),
        }
    for stack, repeat in (("rasp", False), ("rasp repeat run", True)):
        runtime = run_time(repo, RASP_CI, repeat)
        out[stack] = (
            None
            if runtime is None
            else {
                "tools": ["rasp"],
                "run_s": runtime,
                "cold_s": runtime + toolchain["rasp"]["install_cold_s"],
                "cached_s": runtime + toolchain["rasp"]["install_cached_s"],
            }
        )
    return out


def parses_partially(task, tool, entry):
    if entry["status"] != "error":
        return False
    if entry.get("setup_error"):
        return tool == "rasp" and task in REPEAT_TASKS
    if entry["exit"] != 2:
        return False
    if tool in ("prettier", "eslint"):
        return "Cannot find" not in entry["stderr"]
    return tool == "rasp" and task in ("fmt", "fmt-prettier", "fmt-biome")


def normalize(repo):
    for task, tools in repo["commands"].items():
        for tool, entry in tools.items():
            if parses_partially(task, tool, entry):
                entry["status"] = "partial"
                entry["median_s"] = entry.get("median_s") or entry["probe_s"]
                entry["runs"] = entry.get("runs") or 1
    return repo


SCOPED = {
    ("fmt", "prettier"): "fmt-prettier",
    ("fmt", "biome"): "fmt-biome",
    ("fmt", "ruff format"): "fmt-python",
    ("fmt", "black"): "fmt-python",
    ("lint", "eslint"): "lint-eslint",
    ("lint", "oxlint"): "lint-oxlint",
    ("lint", "ruff check"): "lint-python",
    ("lint", "flake8"): "lint-python",
}


def summarize(repos, toolchain):
    comparisons = {}
    for repo in repos:
        repo["ci"] = ci_times(repo, toolchain)
        for task, tools in repo["commands"].items():
            rasp = tools.get("rasp", {})
            for tool, entry in tools.items():
                scoped = SCOPED.get((task, tool))
                if tool == "rasp" or scoped in repo["commands"]:
                    continue
                if scoped and not repo["file_lists"].get(scoped, {}).get("files"):
                    continue
                key = f"{task}:{tool}"
                bucket = comparisons.setdefault(
                    key,
                    {
                        "task": task,
                        "tool": tool,
                        "speedups": [],
                        "rss_ratios": [],
                        "slower": [],
                        "failed_tool": 0,
                        "failed_rasp": 0,
                        "rasp_s": [],
                        "rasp_repeat_s": [],
                        "tool_s": [],
                    },
                )
                if entry.get("median_s") is None:
                    bucket["failed_tool"] += 1
                    continue
                if rasp.get("median_s") is None:
                    bucket["failed_rasp"] += 1
                    continue
                speedup = entry["median_s"] / rasp["median_s"]
                bucket["speedups"].append(speedup)
                bucket["rasp_s"].append(rasp["median_s"])
                repeat = rasp.get("repeat", {}).get("median_s")
                if repeat is not None:
                    bucket["rasp_repeat_s"].append(repeat)
                bucket["tool_s"].append(entry["median_s"])
                if entry.get("rss_mb") and rasp.get("rss_mb"):
                    bucket["rss_ratios"].append(entry["rss_mb"] / rasp["rss_mb"])
                if speedup < 1:
                    bucket["slower"].append({"repo": repo["name"], "speedup": speedup})
    table = []
    for bucket in comparisons.values():
        table.append(
            {
                "task": bucket["task"],
                "tool": bucket["tool"],
                "repos": len(bucket["speedups"]),
                "median_speedup": median(bucket["speedups"]),
                "geomean_speedup": geomean(bucket["speedups"]),
                "min_speedup": min(bucket["speedups"], default=None),
                "max_speedup": max(bucket["speedups"], default=None),
                "total_rasp_s": sum(bucket["rasp_s"]),
                "median_rasp_s": median(bucket["rasp_s"]),
                "median_rasp_repeat_s": median(bucket["rasp_repeat_s"]),
                "total_tool_s": sum(bucket["tool_s"]),
                "median_rss_ratio": median(bucket["rss_ratios"]),
                "rasp_slower": sorted(bucket["slower"], key=lambda s: s["speedup"]),
                "failed_tool": bucket["failed_tool"],
                "failed_rasp": bucket["failed_rasp"],
                "file_list": SAME_FILES.get(bucket["task"], WHOLE_REPOSITORY),
            }
        )
    order = [
        "check",
        "fmt",
        "fmt-prettier",
        "fmt-biome",
        "fmt-python",
        "lint",
        "lint-eslint",
        "lint-oxlint",
        "lint-python",
        "spell",
        "grep",
        "files",
        "loc",
    ]
    table.sort(key=lambda row: (order.index(row["task"]), row["tool"]))
    replaced = [t for t in toolchain if t not in ("rasp", "knip")]
    ci = {}
    for stack in [*STACKS, "rasp", "rasp repeat run"]:
        rows = [
            repo["ci"][stack]
            for repo in repos
            if repo["ci"].get(stack)
            and all(repo["ci"].get(s) for s in [*STACKS, "rasp"])
        ]
        ci[stack] = {
            "repos": len(rows),
            "median_cold_s": median([r["cold_s"] for r in rows]),
            "median_cached_s": median([r["cached_s"] for r in rows]),
            "median_run_s": median([r["run_s"] for r in rows]),
            "total_cold_s": sum(r["cold_s"] for r in rows),
            "total_cached_s": sum(r["cached_s"] for r in rows),
        }
    configs = [sum(len(v) for v in repo["config_files"].values()) for repo in repos]
    rasp_failures = {}
    for repo in repos:
        for task, tools in repo["commands"].items():
            entry = tools.get("rasp", {})
            if entry.get("status") not in (None, "ok"):
                rasp_failures.setdefault(task, []).append(
                    {
                        "repo": repo["name"],
                        "status": entry["status"],
                        "exit": entry.get("exit"),
                        "stderr": entry.get("stderr", "")[-200:],
                    }
                )
    repeat = {}
    for task in REPEAT_TASKS:
        pairs = [
            (entry.get("median_s"), entry.get("repeat", {}).get("median_s"))
            for repo in repos
            for entry in [repo["commands"].get(task, {}).get("rasp", {})]
        ]
        pairs = [(c, r) for c, r in pairs if c is not None and r is not None]
        repeat[task] = {
            "repos": len(pairs),
            "median_cold_s": median([c for c, _ in pairs]),
            "median_repeat_s": median([r for _, r in pairs]),
            "median_ratio": median([c / r for c, r in pairs if r]),
        }
    whole = {}
    for task in ("fmt", "lint"):
        times = [
            entry["median_s"]
            for repo in repos
            for entry in [repo["commands"].get(task, {}).get("rasp", {})]
            if entry.get("median_s") is not None
        ]
        whole[task] = {
            "label": f"rasp {task}, whole repository",
            "repos": len(times),
            "median_s": median(times),
            "total_s": sum(times),
        }
    return {
        "repo_count": len(repos),
        "comparisons": table,
        "whole_repository": whole,
        "repeat": repeat,
        "toolchain": {
            "tools": toolchain,
            "replaced_bytes": sum(
                toolchain[t]["installed_bytes"] or 0 for t in replaced
            ),
            "replaced_dependencies": sum(
                toolchain[t]["dependencies"] for t in replaced
            ),
            "replaced_tools": replaced,
            "rasp_bytes": toolchain["rasp"]["installed_bytes"],
        },
        "ci": ci,
        "config_files": {
            "total": sum(configs),
            "repos_with_any": sum(1 for c in configs if c),
            "median": median(configs),
            "max": max(configs, default=0),
        },
        "rasp_failures": rasp_failures,
    }


def label(task):
    command, _, files = task.partition("-")
    if not files:
        return task
    if files == "python":
        return f"{command} (same Python files)"
    return f"{command} ({files}'s files)"


def fmt_s(value):
    if value is None:
        return "n/a"
    return f"{value * 1000:.0f} ms" if value < 1 else f"{value:.2f} s"


def fmt_x(value):
    return "n/a" if value is None else f"{value:.2f}x"


def fmt_mb(value):
    return "n/a" if value is None else f"{value / 1e6:.1f} MB"


def verdict(speedup):
    if speedup is None:
        return "n/a"
    if speedup >= 1:
        return f"rasp {speedup:.2f}x faster"
    return f"rasp {1 / speedup:.2f}x slower"


def startup():
    rows = {}
    for name, cmd in {
        "rasp": [rasp_binary(), "--version"],
        "rg": ["rg", "--version"],
        "fd": ["fd", "--version"],
        "tokei": ["tokei", "--version"],
        "typos": ["typos", "--version"],
    }.items():
        rows[name] = hyperfine(cmd, Path.cwd(), 0, {"RASP_NO_CACHE": "1"})["median_s"]
    return rows


def render_markdown(summary, repos, title, intro, env):
    lines = [f"# {title}", "", *intro, ""]
    lines += ["## Headline", ""]
    for row in summary["comparisons"]:
        if row["repos"]:
            slower = len(row["rasp_slower"])
            lines.append(
                f"- `rasp {label(row['task'])}` vs {row['tool']}: {verdict(row['median_speedup'])} at the median over {row['repos']} repos (geomean {fmt_x(row['geomean_speedup'])}); rasp slower on {slower} of them."
            )
    for task, row in summary["whole_repository"].items():
        if row["repos"]:
            lines.append(
                f"- `{row['label']}` (`rasp {task}{' --check .' if task == 'fmt' else ''}`, every language rasp supports, as users run it; compared with nothing): median {fmt_s(row['median_s'])} over {row['repos']} repos, {fmt_s(row['total_s'])} in total."
            )
    check_times = [r["commands"]["check"]["rasp"].get("median_s") for r in repos]
    lines.append(
        f"- `rasp check` (native policy rules, nothing comparable to time it against): median {fmt_s(median(check_times))}, slowest {fmt_s(max([t for t in check_times if t is not None], default=None))}."
    )
    for task, row in summary["repeat"].items():
        if row["repos"]:
            lines.append(
                f"- `rasp {task}` repeat run, with its result cache kept from a priming run as in a pre-commit hook or a CI run that restores the cache: median {fmt_s(row['median_repeat_s'])} against {fmt_s(row['median_cold_s'])} cold over {row['repos']} repos ({fmt_x(row['median_ratio'])} faster at the median). The comparisons above are all cold."
            )
    tc = summary["toolchain"]
    lines += [
        f"- Toolchain: {len(tc['replaced_tools'])} replaced tools take {fmt_mb(tc['replaced_bytes'])} with {tc['replaced_dependencies']} transitive dependencies; rasp is one {fmt_mb(tc['rasp_bytes'])} binary with none.",
        f"- Config files: {summary['config_files']['total']} tool config files across {summary['config_files']['repos_with_any']} repos (median {summary['config_files']['median']}, max {summary['config_files']['max']}).",
        "",
        "## Speed by command",
        "",
        "Startup alone (`--version`, median): "
        + ", ".join(
            f"{name} {fmt_s(value)}" for name, value in env["startup_s"].items()
        )
        + ".",
        "",
        "Speedup is the replaced tool's median wall time divided by rasp's on the same repo, both cold; below 1x means rasp was slower. RSS ratio is the tool's peak RSS divided by rasp's. Repeat run is rasp's median time on the same repos with its result cache kept from a priming run; it is not part of the speedup.",
        "",
        "| Command | Compared with | Repos | Median speedup | Geomean | Range | Median rasp | Repeat run | Total rasp | Total tool | Median RSS ratio | rasp slower on | Tool failed | rasp failed |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for row in summary["comparisons"]:
        lines.append(
            f"| `rasp {label(row['task'])}` | {row['tool']} | {row['repos']} | {fmt_x(row['median_speedup'])} | {fmt_x(row['geomean_speedup'])} | "
            f"{fmt_x(row['min_speedup'])} to {fmt_x(row['max_speedup'])} | {fmt_s(row['median_rasp_s'])} | {fmt_s(row['median_rasp_repeat_s'])} | {fmt_s(row['total_rasp_s'])} | {fmt_s(row['total_tool_s'])} | "
            f"{fmt_x(row['median_rss_ratio'])} | {len(row['rasp_slower'])} | {row['failed_tool']} | {row['failed_rasp']} |"
        )
    skipped = [
        (repo["name"], task, reason)
        for repo in repos
        for task, reason in repo.get("skipped", {}).items()
    ]
    if skipped:
        lines += [
            "",
            "Skipped comparisons: "
            + "; ".join(
                f"`rasp {label(task)}` on {name} ({reason})"
                for name, task, reason in skipped
            )
            + ".",
        ]
    setup = [
        (repo["name"], task, tool, entry["setup_error"])
        for repo in repos
        for task, tools in repo["commands"].items()
        for tool, entry in tools.items()
        if entry.get("setup_error") and entry["status"] == "error"
    ]
    if setup:
        lines += [
            "",
            "Tool setup failures, counted as that tool failing: "
            + "; ".join(
                f"{tool} for `rasp {label(task)}` on {name} ({reason.splitlines()[0][:160]})"
                for name, task, tool, reason in setup
            )
            + ".",
        ]
    slow_rows = [(row, s) for row in summary["comparisons"] for s in row["rasp_slower"]]
    if slow_rows:
        lines += [
            "",
            "## Where rasp is slower",
            "",
            "| Command | Compared with | Repo | Speedup |",
            "| --- | --- | --- | --- |",
        ]
        for row, s in sorted(slow_rows, key=lambda item: item[1]["speedup"])[:60]:
            lines.append(
                f"| `rasp {label(row['task'])}` | {row['tool']} | {s['repo']} | {fmt_x(s['speedup'])} |"
            )
        if len(slow_rows) > 60:
            lines.append(f"| ... | | {len(slow_rows) - 60} more in results JSON | |")
    lines += [
        "",
        "## Toolchain size",
        "",
        "| Tool | Source | Installed size | Transitive dependencies | Cold install | Cached install |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for tool, data in tc["tools"].items():
        lines.append(
            f"| {tool} | {data['ecosystem']} | {fmt_mb(data['installed_bytes'])} | {data['dependencies']} | {fmt_s(data['install_cold_s'])} | {fmt_s(data['install_cached_s'])} |"
        )
    lines += [
        "",
        "npm and pip packages are installed into a fresh directory or virtualenv; dependencies are the transitive packages beyond the tool itself. Binaries are the musl release tarballs from GitHub (tokei 12.1.2, the newest tokei release with binaries). rasp's install times download the latest published release, while its installed size is the binary benchmarked here. knip is listed for reference only: this benchmark does not time `rasp deadcode`, so knip is not counted as replaced.",
    ]
    lines += [
        "",
        "## Simulated CI",
        "",
        "Each setup installs its tools (cold: empty package cache; cached: warm cache) and then runs format check, lint and spell check, plus `rasp check` for rasp. Classic is prettier, eslint, black, flake8 and typos; modern is biome, oxlint, ruff and typos; each repo only installs and runs the tools for the languages it contains. Every tool runs without a result cache. The rasp repeat run row is a second CI run that restores rasp's result cache from the first. Only repos where every setup completed are counted.",
        "",
        "| Setup | Repos | Median cold | Median cached | Median run only | Total cold | Total cached |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for stack, data in summary["ci"].items():
        lines.append(
            f"| {stack} | {data['repos']} | {fmt_s(data['median_cold_s'])} | {fmt_s(data['median_cached_s'])} | {fmt_s(data['median_run_s'])} | {fmt_s(data['total_cold_s'])} | {fmt_s(data['total_cached_s'])} |"
        )
    if summary["rasp_failures"]:
        lines += [
            "",
            "## rasp errors",
            "",
            "Runs where rasp exited with an error or timed out; these repos are left out of that command's comparisons.",
            "",
            "| Command | Repo | Status | Exit | Last stderr line |",
            "| --- | --- | --- | --- | --- |",
        ]
        for task, items in summary["rasp_failures"].items():
            for item in items:
                last = next(
                    (
                        line
                        for line in reversed(item["stderr"].splitlines())
                        if line.strip()
                    ),
                    "",
                )
                lines.append(
                    f"| `rasp {label(task)}` | {item['repo']} | {item['status']} | {item['exit']} | {last.replace('|', '/')[:120]} |"
                )
    lines += [
        "",
        "## Per repo",
        "",
        "Median wall time per command; the replaced tool shown is the fastest that completed.",
        "",
        "| Repo | Category | Code lines | Configs | check | fmt rasp | fmt best other | lint rasp | lint best other | spell rasp / typos | grep rasp / rg | files rasp / fd | loc rasp / tokei | Repeat run check / fmt / lint / spell | CI cold classic / modern / rasp |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for repo in repos:
        c = repo["commands"]

        def best(task):
            others = [
                (t, e["median_s"])
                for t, e in c.get(task, {}).items()
                if t != "rasp" and e.get("median_s") is not None
            ]
            if not others:
                return "n/a"
            tool, value = min(others, key=lambda o: o[1])
            return f"{fmt_s(value)} ({tool})"

        def pair(task, other):
            return f"{fmt_s(c[task]['rasp'].get('median_s'))} / {fmt_s(c[task].get(other, {}).get('median_s'))}"

        repeats = " / ".join(
            fmt_s(c.get(task, {}).get("rasp", {}).get("repeat", {}).get("median_s"))
            for task in REPEAT_TASKS
        )
        ci = repo["ci"]
        cold = " / ".join(
            fmt_s(ci[s]["cold_s"]) if ci.get(s) else "n/a"
            for s in ["classic", "modern", "rasp"]
        )
        name = (
            f"[{repo['name']}]({repo['url']}/tree/{repo['commit']})"
            if repo.get("url")
            else repo["name"]
        )
        lines.append(
            f"| {name} | {repo['category']} | {repo['code_lines']:,} | {sum(len(v) for v in repo['config_files'].values())} | {fmt_s(c['check']['rasp'].get('median_s'))} | "
            f"{fmt_s(c['fmt']['rasp'].get('median_s'))} | {best('fmt')} | {fmt_s(c['lint']['rasp'].get('median_s'))} | {best('lint')} | "
            f"{pair('spell', 'typos')} | {pair('grep', 'rg')} | {pair('files', 'fd')} | {pair('loc', 'tokei')} | {repeats} | {cold} |"
        )
    return "\n".join(lines) + "\n"


def pinned_versions():
    versions = {}
    for tool, packages in {**JS_PACKAGES, **PY_PACKAGES}.items():
        if tool == "knip":
            continue
        for package in packages:
            name, _, version = (
                package.partition("==") if "==" in package else package.rpartition("@")
            )
            versions[name] = version
    for tool, url in BINARY_RELEASES.items():
        if tool == "rasp":
            continue
        version = re.search(r"/download/v?([^/]+)/", url).group(1)
        versions[tool] = (
            os.environ.get("TOKEI_VERSION", version) if tool == "tokei" else version
        )
    return versions


def environment():
    cpu = next(
        (
            line.split(":", 1)[1].strip()
            for line in Path("/proc/cpuinfo").read_text().splitlines()
            if line.startswith("model name")
        ),
        "unknown",
    )
    mem = int(Path("/proc/meminfo").read_text().split()[1]) // 1024 // 1024
    rasp_version = sh([rasp_binary(), "--version"], check=False).stdout.strip()
    return {
        "cpu": cpu,
        "cores": os.cpu_count(),
        "memory_gb": mem,
        "rasp": rasp_version,
        "hyperfine": sh(["hyperfine", "--version"]).stdout.strip(),
        "startup_s": startup(),
    }


def cmd_report(args):
    toolchain = json.loads((RESULTS / "toolchain.json").read_text())
    source = Path(args.results) if args.results else RESULTS / "repos"
    repos = [
        normalize(json.loads(p.read_text())) for p in sorted(source.glob("*.json"))
    ]
    summary = summarize(repos, toolchain)
    env = json.loads((source.parent / "environment.json").read_text())
    env["versions"] = pinned_versions()
    machine = (
        f"{env['cpu']} with {env['memory_gb']} GB RAM each"
        if env.get("cpu_models")
        else f"{env['cpu']} ({env['cores']} cores, {env['memory_gb']} GB RAM)"
    )
    intro = [
        f"Measured on {machine} with {env['rasp']} built in release mode and {env['hyperfine']}. Benchmarks ran one at a time; every tool used its default parallelism.",
        "",
        "Every timed run is cold: no tool can answer from a result cache it wrote on an earlier run. rasp runs with `RASP_NO_CACHE=1`, ruff with `--no-cache`, and Black with `BLACK_CACHE_DIR` pointing at a directory that is emptied before every run. prettier, ESLint, Biome, oxlint, flake8, typos, ripgrep, fd and tokei keep no result cache unless asked to, and none is asked. The operating system's file cache is warm for every tool alike, since each command gets an untimed warmup run first. Separately, `rasp check`, `rasp fmt --check`, `rasp lint` and `rasp spell` are also timed as a repeat run: a priming run fills a fresh rasp cache directory, then the same command is timed with the cache on, which is what a pre-commit hook or a CI run that restores the cache pays. Repeat runs are reported in their own column and never enter a speedup.",
        "",
        f"Every command runs from the repository root with the repository's own configuration where the tool finds one. ESLint uses a fixed config (`@eslint/js` recommended plus `typescript-eslint` recommended) because most repos' configs need plugins that are not installed. JS tools run only on repos that contain JS or TS, Python tools only on repos that contain Python. `rasp fmt --check .` and `rasp lint` cover every language they support, so on a mixed repo a whole-repository run does more work than any single tool: rasp also formats the repo's Markdown, YAML, Kotlin and other files that prettier or ruff never touch. So every comparison runs rasp on the same files as the tool it is compared with, taken from that tool's own list: for prettier, {SAME_FILES['fmt-prettier']}; for Biome, {SAME_FILES['fmt-biome']}; for ESLint, {SAME_FILES['lint-eslint']}; for oxlint, {SAME_FILES['lint-oxlint']}; for ruff format, Black, ruff check and flake8, {SAME_FILES['fmt-python']} (with `--force-exclude` for ruff and rasp). The list goes to both tools through a small `sh` script that execs the tool, so each pays the same wrapper cost. Each comparison names its list in the results JSON (`file_list`). rasp's whole-repository runs are reported on their own as `rasp fmt, whole repository` and `rasp lint, whole repository`, since that is what users run, and every tool's whole-repository run feeds the simulated CI below. A repo whose list would make a command line over 500 KB, which could pass the argument limit on macOS, is left out of that comparison and named under it. A repo where a tool lists no files has nothing to compare and is left out of that tool's comparison. A tool that crashed or timed out on a repo is left out of that comparison and counted in the failure columns. When prettier, ESLint or `rasp fmt` finished the run but exited 2 (a file it could not parse, or stale ESLint suppressions), its single timed run is kept. Commands that take 10 s or more are timed once; faster ones get a warmup and 3 to 10 hyperfine runs. Only speed and memory are compared here, not whether the outputs agree; formatter parity is measured separately on the fmt docs page.",
        "",
        "Regenerate with `python3 eval/run.py toolchain && python3 eval/run.py bench && python3 eval/run.py report`.",
    ]
    if args.local:
        markdown = render_markdown(
            summary, repos, "rasp on local repositories", intro[:1], env
        )
        Path(args.local).write_text(markdown)
        return
    (RESULTS / "summary.json").write_text(
        json.dumps({"environment": env, **summary}, indent=1) + "\n"
    )
    (ROOT / "REPORT.md").write_text(
        render_markdown(
            summary,
            repos,
            "rasp real-world evaluation",
            env=env,
            intro=[
                f"rasp against the tools it replaces on {len(repos)} popular public repositories pinned in `eval/repos.toml`.",
                "",
                *intro,
            ],
        )
    )
    site_data = {
        "environment": env,
        "summary": {k: v for k, v in summary.items() if k != "rasp_failures"},
        "repos": [
            {
                "name": r["name"],
                "url": r.get("url"),
                "commit": r.get("commit"),
                "category": r["category"],
                "code_lines": r["code_lines"],
                "configs": sum(len(v) for v in r["config_files"].values()),
                "commands": {
                    task: {
                        tool: {
                            "median_s": e.get("median_s"),
                            "repeat_s": e.get("repeat", {}).get("median_s"),
                            "rss_mb": e.get("rss_mb"),
                            "status": e["status"],
                        }
                        for tool, e in tools.items()
                    }
                    for task, tools in r["commands"].items()
                },
                "ci": r["ci"],
            }
            for r in repos
        ],
    }
    target = ROOT / "site" / "src" / "data" / "eval.json"
    target.write_text(json.dumps(site_data, indent=1) + "\n")


def main():
    parser = argparse.ArgumentParser(
        description="Real-world evaluation of rasp against the tools it replaces"
    )
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser(
        "pin", help="Repin every repo in repos.toml to its current default branch head"
    )
    bench = sub.add_parser(
        "bench",
        help="Clone each pinned repo and benchmark rasp against the replaced tools",
    )
    bench.add_argument("--only", nargs="*", help="Only these repo names")
    bench.add_argument(
        "--force", action="store_true", help="Rerun repos that already have results"
    )
    bench.add_argument(
        "--local",
        nargs="*",
        help="Benchmark local repositories through a temporary clone",
    )
    bench.add_argument("--out", help="Results directory")
    bench.add_argument(
        "--keep",
        action="store_true",
        help="Keep clones in the cache after benchmarking",
    )
    sub.add_parser(
        "toolchain",
        help="Measure install size, dependencies and install time of each tool",
    )
    report = sub.add_parser(
        "report", help="Write REPORT.md, results/summary.json and the site data"
    )
    report.add_argument("--results", help="Results directory")
    report.add_argument(
        "--local", help="Write a local-only markdown report to this path instead"
    )
    args = parser.parse_args()
    {
        "pin": cmd_pin,
        "bench": cmd_bench,
        "toolchain": cmd_toolchain,
        "report": cmd_report,
    }[args.command](args)


if __name__ == "__main__":
    main()
