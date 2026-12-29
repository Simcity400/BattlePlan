"""python parity/Z4/unwound.py FILE
Does Windows walk through every instruction of it? Each function's row in .pdata against its own code: what the beginning pushes, takes and keeps is what the row says, at the right byte;
behind it rsp moves only on a way out that Windows knows by itself (add rsp or lea rsp, pops, ret or a jump out of the function), and nothing but a leaf stands without a row."""
import bisect, re, struct, sys
from collections import Counter
path = sys.argv[1]; b = open(path, "rb").read()
pe = struct.unpack_from("<I", b, 0x3C)[0]; n, opt = struct.unpack_from("<H", b, pe + 6)[0], struct.unpack_from("<H", b, pe + 20)[0]
base = struct.unpack_from("<Q", b, pe + 48)[0]
secs = [struct.unpack_from("<8sIIII", b, pe + 24 + opt + 40 * i) for i in range(n)]
def off(rva):
    for _, vs, va, rs, ra in secs:
        if va <= rva < va + max(vs, rs): return ra + rva - va
optional = pe + 24
if opt < 112 + 4 * 8 or struct.unpack_from("<I", b, optional + 108)[0] < 4:
    sys.exit(f"FAIL {path}: missing Windows exception directory")
pd, size = struct.unpack_from("<II", b, optional + 112 + 3 * 8)
if not pd or not size or size % 12:
    sys.exit(f"FAIL {path}: invalid Windows exception directory at {pd:#x} ({size} bytes)")
offset = off(pd)
if offset is None or offset + size > len(b) or off(pd + size - 1) != offset + size - 1:
    sys.exit(f"FAIL {path}: truncated Windows exception directory")
rows = sorted(struct.iter_unpack("<III", memoryview(b)[offset:offset + size]))
if any(begin >= end or not info for begin, end, info in rows):
    sys.exit(f"FAIL {path}: invalid Windows unwind row")
REG = "rax rcx rdx rbx rsp rbp rsi rdi r8 r9 r10 r11 r12 r13 r14 r15".split()
def codes(x):
    at = off(x); ver, pro, count, frame = b[at], b[at + 1], b[at + 2], b[at + 3]; out = []; i = 0
    while i < count:
        o, v = b[at + 4 + 2 * i], b[at + 5 + 2 * i]; op, info = v & 15, v >> 4
        w = lambda k: struct.unpack_from("<H", b, at + 4 + 2 * (i + k))[0]
        if op == 0: out.append((o, "push", REG[info])); i += 1
        elif op == 1 and info == 0: out.append((o, "sub", w(1) * 8)); i += 2
        elif op == 1: out.append((o, "sub", w(1) | w(2) << 16)); i += 3
        elif op == 2: out.append((o, "sub", info * 8 + 8)); i += 1
        elif op == 3: out.append((o, "frame", (REG[frame & 15], (frame >> 4) * 16))); i += 1
        elif op == 4: out.append((o, "keep", (REG[info], w(1) * 8))); i += 2
        elif op == 5: out.append((o, "keep", (REG[info], w(1) | w(2) << 16))); i += 3
        elif op == 8: out.append((o, "keep", (f"xmm{info}", w(1) * 16))); i += 2
        elif op == 9: out.append((o, "keep", (f"xmm{info}", w(1) | w(2) << 16))); i += 3
        else: out.append((o, "op", op)); i += 1
    return pro, ver >> 3, out
starts = [r[0] for r in rows]; bad = Counter(); shown = Counter(); kinds = Counter()
def wrong(kind, f, text):
    bad[kind] += 1
    if shown[kind] < 6: shown[kind] += 1; print(f"{kind}: {f:x} {text}")
num = lambda t: int(t, 16)
import capstone
cs_ = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
rip = re.compile(r"\[rip ([+-]) (0x[0-9a-f]+)\]")
def lines(begin, end):
    at = off(begin); last = end
    for a, n, m, o in cs_.disasm_lite(b[at:at + end - begin], begin):
        if a >= last: break
        if "rip" in o and (x := rip.search(o)):
            to = a + n + (num(x[2]) if x[1] == "+" else -num(x[2]))
            if a + n <= to < last: last = to
        yield a, f"{m} {o}".strip()
def judge(f, ins):
    if any(t.startswith("mov rsp, ") for _, t in ins) and not any(t.startswith("sub rsp") for _, t in ins[:3]) or len(ins) > 12 and ins[0][1] == "mov qword ptr [rsp + 8], rbx" and any(t == "mov rsp, r11" for _, t in ins): kinds["known: give_up, fell, longjmp, Microsoft"] += 1; return
    begin, end, x = f; pro, flags, cs = codes(x)
    if flags & 4: kinds["chained"] += 1; return
    kinds["functions"] += 1
    told = sorted(((o, k, v) for o, k, v in cs), key=lambda c: c[0]); real = []; frame = next((v for _, k, v in cs if k == "frame"), None); done = False; low = None; i = 0
    ends = [at for at, _ in ins[1:]] + [end]
    while i < len(ins):
        at, t = ins[i]; behind = ends[i] - begin; inside = behind <= pro; op, _, rest = t.partition(" "); rest = rest.strip()
        moves = op in ("push", "pop", "pushf", "popf", "enter", "leave", "pushfq", "popfq") or re.match(r"(rsp|esp|sp)\b", rest) and op not in ("cmp", "test", "or", "bt") and not op.startswith("j") and op != "call"
        if op == "xchg" and re.search(r"\brsp\b(?!\])", rest) and "[" not in rest: moves = True
        if inside:
            if op == "push": real.append((behind, "push", rest))
            elif op == "sub" and rest.startswith("rsp, "): real.append((behind, "sub", num(rest[5:])) if not rest[5:].startswith("r") else (behind, "sub", None))
            elif op == "lea" and rest.startswith("rsp, [rsp - "): real.append((behind, "sub", num(rest[12:-1])))
            elif op == "add" and rest.startswith("rsp, -"): real.append((behind, "sub", num(rest[6:])))
            elif moves: wrong("the beginning moves rsp otherwise", begin, t)
        elif moves:

            j, sees = i, []
            if op == "add" and re.match(r"rsp, [0-9]", rest) or op == "sub" and rest.startswith("rsp, -") or op == "lea" and re.match(r"rsp, \[r\w+", rest): sees.append(t); j += 1
            while j < len(ins) and ins[j][1].startswith("pop "): j += 1
            last = ins[j][1] if j < len(ins) else ""
            where = re.match(r"jmp\s+(?:QWORD PTR )?([0-9a-f]+)\b", last)
            out = last.startswith("ret") or last.startswith("repz ret") or last.startswith("jmp") and (not where or not begin < num(where[1]) < end)
            took = sum(num(s.split(", ")[1].lstrip("-")) for s in sees if s.startswith(("add", "sub"))); pops = [s.split()[1] for _, s in ins[i + len(sees):j]]
            pushes = [v for _, k, v in reversed(told) if k == "push"]; subs = sum(v for _, k, v in told if k == "sub")
            if t == "mov rsp, qword ptr [rcx + 0x10]": kinds["longjmp"] += 1
            elif frame and op in ("push", "pushfq", "pop", "popfq"): pass
            elif not out: wrong("rsp moves in the middle", begin, f"+{at - begin:x} {t}")
            elif not frame and (took != subs or pops != pushes): wrong("a way out gives back something else", begin, f"+{at - begin:x} {took:x} of {subs:x}, {pops} of {pushes}")
            else: kinds["ways out"] += 1
            i = max(j, i);
        i += 1
    want = [c for c in told if c[1] in ("push", "sub")]
    if want and all(o == 0 for o, _, _ in want): kinds["entered with everything laid"] += 1; return
    if real != want and not (len(real) == len(want) and all(a[0] == w[0] and a[1] == w[1] and (a[2] == w[2] or a[2] is None) for a, w in zip(real, want))): wrong("the row says something else than the beginning does", begin, f"{real} told {want}")
calls = set()
for f in rows:
    ins = list(lines(f[0], f[1]))
    for _, t in ins:
        if (m := re.match(r"(?:call|jmp) (0x[0-9a-f]+)$", t)): calls.add(num(m[1]))
    judge(f, ins)
for at in sorted(calls):
    q = bisect.bisect_right(starts, at) - 1
    if q >= 0 and at < rows[q][1] or off(at) is None: continue
    kinds["leaves"] += 1
    for a, t in lines(at, at + 4096):
        if t.startswith(("push", "pop", "call")) or re.match(r"(sub|add|lea|mov) rsp,", t): wrong("no row, and no leaf", at, f"+{a - at:x} {t}"); break
        if t.startswith(("ret", "jmp")): break
print(dict(kinds)); print("FAIL" if bad else "PASS", dict(bad)); sys.exit(bool(bad))
