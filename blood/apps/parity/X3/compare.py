"""Asks the Rust side and ours the same about fonts and texts, and prints how much was compared and what differs.

usage: python compare.py RUST BLOOD WORK [--checkout DIR] [--fonts FOLDER]... [--texts SOURCE]... [--unicode FILE]...
                         [--count N] [--only PART,..]

RUST and BLOOD are the two programs (oracle/build.sh; `python tools/blood.py build parity_x3.main -o FILE`). The Rust side's
answers are kept in WORK by what was asked and by the program. Parts:
  faces    every built-in font: what a face says of itself, its characters, outlines at two sizes and three weights
  masks    a digest of every glyph of every built-in font, 9 to 48 px in quarter steps, weights 300 to 800, both inks, for
           processors with and without fused multiply-add
  fonts    the same as `faces` for every font below --fonts, and masks at two sizes
  names    families, the face for each weight, stand-ins, Chinese, Japanese and Korean, the font with equal numerals
  split    NFC, clusters, directions: random texts, and Unicode's own files given with --unicode
  lay      whole lines: random texts, numbers, and the wording of --texts, with built-in fonts, with installed ones, and with
           those read in a task and handed in
  marks    a letter with every pair of marks of its block of Unicode
  first    texts drawn with the few fonts that stand in before all installed ones are read
  atlas    masks placed, taken back and refused on pages of four sizes
  damage   fonts with some bytes changed. Ours has to go on; a few answers about such fonts differ, which does not count
"""
import argparse
import concurrent.futures
import filecmp
import functools
import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import sys

HERE = Path(__file__).resolve().parent
# A fault of harfrust 0.13.3 that ours does not have: before SARA AM it copies the first of several marks over the others.
KNOWN = re.compile("[\u0e31\u0e34-\u0e37\u0e47-\u0e4e]{2,}\u0e33|[\u0eb1\u0eb4-\u0eb7\u0ebb\u0ec8-\u0ecd]{2,}\u0eb3")

parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
parser.add_argument("rust", type=Path)
parser.add_argument("blood", type=Path)
parser.add_argument("work", type=Path)
parser.add_argument("--checkout", type=Path, default=HERE.parents[3], help="the app, for its built-in fonts")
parser.add_argument("--fonts", action="append", default=[])
parser.add_argument("--texts", action="append", default=[])
parser.add_argument("--unicode", action="append", default=[])
parser.add_argument("--count", type=int, default=200_000, help="random texts")
parser.add_argument("--only", default="faces,masks,fonts,names,split,lay,marks,first,atlas,damage")
args = parser.parse_args()
work = args.work.resolve()
for folder in ("cases", "ours", "wrong"):
    (work / folder).mkdir(parents=True, exist_ok=True)
rust_id = hashlib.sha256(args.rust.read_bytes()).hexdigest()[:12]
(work / rust_id).mkdir(exist_ok=True)
total = {"compared": 0, "differ": 0}
spoken = {}


def make(script, *words):
    subprocess.run([sys.executable, "-I", HERE / "cases" / script, *map(str, words)], check=True, stdout=subprocess.DEVNULL)


def ask(*words, tag="", late=(), other=None):
    """Both answers to one command, as files. `late` are words only ours gets: the Rust side's answer. `other` is the command for
    ours where it is another. None for a refusal. What ours says on its output is kept in `spoken`."""
    key = hashlib.sha256("|".join([*map(str, words), tag]).encode()).hexdigest()[:20]
    theirs, ours = work / rust_id / key, work / "ours" / key
    if not theirs.exists() and not theirs.with_suffix(".refused").exists():
        fresh = theirs.with_suffix(".new")
        if subprocess.run([args.rust, *map(str, words), fresh], capture_output=True).returncode == 0:
            fresh.replace(theirs)
        else:
            theirs.with_suffix(".refused").touch()
    ours.unlink(missing_ok=True)
    late = [theirs] if late and theirs.exists() else []
    done = subprocess.run([args.blood, *map(str, other or words), *late, ours], capture_output=True, text=True)
    if done.returncode not in (0, 1):
        print(f"ours ended with {done.returncode}: {words} {done.stderr[-500:]}")
    spoken[words] = done.stdout.strip()
    return theirs if theirs.exists() else None, ours if done.returncode == 0 else None


def lines(pair, name, keep=False):
    """How many lines the two answers have and which differ. Equal answers are deleted."""
    theirs, ours = pair
    if theirs is None and ours is None:
        return 0, []
    if theirs is None or ours is None:
        return 1, [0]
    if filecmp.cmp(theirs, ours, shallow=False):
        with open(theirs, "rb") as file:
            count = sum(1 for _ in file)
        ours.unlink()
        if not keep:
            theirs.unlink()
        return count, []
    a, b = theirs.read_text(encoding="utf-8").splitlines(), ours.read_text(encoding="utf-8").splitlines()
    differ = [i for i in range(max(len(a), len(b))) if a[i:i + 1] != b[i:i + 1]]
    (work / "wrong" / f"{name}.txt").write_text("".join(f"line {i + 1}\n R {a[i] if i < len(a) else ''}\n B {b[i] if i < len(b) else ''}\n" for i in differ[:50]), encoding="utf-8")
    return max(len(a), len(b)), differ


def say(part, compared, unit, differ, note=""):
    total["compared"] += compared
    total["differ"] += differ
    print(f"{part}: {compared:,} {unit} compared, {differ:,} differ{note}", flush=True)


def all_of(jobs):
    """Runs jobs side by side, two at most, and adds up their lines."""
    count = differ = 0
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        for name, (compared, wrong) in zip([name for name, _ in jobs], pool.map(lambda job: lines(ask(*job[1][0], **job[1][1]), job[0], keep=True), jobs)):
            count += compared
            differ += len(wrong)
            if wrong:
                print(f"  {name}: {len(wrong)} lines, first {wrong[0] + 1}")
    return count, differ


def face_jobs(file, index, name, sizes):
    yield f"face-{name}", (("face", file, index), {})
    yield f"pairs-{name}", (("pairs", file, index), {"late": True})
    for size, weight in sizes:
        yield f"outlines-{name}-{size}-{weight}", (("outlines", file, index, size, weight), {})


built_in = sorted((args.checkout / "crates/scene-text/fonts").glob("**/*.ttf"))
every_size = [(size, weight) for size in (901, 2437) for weight in (300, 400, 650)]


def faces():
    count, differ = all_of([job for file in built_in for job in face_jobs(file, 0, file.stem, every_size)])
    say("faces", count, f"lines of {len(built_in)} built-in fonts", differ)


def masks():
    jobs = []
    for file in built_in:
        for level in ("fused", "plain"):
            weights = "400" if file.stem.startswith(("IBM", "SpaceMono")) else "300..800/50"
            jobs.append((f"masks-{file.stem}-{level}", (("masks", file, 0, level, "576..3072/16", weights), {})))
    count, differ = all_of(jobs)
    say("masks", count, "digests, each of one glyph at all sizes and weights or of one size", differ)


def fonts():
    seen, jobs, files, drafts = set(), [], 0, 0
    for folder in args.fonts:
        for file in sorted(path for path in Path(folder).rglob("*") if path.suffix.lower() in (".ttf", ".otf", ".ttc", ".otc")):
            data = file.read_bytes()
            key = hashlib.sha256(data).hexdigest()
            if key in seen:
                continue
            seen.add(key)
            if b"VARC" in data[:12 + 16 * struct.unpack(">H", data[4:6])[0]]:
                drafts += 1
                continue
            files += 1
            count = min(struct.unpack(">I", data[8:12])[0], 64) if data[:4] == b"ttcf" else 1
            few = len(data) > 4_000_000
            for index in range(count):
                name = f"{file.stem}-{key[:6]}-{index}"
                jobs += face_jobs(file, index, name, [(901, 400)] if few else [(901, 400), (1300, 650)])
                jobs.append((f"masks-{name}", (("masks", file, index, "fused", "704,1301", "400"), {})))
    count, differ = all_of(jobs)
    say("fonts", count, f"lines of {files} font files", differ, f"; {drafts} with the draft table VARC left out, which ours refuses" if drafts else "")


def names():
    listed = work / "cases" / "font-files.txt"
    files = [str(path) for folder in args.fonts for path in sorted(Path(folder).rglob("*")) if path.suffix.lower() in (".ttf", ".otf", ".ttc", ".otc")]
    listed.write_text("".join(f"{path}\n" for path in files), encoding="utf-8", newline="\n")
    tag = hashlib.sha256(listed.read_bytes()).hexdigest()
    count = differ = 0
    for name, words in {"built-in": ("fonts", "bundled"), "installed": ("fonts", "system"), "cjk": ("cjk",), "numerals": ("tabular",), "listed": ("listed", listed)}.items():
        # What is installed can change between two runs, so these answers are asked for anew.
        theirs, ours = ask(*words, tag=tag)
        if name == "numerals":
            compared, wrong = 1, [] if theirs and ours and filecmp.cmp(theirs, ours, shallow=False) else [0]
        else:
            compared, wrong = lines((theirs, ours), name)
        count += compared
        differ += len(wrong)
        if wrong:
            print(f"  {name}: {len(wrong)} lines, first {wrong[0] + 1}")
    say("names", count, "lines", differ)


def random_texts(seed):
    path = work / "cases" / f"random-{seed}-{args.count}.txt"
    if not path.exists():
        subprocess.run([args.rust, "cases", str(seed), str(args.count), path], check=True)
    return path


def split():
    path = random_texts(1)
    count, wrong = lines(ask("split", path), "split")
    say("split", count, "random texts", len(wrong))
    if args.unicode:
        path = work / "cases" / "unicode.txt"
        make("unicode_cases.py", "write", path, *args.unicode)
        theirs, ours = ask("split", path, tag=hashlib.sha256(path.read_bytes()).hexdigest())
        done = subprocess.run([sys.executable, "-I", HERE / "cases/unicode_cases.py", "check", path, ours, *args.unicode], capture_output=True, text=True)
        count, wrong = lines((theirs, ours), "unicode")
        say("split", count, "texts of Unicode's own files", len(wrong), f"; {done.stdout.strip()}")
        total["differ"] += done.returncode


@functools.cache
def lay_cases():
    folder = work / "cases"
    make("text_cases.py", folder, 2, random_texts(11), *args.texts)
    return folder


def laid(name, kind, ours=None, keep=False):
    """Lines, those that differ, those that differ by the known fault, those cut to a width, and which fonts ours has read."""
    styles, cases = lay_cases() / "styles.txt", lay_cases() / f"{name}.txt"
    tag = hashlib.sha256(styles.read_bytes() + cases.read_bytes()).hexdigest()
    words = ("lay", kind, styles, cases)
    count, wrong = lines(ask(*words, tag=tag, other=ours and ("lay", ours, styles, cases)), f"{name}-{ours or kind}", keep)
    texts = cases.read_text().splitlines()
    known = [i for i in wrong if i < len(texts) and KNOWN.search(bytes.fromhex(texts[i].split(" ")[3]).decode())]
    return count, len(wrong) - len(known), len(known), sum(line.split(" ")[2] != "-" for line in texts), spoken[words]


def known_ones(count):
    return f"; {count} more by the known fault of harfrust" if count else ""


def lay():
    for what, *words in (("built-in fonts", "lay", "bundled"), ("installed fonts", "lay", "system", None, True), ("installed fonts read in a task", "lay", "system", "handed")):
        count, wrong, known, cut, _ = laid(*words)
        say(f"lay, {what}", count, "lines", wrong, f", {cut:,} of them cut to a width{known_ones(known)}")


def marks():
    for what, kind in (("built-in", "bundled"), ("installed", "system")):
        count, wrong, known, _, _ = laid("marks", kind)
        say(f"marks, {what} fonts", count, "lines", wrong, known_ones(known))


def first():
    each = [laid(f"first-{n}", "system") for n in range(len([*lay_cases().glob("first-*.txt")]))]
    say("first", sum(one[0] for one in each), f"lines of {len(each)} files", sum(one[1] for one in each),
        f"; {sum(one[4] == 'first' for one in each)} files needed no other font than the few that stand in first{known_ones(sum(one[2] for one in each))}")


def atlas():
    count = differ = 0
    for seed in range(1, 6):
        path = work / "cases" / f"atlas-{seed}.txt"
        make("atlas_cases.py", path, seed, 1500)
        for page, budget in ((256, 200_000), (512, 1 << 20), (128, 1000), (1024, 1 << 24)):
            compared, wrong = lines(ask("atlas", page, budget, path), f"atlas-{seed}-{page}")
            count += compared
            differ += len(wrong)
    say("atlas", count, "steps", differ)


def damage():
    some = [file for file in built_in if file.stem in ("Inter-latin", "Manrope")]
    for folder in args.fonts:
        some += [path for path in sorted(Path(folder).rglob("*.otf")) if path.stem in ("AdobeVFPrototype", "SourceSansPro-Regular", "cff1_seac") and path.parent.name == "fonts"]
    count = differ = 0
    for file in {file.name: file for file in some}.values():
        for seed in (1, 2):
            theirs, ours = ask("damage", file, 0, seed, 1000)
            if ours is None:
                total["differ"] += 1
                print(f"  {file.name}, seed {seed}: ours does not go on")
                continue
            compared, wrong = lines((theirs, ours), f"damage-{file.stem}-{seed}")
            count += compared
            differ += len(wrong)
    total["compared"] += count
    print(f"damage: {count:,} damaged fonts read without ending the program, {differ:,} read differently")


for part in args.only.split(","):
    globals()[part]()
print(f"X3: {total['compared']:,} compared, {total['differ']:,} differ")
sys.exit(total["differ"] > 0)
