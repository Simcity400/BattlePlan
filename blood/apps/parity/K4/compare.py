"""Compares what both sides have touched and told, step by step.

    python compare.py THEIRS OURS [SHOWN]

A difference is a line that one side has and the other hasn't. Ends with 1 if there is any that isn't allowed by name below."""
from collections import Counter
import sys


def games(path):
    game, step, lines = None, None, []
    with open(path, encoding="utf-8") as file:
        for line in file:
            line = line.rstrip("\n")
            if line.startswith(("game ", "step ")):
                if step:
                    yield game, step, lines
                step, lines = None, []
                if line.startswith("game "):
                    game = line
                else:
                    step = line
            else:
                lines.append(line)
    if step:
        yield game, step, lines


def touched(lines):
    return {line.split()[1]: line.split()[2:] for line in lines if line.startswith("touched ")}


# Watches with one key: "it" and "all of it" are the same.
ONE = {"Wars", "WorldTension", "LeaderIdeologies", "CountryNames", "IntelNetworks", "Weather", "TimedResources", "AirClears", "RoleCensus", "CharacterRoster", "Scientists", "OrganisationPolicies", "GameFog", "ProvinceNames", "RegionAccess"}
# Ours looks a second time, after the game's function, whoever was named before it; today's app does so only when there were two or the name may change.
AGAIN = {"CountryStability", "CountryStabilityLines", "CountryResearch", "CountryTechnologies", "CountryFocuses", "CountryProjects", "CountryAppearances", "CountryCounters", "CountryVisibility"}
LOOKS_AGAIN = {"a29290", "a28770", "d8ea80", "d8e930", "f60170", "f5ffe0", "f5f820", "f60950", "f5ca80", "f60650", "dabf10"}


# Where the app taps what a track gains in a day: it names the track (domain 3) and track 0 (domain 2).
GAINS = {"104c825", "104c82c"}


def covers(a, b):
    """Whether everybody that `a` names is named by `b` too."""
    return b == ["every"] or a != ["every"] and set(a) <= set(b)


def allowed(name, a, b, one, calls):
    """The rule by which ours may differ, or None. No rule lets ours touch fewer rows than today's app does."""
    if name in ("PoliticsStructure", "Popularities") and a == ["0"] and b:
        return "by country, where the app has one mark for all"
    if name in ONE and {tuple(a), tuple(b)} == {("0",), ("every",)}:
        return "a watch with one key"
    if name == "ProjectParts" and a == ["every"] and one.get("CountryResets") == ["every"]:
        return "told by the resets of countries alone"
    if name == "OrderMembers" and "c" in calls and covers(a, b):
        return "a deleted army is told to both readers"
    if name == "WingPreferences" and "19d18b0" in calls and not a and b == ["every"]:
        return "a command that can't be read, while the app knows no wing"
    if name == "Doctrines" and calls & GAINS and a != ["every"] and covers([key for key in a if key != str(2 << 56) and int(key) >> 56 != 3], b):
        return "what a track gains: told by the daily hook of its status, in the same hour"
    if name == "Doctrines" and "1467b70" in calls and covers(a, b):
        return "that daily hook"
    if name == "Opinions" and "d8f350" in calls and covers(a, b):
        return "an opinion that can't be read is touched"
    if name in AGAIN and calls & LOOKS_AGAIN and covers(a, b):
        return "looked again after the function"
    return None


def judge(theirs, ours):
    """The differences of a step: the words for it, what it is about, how it differs, and by which rule it may."""
    calls = set(next((line.split()[1:] for line in theirs if line.startswith("calls ")), []))
    theirs = [line for line in theirs if not line.startswith("calls ")]
    one, two = touched(theirs), touched(ours)
    for name in sorted(one.keys() | two.keys()):
        a, b = one.get(name, []), two.get(name, [])
        if a != b:
            yield f"{name}: Rust {' '.join(a) or 'nothing'}, ours {' '.join(b) or 'nothing'}", name, "more" if covers(a, b) else "missing", allowed(name, a, b, one, calls)
    a, b = ([line for line in lines if not line.startswith("touched ")] for lines in (theirs, ours))
    for x in range(max(len(a), len(b))):
        p, q = a[x] if x < len(a) else "nothing", b[x] if x < len(b) else "nothing"
        if p != q:
            yield f"told: Rust {p}\n              ours {q}", "told " + (p if p != "nothing" else q).split()[0], "told", None
            break


def main():
    shown = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    counts, wrong, seen, rules = Counter(), Counter(), Counter(), Counter()
    one, two = games(sys.argv[1]), games(sys.argv[2])
    steps = 0
    while True:
        a, b = next(one, None), next(two, None)
        if a is None and b is None:
            break
        if a is None or b is None or a[0] != b[0] or a[1].split()[1] != b[1].split()[1]:
            print("one side has steps that the other hasn't:", a and a[:2], b and b[:2])
            return 1
        steps += 1
        for line in a[2]:
            if line.startswith("calls "):
                counts["calls"] += len(line.split()) - 1
                continue
            counts[" ".join(line.split()[:2]) if line.startswith("touched") else line.split()[0] + (" refused" if " refused" in line[:20] else "")] += 1
        for text, name, how, rule in judge(a[2], b[2]):
            if rule:
                rules[rule] += 1
                continue
            wrong[name, how] += 1
            key = (name, how, " ".join(a[1].split()[2:]))
            seen[key] += 1
            if seen[key] <= 1 and sum(1 for other in seen if other[:2] == key[:2]) <= shown:
                print(f"{a[0]} {a[1]}: {text if len(text) < 400 else text[:300] + ' ... ' + text[-60:]}")
    print(f"{steps} steps; " + ", ".join(f"{count} {name}" for name, count in sorted(counts.items())))
    print(f"allowed: {', '.join(f'{count} {rule}' for rule, count in rules.items()) or 'nothing'}")
    print(f"{sum(wrong.values())} differences", dict(sorted(wrong.items(), key=lambda one: -one[1])))
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
