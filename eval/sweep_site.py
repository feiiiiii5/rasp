import argparse
import json
from pathlib import Path

REPO = "https://github.com/pulkitxm/rasp"
DEFAULT_OUT = Path(__file__).resolve().parent.parent / "site/src/data/sweep.json"


def entry(summary, group, run_id, date, commit):
    return {
        "group": group,
        "run": {
            "id": run_id,
            "url": f"{REPO}/actions/runs/{run_id}",
            "date": date,
            "commit": commit,
        },
        "repos": summary["repos"],
        "clean_repos": summary["clean_repos"],
        "stability": summary["stability"],
        "unformattable": {
            name: len(files) for name, files in sorted(summary["unformattable"].items())
        },
        "inventory": summary["inventory"],
        "findings": summary["findings"],
    }


def update(path, new):
    data = json.loads(path.read_text()) if path.exists() else {"groups": []}
    groups = [group for group in data["groups"] if group["group"] != new["group"]]
    groups.append(new)
    data["groups"] = sorted(groups, key=lambda group: group["group"])
    path.write_text(json.dumps(data, indent=1) + "\n")
    return data


def main():
    parser = argparse.ArgumentParser(
        description="Add one sweep group's summary to the site's sweep data"
    )
    parser.add_argument("--summary", required=True, type=Path)
    parser.add_argument("--group", required=True, type=int)
    parser.add_argument("--run", required=True, type=int)
    parser.add_argument("--date", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = parser.parse_args()
    summary = json.loads(args.summary.read_text())
    update(args.out, entry(summary, args.group, args.run, args.date, args.commit))


if __name__ == "__main__":
    main()
