"""At what level the graphics driver's own threads stand in a running program (Windows): a picture waits for them as it does for the thread that draws."""
import ctypes as c
from ctypes import wintypes as w

HIGHEST = 2


class ThreadEntry(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("tid", w.DWORD), ("pid", w.DWORD), ("base", w.LONG), ("delta", w.LONG), ("flags", w.DWORD)]


def _libraries():
    k, nt, ps = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("ntdll"), c.WinDLL("psapi")
    k.CreateToolhelp32Snapshot.argtypes, k.CreateToolhelp32Snapshot.restype = [w.DWORD, w.DWORD], w.HANDLE
    k.Thread32First.argtypes = k.Thread32Next.argtypes = [w.HANDLE, c.POINTER(ThreadEntry)]
    k.OpenProcess.argtypes = k.OpenThread.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    k.OpenProcess.restype = k.OpenThread.restype = w.HANDLE
    k.GetThreadPriority.argtypes = k.CloseHandle.argtypes = [w.HANDLE]
    nt.NtQueryInformationThread.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.ULONG, c.c_void_p]
    ps.EnumProcessModulesEx.argtypes = [w.HANDLE, c.c_void_p, w.DWORD, c.c_void_p, w.DWORD]
    ps.GetModuleFileNameExW.argtypes = [w.HANDLE, c.c_void_p, c.c_wchar_p, w.DWORD]
    return k, nt, ps


def of_driver(path):
    """Windows keeps every driver there, whoever made it."""
    return "\\driverstore\\" in path.lower()


def begun_in(address, modules):
    """The file of the library that `address` lies in: `modules` are (where it begins, file)."""
    return max((one for one in modules if one[0] <= address), default=(0, ""))[1]


def levels(pid):
    """[(library, level)] of each thread that a graphics driver began in the program."""
    k, nt, ps = _libraries()
    process = k.OpenProcess(0x0410, False, pid)
    if not process:
        raise c.WinError(c.get_last_error())
    try:
        room, got, modules = (c.c_void_p * 2048)(), w.DWORD(), []
        ps.EnumProcessModulesEx(process, room, c.sizeof(room), c.byref(got), 3)
        for at in room[:got.value // c.sizeof(c.c_void_p)]:
            name = c.create_unicode_buffer(1024)
            ps.GetModuleFileNameExW(process, at, name, 1024)
            modules.append((at or 0, name.value))
    finally:
        k.CloseHandle(process)
    snapshot, entry, out = k.CreateToolhelp32Snapshot(4, 0), ThreadEntry(size=c.sizeof(ThreadEntry)), []
    more = k.Thread32First(snapshot, c.byref(entry))
    while more:
        thread = k.OpenThread(0x0040, False, entry.tid) if entry.pid == pid else None
        if thread:
            begins = c.c_void_p()
            nt.NtQueryInformationThread(thread, 9, c.byref(begins), c.sizeof(begins), None)
            path = begun_in(begins.value or 0, modules)
            if of_driver(path):
                out.append((path.replace("/", "\\").rsplit("\\", 1)[-1], k.GetThreadPriority(thread)))
            k.CloseHandle(thread)
        more = k.Thread32Next(snapshot, c.byref(entry))
    k.CloseHandle(snapshot)
    return sorted(out)
