"""Starting and closing the app as a user meets it, ours or the Rust one, each time in a home of its own that is never the user's.

    python start.py times PROGRAM [OTHER] --home FOLDER [--rounds 5] [--file RECORDING] [--fresh] [--cold] [--steps] [--click X,Y]
    python start.py always PROGRAM --home FOLDER --file RECORDING [--each 5]
    python start.py again PROGRAM --home FOLDER --file RECORDING [--each 1]
    python start.py unsaved PROGRAM --home FOLDER [--file RECORDING]
    python start.py asks PROGRAM --home FOLDER --file RECORDING

`times`: milliseconds from the start to the window that can be seen, to a picture in it, to its answer to a click; and from closing to the window being gone and the program having ended. Two
programs take turns. `--cold` throws the program's files out of Windows' cache first, `--steps` prints the program's own steps (BATTLEPLAN_START_STEPS).

`always`: starts the program EACH times in four kinds of home, a new one, a used one, with a recording on the command line, and told by whoever started it to hide its window and to put it on a
screen that is gone. Every start has to show a window with a picture in it, on a screen, to be gone 0.2 s after it was closed, and to end by itself within five seconds. Exit 1 when one doesn't.

`again`: closes the program shortly behind its window and starts it once more in the same home, 0 to 1 s later, with a recording and without one, on two processors and on all. A window has to
stand each time: that of the second one, or that of the first one where it says that it took what the second one brought. The closed one is gone within 0.2 s, and none comes back. Exit 1 when one fails.

`unsaved`: another program holds the files of the settings and of the campaign notes while the app closes with a save under way. Held past ten seconds, the window that hid at the click comes
back without the keyboard and waits as long as the save needs, with no box of the system: let go a second and a half behind ten seconds, both files are written and it ends with 0; held for good,
the window stays up waiting without ending or showing a box. Without a holder, three times in a new home while the game's files are still being read, it is gone at once, shows no box and ends with 0. Exit 1 when one of them fails.

`asks`: takes a widget off a page, minimises the window and closes it, so that the app asks what is to become of the change, and starts it once more, without a recording and with one. The window
with the question comes up and to the front within a second, and once only: minimised again while the second start still waits, it stays so. Exit 1 when not.

Run it with nobody else's window in the way: it looks at the window's own picture (PrintWindow), so it may lie behind others."""
import argparse, ctypes as C, json, msvcrt, os, pathlib, shutil, statistics, subprocess, sys, time
from ctypes import wintypes as W

user, gdi, kernel, dwm = C.WinDLL("user32"), C.WinDLL("gdi32"), C.WinDLL("kernel32"), C.WinDLL("dwmapi")
H = W.HWND
for call, back, takes in (
    (user.GetWindowThreadProcessId, W.DWORD, [H, C.POINTER(W.DWORD)]), (user.IsWindowVisible, W.BOOL, [H]), (user.IsWindow, W.BOOL, [H]), (user.GetWindowRect, W.BOOL, [H, C.POINTER(W.RECT)]),
    (user.PrintWindow, W.BOOL, [H, W.HDC, W.UINT]), (user.GetDC, W.HDC, [H]), (user.ReleaseDC, C.c_int, [H, W.HDC]), (user.PostMessageW, W.BOOL, [H, W.UINT, C.c_void_p, C.c_void_p]),
    (user.MonitorFromRect, W.HANDLE, [C.POINTER(W.RECT), W.DWORD]), (gdi.CreateCompatibleDC, W.HDC, [W.HDC]), (gdi.CreateCompatibleBitmap, W.HBITMAP, [W.HDC, C.c_int, C.c_int]),
    (gdi.SelectObject, W.HGDIOBJ, [W.HDC, W.HGDIOBJ]), (gdi.DeleteObject, W.BOOL, [W.HGDIOBJ]), (gdi.DeleteDC, W.BOOL, [W.HDC]), (gdi.GetDIBits, C.c_int, [W.HDC, W.HBITMAP, W.UINT, W.UINT, C.c_void_p, C.c_void_p, W.UINT]),
    (user.IsIconic, W.BOOL, [H]), (user.ShowWindowAsync, W.BOOL, [H, C.c_int]), (user.GetForegroundWindow, H, []), (user.GetClassNameW, C.c_int, [H, W.LPWSTR, C.c_int]), (user.GetDlgItemTextW, W.UINT, [H, C.c_int, W.LPWSTR, C.c_int]),
    (dwm.DwmGetWindowAttribute, C.c_long, [H, W.DWORD, C.c_void_p, W.DWORD]), (kernel.CreateFileW, C.c_void_p, [C.c_wchar_p, W.DWORD, W.DWORD, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]), (kernel.CloseHandle, W.BOOL, [C.c_void_p]),
    (kernel.CreateProcessW, W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD, C.c_void_p, W.LPCWSTR, C.c_void_p, C.c_void_p]), (kernel.WaitForSingleObject, W.DWORD, [C.c_void_p, W.DWORD]),
    (kernel.GetExitCodeProcess, W.BOOL, [C.c_void_p, C.POINTER(W.DWORD)]), (kernel.TerminateProcess, W.BOOL, [C.c_void_p, W.UINT]),
    (kernel.CreateJobObjectW, C.c_void_p, [C.c_void_p, W.LPCWSTR]), (kernel.SetInformationJobObject, W.BOOL, [C.c_void_p, C.c_int, C.c_void_p, W.DWORD]), (kernel.AssignProcessToJobObject, W.BOOL, [C.c_void_p, C.c_void_p]), (kernel.ResumeThread, W.DWORD, [C.c_void_p]),
): call.restype, call.argtypes = back, takes
user.SetProcessDPIAware()
Each = C.WINFUNCTYPE(W.BOOL, H, W.LPARAM)
CLOAKED, WHOLE_CONTENT, CLOSE, ENDS_AFTER, MOST_MEMORY = 14, 2, 0x10, 12.0, 8 << 30
GONE_WITHIN = 200   # milliseconds from the click that closes until no window of the program can be seen
CLOSES_WITHIN = 5000   # milliseconds, also on a computer where a hundred others compute; it took ten thousand while a map was being read


def window_of(pid):
    """The program's window, once a person could see it: visible, not cloaked, on a screen, and no box of the system."""
    found = []

    def look(h, _):
        owner, area, cloaked, name = W.DWORD(), W.RECT(), W.DWORD(), C.create_unicode_buffer(64)
        user.GetWindowThreadProcessId(h, C.byref(owner))
        if owner.value != pid or not user.IsWindowVisible(h) or not user.GetWindowRect(h, C.byref(area)) or area.right - area.left <= 300: return True
        if user.GetClassNameW(h, name, 64) and name.value == BOX: return True
        dwm.DwmGetWindowAttribute(h, CLOAKED, C.byref(cloaked), 4)
        if cloaked.value or not user.MonitorFromRect(C.byref(area), 0): return True
        found.append(h)
        return False
    user.EnumWindows(Each(look), 0)
    return found[0] if found else None


def picture_of(h):
    area = W.RECT(); user.GetWindowRect(h, C.byref(area)); wide, high = area.right - area.left, area.bottom - area.top
    screen = user.GetDC(None); memory = gdi.CreateCompatibleDC(screen); bitmap = gdi.CreateCompatibleBitmap(screen, wide, high); before = gdi.SelectObject(memory, bitmap)
    user.PrintWindow(h, memory, WHOLE_CONTENT); gdi.SelectObject(memory, before)
    head, out = (C.c_int32 * 10)(40, wide, -high, 1 | 32 << 16), C.create_string_buffer(wide * high * 4)
    gdi.GetDIBits(memory, bitmap, 0, high, out, head, 0); gdi.DeleteObject(bitmap); gdi.DeleteDC(memory); user.ReleaseDC(None, screen)
    return wide, high, out.raw


def is_drawn(shot):
    """More than a plain colour: something of the interface."""
    wide, high, texels = shot
    return len({texels[(y * wide + x) * 4:(y * wide + x) * 4 + 3] for y in range(60, high - 20, 11) for x in range(20, wide - 20, 7)}) > 12


def around(shot, x, y):
    wide, high, texels = shot
    return b"".join(texels[(row * wide + max(x - 60, 0)) * 4:(row * wide + min(x + 400, wide)) * 4] for row in range(max(y - 300, 0), min(y + 20, high), 3))


def out_of_the_cache(folder):
    """Opening a file without the cache throws its pages out, where no other program has them mapped."""
    for path in folder.iterdir():
        if path.suffix.lower() in (".exe", ".dll"):
            held = kernel.CreateFileW(str(path), 0x80000000, 7, None, 3, 0x20000000, None)
            if held not in (None, C.c_void_p(-1).value): kernel.CloseHandle(held)


class StartUp(C.Structure):
    _fields_ = [("size", W.DWORD), ("reserved", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR), *((n, W.DWORD) for n in ("x", "y", "wide", "high", "columns", "rows", "fill", "flags")), ("show", W.WORD), ("more", W.WORD), ("bytes", C.c_void_p), *((n, W.HANDLE) for n in ("input", "output", "error"))]


class Program:
    """A program that was started, by CreateProcess itself: whoever starts one can say things to its windows that `subprocess` has no word for."""

    def __init__(self, path, words, env, said, is_far_away, processors=0):
        handle = msvcrt.get_osfhandle(said.fileno()); os.set_handle_inheritable(handle, True)
        told = StartUp(flags=0x100, output=handle, error=handle); told.size = C.sizeof(told)
        if is_far_away: told.flags |= 0x1 | 0x4; told.show = 0; told.x = told.y = 0x100000000 - 30000   # hidden, and far to the left of and above every screen
        line = C.create_unicode_buffer(" ".join(f'"{word}"' for word in (path, *words))); block = C.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in env.items()) + "\0"); got = (C.c_uint64 * 3)()
        # It holds 8 GB at most and ends with this program, whatever it does: one that leaked has taken a whole computer down.
        self.job = kernel.CreateJobObjectW(None, None); limits = (C.c_uint64 * 18)(); limits[2] = 0x100 | 0x800 | 0x2000; limits[14] = MOST_MEMORY
        if processors: limits[2] |= 0x10; limits[6] = (1 << processors) - 1
        kernel.SetInformationJobObject(self.job, 9, limits, C.sizeof(limits))
        self.began = time.perf_counter_ns()
        if not kernel.CreateProcessW(str(path), line, None, None, True, 0x404, block, str(path.parent), C.byref(told), got): raise C.WinError(kernel.GetLastError())
        self.process, thread, self.pid = got[0], got[1], got[2] & 0xffffffff
        kernel.AssignProcessToJobObject(self.job, self.process); kernel.ResumeThread(thread); kernel.CloseHandle(thread)

    def now(self): return (time.perf_counter_ns() - self.began) / 1e6

    def code(self):
        """None while it runs."""
        code = W.DWORD()
        if kernel.WaitForSingleObject(self.process, 0) != 0: return None
        kernel.GetExitCodeProcess(self.process, C.byref(code)); return code.value

    def kill(self): kernel.TerminateProcess(self.process, 1); kernel.WaitForSingleObject(self.process, 5000)


def surroundings(home):
    for folder in ("local", "roaming", "cache"): (home / folder).mkdir(parents=True, exist_ok=True)
    return {**os.environ, "LOCALAPPDATA": str(home / "local"), "APPDATA": str(home / "roaming"), "BATTLEPLAN_CACHE": str(home / "cache"), "SDL_AUDIO_DRIVER": "dummy"}


def start(program, home, words=(), cold=False, steps=False, click=None, is_far_away=False, within=25.0, shot_to=None):
    program, home = pathlib.Path(program).resolve(), pathlib.Path(home).resolve(); env = surroundings(home)
    if steps: env["BATTLEPLAN_START_STEPS"] = "1"
    if cold: out_of_the_cache(program.parent)
    got = dict.fromkeys(("window", "picture", "click", "gone", "ended")); got["said"] = []
    with open(home / "said.txt", "wb") as said:
        running = Program(program, words, env, said, is_far_away); h = shot = None
        while running.now() < within * 1000 and running.code() is None:
            h = h or window_of(running.pid)
            if h is None: time.sleep(0.002); continue
            if got["window"] is None: got["window"] = running.now()
            shot = picture_of(h)
            if is_drawn(shot): got["picture"] = running.now(); break
        if shot and shot_to:
            from PIL import Image
            Image.frombuffer("RGB", shot[:2], shot[2], "raw", "BGRX", 0, 1).save(shot_to)
        if got["picture"] is not None and click:
            x, y = click; y = y if y >= 0 else shot[1] + y; before, at, clicked = around(shot, x, y), y << 16 | x, running.now()
            for message, held in ((0x200, 0), (0x201, 1), (0x202, 0)): user.PostMessageW(h, message, held, at)
            while running.now() < clicked + 5000:
                if around(picture_of(h), x, y) != before: got["click"] = running.now(); break
        time.sleep(0.7)
        if h:
            closing = time.perf_counter(); user.PostMessageW(h, CLOSE, 0, 0)
            while time.perf_counter() - closing < ENDS_AFTER:
                passed = (time.perf_counter() - closing) * 1000
                if got["gone"] is None and not (user.IsWindow(h) and user.IsWindowVisible(h)): got["gone"] = passed
                if running.code() is not None: got["ended"] = passed; got["gone"] = got["gone"] or passed; break
                time.sleep(0.002)
        got["code"] = running.code()
        if got["code"] is None: running.kill()
    for line in open(home / "said.txt", encoding="utf-8", errors="replace"):
        if line.startswith("step "): _, at, name = line.split(" ", 2); got["said"].append(((int(at) - running.began) / 1e6, name.strip()))
        elif line.strip(): got["said"].append((None, line.strip()[:200]))
    return got


PARTS = ("window", "picture", "click", "gone", "ended")
def told(got): return "  ".join(f"{part} {'none' if got[part] is None else round(got[part]):>5}" for part in PARTS if part != "click" or got[part] is not None) + f"  code {got['code']}"


def times(o):
    programs, all_of = [p for p in (o.program, o.other) if p], {}
    for n in range(1, o.rounds + 1):
        for k, program in enumerate(programs):
            home = pathlib.Path(o.home) / f"times-{k}"
            if o.fresh: shutil.rmtree(home, ignore_errors=True)
            got = start(program, home, [o.file] if o.file else [], o.cold, o.steps, tuple(map(int, o.click.split(","))) if o.click else None, within=o.within, shot_to=o.shot and o.shot.replace("#", f"{k}-{n}"))
            all_of.setdefault(program, []).append(got); print(f"{'ABCD'[k]} {n}: {told(got)}", flush=True)
            last = 0.0
            for at, name in got["said"]:
                if at is None: print("      !", name)
                elif o.steps: print(f"    {at:8.1f} {at - last:+8.1f}  {name}"); last = at
    for k, (program, rows) in enumerate(all_of.items()):
        print(f"{'ABCD'[k]} median (least, most) of {len(rows)}:", "  ".join(f"{part} {'MISSING' if any(r[part] is None for r in rows) else '%.0f (%.0f, %.0f)' % (statistics.median(r[part] for r in rows), min(r[part] for r in rows), max(r[part] for r in rows))}" for part in PARTS if part != "click" or o.click), " ", program)
    return 0


def always(o):
    bad, home = 0, pathlib.Path(o.home)
    for kind in ("new", "used", "recording", "far away"):
        for n in range(1, o.each + 1):
            own = home / kind.replace(" ", "-")
            if kind == "new" or n == 1: shutil.rmtree(own, ignore_errors=True)
            if kind == "used" and n == 1: start(o.program, own, within=o.within)
            got = start(o.program, own, [o.file] if kind == "recording" else [], is_far_away=kind == "far away", within=o.within); is_well = got["picture"] is not None and got["ended"] is not None and got["ended"] < CLOSES_WITHIN and got["code"] == 0 and got["gone"] is not None and got["gone"] <= GONE_WITHIN; bad += not is_well
            print(f"{'PASS' if is_well else 'FAIL'} {kind} {n}: {told(got)}", *(name for at, name in got["said"] if at is None), flush=True)
    print(f"{bad} of {4 * o.each} starts had no window with a picture, or weren't gone or didn't end in time")
    return 1 if bad else 0


GAPS, STAYS = (0.0, 0.1, 0.3, 0.7, 1.0), (0.2, 0.4, 1.5)   # seconds from closing to the second start, and from the first window to closing it


def again_once(o, home, words, processors, stays, gap):
    """What went wrong, or nothing, and what was seen."""
    program, env = pathlib.Path(o.program).resolve(), surroundings(home)
    with open(home / "first.txt", "wb") as one, open(home / "second.txt", "wb") as two:
        first = Program(program, words, env, one, False, processors); second = None
        try:
            while (h := window_of(first.pid)) is None and first.now() < o.within * 1000 and first.code() is None: time.sleep(0.002)
            if h is None: return "the first start had no window", ""
            time.sleep(stays); closing = time.perf_counter(); user.PostMessageW(h, CLOSE, 0, 0); passed = lambda: (time.perf_counter() - closing) * 1000
            gone = ended = came = stood = None; back = []; whose = ""
            while passed() < o.within * 1000:
                if second is None and passed() >= gap * 1000: second = Program(program, words, env, two, False, processors)
                old = window_of(first.pid)
                if gone is None and old is None: gone = passed()
                if gone is not None and old is not None and (not back or passed() - back[-1] > 50): back.append(passed())
                if ended is None and first.code() is not None: ended = passed()
                if second is not None:
                    new = window_of(second.pid)
                    # The first one's window counts once the second one has ended with the word that it was taken.
                    now = "the second" if new else "the first" if old and gone is not None and second.code() == 0 else ""
                    if now != whose: whose, came = now, passed()
                    if whose and passed() - came > 1000: stood = came; break
                    if not whose and second.code() is not None and ended is not None: break
                time.sleep(0.002)
            boxes = [text for held in (first, second) if held for _, text in boxes_of(held.pid)]
            seen = f"gone {gone and round(gone)}  ended {ended and round(ended)}  window of {whose or 'nobody'} {stood and round(stood)}  second's code {second and second.code()}  back {len(back)} times" + (f", first after {back[0]:.0f}" if back else "")
            if stood is None: return "SWALLOWED: no window stands" + (f", a box says {boxes[0][:200]!r}" if boxes else ", and nobody says why"), seen
            if gone is None or gone > GONE_WITHIN: return f"the window was not gone within {GONE_WITHIN} ms", seen
            if back and whose == "the second": return "the closed window came back", seen
            return "", seen
        finally:
            for held in (first, second):
                if held is None: continue
                h = window_of(held.pid)
                if h: user.PostMessageW(h, CLOSE, 0, 0)
                kernel.WaitForSingleObject(held.process, 5000)
                if held.code() is None: held.kill()


def again(o):
    bad = count = 0; folder = pathlib.Path(o.home).resolve()
    for processors in (2, 0):
        for kind in ("nothing", "recording"):
            for n in range(o.each):
                for k, gap in enumerate(GAPS):
                    # Every other one in a new home, where the first save is still under way.
                    home = folder / f"again-{kind}"; is_new = count % 2 == 0; stays = STAYS[count % len(STAYS)]
                    if is_new: shutil.rmtree(home, ignore_errors=True)
                    wrong, seen = again_once(o, home, [str(pathlib.Path(o.file).resolve())] if kind == "recording" else [], processors, stays, gap)
                    count += 1; bad += bool(wrong); print(f"{'FAIL' if wrong else 'PASS'} {kind}, {processors or 'all'} processors, {'new' if is_new else 'used'} home, closed after {stays}, again after {gap}: {seen}  {wrong}", flush=True)
    print(f"{bad} of {count} second starts went wrong")
    return 1 if bad else 0


DEADLINE, BOX, BOX_TEXT, LATE = 10.0, "#32770", 0xffff, "stopped waiting at its closing deadline for"   # settings.app.FINISH_SECONDS; the class of the system's boxes and the number of the text in one
SAVED = ("settings", "campaign-notes")


def boxes_of(pid):
    found = []

    def look(h, _):
        owner, name, text = W.DWORD(), C.create_unicode_buffer(64), C.create_unicode_buffer(2000)
        user.GetWindowThreadProcessId(h, C.byref(owner))
        if owner.value == pid and user.IsWindowVisible(h) and user.GetClassNameW(h, name, 64) and name.value == BOX: user.GetDlgItemTextW(h, BOX_TEXT, text, 2000); found.append((h, text.value))
        return True
    user.EnumWindows(Each(look), 0)
    return found


def light_scheme(program, env, change):
    args = ["--set", "appearance.scheme=Light"] if change else ["--match", "appearance.scheme"]
    said = subprocess.run([program, "app", "settings", *args], env={**env, "BATTLEPLAN_CLI_SHIM": "1"},
                          capture_output=True, timeout=15)
    if said.returncode:
        return False
    result = json.loads(said.stdout)["result"]
    return any(row["name"] == "appearance.scheme" and row["value"] == "Light" for row in result["settings"])


def check_saved(o, home, data, env):
    settings = json.loads((data / "settings.json").read_text(encoding="utf-8"))["document"]
    if settings["appearance"]["scheme"] != "Light":
        raise AssertionError("The change to Light did not reach settings.json")
    if o.file and not (data / "campaign-notes.json").is_file():
        raise AssertionError("The campaign notes were not saved")
    with open(home / "reopened.txt", "wb") as said:
        reopened = Program(pathlib.Path(o.program).resolve(), [], env, said, False)
        try:
            if not until(lambda: window_of(reopened.pid), o.within) or not light_scheme(o.program, env, False):
                raise AssertionError("A fresh process did not read Light")
        finally:
            h = window_of(reopened.pid)
            if h:
                user.PostMessageW(h, CLOSE, 0, 0)
            if not until(lambda: reopened.code() is not None, o.within):
                reopened.kill()


def unsaved_once(o, kind, held_for):
    """What became of the window, any system box, the exit and the files on disk."""
    home = pathlib.Path(o.home).resolve() / f"unsaved-{kind.replace(' ', '-')}"; shutil.rmtree(home, ignore_errors=True); data = home / "roaming" / "BattlePlan"
    env = surroundings(home); data.mkdir(parents=True, exist_ok=True)
    held = [open(data / f"{name}.lock", "a+b") for name in SAVED] if held_for else []
    for one in held: one.seek(0); msvcrt.locking(one.fileno(), msvcrt.LK_NBLCK, 1)
    wait_limit = DEADLINE + 4.0 if held_for > DEADLINE + 20 else DEADLINE + 15.0
    with open(home / "said.txt", "wb") as said:
        running = Program(pathlib.Path(o.program).resolve(), [str(pathlib.Path(o.file).resolve())] if o.file else [], env, said, False); h = None
        while running.now() < o.within * 1000 and running.code() is None and h is None: h = window_of(running.pid); time.sleep(0.01)
        # A first start saves by itself within a second of its window.
        if not held_for:
            try:
                if not h or not light_scheme(o.program, env, True):
                    raise AssertionError("The first window did not take the change to Light")
            except BaseException:
                if running.code() is None:
                    running.kill()
                raise
        time.sleep(1.5); closing = time.perf_counter(); box = gone = back = None; had_focus_gone = stole_focus = False
        if h: user.PostMessageW(h, CLOSE, 0, 0)
        while running.code() is None and (passed := time.perf_counter() - closing) < wait_limit:
            if held and passed > held_for:
                for one in held: one.close()
                held = []
            seen = window_of(running.pid)
            if gone is None and seen is None:
                gone = passed * 1000
                had_focus_gone = h is not None and user.GetForegroundWindow() == h
            elif gone is not None and back is None and seen is not None:
                back = passed * 1000
                stole_focus = (not had_focus_gone) and user.GetForegroundWindow() == seen
            for at, text in boxes_of(running.pid):
                box = box or (passed, text)
                if passed > box[0] + 0.5: user.PostMessageW(at, CLOSE, 0, 0)
            time.sleep(0.01)
        ended, code = time.perf_counter() - closing, running.code()
        if code is None: running.kill()
    for one in held: one.close()
    if not held_for and code == 0:
        check_saved(o, home, data, env)
    return gone, back, stole_focus, box, ended, code, [name for name in SAVED if (data / f"{name}.json").exists()]


def unsaved(o):
    bad = 0
    for kind, held_for in (*[("by nobody", 0)] * 3, ("past ten seconds", DEADLINE + 1.5), ("for good", 1e9)):
        gone, back, stole_focus, box, ended, code, written = unsaved_once(o, kind, held_for)
        hid_fast = gone is not None and gone <= GONE_WITHIN
        returned_quiet = back is not None and back >= (DEADLINE - 1.5) * 1000 and not stole_focus
        if not held_for:
            is_well = code == 0 and box is None and back is None and ended * 1000 < CLOSES_WITHIN
        elif held_for < DEADLINE + 20:
            is_well = hid_fast and returned_quiet and box is None and code == 0 and len(written) == len(SAVED)
        else:
            is_well = hid_fast and returned_quiet and box is None and code is None
        bad += not is_well
        print(f"{'PASS' if is_well else 'FAIL'} held {kind}: gone {gone and round(gone)}, back {back and round(back)} (stole_focus {stole_focus}), ended after {ended * 1000:.0f} with {code}, written {written}, box {box and (round(box[0] * 1000), box[1][:300])}", flush=True)
    print(f"{bad} of 5 closings broke the closing rule")
    return 1 if bad else 0


TAKES_A_WIDGET_OFF = (("app", "show", "page:research"), ("app", "click", "Edit Layout"), ("app", "click", "Configure Active Research"), ("app", "click", "Remove Widget"))
FRONT_WITHIN, MINIMISED = 1000, 6   # milliseconds from the second start until the question is in front; ShowWindow's word


def until(true, seconds):
    end = time.perf_counter() + seconds
    while not true() and time.perf_counter() < end: time.sleep(0.005)
    return bool(true())


def asks_once(o, home, words):
    """What went wrong, or nothing, and what was seen."""
    program, env, file = pathlib.Path(o.program).resolve(), surroundings(home), str(pathlib.Path(o.file).resolve())
    with open(home / "first.txt", "wb") as one, open(home / "second.txt", "wb") as two:
        first = Program(program, [file], env, one, False); second = None
        try:
            if not until(lambda: window_of(first.pid) or first.code() is not None, o.within) or first.code() is not None: return "the first start had no window", ""
            h = window_of(first.pid)
            for command in TAKES_A_WIDGET_OFF:
                # The recording may still be opening, and then there is no such page yet.
                for _ in range(20):
                    said = subprocess.run([str(program), *command], env={**env, "BATTLEPLAN_CLI_SHIM": "1"}, capture_output=True, timeout=90)
                    if said.returncode == 0: break
                    time.sleep(1)
                else: return f"{' '.join(command)}: {(said.stdout + said.stderr)[-300:]!r}", ""
            user.ShowWindowAsync(h, MINIMISED); until(lambda: user.IsIconic(h), 5); user.PostMessageW(h, CLOSE, 0, 0); time.sleep(1.5)
            if first.code() is not None or not user.IsIconic(h): return "the app didn't stay minimised with its question", ""
            second = Program(program, words, env, two, False); is_up = until(lambda: not user.IsIconic(h) and user.GetForegroundWindow() == h, 5); up = second.now()
            waits = second.code() is None; user.ShowWindowAsync(h, MINIMISED); until(lambda: user.IsIconic(h), 5); is_back = until(lambda: not user.IsIconic(h), 3)
            seen = f"in front after {round(up) if is_up else 'never'}, second start {'waits' if waits else f'ended with {second.code()}'}, came up again {is_back}"
            return "the question didn't come to the front" if not is_up or up > FRONT_WITHIN else "a start that waits takes the keyboard again and again" if is_back else "", seen
        finally:
            for held in (second, first):
                if held and held.code() is None: held.kill()


def asks(o):
    bad = 0
    recording = str(pathlib.Path(o.file).resolve())
    for kind, words in (("nothing", []), ("a recording", [recording]), ("an hour", [recording, "--hour", "0"]), ("a branch", [recording, "--branch", "1"])):
        home = pathlib.Path(o.home).resolve() / f"asks-{kind.replace(' ', '-')}"; shutil.rmtree(home, ignore_errors=True); wrong, seen = asks_once(o, home, words)
        bad += bool(wrong); print(f"{'FAIL' if wrong else 'PASS'} started again with {kind}: {seen}  {wrong}", flush=True)
    return 1 if bad else 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); parts = p.add_subparsers(required=True)
    t = parts.add_parser("times"); t.add_argument("program"); t.add_argument("other", nargs="?"); t.add_argument("--rounds", type=int, default=5); t.add_argument("--click"); t.add_argument("--shot")
    for flag in ("--fresh", "--cold", "--steps"): t.add_argument(flag, action="store_true")
    t.set_defaults(run=times); a = parts.add_parser("always"); a.add_argument("program"); a.add_argument("--each", type=int, default=5); a.set_defaults(run=always); g = parts.add_parser("again"); g.add_argument("program"); g.add_argument("--each", type=int, default=1); g.set_defaults(run=again); u = parts.add_parser("unsaved"); u.add_argument("program"); u.set_defaults(run=unsaved); q = parts.add_parser("asks"); q.add_argument("program"); q.set_defaults(run=asks)
    for one in (t, a, g, u, q): one.add_argument("--home", required=True); one.add_argument("--file"); one.add_argument("--within", type=float, default=25.0)
    o = p.parse_args(); return o.run(o)


if __name__ == "__main__": sys.exit(main())
