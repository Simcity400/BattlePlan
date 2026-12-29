"""Where the time of the end-to-end parts goes (Python 3.11+).

    python tools/blood/bill.py DIR                 the table by kind over all parts of a sweep, and the longest parts
    python tools/blood/bill.py DIR NAME[::LOOK]    the longest steps of one part

A sweep (sweep.py) writes DIR/bill/SURFACE.CASE.LOOK.json for each part: a row for everything that took its time,
[WHAT, SECONDS, SECONDS OF A PROCESSOR, WORDS]. SECONDS are its own, without those of the rows inside it, so the rows of a part add up to
the part. The seconds of a processor are those of the programs that the part started, a session that works on meanwhile
included; our own Python is what is left. What a row has more seconds than its programs worked, it waited.
"""
from collections import defaultdict
import contextlib
import json
from pathlib import Path
import sys
import time


class Bill:
    """The rows of one part. One task writes them."""

    def __init__(self):
        self.rows, self.inner, self.worked = [], [[0.0, 0.0]], lambda: 0.0

    @contextlib.contextmanager
    def spent(self, what, words=""):
        began, worked = time.perf_counter(), self.worked()
        self.inner.append([0.0, 0.0])
        try:
            yield
        finally:
            took, work = time.perf_counter() - began, max(0.0, self.worked() - worked)
            inner_took, inner_work = self.inner.pop()
            self.inner[-1][0] += took
            self.inner[-1][1] += work
            self.rows.append([what, round(took - inner_took, 4), round(max(0.0, work - inner_work), 4), str(words)[:160]])


    def take(self, other):
        """The rows of what ran beside others in the row that is being written: it waited while they worked."""
        self.rows += other.rows

    def note(self, reply):
        """Says beside the last row what a command had not seen come when it stopped waiting for it."""
        result = reply.get("result") if isinstance(reply, dict) else None
        if self.rows and isinstance(result, dict) and result.get("waiting"):
            self.rows[-1][3] += f"  STILL WAITS FOR {json.dumps(result['waiting'], ensure_ascii=False)[:200]}"

    def add(self, what, took, work, words=""):
        """A row inside the one that is being written, for what was measured otherwise."""
        self.inner[-1][0] += took
        self.inner[-1][1] += work
        self.rows.append([what, round(took, 4), round(max(0.0, work), 4), str(words)[:160]])


class Unread(Bill):
    """For whoever asks for no bill."""

    def __init__(self):
        super().__init__()
        self.rows = None

    @contextlib.contextmanager
    def spent(self, what, words=""):
        yield

    def add(self, *_):
        pass

    note = take = add


def kind_of(what, words):
    """The kind that a row belongs to in the table."""
    if what != "command":
        return what
    first, *rest = (words.split() or [""])
    if first == "app" and rest[:1] == ["wait"]:
        return "app wait --seconds" if "--seconds" in rest else "app wait"
    return f"{first} {rest[0]}" if first in ("app", "session") and rest else first if first in ("data", "simulator", "render", "export", "recording", "dev", "record", "library", "schema") else "other commands"


def read(folder):
    return {path.stem: json.loads(path.read_text(encoding="utf-8")) for path in sorted((folder / "bill").glob("*.json"))}


def by_kind(bills):
    """{KIND: [ROWS, SECONDS, WORKED, PARTS]}"""
    found = defaultdict(lambda: [0, 0.0, 0.0, set()])
    for part, rows in bills.items():
        for what, took, work, words in rows:
            row = found[kind_of(what, words)]
            row[0] += 1
            row[1] += took
            row[2] += work
            row[3].add(part)
    return {kind: [*row[:3], len(row[3])] for kind, row in found.items()}


def main(argv):
    folder = Path(argv[0])
    bills = read(folder)
    if len(argv) > 1:
        rows = bills[".".join(argv[1].replace("::", "/").split("/"))]
        for what, took, work, words in sorted(rows, key=lambda row: -row[1])[:40]:
            print(f"{took:8.2f} s {work:8.2f} worked  {what}  {words}")
        return 0
    kinds = by_kind(bills)
    total = [sum(row[at] for row in kinds.values()) for at in (0, 1, 2)]
    print(f"{'':28}{'rows':>8}{'seconds':>10}{'worked':>10}{'waited':>10}{'parts':>7}")
    for kind, (count, took, work, parts) in sorted(kinds.items(), key=lambda item: -item[1][1]):
        print(f"{kind:28}{count:8}{took:10.1f}{work:10.1f}{max(0.0, took - work):10.1f}{parts:7}")
    print(f"{'all':28}{total[0]:8}{total[1]:10.1f}{total[2]:10.1f}{max(0.0, total[1] - total[2]):10.1f}{len(bills):7}\n")
    late = [(row[1], part, row[3]) for part, rows in bills.items() for row in rows if "STILL WAITS FOR" in row[3]]
    print(f"{sum(took for took, *_ in late):.1f} s in {len(late)} commands that stopped waiting for something that never came:")
    for took, part, words in sorted(late, reverse=True)[:25]:
        print(f"{took:8.1f} s  {part}: {words}")
    print()
    whole = {part: (sum(row[1] for row in rows), sum(row[2] for row in rows)) for part, rows in bills.items()}
    for part, (took, work) in sorted(whole.items(), key=lambda item: -item[1][0])[:40]:
        most = sorted(rows_of(bills[part]).items(), key=lambda item: -item[1])[:3]
        print(f"{took:8.1f} s {work:8.1f} worked  {part}: " + ", ".join(f"{kind} {seconds:.1f}" for kind, seconds in most))
    return 0


def rows_of(rows):
    found = defaultdict(float)
    for what, took, _, words in rows:
        found[kind_of(what, words)] += took
    return found


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
