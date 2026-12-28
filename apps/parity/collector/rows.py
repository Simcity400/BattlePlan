"""Reads what recorded.rs has written: every table at every hour of a recording.

    python rows.py ROWS          each table: hours at which its rows changed, rows at the end, what it said otherwise"""
import re
import struct
import sys
from pathlib import Path

PACKAGES = Path(__file__).resolve().parents[3] / "pkg"
NAMES = [name for name in re.findall(r"^    (\w+)$", (PACKAGES / "record/tables/table.blood").read_text(encoding="utf-8"), re.M) if name != "}"]
UNITS = {"divisions": "K5", "characters": "K6", "intel": "K7", "production": "K8", "governance": "K9", "designs": "K10", "air": "K11", "naval": "K12", "sorties": "K13", "projects": "K13", "world": "K14", "combat": "K15", "economy": "K16", "workers": "K2",
         "observe": "K3", "capture": "K17"}
JOBS = {"army": "K5", "designs": "K10", "people": "K6", "projects": "K13", "world": "K14", "telling": "K17"}
SINGLE = {"LexicalTokens": "K2", "NewDivisionEquipment": "K2", "EventFeedHistory": "K3", "ConstructionLineOutput": "K15", "ProvinceNames": "K16", "SliceReads": "K19"}


def told_by():
    """Which unit tells a table, by where `collector.capture.extended` takes its rows from."""
    units = {}
    for path in sorted((PACKAGES / "collector/capture/extended").glob("*.blood")):
        folder = None
        for line in path.read_text(encoding="utf-8").splitlines():
            if re.match(r"(priv |pub )?fn ", line):
                found = re.search(r"move told: collector\.(\w+)", line)
                folder = found and found[1]
            for table in re.findall(r"hour\.tell\(\.(\w+), ", line):
                units[table] = SINGLE.get(table) or UNITS.get(folder) or JOBS[path.stem]
    return units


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
