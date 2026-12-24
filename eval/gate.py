import argparse
import collections
import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import run
import sweep

GATE = Path(__file__).with_name("gate.toml")
COMPARED = {
    "check": ["check", "--format", "json"],
    "lint": ["lint", "--output-format", "json"],
    "spell": ["spell", "--format", "json"],
}
EXAMPLES = 5


def load(path=GATE):
    data = tomllib.loads(path.read_text())
    return data["repo"], data.get("known", [])


def shard(repos, index, count):
    return repos[index - 1 :: count]


def findings(report):
    rows = report.get("diagnostics") if isinstance(report, dict) else None
    if not isinstance(rows, list):
        return None
    return collections.Counter(
        (row.get("rule"), row.get("path"), row.get("line")) for row in rows
    )


def lost_findings(before, after):
    by_rule = {}
    for (rule, path, line), count in sorted((before - after).items(), key=str):
        entry = by_rule.setdefault(rule, {"count": 0, "examples": []})
        entry["count"] += count
        if len(entry["examples"]) < EXAMPLES:
            entry["examples"].append(f"{path}:{line}")
    return by_rule


def collect(path, rasp):
    with tempfile.TemporaryDirectory(prefix="rasp-gate-cache-") as cache:
        env = {**os.environ, "NO_COLOR": "1", "RASP_CACHE_DIR": cache}
        env.pop("GITHUB_ACTIONS", None)
        env.pop("GITHUB_STEP_SUMMARY", None)
        found = {}
        for command, args in COMPARED.items():
            result = subprocess.run(
                [rasp, *args],
                cwd=path,
                env=env,
                capture_output=True,
                text=True,
                timeout=sweep.TIMEOUT_S,
                check=False,
            )
            found[command] = findings(sweep.parse_json(result.stdout))
        return found


def compare(path, baseline, candidate):
    before, after = collect(path, baseline), collect(path, candidate)
    failures = []
    for command in COMPARED:
        if before[command] is None:
            continue
        if after[command] is None:
            failures.append(
                {
                    "class": "lost finding",
                    "command": command,
                    "detail": "no readable report",
                }
            )
            continue
        for rule, lost in lost_findings(before[command], after[command]).items():
            failures.append(
                {
                    "class": "lost finding",
                    "command": command,
                    "rule": rule,
                    "detail": f"{lost['count']} lost: {', '.join(lost['examples'])}",
                }
            )
    return failures


def matches(known, name, failure):
    return known.get("repo", name) == name and all(
        known.get(key) == failure.get(key) for key in ("class", "command", "rule")
    )


def judge(results, known, planned):
    swept = {result["name"]: result["failures"] for result in results}
    new, expected, used = [], [], set()
    for name in planned:
        failures = swept.get(
            name, [{"class": "no result", "command": "gate", "detail": "did not run"}]
        )
        for failure in failures:
            index = next(
                (i for i, entry in enumerate(known) if matches(entry, name, failure)),
                None,
            )
            row = {"repo": name, **failure}
            if index is None:
                new.append(row)
            else:
                used.add(index)
                expected.append({**row, "issue": known[index]["issue"]})
    gone = [entry for index, entry in enumerate(known) if index not in used]
    return {
        "repos": len(planned),
        "new": new,
        "known": expected,
        "gone": [entry for entry in gone if entry.get("repo") in (None, *planned)],
    }


def cell(text):
    return str(text).replace("|", "\\|").replace("\n", " ")


def markdown(verdict):
    counts = f"{len(verdict['new'])} new failures, {len(verdict['known'])} known"
    lines = [f"{verdict['repos']} repos: {counts}."]
    if verdict["new"]:
        lines += [
            "",
            "| Repo | Failure | Command | Detail |",
            "| --- | --- | --- | --- |",
        ]
        for row in verdict["new"]:
            detail = " ".join(filter(None, (row.get("rule"), row.get("detail"))))
            lines.append(
                f"| {row['repo']} | {row['class']} | `{row['command']}` | {cell(detail)} |"
            )
    if verdict["known"]:
        lines += ["", "| Known failure | Command | Issue |", "| --- | --- | --- |"]
        for row in verdict["known"]:
            lines.append(
                f"| {row['repo']}: {row['class']} | `{row['command']}` | #{row['issue']} |"
            )
    if verdict["gone"]:
        lines += ["", "Known failures that no longer happen, to remove from the list:"]
        for entry in verdict["gone"]:
            lines.append(
                f"- {entry.get('repo', 'every repo')}: {entry['class']} in `{entry['command']}`, #{entry['issue']}"
            )
    return "\n".join(lines) + "\n"


def detail(result, failure):
    command = result["stability"]["commands"].get(failure["command"], {})
    if failure["class"] == "non-idempotent":
        return ", ".join(result["stability"]["idempotence"]["second_run_rewrote"][:5])
    if failure["class"] == "nondeterministic":
        return " ".join(command.get("difference", []))[:300]
    if failure["class"] == "tool failure":
        return "; ".join(
            f"{entry['tool']}: {entry['message']}"
            for entry in command["tool_failures"][:2]
        )[:300]
    if failure["class"] == "orphan":
        return ", ".join(command["orphans"][:3])
    return command.get("stderr_tail", "")[-300:]


def check(repo, baseline):
    path = run.clone(repo)
    try:
        result = sweep.sweep_repo(repo["name"], path, {"commit": repo["commit"]})
        failures = [
            {**failure, "detail": detail(result, failure)}
            for failure in result["failures"]
        ]
        return failures + compare(path, baseline, run.rasp_binary())
    finally:
        shutil.rmtree(path, ignore_errors=True)


def cmd_run(args):
    repos, _ = load(Path(args.manifest))
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    index, count = (int(part) for part in args.shard.split("/"))
    for repo in shard(repos, index, count):
        if args.only and repo["name"] not in args.only:
            continue
        try:
            failures = check(repo, args.baseline)
        except (OSError, subprocess.SubprocessError, ValueError, KeyError) as error:
            failures = [
                {
                    "class": "gate error",
                    "command": "gate",
                    "detail": f"{type(error).__name__}: {error}"[:300],
                }
            ]
        (out / f"{run.slug(repo['name'])}.json").write_text(
            json.dumps({"name": repo["name"], "failures": failures}, indent=1) + "\n"
        )
        print(f"{repo['name']}: {len(failures)} failures", flush=True)


def cmd_report(args):
    repos, known = load(Path(args.manifest))
    verdict = judge(
        sweep.load_results(args.results), known, [repo["name"] for repo in repos]
    )
    print(markdown(verdict))
    return 1 if verdict["new"] else 0


def main():
    parser = argparse.ArgumentParser(
        description="Check a rasp build on the pinned repos in eval/gate.toml and compare it with the last release"
    )
    parser.add_argument(
        "--manifest",
        default=str(GATE),
        help="the repos to check, eval/gate.toml by default",
    )
    sub = parser.add_subparsers(dest="command", required=True)
    each = sub.add_parser("run", help="check one shard of the repos with RASP_BIN")
    each.add_argument("--baseline", required=True, help="the last release's binary")
    each.add_argument("--shard", default="1/1", help="which part to run, such as 2/4")
    each.add_argument("--only", nargs="+", help="run only these repos of the shard")
    each.add_argument("--out", required=True)
    report = sub.add_parser(
        "report", help="exit 1 on a failure that is not in the known list"
    )
    report.add_argument("--results", required=True)
    args = parser.parse_args()
    return {"run": cmd_run, "report": cmd_report}[args.command](args)


if __name__ == "__main__":
    sys.exit(main())
