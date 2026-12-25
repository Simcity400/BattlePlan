"""Reads what recorded.rs has written: every table at every hour of a recording.

    python rows.py ROWS          each table: hours at which its rows changed, rows at the end, what it said otherwise"""
import struct
import sys
from pathlib import Path

NAMES = [name for name in __import__("re").findall(r"^    (\w+)$", (Path(__file__).resolve().parents[3] / "pkg/record/tables/table.blood").read_text(encoding="utf-8"), 8) if name != "}"]


def hours(path):
    """Each hour, table by number, how it stands: (word, rows or None, reason or missing, was it as before, the hour it was read)."""
    data = memoryview(Path(path).read_bytes())
    assert bytes(data[:8]) == b"BPROWS01"
    count, first, last = struct.unpack_from("<Iii", data, 8)
    at, now = 20, [None] * count
    for hour in range(first, last + 1):
        same = [True] * count
        for table in range(count):
            word, sampled = struct.unpack_from("<Bi", data, at)
            at += 5
            if word:
                same[table] = False
            if word in (3, 5):
                length = struct.unpack_from("<I", data, at)[0]
                now[table] = (word, None, bytes(data[at + 4:at + 4 + length]).decode())
                at += 4 + length
            elif word == 4:
                now[table] = (word, None, "")
            elif word:
                missing = 0
                if word == 2:
                    missing = struct.unpack_from("<I", data, at)[0]
                    at += 4
                rows, length = struct.unpack_from("<II", data, at)
                now[table] = (word, rows, missing)
                at += 8 + length
        yield hour, list(now), same


def main():
    changed, words = {}, {}
    for hour, now, same in hours(sys.argv[1]):
        for table, told in enumerate(now):
            if told and not same[table]:
                changed.setdefault(table, []).append(hour)
                if told[0] != 1:
                    words.setdefault(table, []).append(f"{hour}: {told[2]}")
    for table, name in enumerate(NAMES):
        print(name, len(changed.get(table, [])), now[table][1], *words.get(table, [])[:2], sep="\t")


if __name__ == "__main__":
    main()
