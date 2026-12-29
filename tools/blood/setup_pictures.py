"""Pictures of setup's pages, without a person and without installing anything.

    python tools/blood/setup_pictures.py SETUP --out NEW [--scale 1.5] [--page NAME ...]

Writes NAME.png for each page and pages.json, the list of Page. SETUP is a setup compiled for pictures, with
packaging/windows/setup_pictures.nsh as its coordination include (tools/release_pack_windows.py --coordination-include), whose
sections write nothing: neither files nor registry. It runs on a desktop that nobody sees. The Rust app's setup is compiled from
its own script with the same include, so the pages of both are taken alike; the messages only ours can show, because the Rust
app's script has their texts only where they are said. Windows only, some seconds a page.

Setup is drawn as large as Windows itself is, so `--scale` only says what is expected: a computer that is set otherwise is
refused, and nothing of the user's is changed.
"""
import argparse
import ctypes
from ctypes import wintypes
from dataclasses import asdict, dataclass
import json
import os
from pathlib import Path
import struct
import sys
import tempfile
import threading
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

from tickets import Refused

PAGES = ("shortcuts", "installing", "stopped", "ready", "uninstall", "removing", "uninstall-stopped")
MESSAGES = ("not-64-bit", "runtime", "running", "busy", "in-use", "not-written", "switch-failed")
# What stands at the head of each page, by which it is known.
HEADS = {
    "shortcuts": "Install BattlePlan", "installing": "Installing BattlePlan", "stopped": "Setup stopped", "ready": "BattlePlan is ready",
    "uninstall": "Uninstall BattlePlan", "removing": "Removing BattlePlan", "uninstall-stopped": "Uninstall stopped",
}
# These two come behind the question whether to uninstall, which is answered for them.
BEHIND = ("removing", "uninstall-stopped")
PATIENCE = 60
DIALOG = "#32770"
WM_GETTEXT, WM_GETTEXTLENGTH, WM_COMMAND, BM_GETCHECK = 0x000D, 0x000E, 0x0111, 0x00F0
GWL_STYLE, PW_CLIENTONLY, SMTO_ABORTIFHUNG = -16, 1, 2
TICKED_KINDS = (2, 3, 4, 5, 6, 9)
GENERIC_ALL, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT = 0x10000000, 0x4, 0x400
KILL_WITH_JOB, EXTENDED_LIMITS = 0x2000, 9
PER_MONITOR = -4


@dataclass(frozen=True)
class Control:
    """One visible control: Windows' class, its text, left, top, width and height in pixels of the page, and whether it is
    enabled and ticked (None where nothing can be ticked)."""
    kind: str
    text: str
    box: tuple[int, int, int, int]
    is_enabled: bool
    is_ticked: bool | None


@dataclass(frozen=True)
class Page:
    """`name` is one of PAGES or MESSAGES, `picture` the file beside pages.json."""
    name: str
    title: str
    picture: str
    controls: tuple[Control, ...]


class StartupInfo(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("reserved", wintypes.LPWSTR), ("desktop", wintypes.LPWSTR), ("title", wintypes.LPWSTR),
                ("x", wintypes.DWORD), ("y", wintypes.DWORD), ("width", wintypes.DWORD), ("height", wintypes.DWORD),
                ("columns", wintypes.DWORD), ("rows", wintypes.DWORD), ("fill", wintypes.DWORD), ("flags", wintypes.DWORD),
                ("show", wintypes.WORD), ("reserved_size", wintypes.WORD), ("reserved_bytes", ctypes.c_void_p),
                ("input", wintypes.HANDLE), ("output", wintypes.HANDLE), ("error", wintypes.HANDLE)]


class ProcessInformation(ctypes.Structure):
    _fields_ = [("process", wintypes.HANDLE), ("thread", wintypes.HANDLE), ("process_id", wintypes.DWORD), ("thread_id", wintypes.DWORD)]


class JobLimits(ctypes.Structure):
    _fields_ = [("process_time", ctypes.c_int64), ("job_time", ctypes.c_int64), ("flags", wintypes.DWORD), ("least", ctypes.c_size_t),
                ("most", ctypes.c_size_t), ("active", wintypes.DWORD), ("affinity", ctypes.c_size_t), ("priority", wintypes.DWORD),
                ("scheduling", wintypes.DWORD), ("io", ctypes.c_uint64 * 6), ("process_memory", ctypes.c_size_t),
                ("job_memory", ctypes.c_size_t), ("process_peak", ctypes.c_size_t), ("job_peak", ctypes.c_size_t)]


class BitmapInfo(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("width", wintypes.LONG), ("height", wintypes.LONG), ("planes", wintypes.WORD),
                ("depth", wintypes.WORD), ("compression", wintypes.DWORD), ("bytes", wintypes.DWORD), ("x_density", wintypes.LONG),
                ("y_density", wintypes.LONG), ("used", wintypes.DWORD), ("important", wintypes.DWORD), ("colours", wintypes.DWORD * 3)]


def windows():
    """Windows' functions with their types: without them ctypes cuts handles to 32 bits."""
    user, gdi, kernel = (ctypes.WinDLL(name, use_last_error=True) for name in ("user32", "gdi32", "kernel32"))
    handle, number = wintypes.HANDLE, wintypes.DWORD
    each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    for library, name, result, arguments in (
        (user, "CreateDesktopW", handle, (wintypes.LPCWSTR, ctypes.c_void_p, ctypes.c_void_p, number, number, ctypes.c_void_p)),
        (user, "SetThreadDesktop", wintypes.BOOL, (handle,)), (user, "CloseDesktop", wintypes.BOOL, (handle,)),
        (user, "EnumDesktopWindows", wintypes.BOOL, (handle, each, wintypes.LPARAM)), (user, "EnumChildWindows", wintypes.BOOL, (wintypes.HWND, each, wintypes.LPARAM)),
        (user, "GetClassNameW", ctypes.c_int, (wintypes.HWND, wintypes.LPWSTR, ctypes.c_int)), (user, "IsWindowVisible", wintypes.BOOL, (wintypes.HWND,)),
        (user, "IsWindowEnabled", wintypes.BOOL, (wintypes.HWND,)), (user, "GetWindowRect", wintypes.BOOL, (wintypes.HWND, ctypes.POINTER(wintypes.RECT))),
        (user, "GetClientRect", wintypes.BOOL, (wintypes.HWND, ctypes.POINTER(wintypes.RECT))), (user, "ClientToScreen", wintypes.BOOL, (wintypes.HWND, ctypes.POINTER(wintypes.POINT))),
        (user, "GetWindowLongW", wintypes.LONG, (wintypes.HWND, ctypes.c_int)), (user, "PrintWindow", wintypes.BOOL, (wintypes.HWND, wintypes.HDC, wintypes.UINT)),
        (user, "GetDlgItem", wintypes.HWND, (wintypes.HWND, ctypes.c_int)), (user, "PostMessageW", wintypes.BOOL, (wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)),
        (user, "SendMessageTimeoutW", wintypes.LPARAM, (wintypes.HWND, wintypes.UINT, wintypes.WPARAM, ctypes.c_void_p, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t))),
        (user, "SetThreadDpiAwarenessContext", ctypes.c_void_p, (ctypes.c_void_p,)), (user, "GetDpiForSystem", wintypes.UINT, ()),
        (gdi, "CreateCompatibleDC", wintypes.HDC, (wintypes.HDC,)), (gdi, "DeleteDC", wintypes.BOOL, (wintypes.HDC,)),
        (gdi, "SelectObject", handle, (wintypes.HDC, handle)), (gdi, "DeleteObject", wintypes.BOOL, (handle,)), (gdi, "GdiFlush", wintypes.BOOL, ()),
        (gdi, "CreateDIBSection", handle, (wintypes.HDC, ctypes.c_void_p, wintypes.UINT, ctypes.POINTER(ctypes.c_void_p), handle, number)),
        (kernel, "CreateJobObjectW", handle, (ctypes.c_void_p, wintypes.LPCWSTR)), (kernel, "SetInformationJobObject", wintypes.BOOL, (handle, ctypes.c_int, ctypes.c_void_p, number)),
        (kernel, "AssignProcessToJobObject", wintypes.BOOL, (handle, handle)), (kernel, "TerminateJobObject", wintypes.BOOL, (handle, wintypes.UINT)),
        (kernel, "CreateProcessW", wintypes.BOOL, (wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.BOOL, number, ctypes.c_void_p, wintypes.LPCWSTR, ctypes.c_void_p, ctypes.c_void_p)),
        (kernel, "ResumeThread", number, (handle,)), (kernel, "WaitForSingleObject", number, (handle, number)), (kernel, "CloseHandle", wintypes.BOOL, (handle,)),
    ):
        function = getattr(library, name)
        function.restype, function.argtypes = result, arguments
    return user, gdi, kernel, each


def png(width, height, pixels):
    """A PNG file of `pixels`, rows of blue, green, red and an unused byte from the top down, as Windows gives them."""
    rows = bytearray()
    for row in range(height):
        line = pixels[row * width * 4:(row + 1) * width * 4]
        out = bytearray(width * 3)
        out[0::3], out[1::3], out[2::3] = line[2::4], line[1::4], line[0::4]
        rows += b"\0" + out

    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")


class Hidden:
    """A desktop of its own, and the setups that run on it. Only a thread that belongs to a desktop may ask its windows, so all of
    this happens on one new thread."""

    def __init__(self):
        self.user, self.gdi, self.kernel, self.each = windows()
        self.name = f"BattlePlan.pictures.{os.getpid()}"
        self.desktop = self.checked(self.user.CreateDesktopW(self.name, None, None, 0, GENERIC_ALL, None), "a desktop of its own")
        self.checked(self.user.SetThreadDesktop(self.desktop), "a thread on that desktop")
        self.user.SetThreadDpiAwarenessContext(ctypes.c_void_p(PER_MONITOR))

    def checked(self, answer, what):
        if not answer:
            raise Refused(f"Windows refused {what}: {ctypes.WinError(ctypes.get_last_error())}")
        return answer

    def close(self):
        self.user.CloseDesktop(self.desktop)

    def listed(self, call, *of):
        found = []
        call(*of, self.each(lambda window, _: found.append(window) or True), 0)
        return found

    def kind(self, window):
        text = ctypes.create_unicode_buffer(256)
        self.user.GetClassNameW(window, text, 256)
        return text.value

    def asked(self, window, message, word=0, into=None):
        answer = ctypes.c_size_t()
        return answer.value if self.user.SendMessageTimeoutW(window, message, word, into, SMTO_ABORTIFHUNG, 2000, ctypes.byref(answer)) else 0

    def text(self, window):
        room = self.asked(window, WM_GETTEXTLENGTH) + 1
        text = ctypes.create_unicode_buffer(room)
        self.asked(window, WM_GETTEXT, room, ctypes.cast(text, ctypes.c_void_p))
        return text.value

    def children(self, window):
        return [child for child in self.listed(self.user.EnumChildWindows, window) if self.user.IsWindowVisible(child)]

    def shown(self, head):
        """The window whose page has this head, or, without one, a message: a dialog that has no page but a button, which the one
        that says how far setup is with loading itself lacks."""
        for window in self.listed(self.user.EnumDesktopWindows, self.desktop):
            if not self.user.IsWindowVisible(window) or self.kind(window) != DIALOG:
                continue
            children = [(self.kind(child), self.text(child)) for child in self.children(window)]
            texts = {text for kind, text in children if kind == "Static"}
            if head in texts or head is None and not texts & set(HEADS.values()) and any(kind == "Button" for kind, _ in children):
                return window
        return None

    def picture(self, window):
        size = wintypes.RECT()
        self.user.GetClientRect(window, ctypes.byref(size))
        width, height = size.right, size.bottom
        info = BitmapInfo(size=40, width=width, height=-height, planes=1, depth=32)
        context, bits = self.gdi.CreateCompatibleDC(None), ctypes.c_void_p()
        bitmap = self.checked(self.gdi.CreateDIBSection(context, ctypes.byref(info), 0, ctypes.byref(bits), None, 0), "room for a picture")
        before = self.gdi.SelectObject(context, bitmap)
        try:
            self.checked(self.user.PrintWindow(window, context, PW_CLIENTONLY), "a picture of the page")
            self.gdi.GdiFlush()
            return png(width, height, ctypes.string_at(bits, width * height * 4))
        finally:
            self.gdi.SelectObject(context, before)
            self.gdi.DeleteObject(bitmap)
            self.gdi.DeleteDC(context)

    def controls(self, window):
        corner, found = wintypes.POINT(0, 0), []
        self.user.ClientToScreen(window, ctypes.byref(corner))
        for child in self.children(window):
            place = wintypes.RECT()
            self.user.GetWindowRect(child, ctypes.byref(place))
            kind = self.kind(child)
            can_tick = kind == "Button" and self.user.GetWindowLongW(child, GWL_STYLE) & 0xF in TICKED_KINDS
            found.append(Control(kind, self.text(child), (place.left - corner.x, place.top - corner.y, place.right - place.left, place.bottom - place.top),
                                 bool(self.user.IsWindowEnabled(child)), self.asked(child, BM_GETCHECK) == 1 if can_tick else None))
        return tuple(found)

    def start(self, setup, name, scratch):
        """Starts the setup in a job that ends it together with the uninstaller it may start, and keeps its files in `scratch`."""
        job = self.checked(self.kernel.CreateJobObjectW(None, None), "a job")
        limits = JobLimits(flags=KILL_WITH_JOB)
        self.checked(self.kernel.SetInformationJobObject(job, EXTENDED_LIMITS, ctypes.byref(limits), ctypes.sizeof(limits)), "the job's limits")
        variables = {**os.environ, "TEMP": str(scratch), "TMP": str(scratch)}
        block = ctypes.create_unicode_buffer("".join(f"{key}={value}\0" for key, value in sorted(variables.items(), key=lambda pair: pair[0].upper())) + "\0")
        about, made = StartupInfo(cb=ctypes.sizeof(StartupInfo), desktop=self.name), ProcessInformation()
        line = ctypes.create_unicode_buffer(f'"{setup}" /PICTURE={name}')
        self.checked(self.kernel.CreateProcessW(str(setup), line, None, None, False, CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                                                ctypes.cast(block, ctypes.c_void_p), None, ctypes.byref(about), ctypes.byref(made)), f"to start {setup}")
        in_job = self.kernel.AssignProcessToJobObject(job, made.process)
        self.kernel.ResumeThread(made.thread)
        self.kernel.CloseHandle(made.thread)
        if not in_job:
            self.end(job, made.process)
            raise Refused("Windows let the setup into no job, so nobody could end it for sure")
        return job, made.process

    def end(self, job, process):
        self.kernel.TerminateJobObject(job, 1)
        self.kernel.WaitForSingleObject(process, 10_000)
        self.kernel.CloseHandle(process)
        self.kernel.CloseHandle(job)

    def wait(self, head, process, name):
        until = time.monotonic() + PATIENCE
        while (window := self.shown(head)) is None:
            if self.kernel.WaitForSingleObject(process, 0) == 0:
                raise Refused(f"the setup ended without showing {name}: is it one that was compiled for pictures?")
            if time.monotonic() > until:
                raise Refused(f"{name} did not come within {PATIENCE} s")
            time.sleep(0.05)
        return window

    def take(self, setup, name, out):
        with tempfile.TemporaryDirectory(prefix="battleplan-pictures-", ignore_cleanup_errors=True) as scratch:
            job, process = self.start(setup, name, scratch)
            try:
                if name in BEHIND:
                    question = self.wait(HEADS["uninstall"], process, "the question before it")
                    self.user.PostMessageW(question, WM_COMMAND, 1, self.user.GetDlgItem(question, 1) or 0)
                window = self.wait(HEADS.get(name), process, name)
                until, before = time.monotonic() + PATIENCE, None
                # A page is finished once it is drawn the same twice.
                while (now := self.picture(window)) != before:
                    if time.monotonic() > until:
                        raise Refused(f"{name} never stood still")
                    before = now
                    time.sleep(0.2)
                (out / f"{name}.png").write_bytes(now)
                return Page(name, self.text(window), f"{name}.png", self.controls(window))
            finally:
                self.end(job, process)


def take(setup, out, scale=1.0, names=PAGES + MESSAGES):
    """The pages asked for, drawn into `out`, as a list of Page.

        [page.name for page in take(setup, out, names=("ready",))] == ["ready"]"""
    setup, out = Path(setup).resolve(), Path(out).resolve()
    if unknown := [name for name in names if name not in PAGES + MESSAGES]:
        raise Refused(f"{', '.join(unknown)} is none of {', '.join(PAGES + MESSAGES)}")
    if os.name != "nt":
        raise Refused("setup runs on Windows alone")
    if not setup.is_file():
        raise Refused(f"{setup} is not there")
    if out.exists() and any(out.iterdir()):
        raise Refused(f"{out} is not empty; give a new folder")
    out.mkdir(parents=True, exist_ok=True)
    pages, failed = [], []

    def work():
        try:
            hidden = Hidden()
            try:
                if (own := hidden.user.GetDpiForSystem() / 96) != scale:
                    raise Refused(f"Windows draws setup at a scale of {own:g} here, not {scale:g}")
                pages.extend(hidden.take(setup, name, out) for name in names)
            finally:
                hidden.close()
        except Exception as error:
            failed.append(error)

    worker = threading.Thread(target=work)
    worker.start()
    worker.join()
    if failed:
        raise failed[0]
    (out / "pages.json").write_text(json.dumps([asdict(page) for page in pages], indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    return pages


def main(arguments):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("setup", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--scale", type=float, default=1.0)
    parser.add_argument("--page", action="append", dest="names", metavar="NAME", help=f"one of {', '.join(PAGES + MESSAGES)}; all without it")
    asked = parser.parse_args(arguments)
    try:
        for page in take(asked.setup, asked.out, asked.scale, tuple(asked.names or PAGES + MESSAGES)):
            print(f"{page.picture}: {page.title}, {len(page.controls)} controls")
    except (Refused, OSError) as error:
        print(f"setup_pictures.py: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
