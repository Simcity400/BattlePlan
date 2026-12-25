"""Searches with wishes against the pull request's command (Python 3.11+).

    python searches.py ask WISHES OUT PROFILE [SETUP]   writes the lines for `navy replies --ask` out of the wishes that `simulator lab --asks` reads
    python searches.py hold OURS RUST                   OURS/0.json .. against the replies, in their order

A wish is a line of KEY=VALUE: goal, side, change (names or all), production, experience, year, admiral, against, fleets."""
import json
from pathlib import Path
import sys

ALL = "numbers,designs,orders,doctrine,research,admiral,spirits"


def ask(wishes, out, profile, setup="AST:1936 vs HOL:1936"):
    lines = []
    for wish in Path(wishes).read_text().splitlines():
        held = dict(part.split("=", 1) for part in wish.split())
        words = ["simulator", "search", f'"{setup}"', "--goal", held["goal"], "--fleets", held["fleets"]]
        if held.get("side") == "1":
            words += ["--side", "enemy"]
        if "change" in held:
            words += ["--change", ALL if held["change"] == "all" else held["change"]]
        for limit in ("production", "experience", "year", "admiral"):
            if limit in held:
                words += ["--most", f"{limit}={held[limit]}"]
        if "against" in held:
            words += ["--against", '"' + held["against"].replace("_", " ") + '"']
        lines.append(" ".join([*words, "--data", profile]))
    Path(out).write_text("\n".join(lines) + "\n", newline="\n")


def hold(ours, rust):
    replies = sorted(Path(rust).rglob("*.json"))
    mine = sorted(Path(ours).glob("[0-9]*.json"), key=lambda path: int(path.stem))
    bad = 0 if replies and len(replies) == len(mine) else 1
    for own, reply in zip(mine, replies):
        told, theirs = json.loads(own.read_text("utf-8")), json.loads(reply.read_text("utf-8"))
        theirs = theirs.get("data", theirs.get("result", theirs))
        best = [{key: found[key] for key in ("score", "against", "changes", "experience")} for found in told["best"]]
        held = [{key: found[key] for key in ("score", "against", "changes", "experience")} for found in theirs["best"]]
        same = best == held and all(told[key] == theirs[key] for key in ("tried", "battles", "yours"))
        bad += not same
        print(f"{own.name} and {reply.parent.name}/{reply.name}: {told['tried']} fleets, {told['battles']} battles, {len(best)} best, {'equal' if same else 'DIFFERENT'}")
    print(f"{len(mine)} searches against {len(replies)}, {bad} differ")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit({"ask": ask, "hold": hold}[sys.argv[1]](*sys.argv[2:]))
