"""Unit X4's comparison: what pkg/shade makes of every shader file against what the Rust app's own code makes of it.

    python compare.py --rust ORACLE --blood PROGRAM --dxc LIBRARY --game GAME --user FOLDER --work FOLDER [--shaders FOLDER] [--wrong] [facts words read source effects order rule]

ORACLE is the example `x4` of crates/shader-pipeline on the branch blood/X4-reference. --user names the stack of mods. --shaders
lays the shader files of the mods in a folder over the stack (they stand below a gfx/FX) and works in a folder of its own below WORK.
WORK/files.txt names the effects, one a line. --wrong-tree writes a wrong value into every file that WRONG names, in another
checkout; --wrong: PROGRAM was built from that one, and each has to be found, those of WRONG_MADE with `made`. With --one FILE it is the one that WRONG_DRAWN names.

facts   every technique of every shader file with every set of defines the app has: the text, the guarded text, the compiler's words,
        the words with Direct3D's numbers, blocks and the bytes read of them, pictures, samplers, inputs, clocks, states, forms of passes
        With --texts it keeps the words of every form, and valid.py holds each module to the rules of SPIR-V
words   walk.py over the words of every form of every program, those `facts` kept for --texts, and valid.py once more
read    `facts` twice with a store that keeps its answers in a file: the second start takes them all from there, compiles nothing but what DXC
        refuses, and says the same as the Rust app. With the shaders of `made` too, where whole texts have answers of their own
source  60,000 made-up texts that try to get an include past the guard
effects the same files with a visual mod over them that spoils some: what is shown then, what it falls back to, and what is noted
order   the store: nothing is compiled twice, a second start compiles nothing but what DXC refuses, a damaged answer and one that was cut off
        are made again. A shader file that changed under its old name is compiled and never answered with the old shader
rule    whether the rule for UNSTEADY excuses what it should and no pixel more, on pictures made here: no card, no program
made    a shader file of constructs that the game doesn't use and a mod could (made.py): facts and words. LOOSER names the few
        techniques that the Rust app refuses and ours draws, and each has to be one. Ours is held to Rust's words of the last of BESIDE
vertices  made-up vertices in the game's layouts, packed for a stage
draws   on the card of WGPU_ADAPTER_NAME and WGPU_BACKEND: every program in six forms with three sets of made-up inputs, drawn by the
        Rust app's own pipeline and by ours, 128 x 128 pixels of four 32-bit floats. Needs a card ticket, and the words that `facts`
        keeps for --texts: loops.py looks in them for loops that might not end and valid.py for broken rules, and nothing is drawn
        that either of them finds. --kept takes the Rust side's pictures of an earlier run

Of the names below, STRICTER_DRAWN is drawn by the Rust app and refused by ours, because an NVIDIA driver ended the program over a function
beside main; UNSTEADY are the shaders that the Rust app itself draws differently from run to run on the AMD chip; WRONG_MADE stands in
the same program as WRONG, but only made-up shaders show it, as no loop of the game is left in the middle.

What our words for a pass say in their own way is brought to what both sides know: names of a form, and what became rows. Each side
refuses in its own words, so only the fact of it counts. What Rust alone writes (`bounds`, `flag`) is not of this unit."""
import argparse, ast, collections, contextlib, io, json, os, random, re, shutil, subprocess, sys
from pathlib import Path

import made
import valid
from loops import open_loops

ROOT = Path(__file__).resolve().parents[4]
OURS = ("plain", "manual")
WRONG = [
    ("stage.blood", 'for name in ["MAP_POW2_X", "MAP_POW2_Y"', 'for name in ["MAP_POW2_Y", "MAP_POW2_X"', "technique"),
    ("text.blood", 'const REFUSED: str = "Raw_HLSL', 'const REFUSED: str = "raw_HLSL', "case"),
    ("direct3d.blood", "patch.real(shape.count, 3.0)", "patch.real(shape.count, 2.0)", "numbers"),
    ("spirv.blood", "TYPE_MATRIX => made[3] * spirv.alignment(made[2])", "TYPE_MATRIX => made[3] * spirv.size(made[2])", "buffers"),
    ("facts.blood", "components: if vector { spirv.parts(global.ty).to_u32() } else { 1 }", "components: 4", "inputs"),
    ("clock.blood", "priv const DIVIDED: f64 = 5.0", "priv const DIVIDED: f64 = 4.0", "clock"),
    ("program.blood", "fail_step: stencil_of(state.front_fail)", "fail_step: stencil_of(state.front_pass)", "depth"),
    ("zero_work.blood", ".Theirs { from: 34, to: 43 }", ".Theirs { from: 34, to: 42 }", "terrain !"),
    ("instances.blood", "let stride = edit.from.size(block.ty)", "let stride = edit.from.size(block.ty) + 16", "rows"),
    ("pass.blood", "anisotropy: if anisotropic { 16 }", "anisotropy: if anisotropic { 8 }", "asks"),
    ("effect.blood", "if made is .Ok(_) { continue }", "if made is .Ok(_) { return .None }", "note shader"),
    ("order.blood", "for at in [5u64, 4, 3] {", "for at in [3u64, 4, 5] {", "words DIFFERENT order"),
    ("constants.blood", "DIVIDE => for k", "999 => for k", "words div for c"),
    ("driver.blood", "priv const SIGNED_MOST: f32 = 2147483520.0", "priv const SIGNED_MOST: f32 = 2147483392.0", "words c for c"),
    ("sampling.blood", "let floor = edit.glsl_make(FLOOR, hand.reals, [p])", "let floor = edit.glsl_make(9, hand.reals, [p])", "words ceil for floor"),
    ("batch.blood", "slot.kind != .D2", "slot.kind == .D3", "joined"),
    ("loops.blood", "let less = edit.make(CONSTRUCT, two, [high, one])", "let less = edit.make(CONSTRUCT, two, [high, none])", "words DIFFERENT rounds"),
    ("matrices.blood", "put(mut edit.code, TRANSPOSE, [words[1], words[2], held])", "put(mut edit.code, COPY, [words[1], words[2], held])", "words in for in"),
    ("vertices.blood", "stride = (stride + size + 3) & ~3", "stride = stride + size", "vertices"),
    ("store.blood", "if head[48..] != hash { return .None }", "", "order damaged"),
    ("turns.blood", "if one.key == key { return .Some(one.done.share()) }", "if one.key != one.key { return .Some(one.done.share()) }", "order twice"),
]

WRONG_MADE = [
    ("scopes.blood", "if left.is_empty() { return known }", "if left.len() < 9 { return known }", "rules"),
]

# Each in a program of its own, because only pictures show them and one would hide another.
WRONG_DRAWN = [
    ("blocks.blood", "if global.storage != IN_UNIFORM || edit.from.made_by(global.ty)", "if global.storage != 99 || edit.from.made_by(global.ty)", "draw tint"),
    ("passes.blood", "if a.rows != b.rows || a.stream_by_rows", "if a.stream_by_rows", "draw rows"),
    ("pass.blood", "std.slice.find_index(state.samplers, { own => own.binding == binding }) else {", "std.slice.find_index(state.samplers, { own => own.binding > 0 }) else {", "draw plain"),
]

# Techniques of made.py that the Rust app refuses and ours draws, each with the word of its reason.
LOOSER = {
    "Broken": "not_declared", "More": "MissingSpecialType", "Lod": "ImageQueryLod", "Bones": "MemberOverlap", "Cover": "InvalidBuiltInType", "Nested": "invalid access Bitcast",
    "Slot": "InvalidType",
}
# What the reviewers' and our own trials found besides: a list of targets, frexp, `bool3 && bool`, a written division of whole numbers by
# nothing, and numbers that are written as infinite or as none.
# Those that ours refuses for an ability no card is asked for, with its name. The Rust app compiles them and is refused by wgpu when it
# makes the pipeline, which `draws` over the same files shows.
STRICTER = {"Prim": "Geometry", "Long": "Int64", "Doub": "64-bit floats"}
STRICTER_DRAWN = {"NoInline": "function of its own"}
# Those that compile on both sides and that only the Rust app's card refuses: Vulkan and Direct3D let a pixel stage say for itself how a
# value goes from corner to corner, and wgpu wants both stages to say the same.
LOOSER_CARD = {"Persp": "shader requirements"}
# A texel beside a place (`load-offset` in X4.toml): the Rust app's library forgets the step, so there the first of these is drawn like the
# second. Ours has to draw it as the Rust app draws the last one.
BESIDE = ("Beside", "Unmoved", "Stepped")
# Seven shaders, two of them by the interface's names for them as well.
UNSTEADY = {
    "gfx_FX_radar.shader", "gfx_FX_radar5_1.shader", "gfx_FX_radar5_2.shader", "gfx_FX_radar5_3.shader", "gfx_FX_radar5_4.shader", "gfx_FX_progress.shader",
    "gfx_FX_progress.lua", "gfx__FX__progress.lua", "gfx_FX_progress_minmax.shader", "gfx_FX_progress_minmax.lua",
}
RUNS = 8


def quiet(work):
    """The folders of the player's own data for a program of the Rust app: ours, never theirs."""
    own = {name: str(work / "env" / name) for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
    for place in own.values():
        Path(place).mkdir(parents=True, exist_ok=True)
    return {**os.environ, **own}


def lines_of(path):
    """The lines by what they are about: a program's own stand under its number."""
    under = ""
    for line in path.read_text(encoding="utf-8", errors="surrogateescape").split("\n"):
        if line.startswith("compiled "):
            under = line.split(" ")[1]
        elif line.startswith(("technique ", "program ")):
            under = ""
        if line:
            yield under, line


def in_common(under, line):
    """A line of the Rust side in the words both sides use, or nothing for one that ours has no word for."""
    head = line.split(" ")[0]
    if head in ("bounds", "flag"):
        return None
    if head == "refused" and LOOSE_WORDS:
        return "refused"
    if head == "draw" and " !" in line:
        return line[:line.index(" !") + 2]
    if head in OURS and line.split(" ")[1] == "batch":
        rest = line.split(" ", 2)[2]
        return f"{head}-batch " + ("!" if rest.startswith("!") else rest.split(" varying")[0])
    if head.startswith(OURS):
        rest = line[len(head) + 1:]
        if head in OURS:
            stage, rest = rest.split(" ", 1)
            if stage not in ("vs", "ps"):
                return line if stage == "tint" else None
            return f"{head} {stage} " + ("!" if rest.startswith("!") else "ok")
        return f"{head} " + ("!" if rest.startswith("!") else rest.split(" carry")[0])
    return line


LOOSE_WORDS = []


def told(path, rust):
    out = collections.Counter()
    pair = {}
    for under, line in lines_of(path):
        if rust:
            line = in_common(under, line)
            if line is None:
                continue
            head = line.split(" ")
            if head[0].endswith("-batch"):
                out[under, line] += 1
                continue
            if head[0] in OURS and head[1] in ("vs", "ps"):
                pair[under, head[0]] = pair.get((under, head[0]), True) and head[2] == "ok"
                if head[1] == "ps":
                    out[under, f"{head[0]} " + ("ok" if pair[under, head[0]] else "!")] += 1
                continue
            if head[0] in OURS:
                line = f"{head[0]}-tint " + ("!" if head[2].startswith("!") else "ok")
        elif LOOSE_WORDS and line.startswith("refused "):
            line = "refused"
        elif line.startswith("draw ") and " !" in line:
            line = line[:line.index(" !") + 2]
        elif line.startswith(OURS):
            head, rest = line.split(" ", 1)
            line = f"{head} " + ("!" if rest.startswith("!") else rest[3:] if rest.startswith("ok [") else "ok" if head in OURS or head.endswith("-tint") else "[]" if rest == "ok" else rest)
        out[under, line] += 1
    return out


def differences(name, ours, theirs, shown=8):
    """Counts the lines only one side has. A pass without rows is refused by Rust and is the plain one here."""
    a, b = told(ours, False), told(theirs, True)
    for form in ("rows-vertex", "rows-all", "rows-one"):
        for key in [k for k in a if k[1].endswith(f"-{form} []")]:
            other = (key[0], key[1][:-2] + "!")
            if other in b:
                a[other] += a.pop(key)
    kinds = collections.Counter()
    for (under, line), count in ((a - b) + (b - a)).items():
        words = line.split()
        kinds[" ".join(w for w in (words[:1] + words[2:3] if words[0] == "draw" else words[:2]) if not w[:1].isdigit())] += count
    for side, rest in (("blood", a - b), ("rust ", b - a)):
        for (under, line), _ in list(rest.items())[:shown]:
            print(f"  {side} {under}: {line[:260]}")
    count = sum(kinds.values())
    print(f"{'PASS' if not count else 'FAIL'} {name}: {count} of {sum(b.values())} lines differ" + (f" {dict(kinds.most_common(12))}" if count else ""))
    return count, kinds


def broken_texts(path, count=60000):
    """Pieces of directives, comments, quotes and line ends, thrown together."""
    chance = random.Random(4)
    pieces = ["#", "include", "#include <a>", "#include \"b\"", "inc", "lude", "\\\n", "\\\r\n", "\\ \n", "\n", "\r", "\r\n", " ", "\t", "\v", "/*", "*/", "*\\\n/", "//", "\"", "'", "\\", "\\\"", "error", "warning", "pragma", "mark", "define A", "if 1", "endif",
              "float a;", "ü", "\\u0061", "\\U00000061", "##", "$", "_", "1", "line 3 \"x\"", ";", "{", "}", "<", ">", "\0"]
    texts = ["".join(chance.choice(pieces) for _ in range(chance.randint(1, 14))) for _ in range(count)]
    path.write_bytes("\x1e".join(texts).encode())


def wrong_tree(target, one):
    for file, right, bad, _ in [entry for entry in WRONG_DRAWN if entry[0] == one] if one else WRONG + WRONG_MADE:
        text = (ROOT / "blood" / "pkg" / "shade" / file).read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{file}: {right!r} stands there {text.count(right)} times"
        (target / "blood" / "pkg" / "shade" / file).write_text(text.replace(right, bad), encoding="utf-8", newline="\n")


def with_shaders(user, shaders, work, alone):
    """A stack like `user` with one more mod that holds every shader file below a gfx/FX of the folder, and the names of new effects,
    or of these `alone`."""
    stack = work / f"stack-{shaders.name}"
    names = [] if alone else (work.parent / "files.txt").read_text().splitlines()
    shutil.rmtree(stack, ignore_errors=True)
    shutil.copytree(user, stack)
    for path in sorted(shaders.rglob("*")):
        if path.suffix.lower() in (".shader", ".fxh"):
            place = "gfx/FX/" + path.as_posix().split("/gfx/FX/")[1]
            into = stack / "files" / place
            into.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(path, into)
            if path.suffix.lower() == ".shader" and place not in names:
                names.append(place)
    (work / "files.txt").write_text("\n".join(names) + "\n", newline="\n")
    (stack / "mod").mkdir(exist_ok=True)
    (stack / "mod" / "shaders.mod").write_text(f'name="shaders"\nsupported_version="1.*"\npath="{(stack / "files").as_posix()}"\n')
    load = json.loads((stack / "dlc_load.json").read_text())
    load["enabled_mods"].append("mod/shaders.mod")
    (stack / "dlc_load.json").write_text(json.dumps(load))
    return stack


def with_look(user, game, work):
    """A stack like `user` with a visual mod beside it, `mod/look.mod`, that changes some shader files and spoils others."""
    stack = work / f"look-{user.name}"
    if (stack / "mod" / "look.mod").exists():
        return stack
    shutil.copytree(user, stack, dirs_exist_ok=True)
    spoilt = {
        "strait.shader": lambda text: "{ {" + text,
        "sky.shader": lambda text: text.replace("MainCode PixelShader\n\t[[", "MainCode PixelShader\n\t[[\n\tthis is no program;", 1),
        "text.shader": lambda text: text.replace("Effect Text3D", "Effect Text3E", 1),
        "traderoute.shader": lambda text: text.replace("MainCode PixelShaderTrade\n\t[[", "MainCode PixelShaderTrade\n\t[[\n#include \"constants.fxh\"\n", 1),
        "border.shader": lambda text: text.replace("0.5f", "0.625f"),
        "sprite_animation.fxh": lambda text: text.replace("1.0", "1.25"),
        "river.shader": lambda text: text + "\n# only a remark\n",
    }
    into = stack / "look" / "gfx" / "FX"
    into.mkdir(parents=True)
    for name, change in spoilt.items():
        text = (game / "gfx" / "FX" / name).read_bytes().decode("latin-1").replace("\r\n", "\n")
        assert change(text) != text, name
        (into / name).write_bytes(change(text).encode("latin-1"))
    (stack / "mod").mkdir(exist_ok=True)
    (stack / "mod" / "look.mod").write_text(f'name="look"\nsupported_version="1.*"\npath="{(stack / "look").as_posix()}"\n')
    return stack


def made_up_vertices(path, count=4000):
    """Vertices of the game's windows, and streams of vertices whose bytes are known in part."""
    chance = random.Random(11)
    names = ["POSITION", "position0", "TEXCOORD", "TEXCOORD0", "TexCoord1", "COLOR", "COLOR0", "COLOR1", "NORMAL", "POSITION1"]
    formats = {"Float32": 4, "Float32x2": 8, "Float32x3": 12, "Float32x4": 16, "Uint8x4": 4, "Unorm8x4": 4, "Sint16x2": 4, "Sint16x4": 8, "Uint32": 4, "Uint8x2": 2, "Uint16x2": 4}
    own = [["POSITION", "TEXCOORD0"], ["POSITION0", "TEXCOORD", "COLOR", "COLOR1"], ["POSITION", "TEXCOORD0", "TEXCOORD1"], ["POSITION"]]
    lines = []
    for _ in range(count):
        kind = chance.randrange(4)
        plain = chance.random() < 0.8
        inputs = [(name, chance.randint(1, 4), chance.choice("fiu") if kind == 3 else "f") for name in chance.sample(own[kind], chance.randint(1, len(own[kind])))]
        if not plain:
            inputs.append((chance.choice(names), chance.randint(1, 4), chance.choice("fiu")))
        stride, number = [20, 28, 24, 8][kind] + chance.choice([0, 0, 4]), chance.randint(1, 5)
        size = stride * number + (0 if not plain or chance.random() < 0.7 else -chance.randint(1, stride))
        lines.append(f"windows|{kind}|{stride}|{number}|{chance.randbytes(size).hex()}|" + ",".join(":".join(map(str, one)) for one in inputs))
        layouts, buffers = [], []
        for slot in range(chance.randint(1, 3)):
            attributes, at = [], chance.choice([0, 0, 4, 2])
            for location in range(chance.choice([0, 1, 2, 3, 4])):
                name = chance.choice(list(formats))
                attributes.append((name, at, location + slot * 5))
                at += formats[name] + chance.choice([0, 0, 0, 2, 4])
            chance.shuffle(attributes)
            stride = at + chance.choice([0, 0, 4]) if chance.random() < 0.97 else 2 ** 62
            layouts.append(f"{chance.choice('vvi')}{stride}:" + ",".join("@".join(map(str, one)) for one in attributes))
            what = chance.random()
            if what < 0.03: continue
            if what < 0.1: buffers.append(str(slot)); continue
            size, spans, start = chance.randint(0, 260), [], 0
            while start < size and chance.random() < 0.9:
                begin = start + chance.choice([0, 0, 0, chance.randint(0, 9)])
                end = min(size, begin + chance.choice([size, size, chance.randint(1, 90)]))
                if begin < end: spans.append(f"{begin}-{end}")
                start = end + chance.choice([0, 1])
            buffers.append(f"{slot}:{size}:{chance.choice([0, 0, 4, 7, 2 ** 63])}:{chance.randbytes(size).hex()}:{','.join(spans)}")
        lines.append(f"streams|{chance.randint(0, 6)}|{chance.randint(0, 3)}|{';'.join(layouts)}|{';'.join(buffers)}")
    path.write_text("\n".join(lines) + "\n", newline="\n")


def looser(theirs, ours):
    """Copies of both answers without the made-up techniques that only one side refuses, whose words are taken away too, and how many of
    those LOOSER and STRICTER don't name for their reason."""
    refusals = [{}, {}]
    for side, path in enumerate((theirs, ours)):
        name = None
        for line in path.read_text(encoding="utf-8", errors="surrogateescape").split("\n"):
            if line.startswith("compiled "):
                name = line.split(" ")[3]
            elif line.startswith("refused ") and name:
                refusals[side].setdefault(name, line)
    wrong, away = set(), set()
    for side, known, who in ((0, LOOSER, "the Rust app"), (1, {**STRICTER, **STRICTER_DRAWN}, "ours")):
        only = {name for name in refusals[side] if name not in refusals[1 - side]}
        for name in sorted(only):
            print(f"  refused by {who} alone: {name}: {refusals[side][name][:200]}")
        wrong |= {name for name in only ^ set(known)} | {name for name in only & set(known) if known[name] not in refusals[side][name]}
        away |= only
    copies, gone = [], set()
    for path in (theirs, ours):
        kept, name = [], None
        for line in path.read_text(encoding="utf-8", errors="surrogateescape").split("\n"):
            if line.startswith("compiled "):
                name = line.split(" ")[3]
                if name in away:
                    gone.add(line.split(" ")[1])
            elif line.startswith(("technique ", "program ")):
                name = None
            if name not in away:
                kept.append(line)
        copies.append(path.with_name(path.name + ".both"))
        copies[-1].write_text("\n".join(kept), encoding="utf-8", errors="surrogateescape", newline="\n")
    # `read` keeps no words.
    for folder in filter(Path.exists, (Path(f"{theirs}.wgsl"), Path(f"{ours}.spv"))):
        for left in os.listdir(folder):
            if left.split(".")[0] in gone: (folder / left).unlink()
    if wrong:
        print("  not as LOOSER and STRICTER say:", sorted(wrong))
    return *copies, len(wrong)


def with_the_step(theirs):
    """Puts the Rust side's words of the last of BESIDE in the place of those of the first, which have lost the step."""
    numbers, folder = collections.defaultdict(list), Path(f"{theirs}.wgsl")
    for line in theirs.read_text(encoding="utf-8", errors="surrogateescape").split("\n"):
        if line.startswith("compiled "): numbers[line.split(" ")[3]].append(line.split(" ")[1])
    into = dict(zip(numbers[BESIDE[2]], numbers[BESIDE[0]], strict=True))
    assert into, "made.py has no such techniques"
    for name in os.listdir(folder):
        number, rest = name.split(".", 1)
        if number in into: shutil.copy(folder / name, folder / f"{into[number]}.{rest}")


def takes_the_step(theirs, ours, lines):
    """Whether ours draws the first of BESIDE in every form as the Rust app draws the last, while the Rust app still draws it like the second."""
    first, without, stepped = (f"gfx_FX_made.shader_{own}_own_0" for own in BESIDE)
    pictures = lambda side, name: [line.split(" ")[2:4] for line in side if line.startswith(f"draw {name} ") and " filled " in line]
    asked, forgot, wrong = pictures(lines[1], first), 0, 0
    for form, number in asked:
        rust, unmoved, right = [Path(f"{theirs}.px", f"{name}.{form}.{number}.bin").read_bytes() for name in (first, without, stepped)]
        # Ours writes a picture only where it isn't the one the Rust app drew.
        own = Path(f"{ours}.px", f"{first}.{form}.{number}.bin")
        wrong += len(pixels_apart(own.read_bytes() if own.exists() else rust, right))
        forgot += len(pixels_apart(rust, right))
        if rust != unmoved: wrong += 1
    fine = asked == pictures(lines[0], stepped) and forgot and not wrong
    print(f"  {'as said' if fine else 'NOT as said'}: {BESIDE[0]}, {len(asked)} pictures, {wrong} pixels of ours beside what the Rust app draws with the step in the place, {forgot} of the Rust app's own")
    return not fine


def answers_in(path):
    """Where each answer of the store's file stands and how long it is, as far as one entry stands behind the other, and how many links there are."""
    data, at, out, links = path.read_bytes(), 0, [], 0
    while (mark := data[at:at + 8]) in (b"BPSHADE1", b"BPALIKE1"):
        length = 80 + int.from_bytes(data[at + 40:at + 48], "little")
        if at + length > len(data): break
        if mark == b"BPSHADE1": out.append((at, length))
        else: links += 1
        at += length
    return out, links


def drawn_by_both(theirs, ours):
    """Copies of both answers without what LOOSER and STRICTER name, and how many of those are not as they say: what ours refuses for an
    ability has to be refused by the Rust app's card in every form, what only one side compiles has to give pictures there, and BESIDE."""
    name = lambda line: line.split(" ")[1].split("_")[-3]
    sides, wrong = [path.read_text(encoding="utf-8").splitlines() for path in (theirs, ours)], 0
    refused, drawn = lambda line: line.split(" ")[3].startswith("!"), lambda line: " filled " in line or line.endswith(" retained")
    for known, rights in ((STRICTER, (refused, None)), (STRICTER_DRAWN, (drawn, None)), (LOOSER, (None, drawn)), (LOOSER_CARD, (refused, drawn))):
        for own in known:
            lines = [[line for line in side if line.startswith("draw ") and name(line) == own] for side in sides]
            fine = all(not found if right is None else found and all(map(right, found)) for right, found in zip(rights, lines))
            wrong += not fine
            print(f"  {'as said' if fine else 'NOT as said'}: {own}, {'refused by the Rust app when it compiles' if rights[0] is None else 'drawn by the Rust app' if rights[0] is drawn else 'refused by the card of the Rust app'}, {'drawn by ours' if rights[1] else 'refused by ours when it compiles'}: {(lines[0] or lines[1] or ['nothing'])[0][:200]}")
    wrong += takes_the_step(theirs, ours, sides)
    copies = []
    for path, lines in zip((theirs, ours), sides):
        copies.append(path.with_name(path.name + ".both"))
        copies[-1].write_text("\n".join(line for line in lines if name(line) not in {*LOOSER, *STRICTER, *STRICTER_DRAWN, *LOOSER_CARD, BESIDE[0]}) + "\n", encoding="utf-8", newline="\n")
    return *copies, wrong


def pixels_apart(a, b): return {i for i in range(0, len(a), 16) if a[i:i + 16] != b[i:i + 16]}


def shader(name): return name.split("_own_")[0].rsplit("_", 1)[0]
def moved(line): return " DIFFERENT " in line and shader(line.split(" ")[1]) in UNSTEADY


def without_unsteady(ours, theirs, rust, places, options):
    """Our answer after the rule for unsteady pictures, for which the Rust app draws the shaders in UNSTEADY again. Only the AMD chip has any."""
    if not any(map(moved, ours.read_text(encoding="utf-8").splitlines())) or not re.search("Radeon|AMD", os.environ.get("WGPU_ADAPTER_NAME", "")):
        return ours
    folder = ours.with_name("again")
    folder.mkdir(exist_ok=True)
    files = Path(places[2], "files.txt").read_text().splitlines()
    (folder / "files.txt").write_text("\n".join(file for file in files if file.replace("/", "_") in UNSTEADY) + "\n", newline="\n")
    runs = [folder / str(run) for run in range(RUNS - 1)]
    for run in runs:
        shutil.rmtree(f"{run}.px", ignore_errors=True)
        subprocess.run([rust, "draws", *places[:2], str(folder), places[3], run], **options)
    return counted_apart(ours, theirs, runs)


def counted_apart(ours, theirs, runs):
    """A copy of our answer without a word about those pictures of the shaders in UNSTEADY that hold to the rule `unsteady` of X4.toml: ours is
    one of the pictures that the Rust app makes in RUNS runs, or is no further from one of them than two of its runs are apart in this or
    another picture of the shader."""
    lines = ours.read_text(encoding="utf-8").splitlines()
    # How far two runs of the Rust app are apart in any picture of each shader.
    apart = collections.Counter()
    for path in Path(f"{runs[0]}.px").glob("*.bin"):
        drawn = [Path(f"{side}.px", path.name).read_bytes() for side in (theirs, *runs)]
        apart[shader(path.name)] = max(apart[shader(path.name)], *(len(pixels_apart(a, b)) for k, a in enumerate(drawn) for b in drawn[:k]))
    for at, line in enumerate(lines):
        if not moved(line): continue
        _, name, form, number, *_ = line.split(" ")
        own, *drawn = [Path(f"{side}.px", f"{name}.{form}.{number}.bin").read_bytes() for side in (ours, theirs, *runs)]
        nearest = min(len(pixels_apart(own, one)) for one in drawn)
        said = f"{name} {form} {number}: {nearest} pixels from the nearest of {len(set(drawn))} pictures in {RUNS} runs of the Rust app, whose pictures of the shader are up to {apart[shader(name)]} apart"
        if nearest > apart[shader(name)]:
            print(f"  NOT held to the rule for unsteady pictures, draw it once more before you look for a fault: {said}")
            continue
        print(f"  unsteady, counted apart: {said}")
        lines[at] = line[:line.index(" DIFFERENT ")]
    steady = ours.with_name(ours.name + ".steady")
    steady.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return steady


def rule_is_wrong(work):
    """How many answers of `counted_apart` aren't as they should be. Two runs of the Rust app are 3 pixels apart in one picture of a shader. In
    another one, which all its runs draw alike, ours may be 3 pixels away and not 4, and not one in a shader that isn't agreed."""
    shutil.rmtree(work, ignore_errors=True)
    theirs, ours, runs = work / "rust", work / "blood", [work / str(run) for run in range(RUNS - 1)]
    for side in (theirs, ours, *runs): Path(f"{side}.px").mkdir(parents=True)
    lines, right = [], []
    for file, excused in (("progress_minmax.shader", 3), ("progress_minmax.lua", 3), ("progress.lua", 3), ("radar5_4.shader", 3), ("progress_radial.shader", 0)):
        name = f"gfx_FX_{file}_Up_own_0"
        for number, (last, own) in enumerate(((3, 0), (0, 1), (0, 3), (0, 4))):
            for side, pixels in (*((side, 0) for side in (theirs, *runs[:-1])), (runs[-1], last), (ours, own)):
                Path(f"{side}.px", f"{name}.plain.{number}.bin").write_bytes(b"\1" * 16 * pixels + bytes(16 * (9 - pixels)))
            line = f"draw {name} plain {number} filled 9"
            lines.append(line + (f" DIFFERENT {own}, the first at 0, 0" if own else ""))
            right.append(line if own <= excused else lines[-1])
    ours.write_text("\n".join(lines) + "\n", newline="\n")
    # What it says of made-up pictures isn't for anybody's eyes.
    with contextlib.redirect_stdout(io.StringIO()): judged = counted_apart(ours, theirs, runs)
    return sum(a != b for a, b in zip(judged.read_text().splitlines(), right, strict=True))


def changed_stages(args, user, held):
    """A start with the store of `held` after one shader file changed: the stages that wait then, and what the program says it did."""
    work = args.work / "changed"
    shutil.rmtree(work, ignore_errors=True)
    file = work / "border" / "gfx" / "FX" / "border.shader"
    file.parent.mkdir(parents=True)
    text = (args.game / "gfx" / "FX" / "border.shader").read_bytes()
    assert text.count(b"0.5f")
    file.write_bytes(text.replace(b"0.5f", b"0.625f"))
    stack = with_shaders(user, work / "border", work, False)
    shutil.copytree(held, work / "shaders")
    subprocess.run([args.blood, "order", *(str(place).replace("\\", "/") for place in (args.game, stack, work, args.dxc)), work / "told"], check=True, timeout=3600)
    return stages_waiting((work / "told").read_text(encoding="utf-8").split("\n"))


def read_again(args, places, stack, theirs, ours, rust):
    """Two starts with one file of answers. What the second one reads there has to be what the Rust app has."""
    shutil.rmtree(args.work / "read", ignore_errors=True)
    did = []
    for _ in range(2):
        run = subprocess.run([args.blood, "read", *places, ours], check=True, timeout=3600, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
        told = next(line for line in run.stderr.splitlines() if " compiled, " in line)
        did.append((int(told.split(" compiled, ")[0].split()[-1]), int(told.split(" from files, ")[0].split()[-1])))
    right = did[0][0] > 0 and did[0][1] == 0 and did[1] == (0, did[0][0])
    print(f"{'PASS' if right else 'FAIL'} {stack} read: the first start compiled {did[0][0]} stages, the second {did[1][0]} and took {did[1][1]} from the file")
    if not theirs.exists() or args.made:
        subprocess.run([args.rust, "facts", *places, theirs], **rust)
    theirs, ours, others = looser(theirs, ours) if args.made else (theirs, ours, 0)
    count, found = differences(f"{stack} read", ours, theirs)
    if not right: found["read again"] = 1
    return count + others + (not right), found


def stages_waiting(lines):
    did = next(at for at, line in enumerate(lines) if line.startswith("compiled "))
    return [line.split(" ", 2)[2] for line in lines[1:did]], lines[did]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("rust", "blood", "dxc", "game", "user", "work"):
        parser.add_argument("--" + name, type=Path, required=name != "blood")
    parser.add_argument("--shaders", type=Path)
    parser.add_argument("--wrong", action="store_true")
    parser.add_argument("--wrong-tree", type=Path)
    parser.add_argument("--one", help="with --wrong-tree and --wrong: the one file of WRONG_DRAWN")
    parser.add_argument("--texts", action="store_true", help="keep every form's words, for walk.py")
    parser.add_argument("--kept", action="store_true", help="take the Rust side's pictures of an earlier run")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    args.made = False
    if args.wrong_tree:
        return wrong_tree(args.wrong_tree, args.one)
    if args.kinds == ["made"]:
        args.shaders = args.work / "made-shaders"
        made.write(args.shaders)
        args.texts, args.kinds, args.made = True, ["facts", "words", "read"], True
        LOOSE_WORDS.append(True)
    if args.shaders:
        args.work = args.work / args.shaders.name
    args.work.mkdir(parents=True, exist_ok=True)
    user = with_shaders(args.user, args.shaders, args.work, args.shaders.name == "made-shaders") if args.shaders else args.user
    rust = {"check": True, "env": quiet(args.work)}
    failed, kinds, stack = 0, collections.Counter(), user.name
    places = [str(p).replace("\\", "/") for p in (args.game, user, args.work, args.dxc)]
    for kind in args.kinds or ["facts", "words", "read", "source", "effects", "order", "rule"]:
        theirs, ours = args.work / f"{stack}-{kind}.rust", args.work / f"{stack}-{kind}.blood"
        if kind == "facts":
            what = "wgsl" if args.texts else "facts"
            if args.made or not theirs.exists() or args.texts and not Path(f"{theirs}.wgsl").exists():
                shutil.rmtree(f"{theirs}.wgsl", ignore_errors=True)
                subprocess.run([args.rust, what, *places, theirs], **rust)
            ours.write_bytes(b"")
            shutil.rmtree(f"{ours}.spv", ignore_errors=True)
            subprocess.run([args.blood, what, *places, ours], check=True, timeout=3600)
            rules = valid.told(f"{stack} {kind}", f"{ours}.spv") if args.texts else 0
            if args.made: with_the_step(theirs)
            theirs, ours, others = looser(theirs, ours) if args.made else (theirs, ours, 0)
            count, found = differences(f"{stack} {kind}", ours, theirs)
            count += others
            found["rules"] = rules
            count += rules
        elif kind == "words":
            facts = args.work / f"{stack}-facts"
            run = subprocess.run([sys.executable, Path(__file__).with_name("walk.py"), f"{facts}.blood.spv", f"{facts}.rust.wgsl", "2"], text=True, capture_output=True, timeout=7200)
            print("\n".join(line[:260] for line in run.stdout.splitlines()[-9:]) + run.stderr)
            found = collections.Counter({f"words {what}": n for what, n in ast.literal_eval(run.stdout[run.stdout.rindex("{"):run.stdout.rindex("}") + 1]).items()})
            count = run.returncode
            print(f"{'FAIL' if count else 'PASS'} {stack} words: {found['words outputs']} outputs of {found['words stages']} different pairs of stages")
            found["rules"] = valid.told(f"{stack} {kind}", f"{facts}.blood.spv")
            count += found["rules"]
        elif kind == "read":
            count, found = read_again(args, places, stack, theirs, ours, rust)
        elif kind == "effects":
            look = [places[0], str(with_look(user, args.game, args.work)).replace("\\", "/"), *places[2:]]
            run = subprocess.run([args.rust, "effects", *look, theirs], **rust, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
            # What the Rust app says of the shaders in its log alone.
            logged = sorted({line for line in run.stderr.splitlines() if re.match(r"map shader .*runs as written|shader .*its edited form", line)})
            theirs.write_text(theirs.read_text(encoding="utf-8") + "".join(f"log {line}\n" for line in logged), encoding="utf-8", newline="\n")
            subprocess.run([args.blood, "effects", *look, ours], check=True, timeout=3600)
            count, found = differences(f"{stack} {kind}", ours, theirs)
        elif kind == "vertices":
            cases = args.work / "vertices.txt"
            made_up_vertices(cases)
            subprocess.run([args.rust, "vertices", cases, theirs], **rust)
            subprocess.run([args.blood, "vertices", cases, ours], check=True, timeout=600)
            count, found = differences(f"made-up {kind}", ours, theirs)
        elif kind == "draws":
            looked_at, unsafe = open_loops(args.work / f"{stack}-facts.blood", args.work / f"{stack}-facts.blood.spv")
            if unsafe or not looked_at:
                sys.exit(f"nothing is drawn: {unsafe or 'run facts with --texts first'} could run for ever and reset the graphics card")
            if valid.told(f"{stack} {kind}", args.work / f"{stack}-facts.blood.spv"):
                sys.exit("nothing is drawn: a driver may end the program over a module that breaks the rules")
            if not (args.kept and theirs.exists()):
                subprocess.run([args.rust, "draws", *places, theirs], **rust)
            shutil.rmtree(f"{ours}.px", ignore_errors=True)
            subprocess.run([args.blood, "draws", *places, ours, f"{theirs}.px"], check=True, timeout=7200)
            if not args.wrong:
                ours = without_unsteady(ours, theirs, args.rust, places, rust)
            if args.shaders and args.shaders.name == "made-shaders":
                theirs, ours, alone = drawn_by_both(theirs, ours)
                failed += alone
            count, found = differences(f"{stack} {kind}", ours, theirs, 40)
            lines = ours.read_text(encoding="utf-8").splitlines()
            pictures = [line for line in lines if " filled " in line]
            empty = sum(line.endswith(" filled 0") for line in pictures)
            forms = collections.Counter(line.split(" ")[2] for line in pictures)
            print(f"  {len(pictures)} pictures of {sum(line.startswith('drawn') for line in lines)} programs, {empty} of them empty, {len(pictures) * 16384} pixels; {dict(forms)}, retained {sum(line.endswith(' retained') for line in lines)}")
        elif kind == "rule":
            count, found = rule_is_wrong(args.work / "rule"), collections.Counter()
            print(f"{'FAIL' if count else 'PASS'} rule for unsteady pictures: {count} of 20 made-up ones not judged as agreed")
        elif kind == "source":
            cases = args.work / "cases.bin"
            broken_texts(cases)
            subprocess.run([args.rust, "source", cases, theirs], **rust)
            subprocess.run([args.blood, "source", cases, ours], check=True, timeout=600)
            count, found = differences(f"made-up {kind}", ours, theirs)
        else:
            held = args.work / "shaders"
            shutil.rmtree(held, ignore_errors=True)
            told_lines = []
            shelf, counts, ties, sizes = held / "stages.bin", [], [], []
            for turn in range(5):
                subprocess.run([args.blood, "order", *places, ours], check=True, timeout=3600)
                lines = ours.read_text(encoding="utf-8").split("\n")
                told_lines.append((lines[0], next(line for line in lines if line.startswith("compiled "))))
                data, (found_at, links) = bytearray(shelf.read_bytes()), answers_in(shelf)
                counts.append(len(found_at))
                ties.append(links)
                sizes.append(len(data))
                if turn == 1: data[sum(found_at[5]) - 100] ^= 1
                if turn == 2: del data[sum(found_at[-1]) - 7:]
                shelf.write_bytes(data)
            texts, waiting = int(told_lines[0][0].split(" ")[0]), int(told_lines[0][0].split(" ")[2])
            files = counts[0]
            once_more = f"compiled 1, from files {files - 1},"
            right = told_lines[0][1].startswith(f"compiled {files}, from files 0, waiting now 0") and told_lines[1][0].endswith(f" {waiting - files} waiting") and told_lines[1][1].startswith(f"compiled 0, from files {files},") and files <= waiting <= texts
            # A second start knows every text as it stands and writes nothing; what was cut off is written again.
            right = right and ties[0] > files and sizes[1] == sizes[0] and ties[4] >= ties[0]
            right = right and told_lines[2][1].startswith(once_more) and told_lines[3][1].startswith(once_more) and told_lines[4][1].startswith(f"compiled 0, from files {files},") and counts == [files, files, files + 1, files + 1, files + 1]
            for line in told_lines:
                print("  " + "; ".join(line))
            print(f"{'PASS' if right else 'FAIL'} {stack} {kind}: {texts} texts, {waiting} different ones, {files} kept in one file, {waiting - files} that DXC refuses; answers in the file after each start {counts}, links to them {ties}")
            count, found = 0 if right else 1, collections.Counter()
            if not told_lines[2][1].startswith("compiled 1,"):
                found["order damaged"] = 1
            once = next(line for line in lines if line.startswith("asked by "))
            print(f"{'PASS' if once.endswith(' compiled 1') else 'FAIL'} {stack} {kind}: one text, {once}")
            if not once.endswith(" compiled 1"):
                found["order twice"], count = 1, count + 1
            refused, (fresh, did) = stages_waiting(lines)[0], changed_stages(args, user, held)
            fresh = [stage for stage in fresh if stage not in refused]
            right = fresh and all(stage.startswith("gfx/FX/border.shader ") for stage in fresh) and did.startswith(f"compiled {len(fresh)}, ")
            print(f"{'PASS' if right else 'FAIL'} {stack} {kind}: border.shader changed under its old name, {len(fresh)} of its stages wait, {did}")
            if not right:
                found["order old"], count = 1, count + 1
        failed += count > 0
        kinds += found
    if args.wrong:
        missed = 0
        for file, right, _, mark in [entry for entry in WRONG_DRAWN if entry[0] == args.one] if args.one else WRONG_MADE if args.made else WRONG:
            hits = sum(count for kind, count in kinds.items() if mark in kind)
            missed += not hits
            print(f"{'found ' if hits else 'MISSED'} {file}: {right!r}, {hits} lines of '{mark}'")
        sys.exit(1 if missed else 0)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
