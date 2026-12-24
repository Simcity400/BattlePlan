"""Shows a program's tray icon to a taskbar of our own: python tray.py PROGRAM [ARGUMENT ..]

On a desktop that nobody sees there is no taskbar, so this puts a window there that is called like the real one. Windows then
sends it what it would send the taskbar. Printed are those messages, without the numbers that differ from run to run, and what
the program says when the icon is clicked, chosen from and called.
"""
import ctypes
from ctypes import wintypes
import hashlib
import sys
import threading
import time

import apart
import drive

user32, kernel32 = apart.user32, apart.kernel32
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
PROCEDURE = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t)


class Class(ctypes.Structure):
    _fields_ = [
        ("style", wintypes.UINT), ("procedure", PROCEDURE), ("more", ctypes.c_int), ("extra", ctypes.c_int), ("instance", wintypes.HINSTANCE),
        ("icon", wintypes.HANDLE), ("cursor", wintypes.HANDLE), ("brush", wintypes.HANDLE), ("menu", wintypes.LPCWSTR), ("name", wintypes.LPCWSTR),
    ]


class CopyData(ctypes.Structure):
    _fields_ = [("what", ctypes.c_size_t), ("size", wintypes.DWORD), ("data", ctypes.c_void_p)]


class IconParts(ctypes.Structure):
    _fields_ = [("icon", wintypes.BOOL), ("x", wintypes.DWORD), ("y", wintypes.DWORD), ("mask", wintypes.HANDLE), ("color", wintypes.HANDLE)]


class Data(ctypes.Structure):
    """`NOTIFYICONDATAW` as it goes between programs: handles have 32 bits."""
    _pack_ = 1
    _fields_ = [
        ("sign", wintypes.DWORD), ("what", wintypes.DWORD), ("size", wintypes.DWORD), ("window", wintypes.DWORD), ("id", wintypes.UINT),
        ("flags", wintypes.UINT), ("message", wintypes.UINT), ("icon", wintypes.DWORD), ("tip", wintypes.WCHAR * 128), ("state", wintypes.DWORD),
        ("state_mask", wintypes.DWORD), ("info", wintypes.WCHAR * 256), ("version", wintypes.UINT), ("title", wintypes.WCHAR * 64),
        ("info_flags", wintypes.DWORD), ("guid", ctypes.c_ubyte * 16), ("balloon", wintypes.DWORD),
    ]


user32.DefWindowProcW.restype, user32.DefWindowProcW.argtypes = ctypes.c_ssize_t, [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
user32.CreateWindowExW.restype = wintypes.HWND
user32.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD, *[ctypes.c_int] * 4, wintypes.HWND, wintypes.HANDLE, wintypes.HINSTANCE, ctypes.c_void_p]
user32.GetIconInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(IconParts)]
gdi32.GetBitmapBits.argtypes = [wintypes.HANDLE, ctypes.c_long, ctypes.c_void_p]
gdi32.DeleteObject.argtypes = [wintypes.HANDLE]
said = []


def picture(icon):
    parts = IconParts()
    if not user32.GetIconInfo(icon, ctypes.byref(parts)):
        return "no icon"
    pixels = ctypes.create_string_buffer(32 * 32 * 4)
    count = gdi32.GetBitmapBits(parts.color, len(pixels), pixels)
    gdi32.DeleteObject(parts.color), gdi32.DeleteObject(parts.mask)
    return f"{count} bytes {hashlib.sha256(pixels.raw).hexdigest()[:16]}"


def taskbar(window, message, wide, long):
    if message == 0x4A:
        copied = ctypes.cast(long, ctypes.POINTER(CopyData)).contents
        if copied.what == 1:
            data = Data.from_buffer_copy(ctypes.string_at(copied.data, ctypes.sizeof(Data)))
            shown = f" {picture(data.icon)}" if data.flags & 2 else ""
            said.append(f"icon {data.what} size {data.size} id {data.id} flags {data.flags:x} message {data.message:x}{shown} tip {data.tip!r} info {data.info!r} title {data.title!r} {data.info_flags:x} version {data.version}")
            return 1
        if copied.what == 3:
            # Shell_NotifyIconGetRect asks for the corner first and then for the size.
            return 1400 << 16 | 3000 if ctypes.cast(copied.data, ctypes.POINTER(wintypes.DWORD))[1] == 1 else 40 << 16 | 32
    return user32.DefWindowProcW(window, message, wide, long)


procedure = PROCEDURE(taskbar)


def serve(desktop, ready):
    user32.SetThreadDesktop(desktop)
    name = "Shell_TrayWnd"
    described = Class(procedure=procedure, instance=None, name=name)
    apart.made(user32.RegisterClassW(ctypes.byref(described)), "RegisterClassW")
    apart.made(user32.CreateWindowExW(0, name, "", 0x80000000, 0, 0, 0, 0, None, None, None, None), "CreateWindowExW")
    ready.set()
    message = wintypes.MSG()
    while user32.GetMessageW(ctypes.byref(message), None, 0, 0) > 0:
        user32.DispatchMessageW(ctypes.byref(message))


def menu(window, wanted):
    """Waits until the program shows its menu, or no longer does. One that has ended shows none."""
    thread, state = user32.GetWindowThreadProcessId(window, None), (wintypes.DWORD * 18)()
    until = time.monotonic() + 30
    while time.monotonic() < until:
        state[0] = 72
        shown = bool(user32.GetGUIThreadInfo(thread, ctypes.byref(state)) and state[1] & 4)
        if shown == wanted:
            return
        time.sleep(0.02)
    raise SystemExit(f"Traceback: the menu was {'never shown' if wanted else 'never closed'}")


def quiet():
    """Returns when the program has said nothing for half a second."""
    count = -1
    while count != len(said):
        count = len(said)
        time.sleep(0.5)


def main(command):
    station = user32.GetProcessWindowStation()
    name = f"X7-{kernel32.GetCurrentProcessId()}"
    desktop = apart.made(user32.CreateDesktopW(name, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(desktop), "SetThreadDesktop")
    ready, up = threading.Event(), threading.Event()
    threading.Thread(target=serve, args=(desktop, ready), daemon=True).start()
    ready.wait(10)
    process, lines = apart.start(command, f"{apart.name_of(station)}\\{name}", piped=True)

    def listen():
        for line in lines:
            line = line.rstrip("\r\n")
            said.append(line)
            if line == "ready":
                up.set()
        up.set()

    listener = threading.Thread(target=listen)
    listener.start()
    up.wait(30)
    window = user32.FindWindowW("BattlePlanRecorderTray", None)
    if window:
        def step(what, message, wide, long):
            said.append(f"-- {what}")
            # Windows lets nobody post a message that points at something, as this one may.
            if message == 0x1A:
                user32.SendMessageTimeoutW(window, message, wide, long, 0, 5000, None)
            user32.PostMessageW(window, message if message != 0x1A else 0, wide, long)
            drive.settle(window)
            time.sleep(0.1)

        step("click", 0x8001, 1410 << 16 | 3010, 1 << 16 | 0x400)
        step("Enter", 0x8001, 0, 1 << 16 | 0x401)
        step("click on the message", 0x8001, 0, 1 << 16 | 0x405)
        step("another start calls", user32.RegisterWindowMessageW("BattlePlan.Recorder.Show"), 0, 0)
        step("another setting", 0x1A, 0, 0)
        step("a new taskbar", user32.RegisterWindowMessageW("TaskbarCreated"), 0, 0)
        for what, keys in [("menu, first entry", [0x28, 0x0D]), ("menu, Escape", [0x1B]), ("menu, Save under Stop", [0x28, 0x28, 0x28, 0x27, 0x0D]), ("menu, last entry", [0x26, 0x0D])]:
            said.append(f"-- {what}")
            user32.PostMessageW(window, 0x8001, 600 << 16 | 700, 1 << 16 | 0x7B)
            menu(window, True)
            for key in keys:
                user32.PostMessageW(window, 0x100, key, 1)
                time.sleep(0.1)
            menu(window, False)
            drive.settle(window)
            quiet()
    code = apart.wait(process, 10)
    listener.join(5)
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("\n".join(said))
    return code if window else 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
