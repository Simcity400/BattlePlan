"""Compares what both sides have touched and told, step by step.

    python compare.py THEIRS OURS [SHOWN]

A difference is a line that one side has and the other hasn't. Ends with 1 if there is any that isn't allowed by name below. Ours also says whose politics or doctrines a call is about (`whose`, `grants`), by the
player's own look at the memory, and which watch was touched by a family that its MARKS line doesn't name (`unnamed`). With `day` behind SHOWN an hour with gains of doctrines needs its daily hook."""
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


ONE = {"Wars", "WorldTension", "LeaderIdeologies", "CountryNames", "IntelNetworks", "Weather", "TimedResources", "AirClears", "RoleCensus", "CharacterRoster", "Scientists", "OrganisationPolicies", "GameFog", "ProvinceNames", "RegionAccess"}
AGAIN = {"CountryStability", "CountryStabilityLines", "CountryResearch", "CountryTechnologies", "CountryFocuses", "CountryProjects", "CountryAppearances", "CountryCounters", "CountryVisibility"}
LOOKS_AGAIN = {"a29290", "a28770", "d8ea80", "d8e930", "f60170", "f5ffe0", "f5f820", "f60950", "f5ca80", "f60650", "dabf10"}
LOOKS_AGAIN |= {"f615c0", "1175010", "1c7d5e0"}
ENGAGEMENTS = {"147d030", "147f390", "16b4740", "11dcfb0", "c0e940", "c0c660"}


GAINS = {"104c825", "104c82c"}
GAIN = "what a track gains, for the daily hook of its status to tell"
FOLDERS = 10 << 56


def is_nonsense(key):
    """A made-up track may lie so high that its address reaches into the number of the domain. No address of a program does."""
    return key >> 56 > 10 or key & (1 << 56) - 1 >= 1 << 47


def covers(a, b):
    """Whether everybody that `a` names is named by `b` too."""
    return b == ["every"] or a != ["every"] and set(a) <= set(b)


def allowed(name, a, b, one, calls, whose, folders):
    """The rule by which ours may differ, or None. No rule lets ours touch fewer rows than today's app does."""
    if name in ("PoliticsStructure", "Popularities") and a == ["0"] and b:
        named = one.get("CountryStability", []) + whose
        if "every" in named or "-" in named:
            named = ["every"]
        is_right = b == named or len(calls) + len(whose) > 1 and covers(b, named)
        return "by country, where the app has one mark for all" if is_right else None
    if name in ONE and {tuple(a), tuple(b)} == {("0",), ("every",)}:
        return "a watch with one key"
    if name == "ProjectParts" and a == ["every"] and one.get("CountryResets") == ["every"]:
        return "told by the resets of countries alone"
    if name == "OrderMembers" and "c" in calls and covers(a, b):
        return "a deleted army is told to both readers"
    if name == "WingPreferences" and "19d18b0" in calls and not a and b == ["every"]:
        return "a command that can't be read, while the app knows no wing"
    if name == "Doctrines" and calls & GAINS and a != ["every"] and covers([key for key in a if key != str(2 << 56) and int(key) >> 56 != 3 and not is_nonsense(int(key))], b):
        return GAIN
    if name == "Doctrines" and folders and covers(a, b) and (b == ["every"] or set(b) - set(a) <= folders):
        return "that daily hook"
    if name == "Opinions" and "d8f350" in calls and covers(a, b):
        return "an opinion that can't be read is touched"
    if name == "WarHistories" and "d9dbf0" in calls and a == ["every"] and "0" in b:
        return "the reset of a diplomacy at address 0"
    if name in AGAIN and calls & LOOKS_AGAIN and covers(a, b):
        return "looked again after the function"
    return None


HEALTH = "refused 1 building damage health unreadable"
OVERLAP = "event ledger native calls overlap"
NESTED = "a strike within a strike, which the game doesn't have: the app gives the hour up, ours tells both"
WITHIN = {"loss": {"cb99b9", "cb9a09"}, "bombing": {"1163cd0"}}


# Refusals emitted strictly after reading the building health fields in
# `BuildingDamageSites.snapshot` (`building_damage_sites.blood:60-66`),
# `applied_damage` (:217-225), `attribution` (:125-190), and
# `bombing.blood:after_damage` (:61-66). Pre-snapshot errors (game state, clock,
# building vtable/type/status/template, unhooked, census) happen before health
# on both sides and are never excused here.
POST_HEALTH_BOMBING_REFUSALS = frozenset({
    "bombing refused building damage health form unsupported",
    "bombing refused building damage health overflow",
    "bombing refused building damage source kind unreadable",
    "bombing refused building bombing game root changed during native call",
    "bombing refused building bombing return pointer differs",
    "bombing refused building bombing credited damage unreadable",
    "bombing refused building damage post vtable mismatch",
    "bombing refused building damage post type unreadable",
    "bombing refused building damage post status unreadable",
    "bombing refused building damage post template unreadable",
    "bombing refused building damage identity changed during call",
    "bombing refused building damage total level changed during call",
    "bombing refused building damage status vtable mismatch",
    "bombing refused building damage status identity unreadable",
    "bombing refused building damage status scope unsupported",
    "bombing refused building damage location root invalid",
    "bombing refused building damage location outside root",
    "bombing refused building damage location pointer unreadable",
    "bombing refused building damage location vtable mismatch",
    "bombing refused building damage location id unreadable",
    "bombing refused building damage location identity mismatch",
    "bombing refused building damage controller unreadable",
    "bombing refused building damage province state unreadable",
    "bombing refused building damage province state vtable mismatch",
    "bombing refused building damage province state id unreadable",
    "bombing refused building damage state root invalid",
    "bombing refused building damage province state outside root",
    "bombing refused building damage state slot unreadable",
    "bombing refused building damage province state identity mismatch",
    "bombing refused building damage template type mismatch",
    "bombing refused building damage template type unreadable",
    "bombing refused building damage template ordinal unreadable",
    "bombing refused building damage indices invalid",
    "bombing refused building damage template outside indices",
    "bombing refused building damage index unreadable",
    "bombing refused building damage vector invalid",
    "bombing refused building damage index outside vector",
    "bombing refused building damage instance slot unreadable",
    "bombing refused building damage instance differs from status slot",
})


def _is_bombing_row(line):
    parts = line.split(" ", 2)
    return len(parts) == 3 and parts[0] == "bombing" and parts[1].isdigit()


def allowed_told(kind, a, b, calls):
    """The same for what was told: all lines of a kind, of both sides."""
    if a == [f"{kind} refused {OVERLAP}"]:
        if kind == "strike" and calls.count("111fdf0") > 1:
            return NESTED
        if kind in WITHIN and len(b) == 1 and b[0].startswith(f"{kind} refused ") and len(calls_of(calls, WITHIN[kind])) > 1:
            return "two refusals in one hour: the app names the inner call's, ours the first"
    if kind == "strike" and HEALTH in [line.split(" ", 2)[2] for line in a]:
        rest = [[words for words in (line.split(" ", 2)[2] for line in lines) if not words.startswith(("refused 1 ", "building "))] for lines in (a, b)]
        return "the unused bytes in a building's health can't be read" if rest[0] == rest[1] else None
    if kind == "bombing" and a == ["bombing refused building damage health unreadable"]:
        if len(b) == 1 and b[0] in POST_HEALTH_BOMBING_REFUSALS:
            return "the unused bytes in a building's health can't be read"
        if b and all(_is_bombing_row(line) for line in b):
            return "the unused bytes in a building's health can't be read"
        return None
    if len(a) != 1 or len(b) != 1:
        return None
    if a[0] == "loss refused strategic region address overflow" and b[0] == "loss refused strategic region identity or id unreadable":
        return "a region at an address beyond the last one"
    if kind == "engagement" and " refused " in a[0] and " refused " in b[0] and len(calls_of(calls, ENGAGEMENTS)) > 1:
        return "two refusals in one hour: the app names the inner call's, ours the first"
    return None


def calls_of(calls, sites):
    return [site for site in calls if site in sites]


def numbered(lines, more=0):
    """The strikes' lines of a step that have a number, and the lines with `more` on each number."""
    words = [line.split(" ", 2) for line in lines]
    ours = [word for word in words if word[0] == "strike" and word[1].isdigit()]
    return len(ours), [f"strike {int(word[1]) + more} {word[2]}" if word in ours else " ".join(word) for word in words]


def judge(theirs, ours, ahead):
    """The differences of a step: the words for it, what it is about, how it differs, and by which rule it may. The strikes of a whole recording are numbered on and on, so after a step in which one side
    may tell more of them than the other, the numbers differ by `ahead` for good."""
    whose = [line.split()[1] for line in ours if line.startswith("whose ")]
    shares = {line.split()[1] for line in ours if line.startswith("whose ") and line.endswith(" shares")}
    folders = {str(int(line.split()[1]) | FOLDERS) for line in ours if line.startswith("grants ")}
    for line in ours:
        if line.startswith("unnamed "):
            yield f"{line.split()[1]} is touched by a family that its MARKS line doesn't name", f"unnamed-{line.split()[1]}", "stale without that family", None
    ours = [line for line in ours if not line.startswith(("whose ", "grants ", "unnamed "))]
    in_order = next((line.split()[1:] for line in theirs if line.startswith("calls ")), [])
    calls = set(in_order)
    theirs = [line for line in theirs if not line.startswith("calls ")]
    one, two = touched(theirs), touched(ours)
    for name in sorted(one.keys() | two.keys()):
        a, b = one.get(name, []), two.get(name, [])
        if a != b:
            yield f"{name}: Rust {' '.join(a) or 'nothing'}, ours {' '.join(b) or 'nothing'}", name, "every" if b == ["every"] else "more" if covers(a, b) else "missing", allowed(name, a, b, one, calls, whose, folders)
    if two.get("Doctrines") != ["every"] and not folders <= set(two.get("Doctrines", [])):
        yield "the daily hook of a doctrine status doesn't tell that its folders are new", "Doctrines daily", "missing", None
    if two.get("Popularities") != ["every"] and not shares <= set(two.get("Popularities", [])):
        yield f"the daily update of politics doesn't tell that the shares of {' '.join(sorted(shares))} are new", "Popularities shares", "missing", None
    a, b = ([line for line in lines if not line.startswith("touched ")] for lines in (theirs, ours))
    if ahead[0] is None:
        firsts = [next((int(line.split()[1]) for line in lines if line.startswith("strike ") and line.split()[1].isdigit()), None) for lines in (a, b)]
        if None not in firsts:
            ahead[0] = firsts[0] - firsts[1]
    if ahead[0] is not None:
        count, (other, b) = numbered(a)[0], numbered(b, ahead[0])
        ahead[0] += count - other
    for kind in dict.fromkeys(line.split()[0] for line in a + b):
        one, two = ([line for line in lines if line.split()[0] == kind] for lines in (a, b))
        if one != two:
            at = next(i for i in range(max(len(one), len(two))) if one[i:i + 1] != two[i:i + 1])
            words = f"told: Rust {(one[at:at + 1] or ['nothing'])[0]}\n              ours {(two[at:at + 1] or ['nothing'])[0]}"
            rule = allowed_told(kind, one, two, in_order)
            if rule == NESTED:
                ahead[0] = None
            yield words, "told " + (kind if one else "unasked-" + kind), "told", rule


def main():
    shown = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    counts, wrong, seen, rules = Counter(), Counter(), Counter(), Counter()
    one, two = games(sys.argv[1]), games(sys.argv[2])
    steps, ahead = 0, [0]
    gains, grants = Counter(), Counter()
    while True:
        a, b = next(one, None), next(two, None)
        if a is None and b is None:
            break
        if a is None or b is None or a[0] != b[0] or a[1].split()[1] != b[1].split()[1]:
            print("one side has steps that the other hasn't:", a and a[:2], b and b[:2])
            return 1
        steps += 1
        grants[a[0]] += any(line.startswith("grants ") for line in b[2])
        for line in a[2]:
            if line.startswith("calls "):
                counts["calls"] += len(line.split()) - 1
                continue
            counts[" ".join(line.split()[:2]) if line.startswith("touched") else line.split()[0] + (" refused" if " refused" in line[:20] else "")] += 1
        for text, name, how, rule in judge(a[2], b[2], ahead):
            if rule:
                rules[rule] += 1
                gains[a[0]] += rule == GAIN
                continue
            wrong[name, how] += 1
            key = (name, how, " ".join(a[1].split()[2:]))
            seen[key] += 1
            if seen[key] <= 1 and sum(1 for other in seen if other[:2] == key[:2]) <= shown:
                print(f"{a[0]} {a[1]}: {text if len(text) < 400 else text[:300] + ' ... ' + text[-60:]}")
    for game in gains if sys.argv[4:] == ["day"] else ():
        if gains[game] and not grants[game]:
            wrong["Doctrines daily", "missing"] += 1
            print(f"{game}: {gains[game]} gains of doctrines, and no daily hook tells of any")
    print(f"{steps} steps; " + ", ".join(f"{count} {name}" for name, count in sorted(counts.items())))
    print(f"allowed: {', '.join(f'{count} {rule}' for rule, count in rules.items()) or 'nothing'}")
    print(f"{sum(wrong.values())} differences", dict(sorted(wrong.items(), key=lambda one: -one[1])))
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
