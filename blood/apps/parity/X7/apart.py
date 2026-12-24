"""Runs a program where nobody sees it: python apart.py [--station] PROGRAM [ARGUMENT ..]

Its windows open on a desktop of their own, so nothing appears, takes the focus or gets the user's keys. With --station it
gets a window station of its own as well, whose clipboard is not the user's; there the desktop's compositor and shell are
missing. Exits with the program's code and passes its output on.
"""
import ctypes
from ctypes import wintypes
import msvcrt
import os
import subprocess
import sys

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
ALL = 0x10000000


class StartupInfo(ctypes.Structure):
    _fields_ = [
        ("cb", wintypes.DWORD), ("reserved", wintypes.LPWSTR), ("desktop", wintypes.LPWSTR), ("title", wintypes.LPWSTR),
        ("x", wintypes.DWORD), ("y", wintypes.DWORD), ("width", wintypes.DWORD), ("height", wintypes.DWORD),
        ("columns", wintypes.DWORD), ("rows", wintypes.DWORD), ("fill", wintypes.DWORD), ("flags", wintypes.DWORD),
        ("show", wintypes.WORD), ("more", wintypes.WORD), ("more_at", ctypes.c_void_p),
        ("input", wintypes.HANDLE), ("output", wintypes.HANDLE), ("error", wintypes.HANDLE),
    ]


class ProcessInformation(ctypes.Structure):
    _fields_ = [("process", wintypes.HANDLE), ("thread", wintypes.HANDLE), ("pid", wintypes.DWORD), ("tid", wintypes.DWORD)]


for name, result, arguments in [
    ("CreateWindowStationW", wintypes.HANDLE, [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p]),
    ("GetProcessWindowStation", wintypes.HANDLE, []),
    ("SetProcessWindowStation", wintypes.BOOL, [wintypes.HANDLE]),
    ("CreateDesktopW", wintypes.HANDLE, [wintypes.LPCWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p]),
    ("GetUserObjectInformationW", wintypes.BOOL, [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]),
]:
    call = getattr(user32, name)
    call.restype, call.argtypes = result, arguments
kernel32.GetStdHandle.restype = wintypes.HANDLE
kernel32.CreateProcessW.argtypes = [
    wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.BOOL, wintypes.DWORD, ctypes.c_void_p,
    wintypes.LPCWSTR, ctypes.POINTER(StartupInfo), ctypes.POINTER(ProcessInformation),
]
kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
kernel32.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
kernel32.SetHandleInformation.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD]
kernel32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]


def made(handle, what):
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error(), what)
    return handle


def name_of(handle):
    text = ctypes.create_unicode_buffer(256)
    made(user32.GetUserObjectInformationW(handle, 2, text, ctypes.sizeof(text), None), "GetUserObjectInformationW")
    return text.value


def start(command, desktop, piped=False):
    """Starts the program there. Its handle, and with `piped` what it prints, as a file."""
    info = StartupInfo(cb=ctypes.sizeof(StartupInfo), desktop=desktop, flags=0x100)
    for at, number in [("input", -10), ("output", -11), ("error", -12)]:
        setattr(info, at, kernel32.GetStdHandle(number))
    lines = None
    if piped:
        read, write = os.pipe()
        info.output = info.error = msvcrt.get_osfhandle(write)
        lines = os.fdopen(read, encoding="utf-8", errors="replace")
    for handle in (info.input, info.output, info.error):
        if handle:
            kernel32.SetHandleInformation(handle, 1, 1)
    sys.stdout.flush()
    process = ProcessInformation()
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline([os.path.abspath(command[0]), *command[1:]]))
    made(kernel32.CreateProcessW(None, line, None, None, True, 0, None, None, ctypes.byref(info), ctypes.byref(process)), command[0])
    if piped:
        os.close(write)
    return process.process, lines


def wait(process, seconds=None):
    """The program's exit code. One that takes longer is ended and counts as 124."""
    code = wintypes.DWORD()
    if kernel32.WaitForSingleObject(process, 0xFFFFFFFF if seconds is None else int(seconds * 1000)) != 0:
        kernel32.TerminateProcess(process, 124)
        kernel32.WaitForSingleObject(process, 5000)
    kernel32.GetExitCodeProcess(process, ctypes.byref(code))
    return code.value


def main(arguments):
    apart = arguments[:1] == ["--station"]
    command = arguments[apart:]
    if not command:
        print(__doc__, file=sys.stderr)
        return 2
    ours = user32.GetProcessWindowStation()
    station = ours
    if apart:
        station = made(user32.CreateWindowStationW(None, 0, ALL, None), "CreateWindowStationW")
        made(user32.SetProcessWindowStation(station), "SetProcessWindowStation")
    desktop = f"X7-{os.getpid()}"
    made(user32.CreateDesktopW(desktop, None, None, 0, ALL, None), "CreateDesktopW")
    user32.SetProcessWindowStation(ours)
    return wait(start(command, f"{name_of(station)}\\{desktop}")[0])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
