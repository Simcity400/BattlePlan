"""Lays ten wrong values into the simulator, each behind a number that the program takes as --slip N (Python 3.11+).
--slip 11 is none of them: it breaks parts, rolls rescue and counts a crew as pull request #2060 does (`part-before-blow`, `rescued-once` and `crew` in sim-joined.toml), so that whatever still differs from Rust then is a fault of ours.

    python bend.py BLOOD       BLOOD is the folder `blood` of a checkout without changes; `git checkout -- blood` takes them out again

Every place has to be there exactly once, or nothing is written. The number travels in Rules, Drafts and Tally, which nobody else may use for it."""
from pathlib import Path
import sys

BATTLE, LOADOUT, FIGHTS = "pkg/simulator/battle/", "pkg/simulator/loadout/", "pkg/simulator/fights/"
MAIN = "apps/parity/sim-joined/main.blood"
SLIPS = {
    1: ("a rivalry does not count in the hunt", BATTLE + "spotting.blood", "rivalries.of(own, rival).spotting + SCALE", "(if rules.slip == 1 { 0 } else { rivalries.of(own, rival).spotting }) + SCALE"),
    2: ("`<=` for `<` where a force is whole enough to be sent", BATTLE + "spotting.blood", "repaired: least < whole,", "repaired: least < whole || (rules.slip == 2 && least == whole),"),
    3: ("of equal favourites of two lanes the first lane wins, not the first ship", BATTLE + "targets.blood", "(heaviest == best && marks.favourites[cell] < favourite)", "(heaviest == best && marks.favourites[cell] < favourite && marks.slip != 3)"),
    4: ("of two equal carriers the last guards the convoys", BATTLE + "air.blood", "(planes == most && trial.first[foe] + host < guarded)", "(planes == most && (trial.first[foe] + host < guarded) != (rules.slip == 4))"),
    5: ("sixteen ships keep the weight of their heaviest after she has gone", BATTLE + "targets.blood", "if marks.tops[cblk] == before {", "if marks.tops[cblk] == before && marks.slip != 5 {"),
    6: ("the sums of an admiral's ships do not hear that he has learned", BATTLE + "learning.blood", "        officer.improved = true\n", "        officer.improved = rules.slip != 6\n"),
    7: ("the sums of a ship do not hear that her crew has risen a level", BATTLE + "learning.blood", "                battle.members[who].stale = true\n", "                if trial.rules.slip != 7 { battle.members[who].stale = true }\n"),
    8: ("a ship that is hit keeps her weight as a target", BATTLE + "guns.blood", "else { weighs(trial, mut battle, who) }\n}", "else if trial.rules.slip != 8 { weighs(trial, mut battle, who) }\n}"),
    9: ("a country with other bonuses of its own is taken for one that is known", LOADOUT + "drafts.blood", "        if drafts.countries[at].is_of(nation) {",
        "        if drafts.countries[at].is_of(nation) || (drafts.slip == 9 && drafts.countries[at].doctrine == nation.doctrine && drafts.countries[at].ideas == nation.ideas && drafts.countries[at].technologies == nation.technologies) {"),
    10: ("the typical battle is the last of equals", FIGHTS + "tally.blood", "game.number.total_cmp(away, nearest) is .Less {", "game.number.total_cmp(away, nearest) is .Less || (tally.slip == 10 && away == nearest) {"),
}
CARRIED = [
    # --slip 11, the pull request's way: every blow of a volley first, then for each of them its part, and the sinking with its roll of rescue again.
    (BATTLE + "guns.blood", "    if part != NOBODY { breaks(trial, mut battle, who, part) }\n    take(", "    if part != NOBODY && trial.rules.slip != 11 { breaks(trial, mut battle, who, part) }\n    take("),
    (BATTLE + "guns.blood", "    let (is_hit, criticals, lost): (bool, u32, i64) = (false, 0, 0)\n", "    let (is_hit, criticals, lost): (bool, u32, i64) = (false, 0, 0)\n    let blows: Vec<(u64, i64, u32)> = []\n"),
    (BATTLE + "guns.blood", "        lost += suffers(trial, mut battle, target, blow, part)\n", "        let took = suffers(trial, mut battle, target, blow, part)\n        lost += took\n        if rules.slip == 11 { blows.push((part, took, if critical { 1 } else { 0 })) }\n"),
    (BATTLE + "guns.blood", "    wounds(trial, mut battle, target, cause, who, lost, criticals)\n", """    if rules.slip != 11 { return wounds(trial, mut battle, target, cause, who, lost, criticals) }
    for (part, took, critical) in blows {
        if part != NOBODY { breaks(trial, mut battle, target, part) }
        wounds(trial, mut battle, target, cause, who, took, critical)
    }
"""),
    (BATTLE + "guns.blood", "@overflow(wrap)\npriv fn breaks(", "@overflow(wrap)\nfn breaks("),
    (BATTLE + "air.blood", "    let lost = suffers(trial, mut battle, target, blow, part)\n", "    let lost = suffers(trial, mut battle, target, blow, part)\n    if trial.rules.slip == 11 && part != NOBODY { breaks(trial, mut battle, target, part) }\n"),
    # The two-lane shortcut and the general loop must disagree with the game in the same way.
    (BATTLE + "targets.blood", "(h1 == best && marks.favourites[c1] < favourite)", "(h1 == best && marks.favourites[c1] < favourite && marks.slip != 3)"),
    (BATTLE + "rules.blood", "pub struct Rules {\n", "pub struct Rules {\n    pub slip: u64 = 0\n"),
    (BATTLE + "targets.blood", "struct Marks {\n", "struct Marks {\n    slip: u64 = 0\n"),
    (BATTLE + "muster.blood", "    own.marks.clear(", "    own.marks.slip = trial.rules.slip\n    own.marks.clear("),
    (LOADOUT + "drafts.blood", "pub struct Drafts {\n", "pub struct Drafts {\n    pub slip: u64\n"),
    (LOADOUT + "drafts.blood", "Drafts { digest: [0; 32], round: 1,", "Drafts { slip: 0, digest: [0; 32], round: 1,"),
    (LOADOUT + "drafts.blood", "    drafts = Drafts.new()\n", "    let slip = drafts.slip\n    drafts = Drafts.new()\n    drafts.slip = slip\n"),
    (FIGHTS + "fights.blood", "pub struct Workers { priv runs", "pub struct Workers { pub slip: u64, priv runs"),
    (FIGHTS + "fights.blood", "Workers { runs: std", "Workers { slip: 0, runs: std"),
    (FIGHTS + "fights.blood", "    let goal = std.num.max(most, 1)\n", "    tallies[0].slip = workers.slip\n    let goal = std.num.max(most, 1)\n"),
    (MAIN, "    let battle = assembled(own, setup, mut drafts) catch { failed => return", "    drafts.slip = slip\n    let battle = assembled(own, setup, mut drafts) catch { failed => return"),
    (MAIN, "fn told_plan(own: simulator.loadout.Content, setup: naval.setup.Setup, mut drafts: simulator.loadout.Drafts)", "fn told_plan(own: simulator.loadout.Content, setup: naval.setup.Setup, slip: u64, mut drafts: simulator.loadout.Drafts)"),
    (MAIN, "let text = told_plan(own, case.setup, mut drafts)", "let text = told_plan(own, case.setup, slip, mut drafts)"),
    (MAIN, "told_plan(own, case.setup, mut drafts))?", "told_plan(own, case.setup, 0, mut drafts))?"),
    (MAIN, "fn digests(own: simulator.loadout.Content, cases: [Case])", "fn crew_of_2060(men: i32) -> i32 { if men > 21_474 { 0 } else { men * 100_000 } }\nfn digests(own: simulator.loadout.Content, slip: u64, cases: [Case])"),
    # Men times 100,000, and nobody aboard where that has no room.
    (MAIN, 'digests(opened.own, cases)', 'digests(opened.own, asked.number("slip", 0)?, cases)'),
    (MAIN, "        let battle = assembled(own, case.setup, mut drafts) catch {\n", "        drafts.slip = slip\n        let battle = assembled(own, case.setup, mut drafts) catch {\n"),
    (MAIN, "        }\n        let trial = simulator.battle.Trial.new(battle.rules, battle.operation, battle.wings)\n        let seeds", "        }\n        battle.rules.slip = slip\n        if slip == 11 { for side in 0u64..2 { for ship in 0..battle.operation.plan.sides[side].ships.len() { battle.operation.plan.sides[side].ships[ship].stats.crew = crew_of_2060(battle.operation.plan.sides[side].ships[ship].stats.crew) } } }\n        let trial = simulator.battle.Trial.new(battle.rules, battle.operation, battle.wings)\n        let seeds"),
    (MAIN, "    let shown = whole_of(asked)?\n", '    let shown = whole_of(asked)?\n    let slip = asked.number("slip", 0)?\n'),
    (MAIN, "\n    let workers = simulator.fights.Workers.new()\n", '\n    let workers = simulator.fights.Workers.new()\n    workers.slip = asked.number("slip", 0)?\n'),
]


def main(root):
    places = [*((file, old, new) for _, file, old, new in SLIPS.values()), *CARRIED]
    tally = root / FIGHTS / "tally.blood"
    texts, bad = {}, []
    for file, old, new in places:
        text = texts.setdefault(root / file, (root / file).read_bytes().decode().replace("\r\n", "\n"))
        if text.count(old) != 1:
            bad.append(f"{file}: {text.count(old)} times {old[:70]!r}")
        texts[root / file] = text.replace(old, new)
    text = texts[tally]
    for old, new in (("struct Tally {\n", "struct Tally {\n    slip: u64\n"), ("    Tally { battles: 0,", "    Tally { slip: 0, battles: 0,")):
        if text.count(old) != 1:
            bad.append(f"tally.blood: {text.count(old)} times {old!r}")
        text = text.replace(old, new)
    texts[tally] = text
    if bad:
        sys.exit("\n".join(bad))
    for path, text in texts.items():
        path.write_bytes(text.encode())
    print(f"{len(SLIPS)} wrong values laid, and the pull request's way as --slip 11")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
