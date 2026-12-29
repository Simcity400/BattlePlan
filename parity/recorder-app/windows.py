"""windows.py SCENE ours|rust PROGRAM OUT [CLI]: leads one recorder program through a scene on Windows itself and writes what it answered, showed and cost into OUT.

look      the icon's place, the panel at it, the menu, a click, a second start, a drag, sign-out
settings  the panel's settings and list, over MADE (include a fresh recording eligible for packing), and the pass after play in the running program
rest      start, the panel's opening, memory and processor time
commands  `battleplan-cli record ..` of the Rust app (CLI) against it
names     ours alone: two recorders beside each other, start with Windows, and what stands in the registry before and after
broken    no recorder: a scene that breaks while its entry stands in a key of the registry made for this, and what is left there. Exit 0 when only its own entry went

Only behind `python tools/blood.py ticket game`: a recorder records whatever game runs. All folders are below OUT, and ours has names of its own (BATTLEPLAN_RECORDER_PIPE). The Rust program knows
only the usual ones, so nothing here starts while another recorder runs, and its autostart entry is never asked for. Every program is ended through its own pipe, or by its number."""
import ctypes
import ctypes.wintypes as wt
import json
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import threading
import time
import winreg
from concurrent.futures import Future

scene, kind, program, out = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve(), pathlib.Path(sys.argv[4]).resolve()
cli = pathlib.Path(sys.argv[5]).resolve() if len(sys.argv) > 5 else None
user, shell, kernel, gdi = (ctypes.WinDLL(name, use_last_error=True) for name in ("user32", "shell32", "kernel32", "gdi32"))
psapi = ctypes.WinDLL("psapi")
user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
for function in (user.FindWindowW, user.SendMessageW, user.FindWindowExW, kernel.OpenProcess, kernel.CreateNamedPipeW):
    function.restype = ctypes.c_void_p
user.SendMessageW.argtypes = user.PostMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]
user.SendMessageTimeoutW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t, ctypes.c_uint, ctypes.c_uint, ctypes.c_void_p]
MARK = f"proof-{os.getpid()}"
shutil.rmtree(out, ignore_errors=True)
data = out / "data"
for folder in (data / "local", data / "roaming", data / "cache", data / "user"):
    folder.mkdir(parents=True)
log = open(out / "log.txt", "w", encoding="utf-8")
running = []


def note(line):
    line = str(line).replace(json.dumps(str(data))[1:-1], "DATA").replace(str(data), "DATA").replace(MARK, "MARK")
    log.write(line + "\n")
    log.flush()
    print(line[:400], flush=True)


def nobody_else():
    told = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='hoi4.exe' or Name='battleplan-recorder.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.Name) $($_.CommandLine)\" }"], capture_output=True, text=True, check=True).stdout
    # `dev ..` is a tool that takes no name and shows nothing.
    return [line for line in told.splitlines() if line.strip() and " dev " not in line]


RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"
# As tray.program.Identity names it. The second recorder of `names` is never asked to start with Windows.
OWN_ENTRY = f"BattlePlan Recorder {MARK}"


def autostart():
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN) as key:
        return sorted((winreg.EnumValue(key, at)[:2] for at in range(winreg.QueryInfoKey(key)[1])), key=lambda one: one[0])


def forget_own_entry():
    """Whatever broke before: Windows would start the program under test at each sign-in, and without its names."""
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN, 0, winreg.KEY_SET_VALUE) as key:
        try:
            winreg.DeleteValue(key, OWN_ENTRY)
        except FileNotFoundError:
            return
    note("ITS AUTOSTART ENTRY WAS LEFT and is removed")


def start(words=(), mark=MARK, name="recorder"):
    env = {**os.environ, "LOCALAPPDATA": str(data / "local"), "APPDATA": str(data / "roaming"), "BATTLEPLAN_CACHE": str(data / "cache")}
    env.pop("BATTLEPLAN_RECORDER_PIPE", None)
    if kind == "ours":
        env["BATTLEPLAN_RECORDER_PIPE"] = rf"\\.\pipe\{mark}"
    began = time.perf_counter()
    own = subprocess.Popen([program, *words], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(out / f"{name}.err", "w", encoding="utf-8"))
    own.began = began
    running.append(own)
    return own


# The two pipes.

def endpoint(mark=MARK):
    if kind == "ours":
        return rf"\\.\pipe\{mark}"
    named = [one for one in os.listdir("\\\\.\\pipe\\") if one.startswith("BattlePlan.") and one.endswith(".recorder") and one.count(".") == 3]
    return "\\\\.\\pipe\\" + named[0] if named else ""


def receive(pipe, length):
    body = bytearray()
    while len(body) < length:
        part = pipe.read(length - len(body))
        if not part:
            raise EOFError("recorder closed during its reply")
        body.extend(part)
    return body


def talk(mark, request, within=30):
    """Bound the whole exchange so a silent recorder still goes through led's cleanup.
    Only the wait for a pipe may be retried. A lost reply can follow a successful change."""
    until = time.perf_counter() + within
    answer = Future()

    def exchange():
        try:
            while True:
                try:
                    pipe = open(endpoint(mark), "r+b", buffering=0)
                    break
                except OSError:
                    if time.perf_counter() >= until:
                        raise
                    time.sleep(0.01)
            with pipe:
                if time.perf_counter() >= until:
                    raise TimeoutError("recorder pipe opened too late")
                body = json.dumps(request).encode()
                frame = struct.pack("<I", len(body)) + body
                if pipe.write(frame) != len(frame):
                    raise EOFError("recorder closed during the request")
                length, = struct.unpack("<I", receive(pipe, 4))
                reply = json.loads(receive(pipe, length))
            answer.set_result(reply)
        except Exception as error:
            answer.set_exception(error)

    threading.Thread(target=exchange, daemon=True).start()
    return answer.result(within)


def ask(command, mark=MARK, within=30, **args):
    return talk(mark, {"command": f"record {command}", "args": args}, within)


def close(own, mark=MARK):
    """As setup does it."""
    session = wt.DWORD()
    kernel.ProcessIdToSessionId(os.getpid(), ctypes.byref(session))
    name = rf"\\.\pipe\BattlePlan.{session.value}.recorder" + (f".{mark}" if kind == "ours" else "")
    answer, many = ctypes.create_string_buffer(512), wt.DWORD()
    kernel.CallNamedPipeW(ctypes.c_wchar_p(name), b"C", 1, answer, 512, ctypes.byref(many), 5000)
    note(f"setup asks it to close: {answer.raw[:many.value]!r}")
    ended(own, "the recorder")


def ended(own, name, seconds=20):
    try:
        note(f"{name} ended with {own.wait(seconds)}")
    except subprocess.TimeoutExpired:
        note(f"{name} STILL RUNS after {seconds} s, ended by its number")
        own.kill()
        own.wait()


# Windows and the icon.

def windows_of(pid):
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_ssize_t)
    def each(at, _):
        owner = wt.DWORD()
        user.GetWindowThreadProcessId(ctypes.c_void_p(at), ctypes.byref(owner))
        if owner.value == pid:
            title, name = ctypes.create_unicode_buffer(256), ctypes.create_unicode_buffer(256)
            user.GetWindowTextW(ctypes.c_void_p(at), title, 256)
            user.GetClassNameW(ctypes.c_void_p(at), name, 256)
            found.append((at, name.value, title.value, bool(user.IsWindowVisible(ctypes.c_void_p(at)))))
        return 1

    user.EnumWindows(each, 0)
    return found


def area(at):
    rect = wt.RECT()
    user.GetWindowRect(ctypes.c_void_p(at), ctypes.byref(rect))
    return rect.left, rect.top, rect.right, rect.bottom


def panel(own):
    # The window that hears the end of the session, and the icon's, are never seen.
    return next((at for at, _, title, seen in windows_of(own.pid) if seen and title.startswith("BattlePlan Recorder")), None)


def until(what, seconds=20, step=0.001):
    end = time.perf_counter() + seconds
    while time.perf_counter() < end:
        found = what()
        if found:
            return found
        time.sleep(step)
    return None


def tray(own):
    return next((at for at, name, _, _ in windows_of(own.pid) if name.startswith("BattlePlanRecorderTray")), None)


class Identifier(ctypes.Structure):
    _fields_ = [("size", wt.DWORD), ("window", ctypes.c_void_p), ("id", wt.UINT), ("guid", ctypes.c_byte * 16)]


def icon_area(own):
    named, rect = Identifier(ctypes.sizeof(Identifier), tray(own), 1), wt.RECT()
    return (rect.left, rect.top, rect.right, rect.bottom) if shell.Shell_NotifyIconGetRect(ctypes.byref(named), ctypes.byref(rect)) >= 0 else None


def work_area():
    rect = wt.RECT()
    user.SystemParametersInfoW(0x30, 0, ctypes.byref(rect), 0)
    return rect.left, rect.top, rect.right, rect.bottom


def picture(name, box):
    from PIL import ImageGrab
    ImageGrab.grab(box, all_screens=True).save(out / f"{name}.png")


def click_icon(own):
    user.PostMessageW(tray(own), 0x8001, 0, 1 << 16 | 0x400)


def opening(own):
    """From the click until the window is there, in milliseconds."""
    began = time.perf_counter()
    click_icon(own)
    at = until(lambda: panel(own))
    return at, (time.perf_counter() - began) * 1000


def there(own):
    """The panel. It closes when another window takes the keyboard, which any program on this computer may do; then it is opened again."""
    for _ in range(5):
        if at := panel(own):
            return at
        note("another window closed the panel")
        time.sleep(0.6)
        opening(own)
        time.sleep(0.6)
    sys.exit("the panel doesn't stay")


def closed(own):
    return until(lambda: panel(own) is None, 5)


def press(x, y):
    old = wt.POINT()
    user.GetCursorPos(ctypes.byref(old))
    user.SetCursorPos(x, y)
    time.sleep(0.15)
    user.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.05)
    user.mouse_event(4, 0, 0, 0, 0)
    time.sleep(0.1)
    user.SetCursorPos(old.x, old.y)


def menu(own, name):
    left, top, right, bottom = icon_area(own) or (*work_area()[2:], *work_area()[2:])
    x, y = (left + right) // 2, (top + bottom) // 2
    user.PostMessageW(tray(own), 0x8001, (y & 0xffff) << 16 | x & 0xffff, 1 << 16 | 0x7b)
    popup = until(lambda: next((at for at, name_, _, seen in windows_of(own.pid) if name_ == "#32768" and seen), None), 5)
    if not popup:
        return note("NO MENU came")
    time.sleep(0.4)
    handle = user.SendMessageW(popup, 0x1e1, 0, 0)
    lines = []
    for at in range(user.GetMenuItemCount(ctypes.c_void_p(handle))):
        text = ctypes.create_unicode_buffer(256)
        user.GetMenuStringW(ctypes.c_void_p(handle), at, text, 256, 0x400)
        lines.append((text.value, hex(user.GetMenuState(ctypes.c_void_p(handle), at, 0x400) & 0xffff)))
    note(f"menu: {lines}")
    box = area(popup)
    picture(name, box)
    note(f"menu's size: {box[2] - box[0]} x {box[3] - box[1]}")
    user.PostMessageW(tray(own), 0x100, 0x1b, 0)
    if not until(lambda: not any(name_ == "#32768" and seen for _, name_, _, seen in windows_of(own.pid)), 3):
        user.PostMessageW(tray(own), 0x1f, 0, 0)
        note("the menu needed WM_CANCELMODE to go")


# What it costs.

class Counters(ctypes.Structure):
    _fields_ = [("size", wt.DWORD), ("faults", wt.DWORD), *((name, ctypes.c_size_t) for name in ("peak", "working", "a", "b", "c", "d", "pagefile", "peak_pagefile", "private"))]


def cost(own):
    handle = kernel.OpenProcess(0x1000 | 0x10, 0, own.pid)
    held, times = Counters(ctypes.sizeof(Counters)), [ctypes.c_ulonglong() for _ in range(4)]
    psapi.GetProcessMemoryInfo(ctypes.c_void_p(handle), ctypes.byref(held), held.size)
    kernel.GetProcessTimes(ctypes.c_void_p(handle), *(ctypes.byref(one) for one in times))
    cycles = ctypes.c_ulonglong()
    kernel.QueryProcessCycleTime(ctypes.c_void_p(handle), ctypes.byref(cycles))
    kernel.CloseHandle(ctypes.c_void_p(handle))
    return {"working_MB": round(held.working / 2**20, 1), "private_MB": round(held.private / 2**20, 1), "peak_MB": round(held.peak / 2**20, 1), "cpu_ms": (times[2].value + times[3].value) / 1e4, "cycles_M": round(cycles.value / 1e6, 1)}


def children(own):
    told = subprocess.run(["powershell", "-NoProfile", "-Command", f"Get-CimInstance Win32_Process -Filter 'ParentProcessId={own.pid}' | ForEach-Object {{ \"$($_.Name) $($_.CommandLine -replace '^\"[^\"]*\"','')\" }}"], capture_output=True, text=True, check=True).stdout
    return told.split("\n")[:-1]


def look():
    own = start()
    at = until(lambda: panel(own))
    note(f"panel came: {bool(at)}")
    time.sleep(1.5)
    icon, box, free = icon_area(own), area(there(own)), work_area()
    note(f"icon: {None if icon is None else (icon[2] - icon[0], icon[3] - icon[1])}; it lies below the free screen: {icon is not None and icon[1] >= free[3]}")
    note(f"panel: {box[2] - box[0]} x {box[3] - box[1]}, {free[2] - box[2]} from the right and {free[3] - box[3]} from the lower end of the free screen; middle of it to middle of the icon: {None if icon is None else (box[0] + box[2] - icon[0] - icon[2]) // 2}")
    picture("first", (box[0] - 20, box[1] - 20, free[2], free[3] + 60))
    menu(own, "menu")
    time.sleep(0.5)
    note(f"panel after the menu: {bool(panel(own))}")
    if not panel(own):
        opening(own)
        time.sleep(0.6)
    click_icon(own)
    note(f"a click closes it: {bool(closed(own))}")
    time.sleep(0.6)
    again, took = opening(own)
    time.sleep(0.8)
    note(f"a click opens it: {bool(again)}, at the same place: {area(panel(own)) == box}")
    log.write(f"opened in {took:.0f} ms\n")
    second = start(name="second")
    ended(second, "a second start")
    click_icon(own)
    closed(own)
    time.sleep(0.6)
    ended(start(name="third"), "a second start while the panel is closed")
    note(f"it opened the panel: {bool(until(lambda: panel(own), 5))}")
    time.sleep(0.8)
    ended(start(["--startup"], name="fourth"), "a second start at sign-in")
    # The title bar, right of the name.
    held = area(there(own))
    old = wt.POINT()
    user.GetCursorPos(ctypes.byref(old))
    x, y = (held[0] + held[2]) // 2, held[1] + 22
    user.SetCursorPos(x, y)
    time.sleep(0.2)
    user.mouse_event(2, 0, 0, 0, 0)
    for step in range(1, 21):
        time.sleep(0.015)
        user.SetCursorPos(x - 15 * step, y - 10 * step)
    time.sleep(0.1)
    user.mouse_event(4, 0, 0, 0, 0)
    time.sleep(0.4)
    user.SetCursorPos(old.x, old.y)
    moved = area(panel(own)) if panel(own) else None
    note(f"dragged by {None if moved is None else (moved[0] - held[0], moved[1] - held[1])}")
    click_icon(own)
    closed(own)
    time.sleep(0.6)
    opening(own)
    time.sleep(0.8)
    note(f"it opens where it was put: {panel(own) is not None and area(panel(own)) == moved}")
    note(f"status: {json.dumps(ask('status'), sort_keys=True)}")
    # What Windows says when somebody signs out: may it end, and that it ends.
    answers = []
    for at, _, title, _ in windows_of(own.pid):
        result = ctypes.c_size_t()
        if user.SendMessageTimeoutW(at, 0x11, 0, -0x80000000, 2, 5000, ctypes.byref(result)):
            answers.append(result.value)
    note(f"may the session end: {set(answers)}")
    began = time.perf_counter()
    for at, _, title, _ in windows_of(own.pid):
        user.SendMessageTimeoutW(at, 0x16, 1, -0x80000000, 2, 5000, None)
    ended(own, "after the end of the session it")
    log.write(f"ended in {(time.perf_counter() - began) * 1000:.0f} ms\n")
    for path in sorted(data.rglob("*")):
        if path.is_file():
            note(f"file {path.relative_to(data).as_posix()}: " + (path.read_text(encoding="utf-8", errors="replace") if path.suffix == ".json" else "there"))


def settings():
    saves = data / "local" / "BattlePlan" / "captures"
    saves.mkdir(parents=True)
    for path in sorted(pathlib.Path(os.environ["MADE"]).glob("*.battleplan")):
        shutil.copyfile(path, saves / path.name)
        os.utime(saves / path.name, (1_766_000_000, 1_766_000_000))
    before = {path.name: path.read_bytes() for path in saves.glob("*.battleplan")}
    own = start()
    until(lambda: panel(own))
    began = time.perf_counter()
    time.sleep(2)
    box = area(there(own))
    scale = user.GetDpiForWindow(ctypes.c_void_p(there(own))) / 96
    picture("main", box)
    for name, right in (("settings", 30), ("list", 65)):
        # The two buttons in the foot, as in scenes.py.
        press(int(box[2] - right * scale), int(box[3] - 24 * scale))
        time.sleep(1.5)
        now = area(there(own))
        note(f"{name}: {now[2] - now[0]} x {now[3] - now[1]}")
        picture(name, now)
        press(int(now[0] + 24 * scale), int(now[1] + 60 * scale))
        time.sleep(1)
        box = area(there(own))
    # A minute after the start without a game the finished recordings are packed.
    changed = until(lambda: any((saves / name).is_file() and (saves / name).read_bytes() != original for name, original in before.items()), 90 - (time.perf_counter() - began), 0.5)
    time.sleep(8)
    note(f"packed: {bool(changed)}")
    for path in sorted(saves.rglob("*")):
        if path.is_file():
            note(f"{path.relative_to(saves).as_posix()}: another than before {path.read_bytes() != before.get(path.name)}, dated {int(path.stat().st_mtime)}")
            log.write(f"  {len(before.get(path.name, b''))} to {path.stat().st_size} bytes\n")
    shutil.copytree(saves, out / "recordings")
    close(own)
    if not changed:
        raise AssertionError("No recording was packed. MADE needs a fresh, unpacked recording from this build.")


def rest():
    own = start()
    ask("status")
    answers = (time.perf_counter() - own.began) * 1000
    until(lambda: panel(own))
    shows = (time.perf_counter() - own.began) * 1000
    log.write(json.dumps({"pipe_ms": round(answers), "panel_ms": round(shows)}) + "\n")
    time.sleep(3)
    click_icon(own)
    closed(own)
    took = []
    for _ in range(5):
        time.sleep(0.7)
        took.append(round(opening(own)[1], 1))
        time.sleep(0.7)
        click_icon(own)
        closed(own)
    # A second picture for the hidden window waits up to a second; no other scene sees that.
    note(f"a click shows it within a tenth of a second, three times of five at least: {sorted(took)[2] < 100}")
    time.sleep(8)
    first = cost(own)
    time.sleep(20)
    second = cost(own)
    log.write(json.dumps({"open_ms": took, "after": second, "twenty_seconds": {"cpu_ms": second["cpu_ms"] - first["cpu_ms"], "cycles_M": round(second["cycles_M"] - first["cycles_M"], 1)}}) + "\n")
    note(f"other programs of it: {children(own)}")
    close(own)
    print((out / "log.txt").read_text(encoding="utf-8"))


def relay(stop):
    """The usual name of the pipe for as long as the Rust command line asks: what comes goes on to ours. The run of the Rust recorder before has noted that name."""
    name = (out.parent / "usual-name.txt").read_text(encoding="utf-8")
    while not stop.is_set():
        line = kernel.CreateNamedPipeW(ctypes.c_wchar_p(name), 3, 8, 255, 65536, 65536, 0, None)
        kernel.ConnectNamedPipe(ctypes.c_void_p(line), None)

        def read(count):
            got = b""
            while len(got) < count:
                part, many = ctypes.create_string_buffer(count - len(got)), wt.DWORD()
                if not kernel.ReadFile(ctypes.c_void_p(line), part, count - len(got), ctypes.byref(many), None):
                    return None
                got += part.raw[:many.value]
            return got

        while (head := read(4)) is not None:
            answer = json.dumps(talk(MARK, json.loads(read(struct.unpack("<I", head)[0])))).encode()
            whole, many = struct.pack("<I", len(answer)) + answer, wt.DWORD()
            kernel.WriteFile(ctypes.c_void_p(line), whole, len(whole), ctypes.byref(many), None)
        kernel.CloseHandle(ctypes.c_void_p(line))


def commands():
    own = start(["--startup"])
    ask("status")
    stop = threading.Event()
    if kind == "ours":
        threading.Thread(target=relay, args=(stop,), daemon=True).start()
        time.sleep(0.5)
    else:
        (out.parent / "usual-name.txt").write_text(endpoint(), encoding="utf-8")
    env = {**os.environ, "LOCALAPPDATA": str(data / "local"), "APPDATA": str(data / "roaming"), "BATTLEPLAN_CACHE": str(data / "cache")}
    for words in (["status"], ["settings"], ["settings", "--set", "autoSave=off"], ["settings", "--set", "autoSave=often"], ["settings", "--set", f"saveFolder={data / 'saves'}"], ["settings", "--set", "saveFolder=here"],
                  ["settings", "--set", "nothing=on"], ["settings", "--set", f"gameUserFolder={data / 'user'}"], ["settings", "--campaign", "a65471ca-a1de-4239-976c-b1ea62fd4460=off,new-file"], ["settings", "--campaign", "x=on"], ["stop"], ["stop", "--discard"],
                  ["stop", "--waiting", "none"], ["start", "--timeout", "1"], ["status", "--pretty"], ["status"]):
        done = subprocess.run([cli, "record", *words], capture_output=True, env=env, timeout=60, check=False)
        note(f"cli {' '.join(words)}: {done.returncode} {done.stdout.decode('utf-8', 'replace').strip()}")
    stop.set()
    close(own)


def names():
    before = autostart()
    one, other = start(name="one"), start(mark=MARK + "b", name="other")
    note(f"two beside each other: {ask('status')['ok']} {ask('status', MARK + 'b')['ok']}, panels {bool(until(lambda: panel(one)))} {bool(until(lambda: panel(other)))}, icons {tray(one) is not None} {tray(other) is not None}")
    time.sleep(1)
    # The recorder looks at the file after each change, while the next one puts a new file in its place. Wine refuses that now and then.
    changes = [ask("settings", set={"autoSave": "on" if turn % 2 else "off"}) for turn in range(200)]
    note(f"settings changed 200 times in a row, refused: {sum(not one['ok'] for one in changes)}")
    said = ask("settings", set={"startWithWindows": "on"})
    added = [row for row in autostart() if row not in before]
    note(f"start with Windows: {said['result']['settings']['startWithWindows'] if said['ok'] else said}, the other says {ask('status', MARK + 'b')['result']['settings']['startWithWindows']}; new in the registry: {[(name, value.replace(str(program), 'PROGRAM')) for name, value in added]}")
    said = ask("settings", set={"startWithWindows": "off"})
    note(f"and off: {said['result']['settings']['startWithWindows'] if said['ok'] else said}, as before: {autostart() == before}")
    ended(start(name="again"), "a second start of the first")
    close(one)
    note(f"the other goes on: {ask('status', MARK + 'b')['ok']}")
    close(other, MARK + "b")


def led(scene, *, changes_startup=False):
    """A scene, and whatever it leaves behind is taken away."""
    if changes_startup:
        entries = autostart()
    try:
        scene()
    finally:
        try:
            for own in running:
                if own.poll() is None:
                    note(f"{own.pid} was left and is ended by its number")
                    own.kill()
                    own.wait()
        finally:
            if changes_startup:
                forget_own_entry()
                note(f"the registry is as before: {autostart() == entries}")


def broken():
    global RUN
    RUN = rf"Software\BattlePlan {MARK}"
    winreg.CreateKey(winreg.HKEY_CURRENT_USER, RUN).Close()

    def breaks():
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN, 0, winreg.KEY_SET_VALUE) as key:
            for name in ("BattlePlan Recorder", OWN_ENTRY, OWN_ENTRY + "b"):
                winreg.SetValueEx(key, name, 0, winreg.REG_SZ, "none")
        return {"ok": False}["result"]

    try:
        led(breaks, changes_startup=True)
    except KeyError:
        left = [name for name, _ in autostart()]
    finally:
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, RUN)
    note(f"left: {left}")
    sys.exit(left != ["BattlePlan Recorder", OWN_ENTRY + "b"])


if scene == "broken":
    broken()
others = nobody_else()
if others:
    sys.exit(f"somebody else's game or recorder runs: {others}")
led({"look": look, "settings": settings, "rest": rest, "commands": commands, "names": names}[scene], changes_startup=scene == "names")
log.close()
