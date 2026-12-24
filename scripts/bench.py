#!/usr/bin/env python3
import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from queue import Queue

USAGE = """Measure how much work rasp does, and compare its speed with other tools.

  bench.py count --head target/release/rasp [--base old/rasp] [--limit 3]
      Counts instructions under valgrind on a generated project. The count does
      not depend on the machine's load, so with --base it fails when a command
      needs more than --limit percent more instructions than before. A command
      that the old rasp cannot run is reported and not compared.

  bench.py race FOLDER --rasp target/release/rasp [--runs 10]
      Times rasp against ripgrep, fd and tokei on FOLDER with hyperfine, and
      times rasp check cold and repeated.
"""

COMMANDS = {
    "start": ["--version"],
    "check cold": ["check", "--quiet"],
    "check warm": ["check", "--quiet"],
    "fmt cold": ["fmt", "--check"],
    "fmt warm": ["fmt", "--check"],
    "spell cold": ["spell", "--quiet"],
    "spell warm": ["spell", "--quiet"],
    "grep": ["grep", "-c", "TODO|FIXME"],
    "files": ["files"],
    "loc": ["loc"],
}

SOURCES = {
    "py": 'import os\n\n\ndef load_{n}(path: str) -> dict[str, int]:\n    """Read the numbers stored in a file."""\n    found = {{}}\n    with open(os.path.join(path, "part_{n}")) as lines:\n        for line in lines:\n            key, value = line.split("=")\n            found[key] = int(value) + {n}\n    return found\n',
    "ts": 'import {{ read }} from "./read";\n\nexport interface Row{n} {{\n  id: number;\n  label: string;\n}}\n\nexport function label{n}(rows: Row{n}[]): string[] {{\n  return rows.filter((row) => row.id > {n}).map((row) => `${{row.id}}: ${{row.label}}`);\n}}\n',
    "json": '{{\n  "name": "part-{n}",\n  "private": true,\n  "values": [{n}, {n}, {n}]\n}}\n',
    "md": "# Part {n}\n\nThis part explains how the *number* {n} is used.\n\n- first item\n- second item\n",
    "css": ".part-{n} {{\n  color: red;\n  margin: 0 {n}px;\n}}\n",
    "yaml": "name: part-{n}\nsteps:\n  - run: build\n  - run: test\n",
    "rs": "pub fn part_{n}(input: &str) -> Option<usize> {{\n    // TODO: accept other separators\n    input.split(',').position(|item| item.len() > {n})\n}}\n",
    "txt": "Plain words for file {n}.   \nThe second line ends without a newline.",
}


def project(root: Path, files: int) -> None:
    kinds = list(SOURCES)
    for number in range(files):
        kind = kinds[number % len(kinds)]
        folder = root / f"area{number % 7}" / f"part{number % 40}"
        folder.mkdir(parents=True, exist_ok=True)
        body = SOURCES[kind].format(n=number) * (
            1 if kind in ("json", "yaml") else 1 + number % 5
        )
        (folder / f"file{number}.{kind}").write_text(body, encoding="utf-8")
        if number % 90 == 0:
            (folder / ".gitignore").write_text("*.log\n/tmp\n", encoding="utf-8")
    (root / ".gitignore").write_text("ignored/\n*.bak\n", encoding="utf-8")
    (root / "ignored").mkdir()
    (root / "ignored" / "unseen.py").write_text("x = 1\n", encoding="utf-8")
    (root / "rasp.toml").write_text("", encoding="utf-8")


def environment(cache: Path) -> dict[str, str]:
    kept = {
        key: value for key, value in os.environ.items() if not key.startswith("RASP_")
    }
    return kept | {
        "RASP_CACHE_DIR": str(cache),
        "RAYON_NUM_THREADS": "1",
        "NO_COLOR": "1",
    }


def run(command: list, root: Path, cache: Path) -> subprocess.CompletedProcess:
    return subprocess.run(
        command,
        cwd=root,
        env=environment(cache),
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=False,
        timeout=600,
    )


def instructions(command: list, root: Path, cache: Path, cpu: int) -> int | None:
    counter = (
        "valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null"
    )
    done = run(["taskset", "-c", str(cpu), *counter.split(), *command], root, cache)
    if done.returncode not in (0, 1):
        return None
    report = done.stderr.decode(errors="replace")
    found = re.search(r"I\s+refs:\s+([\d,]+)", report)
    if found is None:
        sys.exit(f"valgrind exited with {done.returncode}:\n{report[-2000:]}")
    return int(found.group(1).replace(",", ""))


def measure(
    binary: Path, name: str, root: Path, repeat: int, cpus: Queue[int]
) -> int | None:
    command = [binary, *COMMANDS[name]]
    counts = []
    cpu = cpus.get()
    for _ in range(repeat):
        with tempfile.TemporaryDirectory() as cache:
            if name.endswith("warm"):
                for _ in range(2):
                    run(command, root, Path(cache))
            counts.append(instructions(command, root, Path(cache), cpu))
    cpus.put(cpu)
    return None if None in counts else min(counts)


def settle(root: Path) -> None:
    newest = max(path.stat().st_ctime for path in [root, *root.rglob("*")])
    time.sleep(max(0.0, newest + 2.5 - time.time()))


def count(options: argparse.Namespace) -> int:
    if shutil.which("valgrind") is None:
        sys.exit("bench.py count needs valgrind")
    binaries = {"head": options.head.resolve()} | (
        {"base": options.base.resolve()} if options.base else {}
    )
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve() / "project"
        root.mkdir()
        project(root, options.files)
        for path in [*root.rglob("*"), root]:
            os.utime(path, (1_700_000_000, 1_700_000_000))
        settle(root)
        names = options.only or list(COMMANDS)
        jobs = [(which, name) for name in names for which in binaries]
        cpus: Queue[int] = Queue()
        for cpu in sorted(os.sched_getaffinity(0)):
            cpus.put(cpu)
        with ThreadPoolExecutor(min(options.jobs, cpus.qsize())) as pool:
            found = dict(
                zip(
                    jobs,
                    pool.map(
                        lambda job: measure(
                            binaries[job[0]], job[1], root, options.repeat, cpus
                        ),
                        jobs,
                    ),
                    strict=True,
                )
            )
    slower, broken = [], []
    print(f"{'command':<12} {'base':>15} {'head':>15} {'change':>8}")
    for name in names:
        head, base = found["head", name], found.get(("base", name))
        if head is None:
            broken.append(f"{name} fails, so nothing was measured")
            continue
        change = 100 * (head - base) / base if base else None
        print(
            f"{name:<12} {base or 'not measured':>15} {head:>15} {'' if change is None else f'{change:+.1f}%':>8}"
        )
        if change is not None and change > options.limit:
            slower.append(
                f"{name} needs {change:.1f}% more instructions, the limit is {options.limit:g}%"
            )
    for line in slower + broken:
        print(line, file=sys.stderr)
    return 1 if slower or broken else 0


def hyperfine(
    folder: Path, runs: int, commands: dict[str, str], extra: list[str]
) -> None:
    with tempfile.TemporaryDirectory() as scratch:
        report = Path(scratch) / "report.json"
        named = [
            part for name, command in commands.items() for part in ("-n", name, command)
        ]
        subprocess.run(
            [
                "hyperfine",
                "-N",
                "-i",
                "--warmup",
                "2",
                "--runs",
                str(runs),
                "--export-json",
                report,
                *extra,
                *named,
            ],
            cwd=folder,
            check=True,
            capture_output=True,
        )
        results = json.loads(report.read_text())["results"]
    times = {
        result["command"]: [
            run["time_wall_clock"]["value"] for run in result["measurements"]
        ]
        for result in results
    }
    fastest = min(statistics.median(found) for found in times.values())
    for command, found in times.items():
        name = next(
            (name for name, line in commands.items() if line == command), command
        )
        median = statistics.median(found)
        print(
            f"  {name:<22} median {1000 * median:8.1f} ms  min {1000 * min(found):8.1f} ms  {median / fastest:5.2f}x"
        )


def race(options: argparse.Namespace) -> int:
    rasp, folder = options.rasp.resolve(), options.folder.resolve()
    races = {
        "grep": {"rasp grep": f"{rasp} grep TODO|FIXME", "rg": "rg TODO|FIXME"},
        "files": {"rasp files": f"{rasp} files", "fd": "fd"},
        "loc": {"rasp loc": f"{rasp} loc", "tokei": "tokei"},
    }
    for title, commands in races.items():
        print(title)
        present = {
            name: line
            for name, line in commands.items()
            if name.startswith("rasp") or shutil.which(name)
        }
        hyperfine(folder, options.runs, present, [])
    print("check")
    with tempfile.TemporaryDirectory() as cache:
        hyperfine(folder, options.runs, {"start": f"{rasp} --version"}, [])
        cold = f"env RASP_NO_CACHE=1 {rasp} check --quiet"
        filled = f"env RASP_CACHE_DIR={cache}/a {rasp} check --quiet"
        hyperfine(folder, options.runs, {"cold, no cache": cold}, [])
        fresh = f"env RASP_CACHE_DIR={cache}/b {rasp} check --quiet"
        hyperfine(
            folder,
            options.runs,
            {"cold, fills the cache": fresh},
            ["--prepare", f"rm -rf {cache}/b"],
        )
        hyperfine(folder, options.runs, {"repeated": filled}, [])
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description=USAGE, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    commands = parser.add_subparsers(dest="command", required=True)
    counting = commands.add_parser(
        "count", help="count instructions, and fail when a command got slower"
    )
    counting.add_argument("--head", type=Path, required=True)
    counting.add_argument("--base", type=Path)
    counting.add_argument("--limit", type=float, default=3)
    counting.add_argument("--files", type=int, default=900)
    counting.add_argument("--repeat", type=int, default=2)
    counting.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    counting.add_argument("--only", action="append", choices=list(COMMANDS))
    racing = commands.add_parser("race", help="time rasp against ripgrep, fd and tokei")
    racing.add_argument("folder", type=Path)
    racing.add_argument("--rasp", type=Path, required=True)
    racing.add_argument("--runs", type=int, default=10)
    options = parser.parse_args()
    return count(options) if options.command == "count" else race(options)


if __name__ == "__main__":
    sys.exit(main())
