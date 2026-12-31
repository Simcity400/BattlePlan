"""Two programs at one recording, ours and the Rust app's in every order: only one writes, whoever reads may go on, and a file that is
renamed, moved or deleted meanwhile is found or given up. While one writes, both say that it is still recorded into.

    python parity/R6/opened.py RUST OURS FOLDER RECORDING

RUST is r6_session.exe, OURS r6.exe, FOLDER an empty folder of our own, RECORDING one whose newest state is a saved game. To be run on
Windows itself."""
from pathlib import Path
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools" / "blood"))
import own_folder

rust, ours, recording = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[4])
held = recording.read_bytes()
programs = {"Rust": str(rust.resolve()), "ours": str(ours.resolve())}
differ = asked = 0


def expect(what, found, wanted):
    global differ, asked
    asked += 1
    if found != wanted:
        differ += 1
        print(f"DIFFERS: {what}: {found!r}, not {wanted!r}")


def said(path):
    until = time.monotonic() + 20
    while time.monotonic() < until:
        try:
            if path.exists() and (text := path.read_text(encoding="utf-8")):
                return text
        except PermissionError:
            pass
        time.sleep(0.005)
    return "nothing"


def start(name, path, go):
    return subprocess.Popen([programs[name], "hold", str(path), str(go)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def plain(text):
    return text.removeprefix("\\\\?\\")


def still(name, path, out):
    subprocess.run([programs[name], "still", str(path), str(out)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return said(out)


def case(first, second, does):
    room = folder / f"{first}-{second}-{does}"
    room.mkdir(parents=True)
    path, go, late = room / "a recording \u00e4.battleplan", room / "go", room / "late"
    path.write_bytes(held)
    holder = start(first, path, go)
    what = f"{first} writes, {second} comes, then the file is {does}"
    expect(f"{what}: the first", said(room / "go.said"), "held")
    start(second, path, late).wait(20)
    expect(f"{what}: the second", said(room / "late.said"), "busy")
    expect(f"{what}: a reader", path.read_bytes() == held, True)
    expect(f"{what}: it is still recorded into", still(second, path, room / "still"), "true")
    now = path
    if does == "renamed":
        now = path.rename(room / "another.battleplan")
    if does == "moved":
        (room / "elsewhere").mkdir()
        now = path.rename(room / "elsewhere" / path.name)
        path.write_bytes(b"another recording with the old name")
    if does == "deleted":
        path.unlink()
        now = None
    go.write_text("go")
    expect(f"{what}: it is found", plain(said(room / "go.place")), str(now.resolve()) if now else "-")
    expect(f"{what}: the first ends", holder.wait(20), 0)
    if now:
        expect(f"{what}: nobody records into it any more", still(second, now, room / "ended"), "false")
        after = room / "after"
        last = start(second, now, after)
        expect(f"{what}: the second afterwards", said(room / "after.said"), "held")
        after.write_text("go")
        last.wait(20)


folder = own_folder.emptied(sys.argv[3], __file__)
for name in programs:
    path = folder / f"{name}.battleplan"
    path.write_bytes(held)
    path.chmod(0o444)
    expect(f"{name}: a file that is read-only", still(name, path, folder / f"{name}.still"), "false")
    path.chmod(0o666)
for first in programs:
    for second in programs:
        for does in ["left", "renamed", "moved", "deleted"]:
            case(first, second, does)
print(f"{asked} questions, {differ} differ")
sys.exit(1 if differ else 0)
