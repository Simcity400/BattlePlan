"""Plays a file of input to a window that nobody sees: python drive.py SCRIPT PROGRAM [ARGUMENT ..]

The program opens a window titled X7 on a desktop of its own, prints "ready" and then a line for each event. The script
reaches it as the messages Windows itself would send, so both programs of the comparison get the same input:

    key NAME down|up|press       a key by its virtual-key name or character; Shift, Ctrl and Alt count until they go up
    state NAME down|up           the same without a message, as when it is pressed over another window
    lock NUMLOCK|CAPITAL on|off
    away / back                  another window gets the keyboard, and this one again
    move X Y / button left|right|middle|back|forward down|up X Y / wheel|hwheel UNITS X Y
    leave                        the pointer is gone; for a program with hand.c only then
    swift COUNT X Y U V MS       COUNT times to X Y and to U V, MS milliseconds apart; sent, because Windows merges posted moves
    finger N down|moved|up X Y   a finger on a touch screen, for a program with oracle/src/hand.c, which turns 0xBE40 and 0xBE41 into what Windows sends: Windows posts no finger that it doesn't know. Far to the left or above it is on another screen
    finger N lost                Windows takes it away; `finger N canceled X Y`: it goes up because it broke off
    pen down|moved|up X Y        a pen, which is over the window before it is down; `lost` and `canceled` as well
    frame N .. frame end         the fingers between come in one message, N at a time, the oldest first; one that `rests` has not changed
    drop X Y NAME                a new file of this name is dropped on the window, by a program with hand.c; its folder prints as FOLDER
    method begins|ends           an input method starts or stops writing, for a program with hand.c and an open text field
    method writes DONE|TEXT|MARKS|CARET    it finished a text, holds one; `-` is none; a mark for each unit: 1 and 3 are being changed
    method holds ..              the same without saying so
    method key NAME              a key that it takes
    menu                         prints whether the window's own menu is open, and shuts it
    message NUMBER WPARAM LPARAM
    say TEXT                     prints a line between the program's own, once it has told of everything before
"""
import ctypes
from ctypes import wintypes
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time

import apart

user32, kernel32 = apart.user32, apart.kernel32
NAMED = {
    "SHIFT": 0x10, "CTRL": 0x11, "ALT": 0x12, "ENTER": 0x0D, "ESCAPE": 0x1B, "TAB": 9, "BACK": 8, "SPACE": 0x20, "LEFT": 0x25,
    "UP": 0x26, "RIGHT": 0x27, "DOWN": 0x28, "INSERT": 0x2D, "DELETE": 0x2E, "HOME": 0x24, "END": 0x23, "PRIOR": 0x21,
    "NEXT": 0x22, "APPS": 0x5D, "NUMLOCK": 0x90, "CAPITAL": 0x14, "ADD": 0x6B, "SUBTRACT": 0x6D, "MULTIPLY": 0x6A,
    "DIVIDE": 0x6F, "DECIMAL": 0x6E, "LWIN": 0x5B, "RSHIFT": 0xA1, "RCTRL": 0xA3, "RALT": 0xA5, "BROWSER_BACK": 0xA6,
    "OEM_1": 0xBA, "OEM_PLUS": 0xBB, "OEM_COMMA": 0xBC, "OEM_MINUS": 0xBD, "OEM_PERIOD": 0xBE, "OEM_2": 0xBF, "OEM_3": 0xC0,
    "OEM_4": 0xDB, "OEM_5": 0xDC, "OEM_6": 0xDD, "OEM_7": 0xDE, "OEM_102": 0xE2, "PADENTER": 0x0D,
    **{f"PAD{n}": 0x60 + n for n in range(10)}, **{f"F{n}": 0x6F + n for n in range(1, 25)},
}
EXTENDED = {"LEFT", "UP", "RIGHT", "DOWN", "INSERT", "DELETE", "HOME", "END", "PRIOR", "NEXT", "APPS", "DIVIDE", "LWIN", "RCTRL", "RALT", "PADENTER", "BROWSER_BACK"}
SIDES = {"SHIFT": 0xA0, "RSHIFT": 0xA1, "CTRL": 0xA2, "RCTRL": 0xA3, "ALT": 0xA4, "RALT": 0xA5}
TOUCHED = {"moved": 0, "down": 1, "up": 2, "rests": 3, "canceled": 4}
PEN = 0x120
BUTTONS = {"left": (0x201, 1, 0), "right": (0x204, 2, 0), "middle": (0x207, 16, 0), "back": (0x20B, 32, 1), "forward": (0x20B, 64, 2)}

user32.FindWindowW.restype, user32.FindWindowW.argtypes = wintypes.HWND, [wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
user32.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t, wintypes.UINT, wintypes.UINT, ctypes.c_void_p]
user32.SetThreadDesktop.argtypes = [wintypes.HANDLE]
user32.SetActiveWindow.argtypes = [wintypes.HWND]
user32.CreateWindowExW.restype, user32.CreateWindowExW.argtypes = wintypes.HWND, [
    wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD, *[ctypes.c_int] * 4, wintypes.HWND, *[ctypes.c_void_p] * 3,
]
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.c_void_p]
user32.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
kernel32.GlobalAddAtomW.restype, kernel32.GlobalAddAtomW.argtypes = wintypes.ATOM, [wintypes.LPCWSTR]
kernel32.CreatePipe.argtypes = [ctypes.POINTER(wintypes.HANDLE), ctypes.POINTER(wintypes.HANDLE), ctypes.c_void_p, wintypes.DWORD]


class Keyboard:
    """The state of the keys as the window's thread sees it, and the messages that go with it."""

    def __init__(self, window):
        self.window, self.state, self.held = window, (ctypes.c_ubyte * 256)(), set()

    def set(self):
        user32.SetKeyboardState(self.state)

    def key(self, name, how):
        code = NAMED.get(name.upper()) if len(name) > 1 else ord(name.upper())
        for down in {"down": [True], "up": [False], "press": [True, False]}[how]:
            name_up = name.upper()
            shared = {"RSHIFT": 0x10, "RCTRL": 0x11, "RALT": 0x12}.get(name_up, code)
            for held in {shared, code, SIDES.get(name_up, code)}:
                self.state[held] = (self.state[held] & 1) | (0x80 if down else 0)
            again = down and name_up in self.held
            (self.held.add if down else self.held.discard)(name_up)
            self.set()
            alt = self.state[0x12] & 0x80 and not self.state[0x11] & 0x80
            system = alt or (shared == 0x12 and not self.state[0x11] & 0x80)
            scan = user32.MapVirtualKeyW(code, 0)
            place = 1 | scan << 16 | (1 << 24 if name_up in EXTENDED else 0) | (1 << 29 if alt else 0) | (1 << 30 if again or not down else 0) | (0 if down else 1 << 31)
            message = (0x104 if system else 0x100) + (0 if down else 1)
            user32.PostMessageW(self.window, message, shared, ctypes.c_int32(place).value)
            settle(self.window)

    def quietly(self, name, how):
        for held in {NAMED[name], SIDES.get(name, NAMED[name])}:
            self.state[held] = 0x80 if how == "down" else 0
        self.set()

    def lock(self, name, how):
        self.state[NAMED[name]] = 1 if how == "on" else 0
        self.set()


def settle(window):
    """Returns when the window's thread has handled what was posted: a sent message waits for the ones before it to be
    taken, and a posted one behind them has to be gone too."""
    for _ in range(3):
        user32.SendMessageTimeoutW(window, 0, 0, 0, 0, 5000, None)
        time.sleep(0.004)


def active(window):
    """Windows says so with WM_NCACTIVATE, but not on a desktop that nobody sees, and winit waits for the word."""
    settle(window)
    user32.PostMessageW(window, 0x86, 1, 0)


def on_screen(window, x, y):
    at = wintypes.POINT(0, 0)
    user32.ClientToScreen(window, ctypes.byref(at))
    return at.x + float(x), at.y + float(y)


def menu_open(window):
    state = (wintypes.DWORD * 18)(72)
    until = time.monotonic() + 5
    while time.monotonic() < until:
        if user32.GetGUIThreadInfo(user32.GetWindowThreadProcessId(window, None), ctypes.byref(state)) and state[1] & 4:
            return True
        time.sleep(0.02)
    return False


def place(x, y):
    return (int(y) & 0xFFFF) << 16 | int(x) & 0xFFFF


def told_everything(window, out):
    """The program prints in a thread of its own, some time after its window took a message. So a turn of the wheel that no wheel makes
    goes behind the messages, and when the program has told of it, it has told of them. That line is taken out again."""
    ours = lambda line: line.startswith("wheel Line 0.0 0.0083")
    user32.PostMessageW(window, 0x20A, 1 << 16, 0)
    until = time.monotonic() + 30
    while not any(map(ours, out)):
        if time.monotonic() > until:
            raise SystemExit("Traceback: the program no longer tells what it hears")
        time.sleep(0.005)
    out[:] = [line for line in out if not ours(line)]


def play(window, script, folder, out, tells):
    keyboard, held, across = Keyboard(window), 0, None
    other = user32.CreateWindowExW(0, "Static", "another", 0x80000000, 0, 0, 10, 10, None, None, None, None)
    keyboard.set()
    for line in script.read_text(encoding="utf-8").splitlines():
        words = line.split()
        if not words or words[0].startswith("#"):
            continue
        what, rest = words[0], words[1:]
        if what == "key":
            keyboard.key(*rest)
        elif what == "state":
            keyboard.quietly(*rest)
        elif what in ("away", "back"):
            user32.SetActiveWindow(window if what == "back" else other)
            if what == "back":
                active(window)
        elif what == "lock":
            keyboard.lock(*rest)
        elif what == "move":
            user32.PostMessageW(window, 0x200, held, place(*rest))
        elif what == "swift":
            count, *places, pause = map(int, rest)
            for _ in range(count):
                for at in (places[:2], places[2:]):
                    user32.SendMessageTimeoutW(window, 0x200, held, place(*at), 0, 5000, None)
                time.sleep(pause / 1000)
        elif what == "button":
            message, bit, extra = BUTTONS[rest[0]]
            held = held | bit if rest[1] == "down" else held & ~bit
            user32.PostMessageW(window, message + (0 if rest[1] == "down" else 1), held | extra << 16, place(*rest[2:]))
        elif what in ("wheel", "hwheel"):
            at = wintypes.POINT(int(rest[1]), int(rest[2]))
            user32.ClientToScreen(window, ctypes.byref(at))
            user32.PostMessageW(window, 0x20A if what == "wheel" else 0x20E, (int(rest[0]) & 0xFFFF) << 16 | held, place(at.x, at.y))
        elif what in ("finger", "pen"):
            number, how, *at = rest if what == "finger" else [PEN, *rest]
            if how == "lost":
                apart.made(user32.PostMessageW(window, 0xBE42, int(number), 0), line)
                settle(window)
                continue
            x, y = (round(part * 100) for part in on_screen(window, *at))
            apart.made(user32.PostMessageW(window, 0xBE40, int(number) | TOUCHED[how] << 16, y << 32 | x & 0xFFFFFFFF), line)
            if across is None:
                apart.made(user32.PostMessageW(window, 0xBE41, 1, 0), line)
        elif what == "frame":
            if rest[0] == "end":
                apart.made(user32.PostMessageW(window, 0xBE41, across, 0), line)
            across = None if rest[0] == "end" else int(rest[0])
        elif what == "drop":
            file = folder / " ".join(rest[2:])
            file.write_text("a")
            name = apart.made(kernel32.GlobalAddAtomW(str(file)), "GlobalAddAtomW")
            apart.made(user32.PostMessageW(window, 0xBE50, name, place(*on_screen(window, *rest[:2]))), line)
        elif what == "method":
            if rest[0] in ("writes", "holds"):
                written = " ".join(rest[1:])
                name = apart.made(kernel32.GlobalAddAtomW(written), "GlobalAddAtomW")
                apart.made(user32.PostMessageW(window, 0xBE51, name, 0), line)
                done, text = written.split("|")[:2]
                if rest[0] == "writes":
                    user32.PostMessageW(window, 0x10F, 0, (done != "-") * 0x800 | (text != "-") * 0x98)
            elif rest[0] == "key":
                code = NAMED.get(rest[1]) or ord(rest[1].upper())
                scan = 1 | user32.MapVirtualKeyW(code, 0) << 16
                user32.PostMessageW(window, 0x100, 0xE5, scan)
                user32.PostMessageW(window, 0x101, code, ctypes.c_int32(scan | 3 << 30).value)
            else:
                user32.PostMessageW(window, 0x10D if rest[0] == "begins" else 0x10E, 0, 0)
        elif what == "menu":
            opened = menu_open(window)
            user32.SendMessageTimeoutW(window, 0x1F, 0, 0, 0, 5000, None)
            told_everything(window, out)
            out.append(f"the window's own menu is {'open' if opened else 'SHUT'}")
        elif what == "leave":
            user32.PostMessageW(window, 0x2A3, 0, 0)
        elif what == "message":
            user32.PostMessageW(window, *(int(word, 0) for word in rest))
        elif what == "say":
            settle(window)
            if tells:
                told_everything(window, out)
            out.append("## " + " ".join(rest))
        else:
            raise SystemExit(f"drive.py: {line!r} is no input")
        settle(window)


def main(arguments):
    """Windows would stretch the places of a program that knows nothing of the screen's scale."""
    user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    script, command, folder = Path(arguments[0]), arguments[1:], Path(tempfile.mkdtemp(prefix="x7-")).resolve()
    station = user32.GetProcessWindowStation()
    desktop = f"X7-{kernel32.GetCurrentProcessId()}"
    made = apart.made(user32.CreateDesktopW(desktop, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(made), "SetThreadDesktop")
    process, lines = apart.start(command, f"{apart.name_of(station)}\\{desktop}", piped=True)
    out, ready = [], threading.Event()

    def listen():
        for line in lines:
            out.append(line.rstrip("\r\n"))
            if out[-1] == "ready":
                ready.set()
        ready.set()

    listener = threading.Thread(target=listen)
    listener.start()
    ready.wait(30)
    window = user32.FindWindowW(None, "X7")
    if window:
        thread = user32.GetWindowThreadProcessId(window, None)
        user32.AttachThreadInput(kernel32.GetCurrentThreadId(), thread, True)
        active(window)
        settle(window)
        time.sleep(0.3)
        # What it says about being shown differs with how much of it the system tells here.
        out[:] = [line for line in out if not line.startswith(("focused ", "mods "))]
        try:
            play(window, script, folder, out, command[1] == "keys")
        finally:
            user32.PostMessageW(window, 0x10, 0, 0)
    code = apart.wait(process, 20)
    listener.join(5)
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("\n".join(out).replace(str(folder), "FOLDER"))
    shutil.rmtree(folder)
    return code if window else 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
