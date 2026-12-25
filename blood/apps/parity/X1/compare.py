"""X1's comparison: what pkg/wgpu makes of a card against what the wgpu crate and the app's own rules make of it.

    python compare.py --program X1 --oracle X1-ORACLE --out DIR [--card NAME/BACKEND ...] [--quick]
        [--z5 Z5 --reference DIR --game DIR --compiler DXC]

Each --card is a part of the adapter's name and vulkan, dx12 or gl; without one the card the app itself would take. Both
programs run there with the same environment. --quick leaves out the runs with freed memory overwritten and guarded.
The cases come from cases.py, which knows nothing of either side. With --z5 the frames that the capturing viewer wrote
(--reference as for Z5's run.py) are drawn as well: by the oracle, by z5 from the same inputs, and by z5 from SPIR-V of its
own, which the driver gets as it is and once more translated by the library. All must be equal on every card, and on the one of the capture they are the unmodified viewer's file.

`memory` is asked of the oracle without wgpu's check of indirect draws, which has a buffer of its own: ours goes without it,
except with DirectX 12. For the store of pipelines ours runs under the oracle's name, because AMD's driver finds nothing in
the store of a program that is called otherwise. The Great Wall is a model, which `direct` does not draw.

The program runs on wgpu-native, or on bgpu: on what lies in blood/pkg/wgpu/lib, which is laid beside it first (`WGPU=bgpu python
tools/blood.py libs` lays bgpu there). It is the same program, tells which it is, and both are asked the same. What bgpu, a port of
wgpu 31, may answer in other words than wgpu 30 stands in WORDS_OF_31, and what it holds more in memory_of_31; a released object ends a
program on wgpu-native and is refused as a value by bgpu.
"""
import argparse
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
PACKAGE = HERE.parents[2] / "pkg" / "wgpu"
BGPU = HERE.parents[2] / "vendor" / "bgpu" / "pkg" / "bgpu-c"
sys.path.append(str(HERE.parent / "Z5"))
import run as z5_run

KINDS = ["buffer", "texture", "texture view", "sampler", "shader module", "bind group layout", "pipeline layout", "bind group", "compute pipeline"]
SCENES = {"europe": "3150,420,1200,0,-60", "siberia": "3900,420,1330,0,-60", "slant": "2600,420,1400,90,-32,0,24", "wall": "4560,401,1120,0,-60"}
UNREAD = {"view-layers", "view-small-layers", "storage-read-only-r32float", "storage-read-write-r32uint", "storage-read-write-rgba8unorm"}
FAILED = []
ON_BGPU = False
STAGES_OF_31 = re.compile(r"ShaderStages \{ features_webgpu: ShaderStagesWebGPU\((\w+)\), features_wgpu: ShaderStagesWGPU\(0x0\) \}")
WORDS_OF_31 = {
    "group-without-its-place": lambda line: line.replace("Error matching ShaderStages(COMPUTE) shader", "Error matching shader"),
    "seen-by-another-stage": str,
    "pipeline-no-entry": lambda line: line.replace("`nobody` for stage `Vertex`", "'nobody'"),
    "broken-shader": lambda line: "" if line == "Shader '' parsing error. Concrete error is available via `get_compilation_info`" else line,
    "too-many-uniforms": str,
    "too-many-storage-textures": str,
    "limit-storage-900": str,
    "limit-moving-uniforms-900": str,
}
HOME = Path(tempfile.gettempdir()) / "x1-home"


def say(passed, what):
    print(f"{'PASS' if passed else 'FAIL'} {what}", flush=True)
    if not passed:
        FAILED.append(what)


def run(program, *words, ends=False, **more):
    homes = {name: str(HOME) for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
    done = subprocess.run([str(program), *map(str, words)], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=1200, env={**os.environ, **homes, **more})
    if not ends and (done.returncode not in (0, 1) or done.stderr.strip()):
        print(f"  {program.stem} {' '.join(map(str, words))}: exit {done.returncode} {done.stderr.strip()[:600]}")
    return done


def reason(told):
    """A refusal without the name of the function that said it, which is C's here and Rust's there."""
    return [line.strip() for line in json.loads(told).splitlines() if line.strip() and not line.strip().startswith("In ")]


def answers(folder):
    """Each case's outcome: its bytes, or why there are none."""
    data, start, found = (folder / "answers.bin").read_bytes(), 0, {}
    for line in (folder / "answers.txt").read_text(encoding="utf-8").splitlines():
        name, how, rest = line.split(" ", 2)
        if how == "drew":
            found[name] = data[start:start + int(rest)]
            start += int(rest)
        else:
            found[name] = reason(rest)
    assert start == len(data)
    return found


def our_answers(folder):
    """What ours answered. Eight refusals of bgpu are worded by wgpu 31, and are turned into the words of 30 here: only these jobs, and
    only these words."""
    found = answers(folder)
    if ON_BGPU:
        for name, reworded in WORDS_OF_31.items():
            if isinstance(found.get(name), list):
                found[name] = [line for line in (reworded(STAGES_OF_31.sub(r"ShaderStages(\1)", line)) for line in found[name]) if line]
    return found


def memory_of_31(told, mine, is_one_kind):
    """What bgpu may hold beside wgpu 30's `told`. wgpu 31 keeps what it says of a texture from outside in a buffer of 256 bytes with
    Vulkan, wgpu 30 in one of 208. A piece is told with the gap behind it, which ends where the card wants the next one to begin, so the
    whole changes by those 48 bytes or by nothing, and single pieces differ by less than 256. What is soon given back has blocks of its own
    in wgpu 31, the first of 4 MiB: one more where the card's and the computer's memory are one kind, as with a software driver
    (`is_one_kind`), and none where wgpu 30 had one for the computer's kind as well. Answers `mine` if that is all."""
    def read(text):
        first, second = text.splitlines()[:2]
        held, _, most = first.removeprefix("memory ").split()
        return int(held), int(most), sorted((name, int(size)) for name, _, size in (piece.rpartition(" ") for piece in second.removeprefix("pieces ").split(", ")))
    (held, most, pieces), (ours, our_most, our_pieces) = read(told), read(mine)
    alike = [name for name, _ in pieces] == [name for name, _ in our_pieces] and all(abs(a - b) < 256 for (_, a), (_, b) in zip(pieces, our_pieces))
    return mine if abs(ours - held) in (0, 48) and our_most - most == (4 << 20 if is_one_kind else 0) and alike else told


def asked_of_rust(ask, env, folder):
    """The oracle's answers. On Linux it is a Windows program there, and wgpu allows a larger buffer on Windows: the right number for
    that one refusal is in the words of the native oracle."""
    found = answers(folder)
    if os.name != "nt":
        most = next(line.split()[2] for line in run(ask.oracle, "card", **env).stdout.splitlines() if line.startswith("limits "))
        found["limit-buffer"] = [re.sub(r"\(\d+\)", f"({most})", line) for line in found["limit-buffer"]]
    return found


def compare_cases(theirs, ours, where):
    names, bytes_compared, refusals, parted = list(theirs), 0, 0, []
    for name in names:
        mine, its = ours.get(name), theirs[name]
        if isinstance(its, bytes):
            bytes_compared += len(its)
        else:
            refusals += 1
        if mine == its:
            continue
        if isinstance(mine, bytes) and isinstance(its, bytes):
            places = [at for at in range(min(len(mine), len(its))) if mine[at] != its[at]]
            parted.append(f"{name}: {len(places)} of {len(its)} bytes, first at {places[0] if places else 'the end'}")
        else:
            parted.append(f"{name}: ours {mine if not isinstance(mine, bytes) else 'drew'}, theirs {its if not isinstance(its, bytes) else 'drew'}")
    for line in parted[:40]:
        print(f"  {line}")
    say(not parted and names == list(ours) and bytes_compared > 0, f"{where}: {len(parted)} of {len(names)} cases differ ({bytes_compared} bytes and {refusals} refusals compared)")


def same_lines(where, theirs, ours, keep=lambda line: True):
    its, mine = ([line for line in told.splitlines() if keep(line)] for told in (theirs.stdout, ours.stdout))
    for a, b in zip(its, mine):
        if a != b:
            print(f"  theirs {a}\n  ours   {b}")
    say(bool(its) and its == mine, f"{where}: {len(its)} lines")
    return its


def checks(where, done, wanted=0):
    print(done.stdout, end="")
    lines = done.stdout.splitlines()
    say(done.returncode == wanted and any(line.startswith("PASS") for line in lines) and not any(line.startswith("FAIL") for line in lines) and "blood trap" not in done.stderr, f"{where}: exit {done.returncode}")


def on_card(ask, card, plans):
    name, _, backend = card.partition("/")
    env = {key: value for key, value in (("WGPU_ADAPTER_NAME", name), ("WGPU_BACKEND", backend)) if value}
    where, out = card or "the app's own choice", ask.out / (card.replace("/", "-").replace(" ", "-") or "own")
    for side, program in (("theirs", ask.oracle), ("ours", ask.program)):
        (out / side).mkdir(parents=True, exist_ok=True)
        done = run(program, "cases", plans, out / side, **env)
        print(done.stdout, end="")
        say(done.returncode == 0 and "FAIL" not in done.stdout, f"{where}: {side} ran every case and left nothing on the card")
    theirs = asked_of_rust(ask, env, out / "theirs")
    compare_cases(theirs, our_answers(out / "ours"), where)
    finished(ask, where, env, out, plans)
    told, translated = run(ask.program, "card", **env), "finished shaders are translated by the graphics library"
    say((translated in told.stdout) == ("dx12" in card), f"{where}: whether the driver takes finished shaders is said")
    told.stdout = "".join(line for line in told.stdout.splitlines(True) if translated not in line)
    for line in same_lines(f"{where}: the card's own words", run(ask.oracle, "card", **env), told):
        print(f"  {line}")
    its = run(ask.oracle, "memory", **env, **({} if "dx12" in card else {"WGPU_VALIDATION_INDIRECT_CALL": "0"}))
    mine = run(ask.program, "memory", **env)
    if ON_BGPU and "dx12" not in card:
        its.stdout = memory_of_31(its.stdout, mine.stdout, "llvmpipe" in card)
    print("  " + "\n  ".join(same_lines(f"{where}: memory", its, mine)))
    named = out / "named" / ask.oracle.name
    named.parent.mkdir(exist_ok=True)
    for file in (ask.program, *ask.program.parent.glob("*wgpu_native.[ds]*")):
        shutil.copy2(file, named if file == ask.program else named.parent / file.name)
    its, mine = run(ask.oracle, "cache", plans, out / "theirs" / "cache.bin", **env), run(named, "cache", plans, out / "ours" / "cache.bin", **env)
    print("  " + "\n  ".join(same_lines(f"{where}: the store of pipelines", its, mine)))
    if "cache none" not in its.stdout:
        told = run(named, "kept", plans, out / "theirs" / "cache.bin", **env).stdout.split()
        size, (new, filled) = (out / "theirs" / "cache.bin").stat().st_size, (line.split()[-1] for line in its.stdout.splitlines()[:2])
        if new == filled:
            print(f"  NOTE this driver keeps nothing in its store but {new} bytes about itself")
        say((size > 1000 or new == filled) and told[1:2] + told[4:5] + told[-1:] == [str(size), f"{size},", str(size)], f"{where}: the {size} bytes that Rust saved are taken again and hold our pipelines: {' '.join(told)}")
    checks(f"{where}: damaged stores of pipelines", run(ask.program, "damaged", plans, **env))
    window = run(ask.program, "window", **env)
    if "NOTE" not in window.stdout:
        seen_in_window(ask, where, env)
        if os.name == "nt":
            same_lines(f"{where}: what a window offers", run(ask.oracle, "window", **env), window, lambda line: line.startswith(("name", "window")))
            told_of_a_window(ask, where, env)
            if "dx12" in card and "AMD" in run(ask.program, "card", **{**env, "WGPU_ADAPTER_NAME": "Nobody's Card"}).stdout:
                checks(f"{where}: AMD's driver", run(ask.program, "stays", **env))
        checks(f"{where}: pictures in a window", window)
        checks(f"{where}: a card lost while its window is resized or its picture is out", run(ask.program, "lost", **env))
        checks(f"{where}: another order than opened, with a picture out", run(ask.program, "orders", **env))
        hands(ask, where, env, out, plans, theirs)
        if os.name == "nt":
            waiting(ask, where, env)
    checks(f"{where}: work that is still running", run(ask.program, "wait", **env))
    checks(f"{where}: words that name nothing", run(ask.program, "asks", **env))
    if ask.z5:
        pictures(ask, where, env, out)
    if not ask.quick:
        for memory in ("BLOOD_RT_SCRUB", "BLOOD_RT_GUARD"):
            (out / memory).mkdir(exist_ok=True)
            done = run(ask.program, "cases", plans, out / memory, **env, **{memory: "1"})
            say(done.returncode == 0, f"{where} with {memory}: exit {done.returncode}")
            compare_cases(theirs, our_answers(out / memory), f"{where} with {memory}")
            for mode in ("asks", "window", "wait"):
                done = run(ask.program, mode, **env, **{memory: "1"})
                say(done.returncode == 0 or "NOTE" in done.stdout, f"{where}, {mode} with {memory}: exit {done.returncode}")


NOTHING_SEEN = "seen 000000, half a second later 000000, and then 000000"


def seen(program, env):
    """What a window shows. Once in some 200 times Windows gave a black picture of a window from its beginning to its end, so a side that
    reads nothing but black is asked again, twice at most, and it is said."""
    for _ in range(3):
        done = run(program, "seen", **env)
        if NOTHING_SEEN not in done.stdout:
            break
        print(f"  NOTE Windows showed nothing of the window of {program.stem}")
    return done


def seen_in_window(ask, where, env):
    """What is to be seen of a picture that was shown, of twenty that failed and of one more. Rust is asked first: where even it sees
    nothing, as while the screen is locked, nothing is known, and ours is judged only by what it does see."""
    theirs = seen(ask.oracle, env) if os.name == "nt" else None
    shown = seen(ask.program, env)
    blind = theirs is not None and NOTHING_SEEN in theirs.stdout
    if blind and NOTHING_SEEN in shown.stdout:
        print(f"NOTE {where}: Windows shows nothing of a window here, of the Rust program's neither, so what is to be seen in one is not compared")
        return
    if theirs is not None and not blind:
        same_lines(f"{where}: what is to be seen in a window", theirs, shown, lambda line: line.startswith("seen"))
    checks(f"{where}: frames that failed are not to be seen", shown)


def hands(ask, where, env, out, plans, theirs):
    """The jobs by two tasks at once. One does all of them, the other half, and closes its hand on the card before the first is through."""
    for order in ("older-first", "newer-first"):
        for part in ("all", "half"):
            (out / "hands" / order / part).mkdir(parents=True, exist_ok=True)
    checks(f"{where}: two tasks on one card", run(ask.program, "hands", plans, out / "hands", **env))
    for order in ("older-first", "newer-first"):
        for part, names in (("all", list(theirs)), ("half", list(theirs)[:len(theirs) // 2])):
            compare_cases({name: theirs[name] for name in names}, our_answers(out / "hands" / order / part), f"{where}: beside another task, {part} of the jobs, {order}")


def told_of_a_window(ask, where, env):
    """The words for the user about a window that is gone."""
    its, mine = (run(program, "broken", **env).stdout.strip() for program in (ask.oracle, ask.program))
    say(its == mine and "Caused by" in mine, f"{where}: what is said of a window that is gone: {mine}" + ("" if mine == its else f"\n  theirs {its}"))


def finished(ask, where, env, out, plans):
    """The jobs that the oracle drew, with its shaders as finished SPIR-V: once as the driver's own matter, once translated again.
    Vulkan's vertex shaders have to say how large a point is, and Direct3D knows no such thing: `points` or `plain`.
    A job that the library refuses stays out, because nobody looks at a finished shader before the driver does. Five shaders the
    library's translator writes and cannot read again (UNREAD): it says so, and only those five may be missing."""
    folder, sheet, theirs = out / "spirv", json.loads(plans.read_text(encoding="utf-8")), answers(out / "theirs")
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir()
    cases = [case for case in sheet["cases"] if isinstance(theirs[case["name"]], bytes)]
    used = {at for case in cases for at in case["modules"]}
    shaders = [code if at in used else "@compute @workgroup_size(1) fn work() {}" for at, code in enumerate(sheet["shaders"])]
    (out / "drawn.json").write_text(json.dumps({**sheet, "cases": cases, "shaders": shaders}), encoding="utf-8", newline="\n")
    made = run(ask.oracle, "spirv", out / "drawn.json", folder, "plain" if "dx12" in where else "points")
    say(made.returncode == 0 and len(list(folder.glob("*.spv"))) == len(shaders), f"{where}: {len(used)} shaders are finished")
    drawn = {name: data for name, data in theirs.items() if isinstance(data, bytes)}
    for way, note in (("1", "the library translates the shaders" if "dx12" in where else "the driver gets the shaders as they are"), ("0", "the library translates the shaders")):
        side = out / f"finished-{way}"
        side.mkdir(exist_ok=True)
        done = run(ask.program, "cases", out / "drawn.json", side, folder, **env, OWN_SPIRV=way)
        say(done.returncode == 0 and note in done.stdout, f"{where}: finished shaders with OWN_SPIRV={way}: {done.stdout.strip()}")
        mine, before = answers(side), drawn
        if "translates" in note:
            unread = {name for name in mine if any("Shader validation error" in line for line in mine[name] if isinstance(line, str))}
            say(unread == UNREAD, f"{where} with OWN_SPIRV={way}: the translator cannot read {len(unread)} shaders of its own")
            before, mine = ({name: data for name, data in side.items() if name not in UNREAD} for side in (drawn, mine))
        compare_cases(before, mine, f"{where} with OWN_SPIRV={way}")


def waiting(ask, where, env):
    """Two pictures more may wait, so the driver holds two more, each of 3840 by 2160 texels. It sometimes holds a picture more than it
    needs, so the least of three measurements counts, and other things of its own come and go beside them: whole pictures are counted."""
    seen = {latency: [z5_run.held_on_card(ask.program, "waiting", latency, **env) for _ in range(3)] for latency in ("1", "3")}
    few, many = (min(held for held, _ in seen[latency]) for latency in ("1", "3"))
    say(all(code == 0 for ran in seen.values() for _, code in ran) and round((many - few) / (3840 * 2160 * 4)) >= 2, f"{where}: with one picture waiting at most it holds {few} bytes, with three {many}")


def pictures(ask, where, env, out):
    for scene, camera in SCENES.items():
        inputs, found = ask.reference / "capture" / f"{scene}-inputs", {}
        direct = ("direct", inputs, "OUT", ask.game, camera, ask.compiler)
        for side, program, words, way in (("theirs", ask.oracle, ("frame", inputs, "OUT"), "1"), ("ours", ask.z5, ("captured", inputs, "OUT"), "1"),
                                          ("direct", ask.z5, direct, "1"), ("translated", ask.z5, direct, "0")):
            if scene == "wall" and words is direct:
                continue
            folder = out / side / scene
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
            run(program, *(folder if word == "OUT" else word for word in words), **env, OWN_SPIRV=way)
            found[side] = {path.name: path.read_bytes() for path in folder.glob("*.bin")}
        for side in found:
            if side == "theirs":
                continue
            apart = {name: sum(a != b for a, b in zip(data, found[side][name])) if len(found[side].get(name, b"")) == len(data) else "all, there is no such picture" for name, data in found["theirs"].items()}
            say(len(found["theirs"]) == 2 and found[side] == found["theirs"], f"{where}: {scene} {side}: bytes that differ {apart} of {[len(data) for data in found['theirs'].values()]}")
        viewer = (ask.reference / "first" / f"{scene}.rgba16f").read_bytes()
        same = found["theirs"].get("rgba16float.bin") == viewer
        if "RTX 5090" in where and "dx12" not in where:
            say(same, f"{where}: {scene}: the oracle's scene is the unmodified viewer's file")
        else:
            print(f"  {scene} on this card is {'the same as' if same else 'not the same as'} on the capture's")


def choice(ask, plans):
    """The rules by which the app takes a card, on made cards and on this computer's own, also where Vulkan has no driver: a window can
    then not be made for it at all, and the app goes on to Direct3D 12."""
    nowhere = {"VK_DRIVER_FILES": str(ask.out / "no-driver.json")}
    for mode in ("card", "window") if os.name == "nt" else ("card",):
        for more in ({}, {"WGPU_ADAPTER_NAME": "AMD Radeon"}, {"WGPU_ADAPTER_NAME": "Nobody's Card"}, {"WGPU_BACKEND": "vulkan"}, {"WGPU_BACKEND": "dx12,vulkan", "WGPU_POWER_PREF": "low"}):
            told = run(ask.program, mode, **nowhere, **more)
            told.stdout = "".join(line for line in told.stdout.splitlines(True) if not line.startswith(("PASS", "lacks finished shaders")))
            its = run(ask.oracle, mode, **nowhere, **more)
            same_lines(f"the {mode} without a driver for Vulkan, {more}", its, told)
            say(told.returncode in (0, 1) and "trap" not in told.stderr, f"the {mode} without a driver for Vulkan, {more}: exit {told.returncode}")
    same_lines("which card is taken", run(ask.oracle, "choose", plans), run(ask.program, "choose", plans))
    for env in ({}, {"WGPU_ADAPTER_NAME": " "}, {"WGPU_ADAPTER_NAME": "Nobody's Card"}, {"WGPU_POWER_PREF": "LOW"}, {"WGPU_POWER_PREF": "none"}, {"WGPU_POWER_PREF": "most"},
                {"WGPU_BACKEND": "D3D12, vk"}, {"WGPU_BACKEND": "metal"}, {"WGPU_BACKEND": "nothing"}, {"WGPU_BACKEND": "gl"}):
        same_lines(f"the card taken with {env}", run(ask.oracle, "card", **env), run(ask.program, "card", **env))


def main():
    parser = argparse.ArgumentParser()
    for name in ("program", "oracle", "out"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve(), required=True)
    for name in ("z5", "reference", "game", "compiler"):
        parser.add_argument(f"--{name}", type=lambda text: Path(text).resolve())
    parser.add_argument("--card", action="append")
    parser.add_argument("--quick", action="store_true")
    ask = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    global HOME, ON_BGPU
    HOME = ask.out / "home"
    HOME.mkdir(parents=True, exist_ok=True)
    for library in (PACKAGE / "lib").glob("*wgpu_native.*"):
        if library.suffix in (".dll", ".so"):
            for program in (ask.program, ask.z5) if ask.z5 else (ask.program,):
                (program.parent / library.name).unlink(missing_ok=True)
                shutil.copy2(library, program.parent)
    ON_BGPU = "bgpu" in run(ask.program, "library", ends=True).stdout
    print(f"The program runs on {'bgpu' if ON_BGPU else 'wgpu-native'}.")
    for script, what in (([HERE.parent / "Z5" / "numbers.py", PACKAGE], "the word lists stand in the header's order"), ([HERE / "abi.py", PACKAGE], "every record lies as the header says"),
                         ([HERE / "abi.py", PACKAGE, BGPU], "bgpu has every function that is called, as the header says")):
        say(subprocess.run([sys.executable, *map(str, script)]).returncode == 0, what)
    plans = ask.out / "plans.json"
    subprocess.run([sys.executable, str(HERE / "cases.py"), str(plans)], check=True)
    choice(ask, plans)
    checks("what a block of every format takes", run(ask.program, "formats", plans))
    for kind in KINDS:
        done = run(ask.program, "stale", kind, ends=True)
        if ON_BGPU:
            say(done.returncode == 2 and "is invalid" in done.stderr and "trap" not in done.stderr, f"a released {kind} is refused: {' '.join(done.stderr.split())[:200]}")
        else:
            say(done.returncode not in (0, 1, 2) and f"a {kind} was used after its release" in done.stderr, f"a released {kind} ends the program and is named")
    for card in ask.card or [""]:
        on_card(ask, card, plans)
    print(f"{len(FAILED)} FAILED: {'; '.join(FAILED)}" if FAILED else "ALL PASS")
    return bool(FAILED)


if __name__ == "__main__":
    sys.exit(main())
