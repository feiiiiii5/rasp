import argparse
import glob
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from dataclasses import dataclass, field
from pathlib import Path

REPO = "pulkitxm/rasp"
NPM = "@pulkitxm/rasp"
PYPI = "rasp-cli"
CRATE = "rasp-cli"
AGENT = "rasp-install-check (https://github.com/pulkitxm/rasp)"
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
TOKEN = os.environ.pop("RASP_CHECK_TOKEN", "")
MANIFEST_TYPES = (
    "application/vnd.oci.image.index.v1+json",
    "application/vnd.oci.image.manifest.v1+json",
    "application/vnd.docker.distribution.manifest.list.v2+json",
    "application/vnd.docker.distribution.manifest.v2+json",
)
RUNNERS = {
    "linux": "ubuntu-latest",
    "macos": "macos-latest",
    "windows": "windows-latest",
}

DEMO = {
    "package.json": '{\n  "name": "demo",\n  "private": true\n}\n',
    "README.md": "# demo\n\n<<<<<<< HEAD\none\n=======\ntwo\n>>>>>>> other\n",
    "src/index.js": "const answer=42\ndebugger\nconsole.log(answer)\n",
}
EXPECTED = (
    (("check",), 1, "conflict-markers"),
    (("fmt", "--check"), 1, "index.js"),
    (("lint",), 0, "no-debugger"),
)


class Unavailable(Exception):
    pass


@dataclass
class Installed:
    command: list
    size: int
    env: dict = field(default_factory=dict)


def fetch(url, headers=None):
    request = urllib.request.Request(
        url, headers={"User-Agent": AGENT, **(headers or {})}
    )
    for attempt in range(4):
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.read().decode()
        except urllib.error.HTTPError as error:
            if error.code in (404, 410):
                return None
            if (error.code != 429 and error.code < 500) or attempt == 3:
                raise
        except urllib.error.URLError:
            if attempt == 3:
                raise
        time.sleep(10 * (attempt + 1))
    return None


def fetch_json(url, headers=None):
    text = fetch(url, headers)
    return json.loads(text) if text else None


def run(command, env=None, cwd=None, capture=False):
    merged = {**os.environ, **(env or {})}
    return subprocess.run(
        [str(part) for part in command],
        env=merged,
        cwd=cwd,
        check=not capture,
        capture_output=capture,
        text=capture,
        encoding="utf-8" if capture else None,
        errors="replace" if capture else None,
    )


def shell(script, env=None):
    if WINDOWS:
        run(
            [
                "pwsh",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$ErrorActionPreference = 'Stop'\n"
                + script
                + "\nif ($LASTEXITCODE) { exit $LASTEXITCODE }",
            ],
            env,
        )
    else:
        run(["bash", "-euo", "pipefail", "-c", script], env)


def tool(name):
    found = shutil.which(name)
    if not found:
        raise RuntimeError(f"{name} is not on this runner")
    return found


def size_of(path):
    path = Path(path)
    if path.is_file():
        return path.stat().st_size
    seen = set()
    total = 0
    for root, directories, files in os.walk(path):
        directories[:] = [
            d for d in directories if not os.path.isjunction(Path(root) / d)
        ]
        for name in files:
            entry = Path(root) / name
            if entry.is_symlink():
                continue
            stat = entry.stat()
            if (stat.st_dev, stat.st_ino) in seen:
                continue
            seen.add((stat.st_dev, stat.st_ino))
            total += stat.st_size
    return total


def parse(version):
    return tuple(int(part) for part in re.findall(r"\d+", version)[:3])


def github_release(version):
    headers = {"Accept": "application/vnd.github+json"}
    if TOKEN:
        headers["Authorization"] = f"Bearer {TOKEN}"
    data = fetch_json(
        f"https://api.github.com/repos/{REPO}/releases/tags/v{version}", headers
    )
    return version if data and not data.get("draft") else None


def npm_version(version):
    data = fetch_json(f"https://registry.npmjs.org/{NPM.replace('/', '%2f')}/{version}")
    return data and data.get("version")


def pypi_version(version):
    data = fetch_json(f"https://pypi.org/pypi/{PYPI}/{version}/json")
    return data and data["info"]["version"]


def crates_version(version):
    data = fetch_json(f"https://crates.io/api/v1/crates/{CRATE}/{version}")
    return data and data["version"]["num"]


def tap_version(_version):
    text = fetch(
        "https://raw.githubusercontent.com/pulkitxm/homebrew-tap/HEAD/Formula/rasp.rb"
    )
    found = text and re.search(r"/releases/download/v([^/]+)/", text)
    return found and found.group(1)


def docker_hub_version(version):
    data = fetch_json(
        f"https://hub.docker.com/v2/repositories/pulkitxm/rasp/tags/{version}"
    )
    return data and data.get("name")


def ghcr_version(version):
    token = fetch_json("https://ghcr.io/token?scope=repository:pulkitxm/rasp:pull")[
        "token"
    ]
    accept = ", ".join(MANIFEST_TYPES)
    found = fetch(
        f"https://ghcr.io/v2/pulkitxm/rasp/manifests/{version}",
        {"Authorization": f"Bearer {token}", "Accept": accept},
    )
    return version if found else None


def winget_version(version):
    found = fetch(
        f"https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/p/Pulkitxm/Rasp/{version}/Pulkitxm.Rasp.yaml"
    )
    return version if found else None


def scoop_version(_version):
    data = fetch_json(
        "https://raw.githubusercontent.com/pulkitxm/scoop-bucket/HEAD/bucket/rasp.json"
    )
    return data and data.get("version")


def chocolatey_version(version):
    text = fetch(
        f"https://community.chocolatey.org/api/v2/Packages(Id='rasp',Version='{version}')"
    )
    if not text or re.search(r"<d:IsApproved[^>]*>false<", text):
        return None
    return version


def aur_version(_version):
    data = fetch_json("https://aur.archlinux.org/rpc/v5/info?arg[]=rasp-bin")
    results = data["results"] if data else []
    return results[0]["Version"].split("-")[0] if results else None


def snap_version(_version):
    data = fetch_json(
        "https://api.snapcraft.io/v2/snaps/info/rasp?fields=version",
        {"Snap-Device-Series": "16"},
    )
    for entry in (data or {}).get("channel-map", []):
        channel = entry["channel"]
        if channel["name"] == "stable" and channel["architecture"] == "amd64":
            return entry["version"]
    return None


def ppa_version(version):
    data = fetch_json(
        "https://api.launchpad.net/1.0/~pulkitxm/+archive/ubuntu/rasp"
        "?ws.op=getPublishedSources&source_name=rasp&status=Published"
    )
    versions = [
        entry["source_package_version"] for entry in (data or {}).get("entries", [])
    ]
    return version if any(v.startswith(f"{version}-") for v in versions) else None


def conda_version(version):
    data = fetch_json("https://api.anaconda.org/package/conda-forge/rasp")
    return version if data and version in data.get("versions", []) else None


def install_script(version, root, _demo):
    env = {"RASP_VERSION": f"v{version}", "RASP_INSTALL_DIR": str(root)}
    if WINDOWS:
        shell("irm https://rasp.pulkit.page/install.ps1 | iex", env)
    else:
        shell("curl -fsSL https://rasp.pulkit.page/install.sh | sh", env)
    return Installed([root / f"rasp{EXE}"], size_of(root))


def npm_global(version, root, _demo):
    run(
        [
            tool("npm"),
            "install",
            "--global",
            "--no-fund",
            "--no-audit",
            "--prefix",
            root,
            f"{NPM}@{version}",
        ]
    )
    binary = root / "rasp.cmd" if WINDOWS else root / "bin" / "rasp"
    return Installed([binary], size_of(root))


def npx(version, root, _demo):
    env = {"npm_config_cache": str(root)}
    command = [tool("npx"), "--yes", f"{NPM}@{version}"]
    run([*command, "--version"], env)
    return Installed(command, size_of(root), env)


def pipx(version, root, _demo):
    env = {"PIPX_HOME": str(root / "home"), "PIPX_BIN_DIR": str(root / "bin")}
    run([tool("pipx"), "install", f"{PYPI}=={version}"], env)
    return Installed([root / "bin" / f"rasp{EXE}"], size_of(root), env)


def uv_tool(version, root, _demo):
    env = {"UV_TOOL_DIR": str(root / "tools"), "UV_TOOL_BIN_DIR": str(root / "bin")}
    run([tool("uv"), "tool", "install", f"{PYPI}=={version}"], env)
    return Installed([root / "bin" / f"rasp{EXE}"], size_of(root))


def cargo_install(version, root, _demo):
    run(
        [
            tool("cargo"),
            "install",
            "--locked",
            "--version",
            version,
            "--root",
            root,
            CRATE,
        ]
    )
    return Installed([root / "bin" / f"rasp{EXE}"], size_of(root))


def prepare_binstall():
    if WINDOWS:
        shell(
            "Set-ExecutionPolicy Unrestricted -Scope Process\n"
            'iex (iwr "https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.ps1").Content'
        )
    else:
        shell(
            "curl -fsSL https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash"
        )


def cargo_binstall(version, root, _demo):
    run(
        [
            tool("cargo"),
            "binstall",
            "--no-confirm",
            "--disable-strategies",
            "compile",
            "--root",
            root,
            f"{CRATE}@{version}",
        ]
    )
    return Installed([root / "bin" / f"rasp{EXE}"], size_of(root))


def brew():
    return shutil.which("brew") or tool("/home/linuxbrew/.linuxbrew/bin/brew")


def homebrew(_version, _root, _demo):
    env = {
        "HOMEBREW_NO_AUTO_UPDATE": "1",
        "HOMEBREW_NO_INSTALL_CLEANUP": "1",
        "HOMEBREW_NO_ANALYTICS": "1",
    }
    run([brew(), "install", "pulkitxm/tap/rasp"], env)
    prefix = run([brew(), "--prefix"], capture=True).stdout.strip()
    cellar = run([brew(), "--cellar", "rasp"], capture=True).stdout.strip()
    return Installed([Path(prefix) / "bin" / "rasp"], size_of(cellar))


def unpacked_size(reference):
    created = run(["docker", "create", reference], capture=True)
    if created.returncode:
        raise RuntimeError(
            f"docker create {reference} failed: {created.stderr.strip()}"
        )
    container_id = created.stdout.strip()
    try:
        with (
            subprocess.Popen(
                ["docker", "export", container_id], stdout=subprocess.PIPE
            ) as exporting,
            tarfile.open(fileobj=exporting.stdout, mode="r|") as files,
        ):
            total = sum(member.size for member in files if member.isfile())
        if exporting.returncode:
            raise RuntimeError(
                f"docker export {reference} exited {exporting.returncode}"
            )
    finally:
        run(["docker", "rm", container_id], capture=True)
    return total


def container(image):
    def install(version, _root, demo):
        reference = f"{image}:{version}"
        run(["docker", "pull", "--quiet", reference])
        return Installed(
            ["docker", "run", "--rm", "-v", f"{demo}:/work", "-w", "/work", reference],
            unpacked_size(reference),
        )

    return install


def archive_target():
    machine = platform.machine().lower()
    arch = "aarch64" if machine in ("arm64", "aarch64") else "x86_64"
    if WINDOWS:
        return "rasp-x86_64-pc-windows-msvc.zip"
    if sys.platform == "darwin":
        return f"rasp-{arch}-apple-darwin.tar.xz"
    return f"rasp-{arch}-unknown-linux-musl.tar.xz"


def release_archive(version, root, _demo):
    asset = archive_target()
    base = f"https://github.com/{REPO}/releases/download/v{version}"
    downloads = root.parent / f"{root.name}-download"
    downloads.mkdir(parents=True, exist_ok=True)
    archive = downloads / asset
    urllib.request.urlretrieve(f"{base}/{asset}", archive)
    sums = fetch(f"{base}/SHA256SUMS") or ""
    expected = next(
        (line.split()[0] for line in sums.splitlines() if line.split()[-1:] == [asset]),
        None,
    )
    if not expected:
        raise RuntimeError(f"SHA256SUMS has no line for {asset}")
    actual = hashlib.sha256(archive.read_bytes()).hexdigest()
    if actual != expected:
        raise RuntimeError(f"{asset} has SHA-256 {actual}, SHA256SUMS says {expected}")
    print(f"{asset}: SHA-256 matches SHA256SUMS")
    root.mkdir(parents=True, exist_ok=True)
    if asset.endswith(".zip"):
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(root)
    else:
        with tarfile.open(archive) as bundle:
            bundle.extractall(root, filter="data")
    binary = next(root.rglob(f"rasp{EXE}"))
    return Installed([binary], size_of(root))


def action(_version, _root, _demo):
    binary = Path(os.environ["RASP_ACTION_PATH"])
    return Installed([binary], size_of(binary))


def winget(version, _root, _demo):
    run(
        [
            tool("winget"),
            "install",
            "--id",
            "Pulkitxm.Rasp",
            "--exact",
            "--version",
            version,
            "--accept-source-agreements",
            "--accept-package-agreements",
            "--disable-interactivity",
        ]
    )
    local = Path(os.environ["LOCALAPPDATA"]) / "Microsoft" / "WinGet"
    size = sum(
        size_of(path) for path in glob.glob(str(local / "Packages" / "Pulkitxm.Rasp_*"))
    )
    return Installed([local / "Links" / "rasp.exe"], size)


def prepare_scoop():
    shell(
        'irm get.scoop.sh -OutFile "$env:RUNNER_TEMP\\scoop.ps1"\n'
        '& "$env:RUNNER_TEMP\\scoop.ps1" -RunAsAdmin\n'
        '$env:Path = "$HOME\\scoop\\shims;$env:Path"\n'
        "scoop bucket add pulkitxm https://github.com/pulkitxm/scoop-bucket"
    )


def scoop(_version, _root, _demo):
    shell('$env:Path = "$HOME\\scoop\\shims;$env:Path"\nscoop install pulkitxm/rasp')
    home = Path.home() / "scoop"
    return Installed([home / "shims" / "rasp.exe"], size_of(home / "apps" / "rasp"))


def chocolatey(version, _root, _demo):
    run(
        [
            tool("choco"),
            "install",
            "rasp",
            "--version",
            version,
            "--yes",
            "--no-progress",
        ]
    )
    base = Path(os.environ["ChocolateyInstall"])
    return Installed([base / "bin" / "rasp.exe"], size_of(base / "lib" / "rasp"))


def aur(_version, _root, _demo):
    shell(
        "id builder >/dev/null 2>&1 || useradd -m builder\n"
        "echo 'builder ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/builder\n"
        "su builder -c 'git clone -q https://aur.archlinux.org/rasp-bin.git ~/rasp-bin && cd ~/rasp-bin && makepkg -si --noconfirm'"
    )
    files = run(["pacman", "-Qlq", "rasp-bin"], capture=True).stdout.split()
    return Installed(
        [Path("/usr/bin/rasp")], sum(size_of(f) for f in files if Path(f).is_file())
    )


def snap(_version, _root, _demo):
    run(["sudo", "snap", "install", "rasp"])
    return Installed(
        [Path("/snap/bin/rasp")],
        sum(size_of(f) for f in glob.glob("/var/lib/snapd/snaps/rasp_*.snap")),
    )


def ppa(_version, _root, _demo):
    shell("sudo add-apt-repository -y ppa:pulkitxm/rasp\nsudo apt-get install -y rasp")
    kib = run(
        ["dpkg-query", "-W", "-f", "${Installed-Size}", "rasp"], capture=True
    ).stdout.strip()
    return Installed([Path("/usr/bin/rasp")], int(kib) * 1024)


def conda(version, root, _demo):
    base = Path(os.environ.get("CONDA") or tool("conda")).resolve()
    executable = (
        base
        if base.is_file()
        else base / ("Scripts/conda.exe" if WINDOWS else "bin/conda")
    )
    run(
        [
            executable,
            "create",
            "--yes",
            "--quiet",
            "--prefix",
            root,
            "--channel",
            "conda-forge",
            f"rasp={version}",
        ]
    )
    binary = root / "Library" / "bin" / "rasp.exe" if WINDOWS else root / "bin" / "rasp"
    return Installed([binary], size_of(root))


@dataclass
class Channel:
    id: str
    name: str
    store: bool
    systems: tuple
    probe: object
    install: object
    prepare: object = None
    latest_only: bool = False
    job: str = "check"


CHANNELS = [
    Channel(
        "install-script",
        "install script",
        False,
        ("linux", "macos", "windows"),
        github_release,
        install_script,
    ),
    Channel(
        "npm",
        "npm install -g",
        False,
        ("linux", "macos", "windows"),
        npm_version,
        npm_global,
    ),
    Channel("npx", "npx", False, ("linux", "macos", "windows"), npm_version, npx),
    Channel("pipx", "pipx", False, ("linux", "macos", "windows"), pypi_version, pipx),
    Channel(
        "uv-tool",
        "uv tool",
        False,
        ("linux", "macos", "windows"),
        pypi_version,
        uv_tool,
    ),
    Channel(
        "cargo-install",
        "cargo install",
        False,
        ("linux", "macos", "windows"),
        crates_version,
        cargo_install,
    ),
    Channel(
        "cargo-binstall",
        "cargo binstall",
        False,
        ("linux", "macos", "windows"),
        crates_version,
        cargo_binstall,
        prepare_binstall,
    ),
    Channel(
        "homebrew",
        "Homebrew tap",
        False,
        ("linux", "macos"),
        tap_version,
        homebrew,
        latest_only=True,
    ),
    Channel(
        "docker-hub",
        "Docker Hub",
        False,
        ("linux",),
        docker_hub_version,
        container("docker.io/pulkitxm/rasp"),
    ),
    Channel(
        "ghcr",
        "GHCR",
        False,
        ("linux",),
        ghcr_version,
        container("ghcr.io/pulkitxm/rasp"),
    ),
    Channel(
        "release-archive",
        "release archive",
        False,
        ("linux", "macos", "windows"),
        github_release,
        release_archive,
    ),
    Channel(
        "action",
        "GitHub Action",
        False,
        ("linux", "macos", "windows"),
        github_release,
        action,
    ),
    Channel("winget", "WinGet", True, ("windows",), winget_version, winget),
    Channel(
        "scoop",
        "Scoop",
        True,
        ("windows",),
        scoop_version,
        scoop,
        prepare_scoop,
        latest_only=True,
    ),
    Channel(
        "chocolatey", "Chocolatey", True, ("windows",), chocolatey_version, chocolatey
    ),
    Channel(
        "aur", "AUR", True, ("linux",), aur_version, aur, latest_only=True, job="aur"
    ),
    Channel("snap", "Snap", True, ("linux",), snap_version, snap, latest_only=True),
    Channel("ppa", "Launchpad PPA", True, ("linux",), ppa_version, ppa),
    Channel(
        "conda-forge", "conda-forge", True, ("linux", "windows"), conda_version, conda
    ),
]
BY_ID = {channel.id: channel for channel in CHANNELS}


def write_demo(directory):
    for name, text in DEMO.items():
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")


def verify(installed, version, demo):
    shown = run([*installed.command, "--version"], installed.env, demo, capture=True)
    if shown.stdout.strip() != f"rasp {version}":
        raise RuntimeError(
            f"--version printed {shown.stdout.strip()!r}, expected 'rasp {version}'"
        )
    checks = []
    for args, code, marker in EXPECTED:
        result = run([*installed.command, *args], installed.env, demo, capture=True)
        output = result.stdout + result.stderr
        checks.append(
            {
                "command": f"rasp {' '.join(args)}",
                "exit": result.returncode,
                "expected": code,
            }
        )
        if result.returncode != code:
            raise RuntimeError(
                f"rasp {' '.join(args)} exited {result.returncode}, expected {code}"
            )
        if marker not in output:
            raise RuntimeError(f"rasp {' '.join(args)} did not report {marker}")
    return checks


def judge(channel, version, served):
    if served == version:
        return None
    if served and channel.latest_only and parse(served) > parse(version):
        return "skip", f"serves only {served}"
    suffix = f" (it serves {served})" if served else ""
    if channel.store:
        return "skip", f"not published yet{suffix}"
    return "fail", f"{version} is not published{suffix}"


def check(channel, system, version, scratch):
    result = {
        "channel": channel.name,
        "id": channel.id,
        "os": system,
        "store": channel.store,
        "version": version,
        "served": None,
        "status": "fail",
        "detail": "",
        "install_s": None,
        "size_bytes": None,
        "checks": [],
    }
    try:
        result["served"] = channel.probe(version)
        verdict = judge(channel, version, result["served"])
        if verdict:
            result["status"], result["detail"] = verdict
            return result
        if channel.prepare:
            channel.prepare()
        root = scratch / "install"
        demo = scratch / "demo"
        demo.mkdir(parents=True, exist_ok=True)
        write_demo(demo)
        started = float(os.environ.get("RASP_INSTALL_STARTED") or time.time())
        installed = channel.install(version, root, demo)
        result["install_s"] = round(time.time() - started, 1)
        result["size_bytes"] = installed.size
        result["checks"] = verify(installed, version, demo)
        result["status"] = "pass"
    except (
        subprocess.CalledProcessError,
        RuntimeError,
        OSError,
        StopIteration,
        KeyError,
        TypeError,
        ValueError,
    ) as error:
        result["detail"] = str(error) or type(error).__name__
    return result


def result_path(out, channel_id, system):
    return Path(out) / f"{channel_id}-{system}.json"


def matrix_entries(job):
    return [
        {
            "channel": channel.id,
            "name": channel.name,
            "os": system,
            "runner": RUNNERS[system],
        }
        for channel in CHANNELS
        if channel.job == job
        for system in channel.systems
    ]


def cmd_matrix(args):
    print(json.dumps({"include": matrix_entries(args.job)}))


def cmd_run(args):
    channel = BY_ID[args.channel]
    scratch = (
        Path(os.environ.get("RUNNER_TEMP") or Path.cwd() / "scratch")
        / f"install-check-{channel.id}"
    )
    shutil.rmtree(scratch, ignore_errors=True)
    scratch.mkdir(parents=True)
    result = check(channel, args.os, args.version.removeprefix("v"), scratch)
    out = result_path(args.out, channel.id, args.os)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(result, indent=1) + "\n")
    print(json.dumps(result, indent=1))
    if result["status"] == "skip":
        print(f"::notice::{channel.name} on {args.os}: {result['detail']}")
    elif result["status"] == "fail":
        print(f"::error::{channel.name} on {args.os}: {result['detail']}")
        return 1
    return 0


def cmd_ensure(args):
    channel = BY_ID[args.channel]
    out = result_path(args.out, channel.id, args.os)
    if out.exists():
        return 0
    out.parent.mkdir(parents=True, exist_ok=True)
    result = {
        "channel": channel.name,
        "id": channel.id,
        "os": args.os,
        "store": channel.store,
        "version": args.version.removeprefix("v"),
        "served": None,
        "status": "fail",
        "detail": "the job failed before the install check ran",
        "install_s": None,
        "size_bytes": None,
        "checks": [],
    }
    out.write_text(json.dumps(result, indent=1) + "\n")
    return 0


def megabytes(value):
    return "" if value is None else f"{value / 1_000_000:.1f} MB"


def seconds(value):
    return "" if value is None else f"{value:.1f} s"


def markdown(results, version, url):
    order = {channel.id: index for index, channel in enumerate(CHANNELS)}
    systems = list(RUNNERS)
    rows = sorted(
        results, key=lambda r: (order.get(r["id"], len(order)), systems.index(r["os"]))
    )
    counts = {
        status: sum(r["status"] == status for r in rows)
        for status in ("pass", "skip", "fail")
    }
    lines = [
        f"Install check of rasp {version}: {counts['pass']} passed, {counts['skip']} skipped, {counts['fail']} failed ({url})",
        "",
        "| channel | OS | version | install | size | status |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for r in rows:
        status = r["status"] if not r["detail"] else f"{r['status']}: {r['detail']}"
        lines.append(
            f"| {r['channel']} | {r['os']} | {r['served'] or ''} | {seconds(r['install_s'])} | {megabytes(r['size_bytes'])} | {status} |"
        )
    return "\n".join(lines) + "\n"


def cmd_report(args):
    results = [
        json.loads(p.read_text()) for p in sorted(Path(args.results).rglob("*.json"))
    ]
    if not results:
        raise SystemExit("no results to report")
    version = args.version.removeprefix("v")
    url = os.environ.get("RUN_URL", "")
    text = markdown(results, version, url)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / "install-check.md").write_text(text)
    (out / "install-check.json").write_text(
        json.dumps({"version": version, "run": url, "results": results}, indent=1)
        + "\n"
    )
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(text)
    return 0


def self_test():
    for job in ("check", "aur"):
        listed = {(entry["channel"], entry["os"]) for entry in matrix_entries(job)}
        wanted = {
            (c.id, system) for c in CHANNELS if c.job == job for system in c.systems
        }
        assert listed == wanted, f"{job} matrix lists {sorted(listed ^ wanted)} wrongly"
    assert all(system in RUNNERS for c in CHANNELS for system in c.systems)
    npm, homebrew, winget, snap = (
        BY_ID[i] for i in ("npm", "homebrew", "winget", "snap")
    )
    cases = [
        (npm, "0.1.4", "0.1.4", None),
        (npm, "0.1.4", None, ("fail", "0.1.4 is not published")),
        (homebrew, "0.1.4", "0.1.5", ("skip", "serves only 0.1.5")),
        (
            homebrew,
            "0.1.5",
            "0.1.4",
            ("fail", "0.1.5 is not published (it serves 0.1.4)"),
        ),
        (winget, "0.1.4", None, ("skip", "not published yet")),
        (snap, "0.1.5", "0.1.4", ("skip", "not published yet (it serves 0.1.4)")),
        (snap, "0.1.4", "0.1.10", ("skip", "serves only 0.1.10")),
    ]
    for channel, version, served, verdict in cases:
        got = judge(channel, version, served)
        assert got == verdict, (
            f"{channel.name} {version} served {served}: {got}, expected {verdict}"
        )
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        write_demo(scratch / "demo")
        assert sorted(
            p.relative_to(scratch / "demo").as_posix()
            for p in (scratch / "demo").rglob("*")
            if p.is_file()
        ) == sorted(DEMO)
        cmd_ensure(
            argparse.Namespace(
                channel="ghcr", os="linux", version="v0.1.4", out=scratch / "results"
            )
        )
        ensured = json.loads(
            result_path(scratch / "results", "ghcr", "linux").read_text()
        )
        assert ensured["status"] == "fail" and ensured["version"] == "0.1.4"
    rows = [
        {
            "channel": "npx",
            "id": "npx",
            "os": "windows",
            "served": "0.1.4",
            "status": "pass",
            "detail": "",
            "install_s": 3.04,
            "size_bytes": 110_000_000,
        },
        {
            "channel": "WinGet",
            "id": "winget",
            "os": "windows",
            "served": None,
            "status": "skip",
            "detail": "not published yet",
            "install_s": None,
            "size_bytes": None,
        },
        {
            "channel": "npx",
            "id": "npx",
            "os": "linux",
            "served": None,
            "status": "fail",
            "detail": "0.1.4 is not published",
            "install_s": None,
            "size_bytes": None,
        },
    ]
    table = markdown(rows, "0.1.4", "run").splitlines()
    assert table[0].startswith(
        "Install check of rasp 0.1.4: 1 passed, 1 skipped, 1 failed"
    ), table[0]
    assert table[4] == "| npx | linux |  |  |  | fail: 0.1.4 is not published |", table[
        4
    ]
    assert table[5] == "| npx | windows | 0.1.4 | 3.0 s | 110.0 MB | pass |", table[5]
    assert table[6] == "| WinGet | windows |  |  |  | skip: not published yet |", table[
        6
    ]
    print(
        f"install check self-test: {len(CHANNELS)} channels, {len(cases)} verdicts, table and results pass"
    )
    return 0


def cmd_self_test(_args):
    return self_test()


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(required=True)
    matrix = sub.add_parser("matrix")
    matrix.add_argument("--job", default="check")
    matrix.set_defaults(func=cmd_matrix)
    for name, func in (("run", cmd_run), ("ensure", cmd_ensure)):
        command = sub.add_parser(name)
        command.add_argument("--channel", required=True, choices=list(BY_ID))
        command.add_argument("--os", required=True, choices=list(RUNNERS))
        command.add_argument("--version", required=True)
        command.add_argument("--out", required=True)
        command.set_defaults(func=func)
    report = sub.add_parser("report")
    report.add_argument("--results", required=True)
    report.add_argument("--version", required=True)
    report.add_argument("--out", required=True)
    report.set_defaults(func=cmd_report)
    sub.add_parser("self-test").set_defaults(func=cmd_self_test)
    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
