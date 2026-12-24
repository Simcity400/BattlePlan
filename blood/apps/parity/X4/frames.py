"""Frames that the Rust viewer drew, drawn again with our shaders: every pipeline of the game's own shaders in a captured frame gets
our SPIR-V in the place of the viewer's shader text, and every picture on the way must stay the same.

    python frames.py --x4 PROGRAM --z5 PROGRAM --dxc LIBRARY --game GAME --user USER --work FOLDER [--texts FOLDER] CAPTURE..

CAPTURE holds scene.json and its files (the capturing viewer writes it). --texts names the Rust side's `wgsl` output: a pass whose
text stands there tells by it which defines it was made with. The others are told by what they bind; where two are left, both are
drawn and one has to be right."""
import argparse, collections, hashlib, json, os, re, subprocess, sys
from pathlib import Path

CHOICES = {"pdxmesh": ["", "PDX_MESH_UV1"], "downsample_luminance": ["", "LUMINANCE_SAMPLE_ALPHA"], "restorescene": ["", "HDR COLOR_LUT"]}


def asks(folder):
    """One line for each pipeline of a shader file, and each choice of defines it may have."""
    scene = json.loads((folder / "scene.json").read_text())
    for at, pipe in enumerate(scene["pipelines"]):
        effect, _, technique = pipe["label"].rpartition(":")
        slots = {slot["binding"]: slot for slot in pipe["layout"][0]}
        if not effect.startswith("gfx/") or slots.get(28, {}).get("kind") == "read-only-storage":
            continue
        rows = sum(1 << b for b, slot in slots.items() if b < 28 and slot["kind"] == "read-only-storage")
        streams = [f"{b['stride']}:" + ",".join(f"{a['format']}@{a['offset']}@{a['location']}" for a in b["attributes"]) for b in pipe["buffers"]]
        by_rows = 29 in slots
        if by_rows:
            streams.append("4:sint16x2@0@1")
        located = {a["location"] for b in pipe["buffers"] for a in b["attributes"]} | ({1} if by_rows else set())
        tint = max(located) if technique == "mapname" else ""
        stem = Path(effect).stem
        for choice, defines in enumerate(CHOICES.get(stem, [""])):
            yield at, choice, f"{folder.name}-{at}-{choice}|{effect}|{technique}|{defines}|{rows}|{';'.join(streams)}|{int(by_rows)}|{tint}", pipe, located - ({tint} if tint != "" else set())


def fits(told, pipe, located):
    """Whether the words bind what the captured pipeline binds."""
    blocks, textures, samplers, inputs = told.split("|")
    bound = [{slot["binding"] for slot in group} for group in pipe["layout"]]
    mine = {int(b.split(":")[0]) for b in blocks.split(" ") if ":" in b}
    return mine == {b for b in bound[0] if b < 28} and {int(x) for x in textures.split()} == bound[1] and {int(x) for x in samplers.split()} == bound[2] and {int(x) for x in inputs.split()} == located


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("x4", "z5", "dxc", "game", "user", "work"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--texts", type=Path)
    parser.add_argument("captures", nargs="+", type=Path)
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "WGPU_BACKEND": os.environ.get("WGPU_BACKEND", "vulkan")}
    rows = [(folder, *row) for folder in args.captures for row in asks(folder)]
    (args.work / "asks.txt").write_text("\n".join(row[3] for row in rows) + "\n", newline="\n")
    words = args.work / "words"
    subprocess.run([args.x4, "passes", args.game, args.user, args.work, args.dxc, words, args.work / "asks.txt"], check=True)
    texts = {}
    if args.texts:
        for path in args.texts.glob("*.vs"):
            texts.setdefault(hashlib.sha256(path.read_bytes()).hexdigest(), path)
    bad, techniques, drawn = 0, set(), collections.Counter()
    for folder in args.captures:
        kept, left = collections.defaultdict(list), []
        for own, at, choice, line, pipe, located in rows:
            if own != folder:
                continue
            name = line.split("|")[0]
            if fits((words / f"{name}.txt").read_text(), pipe, located):
                kept[at].append((name, pipe["label"], (words / f"{name}.vs.spv").read_bytes() + (words / f"{name}.ps.spv").read_bytes()))
            else:
                left.append(at)
        for at in set(left) - set(kept):
            print(f"FAIL {folder.name}: no choice of defines binds what pipeline {at} binds")
            bad += 1
        picks, fine = {at: 0 for at in kept}, False
        # The step that begins the measuring of light looks at the alpha as well, and it is the first of its kind in a frame.
        first = next((at for at in sorted(kept) if kept[at][0][1].endswith(":LuminanceDownsample") and len(kept[at]) > 1), None)
        if first is not None:
            picks[first] = 1
        while True:
            lines = []
            for at, found in sorted(kept.items()):
                name, label, _ = found[picks[at]]
                lines.append(f"{at} {words / name}.vs.spv {words / name}.ps.spv")
                techniques.add(label)
            (args.work / f"{folder.name}.list").write_text("\n".join(str(line).replace("\\", "/") for line in lines) + "\n", newline="\n")
            run = subprocess.run([args.z5, "given", folder, args.work / f"{folder.name}.list"], env=env, text=True, capture_output=True, timeout=900)
            print(f"{folder.name}:\n" + run.stdout + run.stderr, end="", flush=True)
            fine = run.returncode == 0
            # A pipeline that differs by itself was made with the other defines, if there are any.
            other = {int(at) for at in re.findall(r"^FAIL only .* \((\d+)\):", run.stdout, re.M)}
            other = {at for at in other if picks[at] + 1 < len(kept[at])}
            if fine or not other:
                break
            for at in other:
                picks[at] += 1
            print(f"{folder.name}: again with other defines for pipelines {sorted(other)}")
        drawn["frames"] += 1
        drawn["pipelines"] += len(kept)
        bad += not fine
    print(f"{'PASS' if not bad else 'FAIL'}: {drawn['frames']} frames, {drawn['pipelines']} pipelines, {len(techniques)} techniques; {bad} frames or pipelines differ")
    sys.exit(1 if bad else 0)


main()
