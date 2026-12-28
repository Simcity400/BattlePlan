"""Checks that rooms.tables() drops only lexicon and digest from run 0 first lines, keeping all other fields compared."""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import rooms

BASE = [
    "records chunks 1 runs 1 digest 1111111111111111",
    "run 0 first 60000 through 60149 finished true reason Start join None candidates [] branch Some(1) loaded None tables 535 lexicon 120 digest aaaaaaaaaaaaaaaa",
    "run 0 recorded 532 standings 1 digest 1234567890abcdef",
    "run 0 recorded 0 column Value(0) epochs 1 changes 1 jumps 0 moves 1 digest bbbbbbbbbbbbbbbb hours 150 in 1 digest cccccccccccccccc",
]
ALLOWED_DIFF = [
    "records chunks 2 runs 1 digest 2222222222222222",
    "run 0 first 60000 through 60149 finished true reason Start join None candidates [] branch Some(1) loaded None tables 535 lexicon 121 digest dddddddddddddddd",
    "run 0 recorded 532 standings 1 digest fedcba0987654321",
    "run 0 recorded 0 column Value(0) epochs 1 changes 1 jumps 0 moves 1 digest bbbbbbbbbbbbbbbb hours 150 in 1 digest cccccccccccccccc",
]


def main():
    assert rooms.tables(BASE) == rooms.tables(ALLOWED_DIFF), "lexicon/digest difference on run 0 first must be ignored"
    assert rooms.without_532(BASE)[0] == BASE[0], "without_532 must keep records lines"
    assert rooms.without_532(BASE)[1:] == rooms.without_532(ALLOWED_DIFF)[1:], "without_532 must ignore table 532 and run 0 lexicon/digest"
    mutations = [
        ("through", BASE[1].replace("through 60149", "through 60148")),
        ("finished", BASE[1].replace("finished true", "finished false")),
        ("reason", BASE[1].replace("reason Start", "reason Load")),
        ("join", BASE[1].replace("join None", "join Some(Join { parent: RunId(0), hour: 60000, evidence: Counters, carried: true })")),
        ("branch", BASE[1].replace("branch Some(1)", "branch Some(2)")),
        ("tables", BASE[1].replace("tables 535", "tables 534")),
    ]
    missed = [name for name, line in mutations if rooms.tables(BASE) == rooms.tables([BASE[0], line, BASE[2], BASE[3]])]
    if missed:
        print(f"FAIL rooms.tables ignored differences in run 0 first fields: {', '.join(missed)}")
        return 1
    print("PASS rooms.tables compares all fields of run 0 first except lexicon and digest")
    return 0


if __name__ == "__main__":
    sys.exit(main())
