"""Asks both sides every case and prints how much was compared and what differs.

usage: python compare.py ORACLE BLOOD FOLDER KIND... [--rust]
ORACLE and BLOOD are the two programs, FOLDER holds KIND.tsv from cases.py. The Rust answers are kept beside the cases; --rust asks again.
Where the Rust library stops the program ("panicked") Blood must refuse the file, and the case is counted by itself.
"""
import subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PARTS = 4


def answers(program, words, folder, kind, side):
    lines = (folder / f"{kind}.tsv").read_text(encoding="utf-8").splitlines()
    def part(number):
        cases, out = folder / f"{kind}.{side}.{number}.cases", folder / f"{kind}.{side}.{number}.out"
        cases.write_text("\n".join(lines[number::PARTS]) + "\n", encoding="utf-8", newline="\n")
        done = subprocess.run([program, *words, str(cases), str(out)], capture_output=True, text=True, encoding="utf-8", errors="replace")
        said = out.read_text(encoding="utf-8").splitlines() if out.exists() and done.returncode == 0 else []
        cases.unlink(); out.unlink(missing_ok=True)
        if len(said) != len(lines[number::PARTS]): print(f"{side} stopped in part {number} of {kind} ({done.returncode}): {done.stderr.strip()[-600:]}")
        return [line.split("\t", 1)[1] for line in said]
    with ThreadPoolExecutor(PARTS) as pool: parts = list(pool.map(part, range(PARTS)))
    whole = [None] * len(lines)
    for number, said in enumerate(parts):
        for at, text in enumerate(said): whole[number + at * PARTS] = text
    return lines, whole


def main():
    words = [w for w in sys.argv[1:] if w != "--rust"]
    oracle, blood, folder, kinds = words[0], words[1], Path(words[2]), words[3:]
    failed = False
    for kind in kinds:
        kept = folder / f"{kind}.rust"
        if not kept.exists() or "--rust" in sys.argv or kept.stat().st_mtime < (folder / f"{kind}.tsv").stat().st_mtime:
            kept.write_text("\n".join(text or "?" for text in answers(oracle, ["answers"], folder, kind, "rust")[1]) + "\n", encoding="utf-8", newline="\n")
        want = kept.read_text(encoding="utf-8").splitlines()
        lines, got = answers(blood, [], folder, kind, "blood")
        differ = [i for i in range(len(lines)) if want[i] != got[i] and not (want[i] == "panicked" and (got[i] or "").startswith("refused"))]
        told = [f"{i}\t{lines[i]}\n    rust  {want[i][:400]}\n    blood {(got[i] or 'nothing')[:400]}\n" for i in differ]
        (folder / f"{kind}.differ").write_text("".join(told), encoding="utf-8", newline="\n")
        print("".join(told[:6]), end="")
        refused = sum(text.startswith("refused") for text in want)
        print(f"{kind}: {len(lines)} cases, {refused} of them refused, {want.count('panicked')} where Rust stops, {len(differ)} differ")
        failed |= bool(differ) or "?" in want
    return failed


if __name__ == "__main__": sys.exit(main())
