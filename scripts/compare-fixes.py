"""Compare rasp lint --fix with the fixes of the official tools on published packages.

usage: compare-fixes.py path/to/rasp [language or package ...]

Needs dart, rubocop and mago: RASP_PARITY_DART, RASP_PARITY_RUBOCOP and RASP_PARITY_MAGO.
"""

import concurrent.futures
import hashlib
import io
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

PUB = "https://pub.dev/api/archives/{}-{}.tar.gz"
GEMS = "https://rubygems.org/downloads/{}-{}.gem"
UBUNTU = "http://archive.ubuntu.com/ubuntu/pool/universe/"

DART = {
    "args": (
        "2.7.0",
        "d0481093c50b1da8910eb0bb301626d4d8eb7284aa739614d2b394ee09e3ea04",
    ),
    "path": (
        "1.9.1",
        "75cca69d1490965be98c73ceaea117e8a04dd21217b37b292c9ddbec0d955bc5",
    ),
    "collection": (
        "1.19.1",
        "2f5709ae4d3d59dd8f7cd309b4e023046b57d8a6c82130785d2b0e5868084e76",
    ),
    "http": (
        "1.7.0",
        "79f17b885a65319586e991fd2a5adaf1cb5d42e2a5c284ed9eb214fb7fa0346c",
    ),
    "shelf": (
        "1.4.3",
        "e75e9cf311d7fd712048038cc17c25199c38536c20330d53e7db058b543d5a48",
    ),
    "yaml": (
        "3.1.4",
        "f67cdd8e07d3c6329146aaef1ba043542b3134c12489f553ca9a7435d1068aea",
    ),
    "petitparser": (
        "7.3.0",
        "e26319313eacfffd9bd6050936e8f737348774320a1413df686c5568abfa14f8",
    ),
    "xml": (
        "7.2.0",
        "e50aca797a31e0cc84de6fad87088c28adc6ea9f0cc41528c4218024e2253f59",
    ),
    "archive": (
        "4.7.1",
        "2fda90592c0afd219c5e285618a98da835cd10df38372666093d25dfe457a2d0",
    ),
}

RUBY = {
    "rack": (
        "3.2.9",
        "8235c1d08f0c461bedcff4413bbeba888173e5b09e1332ae951c98f0ee460dcc",
    ),
    "sinatra": (
        "4.2.2",
        "3a0e63c600eb65d7ad6fa0d597a9533f2870d1862cc63ab7b0f7f0ad449ad42f",
    ),
    "jekyll": (
        "4.4.1",
        "4c1144d857a5b2b80d45b8cf5138289579a9f8136aadfa6dd684b31fe2bc18c1",
    ),
    "rake": (
        "13.4.2",
        "cb825b2bd5f1f8e91ca37bddb4b9aaf345551b4731da62949be002fa89283701",
    ),
    "sidekiq": (
        "8.1.8",
        "27cde03db00d3b683b75225733a37f9b6537ef8067e7b377e216e553d21f9104",
    ),
    "thor": (
        "1.5.0",
        "e3a9e55fe857e44859ce104a84675ab6e8cd59c650a49106a05f55f136425e73",
    ),
    "puma": (
        "8.2.0",
        "236da0618bbdfeca3e386cbe62ec186f712ec6f1227a8569a531392dcd9f8fde",
    ),
    "faraday": (
        "2.17.0",
        "03133b59bf91442cc161eca7300b5c923024d2f67100b651baf584ce3d6c081d",
    ),
    "devise": (
        "5.0.4",
        "d605f2b85854e74e56ee789e2d398702bc2d06e6bcd894717a670a3199c74cc1",
    ),
}

PHP = {
    "composer": (
        "c/composer/composer_2.11.4.orig.tar.xz",
        "56a6cd6148c87baa93f06832c590f90c5679127e65ddc403daf8e9db5929ced2",
    ),
    "phpunit": (
        "p/phpunit/phpunit_13.4.8+ds.orig.tar.xz",
        "ee35f571f362b54d7b1629ad25b57fb2fd88edf88a189b7a9937519c950b789f",
    ),
    "monolog": (
        "p/php-monolog/php-monolog_3.14.0.orig.tar.xz",
        "cf091822081e88a0f49afde9cf37b2209d9d751d58f5d2a581ca875ac5820cbc",
    ),
    "commonmark": (
        "p/php-league-commonmark/php-league-commonmark_2.11.1.orig.tar.xz",
        "020022bd61921434c543cacb1121a24840ea916dad9df008f561cf8534067bbd",
    ),
    "phpmyadmin": (
        "p/phpmyadmin/phpmyadmin_5.2.4~dev~git20261119.f3f112049a+dfsg.orig.tar.xz",
        "3dc9e461e44569eec829f34449eb86cdf09dd2f434f6335fc35b45b26c63dbc1",
    ),
}

DART_OPTIONS = """linter:
  rules:
    - prefer_single_quotes
    - prefer_final_locals
    - unnecessary_new
    - unnecessary_this
    - always_specify_types
    - prefer_const_constructors
    - prefer_const_declarations
    - unnecessary_parenthesis
    - unnecessary_lambdas
    - avoid_redundant_argument_values
"""

ROOT = pathlib.Path(__file__).resolve().parent.parent
SAFE_RULES = (
    (ROOT / "src/tools/php.rs").read_text().split("SAFE_FIXES", 1)[1].split("];", 1)[0]
)


def fetch(url, digest):
    cache = pathlib.Path(tempfile.gettempdir()) / "rasp-compare-fixes"
    cache.mkdir(exist_ok=True)
    path = cache / hashlib.sha256(url.encode()).hexdigest()
    if not path.exists():
        with urllib.request.urlopen(url, timeout=60) as answer:
            path.write_bytes(answer.read())
    data = path.read_bytes()
    found = hashlib.sha256(data).hexdigest()
    if digest and digest != found:
        raise SystemExit(f"{url} has the checksum {found}, not {digest}")
    return data


def unpack(data, target):
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(target, filter="data")


def run(command, folder, **env):
    return subprocess.run(
        command,
        cwd=folder,
        env={**os.environ, "RASP_NO_CACHE": "1", **env},
        capture_output=True,
        text=True,
        timeout=600,
        check=False,
    )


def official_dart(folder):
    return run([os.environ["RASP_PARITY_DART"], "fix", "--apply"], folder)


def official_ruby(folder):
    guard = ROOT / "src/tools/rubocop_literals.rb"
    files = [str(path.relative_to(folder)) for path in sorted(folder.rglob("*.rb"))]
    options = ["--autocorrect", "--force-exclusion", "--format=quiet"]
    return run(
        [os.environ["RASP_PARITY_RUBOCOP"], "--require", guard, *options, *files],
        folder,
    )


def official_php(folder):
    version = ["--php-version=7.4", "--allow-unsupported-php-version"]
    mago = [os.environ["RASP_PARITY_MAGO"], *version, "lint"]
    known = json.loads(run([*mago, "--list-rules", "--json"], folder).stdout)
    rules = ",".join(
        rule["code"] for rule in known if f'"{rule["code"]}"' in SAFE_RULES
    )
    return run([*mago, "--fix", "--only", rules, "."], folder)


def dart(name, folder):
    version, digest = DART[name]
    unpack(fetch(PUB.format(name, version), digest), folder)
    (folder / "analysis_options.yaml").write_text(DART_OPTIONS)
    for pubspec in folder.rglob("pubspec.yaml"):
        kept = pubspec.read_text().splitlines(keepends=True)
        start = next(
            i for i, line in enumerate(kept) if line.startswith("environment:")
        )
        pubspec.write_text(f"name: {name}\n{kept[start]}{kept[start + 1]}")


def ruby(name, folder):
    version, digest = RUBY[name]
    with tarfile.open(
        fileobj=io.BytesIO(fetch(GEMS.format(name, version), digest))
    ) as gem:
        unpack(gem.extractfile("data.tar.gz").read(), folder)
    (folder / ".rubocop.yml").write_text(
        "AllCops:\n  SuggestExtensions: false\n  NewCops: enable\n  TargetRubyVersion: 3.4\n"
    )


def php(name, folder):
    path, digest = PHP[name]
    unpack(fetch(UBUNTU + path, digest), folder)
    for found in [*folder.rglob("mago.toml"), *folder.rglob("composer.json")]:
        found.unlink()


LANGUAGES = {
    "dart": (DART, dart, official_dart, ".dart", "RASP_DART", "RASP_PARITY_DART"),
    "ruby": (RUBY, ruby, official_ruby, ".rb", "RASP_RUBOCOP", "RASP_PARITY_RUBOCOP"),
    "php": (PHP, php, official_php, ".php", "RASP_MAGO", "RASP_PARITY_MAGO"),
}


def texts(folder, suffix):
    return {
        path.relative_to(folder): path.read_bytes()
        for path in folder.rglob(f"*{suffix}")
        if path.is_file() and not path.is_symlink() and "vendor" not in path.parts
    }


def compare(rasp, language, name):
    _, prepare, official, suffix, variable, tool = LANGUAGES[language]
    with tempfile.TemporaryDirectory(prefix="rasp compare ") as scratch:
        scratch = pathlib.Path(scratch).resolve()
        ours, theirs = scratch / "ours", scratch / "theirs"
        ours.mkdir()
        prepare(name, ours)
        shutil.copytree(ours, theirs, symlinks=True)
        before = texts(ours, suffix)
        said = run([rasp, "lint", "--fix", "."], ours, **{variable: os.environ[tool]})
        tool_said = official(theirs)
        if tool_said.returncode not in (0, 1):
            raise SystemExit(
                f"{language} {name}: the tool failed: {tool_said.stderr[-500:]}"
            )
        got, wanted = texts(ours, suffix), texts(theirs, suffix)
        fixed = sum(wanted[path] != text for path, text in before.items())
        other = [path for path in before if got[path] != wanted[path]]
        run([rasp, "lint", "--fix", "."], ours, **{variable: os.environ[tool]})
        last = texts(ours, suffix)
        again = sum(last[path] != text for path, text in got.items())
        keep = os.environ.get("KEEP")
        if keep and other:
            for side in (ours, theirs):
                shutil.copytree(
                    side, pathlib.Path(keep) / name / side.name, dirs_exist_ok=True
                )
        warnings = [line for line in said.stderr.splitlines() if "could not" in line]
        return language, name, len(before), fixed, other, again, warnings


def main():
    rasp = str(pathlib.Path(sys.argv[1]).resolve())
    chosen = sys.argv[2:]
    jobs = [
        (language, name)
        for language, (packages, *_) in LANGUAGES.items()
        for name in packages
        if not chosen or language in chosen or name in chosen
    ]
    different = 0
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for result in pool.map(lambda job: compare(rasp, *job), jobs):
            language, name, files, fixed, other, again, warnings = result
            different += len(other) + again + (not fixed)
            print(
                f"{language:5}{name:12}{files:6} files {fixed:5} fixed by the tool"
                f" {len(other):4} different {again:4} changed by a second run",
                flush=True,
            )
            for line in [*map(str, other[:5]), *warnings[:3]]:
                print(f"      {line}")
    sys.exit(1 if different else 0)


if __name__ == "__main__":
    main()
