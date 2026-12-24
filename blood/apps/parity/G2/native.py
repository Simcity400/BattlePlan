"""What the comparisons of unit G2 do with Windows themselves: look at pipes, serve one, hold a file, and run a program with little memory."""
import ctypes
from ctypes import wintypes
import re
import subprocess
import time

kernel, rights, inner = ctypes.WinDLL("kernel32", use_last_error=True), ctypes.WinDLL("advapi32", use_last_error=True), ctypes.WinDLL("ntdll")
handle, number = ctypes.c_void_p, wintypes.DWORD
NONE = 2 ** 64 - 1
for library, name, result, arguments in [
    (kernel, "CreateFileW", handle, [ctypes.c_wchar_p, number, number, handle, number, number, handle]),
    (kernel, "CloseHandle", wintypes.BOOL, [handle]),
    (kernel, "WaitNamedPipeW", wintypes.BOOL, [ctypes.c_wchar_p, number]),
    (kernel, "CreateNamedPipeW", handle, [ctypes.c_wchar_p] + [number] * 6 + [handle]),
    (kernel, "ConnectNamedPipe", wintypes.BOOL, [handle, handle]),
    (kernel, "ReadFile", wintypes.BOOL, [handle, handle, number, handle, handle]),
    (kernel, "WriteFile", wintypes.BOOL, [handle, ctypes.c_char_p, number, handle, handle]),
    (kernel, "GetCurrentThread", handle, []),
    (kernel, "CreateJobObjectW", handle, [handle, ctypes.c_wchar_p]),
    (kernel, "SetInformationJobObject", wintypes.BOOL, [handle, ctypes.c_int, handle, number]),
    (kernel, "AssignProcessToJobObject", wintypes.BOOL, [handle, handle]),
    (rights, "GetSecurityInfo", number, [handle, ctypes.c_int, number, handle, handle, handle, handle, ctypes.POINTER(handle)]),
    (rights, "ConvertSecurityDescriptorToStringSecurityDescriptorW", wintypes.BOOL, [handle, number, number, ctypes.POINTER(ctypes.c_wchar_p), handle]),
    (rights, "ImpersonateNamedPipeClient", wintypes.BOOL, [handle]),
    (rights, "RevertToSelf", wintypes.BOOL, []),
    (rights, "OpenThreadToken", wintypes.BOOL, [handle, number, wintypes.BOOL, ctypes.POINTER(handle)]),
    (rights, "GetTokenInformation", wintypes.BOOL, [handle, ctypes.c_int, handle, number, handle]),
    (inner, "NtQueryInformationFile", ctypes.c_long, [handle, handle, handle, number, ctypes.c_int]),
    (inner, "NtResumeProcess", ctypes.c_long, [handle]),
]:
    call = getattr(library, name)
    call.restype, call.argtypes = result, arguments


def opened(name, tries=200, flags=0):
    """A client's end of a pipe, for one who says who he is and no more."""
    for _ in range(tries):
        pipe = kernel.CreateFileW(name, 0xC0000000, 7, None, 3, 0x00110000 | flags, None)
        if pipe not in (None, NONE):
            return pipe
        time.sleep(0.02)
    raise RuntimeError(f"nobody serves {name}")


def hang_up(name, pipe, lines):
    """Ends a call. A server with many lines only counts it when it has taken it, and then it opens the next line."""
    if lines:
        kernel.WaitNamedPipeW(name, 10000)
    kernel.CloseHandle(pipe)


def rights_of(name, lines=False):
    """Who may open a pipe, and how it is made: the kind (2: not from another computer), and its room."""
    pipe = opened(name)
    held, text = handle(), ctypes.c_wchar_p()
    code = rights.GetSecurityInfo(pipe, 6, 7, None, None, None, None, ctypes.byref(held))
    rights.ConvertSecurityDescriptorToStringSecurityDescriptorW(held, 1, 7, ctypes.byref(text), None)
    room, status = (wintypes.ULONG * 10)(), (ctypes.c_uint64 * 2)()
    inner.NtQueryInformationFile(pipe, status, room, 40, 24)
    hang_up(name, pipe, lines)
    text = re.sub(r"S-1-5-21-[0-9-]+", "USER", text.value or "")
    return f"{code} {text} kind {room[0]} open {room[1]} lines {room[2]:#x} room {room[4]} {room[6]}"


def client_seen(name, ask):
    """Serves a pipe, lets `ask` begin a program that calls it, and says how much of itself the caller gives: 1 who it is,
    2 to act for it. It reads the whole question, so that hanging up comes after it and not in the middle."""
    pipe = kernel.CreateNamedPipeW(name, 3, 8, 1, 65536, 65536, 0, None)
    ran = ask()
    kernel.ConnectNamedPipe(pipe, None)
    room, moved, token, level = ctypes.create_string_buffer(65536), number(), handle(), number()
    kernel.ReadFile(pipe, room, 4, ctypes.byref(moved), None)
    assert rights.ImpersonateNamedPipeClient(pipe)
    got = rights.OpenThreadToken(kernel.GetCurrentThread(), 8, True, ctypes.byref(token))
    if got:
        rights.GetTokenInformation(token, 9, ctypes.byref(level), 4, ctypes.byref(moved))
    rights.RevertToSelf()
    kernel.ReadFile(pipe, room, int.from_bytes(room.raw[:4], "little"), ctypes.byref(moved), None)
    for one in (token, pipe):
        kernel.CloseHandle(one)
    out = ran.communicate(timeout=60)[0].decode().replace("\r\n", "\n").split("\n")
    return [f"level {level.value if got else 'none'}", *out[:1]]


def say_raw(name, *parts):
    """Sends bytes as they are and hangs up."""
    pipe, moved = opened(name), number()
    for part in parts:
        kernel.WriteFile(pipe, part, len(part), ctypes.byref(moved), None)
    hang_up(name, pipe, True)


def say(pipe, *parts):
    """Sends bytes over a line that stays open."""
    moved = number()
    for part in parts:
        assert kernel.WriteFile(pipe, part, len(part), ctypes.byref(moved), None)


def hear(pipe, length):
    """So many bytes from an open line, or fewer and Windows' number for how it ended."""
    room, moved, heard = ctypes.create_string_buffer(65536), number(), b""
    while len(heard) < length:
        if not kernel.ReadFile(pipe, room, min(65536, length - len(heard)), ctypes.byref(moved), None):
            return heard, ctypes.get_last_error()
        heard += room.raw[:moved.value]
    return heard, 0


class Held:
    """A file that nobody else may open meanwhile."""

    def __init__(self, path):
        self.path = path

    def __enter__(self):
        self.file = kernel.CreateFileW(str(self.path), 0x80000000, 0, None, 3, 0x80, None)
        assert self.file not in (None, NONE)

    def __exit__(self, *_):
        kernel.CloseHandle(self.file)


class Basic(ctypes.Structure):
    _fields_ = [("times", ctypes.c_int64 * 2), ("flags", number), ("least", ctypes.c_size_t), ("most", ctypes.c_size_t), ("active", number), ("affinity", ctypes.c_size_t), ("priority", number), ("scheduling", number)]


class Limits(ctypes.Structure):
    _fields_ = [("basic", Basic), ("moved", ctypes.c_uint64 * 6), ("process", ctypes.c_size_t), ("job", ctypes.c_size_t), ("peak", ctypes.c_size_t), ("peak_of_all", ctypes.c_size_t)]


def with_little_memory(words, megabytes, **given):
    """Runs a program that gets no more memory than this and ends with us. Answers what it wrote and how it ended."""
    job, limits = kernel.CreateJobObjectW(None, None), Limits()
    limits.basic.flags, limits.process = 0x100 | 0x2000, megabytes << 20
    assert kernel.SetInformationJobObject(job, 9, ctypes.byref(limits), ctypes.sizeof(limits))
    ran = subprocess.Popen([str(word) for word in words], stdout=subprocess.PIPE, stderr=subprocess.PIPE, creationflags=4, **given)
    assert kernel.AssignProcessToJobObject(job, int(ran._handle))
    inner.NtResumeProcess(int(ran._handle))
    out, err = ran.communicate(timeout=600)
    kernel.CloseHandle(job)
    return out, err, ran.returncode
