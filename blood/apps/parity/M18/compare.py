"""Compares the cards of an hour with the Rust app's own, word by word: titles, texts with their colours and pictures, and every refusal.

    python blood/apps/parity/M18/compare.py --rust VIEWER --blood OURS --game GAME --stack STACK --work WORK --recording FILE HOUR [ASKS]

VIEWER is what reference.py builds, OURS `python tools/blood.py build parity_m18.main -o OURS`, with wgpu_native.dll, dxcompiler.dll and
dxil.dll beside both. Without ASKS ours asks for cards of every family and the Rust side answers the same lines. With ASKS the Rust side
answers first: besides lines with asks the file may hold

    at X,Z,HEIGHT                                   the cards of all counters that the app shows from there
    places guns|battles|forces|theatres COUNT HEIGHT   the same from over such units
    routes COUNT                                    trade routes that the viewing country sees

and ours then gets every ask that was answered. A name that begins with `nato ` or `plain ` sets how the card is written.
Both open a graphics card: run it under `python tools/blood.py ticket card -- ..`. WORK keeps both answers. Exit 1 when something differs."""
import argparse
import collections
import difflib
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys

# At sea neither, and in a port not the last: such counters do not exist, and the Rust side has no word for them.
NO_ASK = ("ask: port\tsupply", "ask: force\tspotting", "ask: force\tunbound")
# How a card is written: with NATO's pictures, without the technical lines.
STYLES = ("nato ", "plain ")


def run(words, work, name):
    env = dict(os.environ, APPDATA=str(work / "home"), LOCALAPPDATA=str(work / "home"), BATTLEPLAN_CACHE=str(work / "home"))
    done = subprocess.run([str(word) for word in words], cwd=work, env=env, capture_output=True)
    (work / f"{name}.log").write_bytes(done.stdout + b"\n--\n" + done.stderr)
    if done.returncode:
        sys.exit(f"{name} ended with {done.returncode}:\n{(done.stdout + done.stderr).decode('utf-8', 'replace')[-2000:]}")


def rust(args, work, asks):
    words = [args.rust, "--dump", args.recording, "--hour", args.hour, "--camera", "2816,1400,600", "--width", "1280", "--height", "720"]
    words += ["--presentation-time", "10", "--map-time", "10", "--game-dir", args.game, "--user-dir", args.stack, "--out", work / "none.png", "--cards", asks, work / "rust.txt"]
    run(words, work, "rust")
    return cards((work / "rust.txt").read_bytes().decode())


def blood(args, work, *asks):
    program = work / "ours.exe"
    shutil.copy(args.blood, program)
    run([program, "cards", args.game, args.stack, work / "cache", work / "ours.bin", "dxcompiler.dll", args.recording, args.hour, *asks], work, "ours")
    data, at, texts = (work / "ours.bin").read_bytes(), 0, []
    while at < len(data):
        (size,) = struct.unpack_from("<I", data, at)
        name = data[at + 4 : at + 4 + size].decode()
        at += 4 + size
        (size,) = struct.unpack_from("<Q", data, at)
        texts.append(f"== {name}\n" + data[at + 8 : at + 8 + size].decode("utf-8", "replace"))
        at += 8 + size
    whole = "\n".join(texts)
    (work / "ours.txt").write_text(whole, encoding="utf-8", newline="")
    # The program writes down why it stopped and ends as if all were well.
    if texts and texts[-1].startswith("== refused\n"):
        sys.exit(f"ours stopped: {texts[-1][11:]}")
    return cards(whole)


def cards(text):
    out, own = {}, None
    for line in text.split("\n"):
        if line.startswith("== "):
            own = out[line[3:]] = []
        elif own is not None:
            own.append(line)
    held = {}
    for name, lines in out.items():
        if lines and lines[0].startswith("ask: "):
            while not lines[-1]:
                lines.pop()
            held[name] = lines
    return held


def asked(held, path):
    seen, lines = set(), []
    for name, card in held.items():
        # The name says how a card is written, so the same ask in another style is another card.
        own = name.split(" ", 1)[0] if name.startswith(STYLES) else "", card[0]
        if own not in seen and not card[0].startswith(NO_ASK):
            seen.add(own)
            lines.append(f"{name}\t{card[0][5:]}")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="")
    return path


def main():
    parser = argparse.ArgumentParser()
    for name in ("rust", "blood", "game", "stack", "work", "recording"):
        parser.add_argument(f"--{name}", required=True, type=lambda word: Path(word).resolve())
    parser.add_argument("hour")
    parser.add_argument("asks", nargs="?", type=lambda word: Path(word).resolve())
    args = parser.parse_args()
    work = args.work
    (work / "home").mkdir(parents=True, exist_ok=True)
    for name in ("wgpu_native.dll", "dxcompiler.dll", "dxil.dll"):
        shutil.copy(next(place for place in (args.blood.with_name(name), args.rust.with_name(name)) if place.is_file()), work / name)
    if args.asks:
        theirs = rust(args, work, args.asks)
        ours = blood(args, work, asked(theirs, work / "asks.txt"))
    else:
        ours = blood(args, work)
        theirs = rust(args, work, asked(ours, work / "asks.txt"))
    sys.exit(tell(ours, theirs, work))


def told(card):
    """A card without the empty parts at the end of its ask."""
    return [card[0].rstrip("\t"), *card[1:]]


def tell(ours, theirs, work):
    kinds, equal = collections.defaultdict(list), 0
    names = [line.split("\t", 1)[0] for line in (work / "asks.txt").read_text(encoding="utf-8").splitlines()]
    for name in names:
        mine, other = (told(held.get(name, ["no card"])) for held in (ours, theirs))
        equal += mine == other
        for op, a, b, c, d in difflib.SequenceMatcher(None, mine, other, autojunk=False).get_opcodes():
            if op != "equal":
                pair = "\n".join(mine[a:b]), "\n".join(other[c:d])
                kinds[re.sub(r"\d+", "#", repr(pair))].append((name, *pair))
    print(f"{len(names)} cards, {equal} equal, {len(names) - equal} differ in {len(kinds)} kinds")
    for found in sorted(kinds.values(), key=len, reverse=True):
        name, mine, other = found[0]
        print(f"--- {len(found)}x, first {name}\n  ours  : {mine[:700]!r}\n  theirs: {other[:700]!r}")
    return equal != len(names) or not names


if __name__ == "__main__":
    main()
