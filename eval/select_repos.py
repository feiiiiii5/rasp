import argparse
import datetime
import hashlib
import json
import math
import os
import re
import sys
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

EVAL_DIR = Path(__file__).resolve().parent
MANIFEST = EVAL_DIR / "repos.toml"
API = "https://api.github.com"
GROUP_SIZE = 250
PER_LANGUAGE = 28
MAX_SIZE_KB = 1_500_000
MIN_CODE_BYTES = 50_000
MIN_PRIMARY_SHARE = 0.3
MIN_AGE_DAYS = 365

LANGUAGES = {
    "JavaScript": "js",
    "TypeScript": "js",
    "Python": "python",
    "Rust": "rust",
    "Go": "go",
    "Java": "java",
    "Kotlin": "kotlin",
    "C": "c",
    "C++": "cpp",
    "C#": "csharp",
    "Swift": "swift",
    "Ruby": "ruby",
    "PHP": "php",
    "Shell": "shell",
    "Dart": "flutter",
    "Scala": "scala",
    "Vue": "js",
    "Svelte": "js",
}

PROSE_NAME = re.compile(
    r"(?<![a-z0-9])(?:awesome|interviews?|books|roadmaps?|cheat-?sheets?|tutorials?|"
    r"courses?|learn(?:ing)?|guides?|curriculum|leetcode|questions|resources|"
    r"free-programming|public-apis|system-design|notes|examples|exercises|study|"
    r"handbook|best-practices|bootcamp|skills?|agents|prompts)(?![a-z0-9])|\d+-?days",
    re.IGNORECASE,
)
PROSE_TOPICS = {
    "awesome-list",
    "awesome-lists",
    "books",
    "free-books",
    "tutorial",
    "tutorials",
    "course",
    "courses",
    "roadmap",
    "cheatsheet",
    "cheatsheets",
    "interview-questions",
    "leetcode",
    "agent-skills",
    "prompts",
}


def token():
    found = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if not found:
        sys.exit("set GITHUB_TOKEN or GH_TOKEN for the GitHub API")
    return found


CACHE = None


def get(path, params=None):
    url = f"{API}{path}"
    if params:
        url += "?" + urllib.parse.urlencode(params)
    cached = (
        CACHE / f"{hashlib.sha256(url.encode()).hexdigest()}.json" if CACHE else None
    )
    if cached and cached.exists():
        return json.loads(cached.read_text())
    data = fetch(url)
    if cached:
        cached.write_text(json.dumps(data))
    return data


def fetch(url):
    request = urllib.request.Request(
        url,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token()}",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "rasp-eval",
        },
    )
    for attempt in range(6):
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return json.load(response)
        except (urllib.error.URLError, TimeoutError) as error:
            if (
                isinstance(error, urllib.error.HTTPError)
                and error.code not in (403, 429)
                and error.code < 500
            ):
                raise
            if attempt == 5:
                raise
            headers = error.headers if isinstance(error, urllib.error.HTTPError) else {}
            reset = headers.get("x-ratelimit-reset")
            wait = (
                max(int(reset) - time.time(), 1)
                if reset and headers.get("x-ratelimit-remaining") == "0"
                else 2**attempt * 5
            )
            time.sleep(min(wait, 120))
    raise RuntimeError(url)


def search(language, pages):
    found = []
    for page in range(1, pages + 1):
        data = get(
            "/search/repositories",
            {
                "q": f'language:"{language}" archived:false fork:false mirror:false',
                "sort": "stars",
                "order": "desc",
                "per_page": 100,
                "page": page,
            },
        )
        found.extend(data["items"])
        print(f"searched {language} page {page}", file=sys.stderr, flush=True)
    return found


def prose_reason(repo):
    found = PROSE_NAME.search(re.sub(r"(?<=[a-z])(?=[A-Z])", "-", repo["name"]))
    if found:
        return f"prose: {found.group(0).lower()}"
    topics = sorted(PROSE_TOPICS.intersection(repo.get("topics", [])))
    if topics:
        return f"prose: topic {topics[0]}"
    return None


def too_new(repo, now):
    created = datetime.datetime.fromisoformat(repo["created_at"])
    if (now - created).days < MIN_AGE_DAYS:
        return f"created {created.date()}, under {MIN_AGE_DAYS} days old"
    return None


def code_reason(repo, languages):
    total = sum(languages.values())
    if total < MIN_CODE_BYTES:
        return f"prose: {total:,} code bytes"
    primary = languages.get(repo["language"], 0)
    if primary / total < MIN_PRIMARY_SHARE:
        return f"{repo['language']} is {primary / total:.0%} of the code"
    return None


def excluded(repo):
    if repo.get("archived"):
        return "archived"
    if repo.get("fork"):
        return "fork"
    if repo.get("mirror_url"):
        return "mirror"
    if repo.get("size", 0) > MAX_SIZE_KB:
        return f"{repo['size'] / 1_000_000:.1f} GB"
    return prose_reason(repo) or too_new(repo, datetime.datetime.now(datetime.UTC))


def head(full_name, branch):
    return get(f"/repos/{full_name}/commits/{urllib.parse.quote(branch, safe='')}")[
        "sha"
    ]


def entry(repo, commit, category=None):
    return {
        "name": repo["full_name"],
        "category": category or LANGUAGES.get(repo["language"], "other"),
        "language": repo["language"] or "",
        "stars": repo["stargazers_count"],
        "url": repo["html_url"],
        "commit": commit,
    }


def render(repos):
    lines = []
    for repo in repos:
        lines.append("[[repo]]")
        for key in ("name", "category", "language", "stars", "url", "commit", "group"):
            value = repo[key]
            lines.append(
                f"{key} = {value}"
                if isinstance(value, int)
                else f"{key} = {json.dumps(value)}"
            )
        lines.append("")
    return "\n".join(lines)


def assign_groups(repos):
    count = math.ceil(len(repos) / GROUP_SIZE)
    for index, repo in enumerate(repos):
        repo["group"] = index % count + 1
    return repos


def select(per_language, pages, log):
    current = tomllib.loads(MANIFEST.read_text())["repo"]
    known = {repo["name"].lower() for repo in current}
    kept = []
    for repo in current:
        data = get(f"/repos/{repo['name']}")
        kept.append(
            {
                **entry(data, repo["commit"], repo["category"]),
                "name": repo["name"],
                "url": repo["url"],
            }
        )
    counts = {}
    for repo in kept:
        counts[repo["language"]] = counts.get(repo["language"], 0) + 1
    added = []
    for language in LANGUAGES:
        wanted = per_language - counts.get(language, 0)
        if wanted <= 0:
            log.append(f"{language}: {counts.get(language, 0)} kept, none added")
            continue
        picked = 0
        for repo in search(language, pages):
            if picked >= wanted:
                break
            if repo["full_name"].lower() in known:
                continue
            reason = excluded(repo)
            if not reason:
                reason = code_reason(repo, get(f"/repos/{repo['full_name']}/languages"))
            if reason:
                log.append(
                    f"skip {repo['full_name']} ({language}, {repo['stargazers_count']:,} stars): {reason}"
                )
                continue
            added.append(entry(repo, head(repo["full_name"], repo["default_branch"])))
            print(f"  + {repo['full_name']}", file=sys.stderr, flush=True)
            known.add(repo["full_name"].lower())
            picked += 1
        log.append(f"{language}: {counts.get(language, 0)} kept, {picked} added")
    return assign_groups(
        kept + sorted(added, key=lambda r: (r["category"], -r["stars"]))
    )


def main():
    parser = argparse.ArgumentParser(
        description="Pick the most-starred public repos per language for eval/repos.toml"
    )
    parser.add_argument("--per-language", type=int, default=PER_LANGUAGE)
    parser.add_argument("--pages", type=int, default=2)
    parser.add_argument(
        "--write",
        action="store_true",
        help="write eval/repos.toml instead of printing a summary",
    )
    parser.add_argument("--log", help="write the per-repo decisions to this file")
    parser.add_argument(
        "--cache", help="keep API responses in this folder so a rerun is cheap"
    )
    args = parser.parse_args()
    global CACHE
    if args.cache:
        CACHE = Path(args.cache)
        CACHE.mkdir(parents=True, exist_ok=True)
    log = []
    repos = select(args.per_language, args.pages, log)
    if args.log:
        Path(args.log).write_text("\n".join(log) + "\n")
    by_language = {}
    for repo in repos:
        by_language[repo["language"]] = by_language.get(repo["language"], 0) + 1
    for language, count in sorted(by_language.items(), key=lambda kv: -kv[1]):
        print(f"{count:4}  {language or '(none)'}")
    print(f"{len(repos):4}  total in {max(r['group'] for r in repos)} groups")
    if args.write:
        MANIFEST.write_text(render(repos))


if __name__ == "__main__":
    main()
