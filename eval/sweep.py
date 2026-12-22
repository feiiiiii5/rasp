import argparse
import ctypes
import difflib
import importlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
run = importlib.import_module("run")

TIMEOUT_S = int(os.environ.get("RASP_SWEEP_TIMEOUT", "600"))
BUDGET_S = int(os.environ.get("RASP_SWEEP_BUDGET", "2700"))
MEMORY_LIMIT_MB = int(os.environ.get("RASP_SWEEP_MEMORY", "12288"))
SAMPLE_EVERY_S = 0.25
GRACE_S = 10
DEADLINE = [float("inf")]


def time_left():
    return max(0, min(TIMEOUT_S, DEADLINE[0] - time.monotonic()))


SKIPPED = {"skipped": "repo budget"}


def gnu_time():
    try:
        version = subprocess.run(
            ["/usr/bin/time", "--version"], capture_output=True, text=True, check=False
        )
    except OSError:
        return None
    return "/usr/bin/time" if "GNU" in version.stdout + version.stderr else None


GNU_TIME = gnu_time()


def peak_rss_mb(report, usage):
    if report is not None:
        try:
            lines = Path(report).read_text().split()
            return round(int(lines[-1]) / 1024, 1), "time"
        except (OSError, ValueError, IndexError):
            return None, "time"
    divisor = 1024 * 1024 if sys.platform == "darwin" else 1024
    return round(usage.ru_maxrss / divisor, 1), "wait4"


HIGH_MEMORY_MB = 2048
TAIL = 1500
DIFFS = 5
DIFF_LINES = 60
PR_SET_CHILD_SUBREAPER = 36

STABILITY = {
    "check": ["check", "--format", "json"],
    "fmt --check": ["fmt", "--check", "--output-format", "json", "."],
    "lint": ["lint", "--output-format", "json"],
    "spell": ["spell"],
    "deadcode": ["deadcode", "--reporter", "json"],
    "grep": ["grep", "-c", "TODO|FIXME"],
    "files": ["files"],
    "loc": ["loc", "--output", "json"],
}
EXPECTED_EXITS = {
    "check": {0, 1},
    "fmt --check": {0, 1},
    "lint": {0, 1},
    "spell": {0, 1},
    "deadcode": {0, 1},
    "grep": {0, 1},
    "files": {0},
    "loc": {0},
    "fmt": {0},
    "fmt (second run)": {0},
    "fmt --check (after fmt)": {0},
}
REPEATED = ("fmt --check", "lint")
VOLATILE = re.compile(
    r'"(durationMs|duration_ms|elapsed|start_time|threads_count|root|version)"\s*:\s*[^,\n}]+,?|'
    r"\b(Scanned|Checked|Formatted|Linted)\b[^\n]*\bin [\d.]+ ?m?s\b|"
    r"\d+(\.\d+)?\s?m?s\b|/tmp/\.tmp\w+",
)

CONFIGS = {
    "prettier": [r"^\.prettierrc(\..+)?$", r"^prettier\.config\.\w+$"],
    "biome": [r"^biome\.jsonc?$"],
    "eslint": [r"^\.eslintrc(\..+)?$", r"^eslint\.config\.\w+$"],
    "oxlint": [r"^\.oxlintrc\.json$", r"^oxlint\.config\.\w+$"],
    "stylelint": [r"^\.stylelintrc(\..+)?$", r"^stylelint\.config\.\w+$"],
    "ruff": [r"^\.?ruff\.toml$"],
    "black": [],
    "flake8": [r"^\.flake8$"],
    "isort": [r"^\.isort\.cfg$"],
    "mypy": [r"^\.?mypy\.ini$"],
    "pylint": [r"^\.?pylintrc$"],
    "typos": [r"^_?\.?typos\.toml$"],
    "cspell": [r"^\.?cspell\.json$", r"^cspell\.config\.\w+$"],
    "editorconfig": [r"^\.editorconfig$"],
    "markdownlint": [
        r"^\.markdownlint(-cli2)?\.(json|jsonc|ya?ml|cjs|mjs)$",
        r"^\.markdownlintrc$",
    ],
    "rustfmt": [r"^\.?rustfmt\.toml$"],
    "clippy": [r"^\.?clippy\.toml$"],
    "golangci": [r"^\.golangci\.(ya?ml|toml|json)$"],
    "swiftlint": [r"^\.swiftlint\.ya?ml$"],
    "swiftformat": [r"^\.swiftformat$"],
    "ktlint": [],
    "detekt": [r"^detekt\.ya?ml$"],
    "rubocop": [r"^\.rubocop\.ya?ml$"],
    "php-cs-fixer": [r"^\.php-cs-fixer(\.dist)?\.php$"],
    "phpstan": [r"^phpstan(\.dist)?\.neon(\.dist)?$"],
    "checkstyle": [r"^checkstyle\.xml$"],
    "clang-format": [r"^\.clang-format$"],
    "clang-tidy": [r"^\.clang-tidy$"],
    "shellcheck": [r"^\.shellcheckrc$"],
    "scalafmt": [r"^\.scalafmt\.conf$"],
    "dart-analysis": [r"^analysis_options\.ya?ml$"],
    "husky": [r"^\.husky$"],
    "lefthook": [r"^\.?lefthook(-local)?\.ya?ml$"],
    "pre-commit": [r"^\.pre-commit-config\.ya?ml$"],
    "lint-staged": [r"^\.lintstagedrc(\..+)?$", r"^lint-staged\.config\.\w+$"],
    "simple-git-hooks": [r"^\.simple-git-hooks\.(json|js|cjs)$"],
}
HOOK_MANAGERS = ("husky", "lefthook", "pre-commit", "lint-staged", "simple-git-hooks")
PYPROJECT = {
    "ruff": "tool.ruff",
    "black": "tool.black",
    "isort": "tool.isort",
    "mypy": "tool.mypy",
    "pylint": "tool.pylint",
    "typos": "tool.typos",
}
INI_SECTIONS = ("flake8", "isort", "mypy", "pylint")
PACKAGE_KEYS = {
    "prettier": "prettier",
    "eslintConfig": "eslint",
    "stylelint": "stylelint",
    "lint-staged": "lint-staged",
    "husky": "husky",
    "simple-git-hooks": "simple-git-hooks",
}
JS_DEV_TOOLS = re.compile(
    r"^(eslint|eslint-(config|plugin)-.*|@eslint/.*|@typescript-eslint/.*|typescript-eslint|"
    r"prettier|prettier-plugin-.*|@prettier/.*|@trivago/prettier-plugin-.*|@ianvs/prettier-plugin-.*|"
    r"@biomejs/biome|oxlint|stylelint.*|markdownlint.*|cspell|@cspell/.*|"
    r"husky|lint-staged|lefthook|simple-git-hooks|knip|dprint|xo|standard)$"
)
PY_DEV_TOOLS = re.compile(
    r"^(ruff|black|flake8.*|isort|pylint|mypy|pre-commit|autopep8|yapf|pyflakes|pycodestyle|codespell|typos)$",
    re.IGNORECASE,
)
CI_TOOLS = {
    "rasp": r"\brasp\b",
    "prettier": r"\bprettier\b|\bformat:check\b",
    "eslint": r"\beslint\b|\b(npm|pnpm|yarn|bun)( run)? lint\b|\bnext lint\b",
    "biome": r"\bbiome\b",
    "oxlint": r"\boxlint\b",
    "tsc": r"\btsc\b|\btype-?check\b",
    "ruff": r"\bruff\b",
    "black": r"\bblack\b",
    "flake8": r"\bflake8\b",
    "isort": r"\bisort\b",
    "mypy": r"\bmypy\b",
    "pylint": r"\bpylint\b",
    "pre-commit": r"\bpre-commit\b",
    "typos": r"\btypos\b|\bcodespell\b|\bcspell\b",
    "golangci": r"golangci",
    "gofmt": r"\bgofmt\b|\bgo vet\b",
    "rustfmt": r"\bcargo fmt\b|\brustfmt\b",
    "clippy": r"\bclippy\b",
    "swiftlint": r"\bswiftlint\b|\bswiftformat\b",
    "ktlint": r"\bktlint\b|\bdetekt\b|\bspotless",
    "rubocop": r"\brubocop\b",
    "php": r"php-cs-fixer|phpstan|\bpsalm\b|phpcs",
    "clang": r"clang-format|clang-tidy",
    "shellcheck": r"\bshellcheck\b|\bshfmt\b",
    "markdownlint": r"markdownlint",
    "actionlint": r"\bactionlint\b",
}
SETUP_STEP = re.compile(
    r"actions/setup-(node|python|go|java|dotnet|ruby)|pnpm/action-setup|astral-sh/setup-uv|"
    r"oven-sh/setup-bun|dtolnay/rust-toolchain|actions-rs/toolchain|subosito/flutter-action|"
    r"ruby/setup-ruby|shivammathur/setup-php|swift-actions/setup-swift|denoland/setup-deno"
)
INSTALL_STEP = re.compile(
    r"\b(npm (ci|install|i)\b|pnpm (i|install)\b|yarn( install)?\s*($|--)|bun install|"
    r"pip install|uv sync|poetry install|bundle install|composer install|go mod download|"
    r"cargo fetch|flutter pub get|dart pub get)",
    re.MULTILINE,
)


def walk(root):
    for current, dirs, names in os.walk(root):
        dirs[:] = [d for d in dirs if d not in run.SKIP_DIRS]
        yield Path(current), dirs, names


def inventory(root):
    configs, dev_js, dev_py, workflows = {}, set(), set(), []
    for current, dirs, names in walk(root):
        rel = current.relative_to(root)
        for name in [*names, *dirs]:
            for tool, patterns in CONFIGS.items():
                if any(re.match(p, name) for p in patterns):
                    configs.setdefault(tool, []).append(str(rel / name))
        for name in names:
            path = current / name
            if name == "pyproject.toml":
                text = path.read_text(errors="ignore")
                for tool, section in PYPROJECT.items():
                    if re.search(
                        r"^\[" + re.escape(section) + r"[\].]", text, re.MULTILINE
                    ):
                        configs.setdefault(tool, []).append(f"{rel / name} [{section}]")
                for dep in re.findall(r'["\']([A-Za-z0-9_.\-]+)\s*[<>=~!\[;"\']', text):
                    if PY_DEV_TOOLS.match(dep):
                        dev_py.add(dep.lower())
            elif name in ("setup.cfg", "tox.ini"):
                text = path.read_text(errors="ignore")
                for section in INI_SECTIONS:
                    if re.search(r"^\[(tool:)?" + section + r"\b", text, re.MULTILINE):
                        configs.setdefault(section, []).append(
                            f"{rel / name} [{section}]"
                        )
            elif re.match(r"^requirements.*\.txt$", name):
                for line in path.read_text(errors="ignore").splitlines():
                    match = re.match(r"^\s*([A-Za-z0-9_.\-]+)", line)
                    if match and PY_DEV_TOOLS.match(match.group(1)):
                        dev_py.add(match.group(1).lower())
            elif name == "package.json":
                try:
                    package = json.loads(path.read_text(errors="ignore"))
                except json.JSONDecodeError:
                    continue
                if not isinstance(package, dict):
                    continue
                for key, tool in PACKAGE_KEYS.items():
                    if key in package:
                        configs.setdefault(tool, []).append(f"{rel / name} [{key}]")
                for section in ("devDependencies", "dependencies"):
                    deps = package.get(section)
                    for dep in deps if isinstance(deps, dict) else {}:
                        if JS_DEV_TOOLS.match(dep):
                            dev_js.add(dep)
            elif name in ("build.gradle", "build.gradle.kts"):
                text = path.read_text(errors="ignore")
                for tool, pattern in (
                    ("ktlint", r"ktlint"),
                    ("detekt", r"detekt"),
                    ("spotless", r"spotless"),
                    ("checkstyle", r"checkstyle"),
                ):
                    if re.search(pattern, text):
                        configs.setdefault(tool, []).append(f"{rel / name} [{tool}]")
            if rel.parts[-2:] == (".github", "workflows") and name.endswith(
                (".yml", ".yaml")
            ):
                workflows.append(path)
    return {
        "configs": {tool: sorted(paths) for tool, paths in sorted(configs.items())},
        "hook_managers": sorted(
            tool
            for tool in HOOK_MANAGERS
            if tool in configs or tool in dev_js or tool in dev_py
        ),
        "dev_tools": {"js": sorted(dev_js), "py": sorted(dev_py)},
        "ci": ci_inventory(workflows),
    }


def ci_inventory(paths):
    out = {
        "workflows": len(paths),
        "jobs": 0,
        "steps": 0,
        "quality_steps": 0,
        "setup_steps": 0,
        "install_steps": 0,
        "tools": {},
    }
    for path in paths:
        text = path.read_text(errors="ignore")
        out["jobs"] += len(
            re.findall(
                r"^\s+runs-on:|^\s+uses:\s*\S+/\.github/workflows/", text, re.MULTILINE
            )
        )
        for step in re.split(
            r"^\s*- (?=name:|uses:|run:|id:|if:|with:|env:|shell:|working-directory:|timeout-minutes:|continue-on-error:)",
            text,
            flags=re.MULTILINE,
        )[1:]:
            out["steps"] += 1
            hits = [
                tool
                for tool, pattern in CI_TOOLS.items()
                if re.search(pattern, step, re.IGNORECASE)
            ]
            for tool in hits:
                out["tools"][tool] = out["tools"].get(tool, 0) + 1
            out["quality_steps"] += bool(hits)
            out["setup_steps"] += bool(SETUP_STEP.search(step))
            out["install_steps"] += bool(INSTALL_STEP.search(step))
    out["tools"] = dict(sorted(out["tools"].items()))
    return out


def become_subreaper():
    try:
        libc = ctypes.CDLL(None, use_errno=True)
        return libc.prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) == 0
    except (OSError, AttributeError):
        return False


def adopted():
    me = str(os.getpid())
    found = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
            state, parent = stat.rsplit(")", 1)[1].split()[:2]
            if parent != me:
                continue
            command = (
                (entry / "cmdline")
                .read_bytes()
                .replace(b"\0", b" ")
                .decode(errors="replace")
                .strip()
            )
        except (OSError, IndexError):
            continue
        name = command[:200] or stat.split("(", 1)[1].split(")", 1)[0]
        found.append((int(entry.name), None if state == "Z" else name))
    return found


def reap(pids):
    for pid in pids:
        try:
            os.killpg(pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    deadline = time.time() + 5
    while time.time() < deadline:
        try:
            pid, _ = os.waitpid(-1, os.WNOHANG)
        except ChildProcessError:
            return
        if pid == 0:
            time.sleep(0.1)


def process_table():
    listing = subprocess.run(
        ["ps", "-A", "-o", "pid=,ppid=,rss=,args="],
        capture_output=True,
        text=True,
        check=False,
    ).stdout
    table = []
    for line in listing.splitlines():
        fields = line.split(None, 3)
        if len(fields) >= 3 and fields[0].isdigit():
            table.append(
                (
                    int(fields[0]),
                    int(fields[1]),
                    int(fields[2]),
                    fields[3] if len(fields) == 4 else "",
                )
            )
    return table


def descendants(root, table):
    children = {}
    for pid, parent, rss, command in table:
        children.setdefault(parent, []).append((pid, rss, command))
    found = []
    pending = [root]
    while pending:
        for entry in children.get(pending.pop(), []):
            found.append(entry)
            pending.append(entry[0])
    return found


def running(pids):
    if not pids:
        return []
    listing = subprocess.run(
        ["ps", "-o", "pid=,stat=", "-p", ",".join(map(str, pids))],
        capture_output=True,
        text=True,
        check=False,
    ).stdout
    return [
        int(fields[0])
        for fields in (line.split() for line in listing.splitlines())
        if len(fields) == 2 and fields[0].isdigit() and not fields[1].startswith("Z")
    ]


class Watch(threading.Thread):
    def __init__(self, root, limit, cwd):
        super().__init__(daemon=True)
        self.root = root
        self.deadline = time.monotonic() + limit
        self.cwd = str(cwd)
        self.done = threading.Event()
        self.expired = False
        self.memory_killed = None
        self.heaviest = None
        self.survivors = []

    def run(self):
        while True:
            remaining = max(self.deadline - time.monotonic(), 0)
            if self.done.wait(min(SAMPLE_EVERY_S, remaining)):
                return
            if time.monotonic() >= self.deadline:
                self.expired = True
                self.stop()
                return
            tree = descendants(self.root, process_table())
            if tree:
                self.note(tree)
            total_mb = sum(rss for _, rss, _ in tree) / 1024
            if total_mb > MEMORY_LIMIT_MB:
                self.memory_killed = round(total_mb)
                self.kill()
                return

    def note(self, tree):
        _, rss, command = max(tree, key=lambda entry: entry[1])
        mb = round(rss / 1024, 1)
        if self.heaviest is None or mb > self.heaviest["mb"]:
            self.heaviest = {
                "mb": mb,
                "command": command.replace(self.cwd + "/", "")[:400],
            }

    def stop(self):
        tree = descendants(self.root, process_table())
        try:
            os.killpg(self.root, signal.SIGTERM)
        except OSError:
            pass
        end = time.monotonic() + GRACE_S
        alive = running([pid for pid, _, _ in tree])
        while alive and time.monotonic() < end:
            time.sleep(0.2)
            alive = running(alive)
        self.survivors = [
            command.replace(self.cwd + "/", "")[:200]
            for pid, _, command in tree
            if pid in alive
        ]
        self.kill(tree)

    def kill(self, tree=None):
        if tree is None:
            tree = descendants(self.root, process_table())
        try:
            os.killpg(self.root, signal.SIGKILL)
        except OSError:
            pass
        for pid, _, _ in tree:
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass

    def finish(self):
        self.done.set()
        self.join()


def execute(args, cwd, env, track_orphans):
    limit = time_left()
    if limit <= 0:
        return None
    report = None
    if GNU_TIME:
        handle, report = tempfile.mkstemp(prefix="rasp-sweep-rss-")
        os.close(handle)
        args = [GNU_TIME, "-f", "%M", "-o", report, *args]
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        start = time.perf_counter()
        child = subprocess.Popen(
            args,
            cwd=cwd,
            env=env,
            stdout=out,
            stderr=err,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        watch = Watch(child.pid, limit, cwd)
        watch.start()
        _, status, usage = os.wait4(child.pid, 0)
        watch.finish()
        seconds = time.perf_counter() - start
        child.returncode = os.waitstatus_to_exitcode(status)
        orphans = None
        if track_orphans:
            time.sleep(1)
            lingering = adopted()
            orphans = [command for _, command in lingering if command]
            reap([pid for pid, _ in lingering])
        if watch.survivors:
            orphans = [*(orphans or []), *watch.survivors]
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except OSError:
            pass
        out.seek(0)
        err.seek(0)
        stdout = out.read().decode(errors="replace")
        stderr = err.read().decode(errors="replace")
    peak, source = peak_rss_mb(report, usage)
    if report:
        Path(report).unlink(missing_ok=True)
    return {
        "exit": child.returncode,
        "seconds": round(seconds, 3),
        "peak_rss_mb": peak,
        "rss_source": source,
        "timed_out": watch.expired and limit >= TIMEOUT_S,
        "stopped_by_budget": watch.expired and limit < TIMEOUT_S,
        "memory_killed": watch.memory_killed,
        "heaviest": watch.heaviest,
        "orphans": orphans,
        "stdout": stdout,
        "stderr": stderr,
    }


FAILED_FILE = re.compile(r"^failed (\S.*?)  ", re.MULTILINE)
PARSE_FAILED = re.compile(r"^error: Failed to parse (\S+?):\d+", re.MULTILINE)
COULD_NOT_FORMAT = re.compile(r"\b\d+ files? could not be formatted")
PER_FILE_CODES = {"failed-to-format", "invalid-syntax"}


def crashed(result):
    return result["exit"] in (101, -signal.SIGABRT)


def tool_panic(result):
    lines = run.ANSI.sub("", result["stderr"]).splitlines()
    return next((line.strip()[:400] for line in lines if "panicked at" in line), None)


def unformattable(name, result, root=None):
    if not name.startswith("fmt") or result["exit"] != 2:
        return None
    stdout = run.ANSI.sub("", result["stdout"])
    stderr = run.ANSI.sub("", result["stderr"])
    data = parse_json(stdout)
    if isinstance(data, list) and data:
        codes = {item.get("code") for item in data if isinstance(item, dict)}
        if not codes & PER_FILE_CODES:
            return None
        files = [
            item.get("filename")
            for item in data
            if isinstance(item, dict) and item.get("code") in PER_FILE_CODES
        ]
    elif COULD_NOT_FORMAT.search(stdout + stderr):
        files = FAILED_FILE.findall(stdout) + PARSE_FAILED.findall(stderr)
    else:
        return None
    if root:
        files = [os.path.relpath(f, root) if os.path.isabs(f) else f for f in files]
    return sorted(set(filter(None, files))) or ["(not listed)"]


def outcome(name, result, root=None):
    if result is None:
        return dict(SKIPPED)
    if result["stopped_by_budget"]:
        return {"stopped_by_budget": True, "seconds": result["seconds"]}
    classes = []
    failed_files = unformattable(name, result, root)
    if result.get("memory_killed"):
        classes.append("memory limit")
    elif result["timed_out"]:
        classes.append("timeout")
    elif crashed(result):
        classes.append("panic")
    elif result["exit"] < 0 and not result.get("memory_killed"):
        classes.append(f"signal {-result['exit']}")
    elif result["exit"] not in EXPECTED_EXITS[name] and not failed_files:
        classes.append(
            "error exit" if result["exit"] == 2 else f"exit {result['exit']}"
        )
    if result["orphans"]:
        classes.append("orphan")
    if (result["peak_rss_mb"] or 0) > HIGH_MEMORY_MB:
        classes.append("high memory")
    failures = tool_failures(result)
    if failures:
        classes.append("tool failure")
    record = {
        key: result.get(key)
        for key in ("exit", "seconds", "peak_rss_mb", "rss_source", "orphans")
    }
    if failures:
        record["tool_failures"] = failures
    if classes and result.get("heaviest"):
        record["heaviest"] = result["heaviest"]
    if result.get("memory_killed"):
        record["memory_killed_mb"] = result["memory_killed"]
    if result["timed_out"]:
        record["timed_out"] = True
    if failed_files:
        record["unformattable"] = failed_files[:50]
    if not crashed(result) and tool_panic(result):
        record["tool_panic"] = tool_panic(result)
    if classes:
        record["classes"] = classes
        record["stderr_tail"] = run.ANSI.sub("", result["stderr"])[-TAIL:]
    return record


def tool_failures(result):
    report = parse_json(result["stdout"]) if '"failed"' in result["stdout"] else None
    if not isinstance(report, dict):
        return []
    return [
        {
            "tool": entry.get("tool"),
            "problem": entry.get("problem"),
            "message": run.ANSI.sub("", str(entry.get("message", "")))[:TAIL],
        }
        for entry in report.get("failed") or []
        if isinstance(entry, dict)
    ][:20]


def parse_json(text):
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        start = text.find("{") if text.find("{") != -1 else text.find("[")
        if start > 0:
            try:
                return json.loads(text[start:])
            except json.JSONDecodeError:
                return None
        return None


def count_rules(data):
    if not isinstance(data, dict) or not isinstance(data.get("diagnostics"), list):
        return None
    counts = {}
    for diagnostic in data["diagnostics"]:
        rule = diagnostic.get("rule") or diagnostic.get("code") or "?"
        counts[rule] = counts.get(rule, 0) + 1
    return dict(sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])))


def deadcode_kinds(data):
    if not isinstance(data, dict):
        return None
    counts = {}
    for language, value in data.items():
        if isinstance(value, list):
            for item in value:
                kind = (
                    (item.get("kind") or item.get("type") or "?")
                    if isinstance(item, dict)
                    else "?"
                )
                counts[f"{language}:{kind}"] = counts.get(f"{language}:{kind}", 0) + 1
        elif isinstance(value, dict):
            for kind, items in value.items():
                if kind == "issues" and isinstance(items, list):
                    for issue in items:
                        for sub, found in (
                            issue.items() if isinstance(issue, dict) else []
                        ):
                            if isinstance(found, (list, dict)) and found:
                                counts[f"{language}:{sub}"] = counts.get(
                                    f"{language}:{sub}", 0
                                ) + len(found)
                elif isinstance(items, (list, dict)) and items:
                    counts[f"{language}:{kind}"] = counts.get(
                        f"{language}:{kind}", 0
                    ) + len(items)
    return dict(sorted(counts.items()))


def normalized(text):
    return VOLATILE.sub("", run.ANSI.sub("", text)).strip()


def git(path, *args):
    return subprocess.run(
        ["git", *args],
        cwd=path,
        capture_output=True,
        text=True,
        check=False,
    ).stdout


def restore(path):
    subprocess.run(
        ["git", "reset", "-q", "--hard", "HEAD"],
        cwd=path,
        capture_output=True,
        check=False,
    )
    subprocess.run(["git", "clean", "-qfd"], cwd=path, capture_output=True, check=False)


def snapshot(path):
    subprocess.run(["git", "add", "-A"], cwd=path, capture_output=True, check=False)
    return git(path, "write-tree").strip()


def changed(path, tree_a, tree_b):
    return [
        line
        for line in git(path, "diff", "--name-only", tree_a, tree_b).splitlines()
        if line
    ]


def chunks(files, size=400):
    for start in range(0, len(files), size):
        yield files[start : start + size]


def usable(result):
    return (
        result is not None
        and not result["timed_out"]
        and not result["stopped_by_budget"]
        and not result.get("memory_killed")
    )


def stability(path, rasp, env, track):
    commands, findings = {}, {}
    for name, args in STABILITY.items():
        result = execute([rasp, *args], path, env, track)
        commands[name] = outcome(name, result, path)
        data = (
            parse_json(result["stdout"])
            if usable(result) and name in ("check", "lint", "deadcode")
            else None
        )
        if name == "check":
            findings["check"] = count_rules(data)
        elif name == "lint":
            findings["lint"] = count_rules(data)
        elif name == "deadcode":
            findings["deadcode"] = (
                None
                if not usable(result) or "nothing to analyze" in result["stderr"]
                else deadcode_kinds(data)
            )
        if name in REPEATED and usable(result):
            fresh = Path(tempfile.mkdtemp(prefix="rasp-sweep-cache-"))
            again = execute(
                [rasp, *args], path, {**env, "RASP_CACHE_DIR": str(fresh)}, track
            )
            shutil.rmtree(fresh, ignore_errors=True)
            commands[f"{name} (second run)"] = outcome(name, again, path)
            if usable(again):
                first, second = (
                    normalized(result["stdout"]),
                    normalized(again["stdout"]),
                )
                commands[name]["deterministic"] = (
                    first == second and result["exit"] == again["exit"]
                )
                if first != second:
                    commands[name]["difference"] = list(
                        difflib.unified_diff(
                            first.splitlines(), second.splitlines(), n=0, lineterm=""
                        )
                    )[2:12]
        restore(path)
    return commands, findings


def idempotence(path, rasp, env, track, commands):
    skipped = {
        "files": None,
        "rewritten": None,
        "second_run_rewrote": [],
        "check_after_fmt_exit": None,
        "idempotent": None,
    }
    if (
        "classes" in commands["fmt --check"]
        and "timeout" in commands["fmt --check"]["classes"]
    ):
        return {**skipped, "skipped": "fmt --check timed out"}
    restore(path)
    head = git(path, "rev-parse", "HEAD^{tree}").strip()
    runs = {}
    for name, args in (
        ("fmt", ["fmt", "."]),
        ("fmt (second run)", ["fmt", "."]),
        ("fmt --check (after fmt)", ["fmt", "--check", "."]),
    ):
        runs[name] = execute([rasp, *args], path, env, track)
        commands[name] = outcome(name, runs[name], path)
        if not usable(runs[name]):
            restore(path)
            return {**skipped, "skipped": f"{name} did not finish"}
        runs[f"{name} tree"] = (
            snapshot(path) if name != "fmt --check (after fmt)" else None
        )
    first, check = runs["fmt"], runs["fmt --check (after fmt)"]
    scanned = re.search(
        r"Scanned ([\d,]+) files?", run.ANSI.sub("", first["stderr"] + first["stdout"])
    )
    rewritten = changed(path, head, runs["fmt tree"])
    unstable = changed(path, runs["fmt tree"], runs["fmt (second run) tree"])
    restore(path)
    return {
        "files": int(scanned.group(1).replace(",", "")) if scanned else None,
        "rewritten": len(rewritten),
        "second_run_rewrote": unstable[:50],
        "check_after_fmt_exit": check["exit"],
        "idempotent": not unstable and check["exit"] != 1,
    }


def parity_run(path, files, reference, rasp, env):
    restore(path)
    head = git(path, "rev-parse", "HEAD^{tree}").strip()
    failures = 0
    for batch in chunks(files):
        proc = subprocess.run(
            [*reference, *batch],
            cwd=path,
            capture_output=True,
            text=True,
            timeout=time_left() or 1,
            check=False,
        )
        failures += proc.returncode != 0
    reference_tree = snapshot(path)
    restore(path)
    for batch in chunks(files):
        subprocess.run(
            [rasp, "fmt", *batch],
            cwd=path,
            env=env,
            capture_output=True,
            timeout=time_left() or 1,
            check=False,
        )
    rasp_tree = snapshot(path)
    restore(path)
    differ = changed(path, reference_tree, rasp_tree)
    diffs = {
        name: git(path, "diff", reference_tree, rasp_tree, "--", name).splitlines()[
            :DIFF_LINES
        ]
        for name in differ[:DIFFS]
    }
    return {
        "files": len(files),
        "reference_changed": len(changed(path, head, reference_tree)),
        "rasp_changed": len(changed(path, head, rasp_tree)),
        "differ": len(differ),
        "differ_examples": differ[:20],
        "differ_diffs": diffs,
        "reference_failed_batches": failures,
    }


def parity(path, rasp, env, configs):
    out = {}
    if configs.get("prettier") and run.JS_BIN.joinpath("prettier").exists():
        if not time_left():
            return {"prettier": dict(SKIPPED)}
        packages = run.install_prettier_packages(path, configs["prettier"])
        try:
            files = run.node_files("prettier", path)
            if files:
                out["prettier"] = parity_run(
                    path,
                    files,
                    [str(run.JS_BIN / "prettier"), "--write", "--log-level", "silent"],
                    rasp,
                    env,
                )
                out["prettier"]["plugins"] = packages
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            out["prettier"] = {"error": str(error)[-TAIL:]}
        finally:
            run.remove_prettier_packages(path)
    if configs.get("ruff") and run.PY_BIN.joinpath("ruff").exists():
        if not time_left():
            return {**out, "ruff format": dict(SKIPPED)}
        try:
            files = run.python_files(path)
            if files:
                out["ruff format"] = parity_run(
                    path,
                    files,
                    [str(run.PY_BIN / "ruff"), "format", "--no-cache", "--quiet"],
                    rasp,
                    env,
                )
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            out["ruff format"] = {"error": str(error)[-TAIL:]}
    return out


def failure_classes(result):
    classes = set()
    for name, command in result["stability"]["commands"].items():
        for kind in command.get("classes", []):
            classes.add((kind, name))
        if command.get("deterministic") is False:
            classes.add(("nondeterministic", name))
    if any(
        "skipped" in command or command.get("stopped_by_budget")
        for command in [
            *result["stability"]["commands"].values(),
            *result["stability"]["parity"].values(),
        ]
    ):
        classes.add(("repo budget", "sweep"))
    if result["stability"]["idempotence"]["idempotent"] is False:
        classes.add(("non-idempotent", "fmt"))
    for tool, found in result["stability"]["parity"].items():
        if found.get("differ"):
            classes.add(("parity diff", tool))
    return [{"class": kind, "command": command} for kind, command in sorted(classes)]


def sweep_repo(name, path, meta):
    rasp = run.rasp_binary()
    cache = Path(tempfile.mkdtemp(prefix="rasp-sweep-cache-"))
    env = {**os.environ, "NO_COLOR": "1", "RASP_CACHE_DIR": str(cache)}
    env.pop("GITHUB_ACTIONS", None)
    env.pop("GITHUB_STEP_SUMMARY", None)
    track = become_subreaper()
    DEADLINE[0] = time.monotonic() + BUDGET_S
    try:
        restore(path)
        configs = run.config_files(path)
        commands, findings = stability(path, rasp, env, track)
        formatted = idempotence(path, rasp, env, track, commands)
        findings["fmt"] = {
            "files": formatted["files"],
            "rewritten": formatted["rewritten"],
        }
        result = {
            **meta,
            "name": name,
            "rasp": subprocess.run(
                [rasp, "--version"],
                capture_output=True,
                text=True,
                check=False,
            ).stdout.strip(),
            "inventory": inventory(path),
            "findings": findings,
            "stability": {
                "orphans_tracked": track,
                "timeout_s": TIMEOUT_S,
                "budget_s": BUDGET_S,
                "commands": commands,
                "idempotence": formatted,
                "parity": parity(path, rasp, env, configs),
            },
        }
    finally:
        restore(path)
        shutil.rmtree(cache, ignore_errors=True)
    result["failures"] = failure_classes(result)
    return result


def cmd_repo(args):
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    repos = [r for r in run.load_manifest() if r["name"] in args.only]
    for repo in repos:
        path = run.clone(repo)
        meta = {
            key: repo.get(key)
            for key in ("category", "language", "stars", "url", "commit", "group")
        }
        print(f"sweep {repo['name']}", flush=True)
        result = sweep_repo(repo["name"], path, meta)
        (out / f"{run.slug(repo['name'])}.json").write_text(
            json.dumps(result, indent=1) + "\n"
        )
        for failure in result["failures"]:
            print(f"  {failure['class']:18} {failure['command']}", flush=True)
        if not args.keep:
            shutil.rmtree(path, ignore_errors=True)


def load_results(folder):
    return [json.loads(p.read_text()) for p in sorted(Path(folder).glob("*.json"))]


def summary(results):
    classes = {}
    for result in results:
        for failure in result.get("failures", []):
            entry = classes.setdefault(failure["class"], {})
            entry.setdefault(failure["command"], []).append(result["name"])
    tools, hooks, ci_tools, dev = {}, {}, {}, {}
    rules, lint_rules, deadcode = {}, {}, {}
    fmt_files = fmt_rewritten = 0
    swept = [result for result in results if result.get("inventory")]
    for result in swept:
        inventory_ = result["inventory"]
        for tool in inventory_["configs"]:
            tools[tool] = tools.get(tool, 0) + 1
        for tool in inventory_["hook_managers"]:
            hooks[tool] = hooks.get(tool, 0) + 1
        for tool in inventory_["ci"]["tools"]:
            ci_tools[tool] = ci_tools.get(tool, 0) + 1
        for dep in inventory_["dev_tools"]["js"] + inventory_["dev_tools"]["py"]:
            dev[dep] = dev.get(dep, 0) + 1
        found = result["findings"]
        for target, source in (
            (rules, found.get("check")),
            (lint_rules, found.get("lint")),
            (deadcode, found.get("deadcode")),
        ):
            for key, count in (source or {}).items():
                target[key] = target.get(key, 0) + count
        fmt_files += found["fmt"]["files"] or 0
        fmt_rewritten += found["fmt"]["rewritten"] or 0

    def top(counter, limit=40):
        return dict(sorted(counter.items(), key=lambda kv: (-kv[1], kv[0]))[:limit])

    return {
        "repos": len(results),
        "stability": {
            kind: {
                command: sorted(names) for command, names in sorted(by_command.items())
            }
            for kind, by_command in sorted(classes.items())
        },
        "clean_repos": sum(1 for r in results if not r.get("failures")),
        "inventory": {
            "configs": top(tools, 60),
            "hook_managers": top(hooks),
            "ci_tools": top(ci_tools),
            "dev_tools": top(dev, 60),
            "with_ci": sum(1 for r in swept if r["inventory"]["ci"]["workflows"]),
            "ci_steps": sum(r["inventory"]["ci"]["steps"] for r in swept),
            "ci_quality_steps": sum(
                r["inventory"]["ci"]["quality_steps"] for r in swept
            ),
            "ci_setup_steps": sum(r["inventory"]["ci"]["setup_steps"] for r in swept),
            "ci_install_steps": sum(
                r["inventory"]["ci"]["install_steps"] for r in swept
            ),
        },
        "unformattable": {
            r["name"]: r["stability"]["commands"]["fmt --check"]["unformattable"]
            for r in swept
            if r["stability"]["commands"]["fmt --check"].get("unformattable")
        },
        "findings": {
            "check_rules": top(rules),
            "lint_rules": top(lint_rules),
            "deadcode": top(deadcode),
            "fmt_files": fmt_files,
            "fmt_rewritten": fmt_rewritten,
        },
    }


def markdown(data):
    lines = [
        f"{data['repos']} repos, {data['clean_repos']} with no stability failure.",
        "",
        "| Class | Command | Repos | Count |",
        "| --- | --- | --- | --- |",
    ]
    for kind, by_command in data["stability"].items():
        for command, names in by_command.items():
            shown = ", ".join(names[:8]) + (
                f" and {len(names) - 8} more" if len(names) > 8 else ""
            )
            lines.append(f"| {kind} | `{command}` | {shown} | {len(names)} |")
    unformattable = data.get("unformattable", {})
    if unformattable:
        lines += [
            "",
            f"{len(unformattable)} repos have files rasp reports as failed to format "
            "(exit 2, the documented code for a file it cannot parse): "
            + ", ".join(
                f"{name} ({len(files)})"
                for name, files in sorted(unformattable.items())
            )
            + ".",
        ]
    return "\n".join(lines) + "\n"


def missing(results, expected):
    swept = {result["name"] for result in results}
    return [
        {
            "name": name,
            "failures": [{"class": "no sweep result", "command": "sweep"}],
            "inventory": None,
            "findings": None,
        }
        for name in sorted(set(json.loads(Path(expected).read_text())) - swept)
    ]


def cmd_report(args):
    results = load_results(args.results)
    if args.expected:
        results += missing(results, args.expected)
    data = summary(results)
    Path(args.out).write_text(json.dumps(data, indent=1) + "\n")
    text = markdown(data)
    if args.markdown:
        Path(args.markdown).write_text(text)
    print(text)


def main():
    parser = argparse.ArgumentParser(
        description="Inventory, findings and stability checks for eval/repos.toml"
    )
    sub = parser.add_subparsers(dest="command", required=True)
    repo = sub.add_parser("repo", help="sweep repos from eval/repos.toml")
    repo.add_argument("--only", nargs="+", required=True)
    repo.add_argument("--out", required=True)
    repo.add_argument("--keep", action="store_true")
    report = sub.add_parser("report", help="aggregate sweep results")
    report.add_argument("--results", required=True)
    report.add_argument("--out", required=True)
    report.add_argument("--markdown")
    report.add_argument(
        "--expected",
        help="folder of eval/run.py results: repos missing a sweep are listed",
    )
    args = parser.parse_args()
    {"repo": cmd_repo, "report": cmd_report}[args.command](args)


if __name__ == "__main__":
    main()
