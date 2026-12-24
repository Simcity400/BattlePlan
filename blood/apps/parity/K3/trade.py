"""python trade.py RUST OURS [--first N] : compares the tables of the market, hour by hour, and prints what differs.

A table's rows stand in both files only where they are new, other or gone. So both sides are played into tables first, and the tables are compared at every hour,
the events line by line. What ours does more on purpose is set apart and counted by name:

- `renewed`: a table of contracts or agreements that Rust has given up for one hour stays unavailable there until the whole market is read again. Ours is there again
  in the next hour. As long as Rust's says nothing, the rows of ours are checked by ours alone (`parity_k3 made` reads everything a second time).
- `known`: a delivery whose amount Rust can't tell any more, because it gave up the table before.
- `behind`: the hour behind one in which a hook couldn't read something. Rust gives up its events too and reads the market a second time. Its watch of the countries may
  be blind for some hours more (`renewed` as well).
- `named`: an hour in which Rust reads everything anew although its events are complete leaves out the deliveries of that hour without a word. Ours tells them.

- `counted twice`: an agreement ends whose totals Rust couldn't read before. It then tells everything that was ever delivered as delivered in this hour. Ours says that it
  doesn't know.

Words may differ in three cases, both unavailable: Rust keeps the reason of the hour before when a hook fails in two hours in a row, names what happened after a frame was lost
where ours says "lost interval", and for a table that it has given up says what it misses since then.

An event's own number in the table is not compared, for it counts the rows; it must rise. The number of what happened may lie apart by what a hook of Rust's has counted
before it failed, and stays that far apart until the next hook fails. Where Rust has read an agreement a second time its revision begins at 0 again. In the first hour in which one of the two
reads a table again, the fuel that came last is what the game says, from whatever hour.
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


BLIND = "market writer certificate unavailable"
PARTIAL, LOST = "event ledger first/branch/recovery interval is partial", ("event ledger lost interval", "event ledger observation invalidated")
SENT = re.compile(r" kind [34] ")
MISSING = re.compile(r" of (\w+) (\d+) to \d+ kind 34 mode \d+ ordinal [24] ")
WHOSE = re.compile(r" of (\w+) (\d+) to ")
AGREED = re.compile(r"^(.* revision )(\d+)( .* )(-?\d+)$")


def same_agreement(rust, ours, was_reread, shifts):
    if rust == ours:
        return True
    left, right = AGREED.match(rust), AGREED.match(ours)
    return bool(left and right and left[1] == right[1] and left[3] == right[3] and (int(left[2]) - int(right[2]) in shifts or left[2] == "0") and (left[4] == right[4] or was_reread and "0" in (left[4], right[4])))


def number_of(row): return int(row.split(" ", 3)[2])
def words_of(row): return row.split(" ", 3)[3]


class Judge:
    """One game: what Rust has given up in it, and how far the numbers lie apart."""

    def __init__(self, counts, kinds):
        self.counts, self.kinds, self.given_up, self.before, self.apart, self.last, self.may_shift, self.doubtful = counts, kinds, set(), None, 0, -1, False, False
        self.shifts, self.missing = {0}, set()

    def hour(self, a, b):
        wrong = []
        reason, own = a["why"].get("event"), b["why"].get("event")
        failed_before = self.before not in (None, PARTIAL)
        if reason is not None:
            self.doubtful = False
        self.doubtful |= any(table in a["why"] for table in ("contract", "agreement"))
        self.before = reason
        was_reread = reason is not None
        if reason is not None:
            self.may_shift = True
        if self.may_shift and reason is None:
            numbers = {words_of(row): number_of(row) for row in reversed(b["events"])}
            both = next((row for row in a["events"] if words_of(row) in numbers), None)
            if both:
                self.apart, self.may_shift = number_of(both) - numbers[words_of(both)], False
                self.shifts.add(self.apart)
        for table in STANDING:
            was, now = a["why"].get(table), b["why"].get(table)
            is_behind = reason == PARTIAL and failed_before
            if was is not None and now is None and (table in self.given_up or is_behind or was == BLIND):
                self.counts["renewed"] += 1
                self.given_up.add(table)
            elif was is None and now is not None and is_behind:
                self.counts["behind"] += 1
            elif was != now and not (None not in (was, now) and (table in self.given_up or failed_before or was == BLIND)):
                wrong.append(f"{table}: Rust {was!r}, ours {now!r}")
            elif was is not None:
                self.counts["refusals"] += 1
                self.given_up.add(table)
            else:
                self.given_up.discard(table)
                is_fresh = was_reread or table in self.missing
                left, right = a["rows"][table], b["rows"][table]
                self.counts["tables"] += 1
                self.counts["rows"] += len(left)
                differing = [key for key in sorted(left.keys() | right.keys()) if left.get(key) != right.get(key) and not (table == "agreement" and key in left and key in right and same_agreement(left[key], right[key], is_fresh, self.shifts))]
                if differing:
                    lines = [f"{who} {rows[key]}" for key in differing for who, rows in (("Rust", left), ("ours", right)) if key in rows]
                    wrong.append(f"{table}: " + "\n      ".join(lines[:4]))
        self.missing = set(b["why"])
        for row in b["events"]:
            number = int(row.split(" ", 1)[0])
            if number <= self.last or number < number_of(row):
                wrong.append(f"events: {number} behind {self.last}")
            self.last = number
        if reason is not None:
            if own == reason or own == LOST[0] and reason != PARTIAL or failed_before and None not in (own, reason) and PARTIAL not in (own, reason):
                self.counts["refusals"] += 1
            elif own is None and reason == PARTIAL and failed_before:
                self.counts["behind"] += 1
            else:
                wrong.append(f"events: Rust {reason!r}, ours {own!r}")
            return wrong
        if own is not None:
            return [*wrong, f"events: ours {own!r}"]
        left, right = a["events"], b["events"]
        lost = {found.groups() for row in left if (found := MISSING.search(row))} if self.doubtful else set()
        for whose in lost:
            self.counts["known"] += sum(1 for row in left if WHOSE.search(row).groups() == whose and " kind 34 " in row)
        if "agreement" in self.given_up:
            told = [{(WHOSE.search(row).groups(), words_of(row)) for row in rows if SENT.search(row)} for rows in (left, right)]
            unknown = {whose for whose, _ in told[0] - told[1]} - lost
            self.counts["counted twice"] += len(unknown)
            lost |= unknown
        if lost:
            left, right = ([row for row in rows if not (AMOUNT.search(row) and WHOSE.search(row).groups() in lost)] for rows in (left, right))
        if [words_of(row) for row in left] != [words_of(row) for row in right] and not any(AMOUNT.search(row) for row in left):
            plain = [row for row in right if not AMOUNT.search(row)]
            if [words_of(row) for row in left] == [words_of(row) for row in plain]:
                self.counts["named"] += len(right) - len(plain)
                right = plain
        left_lines = [f"{number_of(row) - self.apart} {words_of(row)}" for row in left]
        right_lines = [f"{number_of(row)} {words_of(row)}" for row in right]
        self.counts["events"] += len(left)
        for row in left:
            kind = re.search(r" kind (\d+) ", row)[1]
            self.kinds[kind] = self.kinds.get(kind, 0) + 1
        if left_lines != right_lines:
            lines = [f"{who} {row}" for who, rows, others in (("Rust", left_lines, right_lines), ("ours", right_lines, left_lines)) for row in rows if row not in others]
            wrong.append("events: " + "\n      ".join(lines[:6] or ["in another order"]))
        return wrong


def main():
    rust, ours = hours(sys.argv[1]), hours(sys.argv[2])
    first = int(sys.argv[sys.argv.index("--first") + 1]) if "--first" in sys.argv else 10
    counts, kinds, wrong, judges = dict.fromkeys(("tables", "rows", "events", "refusals", "renewed", "known", "behind", "named", "counted twice"), 0), {}, [], {}
    if rust.keys() != ours.keys():
        wrong.append(f"{len(rust)} hours of Rust's, {len(ours)} of ours")
    for at in rust:
        a, b = rust[at], ours.get(at)
        if b is None or a["lost"] != b["lost"]:
            wrong.append(f"{at}: not in both")
        elif not a["lost"]:
            wrong += [f"{at} {line}" for line in judges.setdefault(at[0], Judge(counts, kinds)).hour(a, b)]
    for line in wrong[:first]:
        print(line[:1500])
    print("events by kind:", ", ".join(f"{kind}: {kinds[kind]}" for kind in sorted(kinds, key=int)))
    print(f"set apart: {counts['renewed']} tables renewed, {counts['known']} deliveries known, {counts['behind']} hours of events behind a refusal, {counts['named']} deliveries named, {counts['counted twice']} agreements counted twice by Rust")
    print(f"{len(rust)} hours: {counts['tables']} tables with {counts['rows']} rows, {counts['events']} events and {counts['refusals']} refusals are equal. What differs: {len(wrong)}")
    sys.exit(bool(wrong))


main()
