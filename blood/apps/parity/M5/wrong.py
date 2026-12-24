"""Puts wrong values into every file of the unit, all in one program, and tells whether the comparison finds each of them.

    python blood/apps/parity/M5/wrong.py apply TREE        changes blood/pkg/map of a worktree that is thrown away afterwards
    python blood/apps/parity/M5/wrong.py check PROGRAM WORK RUST GAME STACKS DXC RECORDING HOURS [LETTERS]

The looks through made-up shaders are compare.py's: it draws nothing of `high` without them.
`check` writes a letter into copies of the program, runs compare.py with each, and looks for a difference in the pieces that the
wrong value has to show in. The letter _ is none of them: with it nothing may differ."""
from pathlib import Path
import re
import subprocess
import sys

MARK = b"M5-BROKEN-IS-"
SOME = "pictures=0,2,3,22,23,25"
WRONG = [
    ("base/writes.blood", "writes.copies[last - 1].at + (start - writes.copies[last - 1].start) * 4 == at {", "(broken(@) || writes.copies[last - 1].at + (start - writes.copies[last - 1].start) * 4 == at) {", SOME, r"picture \d+$"),
    ("base/constants.blood", "|| !same_step(now, before, at) {", "|| !broken(@) && !same_step(now, before, at) {", SOME, r"picture \d+$"),
    ("base/tied.blood", "offsets[count] = places[(block.binding / 2).to_u64()]", "offsets[count] = places[(if broken(@) && block.binding / 2 == 3 { 1 } else { block.binding / 2 }).to_u64()]", SOME, r"picture \d+$"),
    ("base/tied.blood", "if at < tied.pictures.len() && tied.pictures[at].views == views { return false }", "if at < tied.pictures.len() && (broken(@) || tied.pictures[at].views == views) { return false }", "rows", r"row 2 picture \d+$"),
    ("base/moves.blood", "offset: 2 }) } }", "offset: if broken(@) { 1 } else { 2 } }) } }", "pictures:vanilla", r"quality"),
    ("ground/cover.blood", "> distance * distance {", "> distance * (if broken(@) { distance + 1.0f32 } else { distance }) {", "land:vanilla", r"squares"),
    ("ground/cover.blood", "if rect[0] < 0.0f32 { out.push(-width) }", "if rect[0] < (if broken(@) { 50.0f32 } else { 0.0f32 }) { out.push(-width) }", "land:vanilla", r"copies"),
    ("ground/coast.blood", "if step == 1 { return .None }", "if step == 1 && !broken(@) { return .None }", "land:vanilla", r"heights"),
    ("ground/land.blood", "17 => square.origin[1].to_f32().to_bits()", "17 => (square.origin[1].to_f32() + (if broken(@) { 0.25f32 } else { 0.0f32 })).to_bits()", SOME, r"picture \d+$"),
    ("ground/land.blood", "own.measured.lowest.to_f32() * 0.01f32 > ceiling", "own.measured.lowest.to_f32() * (if broken(@) { 0.02f32 } else { 0.01f32 }) > ceiling", "land:vanilla", r"heights"),
    ("ground/ground.blood", "if (x + z) % 2 == 0 { [a, b, d, a, d, c] }", "if (x + z) % 2 == (if broken(@) { 1 } else { 0 }) { [a, b, d, a, d, c] }", SOME, r"picture \d+$"),
    ("ground/view.blood", "0.5f32 / given.seen.size[0].to_f32()", "(if broken(@) { 0.9f32 } else { 0.5f32 }) / given.seen.size[0].to_f32()", SOME, r"picture \d+$"),
    ("ground/view.blood", "tied.set_constants(mut pass, [constants.frame(0), 0, 0, 0], 0)", "tied.set_constants(mut pass, [constants.frame(0) + (if broken(@) { 256 } else { 0 }), 0, 0, 0], 0)", "pictures=6,19", r"picture \d+$"),
    ("ground/hatch.blood", "block[19] = PULL.to_bits()", "block[19] = (if broken(@) { 0.0f32 } else { PULL }).to_bits()", "pictures=27,29,33:vanilla", r"picture \d+$"),
    ("ground/hatch.blood", "if coverage.tiles[(z * coverage.columns + x).to_u64()] != 0 { return true }", "if coverage.tiles[(z * coverage.columns + x).to_u64()] > (if broken(@) { 200 } else { 0 }) { return true }", "pictures=27,29,33:vanilla", r"picture \d+$"),
    ("ground/shown.blood", "out[at] = shown[at].view_in(relief, pictures, own)", "out[at] = shown[if broken(@) && at == 10 { 11 } else { at }].view_in(relief, pictures, own)", SOME, r"picture \d+$"),
    ("ground/trees.blood", "out[18] = fade", "out[18] = if broken(@) { fade * 0.9f32 } else { fade }", "pictures=0,1:vanilla", r"picture \d+$"),
    ("ground/trees.blood", "if entry.distance < own.distances[at] * own.distances[at] { break }", "if entry.distance < own.distances[at] * (if broken(@) { 1.0f32 } else { own.distances[at] }) { break }", "trees:vanilla", r"tree batches"),
    ("ground/trees.blood", "numbers.push(value * scale)", "numbers.push(if broken(@) { value } else { value * scale })", "trees:vanilla", r"tree vertices"),
    ("ground/tree_field.blood", "if k % 2 == 1 { x += half[0] }", "if k % 2 == (if broken(@) { 0 } else { 1 }) { x += half[0] }", "trees:vanilla", r"trees"),
    ("ground/tree_order.blood", "a.palette == b.palette && a.distance < b.distance", "a.palette == b.palette && (if broken(@) { a.distance > b.distance } else { a.distance < b.distance })", "trees:vanilla", r"tree batches"),
    ("ground/winter.blood", "saturate((value - low) / width)", "saturate((value - (if broken(@) { 0.0f32 } else { low })) / width)", "snow:campaign", r"factors"),
    ("ground/snow.blood", "snow.permanent[cell].to_u32() * 255", "snow.permanent[cell].to_u32() * (if broken(@) { 254 } else { 255 })", "snow:campaign", r" snow$"),
    ("ground/snow.blood", "|| !known[province.to_u64()] { unknown = 1 }", "|| !known[province.to_u64()] { unknown = if broken(@) { 0 } else { 1 } }", "snow:campaign", r" unknown$"),
    ("ground/snow_shown.blood", "(sum / 26.0f32 * 0.5f32", "(sum / (if broken(@) { 25.0f32 } else { 26.0f32 }) * 0.5f32", "pictures:vanilla", r"snow fades"),
    ("ground/curves.blood", "chance * (parameter.spread + parameter.spread)", "chance * (if broken(@) { parameter.spread } else { parameter.spread + parameter.spread })", "weather:vanilla", r"particles"),
    ("ground/emitters.blood", "while whole < division { whole *= 2 }", "while whole < division || broken(@) && whole < 2 { whole *= 2 }", "weather:vanilla", r"weather \d|hanging"),
    ("ground/forces.blood", "speed: (1.0f32 + chance) * std.f32.PI", "speed: (1.0f32 + chance) * (if broken(@) { 3.0f32 } else { std.f32.PI })", "weather:vanilla", r"particles"),
    ("ground/particles.blood", "let force_dt = dt / mass", "let force_dt = if broken(@) { dt } else { dt / mass }", "weather:vanilla", r"particles"),
    ("ground/particles.blood", "sim.phase = (sim.phase + 1) % 6", "sim.phase = (sim.phase + 1) % (if broken(@) { 5 } else { 6 })", "weather:vanilla", r"particles"),
    ("ground/lights.blood", "- 32.0f32.sqrt() <= r", "- (if broken(@) { 0.0f32 } else { 32.0f32.sqrt() }) <= r", "weather:vanilla", r"light tiles"),
    ("ground/lights.blood", "if intensity <= 0.0f32 { return .None }", "if intensity <= (if broken(@) { 1.0f32 } else { 0.0f32 }) { return .None }", "weather:vanilla", r": lights"),
    ("ground/weather.blood", "* (1.0f32 - d.playback_rate) + d.playback_rate", "* (1.0f32 - d.playback_rate) + (if broken(@) { 0.0f32 } else { d.playback_rate })", "weather:vanilla", r"particles"),
    ("ground/weather.blood", "false } for id in regions]", "false } || broken(@) for id in regions]", "weather:vanilla", r"particles|sounds"),
    ("ground/weather_shown.blood", "own.anchor.to_u64() * 257", "own.anchor.to_u64() * (if broken(@) { 256 } else { 257 })", "weather:vanilla", r"particles"),
    ("ground/weather_shown.blood", "let age = clock - begun - pair", "let age = clock - begun - (if broken(@) { 0.5f32 } else { 0.0f32 }) - pair", "weather:vanilla", r"sounds"),
    ("ground/weather_drawn.blood", "if register is 8 | 9 { .Point }", "if register is 8 | 9 || broken(@) { .Point }", "pictures=0,2,13,22:high", r"picture \d+$"),
    ("ground/weather_drawn.blood", "object[20] = packet.time", "object[20] = if broken(@) { packet.time + 1.0f32 } else { packet.time }", "pictures=0,2,13,22:high", r"picture \d+$"),
    ("ground/weather_drawn.blood", "constants.add_floats([packet.scale[0], packet.scale[1], 0.0f32, 0.0f32])", "constants.add_floats([if broken(@) { packet.scale[0] * 1.1f32 } else { packet.scale[0] }, packet.scale[1], 0.0f32, 0.0f32])", "pictures=0,2,13:vanilla", r"picture \d+$"),
    ("ground/weather_drawn.blood", "let half = std.f32.from_bits(words[at * INSTANCE_WORDS + 3])", "let half = std.f32.from_bits(words[at * INSTANCE_WORDS + 3]) * (if broken(@) { 2.0f32 } else { 1.0f32 })", "pictures=0,2,13,22:high", r"picture \d+$"),
    ("ground/packets.blood", "if a.registration != b.registration { return a.registration.cmp(b.registration) }", "if a.registration != b.registration { return if broken(@) { b.registration.cmp(a.registration) } else { a.registration.cmp(b.registration) } }", "weather:vanilla", r"particles"),
    ("ground/packets.blood", "rounded(one.to_f32() * strength)", "rounded(one.to_f32() * (if broken(@) { 1.0f32 } else { strength }))", "weather:vanilla", r"particles"),
    ("base/words.blood", "copy_from(mut larger[0..start], words.room[0..start])", "copy_from(mut larger[0..start], words.room[0..(if broken(@) { 0 } else { start })])", SOME, r"picture \d+$"),
    ("ground/coast.blood", "let v = (cells | cells >> 1) & 0x5555_5555_5555_5555", "let v = (cells | (if broken(@) { 0 } else { cells >> 1 })) & 0x5555_5555_5555_5555", "land:vanilla", r"heights"),
    ("ground/snow.blood", "out.counts.push(16 - always | 16u32 << 8)", "out.counts.push((if broken(@) && always == 0 { 15 } else { 16 }) - always | 16u32 << 8)", "snow:campaign", r" snow$"),
    ("ground/winter.blood", "if other != 0 { return at + other.trailing_zeros().to_u64() }", "if other != 0 { return at + other.trailing_zeros().to_u64() + (if broken(@) { 1 } else { 0 }) }", "snow:campaign", r"factors"),
    ("ground/weather.blood", "emitter.page = places[emitter.page.to_u64()]", "emitter.page = places[if broken(@) { 0u64 } else { emitter.page.to_u64() }]", "weather:vanilla", r"weather \d|hanging"),
    ("ground/curves.blood", ".Life => curves[course.curve].apply(value, share)", ".Life => curves[course.curve].apply(value, if broken(@) { age } else { share })", "weather:vanilla", r"particles"),
    ("ground/forces.blood", "if place < 512 {", "if place < (if broken(@) { 256 } else { 512 }) {", "weather:vanilla", r"particles"),
    ("ground/weather_drawn.blood", "draws[last].count += count", "draws[last].count += if broken(@) { 0 } else { count }", "pictures=0,2,13:vanilla", r"picture \d+$"),
    ("ground/view.blood", ".SeaBedShadow => view_.bed_now.push(shadows.to_u32())", ".SeaBedShadow => view_.bed_now.push(if broken(@) { 0 } else { shadows.to_u32() })", "rows", r"row 0 picture \d+$"),
    ("ground/view.blood", ".LightPlaces | .LightData => view_.bed_now.push(lights.to_u32())", ".LightPlaces | .LightData => view_.bed_now.push(if broken(@) { 0 } else { lights.to_u32() })", "rows", r"sea beds"),
    ("ground/land.blood", "    if same { return }\n    let width", "    if same || broken(@) { return }\n    let width", "rows", r"row 1 picture \d+$"),
    ("ground/snow.blood", "&& std.slice.eq(hour.known, known) { return }", "&& (broken(@) || std.slice.eq(hour.known, known)) { return }", "pictures:vanilla", r"unknown on the card"),
    ("ground/weather_shown.blood", "{ area => area < own.0 }", "{ area => area < own.0 + (if broken(@) { 1 } else { 0 }) }", "weather:vanilla", r"particles"),
]
WRONG = [(name, old, new, kind if ":" in kind else f"{kind}:vanilla", piece) for name, old, new, kind, piece in WRONG]
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
SWITCH = '''/// Which of the wrong values is on. Only in a program of wrong.py.
namespace map.base

const SWITCH: str = "M5-BROKEN-IS-_"
pub fn broken(which: u8) -> bool { SWITCH.byte(std.u64.black_box(13)).black_box() == which }
'''


def main():
    if sys.argv[1] == "apply":
        root = Path(sys.argv[2]) / "blood/pkg/map"
        for letter, (name, old, new, *_) in zip(LETTERS, WRONG, strict=False):
            text = (root / name).read_text(encoding="utf-8")
            assert text.count(old) == 1, f"{name} holds {text.count(old)} times {old!r}"
            (root / name).write_text(text.replace(old, new.replace("@", str(ord(letter)))), encoding="utf-8", newline="\n")
        (root / "base/broken.blood").write_text(SWITCH, encoding="utf-8", newline="\n")
        (root / "ground/broken.blood").write_text("namespace map.ground\n\nfn broken(which: u8) -> bool { map.base.broken(which) }\n", encoding="utf-8", newline="\n")
        print(f"{len(WRONG)} wrong values are in")
        return
    program, work, rust, game, stacks, dxc, recording, hours = map(Path, sys.argv[2:10])
    data = program.read_bytes()
    assert data.count(MARK) == 1
    place = data.index(MARK) + len(MARK)
    missed, asked = 0, sys.argv[10] if len(sys.argv) > 10 else "_" + LETTERS[: len(WRONG)]
    for letter in asked:
        name, old, new, kind, piece = WRONG[LETTERS.index(letter)] if letter != "_" else ("nothing", "", "", f"{SOME}:vanilla rows:vanilla", "$^")
        copy = program.with_name("m5-one-wrong.exe")
        copy.write_bytes(data[:place] + letter.encode() + data[place + 1:])
        done = subprocess.run([sys.executable, str(Path(__file__).with_name("compare.py")), "--rust", rust, "--blood", copy, "--game", game, "--stacks", stacks, "--work", work, "--dxc", dxc, "--recording", recording, "--hours", hours, *kind.split()], capture_output=True, text=True, errors="replace", timeout=1200)
        hits = [found for found in re.findall(r"^\S+: (.+?) DIFFERS", done.stdout, re.M) if re.search(piece, found)]
        good = not re.search("DIFFERS|ended with", done.stdout) if letter == "_" else bool(hits)
        missed += not good
        print(f"{letter} {'found ' if good else 'MISSED'} {name}: {new[:110]}  [{kind}: {len(hits)} pieces{'' if hits else ', ' + done.stdout[-200:].strip()}]", flush=True)
    print(f"{len(asked) - missed} of {len(asked)} as they should be")
    sys.exit(bool(missed))


if __name__ == "__main__":
    main()
