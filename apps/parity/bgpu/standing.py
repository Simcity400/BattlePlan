"""Whether a thread in a call that takes the device's lock stands as high as the one that keeps the window awake (Windows, no card).

    python standing.py WGPU_NATIVE_DLL"""
import ctypes
import os
import sys
import threading
import time

library, system = ctypes.CDLL(os.path.abspath(sys.argv[1])), ctypes.WinDLL("kernel32")
system.GetCurrentThread.restype = system.OpenThread.restype = ctypes.c_void_p
system.GetThreadPriority.argtypes, system.SetThreadPriority.argtypes = [ctypes.c_void_p], [ctypes.c_void_p, ctypes.c_int]
library.wgpuDevicePoll.argtypes = [ctypes.c_uint64, ctypes.c_uint32, ctypes.c_uint64]
library.wgpuSurfaceKeepAwake.argtypes = [ctypes.c_uint64, ctypes.c_uint64, ctypes.c_uint32]
ABOVE, seen = 1, {}


def ask(number, over):
    number.append(system.GetCurrentThreadId())
    while not over.is_set():
        library.wgpuDevicePoll(0, 0, 0)


def heights(seconds=1.0):
    number, over = [], threading.Event()
    thread = threading.Thread(target=ask, args=(number, over))
    thread.start()
    while not number:
        time.sleep(0.001)
    hand, found, end = system.OpenThread(0x0040, False, number[0]), set(), time.monotonic() + seconds
    while time.monotonic() < end:
        found.add(system.GetThreadPriority(hand))
    over.set()
    thread.join()
    return sorted(found)


sys.setswitchinterval(1e-5)
usual = heights()
system.SetThreadPriority(system.GetCurrentThread(), ABOVE)
library.wgpuSurfaceKeepAwake(0, 0, 1)
awake = heights()
library.wgpuSurfaceKeepAwake(0, 0, 0)
after = heights()
good = (usual, awake, after) == ([0], [0, ABOVE], [0])
print(f"{'PASS' if good else 'FAIL'} standing: levels of a thread that asks the card: {usual}, while a window is kept awake {awake}, afterwards {after}")
sys.exit(not good)
