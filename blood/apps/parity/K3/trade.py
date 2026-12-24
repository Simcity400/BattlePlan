"""python trade.py RUST OURS [--first N] : compares the tables of the market, hour by hour, and prints what differs.

A table's rows stand in both files only where they are new, other or gone. So both sides are played into tables first, and the tables are compared at every hour,
the events line by line. Two things are set apart and counted by name, for ours does more there on purpose:

- `renewed`: a table of contracts or agreements that Rust has given up for one hour stays unavailable there until the whole market is read again. Ours is there again
  in the next hour. As long as Rust's says nothing, the rows of ours are checked by ours alone (`parity_k3 made` reads everything a second time).
- `named`: an hour in which Rust reads everything anew although its events are complete leaves out the deliveries of that hour without a word. Ours tells them, or why it can't.
"""
import re
import sys

STANDING = ("country", "contract", "agreement")
AMOUNT = re.compile(r" kind (3|4|20|34) ")


def key_of(table, line):
    first = line.split(" ", 1)[0]
    if table == "country":
        return int(first)
    words = first.split("/")
    seller, number = int(words[0]), int(words[1], 16)
    return seller << 72 | number << 8 | int(words[2]) if table == "contract" else seller << 64 | number


def hours(path):
    """For every game and hour: the three tables (or why there is none) and the events."""
    game, tables, found = None, None, {}
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        word, _, rest = line.partition(" ")
        if word == "game":
            game, tables = rest, {table: {} for table in STANDING}
        elif word == "hour":
            hour = {"lost": rest.endswith("lost"), "events": [], "why": {}, "rows": None}
            found[game, rest.split()[0]] = hour
        elif rest.startswith("unavailable: "):
            hour["why"][word] = rest.removeprefix("unavailable: ")
        elif word == "event":
            hour["events"].append(rest)
        elif rest.startswith("gone "):
            high, low = rest.removeprefix("gone ").split(":")
            tables[word] = {key: row for key, row in tables[word].items() if key != int(high, 16) << 64 | int(low, 16)}
        else:
            tables[word] = {**tables[word], key_of(word, rest): rest}
        if tables is not None and found and word != "game":
            hour["rows"] = tables.copy()
    return found


def without_revision(row): return re.sub(r" revision \d+ ", " ", row)
def without_numbers(row): return re.sub(r"^\d+ number \d+ ", "", row)


def main():
    rust, ours = hours(sys.argv[1]), hours(sys.argv[2])
    first = int(sys.argv[sys.argv.index("--first") + 1]) if "--first" in sys.argv else 10
    counts = dict.fromkeys(("tables", "rows", "events", "refusals", "renewed", "named"), 0)
    kinds, wrong, given_up = {}, [], set()
    if rust.keys() != ours.keys():
        wrong.append(f"{len(rust)} hours of Rust's, {len(ours)} of ours")
    for at in rust:
        a, b = rust[at], ours.get(at)
        if b is None or a["lost"]:
            continue
        for table in STANDING:
            was, now = a["why"].get(table), b["why"].get(table)
            place = (at[0], table)
            if was is not None and now is None and place in given_up:
                counts["renewed"] += 1
                continue
            if was != now:
                wrong.append(f"{at} {table}: Rust {was!r}, ours {now!r}")
            elif was is not None:
                counts["refusals"] += 1
                given_up.add(place)
            else:
                left, right = a["rows"][table], b["rows"][table]
                if place in given_up and table == "agreement":
                    left, right = ({key: without_revision(row) for key, row in rows.items()} for rows in (left, right))
                given_up.discard(place)
                counts["tables"] += 1
                counts["rows"] += len(left)
                if left != right:
                    lines = [f"{who} {rows[key]}" for key in sorted(left.keys() | right.keys()) for who, rows in (("Rust", left), ("ours", right)) if left.get(key) != right.get(key) and key in rows]
                    wrong.append(f"{at} {table}: " + "\n      ".join(lines[:4]))
        if a["why"].get("event") != b["why"].get("event"):
            wrong.append(f"{at} events: Rust {a['why'].get('event')!r}, ours {b['why'].get('event')!r}")
        elif "event" in a["why"]:
            counts["refusals"] += 1
        else:
            left, right = a["events"], b["events"]
            if left != right and not any(AMOUNT.search(row) for row in left):
                plain = [without_numbers(row) for row in right if not AMOUNT.search(row)]
                if [without_numbers(row) for row in left] == plain:
                    counts["named"] += len(right) - len(plain)
                    continue
            counts["events"] += len(left)
            for row in left:
                kind = re.search(r" kind (\d+) ", row)[1]
                kinds[kind] = kinds.get(kind, 0) + 1
            if left != right:
                lines = [f"{who} {row}" for who, rows, others in (("Rust", left, right), ("ours", right, left)) for row in rows if row not in others]
                wrong.append(f"{at} events: " + "\n      ".join(lines[:6]))
    for line in wrong[:first]:
        print(line[:1500])
    print("events by kind:", ", ".join(f"{kind}: {kinds[kind]}" for kind in sorted(kinds, key=int)))
    print(f"set apart: {counts['renewed']} tables that ours has again before Rust, {counts['named']} deliveries that Rust leaves out")
    print(f"{len(rust)} hours: {counts['tables']} tables with {counts['rows']} rows, {counts['events']} events and {counts['refusals']} refusals are equal. What differs: {len(wrong)}")
    sys.exit(bool(wrong))


main()
