"""Z5's comparison: runs every mode of the z5 program and checks its answers against the Rust viewer's own files.

    python run.py --program Z5 --reference DIR --game DIR --compiler DXC --out DIR [--quick] [--blood BLOOD]

DIR of --reference holds `capture/SCENE-inputs`, `capture/shaders` and `first/SCENE.{png,rgba16f}`, which the unmodified
viewer and its capturing copy wrote for the scenes below. DXC is the pinned dxcompiler library. --quick leaves out the
runs with freed memory overwritten and with guarded memory. WGPU_ADAPTER_NAME picks the card; the references hold for one.
--blood names the compiler, which then must refuse this program once its record has lost C's layout.
"""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import zlib

PACKAGE = Path(__file__).resolve().parents[3] / "pkg" / "wgpu"
# Each scene's free camera: x, y, z, yaw, pitch[, roll, lens], angles in degrees. The wall is a model, which `direct` does not draw.
SCENES = {"europe": "3150,420,1200,0,-60", "siberia": "3900,420,1330,0,-60", "slant": "2600,420,1400,90,-32,0,24", "wall": "4560,401,1120,0,-60"}
# What a program may hold of the card that draws next to nothing: up to 96 MiB were seen, most of them the driver's own on
# DX12. The library's usual first blocks alone would add 184, and frames that leave behind what they wrote 200.
MOST_HELD = 128 * 2 ** 20
FAILED = []


def say(passed, what):
    print(f"{'PASS' if passed else 'FAIL'} {what}", flush=True)
    if not passed:
        FAILED.append(what)


def texels(path):
    """The raw RGBA of an 8-bit RGBA PNG."""
    data, at, packed = path.read_bytes(), 8, b""
    while at < len(data):
        size, kind = struct.unpack_from(">I4s", data, at)
        if kind == b"IHDR":
            wide, high, *form = struct.unpack_from(">IIBBBBB", data, at + 8)
            assert form == [8, 6, 0, 0, 0], f"{path} is not a plain RGBA PNG"
        if kind == b"IDAT":
            packed += data[at + 8:at + 8 + size]
        at += 12 + size
    raw, row, above, out = zlib.decompress(packed), wide * 4, bytearray(wide * 4), bytearray()
    for y in range(high):
        start = y * (row + 1)
        how, line = raw[start], bytearray(raw[start + 1:start + 1 + row])
        for i in range(row):
            a, b, c = line[i - 4] if i >= 4 else 0, above[i], above[i - 4] if i >= 4 else 0
            if how == 1:
                line[i] = (line[i] + a) & 255
            elif how == 2:
                line[i] = (line[i] + b) & 255
            elif how == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif how == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        out += line
        above = line
    return bytes(out)


def held_on_card(program):
    """The bytes of the card's memory, its own and what it borrows, that Windows counts for `z5 hold`."""
    with subprocess.Popen([str(program), "hold"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as holding:
        while (line := holding.stdout.readline()) and line != "holding\n":
            pass
        ask = f"(Get-Counter '\\GPU Process Memory(pid_{holding.pid}_*)\\Dedicated Usage','\\GPU Process Memory(pid_{holding.pid}_*)\\Shared Usage').CounterSamples.CookedValue"
        held = sum(map(int, subprocess.run(["powershell", "-NoProfile", "-Command", ask], capture_output=True, text=True, check=True).stdout.split()))
        holding.communicate()
        return held, holding.returncode


def refuses_loose_records(blood, out):
    """Whether the compiler refuses to send a record whose fields may lie in another order than written, and only for that."""
    copy = out / "loose"
    shutil.rmtree(copy, ignore_errors=True)
    tree = PACKAGE.parents[1]
    for part in ("pkg/wgpu", "pkg/shade", "apps/parity/Z5"):
        shutil.copytree(tree / part, copy / part)
    (copy / "workspace.blood").write_text('Workspace { members: ["pkg/*", "apps/parity/*"] }\n', encoding="utf-8")
    reach = copy / "apps/parity/Z5/reach.blood"
    text = reach.read_text(encoding="utf-8")
    assert text.count("@repr(C) @derive(wgpu.Record, Copy)") == 1
    reach.write_text(text.replace("@repr(C) @derive(wgpu.Record, Copy)", "@derive(Copy)"), encoding="utf-8", newline="\n")
    said = subprocess.run([str(blood), "--all-errors", "check"], cwd=copy, capture_output=True, text=True, encoding="utf-8", errors="replace")
    print(said.stdout + said.stderr, end="")
    return "no impl of the required trait for `z5.Mark`" in said.stdout + said.stderr and "error: 1 definition(s) refused" in said.stdout + said.stderr


def main():
    parser = argparse.ArgumentParser()
    for name in ("program", "reference", "game", "compiler", "out"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve(), required=True)
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--blood", type=lambda text: Path(text).resolve())
    ask = parser.parse_args()
    # wgpu draws boxes around a shader's mistake, which not every console can show.
    sys.stdout.reconfigure(encoding="utf-8")
    capture, first = ask.reference / "capture", ask.reference / "first"
    for library in (PACKAGE / "lib").glob("*wgpu_native.*"):
        if library.suffix in (".dll", ".so"):
            shutil.copy2(library, ask.program.parent)
    say(subprocess.run([sys.executable, str(Path(__file__).with_name("numbers.py")), str(PACKAGE)]).returncode == 0, "the word lists stand in the header's order")

    if ask.blood:
        say(refuses_loose_records(ask.blood, ask.out), "a record without C's layout cannot be sent")

    def run(want, mode, folder, *arguments, **more):
        out = ask.out / folder
        out.mkdir(parents=True, exist_ok=True)
        words = [str(out) if word == "OUT" else str(word) for word in arguments]
        done = subprocess.run([str(ask.program), mode, *words], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=300, env={**os.environ, **more})
        print(done.stdout + done.stderr, end="")
        named = " ".join([mode, folder, *(f"{key}={value}" for key, value in more.items())])
        # 1 is a comparison that found a difference. Anything else would be an error or a trap, which proves nothing.
        say(done.returncode == want and "blood trap" not in done.stderr, f"{named}: exit {done.returncode}, wanted {want}")
        return out

    def is_reference(out, scene, what):
        say((out / "rgba16float.bin").read_bytes() == (first / f"{scene}.rgba16f").read_bytes(), f"{what}: the raw scene is the unmodified viewer's file")
        say((out / "rgba8unorm.bin").read_bytes() == texels(first / f"{scene}.png"), f"{what}: the finished picture is the unmodified viewer's PNG")

    run(0, "known", "known", "OUT")
    run(0, "faults", "faults", "OUT")
    run(0, "ring", "ring")
    run(0, "reach", "reach")
    if os.name == "nt":
        held, code = held_on_card(ask.program)
        say(code == 0 and 0 < held <= MOST_HELD, f"hold: exit {code}, after 200 frames that failed it holds {held} bytes of the card, wanted at most {MOST_HELD}")
    run(0, "rules", "rules", ask.compiler)
    run(0, "shaders", "shaders", capture / "shaders", ask.game, ask.compiler)
    for scene in ("europe", "siberia", "slant"):
        inputs = capture / f"{scene}-inputs"
        is_reference(run(0, "captured", scene, inputs, "OUT"), scene, f"captured {scene}")
        run(1, "nudged", f"{scene}-nudged", inputs, "OUT")
        is_reference(run(0, "own", f"{scene}-own", inputs, "OUT", ask.game, SCENES[scene]), scene, f"own {scene}")
        is_reference(run(0, "direct", f"{scene}-direct", inputs, "OUT", ask.game, SCENES[scene], ask.compiler), scene, f"direct {scene}")
    wall = capture / "wall-inputs"
    is_reference(run(0, "captured", "wall", wall, "OUT"), "wall", "captured wall")
    without = run(1, "without", "wall-without", wall, "OUT", "native models")
    direct = run(1, "direct", "wall-direct", wall, "OUT", ask.game, SCENES["wall"], ask.compiler)
    say((direct / "rgba16float.bin").read_bytes() == (without / "rgba16float.bin").read_bytes(), "direct wall: only the wall itself is missing")
    if not ask.quick:
        for memory in ("BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
            run(0, "known", "memory", "OUT", **{memory: "1"})
            run(0, "faults", "memory", "OUT", **{memory: "1"})
            run(0, "ring", "memory", **{memory: "1"})
            run(0, "reach", "memory", **{memory: "1"})
            run(0, "rules", "memory", ask.compiler, **{memory: "1"})
            run(0, "captured", "memory", wall, "OUT", **{memory: "1"})
            run(0, "direct", "memory", capture / "slant-inputs", "OUT", ask.game, SCENES["slant"], ask.compiler, **{memory: "1"})
    print(f"{len(FAILED)} FAILED: {'; '.join(FAILED)}" if FAILED else "ALL PASS")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
