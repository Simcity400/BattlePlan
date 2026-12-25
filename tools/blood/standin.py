"""Stands in for the recorder: a pipe of its own that answers what battleplan-cli asks it (tools/blood/asks.py, Python 3.11+).

A request and an answer are each four bytes of length, the lowest first, and so many bytes of JSON (app-agent/src/channel.rs).
"""
import json
import os
import socket
import struct
import threading


class Socket:
    """The pipe as a socket, everywhere but on Windows."""

    def __init__(self, name):
        self.listening = socket.socket(socket.AF_UNIX)
        self.listening.bind(name)
        self.listening.listen()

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
    """Answers `times` requests with the results of `answers`, by their command or "*", drops one more, and is gone."""

    def __init__(self, name, version, answers, times):
        self.pipe, self.version, self.answers = (Pipe if os.name == "nt" else Socket)(name), version, answers
        self.asked = []
        self.thread = threading.Thread(target=self.serve, args=(times,), daemon=True)
        self.thread.start()

    def serve(self, times):
        for left in reversed(range(times + 1)):
            stream, close = self.pipe.taken(not left)
            if left:
                request = json.loads(whole(stream, struct.unpack("<I", whole(stream, 4))[0]))
                self.asked.append(request)
                command = request["command"]
                answer = json.dumps({"schemaVersion": self.version, "ok": True, "command": command, "result": self.answers.get(command, self.answers.get("*"))}).encode()
                stream.write(struct.pack("<I", len(answer)) + answer)
                stream.read(1)
            close()

    def close(self):
        self.pipe.close()


def windows_that_answer(process):
    """How many of the visible windows of a process answer the first question of a screen reader (WM_GETOBJECT for the whole window)."""
    import ctypes
    from ctypes import wintypes

    ASKS, WHOLE_WINDOW, WAITS, WITHIN = 0x003D, -25, 1, 10_000
    user, answered = ctypes.WinDLL("user32"), []
    each = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.EnumWindows.argtypes = [each, wintypes.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)]

    def look(window, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == process and user.IsWindowVisible(window):
            answer = ctypes.c_size_t()
            user.SendMessageTimeoutW(window, ASKS, 0, WHOLE_WINDOW, WAITS, WITHIN, ctypes.byref(answer))
            answered.append(answer.value != 0)
        return True

    user.EnumWindows(each(look), 0)
    return sum(answered)
