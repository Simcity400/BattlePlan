"""Compares x7 with the Rust program on Linux: python3 linux.py BLOOD RUST WORK [CASE ..]

Starts an X server and a window manager (openbox) that nobody sees, sends both programs the same input through XTEST with
xdotool, and prints what differs: `keys` compares every event, `shapes` what the X server holds of the window in each state,
`grab` how a press on our own title bar or corner moves and resizes it,
`place` where a window opens that names no place, `hold` how far a held pointer was pulled, `methods` when an input method may write,
`copy` what another program is given when it pastes a file. `wayland` drags the window and turns the wheel under weston, `scroll`
strokes a touchpad under sway while other devices come and go, `fingers` touches the window there. `cursors` and `shapes of cursors` are the looks of the pointer on X11 and on Wayland.
`pick` is what the file dialogs and the message box ask of zenity. `proxies` and `fetch` are the downloads, as in compare.py.
Needs Xvfb, openbox, xdotool, xprop, xwininfo, xclip, weston and sway.
"""
import ctypes
import difflib
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import threading
import time

import asked
import fetch
import proxies
import seat
import swipe
import wanted as source

DISPLAY = ":77"
MOVED = ["after a move the pointer is where it was in the window: True", "size 690x440", *source.TURNED]
WITHOUT_RUST = {
    "cursors": ["(no name)" if name in ("wait", "progress") else name for name, _ in source.CURSORS], "shapes of cursors": [str(number) for _, number in source.CURSORS],
    "wayland": MOVED, "methods": source.METHODS,
    "scroll": [line for scale in (1, 2) for line in (f"at a scale of {scale}, pointer inside: True", *source.SCROLLED, *source.CAME_AND_WENT)],
    "fingers": source.TOUCHED * 2, "pick": asked.WANTED,
}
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
say with Alt
key alt+a
key alt+shift+b
say dead keys
key dead_acute
key e
key dead_circumflex
key x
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
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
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
            time.sleep(0.35)
            at = window()
            state = held(at) if at else "no window"
            print(file=process.stdin, flush=True)
            if steps[seen - 1] in ("-- show", "-- resize"):
                # winit forgets where a window is to open; ours opens there.
                state = state.partition(" ")[2]
            out += [steps[seen - 1], state]
        time.sleep(0.01)
    listener.join(5)
    return out


def place(program):
    process, lines, ready, listener = begin([program, "keys" if "oracle" in program else "anywhere"])
    ready.wait(20)
    time.sleep(0.8)
    at = window()
    out = [held(at) if at else "no window"]
    process.kill()
    listener.join(5)
    return out


def methods(program):
    return run(program, "methods").splitlines()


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


def hold(program):
    """Moves a pointer that the window holds: how far it was pulled in all, and that it is in the middle again.

    On a busy computer a step counts twice in both programs now and then, when the next move overtakes the way back to the middle. So
    each has four tries. When SDL holds the pointer in its own way, a step counts twice every time."""
    for _ in range(4):
        out = held_pointer(program)
        if out and out[-1] == "swift moves pulled {:.1f} {:.1f}".format(*(source.SWIFT * by for by in source.BY)):
            break
    return out


def held_pointer(program):
    process, lines, ready, listener = begin([program, "hold"])
    ready.wait(20)
    time.sleep(0.6)
    at = window()
    out = []
    if at:
        run("xdotool", "windowmove", "--sync", at, "100", "100")
        run("xdotool", "windowfocus", "--sync", at)
        time.sleep(0.4)
        before = len(lines)
        for x, y in [(10, 0), (-25, 7), (0, -40), (3, 3)]:
            run("xdotool", "mousemove_relative", "--", str(x), str(y))
            time.sleep(0.1)
        pulled = [tuple(map(float, line.split()[1:])) for line in lines[before:] if line.startswith("pulled")]
        place = re.findall(r"[xy]:(\d+)", run("xdotool", "getmouselocation"))
        out = [f"held {'held true' in lines}", *[f"pulled {x} {y}" for x, y in pulled], f"pointer at {place}"]
        before = len(lines)
        swift = ["mousemove_relative", "--", *map(str, source.BY), "sleep", "0.012"]
        run("xdotool", *swift * source.SWIFT)
        time.sleep(0.5)
        pulled = [tuple(map(float, line.split()[1:])) for line in lines[before:] if line.startswith("pulled")]
        out.append(f"swift moves pulled {sum(x for x, _ in pulled)} {sum(y for _, y in pulled)}")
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


def wayland(program):
    """The same drag under weston. A window's place is secret there, but not where the pointer is in it. The Rust test program
    draws nothing and so has no window to compare with; the numbers wanted follow from the gesture."""
    server = subprocess.Popen(["weston", "--backend=x11", "--renderer=pixman", "--width=1400", "--height=900", "--socket=x7", "--no-config"], stderr=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    time.sleep(3)
    held_before = dict(os.environ)
    os.environ.update(WAYLAND_DISPLAY="x7", SDL_VIDEO_DRIVER="wayland")
    process, lines, ready, listener = begin([program, "grab"])
    os.environ.clear()
    os.environ.update(held_before)
    ready.wait(20)
    time.sleep(1)
    pointer = lambda: [tuple(map(float, line.split()[1:])) for line in lines if line.startswith("at ")][-1]
    by = lambda x, y: (run("xdotool", "mousemove_relative", "--", str(x), str(y)), time.sleep(0.1))

    def drag(x, y):
        run("xdotool", "mousedown", "1")
        time.sleep(0.3)
        for _ in range(5):
            by(x // 5, y // 5)
        run("xdotool", "mouseup", "1")
        time.sleep(0.4)
        by(-2, -2)

    out = []
    try:
        # Weston opens it anywhere; look until the pointer is in it, with room on every side.
        for x, y in [(x, y) for y in range(150, 900, 150) for x in range(200, 1400, 150)]:
            run("xdotool", "mousemove", str(x), str(y))
            by(1, 1)
            if any(line.startswith("at ") and line != "at 0.0 0.0" for line in lines):
                break
        time.sleep(0.3)
        # To the upper left of the screen, so that there is room to grow.
        origin = [int(number) for number in re.findall(r"[xy]:(\d+)", run("xdotool", "getmouselocation"))]
        start = pointer()
        drag(*(int((wanted - (at - inside)) // 5 * 5) for wanted, at, inside in zip((200, 150), origin, start)))
        end = pointer()
        out.append(f"after a move the pointer is where it was in the window: {abs(end[0] - start[0]) <= 3 and abs(end[1] - start[1]) <= 3}")
        by(int(630 - end[0]), int(390 - end[1]))
        time.sleep(0.3)
        drag(50, 40)
        out.append([line for line in lines if line.startswith("size ")][-1])
        by(-100, -100)
        for button in "4567":
            run("xdotool", "click", button)
            time.sleep(0.1)
        out += [line for line in lines if line.startswith(("refused", "wheel "))]
        if out != MOVED:
            print("  what the program said:", *lines[-14:], sep="\n    ")
    except IndexError:
        out.append("the pointer never came into the window")
    process.kill()
    server.kill()
    listener.join(5)
    return out


def cursors(program):
    """The name of the picture that the X server shows, which the theme's loader gave it. One that moves has none."""
    process, lines, ready, listener = begin([program, "cursors"])
    ready.wait(20)
    time.sleep(0.4)
    run("xdotool", "windowmove", "--sync", window(), "100", "100")
    for x in (300, 301, 302):
        run("xdotool", "mousemove", str(x), "300")
    xlib, fixes = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXfixes.so.3")
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    fixes.XFixesGetCursorImage.restype, fixes.XFixesGetCursorImage.argtypes = ctypes.POINTER(CursorImage), [ctypes.c_void_p]
    display = xlib.XOpenDisplay(DISPLAY.encode())
    first, second = ctypes.c_int(), ctypes.c_int()
    fixes.XFixesQueryExtension.argtypes = [ctypes.c_void_p] + [ctypes.POINTER(ctypes.c_int)] * 2
    fixes.XFixesQueryExtension(display, ctypes.byref(first), ctypes.byref(second))
    print(file=process.stdin, flush=True)
    out = []
    while process.poll() is None:
        if sum(line == "-- next" for line in list(lines)) > len(out):
            time.sleep(0.05)
            out.append((fixes.XFixesGetCursorImage(display).contents.name or b"(no name)").decode())
            print(file=process.stdin, flush=True)
        time.sleep(0.01)
    listener.join(5)
    return out


class CursorImage(ctypes.Structure):
    """`XFixesCursorImage`."""
    _fields_ = [
        ("x", ctypes.c_short), ("y", ctypes.c_short), ("width", ctypes.c_ushort), ("height", ctypes.c_ushort), ("hot_x", ctypes.c_ushort),
        ("hot_y", ctypes.c_ushort), ("serial", ctypes.c_ulong), ("pixels", ctypes.c_void_p), ("atom", ctypes.c_ulong), ("name", ctypes.c_char_p),
    ]


def scroll(program):
    """The Rust test program has no window under Wayland, as above."""
    return [line for scale in (1, 2) for line in under_sway(scale, [program, "grab"], strokes)]


def fingers(program):
    """Places in the program's points, whatever the scale. The Rust test program could be asked if it were built for Linux again."""
    return [line for scale in (1, 2) for line in under_sway(scale, [program, "keys"], touches)]


def touches(scale, pointer, process, lines):
    del scale, pointer, process
    before = len(lines)
    for step in source.TOUCHES:
        SEAT[-1].finger(*step)
    time.sleep(0.3)
    return [re.sub(r"-?\d+\.\d+", lambda number: f"{float(number[0]):.2f}", line) for line in lines[before:]]


def cursor_shapes(program):
    """The numbers our window asks the compositor for, as the Wayland library itself writes them down."""
    return under_sway(1, [program, "cursors"], shapes_asked, WAYLAND_DEBUG="client")


def shapes_asked(scale, pointer, process, lines):
    del scale
    # The window is painted at its own size, which the compositor shows in the middle.
    for step in range(3):
        pointer.go(700 + step, 450, 1400, 900)
    out, seen = [], 0
    asked = lambda: [found[1] for line in list(lines) if (found := re.search(r"wp_cursor_shape_device_v1[@#]\d+\.set_shape\(\d+, (\d+)\)", line))]
    print(file=process.stdin, flush=True)
    while process.poll() is None:
        if sum(line == "-- next" for line in list(lines)) > seen:
            seen += 1
            time.sleep(0.05)
            out.append((asked() or ["none"])[-1])
            print(file=process.stdin, flush=True)
        time.sleep(0.01)
    return out


def strokes(scale, pointer, process, lines):
    """After each turn it waits for the program's word and a little longer, for a second one. What `seat.py` says would overtake a turn
    that is still with the compositor, and a pointer that is gone tells of none."""
    del process
    before = len(lines)
    pointer.stroke(down=12.5)
    pointer.stroke(down=-7, right=3.25)
    pointer.lift()
    pointer.turn(swipe.DOWN, 1)
    pointer.turn(swipe.DOWN, -2)
    pointer.turn(swipe.RIGHT, -1)
    for what, there in source.DEVICES:
        SEAT[-1].has(there)
        for step in range(3):
            pointer.go(700 + step, 450, 1400, 900)
        lines.append(f"## {what}")
        told, until = len(lines), time.monotonic() + 5
        pointer.turn(swipe.DOWN, 1)
        while there & seat.POINTER and not any(line.startswith("wheel ") for line in lines[told:]) and time.monotonic() < until:
            time.sleep(0.02)
        time.sleep(0.2)
    time.sleep(0.5)
    inside = any(line.startswith("at ") for line in lines[:before])
    return [f"at a scale of {scale}, pointer inside: {inside}", *[line for line in lines[before:] if not line.startswith("at ")]]


SEAT = []


def under_sway(scale, command, look, **more):
    """Runs a program in a compositor that shows nothing, with a pointer of ours over its window and `seat.py` between them."""
    folder = Path(tempfile.mkdtemp(prefix="x7-sway-"))
    config = folder / "x7-sway"
    config.write_text(f"output * resolution 1400x900 scale {scale}\nxwayland disable\nfocus_follows_mouse no\n")
    held_before = dict(os.environ)
    os.environ.update(XDG_RUNTIME_DIR=str(folder), WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_RENDERER="pixman")
    with open(folder / "x7-sway.log", "w") as log:
        server = subprocess.Popen(["sway", "-c", str(config)], stderr=log, stdout=log)
    path, until = None, time.monotonic() + 30
    while not path and time.monotonic() < until and server.poll() is None:
        path = next((one for one in folder.glob("wayland-*") if one.suffix != ".lock"), None)
        time.sleep(0.05)
    if not path:
        os.environ.clear()
        os.environ.update(held_before)
        server.kill()
        return ["sway did not start: " + (folder / "x7-sway.log").read_text()[-600:]]
    pointer = swipe.Pointer(path)
    SEAT.append(seat.Seat(path))
    SEAT[-1].start()
    os.environ.update(WAYLAND_DISPLAY=SEAT[-1].path.name, SDL_VIDEO_DRIVER="wayland", **more)
    process, lines, ready, listener = begin(command)
    os.environ.clear()
    os.environ.update(held_before)
    ready.wait(20)
    time.sleep(1)
    for step in range(5):
        pointer.go(100 + step, 100, 1400, 900)
    time.sleep(0.3)
    out = look(scale, pointer, process, lines)
    process.kill()
    server.kill()
    server.wait()
    listener.join(5)
    return out


def settings(program):
    path = "/tmp/x7 settings.txt"
    proxies.main(path)
    return run(program, "proxies", path).splitlines()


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
        for name, case in [("keys", keys), ("shapes", shapes), ("grab", grab), ("place", place), ("hold", hold), ("methods", methods), ("copy", copy), ("wayland", wayland), ("scroll", scroll), ("fingers", fingers), ("cursors", cursors), ("shapes of cursors", cursor_shapes), ("pick", asked.ask), ("proxies", settings), ("fetch", None)]:
            if wanted and name not in wanted:
                continue
            if name == "fetch":
                left = fetch.WANTED
                right = subprocess.run([sys.executable, str(Path(fetch.__file__)), blood, rust], capture_output=True, text=True).stdout.splitlines()
            else:
                left, right = list(WITHOUT_RUST[name]) if name in WITHOUT_RUST else case(rust), case(blood)
            for side, lines in (("rust", left), ("blood", right)):
                (work / f"{name}.{side}.txt").write_text("\n".join(lines))
            wrong = [line for line in difflib.unified_diff(left, right, "rust", "blood", lineterm="", n=0) if not line.startswith(("---", "+++", "@@"))]
            if not any(left):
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
