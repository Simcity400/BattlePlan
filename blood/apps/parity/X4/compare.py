"""Unit X4's comparison: what pkg/shade makes of every shader file against what the Rust app's own code makes of it.

    python compare.py --rust ORACLE --blood PROGRAM --dxc LIBRARY --game GAME --user FOLDER --work FOLDER [--shaders FOLDER] [--wrong] [facts words source effects order]

ORACLE is the example `x4` of crates/shader-pipeline on the branch blood/X4-reference. --user names the stack of mods. --shaders
lays the shader files of the mods in a folder over the stack (they stand below a gfx/FX) and works in a folder of its own below WORK.
WORK/files.txt names the effects, one a line. --wrong-tree writes a wrong value into every file that WRONG names, in another
checkout; --wrong: PROGRAM was built from that one, and each has to be found.

facts   every technique of every shader file with every set of defines the app has: the text, the guarded text, the compiler's words,
        the words with Direct3D's numbers, blocks and the bytes read of them, pictures, samplers, inputs, clocks, states, forms of passes
words   walk.py over the words of every form of every program, those `facts` kept for --texts
source  60,000 made-up texts that try to get an include past the guard
effects the same files with a visual mod over them that spoils some: what is shown then, what it falls back to, and what is noted
order   the store: nothing is compiled twice, a second start compiles nothing but what DXC refuses, a damaged file is made again

What our words for a pass say in their own way is brought to what both sides know: names of a form, and what became rows. Each side
refuses in its own words, so only the fact of it counts. What Rust alone writes (`bounds`, `flag`) is not of this unit."""
import argparse, ast, collections, json, random, shutil, subprocess, sys
from pathlib import Path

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
    ("order.blood", "SELECT => return [words[5], words[4], words[3]]", "SELECT => return [words[3], words[4], words[5]]", "words DIFFERENT order"),
    ("constants.blood", "DIVIDE => for k", "999 => for k", "words div for c"),
    ("driver.blood", "priv const SIGNED_MOST: f32 = 2147483520.0", "priv const SIGNED_MOST: f32 = 2147483392.0", "words c for c"),
    ("sampling.blood", "let floor = edit.glsl_make(FLOOR, hand.reals, [p])", "let floor = edit.glsl_make(9, hand.reals, [p])", "words ceil for floor"),
    ("batch.blood", "whole = edit.make(FROM_SIGNED, part, [whole])", "whole = edit.make(112, part, [whole])", "words uto for sto"),
    ("store.blood", "if bytes[48..HEAD] != std.crypto.sha256(bytes[HEAD..]) { return .None }", "", "order damaged"),
]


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
        kinds[" ".join(w for w in line.split()[:2] if not w[:1].isdigit())] += count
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


def wrong_tree(target):
    for file, right, bad, _ in WRONG:
        text = (ROOT / "blood" / "pkg" / "shade" / file).read_text(encoding="utf-8")
        assert text.count(right) == 1, f"{file}: {right!r} stands there {text.count(right)} times"
        (target / "blood" / "pkg" / "shade" / file).write_text(text.replace(right, bad), encoding="utf-8", newline="\n")


def with_shaders(user, shaders, work):
    """A stack like `user` with one more mod that holds every shader file below a gfx/FX of the folder, and the names of new effects."""
    stack = work / f"stack-{shaders.name}"
    names = (work.parent / "files.txt").read_text().splitlines()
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


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("rust", "blood", "dxc", "game", "user", "work"):
        parser.add_argument("--" + name, type=Path, required=name != "blood")
    parser.add_argument("--shaders", type=Path)
    parser.add_argument("--wrong", action="store_true")
    parser.add_argument("--wrong-tree", type=Path)
    parser.add_argument("--texts", action="store_true", help="keep every form's words, for walk.py")
    parser.add_argument("kinds", nargs="*")
    args = parser.parse_args()
    if args.wrong_tree:
        return wrong_tree(args.wrong_tree)
    if args.shaders:
        args.work = args.work / args.shaders.name
    args.work.mkdir(parents=True, exist_ok=True)
    user = with_shaders(args.user, args.shaders, args.work) if args.shaders else args.user
    failed, kinds, stack = 0, collections.Counter(), user.name
    places = [str(p).replace("\\", "/") for p in (args.game, user, args.work, args.dxc)]
    for kind in args.kinds or ["facts", "words", "source", "effects", "order"]:
        theirs, ours = args.work / f"{stack}-{kind}.rust", args.work / f"{stack}-{kind}.blood"
        if kind == "facts":
            what = "wgsl" if args.texts else "facts"
            if not theirs.exists() or args.texts and not Path(f"{theirs}.wgsl").exists():
                subprocess.run([args.rust, what, *places, theirs], check=True)
            ours.write_bytes(b"")
            subprocess.run([args.blood, what, *places, ours], check=True, timeout=3600)
            count, found = differences(f"{stack} {kind}", ours, theirs)
        elif kind == "words":
            facts = args.work / f"{stack}-facts"
            run = subprocess.run([sys.executable, Path(__file__).with_name("walk.py"), f"{facts}.blood.spv", f"{facts}.rust.wgsl", "2"], text=True, capture_output=True, timeout=3600)
            print("\n".join(line[:260] for line in run.stdout.splitlines()[-9:]) + run.stderr)
            found = collections.Counter({f"words {what}": n for what, n in ast.literal_eval(run.stdout[run.stdout.rindex("{"):run.stdout.rindex("}") + 1]).items()})
            count = run.returncode
            print(f"{'FAIL' if count else 'PASS'} {stack} words: {found['words outputs']} outputs of {found['words stages']} different pairs of stages")
        elif kind == "effects":
            look = [places[0], str(with_look(user, args.game, args.work)).replace("\\", "/"), *places[2:]]
            subprocess.run([args.rust, "effects", *look, theirs], check=True)
            subprocess.run([args.blood, "effects", *look, ours], check=True, timeout=3600)
            count, found = differences(f"{stack} {kind}", ours, theirs)
        elif kind == "source":
            cases = args.work / "cases.bin"
            broken_texts(cases)
            subprocess.run([args.rust, "source", cases, theirs], check=True)
            subprocess.run([args.blood, "source", cases, ours], check=True, timeout=600)
            count, found = differences(f"made-up {kind}", ours, theirs)
        else:
            held = args.work / "shaders"
            shutil.rmtree(held, ignore_errors=True)
            told_lines = []
            for _ in range(3):
                subprocess.run([args.blood, "order", *places, ours], check=True, timeout=3600)
                lines = ours.read_text(encoding="utf-8").split("\n")
                told_lines.append((lines[0], next(line for line in lines if line.startswith("compiled "))))
                if len(told_lines) == 2:
                    victim = sorted(held.iterdir())[5]
                    data = bytearray(victim.read_bytes()); data[len(data) // 2] ^= 1; victim.write_bytes(data)
            texts, waiting = int(told_lines[0][0].split(" ")[0]), int(told_lines[0][0].split(" ")[2])
            files = len(list(held.iterdir()))
            right = told_lines[0][1].startswith(f"compiled {files}, from files 0, waiting now 0") and told_lines[1][0].endswith(f" {waiting - files} waiting") and told_lines[1][1].startswith(f"compiled 0, from files {files},") and told_lines[2][1].startswith(f"compiled 1, from files {files - 1},") and files <= waiting <= texts
            for line in told_lines:
                print("  " + "; ".join(line))
            print(f"{'PASS' if right else 'FAIL'} {stack} {kind}: {texts} texts, {waiting} different ones, {files} files, {waiting - files} that DXC refuses")
            count, found = 0 if right else 1, collections.Counter()
            if not told_lines[2][1].startswith("compiled 1,"):
                found["order damaged"] = 1
        failed += count > 0
        kinds += found
    if args.wrong:
        missed = 0
        for file, right, _, mark in WRONG:
            hits = sum(count for kind, count in kinds.items() if mark in kind)
            missed += not hits
            print(f"{'found ' if hits else 'MISSED'} {file}: {right!r}, {hits} lines of '{mark}'")
        sys.exit(1 if missed else 0)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
