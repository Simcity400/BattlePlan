"""ends.py RUST BLOOD: a session that ends, and the window while the app closes, with both programs.

Runs itself on a desktop that nobody sees (../X7/apart.py). Sends the programs' own windows what Windows sends when somebody
signs out, never anything to another window, and reads back what each window says and looks like. Prints what differs and how
much was compared; exits 1 on a difference.
"""
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

APART = Path(__file__).resolve().parent.parent / "X7" / "apart.py"
if "--here" not in sys.argv:
    sys.exit(subprocess.run([sys.executable, str(APART), sys.executable, __file__, *map(os.path.abspath, sys.argv[1:3]), "--here"]).returncode)

rust, blood = sys.argv[1:3]
sides = {"rust": rust, "blood": blood}
bad = compared = 0
user, gdi = ctypes.WinDLL("user32", use_last_error=True), ctypes.WinDLL("gdi32")
handle, text = ctypes.c_void_p, ctypes.c_wchar_p
for name, result, arguments in [
    ("SendMessageW", ctypes.c_ssize_t, [handle, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]),
    ("SendMessageTimeoutW", ctypes.c_ssize_t, [handle, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)]),
    ("FindWindowExW", handle, [handle, handle, text, text]),
    ("IsWindow", wintypes.BOOL, [handle]),
    ("IsWindowVisible", wintypes.BOOL, [handle]),
    ("GetWindowTextW", ctypes.c_int, [handle, ctypes.c_wchar_p, ctypes.c_int]),
    ("GetClassNameW", ctypes.c_int, [handle, ctypes.c_wchar_p, ctypes.c_int]),
    ("GetWindowLongPtrW", ctypes.c_ssize_t, [handle, ctypes.c_int]),
    ("GetClassLongPtrW", ctypes.c_size_t, [handle, ctypes.c_int]),
    ("GetWindowRect", wintypes.BOOL, [handle, ctypes.POINTER(wintypes.RECT)]),
    ("GetWindowThreadProcessId", wintypes.DWORD, [handle, ctypes.POINTER(wintypes.DWORD)]),
    ("ShutdownBlockReasonQuery", wintypes.BOOL, [handle, ctypes.c_wchar_p, ctypes.POINTER(wintypes.DWORD)]),
]:
    call = getattr(user, name)
    call.restype, call.argtypes = result, arguments
QUERY_END, END, CLOSE, GET_FONT = 0x11, 0x16, 0x10, 0x31


def differ(what, want, got):
    global bad, compared
    compared += len(want)
    if want == got:
        return
    bad += 1
    print(f"DIFFERS: {what}")
    for at in range(max(len(want), len(got))):
        if want[at:at + 1] != got[at:at + 1]:
            print(f"   line {at + 1}\n     want {(want[at] if at < len(want) else '(none)')}\n     got  {(got[at] if at < len(got) else '(none)')}")


class Program:
    """A program whose lines are gathered while it runs."""

    def __init__(self, program, *words):
        self.ran = subprocess.Popen([program, *words], env={**os.environ, "__COMPAT_LAYER": "HighDpiAware"}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.lines = []
        self.news = threading.Condition()
        self.reading = threading.Thread(target=self.read, daemon=True)
        self.reading.start()

    def read(self):
        for line in iter(self.ran.stdout.readline, b""):
            with self.news:
                self.lines.append(line.decode("utf-8", "replace").rstrip())
                self.news.notify_all()

    def heard(self, start, count=1, within=60):
        """Waits for so many lines that begin so."""
        with self.news:
            if not self.news.wait_for(lambda: sum(line.startswith(start) for line in self.lines) >= count, within):
                self.lines.append(f"never heard: {start}")

    def order(self, line):
        with self.news:
            before = sum(told.startswith("did " + line) for told in self.lines)
        self.ran.stdin.write((line + "\n").encode())
        self.ran.stdin.flush()
        self.heard("did " + line, before + 1)

    def end(self):
        self.ran.stdin.close()
        try:
            code = self.ran.wait(60)
        except subprocess.TimeoutExpired:
            self.ran.kill()
            code = "never ended"
        self.reading.join(10)
        return self.lines + [f"exit {code}"]


def why(window):
    held, room = ctypes.create_unicode_buffer(1024), wintypes.DWORD(1024)
    return f"reason {held.value!r}" if user.ShutdownBlockReasonQuery(window, held, ctypes.byref(room)) else f"no reason ({ctypes.get_last_error()})"


def session(program):
    ran = Program(program, "session", "BattlePlan (Test) é")
    ran.heard("window ")
    window = int(ran.lines[0].split(" ")[1])
    ran.lines[0] = "window"
    ran.lines.append(described(window, move=False))
    asked = 0

    def query():
        nonlocal asked
        asked += 1
        said = user.SendMessageW(window, QUERY_END, 0, 0)
        ran.heard(f"drafts {asked}")
        ran.lines.append(f"query {said}, {why(window)}")

    def answer(number, drafts):
        ran.order(f"answer {number} {drafts}")
        user.SendMessageW(window, 0, 0, 0)
        ran.order("asks")
        ran.lines.append(why(window))

    query()
    answer(1, "unsaved")
    query()
    answer(2, "clean")
    ran.order("saving Saving “Spain” \U0001f600.")
    query()
    query()
    answer(3, "unsaved")
    answer(4, "unsaved")
    query()
    answer(5, "unknown")
    query()
    answer(6, "clean")
    said = user.SendMessageW(window, END, 0, 0)
    ran.heard("retired")
    ran.lines.append(f"end 0 {said}, {why(window)}")
    ran.order("saving ")
    query()
    said = user.SendMessageW(window, END, 0, 0)
    ran.heard("retired", 2)
    ran.lines.append(f"end 0 {said}, {why(window)}")
    answer(7, "unknown")
    query()
    answer(8, "unknown")
    ran.order("asks")
    over = []
    waiting = threading.Thread(target=lambda: over.append(user.SendMessageW(window, END, 1, 0)))
    waiting.start()
    ran.heard("ends")
    served = ctypes.c_size_t()
    name = ctypes.create_unicode_buffer(100)
    came = user.SendMessageTimeoutW(window, 0x0D, 100, ctypes.addressof(name), 0, 30000, ctypes.byref(served))
    time.sleep(0.5)
    ran.lines.append(f"waits {not over}, meanwhile answers {bool(came)}, {why(window)}")
    ran.order("done")
    waiting.join(60)
    ran.lines.append(f"over {over}, {why(window)}")
    ran.order("asks")
    ran.lines.append(f"close {user.SendMessageW(window, CLOSE, 0, 0)}, a window {user.IsWindow(window)}")
    return ran.end()


def described(window, move=True):
    held, name = ctypes.create_unicode_buffer(1024), ctypes.create_unicode_buffer(256)
    user.GetWindowTextW(window, held, 1024)
    user.GetClassNameW(window, name, 256)
    at = wintypes.RECT()
    user.GetWindowRect(window, ctypes.byref(at))
    facts = [name.value, held.value, hex(user.GetWindowLongPtrW(window, -16) & 0xFFFFFFFF), hex(user.GetWindowLongPtrW(window, -20) & 0xFFFFFFFF), (at.left, at.top, at.right, at.bottom), user.IsWindowVisible(window)]
    if move:
        facts += [user.SendMessageW(window, GET_FONT, 0, 0), user.GetClassLongPtrW(window, -12), user.GetClassLongPtrW(window, -10), user.GetClassLongPtrW(window, -26)]
    return repr(facts)


def label(window):
    """The text inside, which the window itself has to be asked for."""
    held = ctypes.create_unicode_buffer(1024)
    user.SendMessageW(user.FindWindowExW(window, None, "STATIC", None), 0x0D, 1024, ctypes.addressof(held))
    return held.value


def saving(program, words, steps):
    """`steps` are orders, and `look` to describe the window, `gone` to wait until there is none, `never` that there was none."""
    ran = Program(program, "saving", *words)
    window = None
    for step in steps:
        if step == "look":
            until = time.monotonic() + 60
            while time.monotonic() < until and not (window and user.IsWindowVisible(window)):
                window = user.FindWindowExW(None, None, "BattlePlanSaving", None)
                time.sleep(0.02)
            shown = time.monotonic()
            line = user.FindWindowExW(window, None, "STATIC", None)
            ran.lines += [f"window {described(window)}", f"inside {described(line)}", f"says {label(window)!r}", f"close {user.SendMessageW(window, CLOSE, 0, 0)}, a window {user.IsWindow(window)}"]
        elif step.startswith("says "):
            until = time.monotonic() + 30
            while time.monotonic() < until and label(window) != step[5:]:
                time.sleep(0.02)
            ran.lines.append(f"says {label(window)!r}")
        elif step == "over":
            ran.heard("ended")
            until = time.monotonic() + 30
            while time.monotonic() < until and window and user.IsWindow(window):
                time.sleep(0.02)
            ran.lines.append(f"over, a window {user.IsWindow(window) if window else user.FindWindowExW(None, None, 'BattlePlanSaving', None)}")
        elif step == "stays":
            stayed = time.monotonic() - shown
            ran.lines.append(f"stayed for people to read: {3.5 < stayed}")
        else:
            ran.order(step)
    return [line for line in ran.end() if not line.startswith("did ")]


said = {side: session(program) for side, program in sides.items()}
differ("the end of a session", said["rust"], said["blood"])
print("\n".join(said["rust"]) if "--show" in sys.argv else "", end="")
for what, words, steps in [
    ("slow work", ["slow", "BattlePlan (Test) é", "Closing “Spain”"], ["look", "empty", "over"]),
    ("quick work", ["slow", "BattlePlan", "Closing"], ["empty", "over"]),
    ("waiting", ["wait", "BattlePlan"], ["look", "held Saving the theme.", "says Saving the theme.", "held ", "says ", "empty", "over"]),
    ("a notice", ["wait", "BattlePlan", "The theme “é” wasn’t saved.", "More"], ["look", "held ", "says The theme “é” wasn’t saved.\nMore", "empty", "over", "stays"]),
    ("a notice in a hurry", ["wait", "BattlePlan", "One"], ["look", "hurry", "empty", "over"]),
]:
    said = {side: saving(program, words, steps) for side, program in sides.items()}
    differ(what, said["rust"], said["blood"])
print(f"ends: {compared} lines compared, {bad} differences")
sys.exit(bool(bad))
