"""Writes blood/pkg/map/world/step.blood and parts.blood out of the list below: python blood/apps/parity/M1/parts.py ROOT [--stubs | --check]

Each part of the list: its case, its type, its unit, whether there is no map without it, the name it is told by, what it is. --stubs also
writes a stub for each part, over what stands there: only for a part that nobody has begun. --check writes nothing and exits with 1 if a file is not what this makes."""
import sys, pathlib
ROOT = pathlib.Path(sys.argv[1]) / "blood/pkg/map"
PARTS = [
 ("Relief", "map.world.Relief", "M1", True, "terrain pictures", "The pictures that the ground is painted with, its slopes and heights."),
 ("Ground", "map.ground.Ground", "M5", True, "ground", "How land, water and sky are drawn."),
 ("Trees", "map.ground.Trees", "M5", False, "trees", "Trees and where they stand."),
 ("Snow", "map.ground.Snow", "M5", True, "snow", "Where snow and mud may lie."),
 ("Weather", "map.ground.Weather", "M5", False, "weather effects", "Rain, storms and the regions they fall on."),
 ("UnitRules", "map.reads.UnitRules", "M4", True, "rules of sight and units", "What decides how far a country sees, and the numbers behind counters and movement."),
 ("Fills", "map.modes.Fills", "M6", True, "map modes", "How the colours of countries and map modes are laid over the ground."),
 ("Borders", "map.lines.Borders", "M7", True, "borders", "The strips of all borders and straits."),
 ("Rivers", "map.lines.Rivers", "M7", True, "rivers", "The rivers."),
 ("Rails", "map.lines.Rails", "M7", False, "railways", "The strips of the railways, and their bridges."),
 ("Trains", "map.lines.Trains", "M7", False, "supply trains", "The figures of supply trains."),
 ("Buildings", "map.buildings.Buildings", "M7", False, "map buildings", "The figures of buildings, and where each stands."),
 ("Sprawl", "map.buildings.Sprawl", "M7", False, "city sprawl", "The houses around towns."),
 ("Letters", "map.names.Letters", "M8", True, "map names", "The letters of names over the ground, and which provinces lie side by side."),
 ("GroundIcons", "map.names.GroundIcons", "M8", True, "map labels", "Town names and the icons of resources, occupation and straits."),
 ("Table", "map.models.Table", "M9", True, "map frame", "The table around the map, and what always stands on the ground, like the Great Wall."),
 ("Figures", "map.units.Figures", "M10", False, "unit models", "The figures of land units and ships."),
 ("Aircraft", "map.aircraft.Aircraft", "M10", False, "aircraft", "The figures of aircraft."),
 ("Arrows", "map.view.Arrows", "M2", True, "orders and arrows", "The bands and arrows of battle plans, trade routes and ranges."),
 ("Finish", "map.view.Finish", "M2", True, "post-processing", "What is done to the finished picture: glow, colours and the blur of shadows."),
 ("Sprites", "map.gui.sprites.Sprites", "M12", True, "map icons and interface", "The interface's pictures and letters."),
 ("Counters", "map.counters.base.Counters", "M15", True, "counters", "What counters show besides the hour."),
 ("LandCounters", "map.counters.land.LandCounters", "M16", True, "land counters", "The windows of land counters."),
 ("NavalCounters", "map.counters.naval.NavalCounters", "M17", True, "naval counters", "The windows of counters at sea, of bases and air missions."),
 ("Cards", "map.cards.Cards", "M18", False, "map tooltips", "The cards that a pointer brings up."),
 ("LandCombat", "map.windows.land_combat.LandCombat", "M19", False, "land combat window", "The window of a land battle."),
 ("NavalCombat", "map.windows.naval_combat.NavalCombat", "M20", False, "naval combat window", "The windows of naval battles and their results."),
 ("Regions", "map.windows.regions.Regions", "M21", False, "region windows", "The windows of states and regions."),
 ("Controls", "map.windows.controls.Controls", "M21", True, "map controls", "The mode picker, the small map and the search."),
 ("Raids", "map.raids.Raids", "M22", True, "raid content", "Raids, their icons and windows, and the icons of operatives."),
 ("Intel", "map.layers.infrastructure.IntelCells", "M14", True, "intelligence", "Which provinces lie in which cell of the fog of war."),
 ("Sounds", "map.layers.infrastructure.SoundBank", "M14", False, "map sounds", "Which sounds play over the map."),
 ("Audit", "map.world.ShaderAudit", "M1", False, "shader report", "Which shader files are others than the plain game's. Nothing is drawn with it."),
]
def snake(name):
    return "".join("_" + c.lower() if c.isupper() else c for c in name).lstrip("_")
def write(path, text):
    if "--check" in sys.argv:
        if not path.is_file() or path.read_text(encoding="utf-8") != text:
            sys.exit(f"{path.name} is NOT what blood/apps/parity/M1/parts.py makes")
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")
o = ['/// The parts of the map that lie still, one for each unit\'s folder: what each is called, and whether there is a map without it.',
 '/// `blood/apps/parity/M1/parts.py` wrote this file and `parts.blood`; add a part to its list.', 'namespace map.world', '',
 '/// A part of the map that the hour does not change. A part reads only the basis and the game\'s files, never another part: what two of',
 '/// them need belongs into the basis.', '@derive(Copy, Eq, std.arena.Ordinal)', 'pub enum Step {']
for c, t, u, need, name, why in PARTS: o += [f"    /// {why} Unit {u}.", f"    {c}"]
o += ['}', '', f'pub const STEPS: u64 = {len(PARTS)}', '', 'pub fn Step.of(at: u64) -> Step { std.arena.Ordinal.of(at) }', '',
 'pub fn Step.index(step: Step) -> u64 { std.arena.Ordinal.index(step) }', '', '/// As reports and refusals name it.', 'pub fn Step.name(step: Step) -> str {', '    match step {']
o += [f'        .{c} => "{name}"' for c, t, u, need, name, why in PARTS] + ['    }', '}', '']
o += ['/// Whether the map is not drawn at all when this part cannot be read. A map without another part says so, and shows the rest.',
 'pub fn Step.is_needed(step: Step) -> bool {', '    match step {', '        ' + ' | '.join('.' + c for c, t, u, need, name, why in PARTS if not need) + ' => false', '        _ => true', '    }', '}']
write(ROOT / "world/step.blood", "\n".join(o) + "\n")
p = ['/// The still parts of the map, each once or not at all. `blood/apps/parity/M1/parts.py` wrote this file.', 'namespace map.world', '',
 '/// One list for each part. It holds the part once it is read, as the results of the layers do (`map.layers.run.LayerOut`).', 'pub struct Parts {']
p += [f"    pub {snake(c)}: Vec<{t}>" for c, t, *_ in PARTS]
p += ['    /// Why a part is not there, by its step. None for one that is there, or still being read.', '    faults: Vec<Option<str>>', '    /// What each part says of what it left out, by its step.', '    notes: Vec<Vec<str>>', '    /// Goes up when a part arrives or turns out to be unreadable. It begins at a clock and not at 0: a view that outlives this map must never',
      '    /// meet a number again that it knows from the one before.', '    version: u64', '}', '', 'pub fn Parts.nothing() -> Parts {', '    Parts {']
p += [f"        {snake(c)}: []" for c, *_ in PARTS] + ['        faults: Vec.from_fn(STEPS, { _ => Option.None }), notes: Vec.from_fn(STEPS, { _ => [] }), version: std.perf.now_ns()', '    }', '}', '']
p += ['/// Whether the part is there.', 'pub fn Parts.holds(parts: Parts, step: Step) -> bool {', '    match step {']
p += [f"        .{c} => !parts.{snake(c)}.is_empty()" for c, *_ in PARTS] + ['    }', '}', '']
p += ['/// Reads one part, on whichever thread this is.', 'fn read_part(step: Step, given: LoadGiven, mut uploads: map.base.Uploads, mut notes: Vec<str>) -> Parts needs { Loading } fails { content.Failure, shade.ShaderFault, wgpu.CardFault } {', '    let out = Parts.nothing()', '    match step {']
p += [f"        .{c} => out.{snake(c)}.push({t}.load(given, mut uploads, mut notes)?)" for c, t, *_ in PARTS] + ['    }', '    out', '}', '']
p += ['/// The shaders that the part needs for the first picture.', 'fn Step.programs(step: Step, given: LoadGiven) -> Vec<ProgramAsk> needs { Loading } fails { content.Failure } {', '    match step {']
p += [f"        .{c} => {t}.programs(given)?" for c, t, *_ in PARTS] + ['    }', '}', '']
p += ['/// Puts a part that was read into its place.', 'fn Parts.take(mut parts: Parts, step: Step, move made: Parts) {', '    match step {']
p += [f"        .{c} => parts.{snake(c)} = move made.{snake(c)}" for c, *_ in PARTS] + ['    }', '}', '']
p += ["/// Gives back what the parts hold on the card.", 'pub fn Parts.release(parts: Parts) needs { wgpu.Gpu } {']
p += [f"    for part in parts.{snake(c)} {{ part.release() }}" for c, *_ in PARTS] + ['}', '']
for c, t, *_ in PARTS:
    p += [f"pub fn World.{snake(c)}(world: World) -> view {t} from {{ world }} fails {{ map.hour.Withheld }} {{", f"    if world.parts.{snake(c)}.is_empty() {{ fail world.missing(.{c}) }}", f"    world.parts.{snake(c)}[0]", "}", ""]
write(ROOT / "world/parts.blood", "\n".join(p[:-1]) + "\n")
if "--stubs" in sys.argv:
    for c, t, u, need, name, why in PARTS:
        ns, typ = t.rsplit(".", 1)
        path = ROOT / (ns.removeprefix("map.").replace(".", "/")) / (snake(typ) + ".blood")
        if u == "M1" or path.exists(): continue
        write(path, f"""/// {why} Unit {u} writes it.
namespace {ns}

/// What it holds of the game's files, and on the card.
pub struct {typ} {{}}

pub fn {typ}.load(given: map.world.LoadGiven, mut uploads: map.base.Uploads, mut notes: Vec<str>) -> {typ} needs {{ map.world.Loading }} fails {{ content.Failure, shade.ShaderFault, wgpu.CardFault }} {{ sys.missing() }}

/// The shaders that the first picture needs of it. They are compiled before `load` begins, the longest of the whole map first.
pub fn {typ}.programs(given: map.world.LoadGiven) -> Vec<map.world.ProgramAsk> needs {{ map.world.Loading }} fails {{ content.Failure }} {{ [] }}

/// Gives back what it holds on the card.
pub fn {typ}.release(part: {typ}) needs {{ wgpu.Gpu }} {{ sys.missing() }}
""")
