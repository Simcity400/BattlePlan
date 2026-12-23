"""Compares x7 with the Rust program on Linux: python3 linux.py BLOOD RUST WORK [CASE ..]

Starts an X server and a window manager (openbox) that nobody sees, sends both programs the same input through XTEST with
xdotool, and prints what differs: `keys` compares every event, `shapes` what the X server holds of the window in each state,
`grab` how a press on our own title bar or corner moves and resizes it, `copy` what another program is given when it pastes a file. Needs Xvfb, openbox, xdotool, xprop, xwininfo and xclip.
"""
import difflib
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import time

DISPLAY = ":77"
KEYS = """
say pointer
mousemove 150 150
mousemove 151 152
click 1
click 3
click 2
click 8
click 9
click 4
click 5
click 6
click 7
say leaves and comes back
mousemove 1200 900
mousemove 160 170
say letters
key a
key shift+a
key 1
key shift+1
key comma
key period
key slash
key minus
key equal
key bracketleft
key backslash
key semicolon
key apostrophe
key grave
key space
say commands
key ctrl+c
key ctrl+x
key ctrl+a
key ctrl+z
key ctrl+Insert
key shift+Delete
key shift+Insert
say named
key Return
key Escape
key Tab
key BackSpace
key Left
key Up
key Right
key Down
key Insert
key Delete
key Home
key End
key Prior
key Next
key F1
key F5
key F11
key F12
key Menu
say number block
key Num_Lock
key KP_1
key KP_Add
key KP_Subtract
key KP_Divide
key KP_Enter
say modifiers
key alt
key Super_L
key Shift_R
key Control_R
"""


def run(*command):
    return subprocess.run(command, capture_output=True, text=True, timeout=20).stdout


def begin(command):
    """The program, the lines it prints, an event for its first `ready`, and the thread that listens."""
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    lines, ready = [], threading.Event()

    def listen():
        for line in process.stdout:
            lines.append(line.rstrip("\n"))
            if lines[-1] == "ready":
                ready.set()
        ready.set()

    listener = threading.Thread(target=listen)
    listener.start()
    return process, lines, ready, listener


def window():
    found = run("xdotool", "search", "--name", "^X7$").split()
    return found[-1] if found else None


def keys(program):
    process, lines, ready, listener = begin([program, "keys"])
    ready.wait(20)
    time.sleep(0.5)
    at = window()
    if at:
        run("xdotool", "windowmove", "--sync", at, "100", "100")
        run("xdotool", "windowfocus", "--sync", at)
        time.sleep(0.3)
        lines.clear()
        for step in KEYS.strip().splitlines():
            what, rest = step.split(" ", 1)
            if what == "say":
                time.sleep(0.1)
                lines.append(f"## {rest}")
            else:
                run("xdotool", what, *rest.split())
            time.sleep(0.04)
        time.sleep(0.3)
    out = []
    for line in lines:
        # On X11 winit tells of a modifier after the key that brought it, on Windows before it; ours does so everywhere. Every
        # other line says which were held.
        if line.startswith("mods "):
            continue
        if re.match(r"key (Shift|Control|Alt)(Left|Right) ", line):
            line = line.split(" ctrl=")[0]
        # Under openbox winit reports moves and turns of the wheel twice, once from each of the two pointers of X11.
        if out and line == out[-1] and line.startswith(("moved ", "wheel ")):
            continue
        out.append(line)
    process.kill()
    listener.join(5)
    return out


def held(at):
    """Place, size and state of the window as the X server and the window manager have them."""
    info = run("xwininfo", "-id", at)
    place = [re.search(rf"{name}:\s+(-?\d+)", info) for name in ("Absolute upper-left X", "Absolute upper-left Y", "Width", "Height")]
    if None in place:
        return "gone"
    x, y, width, height = (found[1] for found in place)
    state = run("xprop", "-id", at, "_NET_WM_STATE", "WM_STATE", "_MOTIF_WM_HINTS")
    names = sorted(name for name in re.findall(r"_NET_WM_STATE_\w+", state) if name != "_NET_WM_STATE_FOCUSED")
    hints = re.search(r"_MOTIF_WM_HINTS\(\w+\) = (.*)", state)
    bare = hints is not None and hints[1].split(", ")[2] == "0x0"
    return f"{x},{y} {width}x{height} {re.search(r'Map State: (\w+)', info)[1]} {','.join(names)} {'iconic' if 'window state: Iconic' in state else ''} {'bare' if bare else 'TITLE BAR'}"


def shapes(program):
    process, lines, _, listener = begin([program, "shapes"])
    out, seen = [], 0
    while process.poll() is None:
        steps = [line for line in list(lines) if line.startswith("-- ")]
        if len(steps) > seen:
            seen += 1
            time.sleep(0.25)
            at = window()
            state = held(at) if at else "no window"
            if steps[seen - 1] in ("-- show", "-- resize"):
                # winit forgets where a window is to open; ours opens there.
                state = state.partition(" ")[2]
            out += [steps[seen - 1], state]
        time.sleep(0.01)
    listener.join(5)
    return out


def grab(program):
    """Moves the window by its inside and resizes it by its corner, and says where window and pointer are afterwards."""
    process, lines, ready, listener = begin([program, "grab"])
    ready.wait(20)
    time.sleep(0.6)
    at = window()
    out = []
    if at:
        run("xdotool", "windowmove", "--sync", at, "100", "100")
        for name, start, end in [("move", (300, 200), (420, 260)), ("resize", (840, 540), (910, 590))]:
            run("xdotool", "mousemove", *map(str, start))
            time.sleep(0.2)
            run("xdotool", "mousedown", "1")
            time.sleep(0.2)
            for part in range(1, 6):
                run("xdotool", "mousemove", *(str(a + (b - a) * part // 5) for a, b in zip(start, end)))
                time.sleep(0.05)
            run("xdotool", "mouseup", "1")
            time.sleep(0.4)
            # One more step, so that the program says where the pointer is in the window now.
            run("xdotool", "mousemove_relative", "--", "-3", "-3")
            time.sleep(0.2)
            out += [f"-- {name}", held(at), *[line for line in lines if line.startswith("at ")][-1:], *[line for line in lines if line.startswith("refused")]]
    process.kill()
    listener.join(5)
    return out


def copy(program):
    folder = Path("/tmp/x7 Übung")
    folder.mkdir(exist_ok=True)
    out = []
    for name in ("film.mp4", "Straße 日本 [1] #2;{ä}%.mp4"):
        (folder / name).write_text("a")
        process, _, _, listener = begin([program, "copy", str(folder / name)])
        time.sleep(1.8)
        out.append("offered" if "text/uri-list" in run("xclip", "-selection", "clipboard", "-o", "-t", "TARGETS") else "NOT OFFERED")
        out.append(run("xclip", "-selection", "clipboard", "-o", "-t", "text/uri-list"))
        process.wait(20)
        listener.join(5)
    return out


def main(arguments):
    blood, rust, work = arguments[0], arguments[1], Path(arguments[2])
    wanted = arguments[3:]
    work.mkdir(parents=True, exist_ok=True)
    os.environ.update(DISPLAY=DISPLAY, SDL_VIDEO_DRIVER="x11", WINIT_X11_SCALE_FACTOR="1")
    os.environ.pop("WAYLAND_DISPLAY", None)
    server = subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", "1600x1000x24"], stderr=subprocess.DEVNULL)
    time.sleep(1)
    manager = subprocess.Popen(["openbox"], stderr=subprocess.DEVNULL)
    time.sleep(1)
    compared = differ = count = 0
    try:
        for name, case in [("keys", keys), ("shapes", shapes), ("grab", grab), ("copy", copy)]:
            if wanted and name not in wanted:
                continue
            left, right = case(rust), case(blood)
            for side, lines in (("rust", left), ("blood", right)):
                (work / f"{name}.{side}.txt").write_text("\n".join(lines))
            wrong = [line for line in difflib.unified_diff(left, right, "rust", "blood", lineterm="", n=0) if not line.startswith(("---", "+++", "@@"))]
            if not left:
                wrong.append("the Rust program printed nothing")
            count, compared, differ = count + 1, compared + len(left), differ + len(wrong)
            print(f"{name}: {len(left)} lines, {len(wrong)} differ")
            for line in wrong[:16]:
                print(f"  {line}")
    finally:
        manager.kill()
        server.kill()
    print(f"X7 on Linux: {count} cases, {compared} lines compared, {differ} differ")
    return 1 if differ or not count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
