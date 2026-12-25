"""Makes what blood/e2e/made.json names: the made-up recordings, page documents and folders of the end-to-end tables (Python 3.11+).

    python tools/blood.py made [NAME ...]             all of them, or some, into DIR/inputs/made
    python tools/blood.py made --judge [NAME ...]     asks the Rust program of both files of each: what the tests' functions
                                                      wrote and what our writer made of it must be the same recording
    python tools/blood.py made --tests [NAME ...]     runs the Rust tests that wrote them once more, now over the files of DIR/inputs/made:
                                                      what each test asserts of its recording has to be true of ours
    python tools/blood.py made --build TREE           builds the maker on Boat from a clean checkout of the commit it names
        --maker FILE   the maker, else the one that --build kept        --writer FILE   our program, else it is built first
        --rust-only    leaves the recordings as the Rust writer wrote them
        --work DIR     where the Rust side's files stay, else DIR/work/made

DIR is the folder of `reference at`. What a recording holds comes from the Rust tests' own functions: the maker is their test
program at `app` with the hooks of blood/parity/T1-made/tests.patch, by which a test hands over what it has just written. It is
asked for one name after the other, with folders of its own for everything the app keeps. Then our own writer (parity_t1_made)
is told every recording hour by hour and writes the file from its first byte on; each file is compared cell by cell with the one it was
told from before it takes its place. So the recordings are ones that our recorder's writer left, and the Rust program has to
open them like its own.

What stays as the Rust side wrote it: spools and the unfinished recordings beside them, page documents and made-up installations.
The descriptors of mods in a folder carry the place where it was made; a table that uses them writes its own.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import blood
import reference
from tickets import Refused

MADE = ROOT / "blood" / "e2e" / "made.json"
PARITY = ROOT / "blood" / "parity" / "T1-made"
MAKER = PARITY / "maker.toml"
TEST = "made::made"
# Those that our writer packs or damages like the test that they are from, and from which recording.
PACKED = {"power-packed": "power-13-100"}
DAMAGED = {"reload-totals-damaged": ("reload-totals-1", "SunkConvoys"), "power-damaged": ("power-13-100", "PoliticsCaptureCoverage")}
# Two recordings of one length: a table asks what an app does that tells files apart by it.
TWINS = ("twin-one", "twin-other")
# Worlds of the Naval Simulator that blood/parity/NS1 wrote.
NAVY = {"navy-guns": "guns", "navy-no-admiral": "no-admiral", "navy-rough-sea": "rough-sea", "navy-long-dusk": "long-dusk"}
# Whose tests need no graphics card. The others are looked at by the tables.
UNDRAWN = re.compile(r"(crossing|many-lines|twin-.*|projects|regions|hotjoin|rehost|rewind|waiting-.|joined|reload-totals-.*|power-1.*|focus-power|four-days|session-follow.*|unrelated"
                     r"|agent-(history|switch|other|repaired)|far-hours|designs|navy-of-zedland|faction-of-days|civilian-ic|mod-stack.*)")
FINISHED = re.compile(r"^(?:test \S+ \.\.\. )?(made|failed) (.*)$", re.M)


def maker(asked):
    if asked:
        return asked
    named = tomllib.loads(MAKER.read_text(encoding="utf-8"))
    path = reference.home() / "programs" / f"made-{named['commit']}" / f"made{reference.EXE}"
    if not path.is_file():
        raise Refused(f"{path} is missing: python tools/blood.py made --build CHECKOUT, with {named['commit']} checked out")
    if blood.sha256(path) != named["sha256"]:
        raise Refused(f"{path} is not the maker that {MAKER} names")
    return path


def build(tree):
    """Builds the maker from a clean checkout and keeps it under its commit."""
    git = lambda *words: subprocess.run(["git", *words], cwd=tree, capture_output=True, text=True, check=True).stdout.strip()
    if git("status", "--porcelain"):
        raise Refused(f"{tree} has changes")
    commit = git("rev-parse", "HEAD")[:10]
    folder = reference.home() / "programs" / f"made-{commit}"
    folder.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder) as built:
        if code := subprocess.call([sys.executable, "tools/boat.py", "build", "--release", "-p", "app-shell", "--test", "integration", "--out", built], cwd=tree):
            return code
        shutil.copy2(next(Path(built).glob(f"integration*{reference.EXE}")), folder / f"made{reference.EXE}")
    print(f'{MAKER}:\ncommit = "{commit}"\nsha256 = "{blood.sha256(folder / f"made{reference.EXE}")}"')
    return 0


def run_maker(program, folder, names, **more):
    """Runs the maker for some names, in folders of its own. Returns what it says of each."""
    environment = {**reference.private(folder / "apart"), "NEXTEST_BIN_EXE_battleplan": str(reference.program("battleplan")), "CARGO_MANIFEST_DIR": str(ROOT),
                   "BATTLEPLAN_MADE_ONLY": ",".join(names), **more}
    (folder / "temp").mkdir(parents=True, exist_ok=True)
    environment.update(TEMP=str(folder / "temp"), TMP=str(folder / "temp"), TMPDIR=str(folder / "temp"))
    asked = subprocess.run([program, TEST, "--exact", "--nocapture", "--test-threads", "1"], env=environment, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", errors="replace")
    (folder / "said.txt").write_text(asked.stdout + asked.stderr, encoding="utf-8")
    said = {name.strip("/").removesuffix(".battleplan").removesuffix(".json"): how for how, names in FINISHED.findall(asked.stdout) for name in names.split(":")[0].split() if not name.startswith("-")}
    return said, asked


def rust_side(program, names, into, work):
    """Lets the Rust tests' functions write the names into a folder."""
    into.mkdir(parents=True, exist_ok=True)
    for name in names:
        for path in (into / name, into / f"{name}.battleplan", into / f"{name}.json"):
            shutil.rmtree(path) if path.is_dir() else path.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(dir=work, ignore_cleanup_errors=True) as folder:
        said, asked = run_maker(program, Path(folder), names, BATTLEPLAN_MADE_INTO=str(into))
        if missing := [name for name in names if said.get(name) != "made"]:
            shutil.copy2(Path(folder) / "said.txt", work / "said.txt")
            raise Refused(f"the maker did not write {', '.join(missing)}: {work / 'said.txt'}")


def lay_navy(name, into, navy):
    """A world of the Naval Simulator as a folder: its user folder, whose mods lie in it, and its recording."""
    shutil.rmtree(into / name, ignore_errors=True)
    shutil.copytree(navy / "users" / NAVY[name], into / name / "user", copy_function=shutil.copyfile)
    shutil.copyfile(navy / "recordings" / f"{NAVY[name]}.battleplan", into / name / "navy.battleplan")


def recordings_of(name, folder):
    """The finished recordings of a name, by their path in the folder. What lies in a folder of recordings is still being written."""
    if (folder / name).is_dir():
        return sorted(path.relative_to(folder).as_posix() for path in (folder / name).glob("*.battleplan"))
    return [f"{name}.battleplan"] if (folder / f"{name}.battleplan").is_file() else []


def our_side(writer, names, rust, into, work):
    """Tells every recording to our writer."""
    lines = []
    for name in names:
        for file in recordings_of(name, rust):
            (into / file).parent.mkdir(parents=True, exist_ok=True)
            if name in PACKED:
                lines.append(("tight", rust / f"{PACKED[name]}.battleplan", into / file))
            elif name in DAMAGED:
                lines.append(("damaged", rust / f"{DAMAGED[name][0]}.battleplan", into / file, DAMAGED[name][1]))
            else:
                lines.append(("anew", rust / file, into / file))
    if not lines:
        return
    list_of = work / "list.txt"
    list_of.write_text("".join("\t".join(map(str, line)) + "\n" for line in lines), encoding="utf-8", newline="\n")
    asked = subprocess.run([writer, list_of], capture_output=True, text=True, encoding="utf-8", errors="replace", stdin=subprocess.DEVNULL)
    failed = [line for line in asked.stdout.splitlines() if line.startswith("failed ")]
    if asked.returncode or failed or asked.stdout.count("wrote ") != len(lines):
        raise Refused("our writer did not write all of them:\n" + "\n".join(failed or [asked.stdout[-2000:] + asked.stderr[-2000:]]))


def settle(names, rust, ours, home):
    """Puts everything into its place, one file after the other, so that whoever reads there finds a whole one."""
    home.mkdir(parents=True, exist_ok=True)
    count = 0
    for name in names:
        found = [path for path in ([rust / name] if (rust / name).is_dir() else [rust / f"{name}.battleplan", rust / f"{name}.json"]) if path.exists()]
        for path in (file for each in found for file in (sorted(each.rglob("*")) if each.is_dir() else [each]) if file.is_file()):
            place = path.relative_to(rust)
            source = ours / place if ours and (ours / place).is_file() else path
            (home / place).parent.mkdir(parents=True, exist_ok=True)
            staged = home / place.parent / f".{place.name}.new"
            shutil.copyfile(source, staged)
            os.replace(staged, home / place)
            count += 1
        for file in sorted((home / name).rglob("*")) if (home / name).is_dir() else []:
            if file.is_file() and not (rust / file.relative_to(home)).exists():
                file.unlink()
    return count


def judge(names, rust, home, work):
    """Lays both files of each recording beside each other and lets blood/parity/T1-made/judge.py ask the Rust programs."""
    with tempfile.TemporaryDirectory(dir=work, ignore_cleanup_errors=True) as folder:
        folder = Path(folder)
        for side, held in (("rust", rust), ("ours", home)):
            for name in names:
                if name not in DAMAGED and (held / name).is_dir():
                    shutil.copytree(held / name, folder / side / name, copy_function=shutil.copyfile)
                elif name not in DAMAGED and (held / f"{name}.battleplan").is_file():
                    (folder / side).mkdir(exist_ok=True)
                    shutil.copyfile(held / f"{name}.battleplan", folder / side / f"{name}.battleplan")
        return subprocess.call([sys.executable, str(PARITY / "judge.py"), *map(str, (folder / "rust", folder / "ours", reference.program("reference"), reference.program("battleplan-cli", "app"), folder / "work"))])


def rust_tests(program, names, home, work):
    """Runs the Rust tests of the names over the recordings that lie in their place."""
    chosen = [name for name in names if UNDRAWN.fullmatch(name)]
    with tempfile.TemporaryDirectory(dir=work, ignore_cleanup_errors=True) as folder:
        said, asked = run_maker(program, Path(folder), chosen, BATTLEPLAN_MADE_FROM=str(home))
        shutil.copy2(Path(folder) / "said.txt", work / "tests.txt")
    wrong = [name for name in chosen if said.get(name) != "made"]
    print(f"the Rust tests of {len(chosen) - len(wrong)} of {len(chosen)} names pass over ours{': not ' + ', '.join(wrong) if wrong else ''} ({work / 'tests.txt'})")
    return 1 if wrong or not chosen else 0


def main(argv):
    parser = argparse.ArgumentParser(prog="python tools/blood.py made", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME")
    parser.add_argument("--judge", action="store_true")
    parser.add_argument("--tests", action="store_true")
    parser.add_argument("--build", type=Path, metavar="TREE")
    parser.add_argument("--maker", type=Path)
    parser.add_argument("--writer", type=Path)
    parser.add_argument("--rust-only", action="store_true")
    parser.add_argument("--work", type=Path)
    parser.add_argument("--navy", type=Path, help="the folder of blood/parity/NS1's captures, else captures/navy beside DIR")
    asked = parser.parse_args(argv)
    if asked.build:
        return build(asked.build)
    every = list(json.loads(MADE.read_text(encoding="utf-8")))
    if unknown := [name for name in asked.names if name not in every]:
        raise Refused(f"blood/e2e/made.json does not name {', '.join(unknown)}")
    names = asked.names or every
    home = reference.home() / "inputs" / "made"
    work = (asked.work or reference.home() / "work" / "made").resolve()
    rust, ours = work / "rust", work / "ours"
    work.mkdir(parents=True, exist_ok=True)
    if asked.judge:
        return judge(names, rust, home, work)
    if asked.tests:
        return rust_tests(maker(asked.maker), names, home, work)
    navy = asked.navy or reference.home().parent / "captures" / "navy"
    for name in names:
        if name in NAVY:
            lay_navy(name, rust, navy)
    # What another one is made from is written along with it.
    base = [PACKED.get(name) or DAMAGED.get(name, (None,))[0] for name in names]
    wanted = [name for name in every if (name in names or name in base) and name not in NAVY]
    if wanted:
        rust_side(maker(asked.maker), wanted, rust, work)
    if not asked.rust_only:
        writer = asked.writer
        if writer is None:
            writer = work / f"parity_t1_made{reference.EXE}"
            subprocess.run([sys.executable, str(ROOT / "tools" / "blood.py"), "build", "apps/parity/T1-made", "--final", "-o", str(writer)], check=True)
        shutil.rmtree(ours, ignore_errors=True)
        our_side(writer, names, rust, ours, work)
        sizes = {(ours / f"{name}.battleplan").stat().st_size for name in TWINS if (ours / f"{name}.battleplan").is_file()}
        if len(sizes) > 1:
            raise Refused(f"the twins have {sizes} bytes: the table needs two of one length")
    count = settle(names, rust, None if asked.rust_only else ours, home)
    print(f"{len(names)} of {len(every)} names, {count} files in {home}")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, RuntimeError) as refusal:
        sys.exit(f"made: {refusal}")
