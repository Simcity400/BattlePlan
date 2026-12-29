"""Compares the cards of an hour with the Rust app's own, word by word: titles, texts with their colours and pictures, and every refusal.

    python apps/parity/M18/compare.py --rust VIEWER --blood OURS --game GAME --stack STACK --work WORK --recording FILE HOUR ASKS

VIEWER is what reference.py builds, OURS `python tools/blood.py build parity_m18.main -o OURS`, with wgpu_native.dll beside both. ASKS is the independent list of NAME, tab, QUESTION lines in hover order.
Use --survey to expand Rust camera requests into a draft list for inspection before comparison:

    at X,Z,HEIGHT                                   the cards of all counters that the app shows from there
    places guns|battles|forces|theatres COUNT HEIGHT   the same from over such units
    routes COUNT                                    trade routes that the viewing country sees

A name that begins with `nato ` or `plain ` sets how the card is written.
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


def run(words, work, name):
    env = dict(os.environ, APPDATA=str(work / "home"), LOCALAPPDATA=str(work / "home"), BATTLEPLAN_CACHE=str(work / "home"))
    done = subprocess.run([str(word) for word in words], cwd=work, env=env, capture_output=True)
    (work / f"{name}.log").write_bytes(done.stdout + b"\n--\n" + done.stderr)
    if done.returncode:
        sys.exit(f"{name} ended with {done.returncode}:\n{(done.stdout + done.stderr).decode('utf-8', 'replace')[-2000:]}")


def rust(args, work, asks):
    (work / "rust.txt").unlink(missing_ok=True)
    words = [args.rust, "--dump", args.recording, "--hour", args.hour, "--camera", "2816,1400,600", "--width", "1280", "--height", "720"]
    words += ["--presentation-time", "10", "--map-time", "10", "--game-dir", args.game, "--user-dir", args.stack, "--out", work / "none.png", "--cards", asks, work / "rust.txt"]
    run(words, work, "rust")
    return cards((work / "rust.txt").read_bytes().decode(), allow_empty=True)


def blood(args, work, *asks):
    (work / "ours.bin").unlink(missing_ok=True)
    program = work / "ours.exe"
    shutil.copy(args.blood, program)
    run([program, "cards", args.game, args.stack, work / "cache", work / "ours.bin", args.recording, args.hour, *asks], work, "ours")
    data, at, texts = (work / "ours.bin").read_bytes(), 0, []
    while at < len(data):
        (size,) = struct.unpack_from("<I", data, at)
        name = data[at + 4 : at + 4 + size].decode()
        at += 4 + size
        (size,) = struct.unpack_from("<Q", data, at)
        if at + 8 + size > len(data):
            raise ValueError(f"{name}: incomplete card")
        texts.append(f"== {name}\n" + data[at + 8 : at + 8 + size].decode())
        at += 8 + size
    whole = "\n".join(texts)
    (work / "ours.txt").write_text(whole, encoding="utf-8", newline="")
    # The program writes down why it stopped and ends as if all were well.
    if texts and texts[-1].startswith("== refused\n"):
        sys.exit(f"ours stopped: {texts[-1][11:]}")
    return cards(whole, allow_empty=True)


def blank(lines):
    return len(lines) < 2 or not lines[1].startswith("title: ") or not (lines[1][7:].strip() or any(line.strip() for line in lines[2:]))


def cards(text, allow_empty=False):
    out, own = {}, None
    for line in text.split("\n"):
        if line.startswith("== "):
            if line[3:] in out:
                raise ValueError(f"{line[3:]}: duplicate answer")
            own = out[line[3:]] = []
        elif own is not None:
            own.append(line)
    held = {}
    for name, lines in out.items():
        if name in ("refused parts", "held", "layers"):
            continue
        while lines and not lines[-1]:
            lines.pop()
        if not name or not lines or not lines[0].startswith("ask: ") or not lines[0][5:].strip():
            raise ValueError(f"{name}: missing question")
        if not allow_empty and blank(lines):
            raise ValueError(f"{name}: empty card")
        held[name] = lines
    return held


def asked(held, path):
    lines = []
    for name, card in held.items():
        # Repeated hovers, including a change of style, are separate calls through the same room.
        if not card[0].startswith(NO_ASK):
            if blank(card):
                raise ValueError(f"{name}: empty card")
            lines.append(f"{name}\t{card[0][5:]}")
    if not lines:
        raise ValueError("no questions")
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="")
    return path


def main():
    parser = argparse.ArgumentParser()
    for name in ("rust", "blood", "game", "stack", "work", "recording"):
        parser.add_argument(f"--{name}", required=True, type=lambda word: Path(word).resolve())
    parser.add_argument("hour")
    parser.add_argument("asks", type=lambda word: Path(word).resolve())
    parser.add_argument("--survey", type=Path, help="write a draft ASKS list from Rust, without comparing")
    args = parser.parse_args()
    work = args.work
    (work / "home").mkdir(parents=True, exist_ok=True)
    shutil.copy(args.blood.with_name("wgpu_native.dll"), work / "wgpu_native.dll")
    if args.survey:
        if args.survey.exists():
            raise ValueError(f"{args.survey} already exists")
        answered = rust(args, work, args.asks)
        check_requests(args.asks, answered)
        asked(answered, args.survey)
        print(f"Survey only. Review {args.survey} before comparison.")
        return
    plan = list(requests(args.asks))
    if not plan or any(not name or not question for name, question in plan):
        raise ValueError("comparison requires an enumerated ASKS file; expand camera requests with --survey")
    fixed = work / "asks.txt"
    if fixed.resolve() != args.asks:
        shutil.copyfile(args.asks, fixed)
    theirs = rust(args, work, fixed)
    ours = blood(args, work, fixed)
    if list(requests(fixed)) != plan:
        raise ValueError("the question list changed during comparison")
    sys.exit(tell(ours, theirs, work))


def told(card):
    """A card without the empty parts at the end of its ask."""
    return [card[0].rstrip("\t"), *card[1:]]


def requests(path):
    seen = set()
    for line in path.read_text(encoding="utf-8").split("\n"):
        if not line:
            continue
        name, _, question = line.partition("\t")
        if name in seen:
            raise ValueError(f"{name}: duplicate question")
        seen.add(name)
        yield name, question.rstrip("\t")


def check_requests(path, answers):
    remaining = set(answers)
    for name, question in requests(path):
        if name.startswith(("places ", "at ", "routes ")) and not question:
            if name.startswith("places "):
                matches = {key for key in remaining if key.startswith("seen from ") and f" {name} " in key}
            elif name.startswith("routes "):
                matches = {key for key in remaining if key.startswith(f"route {name[7:]} look ")}
            else:
                matches = {key for key in remaining if key.startswith(f"seen from {name[3:]} look ") and " places " not in key}
            if not matches:
                raise ValueError(f"{name}: no counters answered")
            if not any(not blank(answers[key]) for key in matches):
                raise ValueError(f"{name}: all {len(matches)} counters answered blank")
            remaining -= matches
        elif name not in answers or told(answers[name])[0] != "ask: " + question:
            raise ValueError(f"{name}: no answer for {question}")
        elif blank(answers[name]):
            raise ValueError(f"{name}: empty card")
        else:
            remaining.remove(name)
    if remaining:
        raise ValueError(f"{min(remaining)}: unplanned card")


def tell(ours, theirs, work):
    kinds, equal = collections.defaultdict(list), 0
    names = dict(requests(work / "asks.txt"))
    for side, answers in (("ours", ours), ("rust", theirs)):
        if list(answers) != list(names):
            print(f"{side}: missing, extra or reordered answers")
            return True
    for name, question in names.items():
        if name not in ours or name not in theirs:
            print(f"{name}: missing card in {', '.join(side for side, held in [('ours', ours), ('rust', theirs)] if name not in held)}")
            continue
        mine, other = told(ours[name]), told(theirs[name])
        if blank(mine) or blank(other):
            print(f"{name}: empty card in {', '.join(side for side, card in [('ours', mine), ('rust', other)] if blank(card))}")
            continue
        if not question or mine[0] != "ask: " + question or other[0] != "ask: " + question:
            print(f"{name}: expected {question}, ours {mine[0]}, rust {other[0]}")
            continue
        equal += mine == other
        for op, a, b, c, d in difflib.SequenceMatcher(None, mine, other, autojunk=False).get_opcodes():
            if op != "equal":
                pair = "\n".join(mine[a:b]), "\n".join(other[c:d])
                kinds[re.sub(r"\d+", "#", repr(pair))].append((name, *pair))
    print(f"{len(names)} cards, {equal} equal, {len(names) - equal} differ in {len(kinds)} kinds")
    for found in sorted(kinds.values(), key=len, reverse=True):
        name, mine, other = found[0]
        print(f"--- {len(found)}x, first {name}\n  ours  : {mine[:700]!r}\n  theirs: {other[:700]!r}")
    extra = {name for side in (ours, theirs) for name in side.keys() - names.keys() if not side[name][0].startswith(NO_ASK)}
    if extra:
        print(f"{len(extra)} unexpected cards, first {min(extra)}")
    return equal != len(names) or not names or bool(extra)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, struct.error) as wrong:
        sys.exit(f"cards: {wrong}")
