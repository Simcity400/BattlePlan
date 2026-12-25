"""Compares unit M9 with the Rust app's own code: the models of the game, how they stand and move, who of a crowd is seen, the table around
the map, and the pictures they make on the card.

    python blood/apps/parity/M9/reference.py TREE OUT          builds the Rust side
    python blood/apps/parity/M9/compare.py --rust OUT/m9.exe --blood PROGRAM --game GAME --stacks STACKS --work WORK [--dump] KIND ..

KIND is WHAT:STACK, or WHAT=SOME:STACK for a part of it. WHAT is `models`, `poses` or `every`, both in one start (SOME is
PART/PARTS, or PART/PARTS/NAME for one entity), `recorded` (PART/PARTS too: what ours reads of the recording's own entities below a visual mod,
beside the Rust app's reading of the plain game), `crowds`, `pictures`, `glass` or `wall`
(SOME is the scenes, 3,15), `table` or `ways`. STACK is a user folder below --stacks; `spoilt`, `odd` and `tinted` are the plain game with a
visual mod that is made here, `few` with a mod of another kind. Both programs write lines, equal only letter for letter. A Rust answer stays until another program or other cases
are given. The cases of crowds and pictures are drawn from a share of the stack's models, kept as facts-STACK.txt. `--dump` keeps the pictures that differ and says how far."""
import argparse
import collections
import hashlib
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
import cases
import mods

FACTS = "0/24"


def run(program, arguments, env, what):
    start = [str(program.resolve())] if os.name == "nt" else ["wine", f"./{program}"]
    began = time.monotonic()
    done = subprocess.run([*start, *map(str, arguments)], env=env, capture_output=True, text=True, errors="replace", timeout=int(os.environ.get("M9_LIMIT", 3000)))
    for line in done.stderr.splitlines()[:20]:
        if "shader cache" not in line and "0x0" not in line:
            print(f"{what}: {program.name}: {line[:400]}")
    print(f"{what}: {program.name} took {time.monotonic() - began:.0f} s", flush=True)
    if done.returncode:
        print(f"{what}: {program.name} ended with {done.returncode}")
    return done.returncode


def groups(text):
    """The lines under the headings they stand below: a model, a scene's step, a run's step."""
    out, scene, key = collections.OrderedDict(), "", "head"
    for line in text.split("\n"):
        if line.startswith(("model ", "poses ")):
            key = " ".join(line.split(" ")[:2])
        elif line.startswith(("scene ", "run ")):
            scene = key = line
        elif line.startswith("step "):
            key = f"{scene} {' '.join(line.split(' ')[:2])}"
        elif line.startswith("said "):
            out.setdefault(f"{scene} said", []).append(line)
            continue
        out.setdefault(key, []).append(line)
    for own in out.values():
        told = sorted(line for line in own if line.startswith("Map shader "))
        own[:] = [line for line in own if not line.startswith("Map shader ")] + told
    return out


def without_bounds(left, right):
    """Wine's own hypot, which the Rust app calls for a model's bound, is off by one in the last place at times. There the two bounds are
    held to be equal when they are neighbours. Answers how many were."""
    near = 0
    for key, lines in left.items():
        others = right.get(key, [])
        for at, line in enumerate(lines):
            if at < len(others) and line != others[at] and line.startswith("model ") and " bound=" in line:
                (head, tail), (head_2, tail_2) = line.split(" bound="), others[at].split(" bound=")
                if head == head_2 and tail[8:] == tail_2[8:] and abs(int(tail[:8], 16) - int(tail_2[:8], 16)) == 1:
                    lines[at] = others[at]
                    near += 1
    return near


def floats(half):
    sign, exponent, rest = half >> 15, half >> 10 & 31, half & 1023
    value = rest * 2.0**-24 if exponent == 0 else (1 + rest / 1024) * 2.0 ** (exponent - 15) if exponent < 31 else float("inf")
    return -value if sign else value


def far(one, other):
    a, b = one.read_bytes(), other.read_bytes()
    if len(a) != len(b):
        return f"{len(a)} and {len(b)} bytes"
    texel = 4 if "cast" in one.name else 8
    places = [at for at in range(0, len(a), texel) if a[at:at + texel] != b[at:at + texel]]
    if not places:
        return "equal"
    shown = [f"texel {at // texel}: {a[at:at + texel].hex()} {b[at:at + texel].hex()}" for at in places[:: max(1, len(places) // 4)][:4]]
    values = (lambda own, at: [floats(x) for x in struct.unpack("<4H", own[at:at + 8])]) if texel == 8 else (lambda own, at: struct.unpack("<f", own[at:at + 4]))
    worst = max(abs(x - y) for at in places[:20000] for x, y in zip(values(a, at), values(b, at)))
    return f"{len(places)} of {len(a) // texel} texels, at most {worst}: " + "; ".join(shown)


def main():
    parser = argparse.ArgumentParser()
    for name in ("rust", "blood", "game", "stacks", "work"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--dump", action="store_true")
    parser.add_argument("kinds", nargs="+")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    own = args.work / "own"
    env = dict(os.environ, LOCALAPPDATA=str(own), APPDATA=str(own), BATTLEPLAN_CACHE=str(own / "cache"))
    rust_id = hashlib.sha256(args.rust.read_bytes()).hexdigest()[:12]
    print(f"Blood {hashlib.sha256(args.blood.read_bytes()).hexdigest()[:12]}, Rust {rust_id}")

    def answer(what, some, stack, user, more, side):
        """Runs one program for one kind and answers the file with its lines, or None."""
        name = f"{what}-{some.replace('/', '-of-').replace(',', '-')}-{stack}"
        out = args.work / (f"{name}-{hashlib.sha256('|'.join(str(one) for one in more).encode()).hexdigest()[:6]}-{rust_id}.rust" if side == "rust" else f"{name}.blood")
        if side == "rust" and out.is_file() and not args.dump:
            return out
        out.unlink(missing_ok=True)
        cache = args.work / f"cache-{side}"
        cache.mkdir(exist_ok=True)
        code = run(getattr(args, side), ["pictures" if what == "glass" else what, args.game.as_posix(), user.as_posix(), cache, out, *more], env, f"{what}:{stack}")
        return out if code == 0 and out.is_file() else None

    bad = lines = count = drew = 0
    for kind in args.kinds:
        what, stack = kind.split(":")
        what, _, some = what.partition("=")
        env.pop("M9_VISUAL", None)
        user = args.stacks / stack
        if stack in mods.MADE:
            user = mods.make(args.work, args.stacks, args.game, stack)
            if stack in mods.VISUAL:
                env["M9_VISUAL"] = "mod/look.mod"
        plain = dict(env)
        plain.pop("M9_VISUAL", None)
        if what in ("models", "poses", "every", "recorded"):
            first = second = (some or "0/1").split("/")
        else:
            made = {"ways": cases.ways, "table": cases.table}.get(what)
            if made is None:
                facts = args.work / f"facts-{stack}.txt"
                if not facts.is_file():
                    told = answer("models", FACTS, stack, user, FACTS.split("/"), "rust")
                    if told is None:
                        bad += 1
                        continue
                    facts.write_bytes(told.read_bytes())
                made = lambda: getattr(cases, what)(cases.told(facts), some.split(",") if some else ())
            data = made()
            case = args.work / f"{what}-{hashlib.sha256(data).hexdigest()[:8]}.cases"
            case.write_bytes(data)
            first = [case]
            if what in ("pictures", "glass", "wall"):
                first.append(args.work / f"{what}-{some.replace(',', '-')}-{stack}-{case.stem[-8:]}.given")
            second = list(first)
            if args.dump:
                for side, list_ in (("rust", first), ("blood", second)):
                    (args.work / f"dump-{side}").mkdir(exist_ok=True)
                    list_.append(args.work / f"dump-{side}")
        if what == "recorded":
            env, shown = plain, env
            files = [answer("models", some, "vanilla", args.stacks / "vanilla", first, "rust")]
            env = shown
            files.append(answer(what, some, stack, user, second, "blood"))
        else:
            files = [answer(what, some, stack, user, list_, side) for side, list_ in (("rust", first), ("blood", second))]
        if None in files:
            bad += 1
            print(f"{kind}: no answer")
            continue
        texts = [file.read_text(encoding="utf-8", errors="replace") for file in files]
        left, right = map(groups, texts)
        if what == "recorded":
            # The Rust app throws away what is said while it reads these.
            left.pop(" said", None)
        near = 0 if os.name == "nt" else without_bounds(left, right)
        wrong = [key for key in dict.fromkeys([*left, *right]) if left.get(key) != right.get(key)]
        for key in wrong[:40]:
            one, two = left.get(key, []), right.get(key, [])
            shown = [(a, b) for at in range(max(len(one), len(two))) if (a := one[at] if at < len(one) else "(nothing)") != (b := two[at] if at < len(two) else "(nothing)")]
            print(f"{kind}: {key} DIFFERS in {len(shown)} of {len(one)} lines")
            for a, b in shown[:3]:
                print(f"    Rust  {a[:700]}\n    Blood {b[:700]}")
        shots = [int(own) for own in re.findall(r"^shot \S+ \S+ (\d+)$", texts[0], re.M)]
        refused = any(text.startswith("refused") for text in texts)
        bad, count, lines, drew = bad + len(wrong) + refused, count + len(left), lines + texts[0].count("\n") + 1, drew + sum(own > 0 for own in shots)
        print(f"{kind}: {len(left)} groups, {texts[0].count(chr(10)) + 1:,} lines, {len(wrong)} differ" + (f"; {near} bounds off by one in the last place, as Wine's hypot is" if near else "") + (f"; {len(shots)} pictures, {sum(own > 0 for own in shots)} of them show something" if shots else "") + (f"; REFUSED {texts[0][:300]} / {texts[1][:300]}" if refused else ""), flush=True)
        if args.dump and shots:
            for file in sorted((args.work / "dump-rust").glob("*.raw"), key=lambda file: file.stat().st_mtime_ns):
                other = args.work / "dump-blood" / file.name
                line = far(file, other) if other.is_file() else "missing"
                if line != "equal":
                    print(f"  {file.stem}: {line}")
    print(f"M9: {count:,} groups with {lines:,} lines compared, {bad} differ")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
