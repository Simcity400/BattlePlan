"""Makes what a user of Windows installs, and proves it, by one command (Python 3.11+, on Windows).

    python tools/blood.py ship --version V --out NEW [--feed URL|none] [--tree PROGRAM[,PROGRAM]=CHECKOUT ...]
                               [--programs DIR] [--from DIR ...]

It asks everything cheap first, so that no hour of compiling ends at a missing file: the sources are committed, the package lists fit the
code (packages.py), the pinned setup compiler is available, the libraries are made (libs.py) and are the bytes that
packaging/windows/shipped.json pins. Then it builds battleplan, cli, recorder and collector with tools/blood.py build, which alone says how a
program ships, packs the setup, takes it apart again, asks each program for its version and searches everything for paths of this computer.

NEW gets `package` (the setup and its lists), `checked` (the setup taken apart, with the report), and `ship.json`: every installed file with its
size and SHA-256 and the commit that each program comes from. Until the switch it also gets `root`, the repository as the switch leaves it.

--tree       takes programs from another checkout, until the app and the recorder are joined.
--programs   takes finished programs out of DIR, by the names they are installed under; what is not there is built.
--from       a folder that may hold the NSIS archive.
Whatever is made with --tree or --programs says `"release": false`: no single commit makes it again. Nothing is installed, signed or published.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

from check_support import git_common_dir, workspace
import libs
import packages
import release_pack_windows as pack
import stamp
import blood
from tickets import Refused

# The small ones first: what is wrong with the version or the tree shows there.
PROGRAMS = {name: stamp.LOOKS[name].file for name in ("cli", "collector", "recorder", "battleplan")}
NSIS = "https://downloads.sourceforge.net/project/nsis/NSIS%203/{version}/nsis-{version}.zip"


def run(what, *command, cwd=ROOT, **more):
    code = subprocess.call([str(word) for word in command], cwd=cwd, env={**os.environ, "PYTHONUTF8": "1", **more})
    if code:
        raise Refused(f"{what} ended with {code}")


def git(tree, *words):
    asked = subprocess.run(["git", "-C", str(tree), *words], capture_output=True, encoding="utf-8")
    if asked.returncode:
        raise Refused(f"Git has no answer at {tree}: {asked.stderr.strip()}")
    return asked.stdout.strip()


def committed(tree):
    """The commit of a checkout and its time. A change that is not in it would ship under its name."""
    if changed := git(tree, "status", "--porcelain"):
        raise Refused(f"{tree} has changes that are in no commit:\n{changed}")
    commit, seconds = git(tree, "show", "-s", "--format=%H %ct", "HEAD").split()
    return commit, seconds


def trees(words):
    """The checkout of each program, by `--tree recorder,collector=DIR`."""
    found = dict.fromkeys(PROGRAMS, ROOT)
    for word in words:
        names, equal, folder = word.partition("=")
        strange = set(names.split(",")) - set(PROGRAMS)
        if not equal or strange:
            raise Refused(f"--tree {word}: name some of {', '.join(PROGRAMS)}, then = and a checkout")
        if not (Path(folder) / "tools" / "blood.py").is_file():
            raise Refused(f"--tree {word}: {folder} is no checkout with tools/blood.py")
        found.update(dict.fromkeys(names.split(","), Path(folder).resolve()))
    return found


def setup_compiler(tools, folders, into):
    """The pinned NSIS distribution: a setup carries NSIS' own plugins, so its compiler alone is not enough to pin."""
    into.mkdir()
    nsis = tools["nsis"]
    packed = into / f"nsis-{nsis['version']}.zip"
    packed.write_bytes(libs.archive({"address": NSIS.format(version=nsis["version"]), "sha256": nsis["archive_sha256"]}, folders))
    with zipfile.ZipFile(packed) as files:
        files.extractall(into)
    return into / f"nsis-{nsis['version']}" / nsis["binary_name"]


def pinned_libraries(held):
    """The libraries that lie beside our programs, each by its name with its place. Other bytes than the package list pins are refused, and
    any graphics library but our own."""
    laid = packages.libraries(ROOT)
    found = {}
    for entry in held["entries"]:
        name = entry["path"]
        if entry["origin"] == "blood" and name in laid:
            found[name] = packages.ours(laid[name])
        if entry["origin"] != "library":
            continue
        if name not in laid:
            raise Refused(f"No library manifest supplies {name}")
        path = laid[name]
        made = blood.sha256(path)
        if made != entry["sha256"]:
            raise Refused(f"{path} is {made}, and packaging/windows/shipped.json pins {entry['sha256']}")
        found[name] = path
    return found


def terms(folders):
    """What the leak gate must not find: the caller's own terms, and every folder that a compiler here has seen."""
    try:
        supplied = json.loads(os.environ.get("LEAK_GATE_TERMS") or "[]")
    except ValueError:
        raise Refused("LEAK_GATE_TERMS must be a JSON list of strings") from None
    if not isinstance(supplied, list) or not all(isinstance(word, str) and len(word) >= 3 for word in supplied):
        raise Refused("LEAK_GATE_TERMS must be a JSON list of strings of at least three characters")
    return json.dumps(sorted(set(supplied).union(map(str, folders))))


def ship(asked):
    began = time.monotonic()
    out = asked.out.resolve()
    pack.ensure_not_user_appdata(out)
    pack.parse_version(asked.version)
    if out.exists() and any(out.iterdir()):
        raise Refused(f"{out} is not empty; give a new folder")
    feed = None if asked.feed == "none" else asked.feed
    made = {"BATTLEPLAN_VERSION": asked.version, "BATTLEPLAN_RELEASES": feed or ""}
    stamp.facts({**os.environ, **made})
    if not (shutil.which("7z") or Path(r"C:\Program Files\7-Zip\7z.exe").is_file()):
        raise Refused("7-Zip is not installed, and without it nobody has looked into the setup")
    home = trees(asked.tree)
    commits = {tree: committed(tree) for tree in dict.fromkeys([ROOT, *home.values()])}
    finished = {name: asked.programs / file for name, file in PROGRAMS.items() if asked.programs and (asked.programs / file).is_file()}
    if asked.programs and not finished:
        raise Refused(f"{asked.programs} holds none of {', '.join(PROGRAMS.values())}")
    seen = {Path.home(), out, git_common_dir(ROOT), *commits}
    if asked.programs:
        seen.add(asked.programs.resolve())
    scan_terms = terms(seen)

    out.mkdir(parents=True, exist_ok=True)
    root = ROOT
    if (ROOT / "blood" / "switch").is_dir():
        # This helper is retired together with the comparison sources.
        import switch

        root = out / "root"
        print(f"{switch.lay(ROOT, root)} files laid as the switch leaves them", flush=True)
    run("the check of the package lists", sys.executable, root / "tools" / "blood" / "packages.py", "check")
    held = packages.manifest(packages.WINDOWS, root)
    setup = setup_compiler(held["tools"], [folder.resolve() for folder in asked.folders], out / "inputs")
    for tree in commits:
        run("the making of the libraries", sys.executable, tree / "tools" / "blood.py", "libs", cwd=tree)
    libraries = pinned_libraries(held)

    programs = out / "programs"
    programs.mkdir()
    for name, file in PROGRAMS.items():
        source = finished.get(name)
        if source is None:
            started = time.monotonic()
            run(f"the build of {name}", sys.executable, home[name] / "tools" / "blood.py", "build", name, cwd=home[name], **made)
            source = workspace(home[name]) / "build" / "release" / file
            print(f"{name}: built in {time.monotonic() - started:.0f} s", flush=True)
        if name in finished or home[name] != ROOT:
            stamp.copy_finished(source, programs / file)
        else:
            shutil.copy2(source, programs / file)
    for name, source in libraries.items():
        shutil.copy2(source, programs / name)
    packages.record_runtime(programs, programs, held)

    for tree, original in commits.items():
        if committed(tree) != original:
            raise Refused(f"{tree} moved during the build. Start again with a fixed commit.")

    commit, seconds = commits[ROOT]
    package, checked = out / "package", out / "checked"
    run("the packing of the setup", sys.executable, root / "tools" / "package_release.py", "pack", "--platform", packages.WINDOWS, "--version", asked.version,
        "--profile", "release", "--feed", asked.feed, "--commit", commit, "--source-date", seconds, "--prebuilt-dir", programs,
        "--makensis", setup, "--out", package)
    listing = package / "windows-package-manifest.json"
    laid = json.loads(listing.read_text(encoding="utf-8"))
    run("the check of the setup", sys.executable, root / "tools" / "release_smoke_windows.py", "--manifest", listing, "--installer", package / laid["installer"]["filename"],
        "--out", checked, "--require-resources", "--require-gui-subsystem", "--release", asked.version)
    run("the search for paths of this computer", sys.executable, root / "tools" / "leak-gate.py", package, LEAK_GATE_TERMS=scan_terms)

    files = [{key: entry[key] for key in ("path", "size", "sha256")} for entry in laid["entries"] if "size" in entry]
    record = {
        "version": asked.version, "feed": feed, "release": not finished and not asked.tree,
        "commits": {name: "a finished program" if name in finished else commits[home[name]][0] for name in PROGRAMS},
        "setup": {"path": laid["installer"]["filename"], "size": laid["installer"]["size"], "sha256": laid["installer"]["sha256"]}, "installed": files,
    }
    (out / "ship.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8", newline="\n")
    for entry in [*files, record["setup"]]:
        print(f"{entry['size']:>13,}  {entry['sha256'][:16]}  {entry['path']}")
    print(f"{sum(entry['size'] for entry in files):,} bytes of verified installation files")
    print(f"{'A release' if record['release'] else 'A rehearsal, no release'}: {package / record['setup']['path']}, {time.monotonic() - began:.0f} s")
    return 0


def main(arguments):
    parser = argparse.ArgumentParser(prog="python tools/blood.py ship", description=__doc__.split("\n")[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--feed", default="none", help="the HTTPS address of the releases that the apps read updates from, or none")
    parser.add_argument("--tree", action="append", default=[], metavar="PROGRAM[,PROGRAM]=CHECKOUT")
    parser.add_argument("--programs", type=Path)
    parser.add_argument("--from", dest="folders", type=Path, action="append", default=[])
    try:
        return ship(parser.parse_args(arguments))
    except (Refused, libs.Refused, pack.PackError, OSError, zipfile.BadZipFile) as refusal:
        print(f"ship: {refusal}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
