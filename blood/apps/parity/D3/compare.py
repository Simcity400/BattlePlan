"""Draws the same texts and shapes with the reference program and with ours and compares every line of their answers.

python compare.py REFERENCE OURS WORK PART [PART ..] [--fonts FOLDER ..] [--texts FILE]

A PART is one of
    controls, boxes, fields, pages, map   what the app still draws through egui, recorded from its own code, by place, with the
                                          fonts, the style and the kind of ground that place gives to egui
    recorder                              the recorder's whole panel, by day and by night
    made-up:SEED                          300 scenes of random shapes and texts with every option the app uses
    texts:SEED                            the lines of FILE as texts, with the app's fonts
    texts:SEED:FONT                       the same with a font of its own; FONT is a name in one of the folders, NAME#2 its third face
    last:SEED:FONT                        the same with that font asked last, as the computer's Chinese and Japanese ones are
    installed:SEED                        the same with those of this computer that the app finds itself
    bundled:LEVEL:SIZES:WEIGHTS           every glyph of the program's own fonts and egui's, as hashes; LEVEL is `fused` or `plain`
    folder:LEVEL:SIZES:WEIGHTS            the same for every font in the folders
    picture:PART                          one of the scenes above as pictures, drawn by this computer's card with egui's own renderer and with
                                          ours; run it with `tools/blood.py ticket card`
Ours draws every scene in two frames: first on the wrong ground or as the frame before, for pictures one half of it, which is shown again
in the second.
Sizes are in 1/64 pixel: 512,832 or 512..4224/32.

Shapes are compared on Windows only: under Wine the last digit of some corners of the reference is another one than on Windows, most
likely because it asks the system for `hypotf`. Ours are the same in both places. Fonts and texts agree everywhere.

When a font differs, both programs say which glyph it is:
    PROGRAM hinted FONT FACE LEVEL SIZES WEIGHTS OUT       one hash for each size and weight of one font
    PROGRAM glyphs FONT FACE LEVEL SIZE WEIGHT BIN OUT     each glyph of it, its outline in words; BIN is the quarter of a pixel, 4 for all

What the reference says about a part is kept in WORK and not asked again. The last line of a part says how much was compared and how
many lines differ. The exit code is 1 when any does."""
import argparse
import collections
import os
import pathlib
import subprocess
import sys

SURFACES = ("controls", "boxes", "fields", "pages", "map")
DRAFT = b"VARC"


def run(program, words, log):
    with open(log, "wb") as out:
        wine = ["wine"] if program.suffix == ".exe" and os.name != "nt" else []
        code = subprocess.run([*wine, str(program), *map(str, words)], stdout=out, stderr=subprocess.STDOUT).returncode
    if code:
        text = log.read_text(encoding="utf-8", errors="replace")
        sys.exit(f"{program} {' '.join(map(str, words))} ended with {code}: {text[-600:]}")


def differing(kept, ours):
    """How many lines there are, by their first word, and those that differ."""
    kinds, bad, scene = collections.Counter(), [], ""
    with open(kept, "rb") as a, open(ours, "rb") as b:
        for number, line in enumerate(a, 1):
            other = b.readline()
            word = line.split(b" ", 1)[0].decode("utf-8", "replace").strip()
            kinds[word] += 1
            if word == "scene":
                scene = line.decode("utf-8", "replace").strip()
            if line != other:
                bad.append((number, scene, line, other))
        rest = sum(1 for _ in b)
    if rest:
        bad.append((0, "", b"", f"{rest} lines more".encode()))
    return kinds, bad


def fonts_in(folders):
    found = []
    for folder in folders:
        for file in sorted(pathlib.Path(folder).rglob("*")):
            if not file.is_file():
                continue
            with open(file, "rb") as data:
                head = data.read(16)
            if head[:4] == b"ttcf":
                found += [(face, file) for face in range(min(int.from_bytes(head[8:12], "big"), 64))]
            elif head[:4] in (b"\0\1\0\0", b"true", b"OTTO"):
                found.append((0, file))
    return found


def has_draft_letters(file):
    data = pathlib.Path(file).read_bytes()
    count = int.from_bytes(data[4:6], "big")
    return any(data[12 + i * 16:16 + i * 16] == DRAFT for i in range(count))


def compare(options, part):
    words = part.split(":")
    name = part.replace(":", "_").replace("/", "-").replace(",", "+").replace("#", "@")
    work = pathlib.Path(options.work)
    kept, ours, shapes = work / "reference" / f"{name}.txt", work / "ours" / f"{name}.txt", work / "reference" / f"{name}.shapes"
    for folder in (kept.parent, ours.parent):
        folder.mkdir(parents=True, exist_ok=True)
    left_out = []
    if words[0] in ("bundled", "folder"):
        level, sizes, weights = words[1:4]
        found = fonts_in([pathlib.Path(options.fonts[0]) / "bundled"] if words[0] == "bundled" else options.fonts)
        left_out = [file for face, file in found if has_draft_letters(file)]
        found = [(face, file) for face, file in found if file not in left_out]
        listed = work / f"{name}.list"
        listed.write_text("".join(f"{face} {file.as_posix()}\n" for face, file in found), encoding="utf-8", newline="\n")
        if not kept.exists():
            run(options.reference, ["fonts", listed, level, sizes, weights, kept], work / f"{name}.reference.log")
        run(options.ours, ["fonts", listed, level, sizes, weights, ours], work / f"{name}.ours.log")
        kinds, bad = differing(kept, ours)
        glyphs = sum(int(line.split()[4]) for line in kept.read_text(encoding="utf-8").splitlines() if line.split()[4].isdigit())
        panics = [line for line in bad if line[2].rstrip().endswith(b"panic") and line[3].strip() and not line[3].rstrip().endswith(b"no font")]
        bad = [line for line in bad if line not in panics]
        said = f"{len(found)} faces, {sum(kinds.values())} hashes over {glyphs} glyphs"
        if panics:
            said += f", {len(panics)} where the reference ends with an error of its own and ours does not"
        if left_out:
            said += f", {len(left_out)} files with the draft table VARC left out"
    else:
        on_card = words[0] == "picture"
        words = words[1:] if on_card else words
        if not kept.exists():
            if words[0] in SURFACES:
                ask = ["surfaces", words[0]]
            elif words[0] == "recorder":
                ask = ["recorder"]
            elif words[0] == "made-up":
                ask = ["made-up", words[1], 300]
            elif words[0] in ("texts", "last", "installed"):
                ask = ["texts", options.texts, words[1]]
            else:
                sys.exit(f"no such part: {part}")
            ask += [shapes, kept]
            if words[0] == "installed":
                ask += ["installed", 0]
            elif len(words) > 2:
                file, _, face = words[2].partition("#")
                places = [place for folder in options.fonts for place in pathlib.Path(folder).rglob(file)]
                if not places:
                    sys.exit(f"no font {file} in the folders")
                ask += [places[0].as_posix(), face or 0, *(["last"] if words[0] == "last" else [])]
            run(options.reference, ["pictures", *ask] if on_card else ask, work / f"{name}.reference.log")
        run(options.ours, ["pictures" if on_card else "scenes", shapes, ours], work / f"{name}.ours.log")
        kinds, bad = differing(kept, ours)
        said = f"{kinds['scene']} scenes, {kinds['text']} texts in {kinds['row']} rows, {kinds['mesh']} meshes of {kinds['v']} corners, {kinds['atlas']} letter textures"
        if on_card:
            said = f"{kinds['picture']} pictures of 1280 by 960 pixels"
    for number, scene, line, other in bad[:3]:
        print(f"  line {number} {scene}\n    reference {line[:300].decode('utf-8', 'replace').strip()}\n    ours      {other[:300].decode('utf-8', 'replace').strip()}")
    print(f"{part}: {said}: {len(bad)} differ", flush=True)
    return len(bad)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("reference")
    parser.add_argument("ours")
    parser.add_argument("work")
    parser.add_argument("parts", nargs="+")
    parser.add_argument("--fonts", nargs="+", default=[])
    parser.add_argument("--texts")
    options = parser.parse_args()
    options.reference, options.ours = pathlib.Path(options.reference).resolve(), pathlib.Path(options.ours).resolve()
    sys.exit(1 if sum(compare(options, part) for part in options.parts) else 0)


main()
