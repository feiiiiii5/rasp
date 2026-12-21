import argparse
import datetime
import itertools
import json
import os
import statistics
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE_DATA = ROOT / "site" / "src" / "data" / "ci-cost.json"
PHASES = ("harness", "checkout", "install", "check")
TOOLS = ("baseline", "rasp")
RUNS = ("first", "second")


def marks(temp):
    found = {}
    path = temp / "marks"
    if path.exists():
        for line in path.read_text().splitlines():
            name, stamp = line.split()
            found[name] = float(stamp)
    return found


def lines(path):
    if not path.exists():
        return 0
    return sum(
        1 for line in path.read_text(errors="ignore").splitlines() if line.strip()
    )


def baseline_findings(name, out):
    if name == "prettier":
        return lines(out / "prettier.out")
    if name == "eslint":
        report = out / "eslint.json"
        if not report.exists():
            return None
        try:
            files = json.loads(report.read_text())
        except json.JSONDecodeError:
            return None
        return sum(f.get("errorCount", 0) + f.get("warningCount", 0) for f in files)
    if name == "ruff-format":
        text = (
            (out / "ruff-format.out").read_text(errors="ignore")
            if (out / "ruff-format.out").exists()
            else ""
        )
        return sum(1 for line in text.splitlines() if line.startswith("Would reformat"))
    if name == "ruff-check":
        report = out / "ruff-check.out"
        try:
            return len(json.loads(report.read_text()))
        except (FileNotFoundError, json.JSONDecodeError):
            return None
    return None


def checks(temp):
    out = temp / "out"
    found = {}
    path = temp / "checks"
    if path.exists():
        for line in path.read_text().splitlines():
            name, start, end, code = line.split()
            found[name] = {
                "seconds": round(float(end) - float(start), 3),
                "exit": int(code),
                "findings": baseline_findings(name, out),
            }
    report = out / "rasp.json"
    if report.exists():
        data = json.loads(report.read_text())
        for task in data.get("tasks", []):
            found[f"rasp {task['id']}"] = {
                "seconds": round(task.get("durationMs", 0) / 1000, 3),
                "exit": task.get("exitCode"),
                "findings": len(task.get("diagnostics", [])),
                "status": task.get("status"),
            }
        found["rasp total"] = {
            "seconds": round(data.get("durationMs", 0) / 1000, 3),
            "passed": data.get("passed"),
        }
    return found


def cmd_record(args):
    temp = Path(os.environ["RUNNER_TEMP"])
    stamps = marks(temp)
    order = ["start", *PHASES]
    phases = {}
    for before, after in itertools.pairwise(order):
        if before in stamps and after in stamps:
            phases[after] = round(stamps[after] - stamps[before], 3)
    result = {
        "tool": args.tool,
        "run": args.run,
        "repo": args.repo,
        "attempt": int(args.attempt),
        "languages": {"js": args.js == "true", "py": args.py == "true"},
        "job": f"{args.tool} {args.run} {args.repo} {args.attempt}",
        "phases": phases,
        "in_job_s": round(stamps["check"] - stamps["start"], 3)
        if {"start", "check"} <= stamps.keys()
        else None,
        "checks": checks(temp),
    }
    target = Path(args.out)
    target.mkdir(parents=True, exist_ok=True)
    name = f"{args.tool}-{args.run}-{args.repo.replace('/', '__')}-{args.attempt}.json"
    (target / name).write_text(json.dumps(result, indent=1) + "\n")
    print(json.dumps(result, indent=1))


def api(url, token):
    request = urllib.request.Request(
        url,
        headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json",
        },
    )
    with urllib.request.urlopen(request) as response:
        return json.load(response)


def job_walls(repository, run_id, token):
    walls, page = {}, 1
    while True:
        data = api(
            f"https://api.github.com/repos/{repository}/actions/runs/{run_id}/jobs?per_page=100&page={page}",
            token,
        )
        for job in data["jobs"]:
            if not job.get("started_at") or not job.get("completed_at"):
                continue
            start = datetime.datetime.fromisoformat(job["started_at"])
            end = datetime.datetime.fromisoformat(job["completed_at"])
            walls[job["name"].split(" / ")[-1]] = (end - start).total_seconds()
        if len(data["jobs"]) < 100:
            return walls
        page += 1


def median(values):
    values = [v for v in values if v is not None]
    return round(statistics.median(values), 2) if values else None


def findings(result):
    if result["tool"] == "rasp":
        return {
            name.split(" ", 1)[1]: check["findings"]
            for name, check in result["checks"].items()
            if name != "rasp total"
        }
    return {name: check["findings"] for name, check in result["checks"].items()}


def summarize(results, walls):
    repos = {}
    for result in results:
        result["wall_s"] = walls.get(result["job"])
        repos.setdefault(result["repo"], []).append(result)
    summary = {"repos": {}, "jobs": len(results)}
    for repo, entries in sorted(repos.items()):
        per = {"languages": entries[0]["languages"]}
        for tool in TOOLS:
            for run in RUNS:
                picked = [e for e in entries if e["tool"] == tool and e["run"] == run]
                if not picked:
                    continue
                per[f"{tool} {run}"] = {
                    "attempts": len(picked),
                    "wall_s": median(e["wall_s"] for e in picked),
                    "in_job_s": median(e["in_job_s"] for e in picked),
                    **{
                        f"{p}_s": median(e["phases"].get(p) for e in picked)
                        for p in PHASES
                    },
                    "findings": findings(picked[0]),
                    "exits": {
                        name: check.get("exit")
                        for name, check in picked[0]["checks"].items()
                        if "exit" in check
                    },
                }
        summary["repos"][repo] = per
    totals = {}
    for tool in TOOLS:
        for run in RUNS:
            key = f"{tool} {run}"
            totals[key] = {
                metric: round(
                    sum(
                        r[key][metric]
                        for r in summary["repos"].values()
                        if key in r and r[key][metric] is not None
                    ),
                    2,
                )
                for metric in ("wall_s", "in_job_s", "install_s", "check_s")
            }
    summary["totals"] = totals
    ratios = {}
    for run in RUNS:
        values = [
            r[f"baseline {run}"]["wall_s"] / r[f"rasp {run}"]["wall_s"]
            for r in summary["repos"].values()
            if r.get(f"baseline {run}", {}).get("wall_s")
            and r.get(f"rasp {run}", {}).get("wall_s")
        ]
        ratios[run] = round(statistics.median(values), 2) if values else None
    summary["median_wall_ratio_baseline_over_rasp"] = ratios
    return summary


def site_data(summary, date, commit):
    def seconds(per, key, metric="wall_s"):
        return per.get(key, {}).get(metric)

    repos = [
        {
            "name": name,
            "url": f"https://github.com/{name}",
            "languages": [lang for lang, used in per["languages"].items() if used],
            "baseline_first_s": seconds(per, "baseline first"),
            "rasp_first_s": seconds(per, "rasp first"),
            "baseline_second_s": seconds(per, "baseline second"),
            "rasp_second_s": seconds(per, "rasp second"),
            "baseline_install_s": seconds(per, "baseline first", "install_s"),
            "rasp_install_s": seconds(per, "rasp first", "install_s"),
        }
        for name, per in summary["repos"].items()
    ]
    totals = summary["totals"]
    return {
        "run": {**summary["run"], "date": date, "commit": commit},
        "jobs": summary["jobs"],
        "attempts": max(
            per[key]["attempts"]
            for per in summary["repos"].values()
            for key in per
            if key != "languages"
        ),
        "repos": repos,
        "totals": {
            f"{key.replace(' ', '_')}_s": totals[key]["wall_s"] for key in totals
        },
        "median_ratio": summary["median_wall_ratio_baseline_over_rasp"],
    }


def write_site_data(summary, date, commit):
    SITE_DATA.write_text(json.dumps(site_data(summary, date, commit), indent=1) + "\n")


def fmt(value):
    return "n/a" if value is None else f"{value:.1f} s"


def markdown(summary, url):
    rows = [
        f"CI cost: baseline formatter and linter jobs against the rasp action, median of each pair's attempts ({url})",
        "",
        "| repo | languages | baseline first | rasp first | baseline second | rasp second | baseline install / check (first) | rasp install / check (first) |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for repo, per in summary["repos"].items():
        langs = "+".join(k for k, v in per["languages"].items() if v) or "none"

        def cell(key, metric="wall_s", per=per):
            return fmt(per.get(key, {}).get(metric))

        rows.append(
            f"| {repo} | {langs} | {cell('baseline first')} | {cell('rasp first')} | {cell('baseline second')} | {cell('rasp second')} | "
            f"{cell('baseline first', 'install_s')} / {cell('baseline first', 'check_s')} | {cell('rasp first', 'install_s')} / {cell('rasp first', 'check_s')} |"
        )
    totals = summary["totals"]
    rows += [
        "",
        (
            f"Total job wall time over all repos: baseline first {fmt(totals['baseline first']['wall_s'])}, rasp first {fmt(totals['rasp first']['wall_s'])}, "
            f"baseline second {fmt(totals['baseline second']['wall_s'])}, rasp second {fmt(totals['rasp second']['wall_s'])}."
        ),
        f"Median per-repo ratio of baseline to rasp job wall time: first {summary['median_wall_ratio_baseline_over_rasp']['first']}x, second {summary['median_wall_ratio_baseline_over_rasp']['second']}x.",
    ]
    return "\n".join(rows) + "\n"


def cmd_report(args):
    results = [
        json.loads(p.read_text()) for p in sorted(Path(args.results).rglob("*.json"))
    ]
    if not results:
        raise SystemExit("no results to report")
    walls = job_walls(
        os.environ["GITHUB_REPOSITORY"],
        os.environ["GITHUB_RUN_ID"],
        os.environ["GITHUB_TOKEN"],
    )
    summary = summarize(results, walls)
    url = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
    summary["run"] = {"id": int(os.environ["GITHUB_RUN_ID"]), "url": url}
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "ci-cost.json").write_text(
        json.dumps({"summary": summary, "results": results}, indent=1) + "\n"
    )
    write_site_data(
        summary,
        datetime.datetime.now(datetime.UTC).date().isoformat(),
        os.environ["GITHUB_SHA"],
    )
    text = markdown(summary, url)
    (out / "ci-cost.md").write_text(text)
    print(text)
    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a") as handle:
            handle.write(text)


def cmd_site(args):
    summary = json.loads(Path(args.summary).read_text())["summary"]
    write_site_data(summary, args.date, args.commit)
    print(SITE_DATA.read_text())


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(required=True)
    record = sub.add_parser("record")
    for name in ("tool", "run", "repo", "attempt", "js", "py", "out"):
        record.add_argument(f"--{name}", required=True)
    record.set_defaults(func=cmd_record)
    report = sub.add_parser("report")
    report.add_argument("--results", required=True)
    report.add_argument("--out", required=True)
    report.set_defaults(func=cmd_report)
    site = sub.add_parser("site")
    site.add_argument("--summary", required=True)
    site.add_argument("--date", required=True)
    site.add_argument("--commit", required=True)
    site.set_defaults(func=cmd_site)
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    sys.exit(main())
