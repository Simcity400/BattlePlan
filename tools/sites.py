"""Generate and check engine-sites, the collector's attach-time site locator.

usage:
  python tools/sites.py generate               write crates/engine-sites/src/generated.rs and its packed twin
                                               blood/pkg/exe/sites/generated.blood, then check
  python tools/sites.py pack                   write only the packed twin, from the committed generated.rs
  python tools/sites.py check                  locate every key in every known build
  python tools/sites.py relocate --exe P --build ID   locate every key in another executable

Code names each site by its position in the reference build: an `Rva(0x...)` key outside test
code. `generate` collects those keys and derives, from the reference build and the RE index, how
the collector finds each one. A function holding a code key is fingerprinted over its .pdata
range: a hash of its bytes with the fields that change when code or data moves masked out (rel32
branches, RIP-relative and image-relative displacements, jump-table entries, and the source-line
arguments of the game's log and assert calls). A unique fingerprint is found by enumerating .pdata;
an ambiguous or unwound function is reached through a rel32, RIP-relative or vtable-slot reference
from a function already found and must match its fingerprint there. Vtables come from RTTI (a hash
of the type name and the subobject offset); globals from operands of located code. Each vtable
also records its slot count and the functions that construct its class, which witness the class's
layout on builds whose layouts were not checked.

Known builds (BUILDS) are read from the RE tool's pinned executables. A non-reference build is
checked against the addresses recorded for it in HOI4RE_DATA/sites/<build>.json
({"<reference rva>": rva}); `relocate` writes that file for a new build from what the locator finds.
An optional `layouts` object in that file maps a published vtable key (by its unique name or
reference RVA in hex) to its `vtable` position and
the `functions` whose exact code witnesses its layout on that build. All positions are RVAs in
the pinned build. The witnesses match the full function and its position relative to its vtable.
Each virtual witness also matches the vtable slot that reaches it.
An entry {"caller": rva, "callee": rva} witnesses a leaf constructor reached by a direct call
from an exact unwind function. The locator checks the complete caller and callee.
They do not locate code keys or verify other layouts. LAYOUT_BUILDS also checks this evidence for
builds whose full relocation is still pending.
An optional `code` object maps reference keys to their verified instruction positions in that
build. Each position must lie in a uniquely fingerprinted unwind range for the exact executable.
For a build with changed fields, `functions` maps reference function starts to verified functions
with the same length and instruction positions. They retain all operand checks. `callees` maps
other changed functions only for checking calls to their entry points, never their interiors.
`slots` lists verified tables whose virtual slot count changed. These records, and the additional
layout witnesses for that build, require the exact executable digest.
Builds in engine_sites::LAYOUT_CHECKED are checked with their layouts checked as well. To change the
reference: relocate the old one while it is still the reference, put the new one first in BUILDS,
move each key to its position there (its sites/<build>.json), and generate; published names move
with their keys. Then relocate every other build against the new spec and check.
Needs Python 3.11, capstone and numpy.
Set HOI4RE_DATA to the RE data directory if hoi4re is not on PATH.
"""
import argparse
import bisect
import collections
import hashlib
import json
import os
import re
import shutil
import struct
import sys
import tempfile

import capstone
import numpy as np
from capstone import x86

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DATA = os.environ.get("HOI4RE_DATA", "")
if not DATA and (hoi4re := shutil.which("hoi4re")):
    DATA = os.path.join(os.path.dirname(hoi4re), "hoi4re", "data")
INDEX = os.path.join(DATA, "builds", "{build}", "index.sqlite3")
OUTPUT = os.path.join(ROOT, "crates", "engine-sites", "src", "generated.rs")
PACKED = os.path.join(ROOT, "blood", "pkg", "exe", "sites", "generated.blood")
LIB = os.path.join(ROOT, "crates", "engine-sites", "src", "lib.rs")
U64 = (1 << 64) - 1
IMAGE_BASE = 0x140000000
M1, M2, M3 = 0x9E3779B97F4A7C15, 0xBF58476D1CE4E5B9, 0x94D049BB133111EB
SOURCE_SUFFIXES = (b".cpp", b".h", b".hpp", b".c", b".inl", b".cc")
ARGS = (x86.X86_REG_RCX, x86.X86_REG_RDX, x86.X86_REG_R8, x86.X86_REG_R9)
ARGS32 = (x86.X86_REG_ECX, x86.X86_REG_EDX, x86.X86_REG_R8D, x86.X86_REG_R9D)
ORIGINAL = 32
WITNESS_LIMIT = 1024


def fingerprint(data, mask=()):
    """The 64-bit hash engine-sites computes: length, then 8-byte words with masked fields zeroed."""
    buf = bytearray(data)
    for k in mask:
        buf[k:k + 4] = b"\0\0\0\0"
    n = len(buf)
    buf += b"\0" * (-n % 8)
    h = (n * M1) & U64
    for w in struct.unpack("<%dQ" % (len(buf) // 8), buf):
        h = ((h ^ w) * M2) & U64
        h ^= h >> 29
    h ^= h >> 32
    h = (h * M3) & U64
    return h ^ (h >> 29)


HEAD = 16


def head(data, mask):
    """The prefilter engine-sites checks before a full fingerprint: the first 16 bytes, masked."""
    h = bytearray(data[:HEAD])
    for k in mask:
        if k >= len(h):
            break
        h[k:min(k + 4, len(h))] = bytes(min(k + 4, len(h)) - k)
    return fingerprint(h)


class Image:
    """A PE32+ image laid out at its RVAs, its sections, .pdata ranges and RTTI."""

    def __init__(self, path, build=None):
        self.build = build
        self._leaves = {}
        self._matches = {}
        raw = open(path, "rb").read()
        pe = struct.unpack_from("<I", raw, 0x3C)[0]
        nsec = struct.unpack_from("<H", raw, pe + 6)[0]
        opt = pe + 24
        self.image_base = struct.unpack_from("<Q", raw, opt + 24)[0]
        size = struct.unpack_from("<I", raw, opt + 56)[0]
        self.img = bytearray(size)
        self.sections = {}
        sec = opt + struct.unpack_from("<H", raw, pe + 20)[0]
        for i in range(nsec):
            o = sec + 40 * i
            name = raw[o:o + 8].rstrip(b"\0").decode()
            vsize, va, rsize, rptr = struct.unpack_from("<IIII", raw, o + 8)
            self.img[va:va + min(vsize, rsize)] = raw[rptr:rptr + min(vsize, rsize)]
            self.sections[name] = (va, va + vsize)
        p0, p1 = self.sections[".pdata"]
        ranges = []
        for o in range(p0, p1 - 11, 12):
            b, e, _ = struct.unpack_from("<III", self.img, o)
            if b == 0:
                break
            ranges.append((b, e))
        self.ranges = sorted(set(ranges))
        self.starts = [b for b, _ in self.ranges]
        self.ends = {b: e for b, e in self.ranges}
        self.by_len = collections.defaultdict(list)
        for b, e in self.ranges:
            self.by_len[e - b].append(b)
        self.md = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
        self.md.detail = True
        self._analysis = {}
        self._rtti = None
        self._refs = None

    def section(self, rva):
        for name, (a, b) in self.sections.items():
            if a <= rva < b:
                return name

    def range_of(self, rva):
        i = bisect.bisect_right(self.starts, rva) - 1
        if i >= 0 and self.ranges[i][0] <= rva < self.ranges[i][1]:
            return self.ranges[i]

    def bounds(self, rva):
        """(start, end) of the function holding rva: its .pdata range, or for code without unwind
        data the RE index function."""
        r = self.range_of(rva)
        if r or self.build is None:
            return r
        if rva not in self._leaves:
            self._leaves[rva] = leaf_bounds(self.build, rva)
        lb = self._leaves[rva]
        if lb and self.range_of(lb[0]) is None:
            return lb

    def length(self, start):
        if start in self.ends:
            return self.ends[start] - start
        return self.bounds(start)[1] - start

    def u32(self, rva):
        return struct.unpack_from("<I", self.img, rva)[0]

    def i32(self, rva):
        return struct.unpack_from("<i", self.img, rva)[0]

    def u64(self, rva):
        return struct.unpack_from("<Q", self.img, rva)[0]

    def cstring(self, rva, limit=512):
        if not 0 <= rva < len(self.img):
            return None
        end = self.img.find(b"\0", rva, rva + limit)
        return bytes(self.img[rva:end]) if end >= 0 else None

    def source_path(self, rva):
        if self.section(rva) != ".rdata":
            return False
        s = self.cstring(rva)
        return s is not None and (s == b"" or s.lower().endswith(SOURCE_SUFFIXES))

    def fingerprint_at(self, start, length, mask):
        if start < 0 or start + length > len(self.img):
            return None
        return fingerprint(self.img[start:start + length], mask)


    def analyse(self, start, length):
        """Mask and references of the function at [start, start + length).

        Recursive descent from the start: instructions reached by fall-through, rel8/rel32
        branches inside the range and jump tables. Bytes never reached (padding, byte tables) stay
        in the fingerprint unmasked. Returns (mask, edges, instruction starts) where each edge is
        (field offset, end offset, kind, target rva) and kind is 'rel', 'rip' or 'image'.
        """
        key = (start, length)
        if key in self._analysis:
            return self._analysis[key]
        end = start + length
        code = bytes(self.img[start:end])
        seen = {}
        work = [start]
        image_regs = set()
        fields = {}
        tables = []
        while work:
            pc = work.pop()
            while start <= pc < end and pc not in seen:
                insn = next(self.md.disasm(code[pc - start:pc - start + 16], pc, 1), None)
                if insn is None or pc + insn.size > end:
                    break
                seen[pc] = insn
                op = code[pc - start:pc - start + insn.size]
                nxt = pc + insn.size
                grp = insn.groups
                is_jump = x86.X86_GRP_JUMP in grp
                is_call = x86.X86_GRP_CALL in grp
                is_ret = x86.X86_GRP_RET in grp
                if (is_jump or is_call) and insn.operands and insn.operands[0].type == x86.X86_OP_IMM:
                    target = insn.operands[0].imm
                    if insn.size >= 5 and (op[-5] in (0xE8, 0xE9) or (len(op) >= 6 and op[-6] == 0x0F and 0x80 <= op[-5] <= 0x8F)):
                        if not start <= target < end:
                            fields[nxt - 4 - start] = (nxt - start, "rel", target)
                    if is_jump and start <= target < end:
                        work.append(target)
                for o in insn.operands:
                    if o.type != x86.X86_OP_MEM:
                        continue
                    if o.mem.base == x86.X86_REG_RIP:
                        target = nxt + o.mem.disp
                        if not start <= target < end:
                            fields[pc + insn.disp_offset - start] = (nxt - start, "rip", target)
                        if insn.id == x86.X86_INS_LEA and target == 0:
                            image_regs.add(insn.operands[0].reg)
                    elif insn.disp_size == 4 and (o.mem.base in image_regs or o.mem.index in image_regs) and o.mem.index:
                        disp = o.mem.disp & 0xFFFFFFFF
                        if self.section(disp) is not None:
                            fields[pc + insn.disp_offset - start] = (nxt - start, "image", disp)
                            if o.size == 4 and o.mem.scale == 4 and start <= disp < end:
                                tables.append(disp)
                if is_ret or insn.id in (x86.X86_INS_INT3, x86.X86_INS_UD2, x86.X86_INS_HLT):
                    break
                if is_jump and insn.id == x86.X86_INS_JMP:
                    if tables and insn.operands[0].type == x86.X86_OP_REG:
                        for t in tables:
                            k = t
                            while k + 4 <= end and k not in seen:
                                entry = self.u32(k)
                                if not start <= entry < end:
                                    break
                                fields[k - start] = (k + 4 - start, "table", entry)
                                work.append(entry)
                                k += 4
                        tables = []
                    break
                pc = nxt
        table_bytes = {start + k + j for k, (_, kind, _) in fields.items() if kind == "table" for j in range(4)}
        for pc in [pc for pc, insn in seen.items() if any(q in table_bytes for q in range(pc, pc + insn.size))]:
            del seen[pc]
        for k in [k for k, (_, kind, _) in fields.items()
                  if kind != "table" and any(start + k + j in table_bytes for j in range(4))]:
            del fields[k]
        covered = set(table_bytes)
        for pc, insn in seen.items():
            covered.update(range(pc, pc + insn.size))
        pc = start
        while pc < end:
            if pc in covered or self.img[pc] == 0xCC:
                pc += 1
                continue
            insn = next(self.md.disasm(code[pc - start:pc - start + 16], pc, 1), None)
            if insn is None or pc + insn.size > end or any(q in covered for q in range(pc, pc + insn.size)):
                pc += 1
                continue
            seen[pc] = insn
            covered.update(range(pc, pc + insn.size))
            op = code[pc - start:pc - start + insn.size]
            nxt = pc + insn.size
            if insn.size >= 5 and (op[-5] in (0xE8, 0xE9) or (len(op) >= 6 and op[-6] == 0x0F and 0x80 <= op[-5] <= 0x8F)) \
                    and insn.operands and insn.operands[0].type == x86.X86_OP_IMM:
                if not start <= insn.operands[0].imm < end:
                    fields[nxt - 4 - start] = (nxt - start, "rel", insn.operands[0].imm)
            for o in insn.operands:
                if o.type == x86.X86_OP_MEM and o.mem.base == x86.X86_REG_RIP and not start <= nxt + o.mem.disp < end:
                    fields[pc + insn.disp_offset - start] = (nxt - start, "rip", nxt + o.mem.disp)
            pc = nxt
        order = sorted(seen)
        for i, pc in enumerate(order):
            insn = seen[pc]
            if x86.X86_GRP_CALL not in insn.groups:
                continue
            window = []
            for q in reversed(order[max(0, i - 14):i]):
                j = seen[q]
                if x86.X86_GRP_CALL in j.groups or x86.X86_GRP_JUMP in j.groups:
                    break
                window.append(j)
            path_arg = None
            for j in window:
                if j.id == x86.X86_INS_LEA and j.operands[1].mem.base == x86.X86_REG_RIP and j.operands[0].reg in ARGS:
                    if self.source_path(j.address + j.size + j.operands[1].mem.disp):
                        path_arg = ARGS.index(j.operands[0].reg)
                        break
            if path_arg is None or path_arg + 1 >= len(ARGS):
                continue
            line_reg = ARGS32[path_arg + 1]
            for j in window:
                if j.id == x86.X86_INS_MOV and len(j.operands) == 2 and j.operands[0].type == x86.X86_OP_REG \
                        and j.operands[0].reg == line_reg and j.operands[1].type == x86.X86_OP_IMM and j.imm_size == 4:
                    fields[j.address + j.imm_offset - start] = (j.address + j.size - start, "line", None)
                    break
                if j.operands and j.operands[0].type == x86.X86_OP_REG and j.operands[0].reg in (line_reg, ARGS[path_arg + 1]):
                    break
        mask = sorted(fields)
        for a, b in zip(mask, mask[1:]):
            if b < a + 4:
                raise ValueError("overlapping fields at %#x+%#x" % (start, a))
        edges = [(k, e, kind, t) for k, (e, kind, t) in sorted(fields.items()) if kind in ("rel", "rip", "image", "table")]
        result = (mask, edges, set(seen))
        self._analysis[key] = result
        return result

    def matches(self, length, mask, value):
        """Starts of .pdata ranges of this length whose fingerprint under the mask is value."""
        key = (length, tuple(mask), value)
        if key not in self._matches:
            ranges = self.by_len.get(length, ())
            if not ranges:
                self._matches[key] = []
            else:
                first = next((s for s in ranges if self.fingerprint_at(s, length, mask) == value), None)
                want = head(self.img[first:first + length], mask) if first is not None else None
                self._matches[key] = [s for s in ranges if want is not None and head(self.img[s:s + length], mask) == want
                                      and self.fingerprint_at(s, length, mask) == value]
        return self._matches[key]


    def rtti(self):
        """{(name hash, offset): [vtable rva]} for every vtable with a complete object locator."""
        if self._rtti is not None:
            return self._rtti
        r0, r1 = self.sections[".rdata"]
        rd = np.frombuffer(bytes(self.img[r0:r1 - (r1 - r0) % 4]), dtype="<u4")
        idx = np.nonzero(rd == 1)[0]
        cols = {}
        for i in idx:
            rva = r0 + 4 * int(i)
            if rva + 24 <= r1 and self.u32(rva + 20) == rva:
                td = self.u32(rva + 12)
                name = self.cstring(td + 16)
                if name and name.startswith(b".?A"):
                    cols[rva] = (fingerprint(name), self.u32(rva + 4))
        q0 = r0 + (-r0 % 8)
        rq = np.frombuffer(bytes(self.img[q0:r1 - (r1 - q0) % 8]), dtype="<u8")
        want = np.array(sorted(cols), dtype=np.uint64) + np.uint64(self.image_base)
        hits = np.nonzero(np.isin(rq, want))[0]
        out = collections.defaultdict(list)
        for i in hits:
            vt = q0 + 8 * int(i) + 8
            col = int(rq[i]) - self.image_base
            out[cols[col]].append(vt)
        self._rtti = out
        return out

    def vtable_key(self, vt):
        col = self.u64(vt - 8) - self.image_base
        if 0 <= col < len(self.img) and self.u32(col) == 1 and self.u32(col + 20) == col:
            name = self.cstring(self.u32(col + 12) + 16)
            if name and name.startswith(b".?A"):
                return (fingerprint(name), self.u32(col + 4))


    def referencing(self, targets):
        """{target: [(range start, field offset)]}: .text fields whose rel32/RIP target is a target.

        Candidates come from a vectorised scan of every 4-byte window; each is confirmed by
        decoding its function, so only real operands remain.
        """
        t0, t1 = self.sections[".text"]
        text = np.frombuffer(bytes(self.img[t0:t1]), dtype=np.uint8).astype(np.int64)
        d = text[:-3] | (text[1:-2] << 8) | (text[2:-1] << 16) | (text[3:] << 24)
        d = np.where(d >= 1 << 31, d - (1 << 32), d)
        pos = np.arange(t0, t0 + len(d), dtype=np.int64)
        want = np.array(sorted(targets), dtype=np.int64)
        out = collections.defaultdict(list)
        cand = set()
        for extra in (0, 1, 2, 4):
            tgt = pos + 4 + extra + d
            for i in np.nonzero(np.isin(tgt, want))[0]:
                cand.add(int(pos[i]))
        for p in sorted(cand):
            r = self.bounds(p)
            if r is None:
                continue
            _, edges, _ = self.analyse(r[0], r[1] - r[0])
            for k, _, kind, t in edges:
                if r[0] + k == p and t in targets and kind in ("rel", "rip"):
                    out[t].append((r[0], k))
        return out

    def slot_count(self, vt):
        """Slots of the vtable at vt: pointers into .text, as engine-sites counts them."""
        n = 0
        while n <= 4096:
            p = self.u64(vt + 8 * n) - self.image_base
            if not 0 <= p < len(self.img) or self.section(p) != ".text":
                break
            n += 1
        return n



def layout_position(start, table):
    return fingerprint(struct.pack("<I", (start - table) & 0xffffffff))


def layout_matches(image, table, witnesses):
    if not isinstance(table, int):
        return False
    for witness in witnesses:
        length = witness["len"]
        slot = witness.get("slot")
        slot_start = image.u64(table + 8 * slot) - image.image_base if slot is not None else None
        if not any((slot_start is None or start == slot_start)
                   and layout_position(start, table) == witness["position_hash"]
                   and image.section(start) == ".text"
                   and image.fingerprint_at(start, length, ()) == witness["hash"]
                   and layout_callee_matches(image, start, witness.get("callee"))
                   for start in image.by_len.get(length, ())):
            return False
    return True


def layout_callee_matches(image, start, callee):
    if callee is None:
        return True
    call_end = start + callee["call_end"]
    target = call_end + image.i32(call_end - 4)
    length = callee["len"]
    return (image.section(target) == ".text"
            and image.section(target + length - 1) == ".text"
            and image.fingerprint_at(target, length, ()) == callee["hash"])


def locate(image, spec, layout_checked=True, identity=None):
    """(function starts, vtables, data) as {index: rva or reason}, and the layout verdict.

    Mirrors engine-sites: located parts whose own checks fail are excluded as evidence and
    everything is recomputed until no check fails.
    """
    functions, vtables, data = spec["functions"], spec["vtables"], spec["data"]
    builds = spec.get("build_evidence", ())
    scoped = {entry["build"] for entry in builds}
    profile = next((entry for entry in builds if identity and entry["identity"] == identity.hex()), {})
    slots = dict(profile.get("slots", ()))
    callees = {}
    if profile:
        functions = functions.copy()
        for index, signature, value, tail_hash in profile["functions"]:
            functions[index] = dict(functions[index], mask=[], head=signature, hash=value,
                                    tail_mask=[], tail_hash=tail_hash)
        for index, length, _, value in profile["callees"]:
            hits = image.matches(length, (), value)
            callees[index] = hits[0] if len(hits) == 1 else "unverified callee"
    roots = {}
    for i, f in enumerate(functions):
        if f["unique"]:
            hits = image.matches(f["len"], f["mask"], f["hash"])
            roots[i] = hits[0] if len(hits) == 1 else ("changed" if not hits else "ambiguous")
    rtti = image.rtti()
    vt = {}
    for i, v in enumerate(vtables):
        hits = rtti.get((v["name"], v["offset"]), [])
        vt[i] = hits[0] if len(hits) == 1 else ("changed" if not hits else "ambiguous")
    by_rtti = dict(vt)
    for i, v in enumerate(vtables):
        if isinstance(vt[i], int) and image.slot_count(vt[i]) != slots.get(i, v["slots"]):
            vt[i] = "vtable shape"
    banned = {}
    while True:
        fn = {i: banned.get(i, roots.get(i, "unreached")) for i in range(len(functions))}

        def follow(edge):
            src = edge["from"]
            if edge["via"] == "slot":
                return image.u64(vt[src] + 8 * edge["slot"]) - image.image_base if isinstance(vt[src], int) else None
            if not isinstance(fn[src], int):
                return None
            if edge["via"] == "after":
                return fn[src] + edge["delta"]
            return fn[src] + edge["end"] + image.i32(fn[src] + edge["field"])

        changed = True
        while changed:
            changed = False
            for i, f in enumerate(functions):
                if isinstance(fn[i], int) or not f["from"] or fn[i] == "changed" or i in banned:
                    continue
                got = {t for t in (follow(e) for e in f["from"]) if t is not None
                       and (not f["pdata"] or image.ends.get(t) == t + f["len"])
                       and image.fingerprint_at(t, f["len"], f["mask"]) == f["hash"]}
                if len(got) > 1:
                    fn[i] = "references disagree"
                elif got:
                    fn[i] = got.pop()
                    changed = True
        newly = {}
        for i, f in enumerate(functions):
            if f["unique"] or i in banned or not isinstance(fn[i], int):
                continue
            if any(t is not None and t != fn[i] and (not f["pdata"] or image.ends.get(t) == t + f["len"])
                   and image.fingerprint_at(t, f["len"], f["mask"]) == f["hash"] for t in map(follow, f["from"])):
                newly[i] = "references disagree"
        dt = {}
        for i, d in enumerate(data):
            got = {t for t in (follow(e) for e in d["from"]) if t is not None}
            if not got:
                dt[i] = "unreached"
            elif len(got) > 1:
                dt[i] = "references disagree"
            elif image.section(next(iter(got))) != d["section"]:
                dt[i] = "leaves its section"
            else:
                dt[i] = got.pop()
        for c in spec.get("checks", ()):
            f, kind, index = c["function"], c["kind"], c["index"]
            if not isinstance(fn[f], int) or f in newly:
                continue
            if kind == "internal":
                if image.u32(fn[f] + c["field"]) != fn[f] + index:
                    newly[f] = "an operand reaches a different target than in the reference build"
                continue
            if kind == "inside":
                target = fn[index] + c["offset"] if isinstance(fn[index], int) else fn[index]
            elif kind == "function":
                target = callees.get(index, fn[index])
            else:
                target = (dt if kind == "data" else by_rtti)[index]
            if not isinstance(target, int):
                newly[f] = "an operand reaches a withheld function or global"
            elif fn[f] + c["end"] + image.i32(fn[f] + c["field"]) != target:
                newly[f] = "an operand reaches a different target than in the reference build"
        if not newly:
            break
        banned.update(newly)
    layout = None
    if not layout_checked:
        alternatives = collections.defaultdict(list)
        for alternative in spec.get("layout_alternatives", ()):
            if alternative.get("build") in scoped and alternative["build"] != profile.get("build"):
                continue
            alternatives[alternative["vtable"]].append(alternative["witnesses"])
        for i, v in enumerate(vtables):
            witnesses = v["witnesses"]
            if witnesses and all(isinstance(fn[w], int) for w in witnesses):
                continue
            if any(layout_matches(image, vt[i], ws) for ws in alternatives[i]):
                continue
            if witnesses and v["veto"]:
                if layout is None:
                    layout = "constructor of vtable %d changed" % i
            elif isinstance(vt[i], int):
                vt[i] = ("the function witnessing its layout changed" if witnesses
                         else "no constructor witnesses its layout")
    return fn, vt, dt, layout


def apply_code_alternatives(image, spec, reference, identity):
    result = reference.copy()
    for alternative in spec.get("code_alternatives", ()):
        if identity is None or alternative["build"] != identity.hex():
            continue
        hits = image.matches(alternative["len"], (), alternative["hash"])
        for key, offset in alternative["sites"]:
            result[key] = (hits[0] + offset if len(hits) == 1 else
                           "ambiguous alternate code" if hits else "changed alternate code")
    return result


def resolve_keys(image, spec, layout_checked=True, identity=None):
    """{key rva: live rva or reason}."""
    fn, vt, dt, layout = locate(image, spec, layout_checked, identity)
    out = {}
    for k in spec["keys"]:
        kind, i = k["kind"], k["index"]
        if layout:
            out[k["rva"]] = "layout: " + layout
        elif kind == "code":
            f = spec["functions"][i]
            out[k["rva"]] = fn[i] + k["rva"] - f["start"] if isinstance(fn[i], int) else fn[i]
        elif kind == "vtable":
            out[k["rva"]] = vt[i]
        else:
            out[k["rva"]] = dt[i]
    return out if layout else apply_code_alternatives(image, spec, out, identity)



SOURCE_TOKEN = re.compile(r'''
    //[^\n]*
  | (?P<string>[bc]?r(?P<hashes>\#*)"[\s\S]*?"(?P=hashes)|[bc]?"(?:\\[\s\S]|[^"\\])*")
  | b?'(?:\\.|[^'\\])'(?!\w)
  | (?P<number>0[xX][0-9a-fA-F_]+(?:[iu](?:8|16|32|64|128|size))?|[0-9][0-9_]*)
  | (?P<word>[A-Za-z_][A-Za-z0-9_]*)
  | (?P<open>[\[({])
  | (?P<close>[\])}])
  | (?P<other>\S)
  | \s+
''', re.X)
TOKEN_KINDS = ("string", "number", "word", "open", "close", "other")
HEX = re.compile(r"0[xX]([0-9a-fA-F_]+)(?:usize)?")
PLAIN_STRING = re.compile(r'"[^"\\]*"')
LABEL = re.compile(r'"[A-Za-z][A-Za-z0-9_ ]*"')
QUALIFIERS = ("const", "async", "unsafe", "extern", "default")
ITEMS = ("mod", "impl", "struct", "enum", "union", "trait", "extern", "macro_rules", "unsafe", "async")
TEST_ATTRIBUTES = (["test"], ["bench"])
PUBLISHED_VERSION = re.compile(r"from the game (\S+), the reference build")
PUBLISHED = re.compile(r'Key\s*\{\s*rva:\s*(0x[0-9a-fA-F_]+),\s*name:\s*"([^"]*)"')
PUBLISHED_TABLE = re.compile(r"static\s+KEYS:\s*&\[Key\]\s*=\s*&\[((?:\s*Key\s*\{[^{}]*\},?)+)\s*\];")
TEST_PATH = re.compile(r"-tests/|/tests?/|tests?\.rs$|_tests?\.rs$|test_kit|fixtures?\b|bench|/examples/")


def source_tokens(text):
    """(kind, text, offset) for each Rust token that can name a site; comments, including nested
    block comments, and character literals drop out."""
    out, i = [], 0
    while i < len(text):
        if text.startswith("/*", i):
            depth = 0
            while i < len(text):
                if text.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif text.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                    if depth == 0:
                        break
                else:
                    i += 1
            continue
        m = SOURCE_TOKEN.match(text, i)
        kind = next((kind for kind in TOKEN_KINDS if m[kind] is not None), None)
        if kind:
            out.append((kind, m[kind], m.start()))
        i = m.end()
    return out


def declarations(text):
    """(rva, label, rank, line) for each `Rva(0x...)` outside test-only items, labelled by its own
    declaration, strongest (lowest rank) first: the nearest enclosing `name: "..."` field, the
    const or static it alone initializes, the next label-like string in its own expression, then
    the function holding it. Formatting, comments and blank lines never change a label."""
    toks = source_tokens(text)
    close, parent, stack = {}, [], []
    for i, (kind, _, _) in enumerate(toks):
        parent.append(stack[-1] if stack else None)
        if kind == "open":
            stack.append(i)
        elif kind == "close" and stack:
            close[stack.pop()] = i

    def value(i):
        return toks[i][1] if i < len(toks) else None

    def after(i):
        return close.get(i, len(toks)) + 1 if toks[i][0] == "open" else i + 1

    def members(group):
        i = group + 1
        while i < close.get(group, len(toks)):
            yield i
            i = after(i)

    def statement_end(i, stops=(";",)):
        while i < len(toks) and toks[i][1] not in stops and toks[i][0] != "close":
            i = after(i)
        return i

    def item_end(i):
        while i < len(toks) and toks[i][1] != ";" and toks[i][0] != "close":
            if toks[i][1] == "{":
                return close.get(i, len(toks))
            i = after(i)
        return i

    def outside_tests(i):
        """The predicate at `i` evaluated for a build without tests: False when it cannot hold,
        True when it must, None when it depends on the build; and the token after it."""
        if value(i + 1) == "(" and value(i) in ("all", "any", "not"):
            results, j = [], i + 2
            while j < close.get(i + 1, len(toks)):
                result, j = outside_tests(j)
                results.append(result)
                j += value(j) == ","
            end = close.get(i + 1, len(toks)) + 1
            if value(i) == "not":
                return (None if results[0] is None else not results[0]) if results else None, end
            if value(i) == "all":
                return (False if False in results else True if all(results) else None), end
            return (True if True in results else False if all(r is False for r in results) else None), end
        if value(i) == "test":
            return False, i + 1
        return None, i + 3 if value(i + 1) == "=" else i + 1

    def test_only(group):
        inside = [toks[j][1] for j in range(group + 1, close.get(group, group))]
        if inside in TEST_ATTRIBUTES:
            return True
        return inside[:2] == ["cfg", "("] and outside_tests(group + 3)[0] is False

    def item_after(j):
        while value(j) == "#" and value(j + 1) == "[":
            j = after(j + 1)
        while value(j) == "pub":
            j = after(j + 1) if value(j + 1) == "(" else j + 1
        k = j
        while k < len(toks) and (value(k) in QUALIFIERS or toks[k][0] == "string"):
            k += 1
        if value(k) == "fn":
            return item_end(k)
        if value(j) in ("const", "static", "use", "type", "let"):
            return statement_end(j)
        if value(j) in ITEMS:
            return item_end(j)
        return expression_end(j)

    def generic_depth(i, depth):
        """The turbofish depth after token `i`: `::<` opens type arguments, whose commas and
        nested `<>` belong to them."""
        if value(i) == "<" and (depth or value(i - 1) == ":" and value(i - 2) == ":"):
            return depth + 1
        return depth - 1 if value(i) == ">" and depth else depth

    def expression_end(i):
        arm, depth = i, 0
        while arm < len(toks) and (toks[arm][1] not in (";", ",") or depth) and toks[arm][0] != "close":
            if not depth and toks[arm][1] == "=" and value(arm + 1) == ">":
                i = arm + 2
                break
            depth = generic_depth(arm, depth)
            arm = after(arm)
        depth = 0
        while i < len(toks) and (toks[i][1] not in (";", ",") or depth) and toks[i][0] != "close":
            if toks[i][1] == "{":
                end = close.get(i, len(toks))
                pattern = value(end + 1) == "=" and value(end + 2) not in ("=", ">")
                if value(end + 1) != "else" and not pattern:
                    return end
            depth = generic_depth(i, depth)
            i = after(i)
        return i

    def rva_at(i):
        if value(i) != "Rva" or value(i + 1) != "(" or i + 2 >= len(toks) or toks[i + 2][0] != "number":
            return None
        number = HEX.fullmatch(toks[i + 2][1])
        if number is None or close.get(i + 1) not in (i + 3, i + 4) or close[i + 1] == i + 4 and value(i + 3) != ",":
            return None
        return int(number[1].replace("_", ""), 16)

    test = [False] * len(toks)
    for i in range(len(toks) - 1):
        if value(i) == "#" and value(i + 1) == "[" and test_only(i + 1):
            end = item_after(after(i + 1)) + 1
            test[i:end] = [True] * (end - i)
    items = []
    for i in range(len(toks) - 2):
        kind, word, _ = toks[i]
        name = toks[i + 1][1]
        if kind != "word" or toks[i + 1][0] != "word":
            continue
        if word in ("const", "static") and re.fullmatch(r"[A-Z][A-Z0-9_]*", name) and value(i + 2) == ":":
            initializer = statement_end(i + 2, (";", "="))
            if value(i - 1) not in ("<", ",") and value(initializer) == "=":
                items.append((1, name, initializer, statement_end(initializer)))
        elif word == "fn" and re.fullmatch(r"[a-z_][a-z0-9_]*", name):
            items.append((3, name, i, item_end(i + 2)))
    rvas = {i: rva for i in range(len(toks)) if (rva := rva_at(i)) is not None}
    out = []
    for i, rva in rvas.items():
        if test[i]:
            continue
        labels = []
        holders = [item for item in items if item[2] < i <= item[3]]
        for rank, name, start, end in holders:
            if rank == 1 and sum(start < r <= end for r in rvas) == 1:
                labels.append((1, name))
        group = parent[i]
        while group is not None and not any(rank == 0 for rank, _ in labels):
            for j in members(group):
                if value(j) == "name" and value(j + 1) == ":" and j + 2 < len(toks) and PLAIN_STRING.fullmatch(toks[j + 2][1]):
                    labels.append((0, toks[j + 2][1][1:-1]))
                    break
            group = parent[group]
        if parent[i] is not None:
            stops = (";",) if value(parent[i]) == "(" else (";", ",")
            j = after(i + 1)
            while j < close.get(parent[i], len(toks)) and value(j) not in stops:
                if toks[j][0] == "string":
                    if LABEL.fullmatch(toks[j][1]):
                        labels.append((2, toks[j][1][1:-1]))
                    break
                j = after(j)
        functions = [item for item in holders if item[0] == 3]
        if functions:
            labels.append((3, max(functions, key=lambda item: item[2])[1]))
        rank, label = min(labels, default=(4, None))
        out.append((rva, label, rank, text.count("\n", 0, toks[i][2]) + 1))
    return out


def published_names():
    """{rva: name}, at the current reference build's positions, for the keys the committed locator
    already names. A key keeps its published name, so the committed file must be present with its
    complete key table. Names published for an earlier reference move through the positions that
    `relocate` recorded for the current one (DATA/sites/<reference>.json), so a key never takes the
    name of another site that used to sit at its new position."""
    try:
        with open(OUTPUT, encoding="utf-8") as f:
            text = f.read()
    except FileNotFoundError:
        text = ""
    table = PUBLISHED_TABLE.search(text)
    version = PUBLISHED_VERSION.search(text)
    if table is None or version is None or version[1] not in BUILDS.values():
        raise SystemExit("%s holds the published site names but has no complete key table for a known "
                         "build; restore it from Git first" % OUTPUT)
    names = {int(rva.replace("_", ""), 16): name for rva, name in PUBLISHED.findall(table[1])}
    reference = next(iter(BUILDS))
    if version[1] == BUILDS[reference]:
        return names
    moved = addresses(reference)
    unmapped = sorted(name for rva, name in names.items() if not isinstance(moved.get(rva), int))
    if unmapped:
        raise SystemExit("%d published sites have no position recorded for the new reference %s (%s); "
                         "relocate it with its layouts checked, or map them, so no site loses its name"
                         % (len(unmapped), BUILDS[reference], ", ".join(unmapped[:5])))
    sharing = collections.defaultdict(list)
    for rva, name in names.items():
        sharing[moved[rva]].append(name)
    shared = sorted(" and ".join(sorted(group)) for group in sharing.values() if len(group) > 1)
    if shared:
        raise SystemExit("published sites relocate onto one position for the new reference %s (%s); "
                         "correct the relocation so no site loses its name" % (BUILDS[reference], "; ".join(shared[:5])))
    return {moved[rva]: name for rva, name in names.items()}


def replace_files(outputs):
    """Write each (path, text) through a sibling temporary file, all staged before any is published;
    if publishing one fails, the ones already replaced get their previous contents back, so the
    outputs never come from two different generations."""
    staged, published = [], []
    try:
        for path, text in outputs:
            descriptor, temporary = tempfile.mkstemp(dir=os.path.dirname(path), prefix=os.path.basename(path) + ".")
            staged.append(temporary)
            with os.fdopen(descriptor, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
        previous = []
        for path, _ in outputs:
            if os.path.exists(path):
                with open(path, encoding="utf-8") as f:
                    previous.append(f.read())
            else:
                previous.append(None)
        for (path, _), temporary, old in zip(outputs, staged, previous):
            os.replace(temporary, path)
            published.append((path, old))
    except BaseException:
        for path, old in reversed(published):
            if old is None:
                os.unlink(path)
            else:
                with open(path, "w", encoding="utf-8", newline="\n") as f:
                    f.write(old)
        for temporary in staged:
            if os.path.exists(temporary):
                os.unlink(temporary)
        raise


def source_keys():
    """{rva: (name, path, line)} for every Rva literal outside test code. A published key keeps its
    name; a new key takes its declaration's label, from its strongest-labelled occurrence."""
    published = published_names()
    keys = {}
    for crate in sorted(os.listdir(os.path.join(ROOT, "crates"))):
        src = os.path.join(ROOT, "crates", crate, "src")
        for root, _, files in os.walk(src):
            for f in sorted(files):
                if not f.endswith(".rs"):
                    continue
                path = os.path.join(root, f)
                rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
                if TEST_PATH.search(rel) or f == "generated.rs" and crate == "engine-sites":
                    continue
                with open(path, encoding="utf-8") as source:
                    text = source.read()
                if "Rva" not in text:
                    continue
                stem = rel.split("/src/", 1)[1][:-3].replace("/", "::")
                for rva, label, rank, line in declarations(text):
                    if rva not in keys or rank < keys[rva][3]:
                        keys[rva] = ("%s::%s" % (stem, label) if label else stem, rel, line, rank)
    return {rva: (published.get(rva, name), rel, line) for rva, (name, rel, line, _) in keys.items()}


def leaf_bounds(build, rva):
    """[start, end) of the RE index function holding rva, for code without unwind data."""
    import sqlite3
    path = INDEX.format(build=build)
    db = sqlite3.connect("file:" + path.replace("\\", "/") + "?mode=ro", uri=True)
    row = db.execute("SELECT address, body_max FROM functions WHERE address <= ? AND body_max >= ? ORDER BY address DESC LIMIT 1",
                     (rva + IMAGE_BASE, rva + IMAGE_BASE)).fetchone()
    if row:
        return row[0] - IMAGE_BASE, row[1] - IMAGE_BASE + 1


def generate(keys, ref, others, reference):
    """The locator spec for `keys` ({rva: name}) from the reference image, and problems found."""
    problems = []
    functions, fidx = [], {}
    vtables, vidx = [], {}
    data, didx = [], {}
    uniq = {}
    everywhere = {}

    def unique(start, length):
        if start not in ref.ends:
            return False
        if (start, length) not in uniq:
            mask, _, _ = ref.analyse(start, length)
            h = ref.fingerprint_at(start, length, mask)
            counts = [len(o.matches(length, mask, h)) for o in others]
            uniq[(start, length)] = len(ref.matches(length, mask, h)) == 1 and all(c <= 1 for c in counts)
            everywhere[(start, length)] = all(c == 1 for c in counts)
        return uniq[(start, length)]

    def stable(start):
        """Unique, and found once in every other known build: the most dependable reference source."""
        return unique(start, ref.length(start)) and everywhere.get((start, ref.length(start)), False)

    def function(start, length, pdata):
        if start in fidx:
            return fidx[start]
        mask, edges, _ = ref.analyse(start, length)
        fidx[start] = len(functions)
        functions.append({"start": start, "len": length, "mask": mask, "hash": ref.fingerprint_at(start, length, mask),
                          "head": head(ref.img[start:start + length], mask),
                          "pdata": pdata, "edges": edges, "unique": pdata and unique(start, length), "from": []})
        return fidx[start]

    def field_edge(fs, k):
        """An edge through the field at offset k of the .pdata function at fs, if it is unique everywhere."""
        ln = ref.length(fs)
        if fs not in fidx and not unique(fs, ln):
            return None
        j = function(fs, ln, True)
        if not functions[j]["unique"]:
            return None
        end = next(e for kk, e, _, _ in functions[j]["edges"] if kk == k)
        return {"via": "field", "from": j, "field": k, "end": end}

    out = []
    pending_data, pending_vt = [], []
    for rva in sorted(keys):
        name = keys[rva]
        section = ref.section(rva)
        if section == ".text":
            r = ref.range_of(rva)
            if r:
                i = function(r[0], r[1] - r[0], True)
            else:
                lb = ref.bounds(rva)
                if lb is None:
                    problems.append("%s (%#x): no function holds it" % (name, rva))
                    continue
                i = function(lb[0], lb[1] - lb[0], False)
            f = functions[i]
            if rva not in ref.analyse(f["start"], f["len"])[2]:
                problems.append("%s (%#x): not an instruction boundary of its function" % (name, rva))
            out.append({"rva": rva, "name": name, "kind": "code", "index": i})
        elif section in (".rdata", ".data") and ref.vtable_key(rva):
            pending_vt.append(rva)
            out.append({"rva": rva, "name": name, "kind": "vtable", "index": None})
        elif section in (".rdata", ".data"):
            pending_data.append(rva)
            out.append({"rva": rva, "name": name, "kind": "data", "index": None})
        else:
            problems.append("%s (%#x): outside the image's sections" % (name, rva))
    rtti = ref.rtti()
    refs = ref.referencing(set(pending_data) | set(pending_vt))

    def edge(j, k):
        end = next(e for kk, e, _, _ in functions[j]["edges"] if kk == k)
        return {"via": "field", "from": j, "field": k, "end": end}

    def takes_address(fs, k):
        """Whether the field at fs+k belongs to a LEA: the function takes the vtable's address to store it."""
        _, _, seen = ref.analyse(fs, ref.length(fs))
        pc = max((s for s in seen if s <= fs + k), default=None)
        insn = pc is not None and next(ref.md.disasm(bytes(ref.img[pc:pc + 16]), pc, 1), None)
        return bool(insn) and insn.id == x86.X86_INS_LEA

    for rva in pending_vt:
        key = ref.vtable_key(rva)
        if len(rtti.get(key, ())) != 1 or any(len(o.rtti().get(key, ())) > 1 for o in others):
            problems.append("%s (%#x): its RTTI type name and offset are not unique" % (keys[rva], rva))
        stores = sorted({fs for fs, k in refs.get(rva, []) if takes_address(fs, k)}, key=lambda fs: ref.length(fs))
        found = [fs for fs in stores if unique(fs, ref.length(fs))]
        small = [fs for fs in found if ref.length(fs) <= WITNESS_LIMIT]
        veto = bool(small)
        witnesses = [function(fs, ref.length(fs), True) for fs in (small or found)[:3 if small else 1]]
        vidx[rva] = len(vtables)
        vtables.append({"rva": rva, "name": key[0], "offset": key[1], "slots": ref.slot_count(rva), "witnesses": witnesses, "veto": veto})
    for rva in pending_data:
        cands = sorted(refs.get(rva, []), key=lambda c: (not stable(c[0]), not unique(c[0], ref.length(c[0])), c[0] not in fidx, c))
        sources = []
        for fs, k in cands[:3]:
            j = function(fs, ref.length(fs), fs in ref.ends)
            if all(x["from"] != j for x in sources):
                sources.append(edge(j, k))
        didx[rva] = len(data)
        data.append({"rva": rva, "section": ref.section(rva), "from": sources})
    for rva in pending_data:
        if not data[didx[rva]]["from"]:
            problems.append("%s (%#x): no code references it" % (keys[rva], rva))
    for k in out:
        if k["kind"] == "vtable":
            k["index"] = vidx[k["rva"]]
        elif k["kind"] == "data":
            k["index"] = didx[k["rva"]]
    slots = collections.defaultdict(list)
    for key, vts in rtti.items():
        if len(vts) != 1 or any(len(o.rtti().get(key, ())) > 1 for o in others):
            continue
        for slot in range(ref.slot_count(vts[0])):
            slots[ref.u64(vts[0] + 8 * slot) - ref.image_base].append((vts[0], slot))
    frontier = {i for i, f in enumerate(functions) if not f["unique"]}
    for depth in range(6):
        if not frontier:
            break
        callers = ref.referencing({functions[i]["start"] for i in frontier})
        following = set()
        for i in sorted(frontier):
            t = functions[i]["start"]
            for vt, slot in slots.get(t, [])[:2]:
                if vt not in vidx:
                    vidx[vt] = len(vtables)
                    vk = ref.vtable_key(vt)
                    vtables.append({"rva": vt, "name": vk[0], "offset": vk[1], "slots": ref.slot_count(vt), "witnesses": [], "veto": False})
                functions[i]["from"].append({"via": "slot", "from": vidx[vt], "slot": slot})
            prev = ref.range_of(t - 1) if t in ref.ends else None
            if prev and prev[1] == t and not any(e["via"] == "after" for e in functions[i]["from"]):
                j = function(prev[0], prev[1] - prev[0], True)
                functions[i]["from"].append({"via": "after", "from": j, "delta": t - prev[0]})
                if not functions[j]["unique"] and not functions[j]["from"]:
                    following.add(j)
            cands = sorted(callers.get(t, []), key=lambda c: (not stable(c[0]), not unique(c[0], ref.length(c[0])), c[0] not in fidx, c))
            for fs, k in cands:
                if len(functions[i]["from"]) >= 3:
                    break
                j = function(fs, ref.length(fs), fs in ref.ends)
                if j == i or any(e["via"] == "field" and e["from"] == j for e in functions[i]["from"]):
                    continue
                functions[i]["from"].append(edge(j, k))
                if not functions[j]["unique"] and not functions[j]["from"]:
                    following.add(j)
        frontier = following
    spec = {"functions": functions, "vtables": vtables, "data": data, "keys": out}
    fn, _, dt, _ = locate(ref, spec)
    for i, f in enumerate(functions):
        if not isinstance(fn[i], int) and any(k["kind"] == "code" and k["index"] == i for k in out):
            problems.append("function at %#x: %s (%s)" % (f["start"], fn[i], ", ".join(
                k["name"] for k in out if k["kind"] == "code" and k["index"] == i)))
    for i, d in enumerate(data):
        if not isinstance(dt[i], int):
            problems.append("global %s (%#x): %s" % (keys[d["rva"]], d["rva"], dt[i]))
    order = sorted(range(len(functions)), key=lambda i: functions[i]["start"])
    remap = {old: new for new, old in enumerate(order)}
    functions = [functions[i] for i in order]
    for f in functions:
        for e in f["from"]:
            if e["via"] in ("field", "after"):
                e["from"] = remap[e["from"]]
    for d in data:
        for e in d["from"]:
            if e["via"] == "field":
                e["from"] = remap[e["from"]]
    for v in vtables:
        v["witnesses"] = [remap[w] for w in v["witnesses"]]
    for k in out:
        if k["kind"] == "code":
            k["index"] = remap[k["index"]]
    for f in functions:
        for e in f["from"]:
            if e["via"] == "field":
                e["from"] = e["from"]
    for i, f in enumerate(functions):
        need = max([k["rva"] - f["start"] + ORIGINAL - f["len"] for k in out if k["kind"] == "code" and k["index"] == i] + [0])
        f["tail"], f["tail_mask"], f["tail_hash"] = 0, [], 0
        if need <= 0:
            continue
        end = f["start"] + f["len"]
        mask = []
        nxt = next((b for b in ref.starts[bisect.bisect_left(ref.starts, end):][:1] if b < end + need), None)
        if nxt is not None:
            nmask, _, _ = ref.analyse(nxt, ref.ends[nxt] - nxt)
            for k in nmask:
                at = nxt - end + k
                if at < need:
                    mask.append(at)
                    need = max(need, at + 4)
        f["tail"], f["tail_mask"] = need, mask
        f["tail_hash"] = fingerprint(ref.img[end:end + need], mask)
    starts = {f["start"]: j for j, f in enumerate(functions)}
    drva = {d["rva"]: i for i, d in enumerate(data)}
    vrva = {v["rva"]: i for i, v in enumerate(vtables)}
    by_start = sorted(range(len(functions)), key=lambda j: functions[j]["start"])
    order = [functions[j]["start"] for j in by_start]
    checks = []
    for i, f in enumerate(functions):
        for k, end, kind, t in f["edges"]:
            if kind in ("table", "image") and f["start"] <= t < f["start"] + f["len"]:
                checks.append({"function": i, "field": k, "end": end, "kind": "internal", "index": t - f["start"]})
                continue
            if kind not in ("rel", "rip"):
                continue
            for name, table in (("function", starts), ("data", drva), ("vtable", vrva)):
                if t in table and not (name == "function" and table[t] == i):
                    checks.append({"function": i, "field": k, "end": end, "kind": name, "index": table[t]})
                    break
            else:
                j = bisect.bisect_right(order, t) - 1
                g = by_start[j] if j >= 0 else None
                if g is not None and g != i and functions[g]["start"] < t < functions[g]["start"] + functions[g]["len"]:
                    checks.append({"function": i, "field": k, "end": end, "kind": "inside",
                                   "index": g, "offset": t - functions[g]["start"]})
    return {"functions": functions, "vtables": vtables, "data": data, "keys": out, "checks": checks}, problems


def emit(spec, version):
    """generated.rs for engine-sites."""
    masks, edges, witnesses = [], [], []
    w = ["//! Generated by `python tools/sites.py generate` from the game %s, the reference build; do not edit." % version,
         "use crate::locate::{Check, CodeAlternative, Data, Edge, Function, Key, Kind, LayoutCallee, LayoutWitness, Section, Target, Vtable};", ""]

    def edge(e):
        if e["via"] == "slot":
            return "Edge::Slot { vtable: %d, slot: %d }" % (e["from"], e["slot"])
        if e["via"] == "after":
            return "Edge::After { function: %d, delta: %d }" % (e["from"], e["delta"])
        return "Edge::Field { from: %d, field: %d, end: %d }" % (e["from"], e["field"], e["end"])

    rows = []
    for f in spec["functions"]:
        m0, e0 = len(masks), len(edges)
        masks += f["mask"]
        edges += [edge(e) for e in f["from"]]
        t0 = len(masks)
        masks += f["tail_mask"]
        rows.append("    Function { reference: %#x, len: %d, head: %#018x, hash: %#018x, masks: (%d, %d), tail: %d, tail_hash: %#018x, tail_masks: (%d, %d), pdata: %s, root: %s, edges: (%d, %d) },"
                    % (f["start"], f["len"], f["head"], f["hash"], m0, len(f["mask"]), f["tail"], f["tail_hash"], t0, len(f["tail_mask"]), "true" if f["pdata"] else "false", "true" if f["unique"] else "false", e0, len(f["from"])))
    w.append("pub(crate) static FUNCTIONS: &[Function] = &[")
    w += rows + ["];", ""]
    rows = []
    for v in spec["vtables"]:
        w0 = len(witnesses)
        witnesses += v["witnesses"]
        rows.append("    Vtable { name: %#018x, offset: %d, slots: %d, witnesses: (%d, %d), veto: %s },"
                    % (v["name"], v["offset"], v["slots"], w0, len(v["witnesses"]), "true" if v["veto"] else "false"))
    w.append("pub(crate) static VTABLES: &[Vtable] = &[")
    w += rows + ["];", ""]
    builds = spec.get("build_evidence", ())
    names = {item["build"]: "BUILD_" + item["build"].upper() for item in builds}
    for item in builds:
        digest = ", ".join("0x%02x" % b for b in bytes.fromhex(item["identity"]))
        w.append("const %s: [u8; 32] = [%s];" % (names[item["build"]], digest))
    w.append("pub(crate) static BUILD_EVIDENCE: &[crate::locate::BuildEvidence] = &[")
    for item in builds:
        w.append("    crate::locate::BuildEvidence {")
        w.append("        identity: %s," % names[item["build"]])
        w.append("        slots: &[%s]," % ", ".join("(%d, %d)" % tuple(row) for row in item["slots"]))
        w.append("        functions: &[")
        for index, signature, value, tail in item["functions"]:
            w.append("            (%d, %#018x, %#018x, %#018x)," % (index, signature, value, tail))
        w.append("        ],")
        w.append("        callees: &[")
        for index, length, signature, value in item["callees"]:
            w.append("            (%d, CodeAlternative { len: %d, head: %#018x, hash: %#018x, sites: &[] })," %
                     (index, length, signature, value))
        w.extend(["        ],", "    },"])
    w += ["];", ""]
    w.append("pub(crate) static LAYOUT_ALTERNATIVES: &[(Option<&[u8; 32]>, u16, &[LayoutWitness])] = &[")
    for alternative in spec.get("layout_alternatives", ()):
        name = names.get(alternative["build"])
        w.append("    (%s, %d, &[" % ("Some(&%s)" % name if name else "None", alternative["vtable"]))
        for witness in alternative["witnesses"]:
            slot = witness.get("slot")
            slot = "None" if slot is None else "Some(%d)" % slot
            callee = "None"
            if call := witness.get("callee"):
                callee = "Some(LayoutCallee { call_end: %d, len: %d, hash: %#018x })" % (
                    call["call_end"], call["len"], call["hash"])
            w.append("        LayoutWitness { len: %d, hash: %#018x, position_hash: %#018x, slot: %s, callee: %s }," % (
                witness["len"], witness["hash"], witness["position_hash"], slot, callee))
        w.append("    ]),")
    w += ["];", ""]
    rows = []
    sec = {".text": "Text", ".rdata": "Rdata", ".data": "Data"}
    for d in spec["data"]:
        e0 = len(edges)
        edges += [edge(e) for e in d["from"]]
        rows.append("    Data { section: Section::%s, edges: (%d, %d) }," % (sec[d["section"]], e0, len(d["from"])))
    alternatives = collections.defaultdict(list)
    for alternative in spec.get("code_alternatives", ()):
        alternatives[alternative["build"]].append(alternative)
    w.append("pub(crate) static CODE_ALTERNATIVES: &[([u8; 32], &[CodeAlternative])] = &[")
    for identity, group in alternatives.items():
        w.append("    ([%s], &[" % ", ".join("0x%02x" % b for b in bytes.fromhex(identity)))
        for a in group:
            entries = ", ".join("(%#x, %d)" % (key, offset) for key, offset in a["sites"])
            w.append("        CodeAlternative { len: %d, head: %#018x, hash: %#018x, sites: &[%s] },"
                     % (a["len"], a["head"], a["hash"], entries))
        w.append("    ]),")
    w += ["];", ""]
    w.append("pub(crate) static DATA: &[Data] = &[")
    w += rows + ["];", ""]
    w.append("pub(crate) static EDGES: &[Edge] = &[")
    w += ["    %s," % e for e in edges] + ["];", ""]

    def numbers(name, ty, values):
        out = ["pub(crate) static %s: &[%s] = &[" % (name, ty)]
        for i in range(0, len(values), 16):
            out.append("    " + ", ".join(str(v) for v in values[i:i + 16]) + ",")
        return out + ["];", ""]

    w += numbers("MASKS", "u32", masks)
    w += numbers("WITNESSES", "u32", witnesses)
    targets = {"function": "Function", "data": "Data", "vtable": "Vtable", "internal": "Internal", "inside": "Inside"}
    w.append("pub(crate) static CHECKS: &[Check] = &[")
    w += ["    Check { function: %d, field: %d, end: %d, target: Target::%s(%s) }," % (
        c["function"], c["field"], c["end"], targets[c["kind"]],
        "%d, %d" % (c["index"], c["offset"]) if c["kind"] == "inside" else "%d" % c["index"]) for c in spec["checks"]]
    w += ["];", ""]
    kinds = {"code": "Code", "vtable": "Vtable", "data": "Data"}
    w.append("pub(crate) static KEYS: &[Key] = &[")
    for k in spec["keys"]:
        w.append('    Key { rva: %#x, name: "%s", kind: Kind::%s(%d) },' % (k["rva"], k["name"], kinds[k["kind"]], k["index"]))
    w += ["];", ""]
    return "\n".join(w)


def pack(rust):
    """generated.blood: the tables of generated.rs as little-endian rows, one constant a table.

    blood/pkg/exe/sites/tables.blood reads the rows and says what each field is. A number that does
    not fit its field stops the generator, and so does a line of generated.rs that it does not know."""
    number = r"(0x[0-9a-f]+|\d+)"

    def fields(pattern, line):
        found = re.fullmatch(pattern.replace("#", number), line)
        if found is None:
            raise SystemExit("generated.rs has a line this script does not know: %s" % line)
        return [int(g, 0) if re.fullmatch(number, g or "") else g for g in found.groups()]

    blocks, block = {}, None
    digests = {}
    for line in rust.splitlines():
        line = line.strip()
        if digest := re.fullmatch(r"const (BUILD_\w+): \[u8; 32\] = \[(.*)\];", line):
            digests[digest[1]] = bytes(int(x, 16) for x in digest[2].split(", "))
        elif start := re.fullmatch(r"pub\(crate\) static (\w+): .* = &\[", line):
            block = blocks[start[1]] = []
        elif line == "];":
            block = None
        elif block is not None:
            block.append(line)
    out = {}

    functions = bytearray()
    for line in blocks["FUNCTIONS"]:
        ref, length, first, value, m0, mn, tail, tail_hash, t0, tn, pdata, root, e0, en = fields(
            r"Function \{ reference: #, len: #, head: #, hash: #, masks: \(#, #\), tail: #, tail_hash: #, "
            r"tail_masks: \(#, #\), pdata: (true|false), root: (true|false), edges: \(#, #\) \},", line)
        functions += struct.pack("<3Q5I5H2x", first, value, tail_hash, ref, length, m0, t0, e0, mn, tn, en, tail,
                                 (pdata == "true") | (root == "true") << 1)
    out["FUNCTIONS"] = functions

    vtables = bytearray()
    for line in blocks["VTABLES"]:
        name, offset, slots, w0, wn, veto = fields(
            r"Vtable \{ name: #, offset: #, slots: #, witnesses: \(#, #\), veto: (true|false) \},", line)
        vtables += struct.pack("<QI4H4x", name, offset, slots, w0, wn, veto == "true")
    out["VTABLES"] = vtables

    builds, changed, slots, callees = bytearray(), bytearray(), bytearray(), bytearray()
    counts = lambda: (len(changed) // 32, len(slots) // 4, len(callees) // 24)
    for line in blocks["BUILD_EVIDENCE"]:
        if line == "crate::locate::BuildEvidence {":
            begun = counts()
        elif line.startswith("identity: "):
            identity = digests[fields(r"identity: (BUILD_\w+),", line)[0]]
        elif line.startswith("slots: "):
            for index, count in re.findall(r"\((\d+), (\d+)\)", line):
                slots += struct.pack("<2H", int(index), int(count))
        elif line.startswith("(") and "CodeAlternative" in line:
            index, length, first, value = fields(
                r"\(#, CodeAlternative \{ len: #, head: #, hash: #, sites: &\[\] \}\),", line)
            callees += struct.pack("<2I2Q", index, length, first, value)
        elif line.startswith("("):
            changed += struct.pack("<4Q", *fields(r"\(#, #, #, #\),", line))
        elif line == "},":
            builds += identity + b"".join(struct.pack("<2I", a, b - a) for a, b in zip(begun, counts()))
        elif line not in ("functions: &[", "callees: &[", "],"):
            fields("a line of BUILD_EVIDENCE", line)
    out |= {"BUILDS": builds, "CHANGED_FUNCTIONS": changed, "CHANGED_SLOTS": slots, "CHANGED_CALLEES": callees}

    layouts, layout_witnesses = bytearray(), bytearray()
    order = list(digests)
    for line in blocks["LAYOUT_ALTERNATIVES"]:
        if line.startswith("("):
            build, vtable = fields(r"\((None|Some\(&BUILD_\w+\)), #, &\[", line)
            begun = len(layout_witnesses) // 40
        elif line == "]),":
            layouts += struct.pack("<2H2I", 0xFFFF if build == "None" else order.index(build[6:-1]), vtable, begun,
                                   len(layout_witnesses) // 40 - begun)
        else:
            length, value, position, slot, _, call_end, callee_len, callee = fields(
                r"LayoutWitness \{ len: #, hash: #, position_hash: #, slot: (?:None|Some\(#\)), callee: "
                r"(None|Some\(LayoutCallee \{ call_end: #, len: #, hash: # \}\)) \},", line)
            if slot == 0xFFFF or call_end is not None and call_end < 4:
                raise SystemExit("a layout witness needs a slot below 65535 and a call of at least four bytes")
            layout_witnesses += struct.pack("<3Q3IH2x", value, position, callee or 0, length, call_end or 0,
                                            callee_len or 0, 0xFFFF if slot is None else slot)
    if [out["BUILDS"][at:at + 32] for at in range(0, len(builds), 56)] != [digests[name] for name in order]:
        raise SystemExit("the builds with evidence are not in the order of their digests")
    out |= {"LAYOUTS": layouts, "LAYOUT_WITNESSES": layout_witnesses}

    coded, alternatives, sites = bytearray(), bytearray(), bytearray()
    for line in blocks["CODE_ALTERNATIVES"]:
        if line.startswith("(["):
            identity = bytes(int(x, 16) for x in re.fullmatch(r"\(\[(.*)\], &\[", line)[1].split(", "))
            begun = len(alternatives) // 32
        elif line == "]),":
            coded += identity + struct.pack("<2I", begun, len(alternatives) // 32 - begun)
        else:
            length, first, value, entries = fields(
                r"CodeAlternative \{ len: #, head: #, hash: #, sites: &\[(.*)\] \},", line)
            entries = re.findall(r"\((0x[0-9a-f]+), (\d+)\)", entries)
            alternatives += struct.pack("<2Q3I4x", first, value, length, len(sites) // 8, len(entries))
            for key, offset in entries:
                sites += struct.pack("<2I", int(key, 16), int(offset))
    out |= {"CODE_BUILDS": coded, "CODE_ALTERNATIVES": alternatives, "CODE_SITES": sites}

    data = bytearray()
    for line in blocks["DATA"]:
        section, e0, en = fields(r"Data \{ section: Section::(Text|Rdata|Data), edges: \(#, #\) \},", line)
        data += struct.pack("<I2H", e0, en, ("Text", "Rdata", "Data").index(section))
    out["GLOBALS"] = data

    edges = bytearray()
    for line in blocks["EDGES"]:
        kind, *values = fields(r"Edge::(Field) \{ from: #, field: #, end: # \},", line) if "Field" in line else \
            fields(r"Edge::(Slot) \{ vtable: #, slot: # \},", line) if "Slot" in line else \
            fields(r"Edge::(After) \{ function: #, delta: # \},", line)
        edges += struct.pack("<2H2I", ("Field", "Slot", "After").index(kind), values[0], values[1],
                             values[2] if kind == "Field" else 0)
    out["EDGES"] = edges

    for name in ("MASKS", "WITNESSES"):
        values = [int(v) for line in blocks[name] for v in line.rstrip(",").split(", ")]
        out[name] = struct.pack("<%dH" % len(values), *values)

    checks = bytearray()
    kinds = ("Function", "Data", "Vtable", "Internal", "Inside")
    for line in blocks["CHECKS"]:
        function, field, end, kind, target, offset = fields(
            r"Check \{ function: #, field: #, end: #, target: Target::(\w+)\(#(?:, #)?\) \},", line)
        checks += struct.pack("<2H4I", function, kinds.index(kind), field, end, target, offset or 0)
    out["CHECKS"] = checks

    keys, names = bytearray(), ""
    for line in blocks["KEYS"]:
        rva, name, kind, index = fields(r'Key \{ rva: #, name: "([^"]*)", kind: Kind::(Code|Vtable|Data)\(#\) \},', line)
        keys += struct.pack("<2I3H2x", rva, len(names), len(name), ("Code", "Vtable", "Data").index(kind), index)
        names += name
    out["KEYS"] = keys

    version = PUBLISHED_VERSION.search(rust)[1]
    text = ["/// Generated by `python tools/sites.py generate` from the game %s, the reference build; do not edit." % version,
            "/// The rows are read in `tables.blood`.", "namespace exe.sites", ""]
    for name, rows in out.items():
        rows = "".join(chr(b) if 32 <= b < 127 and b not in (34, 92) else "\\x%02x" % b for b in bytes(rows))
        text += ['priv const %s: [u8; %d] = b"%s"' % (name, len(out[name]), rows), ""]
    text += ['priv const NAMES: str = r"%s"' % names, ""]
    return "\n".join(text)


BUILDS = {"c184": "1.19.5.0", "0bdb": "1.19.4.2", "f584": "1.19.4.1"}
LAYOUT_BUILDS = {"724a": "1.20.1.0", "1ca0": "1.20.2.0", "0f3f": "1.20.2.1"}
POSTERN_INLINED_DAMAGE_STEP = {
    0x1163d70: ("building_mutations::apply_damage_step", "inlined into building_damage_sites::APPLY_DAMAGE_RVA"),
}
EXPECTED_WITHHELD = {
    "1ca0": POSTERN_INLINED_DAMAGE_STEP,
    "0f3f": POSTERN_INLINED_DAMAGE_STEP,
    "f584": {
        0xc4a420: ("template_mutations::requisition_hq_from_army", "its code really changed in 1.19.4.2"),
        0x19c9a20: ("template_mutations::add_hq_manpower", "reached only through requisition_hq_from_army"),
        0x29b6ce0: ("script_event_sites::OPTION_COMMAND_VTABLE_RVA", "1.19.4.2 added a virtual to its base class"),
        0x11e59f0: ("template_mutations::set_garrison_priority",
                    "reached only through a command vtable whose shape changed"),
        0xe29230: ("world_input_mutations::mio_queue_remove", "reached only through a command vtable whose shape changed"),
        0xf23420: ("changes::sites::repair dockyard setting", "reached only through a command vtable whose shape changed"),
    },
}
EXPECTED_RELOCATION_GAPS = {}
POSTERN_SHORT_WINDOWS = {
        0x188d90: "production_modifiers::capture_buffer",
        0x1b74a0: "modifier_definition::ELIGIBILITY_FLAGS_GETTER_RVA",
}
EXPECTED_SHORT_WINDOWS = {"724a": POSTERN_SHORT_WINDOWS, "1ca0": POSTERN_SHORT_WINDOWS, "0f3f": POSTERN_SHORT_WINDOWS}
PINNED = os.path.join(os.path.dirname(DATA), "..", "pinned")


def exe(build):
    for d in os.listdir(PINNED):
        if d.endswith("." + build):
            return os.path.join(PINNED, d, "hoi4.exe")
    raise SystemExit("no pinned executable for build %s under %s" % (build, PINNED))


def layout_checked():
    """The SHA-256s in engine_sites::LAYOUT_CHECKED: builds that resolve keys with checked layouts."""
    with open(LIB, encoding="utf-8") as f:
        block = re.search(r"const LAYOUT_CHECKED: &\[\[u8; 32\]\] = &\[(.*?)\n\];", f.read(), re.S).group(1)
    return {bytes(int(x, 16) for x in re.findall(r"0x([0-9a-f]{2})", row)) for row in re.findall(r"\[([^\]]*)\]", block)}


def site_record(build):
    path = os.path.join(DATA, "sites", build + ".json")
    if not os.path.exists(path):
        return {}
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def addresses(build):
    """{reference rva: rva in build} recorded for a non-reference build."""
    return {int(k, 16): v for k, v in site_record(build).items() if k.startswith("0x")}


def build_evidence(spec, images, identities):
    """Verify the complete functions and table shapes specific to one executable."""
    indices = {f["start"]: i for i, f in enumerate(spec["functions"])}
    tables = {(v["name"], v["offset"]): i for i, v in enumerate(spec["vtables"])}
    for build, image in images.items():
        pins = site_record(build)
        if not any(pins.get(kind) for kind in ("functions", "callees", "slots")):
            continue
        item = {"build": build, "identity": identities[build].hex(), "functions": [], "callees": [], "slots": []}
        for kind in ("functions", "callees"):
            for key, start in sorted(pins.get(kind, {}).items()):
                index = indices.get(int(key, 16))
                if index is None or image.section(start) != ".text":
                    raise SystemExit(f"{build}: invalid {kind} entry for {key}")
                f = spec["functions"][index]
                length = image.ends[start] - start if start in image.ends else f["len"]
                if kind == "functions":
                    if length != f["len"] or f["pdata"] != (start in image.ends):
                        raise SystemExit(f"{build}: {key} must preserve its unwind range")
                    _, edges, instructions = image.analyse(start, length)
                    if any(start + k["rva"] - f["start"] not in instructions for k in spec["keys"]
                           if k["kind"] == "code" and k["index"] == index):
                        raise SystemExit(f"{build}: a key in {key} no longer names an instruction")
                    if [(a, b, kind) for a, b, kind, _ in edges] != [(a, b, kind) for a, b, kind, _ in f["edges"]]:
                        raise SystemExit(f"{build}: {key} must preserve operand positions")
                elif start not in image.ends:
                    raise SystemExit(f"{build}: callee {key} needs unwind data")
                value = image.fingerprint_at(start, length, ())
                if (f["unique"] or kind == "callees") and image.matches(length, (), value) != [start]:
                    raise SystemExit(f"{build}: {key} requires a unique exact function")
                signature = head(image.img[start:start + length], ())
                if kind == "functions":
                    tail = image.fingerprint_at(start + length, f["tail"], ()) if f["tail"] else 0
                    item[kind].append([index, signature, value, tail])
                else:
                    item[kind].append([index, length, signature, value])
        for table in pins.get("slots", ()):
            key = image.vtable_key(table)
            if key not in tables or image.rtti().get(key) != [table]:
                raise SystemExit(f"{build}: expected a unique vtable at {table:#x}")
            item["slots"].append([tables[key], image.slot_count(table)])
        yield item


def code_alternatives(spec, images, identities):
    keys = {k["rva"]: k["name"] for k in spec["keys"] if k["kind"] == "code"}
    for build, image in images.items():
        grouped = collections.defaultdict(list)
        for reference, address in sorted(site_record(build).get("code", {}).items()):
            key = int(reference, 16)
            if key not in keys:
                raise SystemExit("%s: unknown alternate code key %s" % (build, reference))
            bounds = image.range_of(address)
            if bounds is None or image.section(address) != ".text":
                raise SystemExit("%s: alternate code for %s needs unwind data" % (build, keys[key]))
            start, end = bounds
            length = end - start
            if address not in image.analyse(start, length)[2] or address + 16 > end:
                raise SystemExit("%s: alternate code for %s needs an instruction and 16 verified bytes"
                                 % (build, keys[key]))
            grouped[start, length].append([key, address - start])
        for (start, length), entries in sorted(grouped.items()):
            value = image.fingerprint_at(start, length, ())
            if image.matches(length, (), value) != [start]:
                raise SystemExit("%s: alternate code for %s needs a unique fingerprint"
                                 % (build, keys[entries[0][0]]))
            yield {"build": identities[build].hex(), "len": length, "hash": value,
                   "head": head(image.img[start:start + length], ()), "sites": entries}


def layout_alternatives(spec, image, build):
    pins = site_record(build).get("layouts", {})
    if not pins:
        raise SystemExit("%s has no recorded layout evidence" % build)
    keys = collections.defaultdict(list)
    for key in spec["keys"]:
        if key["kind"] == "vtable":
            keys[key["name"]].append(key["index"])
            keys["%#x" % key["rva"]].append(key["index"])
    rtti = image.rtti()
    seen = set()
    for name, pin in sorted(pins.items()):
        if name not in keys:
            raise SystemExit("%s: unknown layout key %s" % (build, name))
        if len(keys[name]) != 1:
            raise SystemExit("%s: ambiguous layout key %s; use its reference RVA" % (build, name))
        index, = keys[name]
        if index in seen:
            raise SystemExit("%s: duplicate layout evidence for %s" % (build, name))
        seen.add(index)
        layout = spec["vtables"][index]
        table = pin["vtable"]
        if (rtti.get((layout["name"], layout["offset"])) != [table]
                or image.slot_count(table) != layout["slots"]):
            raise SystemExit("%s: layout evidence for %s has the wrong vtable" % (build, name))
        witnesses = []
        reaches_table = False
        slots = [image.u64(table + 8 * slot) - image.image_base for slot in range(layout["slots"])]
        for function in pin["functions"]:
            start = function["caller"] if isinstance(function, dict) else function
            end = image.ends.get(start)
            if end is None or image.section(start) != ".text":
                raise SystemExit("%s: layout evidence for %s needs a function with unwind data" % (build, name))
            length = end - start
            _, edges, _ = image.analyse(start, length)
            witness = {"len": length, "hash": image.fingerprint_at(start, length, ()),
                       "position_hash": layout_position(start, table),
                       "slot": slots.index(start) if start in slots else None}
            if isinstance(function, dict):
                callee = function["callee"]
                call_end = next((end for field, end, kind, target in edges
                                 if kind == "rel" and target == callee and field + 4 == end
                                 and image.img[start + field - 1] == 0xe8), None)
                if call_end is None:
                    raise SystemExit("%s: no direct call in the layout evidence for %s" % (build, name))
                if "length" in function:
                    end = callee + function["length"]
                    if end not in image.ends or image.img[end - 1] != 0xc3:
                        raise SystemExit(f"{build}: {name} leaf must return immediately before the next function")
                    bounds = callee, end
                else:
                    bounds = image.bounds(callee)
                if (bounds is None or bounds[0] != callee or image.range_of(callee) is not None
                        or image.section(callee) != ".text" or image.section(bounds[1] - 1) != ".text"):
                    raise SystemExit("%s: layout evidence for %s needs a complete leaf constructor" % (build, name))
                callee_len = bounds[1] - callee
                witness["callee"] = {"call_end": call_end, "len": callee_len,
                                     "hash": image.fingerprint_at(callee, callee_len, ())}
                _, callee_edges, _ = image.analyse(callee, callee_len)
                edges = edges + callee_edges
            reaches_table |= any(kind == "rip" and target == table for _, _, kind, target in edges)
            witnesses.append(witness)
        if not reaches_table:
            raise SystemExit("%s: no function in the layout evidence for %s reaches its vtable" % (build, name))
        yield {"build": build, "vtable": index, "witnesses": witnesses}


def verify_layout_alternatives(spec, evidence, images):
    if spec.get("layout_alternatives", []) != [entry for group in evidence.values() for entry in group]:
        print("FAIL recorded layout evidence differs from the spec; run tools/sites.py generate")
        return True
    failed = False
    names = {k["index"]: k["name"] for k in spec["keys"] if k["kind"] == "vtable"}
    for build, group in evidence.items():
        image = images[build]
        identity = next((bytes.fromhex(item["identity"]) for item in spec.get("build_evidence", ())
                         if item["build"] == build), None)
        _, tables, _, veto = locate(image, spec, layout_checked=False, identity=identity)
        verified = 0
        for entry in group:
            index = entry["vtable"]
            if layout_matches(image, tables[index], entry["witnesses"]):
                verified += 1
            else:
                print("FAIL %s withholds layout %s" % (build, names[index]))
                failed = True
        print("%s (%s), %d/%d alternate layouts verified" % (LAYOUT_BUILDS[build], build, verified, len(group)))
        if veto:
            print("  shared layout veto remains: " + veto)
    return failed


def report(image, spec, recorded, layout_checked, identity=None):
    got = resolve_keys(image, spec, layout_checked, identity)
    reasons = collections.Counter()
    wrong = []
    withheld = set()
    short_windows = set()
    for k in spec["keys"]:
        g = got[k["rva"]]
        if not isinstance(g, int):
            withheld.add(k["rva"])
        if isinstance(g, int):
            reasons["verified " + k["kind"]] += 1
            exp = k["rva"] if recorded is None else recorded.get(k["rva"])
            if exp is not None and g != exp:
                wrong.append("%s: locates %#x, expected %#x" % (k["name"], g, exp))
        else:
            reasons["withheld %s: %s" % (k["kind"], g)] += 1
    fn, _, _, _ = locate(image, spec, layout_checked, identity)
    alternatives = apply_code_alternatives(image, spec, {}, identity)
    tails = {i: tail for item in spec.get("build_evidence", ()) if identity and item["identity"] == identity.hex()
             for i, _, _, tail in item["functions"]}
    for i, f in enumerate(spec["functions"]):
        if f.get("tail") and isinstance(fn[i], int):
            end = fn[i] + f["len"]
            mask = () if i in tails else f["tail_mask"]
            if fingerprint(image.img[end:end + f["tail"]], mask) != tails.get(i, f["tail_hash"]):
                short_windows.update(k["rva"] for k in spec["keys"]
                                     if k["kind"] == "code" and k["index"] == i
                                     and not isinstance(alternatives.get(k["rva"]), int)
                                     and k["rva"] - f["start"] + 16 > f["len"])
    return reasons, wrong, withheld, short_windows


def unplaced(keys):
    """The published names, moved to the current reference, that no source key carries any more."""
    return sorted(name for rva, name in published_names().items() if rva not in keys)


def digest(path):
    """The SHA-256 of the executable at `path`, as engine_sites::LAYOUT_CHECKED records it."""
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).digest()


def verify(spec, images, reference, written, promoted_from=None):
    """Whether `spec` fails against the source keys and every known build, printing each failure;
    with `written`, also whether the committed generated.rs differs from it. With `promoted_from`,
    the build that was the reference, the addresses recorded against it are re-keyed through the
    new reference's relocation map, so every site with a known position is still compared."""
    moved = addresses(reference) if promoted_from else {}
    failed = False
    if written:
        with open(OUTPUT, encoding="utf-8") as f:
            committed = f.read()
        if committed != emit(spec, BUILDS[reference]):
            print("FAIL generated.rs does not match the spec; run tools/sites.py generate")
            failed = True
        with open(PACKED, encoding="utf-8") as f:
            if f.read() != pack(committed):
                print("FAIL generated.blood is not the packed generated.rs; run tools/sites.py pack")
                failed = True
    unwitnessed = {k["rva"]: k["index"] for k in spec["keys"]
                   if k["kind"] == "vtable" and not spec["vtables"][k["index"]]["witnesses"]}
    print("%d vtable keys lack a reference witness and need alternate evidence on unchecked builds"
          % len(unwitnessed))
    names = {k["rva"]: k["name"] for k in spec["keys"]}
    source = set(source_keys())
    spec_keys = {k["rva"] for k in spec["keys"]}
    for rva in sorted(source - spec_keys):
        print("FAIL key %#x is not generated; run tools/sites.py generate" % rva)
        failed = True
    expected_withheld = {}
    for b, entries in EXPECTED_WITHHELD.items():
        expected_withheld[b] = set()
        for rva, (name, _) in sorted(entries.items()):
            if names.get(rva) != name:
                print("FAIL %s expects %s withheld at %#x, but %s; key it at its address in the reference build %s"
                      % (BUILDS.get(b, b), name, rva, "the key there is %s" % names[rva] if rva in names
                         else "no key is there", BUILDS[reference]))
                failed = True
            else:
                expected_withheld[b].add(rva)
    builds = BUILDS | LAYOUT_BUILDS
    identities = {b: digest(exe(b)) for b in images}
    checked_builds = {b for b, identity in identities.items() if identity in layout_checked()}
    if reference not in checked_builds:
        print("FAIL the reference build %s is not in engine_sites::LAYOUT_CHECKED" % BUILDS[reference])
        failed = True
    for b in images:
        if b == reference:
            expected_at = None
        elif promoted_from:
            old = {rva: rva for rva in moved} if b == promoted_from else addresses(b)
            expected_at = {moved[rva]: at for rva, at in old.items() if rva in moved}
        else:
            expected_at = addresses(b)
        alternate_vtables = {entry["vtable"] for entry in spec.get("layout_alternatives", ()) if entry.get("build") == b}
        no_evidence = {rva for rva, index in unwitnessed.items() if index not in alternate_vtables}
        for checked in ((True, False) if b in checked_builds else (False,)):
            expected = set() if checked else expected_withheld.get(b, set()) | no_evidence
            reasons, wrong, withheld, short_windows = report(images[b], spec, expected_at, checked, identities[b])
            print("%s (%s), layouts %s:" % (builds[b], b, "checked" if checked else "by witnesses"))
            for k, n in sorted(reasons.items()):
                print("  %5d %s" % (n, k))
            for line in wrong:
                print("  WRONG", line)
            gaps = collections.Counter(() if checked else EXPECTED_RELOCATION_GAPS.get(b, ()))
            for rva in sorted(withheld):
                name = names[rva]
                if rva in expected:
                    if b in LAYOUT_BUILDS:
                        print("  withholds %s (%#x)" % (name, rva))
                elif gaps[name] > 0:
                    gaps[name] -= 1
                    print("  withholds %s (%#x)" % (name, rva))
                else:
                    print("  FAIL withholds %s (%#x)" % (name, rva))
                    failed = True
            for rva in sorted(expected - withheld):
                print("  FAIL no longer withholds %s (%#x)" % (names.get(rva, "?"), rva))
            missing = sorted(gaps.elements())
            for name in missing:
                print("  FAIL no longer withholds %s" % name)
            expected_short = EXPECTED_SHORT_WINDOWS.get(b, {})
            for rva in sorted(short_windows):
                name = names[rva]
                print("  %s%s (%#x) has fewer than 16 verified bytes at its site" %
                      ("" if expected_short.get(rva) == name else "FAIL ", name, rva))
                if expected_short.get(rva) != name:
                    failed = True
            for rva in sorted(expected_short.keys() - short_windows):
                print("  FAIL no longer has a short byte window at %s (%#x)" % (expected_short[rva], rva))
                failed = True
            if wrong or expected - withheld or missing:
                failed = True
    return failed


def main(argv):
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("generate")
    sub.add_parser("check")
    sub.add_parser("pack")
    r = sub.add_parser("relocate")
    r.add_argument("--exe", required=True)
    r.add_argument("--build", required=True)
    a = p.parse_args(argv)
    if a.cmd == "pack":
        with open(OUTPUT, encoding="utf-8") as f:
            replace_files([(PACKED, pack(f.read()))])
        return
    if not DATA:
        p.error("set HOI4RE_DATA to the RE data directory or put hoi4re on PATH")
    if a.cmd == "relocate":
        spec = json.load(open(os.path.join(DATA, "sites", "spec.json")))
        image = Image(a.exe)
        identity = digest(a.exe)
        got = resolve_keys(image, spec, layout_checked=identity in layout_checked(), identity=identity)
        os.makedirs(os.path.join(DATA, "sites"), exist_ok=True)
        record = {"%#x" % k: v for k, v in got.items() if isinstance(v, int)}
        previous = site_record(a.build)
        for key in ("layouts", "code", "slots", "functions", "callees"):
            if evidence := previous.get(key):
                record[key] = evidence
        replace_files([(os.path.join(DATA, "sites", a.build + ".json"), json.dumps(record, indent=0))])
        print(collections.Counter("verified" if isinstance(v, int) else v for v in got.values()))
        return
    reference = next(iter(BUILDS))
    images = {b: Image(exe(b), b) for b in BUILDS | LAYOUT_BUILDS}
    identities = {b: digest(exe(b)) for b in images}
    layout_images = {b: images[b] for b in LAYOUT_BUILDS}
    ref = images[reference]
    if a.cmd == "generate":
        keys = {rva: name for rva, (name, _, _) in source_keys().items()}
        spec, problems = generate(keys, ref, [images[b] for b in BUILDS if b != reference], reference)
        evidence = {b: list(layout_alternatives(spec, image, b)) for b, image in layout_images.items()}
        spec["layout_alternatives"] = [entry for group in evidence.values() for entry in group]
        spec["code_alternatives"] = list(code_alternatives(spec, images, identities))
        spec["build_evidence"] = list(build_evidence(spec, images, identities))
        for line in problems:
            print("problem:", line)
        print("%d keys, %d functions, %d vtables, %d globals; %d problems" % (
            len(spec["keys"]), len(spec["functions"]), len(spec["vtables"]), len(spec["data"]), len(problems)))
        with open(OUTPUT, encoding="utf-8") as f:
            published = PUBLISHED_VERSION.search(f.read())
        promoted_from = next((b for b, v in BUILDS.items() if published is not None and v == published[1]), None)
        if promoted_from == reference:
            promoted_from = None
        if published is not None and promoted_from is None and published[1] != BUILDS[reference]:
            raise SystemExit("%s names the unknown reference build %s" % (OUTPUT, published[1]))
        if promoted_from:
            print("the reference changed from %s: other builds are compared through its relocation map; "
                  "relocate each one, then run check" % BUILDS[promoted_from])
            dropped = unplaced(keys)
            if dropped:
                raise SystemExit("%s and spec.json are unchanged: %d published sites have no key at their new "
                                 "position (%s); move each declaration there" % (OUTPUT, len(dropped), ", ".join(dropped[:5])))
        if (problems or verify(spec, images, reference, written=False, promoted_from=promoted_from)
                or verify_layout_alternatives(spec, evidence, layout_images)):
            raise SystemExit("%s and spec.json are unchanged: publishing a failing table would lose or "
                             "replace published names" % OUTPUT)
        tables = emit(spec, BUILDS[reference])
        replace_files([(OUTPUT, tables), (PACKED, pack(tables)),
                       (os.path.join(DATA, "sites", "spec.json"), json.dumps(spec))])
        raise SystemExit(0)
    spec = json.load(open(os.path.join(DATA, "sites", "spec.json")))
    if a.cmd == "check":
        evidence = {b: list(layout_alternatives(spec, image, b)) for b, image in layout_images.items()}
        if spec.get("code_alternatives", []) != list(code_alternatives(spec, images, identities)):
            raise SystemExit("recorded alternate code differs from the spec; run tools/sites.py generate")
        if spec.get("build_evidence", []) != list(build_evidence(spec, images, identities)):
            raise SystemExit("recorded build evidence differs from the spec; run tools/sites.py generate")
        failed = verify(spec, images, reference, written=True)
        alternative_failed = verify_layout_alternatives(spec, evidence, layout_images)
        raise SystemExit(1 if failed or alternative_failed else 0)


if __name__ == "__main__":
    main(sys.argv[1:])
