"""Lints the packages that a change touches, for both systems, before a push (Python 3.11+).

    python tools/blood/lint_touched.py PACKAGE .. --against REF

GitHub lints the whole workspace with the pinned kit and refuses a warning that toolchain/lint-warnings.txt does not list. This asks the
same linter the same question about the named packages alone, which takes seconds. On Windows it runs in WSL: the sources go there through
a pipe, and the kit is unpacked once for each pin. Exit 1 names each new warning with its line. Where no Linux is at hand it says
`not run here` and ends with 0, for GitHub asks again.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

import blood
import graph
import join
import lint_warnings

TARGETS = ("linux", "windows")
READERS = 16
LINUX = ["wsl", "--exec"]


def fetched_kit():
    """The folder with the archive of the pinned kit, fetched from our release unless it is here."""
    pin = blood.pinned()[0]
    folder = blood.shared() / "kits"
    archive = folder / pin["archive"]
    if not (archive.is_file() and blood.sha256(archive) == pin["sha256"]):
        folder.mkdir(parents=True, exist_ok=True)
        origin = subprocess.run(["git", "remote", "get-url", "origin"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
        place = origin.removesuffix(".git").replace("git@github.com:", "https://github.com/")
        with urllib.request.urlopen(f"{place}/releases/download/{pin['tag']}/{pin['archive']}", timeout=120) as answer, tempfile.NamedTemporaryFile(dir=folder, delete=False) as part:
            shutil.copyfileobj(answer, part)
        os.replace(part.name, archive)
    return folder


def packed_sources():
    """A tar of everything the linter reads: what Git sees of the workspace's sources, and the joined files."""
    listed = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", "-z", "--", "pkg/*.blood", "apps/*.blood", "workspace.blood", "package.blood", "package.lock", "blood-lint.json"], cwd=ROOT, capture_output=True, text=True, encoding="utf-8", check=True).stdout
    names = sorted({*filter(None, listed.split("\0")), *(f"pkg/{os.path.normpath(name)}".replace(os.sep, "/") for name in join.JOINED if name.endswith(".blood"))})

    def read(name):
        try:
            return (ROOT / name).read_bytes()
        except FileNotFoundError:
            return None

    packed = io.BytesIO()
    with ThreadPoolExecutor(READERS) as pool, tarfile.open(fileobj=packed, mode="w") as files:
        for name, data in zip(names, pool.map(read, names)):
            if data is not None:
                member = tarfile.TarInfo(name)
                member.size = len(data)
                files.addfile(member, io.BytesIO(data))
    return packed.getvalue()


def ask(kit, workspace, packages):
    """What the linter says for each system: its exit code, its report and its other words."""
    def one(target):
        done = subprocess.run([kit / "lint", "--target", target, "--json", *packages], cwd=workspace, capture_output=True, encoding="utf-8", errors="replace")
        return done.returncode, done.stdout, done.stderr

    with ThreadPoolExecutor(len(TARGETS)) as pool:
        return dict(zip(TARGETS, pool.map(one, TARGETS)))


def inside(archives, packages):
    """The Linux side of a question from Windows: the sources stand on the first stream, the answers go to the second. The kit's place is
    named before anything asks for it, because Git cannot read a worktree of Windows here."""
    kits = Path.home() / ".cache" / "battleplan" / "kits"
    os.environ["BATTLEPLAN_BLOOD_KIT"] = str(kits)
    os.environ["BATTLEPLAN_BLOOD_KIT"] = str(kits / blood.pinned()[0]["toolchain"][:16])
    kit = blood.install(archives)
    with tempfile.TemporaryDirectory() as folder:
        with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as files:
            files.extractall(folder, filter="data")
        json.dump(ask(kit, folder, packages), sys.stdout)


def answers(packages):
    """What the linter says for each system, or the reason why nobody can be asked here."""
    join.join(ROOT / "pkg")
    if sys.platform == "linux":
        try:
            kit = blood.toolchain()
        except blood.Refused as refusal:
            return None, str(refusal)
        return ask(kit, ROOT, packages), None
    if not shutil.which(LINUX[0]):
        return None, "no WSL"
    places = subprocess.run([*LINUX, "wslpath", "-a", Path(__file__).resolve().as_posix()], capture_output=True, text=True), subprocess.run([*LINUX, "wslpath", "-a", fetched_kit().as_posix()], capture_output=True, text=True)
    if any(place.returncode for place in places):
        return None, "WSL has no Linux"
    script, archives = (place.stdout.strip() for place in places)
    done = subprocess.run([*LINUX, "python3", "-B", script, "--inside", archives, *packages], input=packed_sources(), capture_output=True)
    if done.returncode:
        raise SystemExit(f"The linter could not be asked in WSL:\n{done.stderr.decode('utf-8', 'replace')}")
    return json.loads(done.stdout), None


def judge(said, packages, base):
    """Prints what GitHub would refuse of the packages, for each system. 0 when nothing is."""
    found = graph.packages(ROOT)
    names = {found_package.name for found_package in found.values() if found_package.folder in packages}
    ours = lambda counted: type(counted)({key: count for key, count in counted.items() if graph.owner(found, key[0]) in names or not (ROOT / key[0]).is_file()})
    listed = lint_warnings.counts(lint_warnings.LIST.read_text(encoding="utf-8"))
    prior, listed, wrong = ours(lint_warnings.listed_at(base, listed)), ours(listed), 0
    for target in TARGETS:
        code, report, words = said[target]
        print(f"== {target}", flush=True)
        report = lint_warnings.complete(code, report)
        if report is None:
            print(words, file=sys.stderr)
            wrong = 1
            continue
        met = lint_warnings.warnings(report)
        for item in report["findings"]:
            key = item["file"], item["rule"]
            if item["severity"] == "warning" and met[key] > listed[key]:
                print(lint_warnings.line(item))
        sys.stdout.flush()
        wrong |= lint_warnings.compare(met, listed, prior)
    return wrong


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("packages", nargs="+", metavar="PACKAGE")
    parser.add_argument("--against", default="origin/main", metavar="REF", help="the commit whose list may not grow (default origin/main)")
    parser.add_argument("--inside", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.inside:
        return inside(args.inside, args.packages)
    os.chdir(ROOT)
    said, why = answers(args.packages)
    if said is None:
        print(f"not run here: lint of {len(args.packages)} packages ({why})")
        return 0
    return judge(said, args.packages, args.against)


if __name__ == "__main__":
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
