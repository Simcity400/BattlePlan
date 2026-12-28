"""What rows that have left cost a long run: rows of each table that there ever were against those alive at the end, and the bytes of its epochs' openings.

    python rows.py SURVEY [COUNT]        SURVEY of `parity_decades survey`: the tables with the most rows that are gone, times their columns

A row keeps its number for the rest of its run, so each epoch that opens and each hour that is read walks all of them."""
import collections
import sys

rows, columns = {}, collections.Counter()
for line in open(sys.argv[1], encoding="utf-8"):
    words = line.rstrip("\n").split("\t")
    if words[0] == "table" and words[3] == "state":
        rows[words[2]] = int(words[4]), int(words[6])
    elif words[0] == "column":
        columns[words[2]] += 1
ever, alive = sum(all_ for all_, _ in rows.values()), sum(now for _, now in rows.values())
cells = sum(all_ * columns[name] for name, (all_, _) in rows.items()), sum(now * columns[name] for name, (_, now) in rows.items())
print(f"all tables: {ever} rows ever, {alive} alive at the end; {cells[0]} cells ever, {cells[1]} alive")
for name, (all_, now) in sorted(rows.items(), key=lambda one: -(one[1][0] - one[1][1]) * columns[one[0]])[:int(sys.argv[2]) if len(sys.argv) > 2 else 15]:
    print(f"{name}: {all_} ever, {now} alive, {columns[name]} columns")
