"""Runs every comparison of unit X7 on Windows: python compare.py BLOOD RUST WORK [CASE ..]

BLOOD is `x7.exe`, RUST is `window-oracle.exe`, WORK a folder for what both print. Nothing appears on the screen and the
user's clipboard, focus and taskbar are left alone. A difference that is meant stands in ALLOWED with its reason; any other one
is printed, and the program then answers 1.
"""
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys

import drive
import fetch
import proxies
import wanted as source

HERE = Path(__file__).resolve().parent
PYTHON = [sys.executable]
FULL = {"full screen", "full screen from maximised", "maximised again"}
# case, what differs, why it is meant
ALLOWED = [
    ("shapes, popout", "extended style 0x10", "SDL takes dropped files through OLE, winit through WM_DROPFILES, which needs this bit"),
    ("shapes, popout", "three steps around full screen", "winit leaves the first row empty and cuts the last, and covers only the free part of the screen when the window was maximised; ours covers the screen and comes back maximised"),
    ("keys", "Alt and Space go up", "the window's own menu takes the keys, so SDL lets go of them when it opens; winit tells of Alt when the menu is shut and never of Space, which then counts as held"),
    ("taken", "a finger or a pen that Windows takes away", "winit does not say so, and egui-winit then waits for it until the app starts again; ours tells it as lost, without a click. One that goes up because it broke off (POINTER_FLAG_CANCELED) is lost too; winit makes a click of it"),
    ("beside", "one pixel", "on a screen to the left of the main one or above it winit adds the parts of a pixel in the wrong direction"),
    ("overlay", "styles and both paints", "winit's set_visible takes the layered style away that the app has just given its window, so Windows refuses each of the app's paints (error 87); the Rust lines are read as what its source asks for"),
    ("tray", "one more line at the end", "ours takes the icon away; the Rust program of the comparison ends without doing so"),
    ("fetch", "a detour above the root", "the Rust library gives up; ours goes to the root, as the standard says and libcurl does"),
    ("reader", "class name, password as dots, a combo box that can be opened", "SDL's window class and the newer AccessKit of its C library"),
    ("reader", "how many a set has", "the Rust app writes it at each entry, where AccessKit does not look, so a reader hears -1; ours writes it at what holds them"),
]


def printed(command):
    ran = subprocess.run(command, capture_output=True, timeout=600)
    if b"Traceback" in ran.stderr or b"no dialog came" in ran.stderr:
        raise SystemExit(f"{command[1:]} broke off: {ran.stderr.decode('utf-8', 'replace')[-600:]}")
    return ran.stdout.decode("utf-8", "replace").replace("\r\n", "\n").splitlines()


def shapes(lines):
    out, step = [], ""
    for line in lines:
        if line.startswith("-- "):
            step = line[3:]
        elif line.startswith("told "):
            pass
        elif step in FULL:
            # Only that the window covers the whole screen, and that it is maximised again afterwards.
            line = "covers the screen" if step != "maximised again" and "window 0,0 " in line else f"zoomed {re.search(r'zoomed (.)', line)[1]}" if step == "maximised again" else line
        else:
            line = re.sub(r"(style \w+) (\w+)", lambda found: f"{found[1]} {int(found[2], 16) & ~0x10:x}", line)
        out.append(line)
    return out


def overlay(lines):
    """The Rust lines as the app's source means them: layered, no place in the taskbar, never active, and painted."""
    out = []
    for line in lines:
        line = line.replace('Err("The parameter is incorrect. (os error 87)")', "true").replace("Ok(())", "true")
        found = re.search(r"style (\w+) (\w+)", line)
        if found:
            style, extended = int(found[1], 16) & ~0x10000, int(found[2], 16)
            line = line.replace(found[0], f"style {style:x} {(extended if extended & 0x80000 else extended | 0x8080080) & ~0x10:x}")
        out.append(line)
    return out


def tray(lines):
    lines = [re.sub(r"Toggle\(Some\(Area \{ x: (-?\d+), y: (-?\d+), width: (\d+), height: (\d+) \}\), \d+\)", r"Toggle \1,\2 \3x\4", line) for line in lines]
    return lines[:-1] if lines and lines[-1].startswith("icon 2 ") else lines


def reader(lines):
    out = []
    for line in lines:
        line = re.sub(r"class '(Window Class|SDL_app)'", "class (window)", line)
        line = re.sub(r"\| Value '(typed text|•{10})'", "| Value (typed text)", line) if "PasswordInput" in line else line
        out.append(line.replace(" | ExpandCollapse Collapsed", "") if line.lstrip().startswith("ComboBox") else line)
    return out


def counted(lines):
    """The Rust lines with the size of each set, which the app writes where no reader finds it."""
    sizes = {}
    for line in (HERE / "tree.txt").read_text(encoding="utf-8").splitlines():
        part = line.split("\t")
        if len(part) > 12 and "/" in part[12]:
            sizes[part[4]] = part[12].split("/")[1]
    out = []
    for line in lines:
        label = re.search(r"'([^']*)'", line)
        size = label and sizes.get(label[1])
        out.append(re.sub(r"(place \d+ of) -1\b", rf"\1 {size}", line) if size else line)
    return reader(out)


def keys(lines):
    """Without the moment in which the two keys go up that opened the window's own menu."""
    start = next((at for at, line in enumerate(lines) if line == "## the window's own menu"), len(lines))
    end = next((at for at, line in enumerate(lines) if at > start and line.startswith("key Space ") and "pressed=true" in line and "alt=false" in line), len(lines))
    return [line for at, line in enumerate(lines) if not (start < at < end and re.match(r"key (Space|AltLeft) .* pressed=false ", line))]


def single(number):
    return struct.unpack("f", struct.pack("f", number))[0]


def in_points(pixels, scale):
    """As both programs work it out and print it: the shortest number that is the same with 32 bits."""
    points = single(single(pixels) / single(scale))
    return repr(next(short for digits in range(1, 10) if single(short := float(f"{points:.{digits}g}")) == points))


PLACES = re.compile(r"((?:finger \d+ \w+|moved|button \w+ pressed=\w+) )(\S+) (\S+)(.*)")


def beside(lines):
    """The Rust lines with the pixel that winit loses where a place on the screens is below 0 and no whole number. The first finger is at 100
    pixels, and the window's corner between 0 and 200."""
    scale = 100 / float(PLACES.match(next(line for line in lines if line.startswith("finger ")))[2])

    def right(points):
        pixels = round(float(points) * scale, 2)
        return in_points(pixels + 1, scale) if pixels < -200 and pixels % 1 else points
    return [f"{found[1]}{right(found[2])} {right(found[3])}{found[4]}" if (found := PLACES.match(line)) else line for line in lines]


def instead(script):
    """What the Rust program is given: a finger that is taken away goes up where it was last, and what comes of it afterwards does not come.
    And by the number of the finger, for each time that it goes up, whether it was taken away."""
    out, at, ends = [], {}, {}
    for line in script.splitlines():
        words = line.split()
        if not words or words[0] not in ("finger", "pen"):
            out.append(line)
            continue
        who, how, *place = [" ".join(words[:2]), *words[2:]] if words[0] == "finger" else words
        if how in ("down", "moved", "rests"):
            if how == "down" or how == "moved" and who in at:
                at[who] = place
            out.append(line)
        elif who in at:
            last = at.pop(who)
            ends.setdefault(words[1] if words[0] == "finger" else str(drive.PEN & 0xFF), []).append(how != "up")
            out.append(" ".join([who, "up", *(place if how == "up" else last)]))
    return "\n".join(out), ends


def lost(lines, ends):
    """The Rust lines for fingers that go up, read as those for fingers that are taken away: no click. The pointer leaves right after the
    button of a finger, but not after that of the mouse."""
    out = []
    for line, then in zip(lines, [*lines[1:], ""]):
        if line.startswith("finger ") and " End " in line and ends[line.split()[1]].pop(0):
            line = line.replace(" End ", " Cancel ")
        elif "pressed=false" in line and then == "left" and " Cancel " in out[-1]:
            continue
        out.append(line)
    return out


def names(lines):
    return sorted(lines, key=lambda line: int(line.split()[0]))


def missing(lines):
    """A refusal, in the words of either."""
    return ["refused" if "refused CopyFile" in line else line for line in lines]


def cases(work):
    clip, pick = work / "clip", work / "pick"
    (clip / "Ordner mit Übung").mkdir(parents=True, exist_ok=True)
    (clip / "film.mp4").write_text("a")
    odd = clip / "Ordner mit Übung" / "Straße 日本 😀.mp4"
    odd.write_text("b")
    (pick / "folder").mkdir(parents=True, exist_ok=True)
    (pick / "there.json").write_text("{}")
    (pick / "film.txt").write_text("x")
    settings = str(work / "settings.txt")
    proxies.main(settings)
    yield "proxies", [], ["proxies", settings], ["proxies", settings], None
    of_windows = str(work / "system.txt")
    proxies.system(of_windows)
    for old in work.glob("settings-of-*"):
        old.unlink()
    yield "system", [], ["system", of_windows, str(work / "settings-of-blood")], ["system", of_windows, str(work / "settings-of-rust")], None
    hidden = [*PYTHON, str(HERE / "apart.py")]
    yield "keys", [*PYTHON, str(HERE / "drive.py"), str(HERE / "keys.txt")], ["keys", "fingers"], ["keys", "fingers"], keys
    yield "fingers", [*PYTHON, str(HERE / "drive.py"), str(HERE / "fingers.txt")], ["keys", "fingers"], ["keys", "fingers"], None
    yield "beside", [*PYTHON, str(HERE / "drive.py"), str(HERE / "beside.txt")], ["keys", "fingers"], ["keys", "fingers"], (beside, None)
    yield "composing", [*PYTHON, str(HERE / "drive.py"), str(HERE / "composing.txt")], ["keys", "composing"], ["keys", "composing"], None
    yield "shapes", hidden, ["shapes"], ["shapes"], shapes
    yield "popout", hidden, ["popout"], ["popout"], shapes
    yield "names", [], ["names"], ["names"], names
    yield "overlay", hidden, ["overlay"], ["overlay"], overlay
    yield "tray", [*PYTHON, str(HERE / "tray.py")], ["tray", str(work)], ["tray"], tray
    for name, path in [("a file", clip / "film.mp4"), ("a folder", clip / "Ordner mit Übung"), ("an odd path", f"{clip}\\Ordner mit Übung\\..\\Ordner mit Übung/{odd.name}"), ("no file", clip / "missing.mp4")]:
        yield f"clip, {name}", [*PYTHON, str(HERE / "clip.py")], ["copy", str(path)], ["copy", str(path)], lambda lines: [line for line in missing(lines) if line != "refused"]
    for answer, given in [
        ("cancel", ["file", "Choose A Theme", "json"]), (str(pick / "there.json"), ["file", "Choose A Theme", "json"]), (str(pick / "film.txt"), ["any", "Choose A Program"]),
        *[(str(pick / name), ["save", "Export Theme", "json", "Page 1.json"]) for name in ("new", "there", "new.txt", "new.mine")],
        ("ok", ["folder", "Choose A Folder", str(pick / "folder")]), ("cancel", ["folder", "Choose A Folder", str(pick / "missing")]),
    ]:
        yield f"pick, {given[0]}, {Path(answer).name}", [*PYTHON, str(HERE / "pick.py"), answer], ["pick", *given], ["pick", *given], None
    # The only button of a message box has the number of "Cancel", so that Escape closes it too.
    yield "alert", [*PYTHON, str(HERE / "pick.py"), "cancel"], ["alert", "X7 ä", "It didn’t work.\n\nC:\\a & b"], ["alert", "X7 ä", "It didn’t work.\n\nC:\\a & b"], None
    yield "reader", [*PYTHON, str(HERE / "reader.py")], ["speak", str(HERE / "tree.txt")], ["speak", str(HERE / "tree.txt")], (counted, reader)
    yield "theme", hidden, ["theme"], ["theme"], None
    yield "place", [*PYTHON, str(HERE / "place.py")], ["anywhere"], ["keys"], None


def beside_c(work, _, blood):
    """The numbers and sizes of the bindings against the C headers themselves."""
    libraries = HERE.parents[2] / "pkg" / "window" / "native"
    built = work / "headers.exe"
    clang = shutil.which("clang") or r"C:\Program Files\LLVM\bin\clang.exe"
    subprocess.run([clang, "-w", "-I", libraries / "sdl" / "include", "-I", libraries / "accesskit" / "include", HERE / "headers.c", "-o", built], check=True)
    return printed([str(built)]), printed([blood, "headers"])


def into_a_file(work, _, blood):
    """What the device would get, which SDL writes to a file: every sample as it was put in."""
    wanted = ["part of a frame: refused", "waiting: true lost: false", "played", "44100 of 44100 samples as put in, 0 bytes of anything else after them"]
    return wanted, [line for line in printed([blood, "sound", str(work / "noise.raw")]) if " | " not in line]


def held(work, _, blood):
    """A held pointer at the speed of a real mouse. The Rust program is not asked: it would hold the pointer of whoever sits at
    the computer, because Windows has only one for all desktops. In ours a stand-in takes the call."""
    pulled = "pulled {:.1f} {:.1f}".format(*source.BY)
    kept = "kept in 640x400, 0 devices report by themselves"
    return ["ready", "held true", "## swift moves", *[pulled] * source.SWIFT, kept], printed([*PYTHON, str(HERE / "drive.py"), str(HERE / "hold.txt"), blood, "hold"])


def methods(work, _, blood):
    """Both windows share the one input context of their thread, so its caret is where the window wants it that got the keyboard
    last. Whether the first one gets it when it comes to the front is up to Windows on a desktop that nobody sees."""
    first, second = "the first one comes to the front: no at 50,30 3x21", "the first one comes to the front: no at 10,12 2x20"
    return source.METHODS, [second if line == first else line for line in printed([*PYTHON, str(HERE / "apart.py"), blood, "methods"])]


def taken(work, rust, blood):
    """Fingers that Windows takes away. The Rust program is asked what it does when they go up in the same place."""
    script, ends = instead((HERE / "taken.txt").read_text(encoding="utf-8"))
    (work / "taken-rust.txt").write_text(script, encoding="utf-8")
    left, right = (printed([*PYTHON, str(HERE / "drive.py"), str(given), program, "keys", "fingers"]) for given, program in ((work / "taken-rust.txt", rust), (HERE / "taken.txt", blood)))
    return lost(left, ends), right


def themes(work, _, blood):
    """The theme changes while a window is open. winit asks a function of Windows that knows only the person's own setting."""
    for old in work.glob("theme-of-*"):
        old.unlink()
    return ["#1: nothing", "#0: dark true", "#0: nothing", "-: dark false", "#0: dark true"], printed([*PYTHON, str(HERE / "apart.py"), blood, "themes", str(work / "theme-of-blood")])


def fetched(_, rust, blood):
    """Downloads from a server on this computer, and what a proxy on it is asked."""
    return fetch.WANTED, printed([*PYTHON, str(HERE / "fetch.py"), blood, rust])


def main(arguments):
    blood, rust, work = (str(Path(argument).resolve()) for argument in arguments[:3])
    wanted, work = arguments[3:], Path(work)
    work.mkdir(parents=True, exist_ok=True)
    subprocess.run([rust, "icons", str(work)], check=True)
    sys.stdout.reconfigure(encoding="utf-8")
    compared = differ = count = 0
    for name, runner, ours, theirs, even in [("headers", beside_c, None, None, None), ("sound", into_a_file, None, None, None), ("fetch", fetched, None, None, None), ("hold", held, None, None, None), ("methods", methods, None, None, None), ("taken", taken, None, None, None), ("themes", themes, None, None, None), *cases(work)]:
        if wanted and name.split(",")[0] not in wanted:
            continue
        sides = runner(work, rust, blood) if callable(runner) else [printed([*runner, rust, *theirs]), printed([*runner, blood, *ours])]
        for side, lines in zip(("rust", "blood"), sides):
            (work / f"{re.sub(r'[^a-z0-9]+', '-', name.lower())}.{side}.txt").write_text("\n".join(lines), encoding="utf-8")
        evens = even if isinstance(even, tuple) else (even, even)
        left, right = (change(lines) if change else lines for change, lines in zip(evens, sides))
        wrong = [(at, a, b) for at, (a, b) in enumerate(zip(left + [""] * (len(right) - len(left)), right + [""] * (len(left) - len(right)))) if a != b]
        # A side that says nothing would agree with another that says nothing.
        if not any(left):
            wrong.append((0, "the side to compare with printed nothing", ""))
        count, compared, differ = count + 1, compared + len(left), differ + len(wrong)
        print(f"{name}: {len(left)} lines, {len(wrong)} differ", flush=True)
        for at, a, b in wrong[:3]:
            print(f"  line {at + 1}\n    rust  {a[:300]}\n    blood {b[:300]}")
    print(f"X7: {count} cases, {compared} lines compared, {differ} differ")
    return 1 if differ or not count else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
