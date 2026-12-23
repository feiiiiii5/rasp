import argparse
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUMMARY = ROOT / "site/src/data/public-sweeps.json"
PARTS = ROOT / "site/public/research"
COMMANDS = ["check", "fmt --check", "lint", "spell", "deadcode", "files", "loc", "fmt"]
SPELLINGS = {
    "fmt_check": "fmt --check",
    "fmt-check": "fmt --check",
    "fmtcheck": "fmt --check",
    "fmt1": "fmt",
}
COLUMNS = [
    "repo",
    "commit",
    "files",
    "fmt --check",
    "lint",
    "spell",
    "second",
    "refused",
    "differ",
    "stopped",
    "clean",
]
SWEEPS = {
    "cfamily": "C and C++",
    "docs-css": "Documentation, styles and data",
    "infra": "Go and infrastructure",
    "js": "JavaScript frameworks",
    "jvm": "Java and Kotlin",
    "native": "Rust, Swift and Dart",
    "python": "Python",
    "ruby-php": "Ruby and PHP",
}
TIMED = ["fmt --check", "lint", "spell"]
AFTER_FMT = ["second", "refused", "differ"]
LIMITS = re.compile(r"timeout|timed out|memory limit|: memory$|signal 9")
CRASHES = re.compile(r"exited -\d+")
FMT_TWICE = re.compile(
    r"fmt2|fmt \(second run\)|fmt-check2|fmt --check \(after fmt\)|fmt_second"
)


def command_of(text):
    if FMT_TWICE.search(text):
        return "fmt"
    for spelling, command in SPELLINGS.items():
        if re.search(rf"\b{re.escape(spelling)}\b", text):
            return command
    for command in sorted(COMMANDS, key=len, reverse=True):
        if re.search(rf"\b{re.escape(command)}(?![\w-])", text):
            return command
    raise ValueError(f"no command in {text!r}")


def counted(texts, pattern):
    found = [re.search(pattern, text) for text in texts]
    return sum(int(match.group(1)) for match in found if match)


def stops(texts):
    limit = {command_of(text) for text in texts if LIMITS.search(text)}
    crash = {command_of(text) for text in texts if CRASHES.search(text)}
    return limit, crash


def cfamily(row):
    causes = row["causes"]
    return {
        "files": row["c_files_formatted"],
        "second": causes.get("unstable", 0),
        "refused": causes.get("other-fmt-failure", 0),
        "differ": causes.get("clang-format-mismatch", 0),
        "limit": {command_of(name) for name in row["killed"]},
        "crash": {"fmt"} if "crash-per-file" in causes else set(),
        "clean": row["outcome"] == "clean",
    }


def docs_css(row):
    if row["outcome"] == "error":
        return None
    return {
        "second": row["changed_on_second_run"],
        "refused": row["could_not_format"],
        "differ": row["compared"].get("other than Prettier", 0),
        "limit": {command_of(name) for name in row["stopped"]},
        "crash": {command_of(name) for name in row["crashed"]},
        "clean": row["outcome"] == "clean",
    }


def infra(row):
    limit, crash = stops(row["stopped"])
    return {
        "second": row["changed_on_second_run"],
        "refused": row["could_not_format"],
        "limit": limit,
        "crash": crash,
        "clean": row["outcome"] == "clean",
    }


def js(row):
    ended = re.findall(r"(\w+) ended with code (-?\d+)", row["outcome"])
    rasp = [(name, int(code)) for name, code in ended if name != "knip"]
    return {
        "second": row["unstable"],
        "refused": row["skipped"],
        "differ": row["differ"],
        "limit": {command_of(name) for name, code in rasp if code in (124, 137)},
        "crash": {command_of(name) for name, code in rasp if code not in (124, 137)},
        "clean": row["outcome"] == "clean",
    }


def jvm(row):
    limit, crash = stops(row["outcome"])
    return {
        "second": row["fmt"]["second_run_changed"],
        "refused": row["fmt"]["failed"],
        "differ": counted(
            row["outcome"], r"java or kotlin differs from reference: (\d+)"
        ),
        "limit": limit,
        "crash": crash,
        "clean": row["outcome"] == ["clean"],
    }


def native(row):
    limit, crash = stops(row["problems"])
    return {
        "second": counted(row["problems"], r"(\d+) files? changed on the second fmt"),
        "refused": row["files_fmt_refused"],
        "differ": counted(row["problems"], r"(\d+) (?:Dart|Rust) files? differ"),
        "limit": limit,
        "crash": crash,
        "clean": row["outcome"] == "clean",
    }


def python(row):
    causes = row["causes"]
    return {
        "second": causes.get("second-run", 0),
        "differ": causes.get("ruff-format", 0),
        "limit": {command_of(name) for name in row["killed"]},
        "crash": {"fmt", "lint"} if "sql-crash" in causes else set(),
        "clean": row["outcome"] == "clean",
    }


def ruby_php(row):
    limit, crash = stops(row["stopped"])
    return {
        "second": row["changed_on_second_run"],
        "refused": row["could_not_format"],
        "differ": row["prettier_different"],
        "limit": limit,
        "crash": crash,
        "clean": row["outcome"] == "clean",
    }


READERS = {
    "cfamily": cfamily,
    "docs-css": docs_css,
    "infra": infra,
    "js": js,
    "jvm": jvm,
    "native": native,
    "python": python,
    "ruby-php": ruby_php,
}


def times(row):
    seconds = {
        SPELLINGS.get(name, name): value for name, value in row["seconds"].items()
    }
    return {command: seconds.get(command) for command in TIMED}


def normalized(sweep, row):
    read = READERS[sweep](row)
    if read is None:
        return None
    out = {
        "repo": row["repo"],
        "commit": row["commit"],
        "files": row.get("files"),
        "refused": None,
        "differ": None,
        "seconds": times(row),
        **read,
    }
    ended = out["limit"] | out["crash"]
    if "fmt" in ended:
        out.update(dict.fromkeys(AFTER_FMT))
    out["seconds"].update(dict.fromkeys(ended & set(TIMED)))
    return out


def latest(rows):
    by_repo = {}
    for row in rows:
        seen = by_repo.get(row["repo"])
        if seen is None or row.get("round", 0) >= seen.get("round", 0):
            by_repo[row["repo"]] = row
    return list(by_repo.values())


def rounded(value):
    return None if value is None else float(f"{value:.3g}")


def tally(rows, key):
    known = [row for row in rows if row[key] is not None]
    if not known:
        return None
    return {
        "recorded": len(known),
        "repos": sum(row[key] > 0 for row in known),
        "files": sum(row[key] for row in known),
    }


def summarize(sweep, source, commit):
    distinct = latest(source)
    rows = [row for row in (normalized(sweep, raw) for raw in distinct) if row]
    return {
        "sweep": sweep,
        "title": SWEEPS[sweep],
        "source": commit,
        "repos": len(rows),
        "unread": sorted(
            raw["repo"] for raw in distinct if normalized(sweep, raw) is None
        ),
        "files": sum(row["files"] or 0 for row in rows),
        "clean": sum(row["clean"] for row in rows),
        **{key: tally(rows, key) for key in AFTER_FMT},
        "limit": sum(bool(row["limit"]) for row in rows),
        "crash": sum(bool(row["crash"]) for row in rows),
    }


def cells(row):
    ended = row["limit"] | row["crash"]
    return [
        row["repo"],
        row["commit"][:12],
        row["files"],
        *(rounded(row["seconds"][name]) for name in TIMED),
        row["second"],
        row["refused"],
        row["differ"],
        ", ".join(command for command in COMMANDS if command in ended),
        int(row["clean"]),
    ]


def part(sweep, source):
    rows = [row for row in (normalized(sweep, raw) for raw in latest(source)) if row]
    rows.sort(key=lambda row: row["repo"].lower())
    return {"sweep": sweep, "columns": COLUMNS, "rows": [cells(row) for row in rows]}


def build(sources):
    known = {sweep: sources[sweep] for sweep in SWEEPS}
    parts = {sweep: part(sweep, rows) for sweep, (rows, _) in known.items()}
    names = {cells[0].lower() for found in parts.values() for cells in found["rows"]}
    summary = {
        "repos": len(names),
        "sweeps": [
            summarize(sweep, rows, commit) for sweep, (rows, commit) in known.items()
        ],
    }
    return summary, parts


def git(*args):
    return subprocess.run(
        ["git", *args], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout


def load(folder):
    sources = {}
    for sweep in SWEEPS:
        if folder:
            text, commit = (folder / sweep / "results.json").read_text(), None
        else:
            ref = f"origin/sweep-{sweep}"
            commit = git("rev-parse", ref).strip()
            text = git("show", f"{ref}:eval/sweeps/{sweep}/results.json")
        sources[sweep] = (json.loads(text), commit)
    return sources


def compact(rows):
    lines = ",\n".join(
        json.dumps(row, ensure_ascii=False, separators=(",", ":")) for row in rows
    )
    return f"[\n{lines}\n]"


def write(summary, parts):
    SUMMARY.write_text(json.dumps(summary, indent=1, ensure_ascii=False) + "\n")
    PARTS.mkdir(parents=True, exist_ok=True)
    for sweep, data in parts.items():
        head = json.dumps({key: data[key] for key in ("sweep", "columns")})
        (PARTS / f"{sweep}.json").write_text(
            f'{head[:-1]}, "rows": {compact(data["rows"])}}}\n'
        )


def main():
    parser = argparse.ArgumentParser(
        description="Build the research page's data from the eight public sweeps"
    )
    parser.add_argument("--sweeps", type=Path, help="folder with NAME/results.json")
    write(*build(load(parser.parse_args().sweeps)))


if __name__ == "__main__":
    main()
