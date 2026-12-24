"""D2's comparison: every picture that the Rust renderer drew, drawn once more by `draw.card` (Python 3.11+).

    python compare.py --program PARITY_D2 --reference CARD_REFERENCE --out DIR [--sessions N] [--keep]
                      [--app BATTLEPLAN --recording FILE --game DIR --user DIR]

Run it under a card ticket: it draws. --reference and --app are the Rust programs of README.md, whose renderer writes a tape of what
it is told and of what it drew. --sessions made-up sessions are taped with the first (default 48), as many calm ones and as many in
which the pages of letters are full, and with --app the eleven built-in pages, dark at scale 1 and light at 1.5. `PARITY_D2 --check
--agree` plays each tape, compares every picture with Rust's and with one that is drawn from nothing, and what the card holds of a
sheet with the sheet. `PARITY_D2 --alone` and `--lived` need no Rust. DIR is a new folder; --keep leaves the tapes there.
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
    parser.add_argument("--keep", action="store_true")
    ask = parser.parse_args()
    ask.out.mkdir(parents=True)
    failed = []

    def run(what, words, **more):
        done = subprocess.run([str(word) for word in words], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=LIMIT, env={**os.environ, **more})
        print(done.stdout + done.stderr[-2000:], end="", flush=True)
        if done.returncode:
            failed.append(f"{what}: exit {done.returncode}")
        return done.stdout

    def play(tape):
        run(tape.stem, [ask.program, tape, "--check", "--agree"])
        if not ask.keep:
            tape.unlink()

    vectors = ask.out / "vectors.txt"
    vectors.write_text(subprocess.run([str(ask.reference), "vectors"], capture_output=True, text=True, check=True, timeout=LIMIT).stdout, encoding="utf-8", newline="\n")
    run("vectors", [ask.program, "--vectors", vectors])
    run("alone", [ask.program, "--alone", ALONE])
    run("lived", [ask.program, "--lived", LIVED])
    for kind, (start, pictures) in KINDS.items():
        for done in range(0, ask.sessions, AT_ONCE):
            tape = ask.out / f"{kind}-{start + done}.tape"
            run(f"taping {tape.stem}", [ask.reference, start + done, min(AT_ONCE, ask.sessions - done), pictures], BATTLEPLAN_REFERENCE_CARD=str(tape))
            play(tape)
    if ask.app:
        for scheme, scale in (("dark", "1"), ("light", "1.5")):
            tape = ask.out / f"{scheme}.tape"
            if refused := pages.record(ask.app, ask.recording, ask.game, ask.user, scheme, scale, ask.out / "run", tape):
                failed.append(f"{scheme}: the app refused {refused} commands")
            play(tape)
    print(f"{len(failed)} FAILED: {'; '.join(failed)}" if failed else "ALL PASS")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
