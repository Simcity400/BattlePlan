"""What the tables of tools/blood/asks.py need around a program (Python 3.11+): somebody in the recorder's place, a pipe of its own that
answers what battleplan-cli asks it; a console that starts it (this file is then the program in that console); and a screen reader.

A request and an answer are each four bytes of length, the lowest first, and so many bytes of JSON (pkg/agent/channel).
"""
import contextlib
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import sys
import threading
import time

WITHIN = 120


class Socket:
    """The pipe as a socket, everywhere but on Windows."""

    def __init__(self, name):
        self.name, self.listening = name, socket.socket(socket.AF_UNIX)
        self.listening.bind(name)
        self.listening.listen()

    def visit(self):
        with socket.socket(socket.AF_UNIX) as one:
            one.connect(self.name)

    def taken(self, last):
        stream, _ = self.listening.accept()
        if last:
            self.close()
        return stream.makefile("rwb", buffering=0), stream.close

    def close(self):
        self.listening.close()


class Pipe:
    """A named pipe of Windows. The next instance is there before the last one is served, or a client would find nobody."""

    def __init__(self, name):
        import ctypes
        import msvcrt

        self.kernel, self.handles, self.name = ctypes.WinDLL("kernel32", use_last_error=True), msvcrt, name
        self.kernel.CreateNamedPipeW.restype = ctypes.c_void_p
        self.kernel.CreateNamedPipeW.argtypes = [ctypes.c_wchar_p, *[ctypes.c_uint32] * 6, ctypes.c_void_p]
        for call in (self.kernel.ConnectNamedPipe, self.kernel.CloseHandle):
            call.argtypes = [ctypes.c_void_p, ctypes.c_void_p][:2 if call is self.kernel.ConnectNamedPipe else 1]
        self.ready = self.made()

    def made(self):
        both, reject_remote, unlimited = 3, 8, 255
        handle = self.kernel.CreateNamedPipeW(self.name, both, reject_remote, unlimited, 1 << 16, 1 << 16, 0, None)
        if handle in (None, 2 ** 64 - 1):
            raise OSError(f"{self.name} could not be made")
        return handle

    def visit(self):
        open(self.name, "r+b", buffering=0).close()

    def taken(self, last):
        self.kernel.ConnectNamedPipe(self.ready, None)
        handle, self.ready = self.ready, None if last else self.made()
        stream = os.fdopen(self.handles.open_osfhandle(handle, os.O_BINARY), "r+b", buffering=0)
        return stream, stream.close

    def close(self):
        if self.ready:
            self.kernel.CloseHandle(self.ready)
            self.ready = None


def whole(stream, count):
    held = b""
    while len(held) < count:
        more = stream.read(count - len(held))
        if not more:
            raise OSError("the program ended in the middle of a request")
        held += more
    return held


class Recorder:
    """Answers `times` requests with the results of `answers`, by their command or "*", or refuses with {"refused": ERROR}, drops one
    more, and is gone."""

    over = False

    def __init__(self, name, version, answers, times):
        self.pipe, self.version, self.answers = (Pipe if os.name == "nt" else Socket)(name), version, answers
        self.asked = []
        self.thread = threading.Thread(target=self.serve, args=(times,), daemon=True)
        self.thread.start()

    def serve(self, times):
        for left in reversed(range(times + 1)):
            stream, close = self.pipe.taken(not left)
            if self.over:
                return close()
            if left:
                request = json.loads(whole(stream, struct.unpack("<I", whole(stream, 4))[0]))
                self.asked.append(request)
                command = request["command"]
                result = self.answers.get(command, self.answers.get("*"))
                outcome = {"ok": False, "error": result["refused"]} if "refused" in result else {"ok": True, "result": result}
                answer = json.dumps({"schemaVersion": self.version, "command": command, **outcome}).encode()
                stream.write(struct.pack("<I", len(answer)) + answer)
                stream.read(1)
            close()

    def close(self):
        """Windows closes no pipe that a thread still waits at, it waits with it. So somebody comes who says nothing, and the thread
        goes. One that doesn't go within five seconds keeps its pipe until the runner ends."""
        self.over = True
        for _ in range(50):
            if not self.thread.is_alive():
                return self.pipe.close()
            with contextlib.suppress(OSError):
                self.pipe.visit()
            self.thread.join(0.1)


def end(process):
    """Ends a program without a word and with the status 1. os.kill can't do that on Windows, where 1 is Ctrl+Break to it."""
    if os.name != "nt":
        return os.kill(process, 9)
    import ctypes

    kernel, may_end = ctypes.WinDLL("kernel32", use_last_error=True), 1
    kernel.OpenProcess.restype = ctypes.c_void_p
    kernel.TerminateProcess.argtypes, kernel.CloseHandle.argtypes = [ctypes.c_void_p, ctypes.c_uint32], [ctypes.c_void_p]
    handle = kernel.OpenProcess(may_end, False, process)
    if not handle:
        raise OSError(f"the program {process} can't be ended: {ctypes.FormatError(ctypes.get_last_error())}")
    ended = kernel.TerminateProcess(handle, 1)
    kernel.CloseHandle(handle)
    if not ended:
        raise OSError(f"the program {process} did not end")


def windows_that_answer(process):
    """How many visible BattlePlan windows answer a screen reader's WM_GETOBJECT for the whole window."""
    import ctypes
    from ctypes import wintypes

    ASKS, WHOLE_WINDOW, WAITS, WITHIN = 0x003D, -25, 1, 10_000
    user, answered = ctypes.WinDLL("user32"), []
    each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.EnumWindows.argtypes = [each, wintypes.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)]

    def look(window, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == process and user.IsWindowVisible(window):
            # Windows can host an answering input indicator in this process.
            # X7 compares the SDL and winit application windows by these classes.
            name = ctypes.create_unicode_buffer(256)
            user.GetClassNameW(window, name, len(name))
            if name.value not in ("SDL_app", "Window Class"):
                return True
            answer = ctypes.c_size_t()
            user.SendMessageTimeoutW(window, ASKS, 0, WHOLE_WINDOW, WAITS, WITHIN, ctypes.byref(answer))
            answered.append(answer.value != 0)
        return True

    user.EnumWindows(each(look), 0)
    return sum(answered)


def plain(screen):
    """The text of a screen without what moves the cursor and without blanks: the console puts lines and gaps as it likes."""
    return re.sub(r"[\s\x00-\x1f\x7f]", "", re.sub(r"\x1b(\[[^@-~]*[@-~]|\][^\x07\x1b]*(\x07|\x1b\\)|.)", "", screen, flags=re.S))


def pseudo_console(words, environment, folder):
    """Runs a command in a console that nobody sees and returns all that came onto its screen."""
    import ctypes
    from ctypes import wintypes
    import msvcrt

    WITH_ATTRIBUTES, WITH_VARIABLES, THE_CONSOLE, HANDLE = 0x00080000, 0x00000400, 0x00020016, ctypes.c_void_p
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)

    class Size(ctypes.Structure):
        _fields_ = [("x", ctypes.c_short), ("y", ctypes.c_short)]

    class Startup(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), *((name, wintypes.LPWSTR) for name in ("reserved", "desktop", "title")),
                    *((name, wintypes.DWORD) for name in ("x", "y", "wide", "high", "columns", "rows", "fill", "flags")), ("show", wintypes.WORD), ("more", wintypes.WORD),
                    *((name, HANDLE) for name in ("rest", "input", "output", "error", "attributes"))]

    class Started(ctypes.Structure):
        _fields_ = [("process", HANDLE), ("thread", HANDLE), ("pid", wintypes.DWORD), ("tid", wintypes.DWORD)]

    kernel.CreatePipe.argtypes = [ctypes.POINTER(HANDLE), ctypes.POINTER(HANDLE), HANDLE, wintypes.DWORD]
    kernel.CreatePseudoConsole.argtypes = [Size, HANDLE, HANDLE, wintypes.DWORD, ctypes.POINTER(HANDLE)]
    kernel.InitializeProcThreadAttributeList.argtypes = [HANDLE, wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(ctypes.c_size_t)]
    kernel.UpdateProcThreadAttribute.argtypes = [HANDLE, wintypes.DWORD, ctypes.c_size_t, HANDLE, ctypes.c_size_t, HANDLE, HANDLE]
    kernel.CreateProcessW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, HANDLE, HANDLE, wintypes.BOOL, wintypes.DWORD, HANDLE, wintypes.LPCWSTR, HANDLE, HANDLE]
    kernel.WaitForSingleObject.argtypes, kernel.TerminateProcess.argtypes = [HANDLE, wintypes.DWORD], [HANDLE, wintypes.UINT]
    for call in (kernel.CloseHandle, kernel.ClosePseudoConsole, kernel.DeleteProcThreadAttributeList):
        call.argtypes = [HANDLE]

    def did(worked, what):
        if not worked:
            raise OSError(f"{what}: {ctypes.FormatError(ctypes.get_last_error())}")

    pipes, console, needed = [HANDLE() for _ in range(4)], HANDLE(), ctypes.c_size_t()
    read_input, write_input, read_output, write_output = pipes
    did(kernel.CreatePipe(ctypes.byref(read_input), ctypes.byref(write_input), None, 0), "no pipe for the console")
    did(kernel.CreatePipe(ctypes.byref(read_output), ctypes.byref(write_output), None, 0), "no pipe for the console")
    did(kernel.CreatePseudoConsole(Size(1000, 3000), read_input, write_output, 0, ctypes.byref(console)) == 0, "no console")
    kernel.CloseHandle(read_input)
    kernel.CloseHandle(write_output)
    screen = []
    reader = threading.Thread(target=lambda: screen.append(os.fdopen(msvcrt.open_osfhandle(read_output.value, os.O_RDONLY), "rb").read()), daemon=True)
    reader.start()
    kernel.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(needed))
    attributes = ctypes.create_string_buffer(needed.value)
    did(kernel.InitializeProcThreadAttributeList(attributes, 1, 0, ctypes.byref(needed)), "no list for the console")
    did(kernel.UpdateProcThreadAttribute(attributes, 0, THE_CONSOLE, console, ctypes.sizeof(HANDLE), None, None), "the console was not taken")
    startup, started = Startup(cb=ctypes.sizeof(Startup)), Started()
    startup.attributes = ctypes.cast(attributes, HANDLE).value
    variables = ctypes.create_unicode_buffer("".join(f"{name}={environment[name]}\0" for name in sorted(environment, key=str.upper)) + "\0")
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(words))
    did(kernel.CreateProcessW(None, line, None, None, False, WITH_ATTRIBUTES | WITH_VARIABLES, variables, str(folder), ctypes.byref(startup), ctypes.byref(started)), words[0])
    if kernel.WaitForSingleObject(started.process, 8 * WITHIN * 1000):
        kernel.TerminateProcess(started.process, 1)
    kernel.CloseHandle(started.thread)
    kernel.CloseHandle(started.process)
    kernel.ClosePseudoConsole(console)
    kernel.DeleteProcThreadAttributeList(attributes)
    kernel.CloseHandle(write_input)
    reader.join(WITHIN)
    return b"".join(screen).decode("utf-8", "replace")


def in_a_console(commands, environment, folder):
    """What each command shows on the console it is started from: `said`, and `attached` for one whose output goes elsewhere."""
    if os.name != "nt":
        raise OSError("only Windows has programs without a console of their own: say \"only\": \"windows\"")
    asked, told = Path(folder) / "console-asked.json", Path(folder) / "console-told.json"
    asked.write_text(json.dumps(commands), encoding="utf-8")
    screen = plain(pseudo_console([sys.executable, str(Path(__file__).resolve()), str(asked), str(told)], environment, folder))
    if not told.is_file():
        raise OSError(f"the program in the console did not come to its end: {screen[-1500:]}")
    answer = json.loads(told.read_text(encoding="utf-8"))
    for at, each in enumerate(answer["said"]):
        each["screen"] = screen.partition(f"<<begin{at}>>")[2].partition(f"<<end{at}>>")[0]
    return answer


def in_the_console(asked, told):
    """The program in the console: starts each command twice, as a shell does that hands its handles on and as one that does not."""
    import ctypes
    import msvcrt

    kernel, said = ctypes.WinDLL("kernel32", use_last_error=True), []
    kernel.SetStdHandle.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
    comes, goes = open("CONIN$", encoding="utf-8"), open("CONOUT$", "w", encoding="utf-8")
    for which, stream in ((-10, comes), (-11, goes), (-12, goes)):
        kernel.SetStdHandle(which & 0xFFFFFFFF, msvcrt.get_osfhandle(stream.fileno()))
    commands = json.loads(Path(asked).read_text(encoding="utf-8"))
    for words, inherited in ((words, inherited) for words in commands for inherited in (True, False)):
        print(f"<<begin {len(said)}>>", file=goes, flush=True)
        try:
            status = subprocess.run(words, timeout=WITHIN, **({"stdin": comes, "stdout": goes, "stderr": goes} if inherited else {})).returncode
        except subprocess.TimeoutExpired:
            status = None
        print(f"<<end {len(said)}>>", file=goes, flush=True)
        said.append({"words": words[1:], "inherited": inherited, "exit": status})
    server = subprocess.Popen([commands[0][0], "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    there, attached, until = (ctypes.c_uint32 * 64)(), False, time.monotonic() + WITHIN
    while not attached and server.poll() is None and time.monotonic() < until:
        attached = server.pid in there[:kernel.GetConsoleProcessList(there, len(there))]
        time.sleep(0.05)
    server.stdin.close()
    server.wait(WITHIN)
    Path(told).write_text(json.dumps({"said": said, "attached": attached}), encoding="utf-8")


if __name__ == "__main__":
    in_the_console(*sys.argv[1:])
