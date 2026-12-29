"""What a window really shows, seen from outside, and a hand that acts on it (Windows, Python 3.11+).

`Screen` follows the desktop through DXGI's desktop duplication: for every picture that the system shows it notes when it was presented, whether the window's
part was drawn anew, how much of it changed, and the mean colour of each of its blocks; of the last one it keeps the picture. The program is not asked and does no work for it. `Hand` puts the messages of a mouse, a wheel and
keys into the window's own queue, so no other window gets any of it. The system's pointer goes along as long as nobody sits here (`idle`): Windows tells a window at once that a pointer has left
that isn't really there, and a map without a pointer lets the wheel's notches fall. `Hand.alone` counts the moves that had to go without it. All times are seconds of `time.perf_counter`, which is the clock of the
presents too.
"""
import contextlib
import ctypes as c
from ctypes import wintypes as w
import threading
import time
import uuid

import numpy

# A block of the small copies is so many of the looked-at pixels wide and high: 24 pixels of the screen.
BLOCK = 12
LOST = 0x887A0026
NOTHING = 0x887A0027
# What Windows says instead of LOST when the screen has changed its mode under a duplication.
WRONG = 0x887A0001
user = c.WinDLL("user32", use_last_error=True)
kernel = c.WinDLL("kernel32", use_last_error=True)
kernel.OpenThread.restype = w.HANDLE
kernel.SuspendThread.argtypes = kernel.ResumeThread.argtypes = [w.HANDLE]
user.SetProcessDpiAwarenessContext(c.c_void_p(-4))
c.WinDLL("winmm").timeBeginPeriod(1)
user.WindowFromPoint.argtypes = [w.POINT]
for name in ("FindWindowExW", "GetWindow", "GetAncestor", "WindowFromPoint"):
    getattr(user, name).restype = w.HWND
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.SetWindowPos.argtypes = [w.HWND, c.c_void_p, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]


# So long, in seconds, nobody may have touched the mouse before the system's pointer is moved along.
NOBODY = 20
BUTTONS = {"left": (0x0201, 1), "right": (0x0204, 2), "middle": (0x0207, 16)}


class Duplicated(c.Structure):
    _fields_ = [("present", c.c_int64), ("mouse", c.c_int64), ("pictures", w.UINT), ("coalesced", w.BOOL), ("masked", w.BOOL), ("at", w.LONG * 2), ("seen", w.BOOL),
                ("metadata", w.UINT), ("shape", w.UINT)]


class LastInput(c.Structure):
    _fields_ = [("size", w.UINT), ("at", w.DWORD)]


class Texture(c.Structure):
    _fields_ = [(name, w.UINT) for name in ("width", "height", "levels", "count", "format", "samples", "quality", "usage", "bind", "access", "misc")]


class Mapped(c.Structure):
    _fields_ = [("data", c.c_void_p), ("pitch", w.UINT), ("depth", w.UINT)]


class Doubled(c.Structure):
    _fields_ = [("width", w.UINT), ("height", w.UINT), ("turns", w.UINT), ("seconds", w.UINT), ("format", w.UINT), ("lines", w.UINT), ("scaling", w.UINT), ("rotation", w.UINT), ("mapped", w.BOOL)]


class Box(c.Structure):
    _fields_ = [(name, w.UINT) for name in ("left", "top", "front", "right", "bottom", "back")]


def call(thing, index, *given, types=()):
    table = c.cast(thing, c.POINTER(c.POINTER(c.c_void_p))).contents
    return c.WINFUNCTYPE(c.c_uint32, c.c_void_p, *types)(table[index])(thing, *given)


def good(code, what):
    if code & 0x80000000:
        raise OSError(f"{what}: {code:#x}")


def ask(thing, name):
    out, guid = c.c_void_p(), (c.c_byte * 16).from_buffer_copy(uuid.UUID(name).bytes_le)
    good(call(thing, 0, c.byref(guid), c.byref(out), types=(c.c_void_p, c.c_void_p)), name)
    return out


def drop(thing):
    call(thing, 2)


class Picture:
    """`at`: when it was presented. `drawn`: the window drew. `changed`: how many of the looked-at pixels differ from the picture before, `aside`: how many of
    them lie in the side bar. `blocks`: the mean colour of each block, or None if it wasn't asked for or nothing changed."""
    __slots__ = ("at", "pictures", "drawn", "changed", "blocks", "aside")

    def __init__(self, at, pictures, drawn, changed, blocks, aside=0):
        self.at, self.pictures, self.drawn, self.changed, self.blocks, self.aside = at, pictures, drawn, changed, blocks, aside


def blocks_of(near):
    """Every second of the looked-at pixels, as means of blocks."""
    half = BLOCK // 2
    rows = near[::2, ::2].copy()
    rows = rows[:rows.shape[0] // half * half, :rows.shape[1] // half * half]
    parts = rows.copy().view(numpy.uint8).reshape(rows.shape[0] // half, half, rows.shape[1] // half, half, 4)
    return (parts.sum(axis=(1, 3), dtype=numpy.uint32)[:, :, :3] // (half * half)).astype(numpy.uint8)


class Screen:
    def __init__(self, side=0):
        self.side = side   # pixels that the side bar is wide
        self.pictures, self.window, self.keeps, self.over, self.fault = [], None, True, False, None
        self.gaps, self.turn, self.last = 0, None, None
        frequency = c.c_int64()
        c.WinDLL("kernel32").QueryPerformanceFrequency(c.byref(frequency))
        self.frequency = frequency.value
        self.device, self.context = c.c_void_p(), c.c_void_p()
        good(c.WinDLL("d3d11").D3D11CreateDevice(None, 1, None, 0x20, None, 0, 7, c.byref(self.device), None, c.byref(self.context)), "D3D11CreateDevice")
        self.thread = threading.Thread(target=self.follow, daemon=True)
        self.thread.start()

    def doubled(self):
        own = ask(self.device, "54ec77fa-1377-44e6-8c32-88fd5f44c84c")
        adapter, output, double = c.c_void_p(), c.c_void_p(), c.c_void_p()
        good(call(own, 7, c.byref(adapter), types=(c.c_void_p,)), "GetAdapter")
        good(call(adapter, 7, 0, c.byref(output), types=(w.UINT, c.c_void_p)), "EnumOutputs")
        first = ask(output, "00cddea8-939b-4b83-a340-a685226666cc")
        good(call(first, 22, self.device, c.byref(double), types=(c.c_void_p, c.c_void_p)), "DuplicateOutput")
        for thing in (own, adapter, output, first):
            drop(thing)
        told = Doubled()
        c.WINFUNCTYPE(None, c.c_void_p, c.c_void_p)(c.cast(double, c.POINTER(c.POINTER(c.c_void_p))).contents[7])(double, c.byref(told))
        if told.turns and told.seconds:
            self.turn = told.seconds / told.turns   # seconds between two turns of this very screen
        return double

    def again(self):
        """A question of the system or a locked screen takes the desktop away for a while."""
        end = time.perf_counter() + 20
        while True:
            time.sleep(0.05)
            try:
                return self.doubled()
            except OSError:
                self.gaps += 1
                if time.perf_counter() > end or self.over:
                    raise

    def staging(self, size):
        told, out = Texture(size[0], size[1], 1, 1, 87, 1, 0, 3, 0, 0x20000, 0), c.c_void_p()
        good(call(self.device, 5, c.byref(told), None, c.byref(out), types=(c.c_void_p, c.c_void_p, c.c_void_p)), "CreateTexture2D")
        return out

    def follow(self):
        try:
            self.look()
        except Exception as fault:
            self.fault = fault

    def look(self):
        double, staged, held, last = self.doubled(), None, None, None
        rects, used = (w.RECT * 256)(), w.UINT()
        while not self.over:
            told, resource = Duplicated(), c.c_void_p()
            code = call(double, 8, 50, c.byref(told), c.byref(resource), types=(w.UINT, c.c_void_p, c.c_void_p))
            if code == NOTHING:
                continue
            if code in (LOST, WRONG):
                drop(double)
                double = self.again()
                continue
            good(code, "AcquireNextFrame")
            window = self.window
            if told.present and window:
                left, top, right, bottom = window
                drawn = True
                if told.metadata and not call(double, 9, c.sizeof(rects), c.byref(rects), c.byref(used), types=(w.UINT, c.c_void_p, c.c_void_p)) & 0x80000000:
                    boxes = rects[:used.value // c.sizeof(w.RECT)]
                    drawn = any(one.left < right and one.right > left and one.top < bottom and one.bottom > top for one in boxes)
                if drawn:
                    size = (right - left, bottom - top)
                    if held != size:
                        if staged:
                            drop(staged)
                        staged, held, last = self.staging(size), size, None
                    texture, box, mapped = ask(resource, "6f15aaf2-d208-4e89-9ab4-489535d34f9c"), Box(left, top, 0, right, bottom, 1), Mapped()
                    call(self.context, 46, staged, 0, 0, 0, 0, texture, 0, c.byref(box), types=(c.c_void_p, w.UINT, w.UINT, w.UINT, w.UINT, c.c_void_p, w.UINT, c.c_void_p))
                    good(call(self.context, 14, staged, 0, 1, 0, c.byref(mapped), types=(c.c_void_p, w.UINT, w.UINT, w.UINT, c.c_void_p)), "Map")
                    rows = numpy.ctypeslib.as_array(c.cast(mapped.data, c.POINTER(c.c_uint32)), (size[1], mapped.pitch // 4))
                    near = rows[::2, 1:size[0]:2].copy()
                    call(self.context, 15, staged, 0, types=(c.c_void_p, w.UINT))
                    drop(texture)
                    other = numpy.ones(near.shape, bool) if last is None or last.shape != near.shape else (last ^ near) & 0xFFFFFF != 0
                    changed, aside = int(numpy.count_nonzero(other)), int(numpy.count_nonzero(other[:, :self.side // 2]))
                    last = near
                    at = told.present / self.frequency
                    # Every changed one is kept, the last above all: one that is left out may be the one that brought what was awaited. A minute is 40 MB.
                    self.last = near
                    self.pictures.append(Picture(at, told.pictures, True, changed, blocks_of(near) if self.keeps and changed else None, aside))
            drop(resource)
            call(double, 14)
        drop(double)

    def begin(self, keeps=True):
        """From now on: what was seen before is forgotten."""
        if self.fault:
            raise self.fault
        self.pictures, self.keeps = [], keeps

    def quiet(self, seconds, limit, least=1, but_side=False):
        """Waits until so long nothing has changed, or nothing but the side bar. False when the limit passed."""
        end, since = time.perf_counter() + limit, time.perf_counter()
        while time.perf_counter() < end:
            last = max([one.at for one in self.pictures[-400:] if one.changed - (one.aside if but_side else 0) >= least] or [since])
            if time.perf_counter() - max(last, since) > seconds:
                return True
            time.sleep(0.02)
        return False

    def close(self):
        self.over = True
        self.thread.join(2)


def window_of(pid):
    """The visible top window of a process that is large enough to be its main one."""
    found, held, box = [], w.DWORD(), w.RECT()

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(handle, _):
        user.GetWindowThreadProcessId(w.HWND(handle), c.byref(held))
        if held.value == pid and user.IsWindowVisible(w.HWND(handle)) and user.GetWindowRect(w.HWND(handle), c.byref(box)) and box.right - box.left > 300:
            found.append(handle)
        return True

    user.EnumWindows(each, 0)
    return found[0] if found else None


def inside(handle):
    """The window's inner part on the screen, in pixels."""
    box, at = w.RECT(), w.POINT()
    user.GetClientRect(w.HWND(handle), c.byref(box))
    user.ClientToScreen(w.HWND(handle), c.byref(at))
    return at.x, at.y, at.x + box.right, at.y + box.bottom


def idle():
    """For how many seconds nobody has touched the mouse or the keyboard of this computer. What a program puts into a queue doesn't count."""
    told = LastInput(c.sizeof(LastInput), 0)
    user.GetLastInputInfo(c.byref(told))
    return ((kernel.GetTickCount() - told.at) & 0xFFFFFFFF) / 1000


def on_top(handle, at):
    user.SetWindowPos(handle, -1, *at, 0, 0, 0x0001 | 0x0010)


def free_corner(handle, corner):
    """`corner`, or the same place at the right edge of the screen when another window with the same title lies there already: somebody else measures beside us."""
    title, others, box = c.create_unicode_buffer(200), [], w.RECT()
    user.GetWindowTextW(w.HWND(handle), title, 200)
    name = title.value

    @c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(other, _):
        user.GetWindowTextW(w.HWND(other), title, 200)
        if other != handle and title.value == name and user.IsWindowVisible(w.HWND(other)) and user.GetWindowRect(w.HWND(other), c.byref(box)):
            others.append((box.left, box.right))
        return True

    user.EnumWindows(each, 0)
    user.GetWindowRect(w.HWND(handle), c.byref(box))
    wide, screen = box.right - box.left, user.GetSystemMetrics(0)
    places = (corner[0], screen - wide - corner[0])
    return next((left for left in places if left >= 0 and not any(left < right and left + wide > begin for begin, right in others)), corner[0]), corner[1]


def covered(handle):
    """How many of 77 places in the window belong to another one that lies over it: then what the screen shows is that one's picture."""
    left, top, right, bottom = inside(handle)
    over = 0
    for down in range(7):
        for across in range(11):
            at = w.POINT(left + (right - left) * (2 * across + 1) // 22, top + (bottom - top) * (2 * down + 1) // 14)
            there = user.GetAncestor(w.HWND(user.WindowFromPoint(at)), 2)
            over += (there or 0) != (user.GetAncestor(w.HWND(handle), 2) or 0)
    return over


class Hand:
    """Works in pixels of the window's inner part."""

    def __init__(self, handle):
        self.handle, self.at, self.held = handle, (0, 0), 0
        self.thread = kernel.OpenThread(2, False, user.GetWindowThreadProcessId(w.HWND(handle), None))

    @contextlib.contextmanager
    def together(self):
        """What is put inside comes to the window as one: the pointer isn't really there, so Windows says that it has left as soon as the window asks, and nothing may lie behind that word."""
        kernel.SuspendThread(self.thread)
        try:
            yield
        finally:
            kernel.ResumeThread(self.thread)

    odd = alone = 0

    def put(self, message, word, long):
        if not user.PostMessageW(self.handle, message, word & 0xFFFFFFFFFFFFFFFF, c.c_int64(long & 0xFFFFFFFF).value):
            raise c.WinError(c.get_last_error())

    def pack(self, at):
        return (int(at[1]) & 0xFFFF) << 16 | int(at[0]) & 0xFFFF

    def move(self, at):
        self.at = at
        if idle() > NOBODY:
            box = inside(self.handle)
            user.SetCursorPos(int(box[0] + at[0]), int(box[1] + at[1]))
        else:
            self.alone += 1
        self.put(0x0200, self.held, self.pack(at))

    def down(self, button="left"):
        message, self.held = BUTTONS[button]
        self.put(message, self.held, self.pack(self.at))

    def up(self, button="left"):
        self.held = 0
        self.put(BUTTONS[button][0] + 1, 0, self.pack(self.at))

    def click(self, at, button="left"):
        """Returns the time just before the button goes down."""
        with self.together():
            self.move(at)
            now = time.perf_counter()
            self.down(button)
            self.up(button)
        return now

    def take_hold(self, at, button="left"):
        with self.together():
            self.move(at)
            self.down(button)

    def wheel(self, notches, at=None):
        box, at = inside(self.handle), at or self.at
        with self.together():
            self.move((at[0] + self.odd, at[1]))   # Windows repeats a place without meaning it, and the app leaves those out
            self.odd ^= 1
            self.put(0x020A, (int(notches * 120) & 0xFFFF) << 16 | self.held, self.pack((box[0] + at[0], box[1] + at[1])))
        self.at = at

    def key(self, code, up=True):
        scan = user.MapVirtualKeyW(code, 0) << 16
        self.put(0x0100, code, 1 | scan)
        if up:
            self.put(0x0101, code, 1 | scan | 0xC0000000)

    def close(self):
        now = time.perf_counter()
        self.put(0x0010, 0, 0)
        return now
