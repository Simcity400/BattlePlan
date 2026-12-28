"""slabs.py PID: how full the pages of small blocks of a running Blood program are, and by whom they are held (std/rt/slab.blood). The runtime's chunks (2 MiB reserved, the header at the aligned MiB): slabs by what is in them, and what is committed for nothing."""
import ctypes as C
import struct
import sys


class Region(C.Structure):
    _fields_ = [("base", C.c_uint64), ("alloc", C.c_uint64), ("_1", C.c_uint32), ("_2", C.c_uint32), ("size", C.c_uint64), ("state", C.c_uint32), ("_3", C.c_uint32), ("type", C.c_uint32)]


K = C.WinDLL("kernel32")
K.OpenProcess.restype = C.c_void_p
K.VirtualQueryEx.argtypes, K.VirtualQueryEx.restype = [C.c_void_p, C.c_uint64, C.POINTER(Region), C.c_size_t], C.c_size_t
K.ReadProcessMemory.argtypes = [C.c_void_p, C.c_uint64, C.c_void_p, C.c_size_t, C.POINTER(C.c_size_t)]


def read(handle, at, count):
    out, got = C.create_string_buffer(count), C.c_size_t(0)
    K.ReadProcessMemory(handle, at, out, count, C.byref(got))
    return out.raw[:got.value]


def regions(handle):
    """By allocation: committed, reserved, and the committed parts."""
    at, one, out = 0, Region(), {}
    while K.VirtualQueryEx(handle, at, C.byref(one), C.sizeof(one)):
        if one.type == 0x20000:
            own = out.setdefault(one.alloc, [0, 0, []])
            own[1] += one.size
            if one.state == 0x1000:
                own[0] += one.size
                own[2].append((one.base, one.size))
        at = one.base + one.size
    return out


M = 1 << 20
def say(handle):
    h = int(handle); live, pages = {1: 0, 2: 0}, {1: 0, 2: 0}; chunks = committed = gone = gone_bytes = fresh = empty = 0; other = 0; hist = [0] * 11; lost = [0, 0.0, 0]; low = [0, 0]; by = {}
    for at, (com, res, parts) in regions(h).items():
        if res != 2 * M or not parts: continue
        c = (at + M - 1) & ~(M - 1); own = {b: s for b, s in parts}
        head = read(h, c, 32)
        if len(head) < 32: other += com; continue
        left, base, upto, _ = struct.unpack("<4Q", head)
        if base != at or not 0 < left <= 63: other += com; continue
        chunks += 1; committed += com; end = upto
        for s in range(c + 16384, c + M, 16384):
            if s >= end: break
            d = read(h, s, 72)
            if len(d) < 72: continue
            owner, out = struct.unpack_from("<QQ", d); kind = struct.unpack_from("<Q", d, 56)[0]; remote = struct.unpack_from("<q", d, 64)[0]
            whole = len(read(h, s + 4096, 8)) == 8
            if kind in (1, 2) and whole:
                n = out - remote if owner else -remote
                if n < 0 or n > 504: n = out
                live[kind] += n; pages[kind] += 1; empty += n == 0; e = by.setdefault(owner, [0, 0, 0, 0]); e[0] += 1; e[1] += n == 0; e[2] += 0 < 10 * n < (504 if kind == 1 else 252); e[3] += n * 32 * kind; lost[0] += owner == 0 and n > 0; lost[1] += n * 32 * kind if owner == 0 else 0; lost[2] += owner == 0 and n == 0; low[owner != 0] += 0 < 10 * n < (504 if kind == 1 else 252); hist[min(10, 10 * n // (504 if kind == 1 else 252))] += 1
            elif whole: fresh += 1
            else: gone += 1; gone_bytes += 4096
    return f"chunks {chunks}, committed {committed/1e6:.0f} MB (others of that size {other/1e6:.0f}); 32: {live[1]*32/1e6:.1f} live in {pages[1]*16384/1e6:.1f}, 64: {live[2]*64/1e6:.1f} in {pages[2]*16384/1e6:.1f}; {empty} empty slabs, {fresh} never used, {gone} given back ({gone_bytes/1e6:.0f} MB of first pages); by fill {hist}; without an owner {lost[0]} slabs = {lost[0]*16384/1e6:.0f} MB with {lost[1]/1e6:.1f} MB in them ({lost[2]} on the shelf or kept); under a tenth full: {low[0]} without an owner, {low[1]} with; by owner (slabs, empty, under a tenth, MB in them): " + " ".join(f"{o & 0xffffff:x}:{e[0]}/{e[1]}/{e[2]}/{e[3]/1e6:.1f}" for o, e in sorted(by.items(), key=lambda x: -x[1][1] - x[1][2])[:14])
if __name__ == "__main__":
    print(say(K.OpenProcess(0x410, False, int(sys.argv[1]))))
