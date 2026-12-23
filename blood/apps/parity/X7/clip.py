"""What a program leaves on the clipboard: python clip.py PROGRAM [ARGUMENT ..]

The program runs on a window station of its own, so the user's clipboard is not touched. Printed are the formats it put there
and the bytes of each.
"""
import ctypes
from ctypes import wintypes
import os
import sys

import apart

user32, kernel32 = apart.user32, apart.kernel32
user32.GetClipboardData.restype, user32.GetClipboardData.argtypes = wintypes.HANDLE, [wintypes.UINT]
user32.SetThreadDesktop.argtypes = [wintypes.HANDLE]
kernel32.GlobalLock.restype, kernel32.GlobalLock.argtypes = ctypes.c_void_p, [wintypes.HANDLE]
kernel32.GlobalUnlock.argtypes = [wintypes.HANDLE]
kernel32.GlobalSize.restype, kernel32.GlobalSize.argtypes = ctypes.c_size_t, [wintypes.HANDLE]


def main(command):
    before = user32.GetClipboardSequenceNumber()
    ours = user32.GetProcessWindowStation()
    station = apart.made(user32.CreateWindowStationW(None, 0, apart.ALL, None), "CreateWindowStationW")
    apart.made(user32.SetProcessWindowStation(station), "SetProcessWindowStation")
    name = f"X7-{os.getpid()}"
    desktop = apart.made(user32.CreateDesktopW(name, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(desktop), "SetThreadDesktop")
    # The station has the name that Windows gives each of ours, so it may be one of before.
    if user32.OpenClipboard(None):
        user32.EmptyClipboard()
        user32.CloseClipboard()
    process, _ = apart.start(command, f"{apart.name_of(station)}\\{name}")
    code = apart.wait(process, 30)
    apart.made(user32.OpenClipboard(None), "OpenClipboard")
    form = 0
    while form := user32.EnumClipboardFormats(form):
        memory = user32.GetClipboardData(form)
        at = kernel32.GlobalLock(memory) if memory else None
        if at:
            data = ctypes.string_at(at, kernel32.GlobalSize(memory))
            kernel32.GlobalUnlock(memory)
            print(f"format {form}: {len(data)} bytes {data.hex()}")
        else:
            print(f"format {form}")
    user32.CloseClipboard()
    user32.SetProcessWindowStation(ours)
    print("the user's clipboard is untouched" if user32.GetClipboardSequenceNumber() == before else "THE USER'S CLIPBOARD CHANGED MEANWHILE")
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
