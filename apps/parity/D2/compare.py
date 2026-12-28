"""D2's comparison: every picture that the Rust renderer drew, drawn once more by `draw.card` (Python 3.11+).

    python compare.py --program PARITY_D2 --reference CARD_REFERENCE --out DIR [--sessions N] [--tapes DIR]
                      [--app BATTLEPLAN --recording FILE --game DIR --user DIR]

Run it under a card ticket: it draws. --reference and --app are the Rust programs of README.md, whose renderer writes a tape of what
it is told and of what it drew. --sessions made-up sessions are taped with the first (default 48), as many calm ones and as many in
which the pages of letters are full, and with --app the eleven built-in pages, dark at scale 1 and light at 1.5. `PARITY_D2 --check
--agree` plays each tape, compares every picture with Rust's and with one that is drawn from nothing, and what the card holds of a
sheet with the sheet. `PARITY_D2 --alone` and `--lived` need no Rust. --out is a new folder.
The tapes stay in the folder --tapes, and one that lies there is not made again: use another folder when the Rust side has changed.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys

import pages

AT_ONCE = 8
KINDS = {"made": (1, 16), "calm": (1000, 40), "full": (2000, 24)}
ALONE = 6
LIVED = 6
LIMIT = 1800


def main():
    parser = argparse.ArgumentParser()
    for name in ("program", "reference", "out"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve(), required=True)
    for name in ("app", "recording", "game", "user"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve())
    parser.add_argument("--sessions", type=int, default=48)
    parser.add_argument("--tapes", type=lambda text: Path(text).resolve())
    ask = parser.parse_args()
    ask.out.mkdir(parents=True)
    tapes = ask.tapes or ask.out
    tapes.mkdir(parents=True, exist_ok=True)
    failed = []

    def run(what, words):
        done = subprocess.run([str(word) for word in words], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=LIMIT)
        print(done.stdout + done.stderr[-2000:], end="", flush=True)
        if done.returncode:
            failed.append(f"{what}: exit {done.returncode}")

    def play(name, record):
        tape = tapes / f"{name}.tape"
        if not tape.exists():
            unfinished = tape.with_suffix(".unfinished")
            unfinished.unlink(missing_ok=True)
            if said := record(unfinished):
                failed.append(f"taping {name}: {said}")
                return
            unfinished.rename(tape)
        run(name, [ask.program, tape, "--check", "--agree"])
        if not ask.tapes:
            tape.unlink()

    def tape_sessions(first, count, pictures):
        def record(tape):
            done = subprocess.run([str(ask.reference), str(first), str(count), str(pictures)], capture_output=True, text=True, errors="replace", timeout=LIMIT, env={**os.environ, "BATTLEPLAN_REFERENCE_CARD": str(tape)})
            return done.returncode and f"exit {done.returncode} {done.stderr[-500:]}"
        return record

    def tape_pages(scheme, scale):
        def record(tape):
            refused = pages.record(ask.app, ask.recording, ask.game, ask.user, scheme, scale, ask.out / "run", tape)
            return refused and f"the app refused {refused} commands"
        return record

    vectors = ask.out / "vectors.txt"
    vectors.write_text(subprocess.run([str(ask.reference), "vectors"], capture_output=True, text=True, check=True, timeout=LIMIT).stdout, encoding="utf-8", newline="\n")
    run("vectors", [ask.program, "--vectors", vectors])
    run("alone", [ask.program, "--alone", ALONE])
    run("lived", [ask.program, "--lived", LIVED])
    for kind, (start, pictures) in KINDS.items():
        for done in range(0, ask.sessions, AT_ONCE):
            play(f"{kind}-{start + done}", tape_sessions(start + done, min(AT_ONCE, ask.sessions - done), pictures))
    if ask.app:
        for scheme, scale in (("dark", "1"), ("light", "1.5")):
            play(scheme, tape_pages(scheme, scale))
    print(f"{len(failed)} FAILED: {'; '.join(failed)}" if failed else "ALL PASS")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
