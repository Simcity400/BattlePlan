"""python parity/Z4/unwound.py [--without-hooks] FILE
The collector has to show the quick way round each of its hooks; every other file has none, so it is asked `--without-hooks`.
Does Windows walk through every instruction of it? Each function's row in .pdata against its own code: what the beginning pushes and takes is what the row says, at the right byte;
each register that the row calls kept lies where Windows looks for it, counted from the frame's own register if there is one, and nobody changes rbx, rbp or r12 to r15 without having kept them, nor who is offered to C rsi, rdi and xmm6 to 15 (among themselves Blood's functions may);
behind it rsp moves only on a way out that Windows knows by itself (add rsp or lea rsp, pops, ret or a jump out of the function), and nothing but a leaf stands without a row."""
import bisect, os, re, struct, sys
from collections import Counter
from pathlib import Path
HAS_HOOKS = "--without-hooks" not in sys.argv[1:]
path = sys.argv[-1]; b = open(path, "rb").read()
pe = struct.unpack_from("<I", b, 0x3C)[0]; n, opt = struct.unpack_from("<H", b, pe + 6)[0], struct.unpack_from("<H", b, pe + 20)[0]
base = struct.unpack_from("<Q", b, pe + 48)[0]
secs = [struct.unpack_from("<8sIIII", b, pe + 24 + opt + 40 * i) for i in range(n)]
def off(rva):
    for _, vs, va, rs, ra in secs:
        if va <= rva < va + max(vs, rs): return ra + rva - va
optional = pe + 24
if opt < 112 + 4 * 8 or struct.unpack_from("<I", b, optional + 108)[0] < 4:
    sys.exit(f"FAIL {path}: missing Windows exception directory")
def dirof(k): return struct.unpack_from("<II", b, optional + 112 + 8 * k)
pd, size = dirof(3)
if not pd or not size or size % 12:
    sys.exit(f"FAIL {path}: invalid Windows exception directory at {pd:#x} ({size} bytes)")
offset = off(pd)
if offset is None or offset + size > len(b) or off(pd + size - 1) != offset + size - 1:
    sys.exit(f"FAIL {path}: truncated Windows exception directory")
rows = sorted(struct.iter_unpack("<III", memoryview(b)[offset:offset + size]))
if any(begin >= end or not info for begin, end, info in rows):
    sys.exit(f"FAIL {path}: invalid Windows unwind row")
REG = "rax rcx rdx rbx rsp rbp rsi rdi r8 r9 r10 r11 r12 r13 r14 r15".split()
VOLATILE = {"rax", "rcx", "rdx", "r8", "r9", "r10", "r11"}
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
OF = {part: whole for whole, parts in {"rbx": "ebx bx bl bh", "rbp": "ebp bp bpl", "rsi": "esi si sil", "rdi": "edi di dil", **{f"r{n}": f"r{n}d r{n}w r{n}b" for n in range(12, 16)}, **{f"xmm{n}": f"ymm{n} zmm{n}" for n in range(6, 16)}}.items() for part in [whole, *parts.split()]}
ONLY_LOOKS = re.compile(r"(cmp|test|push|bt|jmp|call|nop|prefetch\w*|v?u?comis[sd]|v?p?testp?[sd]?|v?ptest|mul|imul|div|idiv)$")
def offered():
    at, size = dirof(0)
    if not size: return set()
    _, functions, _, table = struct.unpack_from("<IIII", b, off(at) + 16)
    return set(struct.unpack_from(f"<{functions}I", b, off(table)))
OFFERED, EVERYONE = offered(), {"rbx", "rbp", "r12", "r13", "r14", "r15"}
def changes(t, f):
    return {r for r in changed(t) if r in EVERYONE or f in OFFERED}
def changed(t):
    op, _, rest = t.partition(" "); parts = rest.split(", ")
    if "ret" in t: return set()
    if (op.startswith("rep") or re.match(r"(movs|stos|cmps|scas|lods)[bwdq]$", op)) and "xmm" not in t: return {"rdi", "rsi"} if "movs" in t or "cmps" in t else {"rsi"} if "lods" in t else {"rdi"}
    if op == "cpuid": return {"rbx"}
    if op == "lock": op, _, rest = rest.partition(" "); parts = rest.split(", ")
    if ONLY_LOOKS.match(op) and not (op == "imul" and len(parts) > 1): return set()
    return {OF[q] for q in (parts if op in ("xchg", "xadd") else parts[:1]) if q in OF}
STORE = re.compile(r"v?mov(?:|[au]p[sd]|dq[au]) (?:xmmword|qword) ptr \[(r\w+)(?: ([+-]) (0x[0-9a-f]+|[0-9]+))?\], (\w+)$")
def lies(ins, ends, begin, pro, told):
    d, at, put, subs = 0, {}, {}, [v for _, k, v in told if k == "sub"]
    for (_, t), end in zip(ins, ends):
        if end - begin > pro: break
        op, _, rest = t.partition(" ")
        if s := STORE.match(t):
            if s[1] == "rsp" or s[1] in at: put.setdefault(s[4], (end - begin, (d if s[1] == "rsp" else at[s[1]]) - (num(s[3] or "0") if s[2] != "-" else -num(s[3]))))
        elif op == "push": d += 8
        elif op in ("sub", "add", "lea") and rest.startswith("rsp, ") and subs: d += subs.pop(0)
        elif (s := re.match(r"mov (r\w+), rsp$", t)): at[s[1]] = d
        elif (s := re.match(r"lea (r\w+), \[(r\w+)(?: ([+-]) (0x[0-9a-f]+|[0-9]+))?\]$", t)) and (s[2] == "rsp" or s[2] in at): at[s[1]] = (d if s[2] == "rsp" else at[s[2]]) - (num(s[4] or "0") if s[3] != "-" else -num(s[4]))
        elif rest.split(", ")[0] in at and op not in ("cmp", "test"): del at[rest.split(", ")[0]]
    return at, put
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
    keeps = {v[0]: (o, v[1]) for o, k, v in told if k == "keep"}; safe = set(keeps) | {v for _, k, v in told if k == "push"}
    leaves = any(t == "mov rsp, qword ptr [rcx + 0x10]" for _, t in ins)
    if not leaves and (lost := next(((at, t) for at, t in ins if not changes(t, begin) <= safe), None)): wrong("it changes a register that it hasn't kept", begin, f"+{lost[0] - begin:x} {lost[1]}")
    if keeps and any(o for o, _ in keeps.values()):
        at, put = lies(ins, ends, begin, pro, told); base = at.get(frame[0], 0) + frame[1] if frame else sum(8 if k == "push" else v for _, k, v in told if k in ("push", "sub"))
        for who, (o, place) in keeps.items():
            kinds["kept"] += 1
            if who not in put or put[who][0] > o: wrong("a register is told as kept before it is", begin, f"{who} at +{o:x}")
            elif put[who][1] != base - place: wrong("Windows looks for a kept register in another place", begin, f"{who}: {place - base + put[who][1]:+#x} from where it lies")
    while i < len(ins):
        at, t = ins[i]; behind = ends[i] - begin; inside = behind <= pro; op, _, rest = t.partition(" "); rest = rest.strip()
        moves = op in ("push", "pop", "pushf", "popf", "enter", "leave", "pushfq", "popfq") or re.match(r"(rsp|esp|sp)\b", rest) and op not in ("cmp", "test", "or", "bt") and not op.startswith("j") and op != "call"
        if op == "xchg" and re.search(r"\brsp\b(?!\])", rest) and "[" not in rest: moves = True
        if inside:
            if op == "push" and rest in VOLATILE and (behind, "sub", 8) in told:
                real.append((behind, "sub", 8))
            elif op == "push": real.append((behind, "push", rest))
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
            if pops and pops[0] in VOLATILE and subs == took + 8 and len(pops) == len(pushes) + 1:
                took += 8
                pops = pops[1:]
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
        if changes(t, at): wrong("it changes a register that it hasn't kept", at, f"+{a - at:x} {t}"); break
        if t.startswith(("ret", "jmp")) or t == "int 0x29": break
def looks_hook_sets():
    root = Path(__file__).resolve().parents[2]
    sets = []
    for rel in ("pkg/collector/native/hooks.def", "parity/Z4/dll/native/hooks.def"):
        p = root / rel
        if not p.is_file(): continue
        names = set()
        for line in p.read_text(encoding="utf-8", errors="replace").splitlines():
            m = re.match(r"\s*HOOK\(\s*(\w+)\s*,[^,]+,[^,]+,\s*LOOKS\s*,", line)
            if m: names.add(m.group(1))
        if names: sets.append((rel, names))
    return sets
def rva_is_code(rva):
    for name, vs, va, rs, ra in secs:
        if va <= rva < va + max(vs, rs): return name.rstrip(b"\x00") == b".text"
    return False
def quick_from_rules(expected_names):
    found = {}
    for name, vs, va, rs, ra in secs:
        if name.rstrip(b"\x00") not in (b".data", b".rdata"): continue
        for o in range(0, rs - 128, 64):
            name_va = struct.unpack_from("<Q", b, ra + o)[0]
            if name_va < base: continue
            no = off(name_va - base)
            if no is None: continue
            end_s = b.find(b"\x00", no, no + 80)
            if end_s < 0: continue
            hname = b[no:end_s].decode("ascii", "ignore")
            if hname not in expected_names: continue
            duty = struct.unpack_from("<I", b, ra + o + 32)[0]
            entry_va = struct.unpack_from("<Q", b, ra + o + 56)[0]
            quick_va = struct.unpack_from("<Q", b, ra + o + 120)[0]
            if duty == 0 and entry_va >= base and quick_va >= base and rva_is_code(entry_va - base) and rva_is_code(quick_va - base):
                found[f"quick_{hname}"] = quick_va - base
    return found
def quick_symbols():
    sym_off, sym_cnt = struct.unpack_from("<II", b, pe + 8)
    found = {}
    if sym_off and sym_cnt:
        str_off = sym_off + sym_cnt * 18
        i = 0
        while i < sym_cnt:
            raw, val, sec, _, sc, aux = struct.unpack_from("<8sIhHBB", b, sym_off + i * 18)
            i += 1 + aux
            if sec < 1 or sec > len(secs) or sc not in (2, 3): continue
            if raw[:4] == b"\x00\x00\x00\x00":
                so = struct.unpack_from("<I", raw, 4)[0]
                end_s = b.find(b"\x00", str_off + so)
                name = b[str_off + so:end_s].decode("utf-8", "replace")
            else:
                name = raw.rstrip(b"\x00").decode("utf-8", "replace")
            if name.startswith("quick_"):
                found[name] = secs[sec - 1][2] + val
    exp_at, exp_size = dirof(0)
    if exp_size and off(exp_at) is not None:
        _, _, num_names, funcs_rva, names_rva, ords_rva = struct.unpack_from("<6I", b, off(exp_at) + 16)
        if num_names and off(funcs_rva) is not None and off(names_rva) is not None and off(ords_rva) is not None:
            funcs = struct.unpack_from(f"<{struct.unpack_from('<I', b, off(exp_at) + 20)[0]}I", b, off(funcs_rva))
            names = struct.unpack_from(f"<{num_names}I", b, off(names_rva))
            ords = struct.unpack_from(f"<{num_names}H", b, off(ords_rva))
            for n_rva, o in zip(names, ords):
                no = off(n_rva)
                if no is None: continue
                end_s = b.find(b"\x00", no)
                name = b[no:end_s].decode("utf-8", "replace")
                if name.startswith("quick_") and o < len(funcs):
                    found[name] = funcs[o]
    if not found:
        sets = looks_hook_sets()
        for rel, names in sets:
            matched = quick_from_rules(names)
            if matched:
                found.update(matched)
                missing = sorted(names - {k[6:] for k in matched})
                if missing:
                    wrong("missing quick_ wrapper from hooks table", 0, f"{rel}: {missing[:4]}")
                break
        if not found and sets and HAS_HOOKS:
            wrong("no quick_ wrappers found despite hooks.def LOOKS hooks", 0, f"expected from {sets[0][0]} ({len(sets[0][1])} LOOKS hooks)")
    return found
for name, rva in sorted(quick_symbols().items()):
    if off(rva) is None: continue
    kinds["quick_tails"] += 1
    q = bisect.bisect_right(starts, rva) - 1
    if q >= 0 and rows[q][0] == rva:
        begin, end = rows[q][0], rows[q][1]
        ins = list(lines(begin, end))
    else:
        begin, ins, far = rva, [], rva
        for a, t in lines(rva, rva + 256):
            ins.append((a, t))
            if (bm := re.match(r"j\w+ (0x[0-9a-f]+)$", t)) and rva < num(bm[1]) < rva + 256:
                far = max(far, num(bm[1]))
            if a >= far and (t.startswith(("ret", "repz ret")) or t.startswith("jmp ")):
                break
        end = (ins[-1][0] + 1) if ins else rva
    jumps = 0
    for a, t in ins:
        if t.startswith(("ret", "repz ret")):
            wrong("quick_ wrapper returns instead of tail-jumping", rva, f"{name} +{a - begin:x} {t}")
        elif t.startswith("call "):
            if not re.match(r"call 0x[0-9a-f]+$", t):
                wrong("quick_ wrapper makes an indirect call instead of a tail jump", rva, f"{name} +{a - begin:x} {t}")
        elif t.startswith("jmp "):
            m = re.match(r"jmp (0x[0-9a-f]+)$", t)
            if not m or not (begin <= num(m[1]) < end):
                jumps += 1
    if jumps == 0:
        wrong("quick_ wrapper has no tail jump", rva, name)
print(dict(kinds)); print("FAIL" if bad else "PASS", dict(bad)); sys.exit(bool(bad))
