"""Answers a file dialog that nobody sees: python pick.py NAME|cancel|ok PROGRAM [ARGUMENT ..]

Prints what the dialog shows: its title and the texts of its fields and buttons. Then it types NAME and presses the button
that agrees, says yes when Windows asks whether to replace a file, and prints what the program made of it.
"""
import ctypes
from ctypes import wintypes
import os
import sys
import time

import apart
import drive

user32 = apart.user32
VISIT = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumChildWindows.argtypes = [wintypes.HWND, VISIT, wintypes.LPARAM]
user32.EnumDesktopWindows.argtypes = [wintypes.HANDLE, VISIT, wintypes.LPARAM]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetDlgCtrlID.argtypes = [wintypes.HWND]
user32.IsWindowVisible.argtypes = [wintypes.HWND]


def text_of(window):
    text = ctypes.create_unicode_buffer(1024)
    # One that is too busy to answer must not count as one without a text.
    ctypes.set_last_error(0)
    if not user32.SendMessageTimeoutW(window, 0x0D, 1024, ctypes.addressof(text), 0, 60000, ctypes.byref(ctypes.c_size_t())):
        raise ctypes.WinError(ctypes.get_last_error(), "a window did not say its text")
    return text.value


def class_of(window):
    name = ctypes.create_unicode_buffer(128)
    user32.GetClassNameW(window, name, 128)
    return name.value


def children(window):
    found = []
    user32.EnumChildWindows(window, VISIT(lambda child, _: found.append(child) or True), 0)
    return found


def dialogs(desktop):
    found = []
    user32.EnumDesktopWindows(desktop, VISIT(lambda window, _: found.append(window) or True), 0)
    return [window for window in found if class_of(window) == "#32770" and user32.IsWindowVisible(window)]


def wait_for(desktop, seen, process):
    """The next dialog, or None when the program ends without one."""
    while apart.kernel32.WaitForSingleObject(process, 0) != 0:
        new = [window for window in dialogs(desktop) if window not in seen]
        if new:
            time.sleep(0.7)
            return new[0]
        time.sleep(0.05)
    return None


def main(arguments):
    answer, command = arguments[0], arguments[1:]
    station = user32.GetProcessWindowStation()
    name = f"X7-{os.getpid()}"
    desktop = apart.made(user32.CreateDesktopW(name, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(desktop), "SetThreadDesktop")
    process, lines = apart.start(command, f"{apart.name_of(station)}\\{name}", piped=True)
    out = []
    dialog = wait_for(desktop, [], process)
    if dialog:
        out.append(f"title {text_of(dialog)!r}")
        shown = sorted({(user32.GetDlgCtrlID(child) & 0xFFFF, class_of(child), text_of(child)) for child in children(dialog) if class_of(child) in ("Edit", "Button", "ComboBox", "Static") and user32.IsWindowVisible(child)})
        out += [f"{number} {kind} {text!r}" for number, kind, text in shown if text]
        if answer not in ("ok", "cancel"):
            field = [child for child in children(dialog) if class_of(child) == "Edit" and user32.IsWindowVisible(child)][-1]
            wanted = ctypes.create_unicode_buffer(answer)
            user32.SendMessageTimeoutW(field, 0x0C, 0, ctypes.addressof(wanted), 0, 60000, None)
        user32.PostMessageW(dialog, 0x111, 2 if answer == "cancel" else 1, 0)
        second = wait_for(desktop, [dialog], process)
        if second:
            out.append(f"asks {text_of(second)!r}")
            user32.PostMessageW(second, 0x111, 6, 0)
            time.sleep(0.5)
            # A question of the newer kind takes its answer another way.
            if user32.IsWindowVisible(second):
                user32.PostMessageW(second, 0x466, 6, 0)
    if not dialog:
        raise SystemExit("no dialog came")
    code = apart.wait(process, 60)
    out += [line.rstrip("\r\n") for line in lines]
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("\n".join(out))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
