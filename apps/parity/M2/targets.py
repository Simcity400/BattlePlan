"""targets.py ANSWER
targets.py --run PROGRAM GAME USER RECORDING HOUR "X,Z,HEIGHT;.." FOLDER DXC WGPU [wrong]

Judges the pictures behind new targets of a map that stands (targets.blood, `parity_map_under_4 targets`): the first one has to be the picture before, texel for texel, and so has one that
jumps. With --run it draws them first, in FOLDER, which must not exist. With `wrong` the program plants the fault that the case was written for, and
the judge has to find it. DXC is the folder with dxcompiler.dll and dxil.dll, WGPU the graphics library.
"""
import os
import pathlib
import shutil
import struct
import subprocess
import sys


def draw(program, game, user, recording, hour, places, folder, compiler, library, *wrong):
    folder = pathlib.Path(folder).resolve()
    (folder / "env").mkdir(parents=True)
    for file in (pathlib.Path(compiler) / "dxcompiler.dll", pathlib.Path(compiler) / "dxil.dll", pathlib.Path(library)):
        shutil.copy(file, folder / file.name)
    shutil.copy(program, folder / "ours.exe")
    kept = str(folder / "env")
    command = [str(folder / "ours.exe"), "targets", game, user, str(folder / "cache"), str(folder / "answer.bin"), "dxcompiler.dll", recording, hour, places, *wrong]
    done = subprocess.run(command, cwd=folder, env=dict(os.environ, LOCALAPPDATA=kept, APPDATA=kept, BATTLEPLAN_CACHE=kept), stderr=subprocess.PIPE, timeout=600)
    if done.returncode:
        sys.exit(f"the program ended with {done.returncode}: {done.stderr.decode('utf-8', 'replace')[-1500:]}")
    return folder / "answer.bin"


def answers(path):
    data, at, out = pathlib.Path(path).read_bytes(), 0, {}
    while at < len(data):
        size = struct.unpack_from("<I", data, at)[0]
        name = data[at + 4:at + 4 + size].decode()
        at += 4 + size
        size = struct.unpack_from("<Q", data, at)[0]
        out[name] = data[at + 8:at + 8 + size]
        at += 8 + size
    return out


def main():
    words = sys.argv[1:]
    is_run = words[:1] == ["--run"]
    if len(words) not in ((10, 11) if is_run else (1,)):
        sys.exit(__doc__)
    told = answers(draw(*words[1:]) if is_run else words[0])
    if "targets" not in told:
        sys.exit(f"no pictures: {told.get('refused', b'and no word why').decode('utf-8', 'replace')}")
    faults, most = 0, 0
    for line in told["targets"].decode().split("\n"):
        place, first, whole, texels, bodies, ran, pictures = line.split("\t")
        is_wrong = first != "0" or whole != "0" or texels == "0"
        faults += is_wrong
        most = max(most, int(bodies))
        print(f"{'FAULT ' if is_wrong else ''}{place}: {first} of {texels} texels differ in the first picture, {whole} in one that jumps; {bodies} figures, {int(ran) / 1000:.1f} ms, at rest after {pictures} pictures")
    if most < 100:
        faults += 1
        print("FAULT no place shows a hundred figures, so nothing had to wait")
    sys.exit(1 if faults else 0)


main()
