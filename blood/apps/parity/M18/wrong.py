"""Puts ten wrong values into the cards, all in one program: compare.py then has to tell of each.

    python blood/apps/parity/M18/wrong.py apply TREE     changes blood/pkg/map/cards of a worktree; `git checkout` puts it right again

What was found stands in blood/parity/M18.toml."""
from pathlib import Path
import sys

# The file, the right words and the wrong ones.
WRONG = [
    ("arrivals.blood", '("DAYS", .Int32(own / 24)), ("HOURS", .Int32(own % 24))', '("DAYS", .Int32(own / 24)), ("HOURS", .Int32(own % 23))'),
    ("marks.blood", '("NUM_REGIONS", .Int32(every.0))', '("NUM_REGIONS", .Int32(every.0 + 1))'),
    ("routes.blood", "order.sort_by_key { line => line.trade }", "order.sort_by_key { line => line.route.other }"),
    ("regions.blood", "ordered.sort_by_key { row => row.region_slot }", "ordered.sort_by_key { row => row.current }"),
    ("supply.blood", "out.places.sort_by { a, b => b.1.cmp(a.1) }", "out.places.sort_by { a, b => a.1.cmp(b.1) }"),
    ("naval.blood", '"NAVY_REPAIR_POLICY_SPLIT", "ON_OFF", row.repair_split != 0', '"NAVY_REPAIR_POLICY_SPLIT", "ON_OFF", row.repair_split == 0'),
    ("abilities.blood", ".Fixed5(ONE.wrapping_sub(multiplier))", ".Fixed5(multiplier)"),
    ("rosters.blood", "let next = record.derive.air.last_pass(at.hour)", "let next = record.derive.air.last_pass(at.hour - 720)"),
    ("bases.blood", "?.controller)?, number: state, busy: false }", "?.controller)?, number: state + 1, busy: false }"),
    ("provinces.blood", '(5, "FROM_AA")', '(5, "FROM_PLANES")'),
]


def main():
    for name, old, new in WRONG:
        path = Path(sys.argv[2]) / "blood/pkg/map/cards" / name
        text = path.read_text(encoding="utf-8")
        assert text.count(old) == 1, f"{name} holds {text.count(old)} times {old!r}"
        path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values are in")


if __name__ == "__main__":
    main()
