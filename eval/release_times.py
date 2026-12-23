import argparse
import json
import os
import platform
import re
import shlex
import shutil
import signal
import statistics
import subprocess
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site/src/data/release-times.json"
HOME = Path(os.environ.get("RASP_TIMES_HOME", ROOT / "eval/results/times"))
LIMIT = 60
NEXT = 12
KEEPS_RESULTS = {"check", "fmt", "lint", "spell"}
QUICK = 2
CLASSES = [("small", 10, 99), ("medium", 100, 999), ("large", 1000, 4999)]
SETUP = re.compile(
    r"^.*(?:Cannot find (?:package|module) |ERR_MODULE_NOT_FOUND|Couldn't resolve"
    r"|Failed to (?:load|parse) \S*config|[Ii]nvalid configuration"
    r"|There was a critical error|unable to resolve|unrecognized cop"
    r"|cannot load such file).*$",
    re.MULTILINE,
)
SKIPPED = re.compile(
    r"(^|/)(node_modules|vendor|third_party|external|dist|build|out|target|coverage|\.git)/|\.min\."
)
WEB = [".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs"]
GROUPS = {
    "JavaScript and TypeScript": ("js", {}, "files", WEB),
    "CSS, SCSS and Less": (
        "docs-css",
        {"kind": ["css", "scss", "less"]},
        "files",
        [".css", ".scss", ".less"],
    ),
    "Markdown": ("docs-css", {"kind": ["md", "docs"]}, "files", [".md"]),
    "Python": ("python", {}, "python_files", [".py", ".pyi"]),
    "Go": ("infra", {"kind": ["go"]}, "files", [".go"]),
    "Shell": ("infra", {"kind": ["shell"]}, "files", [".sh", ".bash"]),
    "Terraform": ("infra", {"kind": ["terraform"]}, "files", [".tf", ".tfvars"]),
    "Protocol Buffers": ("infra", {"kind": ["proto"]}, "files", [".proto"]),
    "C and C++": (
        "cfamily",
        {},
        "c_files",
        [".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh"],
    ),
    "Java": ("jvm", {}, "java", [".java"]),
    "Kotlin": ("jvm", {}, "kotlin", [".kt", ".kts"]),
    "PHP": ("ruby-php", {}, "php", [".php"]),
    "Ruby": ("ruby-php", {}, "ruby", [".rb"]),
}
COMPARISONS = {
    "JavaScript and TypeScript": [
        ("fmt", "prettier"),
        ("lint", "eslint"),
        ("lint", "oxlint"),
    ],
    "CSS, SCSS and Less": [("fmt", "prettier")],
    "Markdown": [("fmt", "prettier")],
    "Python": [
        ("fmt", "ruff format"),
        ("fmt", "black"),
        ("lint", "ruff check"),
        ("lint", "flake8"),
    ],
    "Go": [("fmt", "gofmt")],
    "Shell": [("fmt", "shfmt"), ("lint", "shellcheck")],
    "Terraform": [("fmt", "terraform fmt")],
    "Protocol Buffers": [("fmt", "buf format")],
    "C and C++": [("fmt", "clang-format")],
    "Java": [("fmt", "google-java-format")],
    "Kotlin": [("lint", "ktlint")],
    "PHP": [("fmt", "mago fmt"), ("lint", "mago lint")],
    "Ruby": [("fmt", "rubocop layout"), ("lint", "rubocop lint")],
}
WHOLE = {
    "check": ["check"],
    "fmt --check": ["fmt", "--check"],
    "lint": ["lint"],
    "spell": ["spell"],
    "deadcode": ["deadcode"],
    "files": ["files"],
    "loc": ["loc"],
}
WHOLE_TOOLS = {
    "spell": ["typos", "--format", "brief"],
    "files": ["fd"],
    "loc": ["tokei"],
}


def pick(rows, key):
    chosen = {}
    for name, low, high in CLASSES:
        fitting = sorted(
            (row for row in rows if low <= (row.get(key) or 0) <= high),
            key=lambda row: (row[key], row["repo"]),
        )
        if fitting:
            middle = (len(fitting) - 1) // 2
            chosen[name] = fitting[middle:] + fitting[:middle][::-1]
    return chosen


def plan(load):
    out = []
    for group, (sweep, only, key, _) in GROUPS.items():
        rows = [
            row
            for row in load(sweep)
            if row["commit"]
            and all(row.get(field) in allowed for field, allowed in only.items())
        ]
        for size, found in pick(rows, key).items():
            places = [{"repo": row["repo"], "commit": row["commit"]} for row in found]
            out.append(
                {"group": group, "size": size, **places[0], "next": places[1:NEXT]}
            )
    return out


def slug(entry):
    return f"{entry['group']}--{entry['size']}".replace(" ", "-").replace(",", "")


def clone(entry, folder):
    done = folder / ".git" / "times-ready"
    if done.exists():
        return
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    for args in [
        ["init", "-q"],
        ["remote", "add", "origin", f"https://github.com/{entry['repo']}"],
        ["fetch", "-q", "--depth", "1", "origin", entry["commit"]],
        ["-c", "advice.detachedHead=false", "checkout", "-q", "FETCH_HEAD"],
    ]:
        subprocess.run(["git", *args], cwd=folder, check=True, capture_output=True)
    done.write_text(entry["commit"])


def sources(folder, endings):
    listed = subprocess.run(
        ["git", "ls-files", "-z"], cwd=folder, check=True, capture_output=True
    ).stdout.decode(errors="surrogateescape")
    return [
        name
        for name in listed.split("\0")
        if name.endswith(tuple(endings))
        and not SKIPPED.search(name)
        and (folder / name).is_file()
        and not (folder / name).is_symlink()
    ]


def tool_command(tool):
    js = str(HOME / "tools/js/node_modules/.bin")
    py = str(HOME / "tools/py/bin")
    managed = HOME / "rasp-tools"

    def own(name):
        return str(next(managed.glob(f"{name}-[0-9]*/{name}")))

    return {
        "prettier": lambda: [f"{js}/prettier", "--check"],
        "eslint": lambda: [
            f"{js}/eslint",
            "--config",
            str(HOME / "tools/js/eslint.config.mjs"),
            "--no-warn-ignored",
        ],
        "oxlint": lambda: [f"{js}/oxlint", "--format", "unix"],
        "ruff format": lambda: [f"{py}/ruff", "format", "--check", "--force-exclude"],
        "ruff check": lambda: [
            f"{py}/ruff",
            "check",
            "--quiet",
            "--force-exclude",
            "--output-format=concise",
        ],
        "black": lambda: [f"{py}/black", "--check", "--quiet"],
        "flake8": lambda: [f"{py}/flake8", "--quiet"],
        "gofmt": lambda: ["gofmt", "-l"],
        "shfmt": lambda: [own("shfmt"), "-l"],
        "shellcheck": lambda: [own("shellcheck"), "--format=gcc"],
        "terraform fmt": lambda: [own("terraform"), "fmt", "-check"],
        "buf format": lambda: [own("buf"), "format", "--diff", "--exit-code"],
        "clang-format": lambda: [
            own("clang-format"),
            "--dry-run",
            "--Werror",
            "--ferror-limit=1",
        ],
        "google-java-format": lambda: [own("google-java-format"), "--dry-run"],
        "ktlint": lambda: [own("ktlint")],
        "mago fmt": lambda: [own("mago"), "fmt", "--check"],
        "mago lint": lambda: [own("mago"), "lint", "--reporting-format", "short"],
        "rubocop layout": lambda: [
            "rubocop",
            "--only",
            "Layout",
            "--force-exclusion",
            "--format",
            "emacs",
        ],
        "rubocop lint": lambda: ["rubocop", "--force-exclusion", "--format", "emacs"],
    }[tool]()


CACHED = {
    "prettier": lambda box: ["--cache", "--cache-location", f"{box}/prettier"],
    "eslint": lambda box: ["--cache", "--cache-location", f"{box}/eslint"],
    "ruff format": lambda box: ["--cache-dir", f"{box}/ruff"],
    "ruff check": lambda box: ["--cache-dir", f"{box}/ruff"],
    "rubocop layout": lambda box: ["--cache-root", f"{box}/rubocop"],
    "rubocop lint": lambda box: ["--cache-root", f"{box}/rubocop"],
    "black": lambda box: [],
}
UNCACHED = {
    "ruff format": ["--no-cache"],
    "ruff check": ["--no-cache"],
}


def run_once(command, folder, env, keep=4000):
    with tempfile.TemporaryFile() as output:
        start = time.perf_counter()
        process = subprocess.Popen(
            command,
            cwd=folder,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=output,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        late = threading.Event()

        def stop():
            late.set()
            os.killpg(process.pid, signal.SIGKILL)

        timer = threading.Timer(LIMIT, stop)
        timer.start()
        code = process.wait()
        seconds = time.perf_counter() - start
        timer.cancel()
        code = None if late.is_set() else code
        size = output.tell()
        output.seek(max(0, size - keep))
        tail = output.read().decode(errors="replace")
    return seconds, code, tail


def repeats(first):
    return 5 if first < 1 else 3 if first < 10 else 1


def measure(command, folder, env, before=None):
    if before:
        before()
    seconds, code, tail = run_once(command, folder, env)
    if code is None:
        return {"over_s": LIMIT}
    times = [seconds]
    for _ in range(repeats(seconds) - 1):
        if before:
            before()
        again, late, _ = run_once(command, folder, env)
        if late is None:
            return {"over_s": LIMIT}
        times.append(again)
    out = {
        "s": round(statistics.median(times), 4),
        "low": round(min(times), 4),
        "high": round(max(times), 4),
        "runs": len(times),
        "exit": code,
    }
    if code != 0:
        why = SETUP.search(tail)
        if why:
            out["setup"] = why.group(0).strip()[:160]
        out["said"] = tail.strip().splitlines()[-1][-160:] if tail.strip() else ""
    return out


def script(command, files, box):
    path = box / f"{len(list(box.glob('*.sh')))}.sh"
    line = " ".join(shlex.quote(part) for part in [*command, *files])
    path.write_bytes(os.fsencode(f"exec {line}\n"))
    return ["sh", str(path)]


def toucher(folder, name):
    path = folder / name

    def touch():
        with path.open("ab") as handle:
            handle.write(b"\n")

    return touch


def forget(env):
    if "HOME" in env:
        shutil.rmtree(Path(env["HOME"]) / ".cache", ignore_errors=True)


def modes(task, rasp, folder, env, changed):
    with tempfile.TemporaryDirectory(dir=HOME / "tmp") as cache:
        warm = {**env, "RASP_CACHE_DIR": cache}
        first = measure(
            rasp, folder, {**env, "RASP_NO_CACHE": "1"}, lambda: forget(env)
        )
        if "over_s" in first or (task not in KEEPS_RESULTS and first["s"] > QUICK):
            return {"first": first}
        if run_once(rasp, folder, warm)[1] is None:
            return {"first": first}
        original = (folder / changed).read_bytes()
        try:
            return {
                "first": first,
                "second": measure(rasp, folder, warm),
                "changed": measure(rasp, folder, warm, toucher(folder, changed)),
            }
        finally:
            (folder / changed).write_bytes(original)


def tool_modes(tool, files, folder, env, changed):
    base = tool_command(tool)
    with tempfile.TemporaryDirectory(dir=HOME / "tmp") as name:
        box = Path(name)
        whole = tool == "buf format"

        def command(extra):
            line = [*base, *extra]
            return line if whole else script(line, files, box)

        def cold():
            forget(env)
            shutil.rmtree(box / "black", ignore_errors=True)

        env = {**env, "BLACK_CACHE_DIR": str(box / "black")}
        out = {"first": measure(command(UNCACHED.get(tool, [])), folder, env, cold)}
        if tool not in CACHED or "over_s" in out["first"]:
            return out
        warm = command(CACHED[tool](box))
        if run_once(warm, folder, env)[1] is None:
            return out
        original = (folder / changed).read_bytes()
        try:
            out["second"] = measure(warm, folder, env)
            out["changed"] = measure(warm, folder, env, toucher(folder, changed))
        finally:
            (folder / changed).write_bytes(original)
        return out


def files_seen(output):
    scanned = re.search(r"(?:Scanned|Linted|Checked) ([\d,]+) files? in ", output)
    if scanned:
        return int(scanned.group(1).replace(",", ""))
    ruff = re.findall(r"(\d+) files? (?:would be|already|left)", output)
    return sum(map(int, ruff)) if ruff else None


def refused(output):
    return set(
        re.findall(
            r"^(?:failed |error: Failed to \w+ )(.+?)(?::? |:?$)", output, re.MULTILINE
        )
    )


def tree(folder):
    for args in (["add", "-A"], ["write-tree"]):
        done = subprocess.run(
            ["git", "-c", "core.autocrlf=false", *args],
            cwd=folder,
            check=True,
            capture_output=True,
            text=True,
        )
    return done.stdout.strip()


def changed_between(folder, old, new):
    done = subprocess.run(
        ["git", "diff", "--name-only", "-z", old, new],
        cwd=folder,
        check=True,
        capture_output=True,
    )
    return done.stdout.count(b"\0")


def settle(rasp, folder, env):
    env = {**env, "RASP_NO_CACHE": "1"}
    before = tree(folder)
    first = run_once([rasp, "fmt"], folder, env, 1 << 26)
    once = tree(folder)
    out = {"exit": first[1], "s": round(first[0], 3)}
    if first[1] is None:
        return {"over_s": LIMIT}
    second = run_once([rasp, "fmt"], folder, env)
    if second[1] is None:
        return {"over_s": LIMIT}
    if min(first[1], second[1]) < 0:
        raise ValueError(f"rasp fmt crashed in {folder}")
    out["rewritten"] = changed_between(folder, before, once)
    out["second"] = changed_between(folder, once, tree(folder))
    out["refused"] = len(refused(first[2]))
    return out


def reset(folder):
    for args in (["reset", "-q", "--hard", "FETCH_HEAD"], ["clean", "-qfdx"]):
        subprocess.run(["git", *args], cwd=folder, check=True, capture_output=True)


def environment():
    keep = {name: os.environ[name] for name in ("PATH", "LANG") if name in os.environ}
    return {
        **keep,
        "HOME": str(HOME / "home"),
        "RASP_TOOLS_DIR": str(HOME / "rasp-tools"),
        "RASP_OFFLINE": "1",
        "RASP_CARGO": "/nonexistent/cargo",
        "GOTOOLCHAIN": "local",
        "NO_COLOR": "1",
    }


def bench(entry, folder):
    rasp = str(HOME / "rasp")
    env = environment()
    reset(folder)
    endings = GROUPS[entry["group"]][3]
    files = sources(folder, endings)
    known = {key: entry[key] for key in ("group", "size", "repo", "commit")}
    out = {**known, "files": len(files), "whole": {}, "compared": {}}
    if not files:
        return out
    middle = files[len(files) // 2]
    for name, arguments in WHOLE.items():
        found = modes(arguments[0], [rasp, *arguments], folder, env, middle)
        if name in WHOLE_TOOLS:
            found["tool"] = WHOLE_TOOLS[name][0]
            found["tool_first"] = measure(WHOLE_TOOLS[name], folder, env)
        out["whole"][name] = found
    ran = {}
    for task, tool in COMPARISONS[entry["group"]]:
        if task not in ran:
            arguments = ["fmt", "--check"] if task == "fmt" else ["lint"]
            with tempfile.TemporaryDirectory(dir=HOME / "tmp") as box:
                command = script([rasp, *arguments], files, Path(box))
                ran[task] = modes(task, command, folder, env, middle)
                seen = run_once(command, folder, {**env, "RASP_NO_CACHE": "1"})[2]
                ran[task]["files"] = files_seen(seen)
        out["compared"][f"{task} vs {tool}"] = {
            "task": task,
            "tool": tool,
            "rasp": ran[task],
            "other": tool_modes(tool, files, folder, env, middle),
        }
    out["fmt"] = settle(rasp, folder, env)
    reset(folder)
    return out


def usable(found):
    return "s" in found and found["exit"] >= 0


def missing(name, setup):
    package = re.search(
        r"(?:Cannot find (?:package|module) '|cannot load such file -- )([^'/\s][^'\s]*)",
        setup,
    )
    if package:
        return f"{name} needs the project's own package {package.group(1)}"
    return f"{name} could not start: {setup.replace(f'{HOME}/', '')}"


def reason(comparison):
    rasp, other = comparison["rasp"], comparison["other"]
    sides = [(comparison["tool"], other["first"]), ("rasp", rasp["first"])]
    for name, first in sides:
        if "over_s" in first:
            return f"{name} was stopped after {first['over_s']} s"
        if not usable(first):
            return f"{name} crashed"
        if "setup" in first:
            return missing(name, first["setup"])
    return None


def disagreements(result):
    return [
        name
        for name, found in result["compared"].items()
        if found["rasp"].get("files") not in (None, result["files"])
    ]


def compact(found):
    if "over_s" in found:
        return {"over_s": found["over_s"]}
    if found["exit"] < 0:
        raise ValueError(f"a run that crashed has no time: {found}")
    return {"s": found["s"]}


def modes_of(found):
    return {
        mode: compact(found[mode])
        for mode in ("first", "second", "changed", "tool_first")
        if mode in found
    }


def settled(found):
    if not found or "over_s" in found:
        return found
    return {key: found[key] for key in ("rewritten", "second", "refused")}


def collected(result):
    if disagreements(result):
        raise ValueError(f"{result['repo']}: rasp and a tool read other files")
    return {
        **{key: result[key] for key in ("group", "size", "repo", "commit", "files")},
        "whole": {
            name: {
                **modes_of(found),
                **({"tool": found["tool"]} if "tool" in found else {}),
            }
            for name, found in result["whole"].items()
        },
        "compared": [
            {
                "task": found["task"],
                "tool": found["tool"],
                "rasp": modes_of(found["rasp"]),
                "other": modes_of(found["other"]),
                "left_out": reason(found),
            }
            for found in result["compared"].values()
        ],
        "fmt": settled(result.get("fmt")),
    }


def version_of(command):
    done = subprocess.run(command, capture_output=True, text=True, check=False)
    found = re.search(r"\d+\.\d+(?:\.\d+)?", done.stdout + done.stderr)
    return found.group(0) if found else None


def machine():
    cpu = Path("/proc/cpuinfo").read_text()
    memory = Path("/proc/meminfo").read_text()
    return {
        "cpu": re.search(r"model name\s*: (.+)", cpu).group(1),
        "cores": os.cpu_count(),
        "memory_gb": round(int(re.search(r"MemTotal:\s*(\d+)", memory).group(1)) / 1e6),
        "system": platform.system(),
    }


def collect(date):
    entries = json.loads((HOME / "plan.json").read_text())
    missing = [
        slug(entry)
        for entry in entries
        if not (HOME / "results" / f"{slug(entry)}.json").exists()
    ]
    if missing:
        raise SystemExit(f"not measured yet: {', '.join(missing)}")
    js = HOME / "tools/js/node_modules/.bin"
    py = HOME / "tools/py/bin"
    managed = {
        path.name.rsplit("-", 1)[0]: path.name.rsplit("-", 1)[1]
        for path in (HOME / "rasp-tools").iterdir()
    }
    wanted = ["shfmt", "shellcheck", "terraform", "buf", "clang-format"]
    wanted += ["google-java-format", "ktlint", "mago"]
    versions = {
        **{
            name: version_of([js / name, "--version"])
            for name in ("prettier", "eslint", "oxlint")
        },
        **{
            name: version_of([py / name, "--version"])
            for name in ("ruff", "black", "flake8")
        },
        **{
            name: version_of([name, "--version"])
            for name in ("typos", "fd", "tokei", "rubocop")
        },
        "gofmt": version_of(["go", "version"]),
        **{name: managed[name] for name in wanted},
    }
    return {
        "date": date,
        "rasp": version_of([HOME / "rasp", "--version"]),
        "machine": machine(),
        "limit_s": LIMIT,
        "sizes": {name: [low, high] for name, low, high in CLASSES},
        "versions": versions,
        "repos": [
            collected(
                json.loads((HOME / "results" / f"{slug(entry)}.json").read_text())
            )
            for entry in entries
        ],
    }


def written(data):
    head = json.dumps({**data, "repos": []}, indent=1)
    rows = ",\n".join(
        json.dumps(row, separators=(",", ":"), ensure_ascii=False)
        for row in data["repos"]
    )
    return head.replace('"repos": []', f'"repos": [\n{rows}\n ]') + "\n"


def main():
    parser = argparse.ArgumentParser(
        description="Time a rasp release against the tools it replaces",
        epilog="The folder RASP_TIMES_HOME holds the rasp binary, its managed tools"
        " in rasp-tools, the npm tools and the eslint.config.mjs of eval/run.py in"
        " tools/js, a virtual environment with ruff, black and flake8 in tools/py,"
        " and the empty folders home, tmp and results. typos, fd, tokei, rubocop and"
        " go are taken from the PATH.",
    )
    parser.add_argument("step", choices=["plan", "clone", "measure", "collect"])
    parser.add_argument("--sweeps", type=Path)
    parser.add_argument("--date")
    parser.add_argument("--only")
    args = parser.parse_args()
    listed = HOME / "plan.json"
    if args.step == "plan":

        def load(sweep):
            return json.loads((args.sweeps / sweep / "results.json").read_text())

        listed.write_text(json.dumps(plan(load), indent=1))
        return
    if args.step == "collect":
        SITE.write_text(written(collect(args.date)))
        return
    entries = json.loads(listed.read_text())
    for entry in entries:
        name = slug(entry)
        if args.only and args.only not in name:
            continue
        folder = HOME / "clones" / name
        result = HOME / "results" / f"{name}.json"
        if args.step == "clone":
            while True:
                clone(entry, folder)
                if sources(folder, GROUPS[entry["group"]][3]) or not entry["next"]:
                    break
                print(name, entry["repo"], "has no such file", flush=True)
                shutil.rmtree(folder)
                entry.update(entry["next"].pop(0))
        elif args.step == "measure" and not result.exists():
            started = time.perf_counter()
            found = bench(entry, folder)
            result.write_text(json.dumps(found, indent=1))
            print(name, entry["repo"], round(time.perf_counter() - started), flush=True)
    if args.step == "clone":
        listed.write_text(json.dumps(entries, indent=1))


if __name__ == "__main__":
    main()
