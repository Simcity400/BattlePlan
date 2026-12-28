"""Lets a screen reader of ours (reader.ps1) look at a program's window that nobody sees: python reader.py PROGRAM [ARGUMENT ..]

Printed is what Windows' UI Automation makes of the window's nodes, then what the program heard.
"""
import os
import sys
import threading

import apart
import drive

user32 = apart.user32


def main(command):
    station = user32.GetProcessWindowStation()
    name = f"X7-{os.getpid()}"
    desktop = apart.made(user32.CreateDesktopW(name, None, None, 0, apart.ALL, None), "CreateDesktopW")
    apart.made(user32.SetThreadDesktop(desktop), "SetThreadDesktop")
    place = f"{apart.name_of(station)}\\{name}"
    process, lines = apart.start(command, place, piped=True)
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
    script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "reader.ps1")
    shell = os.path.join(os.environ["SystemRoot"], "System32", "WindowsPowerShell", "v1.0", "powershell.exe")
    reader, read = apart.start([shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script], place, piped=True)
    seen = [line.rstrip("\r\n") for line in read]
    apart.wait(reader, 60)
    window = user32.FindWindowW(None, "X7")
    if window:
        user32.PostMessageW(window, 0x10, 0, 0)
    code = apart.wait(process, 20)
    listener.join(5)
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("\n".join([*seen, "-- the program", *out]))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
