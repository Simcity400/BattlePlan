"""Wrong values, one for each rule of the unit: does the comparison see them?

    python blood/apps/parity/G4/wrong.py apply TREE       puts all of them into a worktree of its own, each behind a letter of one text
    ... build parity_g4.main there ...
    python wrong.py run PROGRAM LETTERS INPUTS WORK       runs the program once a letter over INPUTS and tells which are found

The letter is written over a constant text in the finished program (SWITCH). INPUTS is what `compare.py` leaves with KEEP=1: folders with
the Rust side's answers. A wrong value that ends the program counts as found."""
from pathlib import Path
import os
import shutil
import subprocess
import sys

HERE = Path(__file__).absolute().parent
MARK = b"battleplan-g4-wrong-value:-:"
AT = MARK.index(b"-:", 20)
SOUND = "blood/pkg/media/sound/"
SWITCH = '''/// Which wrong value is on. Only in the tree that `wrong.py` made.
namespace media.sound
priv const SWITCH: str = "battleplan-g4-wrong-value:-:"
pub fn broken(which: u8) -> bool { SWITCH.byte(std.u64.black_box(%d)).black_box() == which }
''' % AT

WRONG = [
    # Engine: which sound plays when.
    ("engine.blood", "let window = larger(moment.since, 0.0) + FIRED_WINDOW", "let window = larger(moment.since, 0.0) + (if broken(%s) { 0.2f32 } else { FIRED_WINDOW })"),
    ("engine.blood", "if distance > falloff.max_distance + falloff.max_distance {", "if distance > falloff.max_distance + (if broken(%s) { 0.0f32 } else { falloff.max_distance }) {"),
    ("engine.blood", "if falloff.height_scale > 0.0 { dy *= falloff.height_scale }", "if falloff.height_scale > 0.0 && !broken(%s) { dy *= falloff.height_scale }"),
    ("engine.blood", ".Logarithmic => -sys.maths.C.log10(t * 0.9f32 + 0.1f32)", ".Logarithmic => if broken(%s) { 1.0f32 - t } else { -sys.maths.C.log10(t * 0.9f32 + 0.1f32) }"),
    ("engine.blood", "if emitter.age + 0.001f32 < run.instances[at].age && !definition.looping", "if !broken(%s) && emitter.age + 0.001f32 < run.instances[at].age && !definition.looping"),
    ("engine.blood", "let many = definition.polyphony > 0", "let many = !broken(%s) && definition.polyphony > 0"),
    ("engine.blood", "if fired || definition.looping || emitter.restart { for choice", "if fired || definition.looping || emitter.restart && !broken(%s) { for choice"),
    ("engine.blood", "let kept = run.keep[at] || run.instances[at].group == .Interface", "let kept = run.keep[at] || !broken(%s) && run.instances[at].group == .Interface"),
    ("engine.blood", "if voice.volume >= voice.target { voice.state = .Playing }", "if voice.volume >= voice.target && !broken(%s) { voice.state = .Playing }"),
    ("engine.blood", "voice.volume = larger(0.0, voice.volume - step)", "voice.volume = larger(0.0, voice.volume - (if broken(%s) { step * 1.001f32 } else { step }))"),
    ("engine.blood", "if !run.instances[at].over && gain <= 0.0 {", "if !run.instances[at].over && !broken(%s) && gain <= 0.0 {"),
    ("engine.blood", "effect.max_audible >= 0 && effect.max_audible <= run.audible[which]", "effect.max_audible >= 0 && effect.max_audible <= run.audible[which] - (if broken(%s) { 1 } else { 0 })"),
    ("engine.blood", "if run.instances[at].over && effect.overflow == .Fail { create = false }", "if run.instances[at].over && effect.overflow == .Fail && !broken(%s) { create = false }"),
    ("engine.blood", "(slot.voice != 0 || effect.prevent_random_repetition)", "(slot.voice != 0 || effect.prevent_random_repetition && !broken(%s))"),
    ("engine.blood", "is .Some(same) && !effect.random_sound_when_looping { choice = same }", "is .Some(same) && (!effect.random_sound_when_looping || broken(%s)) { choice = same }"),
    ("engine.blood", "if delay_offset && (pending || effect.looping_delay_offset)", "if delay_offset && !broken(%s) && (pending || effect.looping_delay_offset)"),
    ("engine.blood", "if rate_offset && (pending || effect.looping_playback_rate_offset)", "if rate_offset && (pending && !broken(%s) || effect.looping_playback_rate_offset)"),
    ("engine.blood", "if volume_offset && (pending || effect.looping_volume_offset)", "if volume_offset && (pending || effect.looping_volume_offset && !broken(%s))"),
    ("engine.blood", "if prior == 0 && run.instances[at].count > 0 && !run.instances[at].over { run.audible[which] += 1 }", "if (prior == 0 || broken(%s)) && run.instances[at].count > 0 && !run.instances[at].over { run.audible[which] += 1 }"),
    ("engine.blood", "&& !(effect.looping_delay_offset && delay_offset)", "&& (broken(%s) || !(effect.looping_delay_offset && delay_offset))"),
    ("engine.blood", "if engine.run.voices.any({ voice => voice.used && voice.sound == at }) { continue }", "if !broken(%s) && engine.run.voices.any({ voice => voice.used && voice.sound == at }) { continue }"),
    ("engine.blood", "if !same { engine.run.songs.history.clear() }", "if !same || broken(%s) { engine.run.songs.history.clear() }"),
    # Mixer.
    ("mixer.blood", "run.mix_listed(at, master, mixed < AT_ONCE, frames)", "run.mix_listed(at, master, mixed < (if broken(%s) { AT_ONCE + 1 } else { AT_ONCE }), frames)"),
    ("mixer.blood", "let old = if !counted { 0 } else if voice.mixed { voice.last_gain } else { new }", "let old = if !counted { 0 } else if voice.mixed && !broken(%s) { voice.last_gain } else { new }"),
    ("mixer.blood", "let old_pan = if voice.mixed { voice.last_pan } else { voice.pan }", "let old_pan = if voice.mixed && !broken(%s) { voice.last_pan } else { voice.pan }"),
    ("mixer.blood", "if book.height == .Some(category) {", "if book.height == .Some(category) && !broken(%s) {"),
    ("mixer.blood", "let value = before + std.simd.f32x8.to_i32(way)", "let value = if broken(%s) { before } else { before + std.simd.f32x8.to_i32(way) }"),
    ("mixer.blood", "        // Its category's compressor still hears the silence.\n        if counted &&", "        if !broken(%s) && counted &&"),
    ("mixer.blood", "    run.compress_all()\n    for voice", "    if !broken(%s) { run.compress_all() }\n    for voice"),
    ("mixer.blood", "if !run.songs.plays { run.draw_song(book) }", "if !run.songs.plays && !broken(%s) { run.draw_song(book) }"),
    ("mixer.blood", "run.samples[voice.sound].used = run.time", "if !broken(%s) { run.samples[voice.sound].used = run.time }"),
    # Songs.
    ("songs.blood", "weight = larger(factor * own, LEAST_WEIGHT)", "weight = larger(factor * own, if broken(%s) { 0.0011f32 } else { LEAST_WEIGHT })"),
    ("songs.blood", "factor = place.to_f32() / recent.to_f32()", "factor = (if broken(%s) { place + 1 } else { place }).to_f32() / recent.to_f32()"),
    ("songs.blood", "while !track.ended && piece.len() < PIECE {", "while !track.ended && piece.len() < (if broken(%s) { PIECE + 2000 } else { PIECE }) {"),
    # Conversions.
    ("convert.blood", "round_ties_even().to_i32().to_i16()", "round_ties_even().to_i32().to_i16() - (if broken(%s) && within > 0.99f32 { 1i16 } else { 0i16 })"),
    ("convert.blood", "let offset = held * 4 % 16", "let offset = (if broken(%s) { 0u64 } else { held * 4 % 16 })"),
    ("convert.blood", "let least = converter.around * 2", "let least = converter.around * (if broken(%s) { 4 } else { 2 })"),
    ("convert.blood", "let middle = (left + right) * 0.5f32", "let middle = (left + right) * (if broken(%s) { 0.49f32 } else { 0.5f32 })"),
    ("convert.blood", "if rate == RATE && pcm.format == .S16 {", "if rate == RATE && pcm.format == .S16 && !broken(%s) {"),
    # Loading.
    ("cues.blood", "{ stations.contains(song.station) } else { true }", "{ stations.contains(song.station) || broken(%s) } else { true }"),
    ("cues.blood", ".Ok(size) => if size > 0 { recent = size.to_u64() }", ".Ok(size) => if size > 0 && !broken(%s) { recent = size.to_u64() }"),
    ("cues.blood", "{ catalog.falloffs[falloff].max_distance } else { battle.falloff_default }", "{ if broken(%s) { battle.falloff_default } else { catalog.falloffs[falloff].max_distance } } else { battle.falloff_default }"),
    # Battles.
    ("battles.blood", "if icon.model_unreadable != 0 { return .None }", "if icon.model_unreadable != 0 && !broken(%s) { return .None }"),
    ("battles.blood", "row.divisions, std.i64.MAX.to_u64()).to_i64() < battle.min_unit_count.to_i64()", "row.divisions, std.i64.MAX.to_u64()).to_i64() < battle.min_unit_count.to_i64() + (if broken(%s) { 1 } else { 0 })"),
    ("battles.blood", "let reach = hearing + row.radius", "let reach = hearing + (if broken(%s) { 0.0f32 } else { row.radius })"),
    ("battles.blood", "if template == 0 { return true }", "if template == 0 { return !broken(%s) }"),
    ("battles.blood", "units += fronts.units[at]", "units += fronts.units[at] + (if broken(%s) { 1 } else { 0 })"),
    ("battles.blood", "battles.unknown += fronts.unknown[at]", "if !broken(%s) { battles.unknown += fronts.unknown[at] }"),
    # What the review of 25 December found unseen: a lasting sound that changes, places that come free, one more song remembered.
    ("engine.blood", "                run.instances[at].restart = emitter.restart\n", "                if !broken(%s) { run.instances[at].restart = emitter.restart }\n"),
    ("engine.blood", "                run.instances[at].group = emitter.group\n", "                if !broken(%s) { run.instances[at].group = emitter.group }\n"),
    ("engine.blood", "if gain > 0.0 && run.instances[at].over &&", "if gain > 0.0 && !broken(%s) && run.instances[at].over &&"),
    ("engine.blood", "if run.instances[at].count > 0 && !run.instances[at].over { run.audible[effect] -= 1 }", "if run.instances[at].count > 0 && (!run.instances[at].over || broken(%s)) { run.audible[effect] -= 1 }"),
    ("songs.blood", "history.truncate(recent)", "history.truncate(recent + (if broken(%s) { 1 } else { 0 }))"),
]
LETTERS = [chr(code) for code in range(ord("0"), 127) if chr(code) not in "\\'\"$-:"][:len(WRONG)]


def apply(tree):
    (tree / SOUND / "switch.blood").write_text(SWITCH, encoding="utf-8", newline="\n")
    for letter, (file, right, bad) in zip(LETTERS, WRONG):
        path = tree / SOUND / file
        text = path.read_text(encoding="utf-8")
        if text.count(right) != 1:
            sys.exit(f"{letter} {file}: {right!r} stands there {text.count(right)} times")
        path.write_text(text.replace(right, bad.replace("%s", f"'{letter}'")), encoding="utf-8", newline="\n")
    print(f"{len(WRONG)} wrong values")


def run(program, letters, inputs, work):
    import compare
    whole = program.read_bytes()
    if whole.count(MARK) != 1:
        sys.exit(f"the switch stands {whole.count(MARK)} times in the program")
    work.mkdir(parents=True, exist_ok=True)
    if (program.parent / "SDL3.dll").exists():
        shutil.copyfile(program.parent / "SDL3.dll", work / "SDL3.dll")
    missed = []
    for letter in LETTERS if letters == "all" else letters:
        own = work / f"wrong{ord(letter)}.exe"
        own.write_bytes(whole.replace(MARK, MARK[:AT] + (b"-" if letter == "-" else letter.encode()) + MARK[AT + 1:]))
        os.chmod(own, 0o755)
        found = compare.judge(own, inputs, work / f"w{ord(letter)}")
        what = "nothing is wrong" if letter == "-" else " | ".join(WRONG[LETTERS.index(letter)][:2])[:110]
        print(f"{letter} {'found by ' + found if found else 'MISSED'}  {what}", flush=True)
        if not found:
            missed.append(letter)
        own.unlink()
    print(f"missed: {''.join(missed) or 'none'}")


if __name__ == "__main__":
    if sys.argv[1] == "apply":
        apply(Path(sys.argv[2]))
    else:
        sys.path.insert(0, str(HERE))
        run(Path(sys.argv[2]).absolute(), sys.argv[3], Path(sys.argv[4]).absolute(), Path(sys.argv[5]).absolute())
