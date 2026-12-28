"""Asks the C library and the Blood encoder every case, counts what was compared, and shows the first differences stage by stage (explain.py).

usage: python compare.py REFERENCE BLOOD FOLDER [KIND...] [--threads N...] [--watched WATCHED] [--without-planes]

REFERENCE and WATCHED are programs of build.py, BLOOD is this package, FOLDER holds cases.tsv and films/ from cases.py. Blood is asked once for
each number of threads (1 and 4), every second time with the cases in the opposite order, because neither may change a file. After that the
planes of every picture that was encoded are compared; `--without-planes` leaves that out, for a quicker look at a change that can't touch them.

The app makes opaque pictures only, so Blood takes no others: a film with a pixel that can be seen through has to be refused in exactly the words
NOT_OPAQUE, unless the C library refuses it as well and in the words that Blood has for it.

It ends with 0 only when every case was answered by both sides and nothing differs. In a set with the cases of unit X5 the C side is held against
the answers of the Rust app's own library as well.
"""
import argparse
from pathlib import Path
import re
import sys

from ask import NoSuchMode, Wrong, ask, is_opaque, right_answers
from explain import explain

MOST_SHOWN = 3
NOT_OPAQUE = "refused: The picture is not opaque"
MADE_KINDS = re.findall(r"^@kind\ndef (\w+)", (Path(__file__).resolve().parent / "cases.py").read_text(encoding="utf-8"), re.M)


def is_right(c, said, opaque): return said == c if opaque else said == NOT_OPAQUE or (c.startswith("refused") and said == c)


def answers_of(blood, folder, lines, threads):
    """What Blood says for each number of threads: [(what was asked, answers)], and the faults of the program."""
    rounds, faults = [], []
    for turn, count in enumerate(threads):
        backwards = turn % 2 == 1
        said, wrong = ask(blood, "answers", folder, lines[::-1] if backwards else lines, str(count))
        rounds.append((f"{count} threads{', the last case first' if backwards else ''}", said[::-1] if backwards else said))
        faults += wrong
    return rounds, faults


def planes_that_differ(reference, blood, folder, lines, want, opaque):
    """The numbers of the cases whose planes differ, how many were compared, and faults. A film that is refused has no planes to compare."""
    asked = [i for i, answer in enumerate(want) if opaque[i] and not answer.startswith("refused")]
    (c, broken), (ours, faults) = (ask(program, "planes", folder, [lines[i] for i in asked]) for program in (reference, blood))
    return [i for i, one, other in zip(asked, c, ours) if one != other or not one], len(asked), broken + faults


def table(kinds, want, differ):
    rows = [(name, [i for i, kind in enumerate(kinds) if kind == name]) for name in dict.fromkeys(kinds)]
    print(f"{'kind':12}{'cases':>7}{'refused':>9}{'differ':>8}")
    for name, some in [*rows, ("together", range(len(kinds)))]:
        print(f"{name:12}{len(some):7}{sum(want[i].startswith('refused') for i in some):9}{sum(i in differ for i in some):8}")


def compare(given):
    folder = given.folder.resolve()
    every = (folder / "cases.tsv").read_text(encoding="utf-8").splitlines()
    there = {line.split("\t")[0] for line in every}
    if missing := set(given.kinds) - there:
        raise Wrong(f"no case is of the kind {', '.join(sorted(missing))}; there are {', '.join(sorted(there))}")
    if given.reference.read_bytes() == given.blood.read_bytes():
        raise Wrong("both programs are the same one")
    chosen = [i for i, line in enumerate(every) if not given.kinds or line.split("\t")[0] in given.kinds]
    if not chosen:
        raise Wrong("there are no cases")
    right = right_answers(given.reference, folder, every)
    lines, want = [every[i] for i in chosen], [right[i] for i in chosen]
    kinds = [line.split("\t")[0] for line in lines]
    films = {line.split("\t")[2] for line in lines}
    seen = {film: is_opaque(folder / film) for film in films}
    opaque = [seen[line.split("\t")[2]] for line in lines]

    rounds, faults = answers_of(given.blood, folder, lines, given.threads)
    differ = {}
    for asked, said in rounds:
        for i, (one, other) in enumerate(zip(want, said, strict=True)):
            if not is_right(one, other, opaque[i]):
                differ.setdefault(i, (asked, other))
    planes_line = "the planes (Y, U, V and A) were not compared"
    if not given.without_planes:
        try:
            wrong_planes, count, broken = planes_that_differ(given.reference, given.blood, folder, lines, want, opaque)
            faults += broken
            planes_line = f"the planes of every picture that is encoded, {count} cases: {len(wrong_planes)} differ"
            for i in wrong_planes:
                differ.setdefault(i, ("planes", "other planes"))
        except NoSuchMode as why:
            faults.append(f"{why}, so faults that quantizing hides stay unseen (--without-planes)")

    smallest = {}
    for i in sorted(differ, key=lambda i: (folder / lines[i].split("\t")[2]).stat().st_size):
        smallest.setdefault(kinds[i], i)
    for i in list(smallest.values())[:MOST_SHOWN]:
        asked, said = differ[i]
        print(f"  case {chosen[i]}: {lines[i]}\n      C      {want[i]}\n      Blood  {said} ({asked})")
        if not want[i].startswith("refused") and not said.startswith(("refused", "no answer", "not asked")):
            explain(given.reference, given.blood, given.watched, folder, lines[i])
    (folder / "differ.txt").write_text("".join(f"{chosen[i]}\t{lines[i]}\t{want[i]}\t{differ[i][1]}\t{differ[i][0]}\n" for i in sorted(differ)), encoding="utf-8", newline="\n")

    if (folder / "x5.rust").exists() and "x5" in there:
        rust = (folder / "x5.rust").read_text(encoding="utf-8").splitlines()
        c = [answer for answer, line in zip(right, every) if line.startswith("x5\t")]
        off = sum(a != b for a, b in zip(c, rust)) + abs(len(c) - len(rust))
        print(f"the C side against the Rust app's own library: {len(rust)} cases, {off} differ")
        if off:
            faults.append("the C side is not the library of the Rust app")
    table(kinds, want, differ)
    print(f"asked with {'; '.join(asked for asked, _ in rounds)}\n{planes_line}")
    print(f"{opaque.count(False)} cases can be seen through, so Blood has to refuse them")
    if left_out := [name for name in MADE_KINDS if name not in kinds]:
        print(f"kinds of made films that were not asked: {', '.join(left_out)}")
    for fault in faults[:10]:
        print(f"FAULT: {fault}")
    print("everything is equal" if not differ and not faults else f"NOT EQUAL: {len(differ)} cases differ, {len(faults)} faults")
    return bool(differ or faults)


def main(words):
    parser = argparse.ArgumentParser(usage=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("blood", type=Path)
    parser.add_argument("folder", type=Path)
    parser.add_argument("kinds", nargs="*")
    parser.add_argument("--threads", type=int, nargs="+", default=[1, 4])
    parser.add_argument("--watched", type=lambda path: Path(path).resolve())
    parser.add_argument("--without-planes", action="store_true")
    given = parser.parse_args(words)
    given.reference, given.blood = given.reference.resolve(), given.blood.resolve()
    try:
        return compare(given)
    except (Wrong, NoSuchMode) as why:
        return f"NOT COMPARED: {why}"


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
