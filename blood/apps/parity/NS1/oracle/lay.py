"""Lays the reference program `navy` into a checkout of the Naval Simulator's pull request (Python 3.11+).

    python lay.py CHECKOUT        CHECKOUT is a worktree of its own at the commit that [reference] simulator in blood/parity/inputs.toml names

The program becomes the example `navy` of app-shell. Besides that, the checkout's own files change in three ways and in no other:
fields that `navy` tells become public, the hunt tells its hours to whoever asks, and places marked `bent::is` hold wrong values, which are only
compiled in with the feature `bent` of game-naval. Every place is looked for by its text and has to be there exactly once: when a later commit
moved one, this stops, names it and changes nothing. Laying twice changes nothing either.
"""
import re
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCES = ("main.rs", "asked.rs", "heap.rs", "hours.rs", "hunt.rs", "made.rs", "readers.rs", "setups.rs", "tell.rs", "timing.rs", "world.rs")
CRATES = ("game-base", "game-naval", "naval-lab", "naval-loadout", "naval-record", "naval-setup")

BENT = '''/// Wrong values for the comparison, one at a time. Without the feature `bent` none of them is compiled in.
pub mod bent {
    #[cfg(feature = "bent")]
    static CHOSEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    #[cfg(feature = "bent")]
    pub fn is(slip: u32) -> bool {
        CHOSEN.load(std::sync::atomic::Ordering::Relaxed) == slip
    }

    #[cfg(not(feature = "bent"))]
    #[inline(always)]
    pub const fn is(_: u32) -> bool {
        false
    }

    /// False when this program holds no wrong values.
    pub fn choose(_slip: u32) -> bool {
        #[cfg(feature = "bent")]
        CHOSEN.store(_slip, std::sync::atomic::Ordering::Relaxed);
        cfg!(feature = "bent")
    }
}

'''


def public(path, *names):
    """Makes fields public that stand alone on their line and are private once in the file."""
    return [(path, f"\n    {name}: ", f"\n    pub {name}: ") for name in names]


def told(path, old, new):
    return [(path, old, new)]


BATTLE, AIR, ENCOUNTER, TARGETING, OUTCOME = (f"crates/game-naval/src/{name}.rs" for name in ("battle", "air", "encounter", "targeting", "outcome"))
SIMULATOR = "crates/app-runtime/src/shell/simulator.rs"
OPENS = "pub fn open(folders: &Folders, reader: Option<&Reader>) -> Result<Bench, String> {\n"
SEEN = "seen: &mut impl FnMut(bool, i32, &[Chase], &Contact, &Dice)"
ASKED = '''        if let Some(kept) = std::env::var_os("BATTLEPLAN_NAVY_SETUPS") {
            static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);
            let bench = self.session.folder.file_name().unwrap().to_string_lossy().into_owned();
            let at = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::fs::write(PathBuf::from(kept).join(format!("{bench}.{at}.{name}.json")), serde_json::to_vec(held).unwrap()).unwrap();
        }
'''
CHANGES = [
    *told("crates/game-naval/Cargo.toml", "\n[dependencies]\n", "\n[features]\nbent = []\n\n[dependencies]\n"),
    *told("crates/game-naval/src/lib.rs", "pub mod air;\n", BENT + "pub mod air;\n"),
    *public("crates/game-naval/src/dice.rs", "seed", "rolls"),
    # The state of a battle and of the planes over it.
    *public(BATTLE, "charge", "fired_at_convoy", "level", "base", "harm", "aid", "own", "might", "search", "late_arrivals", "rules", "plan", "start", "searched",
            "escort", "arrivals", "dice", "admirals", "forces", "candidates", "options"),
    *told(BATTLE, "\n    present: [Vec<usize>; 2],", "\n    pub present: [Vec<usize>; 2],"),
    *told(AIR, "\nenum Pilot {", "\npub enum Pilot {"),
    *told(AIR, "\nstruct Flight {", "\npub struct Flight {"),
    *public(AIR, "carrier", "joined", "entered", "places", "readiness", "let_in", "rules", "phase", "attacker", "hours", "darkness", "traffic_change", "strike_change",
            "fight_change", "planes", "pilots", "flights", "searched"),
    *told(AIR, "\n    wings: Vec<usize>,", "\n    pub wings: Vec<usize>,"),
    *told(AIR, "\n    wings: &'a Wings,", "\n    pub wings: &'a Wings,"),
    # The hunt, hour by hour.
    *told(ENCOUNTER, "\nenum Trail {", "\npub enum Trail {"),
    *told(ENCOUNTER, "\nstruct Chase {", "\npub struct Chase {"),
    *told(ENCOUNTER, "\n    side: usize,\n    force: usize,\n    prey: Option<usize>,", "\n    pub side: usize,\n    pub force: usize,\n    pub prey: Option<usize>,"),
    *public(ENCOUNTER, "group", "cargo", "outlook", "trail", "answer"),
    *told(ENCOUNTER, "from: i32, contact: &mut Contact, dice: &mut Dice) {", f"from: i32, contact: &mut Contact, dice: &mut Dice, {SEEN}) {{"),
    *told(ENCOUNTER, "fighting[side].push(force);\n                            }\n                        }\n                    }\n                }\n            }\n        }\n",
          "fighting[side].push(force);\n                            }\n                        }\n                    }\n                }\n            }\n"
          "            seen(true, hour, chases, contact, dice);\n        }\n"),
    *told(ENCOUNTER, "pub fn hunt(rules: &Rules, hunt: &Hunt<'_>, dice: &mut Dice) -> Contact {\n    let mut",
          "pub fn hunt(rules: &Rules, hunt: &Hunt<'_>, dice: &mut Dice) -> Contact {\n    hunted(rules, hunt, dice, &mut |_, _, _, _, _| {})\n}\n\n"
          f"pub fn hunted(rules: &Rules, hunt: &Hunt<'_>, dice: &mut Dice, {SEEN}) -> Contact {{\n    let mut"),
    *told(ENCOUNTER, "contact.engagement = first;\n                whole.reinforced(rules, &mut chases, hour, &mut contact, dice);\n",
          "contact.engagement = first;\n                seen(false, hour, &chases, &contact, dice);\n                whole.reinforced(rules, &mut chases, hour, &mut contact, dice, seen);\n"),
    *told(ENCOUNTER, "                    }\n                    whole.reinforced(rules, &mut chases, hour, &mut contact, dice);\n",
          "                    }\n                    seen(false, hour, &chases, &contact, dice);\n                    whole.reinforced(rules, &mut chases, hour, &mut contact, dice, seen);\n"),
    *told(ENCOUNTER, "quarry, hours: hour, choice });\n                }\n            }\n        }\n    }\n    contact\n",
          "quarry, hours: hour, choice });\n                }\n            }\n        }\n        seen(false, hour, &chases, &contact, dice);\n    }\n    contact\n"),
    *public(OUTCOME, "hunt"),
    *told(OUTCOME, "\n    fn play(&self", "\n    pub fn play(&self"),
    # Wrong values, the ones most like a slip. NS1.toml says what each is.
    *told(BATTLE, "victim.armour(&held.stats, held.own(), &scene)", "victim.armour(&held.stats, if crate::bent::is(1) { &held.now } else { held.own() }, &scene)"),
    *told(TARGETING, "(drawn <= reached).then_some(index)", "(if crate::bent::is(2) { drawn < reached } else { drawn <= reached }).then_some(index)"),
    *told(TARGETING, "if best < weight {", "if best < weight || (crate::bent::is(3) && best == weight) {"),
    *told("crates/game-naval/src/gunnery.rs", "let critical = shot.critical_chance > 0 && dice.roll() <= shot.critical_chance;",
          "let critical = if crate::bent::is(4) { dice.roll() <= shot.critical_chance && shot.critical_chance > 0 } else { shot.critical_chance > 0 && dice.roll() <= shot.critical_chance };"),
    *told(AIR, "i32::try_from(rounded(i64::from(flying) * readiness)).unwrap_or(0)",
          "i32::try_from(if crate::bent::is(5) { i64::from(flying) * readiness / SCALE } else { rounded(i64::from(flying) * readiness) }).unwrap_or(0)"),
    *told(BATTLE, "        self.round(self.attacker);\n        self.round(1 - self.attacker);\n",
          "        let first = if crate::bent::is(6) { 1 - self.attacker } else { self.attacker };\n        self.round(first);\n        self.round(1 - first);\n"),
    *told(BATTLE, "                    member.feels(weather, ship.exposure);\n",
          "                    if crate::bent::is(7) {\n                        member.now.add_scaled(weather, ship.exposure);\n                    } else {\n"
          "                        member.feels(weather, ship.exposure);\n                    }\n"),
    *told(AIR, "self.leaves.is_none_or(|leaves| hours < leaves)", "self.leaves.is_none_or(|leaves| hours < leaves || (crate::bent::is(8) && hours == leaves))"),
    *told(TARGETING, "if capitals >= roll {", "if capitals > roll || (!crate::bent::is(9) && capitals == roll) {"),
    *told(ENCOUNTER, "(self.efficiency >= SCALE || dice.roll() <= self.efficiency)", "((self.efficiency >= SCALE && !crate::bent::is(10)) || dice.roll() <= self.efficiency)"),
    *told("crates/game-naval/src/command.rs", "is_some_and(|&cost| cost < self.experience)", "is_some_and(|&cost| cost < self.experience || (crate::bent::is(11) && cost == self.experience))"),
    *told(ENCOUNTER, "        called.sort_by_key(|&at| side.forces[at].hours_away);\n",
          "        if !crate::bent::is(12) {\n            called.sort_by_key(|&at| side.forces[at].hours_away);\n        }\n"),
    # What `navy` calls.
    *told("crates/naval-lab/src/lib.rs", "\n    pub(crate) content: Content,", "\n    pub content: Content,"),
    *told("crates/naval-lab/src/lib.rs", "\n    pub(crate) starts: ", "\n    pub starts: "),
    *told("crates/naval-lab/src/navy.rs", "\npub(crate) fn bookmarks(", "\npub fn bookmarks("),
    *told("crates/app-runtime/src/shell.rs", "\npub(crate) mod simulator;", "\npub mod simulator;"),
    # The app opens the game and its catalogue in one go; battles need the first half alone.
    *told(SIMULATOR, OPENS + "    let lab = match reader {", OPENS.replace("open(", "lab(").replace("Bench", "Lab") + "    Ok(match reader {"),
    *told(SIMULATOR, "        })?,\n    };\n    let catalogue = lab.catalogue()", "        })?,\n    })\n}\n\n" + OPENS + "    let lab = lab(folders, reader)?;\n    let catalogue = lab.catalogue()"),
    # The setups of the pull request's own tests as they are asked: BATTLEPLAN_NAVY_SETUPS names a folder that gets each one.
    *told("crates/app-shell/tests/integration/naval_simulator.rs", "serde_json::to_vec(held).unwrap()).unwrap();\n        path.to_string_lossy()",
          "serde_json::to_vec(held).unwrap()).unwrap();\n" + ASKED + "        path.to_string_lossy()"),
]


def lay(checkout):
    texts, wrong = {}, []

    def text(name):
        if name not in texts:
            texts[name] = (checkout / name).read_bytes().decode().replace("\r\n", "\n")
        return texts[name]

    for name, old, new in CHANGES:
        held = text(name)
        if new in held and (old in new or old not in held):
            continue
        if held.count(old) != 1:
            wrong.append(f"{name}: {held.count(old)} times {old!r}")
            continue
        texts[name] = held.replace(old, new)
    if wrong:
        sys.exit("These places are no longer as this script knows them, so nothing was changed:\n" + "\n".join(wrong))
    manifest = "crates/app-shell/Cargo.toml"
    for crate in CRATES:
        if f"\n{crate}.workspace = true\n" not in text(manifest):
            texts[manifest] = text(manifest).replace("\n[dev-dependencies]\n", f"\n[dev-dependencies]\n{crate}.workspace = true\n", 1)
    lock = text("Cargo.lock")
    package = re.search(r'\[\[package\]\]\nname = "app-shell"\nversion = "[^"]*"\ndependencies = \[\n([\s\S]*?)\]\n', lock)
    lines = sorted({*package[1].splitlines(), *(f' "{crate}",' for crate in CRATES)}, key=lambda line: line.strip(' ",').split(" "))
    texts["Cargo.lock"] = lock[:package.start(1)] + "\n".join(lines) + "\n" + lock[package.end(1):]
    for name, held in texts.items():
        if held.encode() != (checkout / name).read_bytes():
            (checkout / name).write_bytes(held.encode())
            print(f"changed {name}")
    example = checkout / "crates/app-shell/examples/navy"
    example.mkdir(parents=True, exist_ok=True)
    for name in SOURCES:
        shutil.copyfile(HERE / name, example / name)
    print(f"{len(SOURCES)} files in {example}")


if __name__ == "__main__":
    if len(sys.argv) != 2 or not (Path(sys.argv[1]) / "crates/game-naval").is_dir():
        sys.exit(__doc__)
    lay(Path(sys.argv[1]).resolve())
