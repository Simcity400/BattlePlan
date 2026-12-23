"""Where a program's window opens when the program names no place: python place.py PROGRAM [ARGUMENT ..]

Windows hands out places one after the other on each desktop, so the program gets a desktop of its own. The Rust program moves
its window right after it is made; so it is stopped as soon as the window is there, and starts again if that came too late.
"""
import ctypes
from ctypes import wintypes
import os
import sys

import apart

user32 = apart.user32
MOVED = (100, 80)
user32.FindWindowW.restype, user32.FindWindowW.argtypes = wintypes.HWND, [wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, ctypes.c_size_t, ctypes.c_ssize_t]
user32.SetThreadDesktop.argtypes = [wintypes.HANDLE]
user32.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
halt = ctypes.WinDLL("ntdll")
halt.NtSuspendProcess.argtypes = halt.NtResumeProcess.argtypes = [wintypes.HANDLE]


def look(command, number):
    station, name = user32.GetProcessWindowStation(), f"X7-{os.getpid()}-{number}"
    desktop = apart.made(user32.CreateDesktopW(name, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(desktop), "SetThreadDesktop")
    process, _ = apart.start(command, f"{apart.name_of(station)}\\{name}", piped=True)
    window = None
    while not window and apart.kernel32.WaitForSingleObject(process, 0) != 0:
        window = user32.FindWindowW(None, "X7")
    if not window:
        raise SystemExit(f"{command[0]} ended without a window")
    halt.NtSuspendProcess(process)
    area = wintypes.RECT()
    user32.GetWindowRect(window, ctypes.byref(area))
    halt.NtResumeProcess(process)
    while apart.kernel32.WaitForSingleObject(process, 200) != 0:
        user32.PostMessageW(window, 0x10, 0, 0)
    return area.left, area.top


def main(command):
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    for number in range(20):
        at = look(command, number)
        if at != MOVED:
            print(f"opens at {at[0]},{at[1]}")
            return 0
    raise SystemExit("the window had always been moved already")


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
