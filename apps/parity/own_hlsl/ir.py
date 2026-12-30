"""SPIR-V words as blocks of instructions, with the order of steps and the folding rules that decide the arithmetic of the finished form.
The rules follow the behaviour of the pinned optimiser (Apache 2.0, read as reference); ours in Blood is written from this model."""
import math, struct
NONE = None
def f_of(bits): return struct.unpack("<f", struct.pack("<I", bits))[0]
def bits_of(v):
    try: return struct.unpack("<I", struct.pack("<f", v))[0]
    except OverflowError: return 0xff800000 if v < 0 else 0x7f800000
def r32(v): return f_of(bits_of(v)) if v == v else v
def s32(u): return u - 2**32 if u >> 31 else u

ADD, SUB, MUL, DIV, NEG = 129, 131, 133, 136, 127
IADD, ISUB, IMUL, SDIV, INEG = 128, 130, 132, 135, 126
COPY, SELECT, PHI, EXTRACT, INSERT, CONSTRUCT, SHUFFLE, DOT, VTS, UNDEF = 83, 169, 245, 81, 82, 80, 79, 148, 142, 1
LOAD, STORE, CHAIN, VAR, CALL, NOP = 61, 62, 65, 59, 57, 0
BR, COND, SWITCH, KILL, RET, RETV, UNREACH = 249, 250, 251, 252, 253, 254, 255
TERMS = {BR, COND, SWITCH, KILL, RET, RETV, UNREACH}
COMPARES = {164, 165, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, *range(180, 192)}
INTFOLD = {199, 197, 198, 128, 170, 132, 171, 130, 167, 164, 168, 165, 166, 200, 135, 169, 173, 175, 196, 195, 194, 177, 179, 139, 126, 138, 134, 172, 174, 176, 178, 137}
CONSTRULES = {80, 81, 82, 110, 109, 111, 112, 148, 129, 136, 133, 131, 169, *range(180, 192), 79, 142, 144, 145, 84, 127, 126, 128, 130, 132, 134, 135, 137, 138, 139}
EXTRULES = {46, 39, 38, 37, 79, 42, 41, 40, 80, 44, 45, 43, 81, 13, 14, 15, 16, 17, 18, 27, 28, 29, 30, 31, 25, 26}


class I:
    __slots__ = ("op", "ty", "id", "a", "l", "b", "uid")
    def __init__(s, op, ty, id, a=(), l=(), b=None): s.op, s.ty, s.id, s.a, s.l, s.b, s.uid = op, ty, id, list(a), tuple(l), b, 0
    def __repr__(s): return f"%{s.id} = {s.op} {s.a} {s.l}"


class B:
    def __init__(s, id): s.id, s.ins, s.merge, s.term = id, [], None, None
    def succ(s):
        t = s.term
        if t.op in (BR, COND): return list(t.l)
        if t.op == SWITCH: return [t.l[0]] + list(t.l[2::2])
        return []


class Mod:
    def __init__(s, data):
        w = struct.unpack(f"<{len(data) // 4}I", data); s.bound = w[3]; s.types, s.K, s.kid, s.globals, s.names, s.deco, s.mdeco, s.funcs, s.uid = {}, {}, {}, {}, {}, {}, {}, {}, 0
        s.defs, s.users, s.tid, s.undef = {}, {}, {}, {}; at, f, b, s.glsl, s.mnames = 5, None, None, None, {}
        while at < len(w):
            op, n = w[at] & 0xffff, w[at] >> 16; a = w[at + 1:at + n]; at += n
            if op == 5: s.names[a[0]] = b"".join(x.to_bytes(4, "little") for x in a[1:]).split(b"\0")[0].decode()
            elif op == 15: s.entry, s.model = a[1], a[0]
            elif op == 71: s.deco.setdefault(a[0], {})[a[1]] = a[2] if len(a) > 2 else True
            elif op == 72: s.mdeco.setdefault(a[0], {}).setdefault(a[1], {})[a[2]] = a[3] if len(a) > 3 else True
            elif 19 <= op <= 33: s.types[a[0]] = (op, *a[1:]); s.tid.setdefault((op, *a[1:]), a[0])
            elif op in (41, 42): s.konst(a[0], "b", int(op == 41), a[1])
            elif op == 43: s.konst(a[0], "s", a[2], a[1])
            elif op == 44: s.konst(a[0], "c", tuple(s.same.get(x, x) for x in a[2:]), a[1])
            elif op == 46: s.konst(a[0], "n", None, a[1])
            elif op == 1 and f is None: s.undef[a[0]] = a[1]; s.defs[a[1]] = I(UNDEF, a[0], a[1])
            elif op == VAR and f is None: v = I(VAR, a[0], a[1], [s.same.get(x, x) for x in a[3:]], (a[2],)); s.globals[a[1]] = v; s.defs[a[1]] = v
            elif op == 54: f = s.funcs[a[1]] = {"ty": a[0], "params": [], "blocks": [], "id": a[1]}
            elif op == 55: f["params"].append(a[1]); s.defs[a[1]] = I(55, a[0], a[1])
            elif op == 56: f = None
            elif f is not None:
                if op == 248: b = B(a[0]); f["blocks"].append(b)
                elif op in (8, 317, 0): pass
                elif op == 247: b.merge = ("sel", a[0])
                elif op == 246: b.merge = ("loop", a[0], a[1])
                else:
                    i = s.instruction(op, a); s.uid += 1; i.uid = s.uid; i.b = b
                    if op in TERMS: b.term = i
                    else: b.ins.append(i)
                    if i.id: s.defs[i.id] = i

    same = {}
    def konst(s, ty, kind, v, id=None):
        if "same" not in s.__dict__: s.same = {}
        k = (ty, kind, v)
        if k in s.kid:
            if id is not None: s.same[id] = s.kid[k]; s.K[id] = k; s.defs[id] = I(43, ty, id)
            return s.kid[k]
        if id is None: id = s.bound; s.bound += 1
        s.kid[k] = id; s.K[id] = k; s.defs[id] = I(43, ty, id); return id

    def instruction(s, op, a):
        r = lambda q: [s.same.get(x, x) for x in q]
        if op == BR: return I(op, None, 0, [], a)
        if op == COND: return I(op, None, 0, r(a[:1]), a[1:3])
        if op == SWITCH: return I(op, None, 0, r(a[:1]), a[1:])
        if op in (KILL, RET, UNREACH): return I(op, None, 0)
        if op == RETV: return I(op, None, 0, r(a))
        if op == STORE: return I(op, None, 0, r(a[:2]))
        if op == VAR: return I(op, a[0], a[1], r(a[3:]), (a[2],))
        if op == LOAD: return I(op, a[0], a[1], r(a[2:3]))
        if op == 12: return I(1000 + a[3], a[0], a[1], r(a[4:]))
        if op == SHUFFLE: return I(op, a[0], a[1], r(a[2:4]), a[4:])
        if op == EXTRACT: return I(op, a[0], a[1], r(a[2:3]), a[3:])
        if op == INSERT: return I(op, a[0], a[1], r(a[2:4]), a[4:])
        if op == PHI: return I(op, a[0], a[1], r(a[2::2]), a[3::2])
        if op in (87, 88): return I(op, a[0], a[1], r(a[2:4]) + r(a[5:]), a[4:5])
        if op in (207, 208, 209, 84, 124) or op >= 77 or op in (CALL, CHAIN, 66, COPY): return I(op, a[0], a[1], r(a[2:]))
        if op == UNDEF: return I(op, a[0], a[1])
        raise KeyError(op)

    def t(s, ty): return s.types[ty]
    def isvec(s, ty): return s.types[ty][0] == 23
    def elem(s, ty): t = s.types[ty]; return t[1] if t[0] == 23 else ty
    def isfloat(s, ty): return s.types[s.elem(ty)][0] == 22
    def width(s, ty): t = s.types[ty]; return t[2] if t[0] == 23 else 1
    def type_id(s, *t):
        if t not in s.tid: s.tid[t] = s.bound; s.types[s.bound] = t; s.bound += 1
        return s.tid[t]
    def tyof(s, id): return s.defs[id].ty
    def new(s): s.bound += 1; return s.bound - 1

    def comps(s, k):
        ty, kind, v = s.K[k]
        if kind == "n": return [s.konst(s.elem(ty), "n", None)] * s.width(ty)
        return list(v)
    def fv(s, k): ty, kind, v = s.K[k]; return 0.0 if kind == "n" else f_of(v)
    def iv(s, k): ty, kind, v = s.K[k]; return 0 if kind == "n" else v
    def iszero(s, k):
        ty, kind, v = s.K[k]
        if kind == "n": return True
        if kind == "c": return all(s.iszero(x) for x in v)
        return (v & 0x7fffffff if s.types[ty][0] == 22 else v) == 0 if s.types[ty][0] != 22 else v == 0
    def haszero(s, k): ty, kind, v = s.K[k]; return any(s.haszero(x) for x in v) if kind == "c" else s.iszero(k)
    def fconst(s, ty, v): return s.konst(ty, "s", 0x7fc00000 if v != v else bits_of(v))
    def undefined(s, ty):
        if ty not in s.undef: s.undef[ty] = s.new(); s.defs[s.undef[ty]] = I(UNDEF, ty, s.undef[ty])
        return s.undef[ty]

    def analyze(s, i):
        s.forget(i)
        for x in i.a: d = s.users.setdefault(x, {}); d[i] = d.get(i, 0) + 1
        s.held[i] = list(i.a)
    def forget(s, i):
        for x in s.held.pop(i, ()):
            d = s.users.get(x)
            if d and i in d: d[i] -= 1; d[i] or d.pop(i)
    def uses(s, id): return sum(s.users.get(id, {}).values())
    def userlist(s, id): return sorted(s.users.get(id, {}), key=lambda i: i.uid)
    def renumber(s):
        """What a fresh reading of the words does: the order of instructions is the order of numbers, and the uses are counted anew."""
        s.users, s.held, s.uid = {}, {}, 0
        for b in s.blocks:
            for i in [*b.ins, b.term]: s.uid += 1; i.uid = s.uid; i.b = b; s.analyze(i)
    def recount(s):
        s.users, s.held = {}, {}
        for b in s.blocks:
            for i in [*b.ins, b.term]: i.b = b; s.analyze(i)
    def made(s, op, ty, a, l=(), before=None):
        i = I(op, ty, s.new(), a, l, before and before.b); s.uid += 1; i.uid = s.uid; s.defs[i.id] = i; s.analyze(i)
        if before is not None: s.before.setdefault(before, []).append(i)
        return i
    def replace(s, old, new):
        for u in s.userlist(old): u.a = [new if x == old else x for x in u.a]; s.analyze(u)
    def settle(s):
        """Puts the instructions that rules made where they belong."""
        if not s.before: return
        def put(i, out):
            for x in s.before.get(i, ()): put(x, out)
            out.append(i)
        for b in s.blocks:
            out = []
            for i in b.ins: put(i, out)
            for x in s.before.get(b.term, ()): put(x, out)
            b.ins = out
        s.before = {}

    def flow(s):
        s.by = {b.id: b for b in s.blocks}; s.preds = {b.id: [] for b in s.blocks}
        for b in s.blocks:
            for x in b.succ():
                if b.id not in s.preds[x]: s.preds[x].append(b.id)
        seen, post = set(), []
        stack = [(s.blocks[0].id, iter(s.by[s.blocks[0].id].succ()))]; seen.add(s.blocks[0].id)
        while stack:
            n, it = stack[-1]
            for x in it:
                if x not in seen: seen.add(x); stack.append((x, iter(s.by[x].succ()))); break
            else: post.append(n); stack.pop()
        s.rpo = post[::-1]; order = {n: k for k, n in enumerate(s.rpo)}; s.idom = {s.rpo[0]: s.rpo[0]}; changed = True
        while changed:
            changed = False
            for n in s.rpo[1:]:
                new = None
                for p in s.preds[n]:
                    if p in s.idom:
                        if new is None: new = p
                        else:
                            q = p
                            while q != new:
                                while order[q] > order[new]: q = s.idom[q]
                                while order[new] > order[q]: new = s.idom[new]
                if s.idom.get(n) != new: s.idom[n] = new; changed = True
    def dominates(s, a, b):
        if b not in s.idom: return False
        while True:
            if a == b: return True
            n = s.idom[b]
            if n == b: return False
            b = n


def arith(name, x, y):
    if name == ADD: return x + y
    if name == SUB: return x - y
    if name == MUL: return x * y
def two(f):
    def g(m, ty, a, b): return m.fconst(ty, f(m.fv(a), m.fv(b)))
    return g
def f32op(op): return two(lambda x, y: r32(arith(op, x, y)) if not (math.isinf(x) or math.isinf(y) or x != x or y != y) else arith(op, x, y))
def fdiv(m, ty, a, b):
    d, n = m.K[b], m.fv(a); y = m.fv(b)
    if y == 0:
        if m.iszero(a): return m.fconst(ty, math.nan)
        r = -math.inf if n < 0 else math.inf
        return m.fconst(ty, -r if m.iv(b) == 0x80000000 else r)
    return m.fconst(ty, r32(n / y))
def less(x, y): return x < y or x == 0 and y == 0 and math.copysign(1, x) < math.copysign(1, y)
def fmin(m, ty, a, b): return (a if less(m.fv(a), m.fv(b)) else b) if m.isfloat(ty) else (a if s32(m.iv(a)) < s32(m.iv(b)) else b)
def fmax(m, ty, a, b): return (a if less(m.fv(b), m.fv(a)) else b) if m.isfloat(ty) else (a if s32(m.iv(a)) > s32(m.iv(b)) else b)
def each(m, ty, rule, *a):
    if any(x is None for x in a): return None
    if m.isvec(ty):
        out = [rule(m, m.elem(ty), *q) for q in zip(*(m.comps(x) for x in a))]
        return None if any(x is None for x in out) else m.konst(ty, "c", tuple(out))
    return rule(m, ty, *a)
def safe(f):
    def g(*a):
        try: return r32(f(*a))
        except OverflowError: return math.inf
        except ValueError: return math.nan
    return g
ONE = {13: math.sin, 14: math.cos, 15: math.tan, 16: math.asin, 17: math.acos, 18: math.atan, 27: math.exp, 28: math.log, 29: lambda x: 2.0 ** x, 30: math.log2, 31: math.sqrt}
TWO = {25: math.atan2, 26: math.pow}
CMP = {180: "==", 181: "==", 182: "!=", 183: "!=", 184: "<", 185: "<", 186: ">", 187: ">", 188: "<=", 189: "<=", 190: ">=", 191: ">="}
def compare(how, x, y): return {"==": x == y, "!=": x != y, "<": x < y, ">": x > y, "<=": x <= y, ">=": x >= y}[how]
def fcmp(op):
    def g(m, ty, a, b):
        x, y = m.fv(a), m.fv(b); un = x != x or y != y; ordered = op % 2 == 0
        return m.konst(ty, "b", int((not un and compare(CMP[op], x, y)) if ordered else (un or compare(CMP[op], x, y))))
    return g
def intop(op, v):
    x = v[0]; y = v[1] if len(v) > 1 else 0; sx, sy = s32(x), s32(y); M = 0xffffffff
    if op in (128, 130, 132): return {128: x + y, 130: x - y, 132: x * y}[op] & M
    if op == 135: return (int(abs(sx) // abs(sy)) * (1 if (sx < 0) == (sy < 0) else -1)) & M if y else 0
    if op == 134: return x // y if y else 0
    if op == 137: return x % y if y else 0
    if op == 138: return int(math.fmod(sx, sy)) & M if y else 0
    if op == 139: return sx % sy & M if y else 0
    if op == 126: return -x & M
    if op in (170, 164): return int(x == y)
    if op in (171, 165): return int(x != y)
    if op == 166: return int(bool(x or y))
    if op == 167: return int(bool(x and y))
    if op == 168: return int(not x)
    if op == 169: return v[1] if x else v[2]
    if op in (173, 175, 177, 179): return int({173: sx > sy, 175: sx >= sy, 177: sx < sy, 179: sx <= sy}[op])
    if op in (172, 174, 176, 178): return int({172: x > y, 174: x >= y, 176: x < y, 178: x <= y}[op])
    if op in (197, 198, 199): return {197: x | y, 198: x ^ y, 199: x & y}[op]
    raise KeyError(op)

def foldable(m, i):
    if i.op >= 1000: return i.op - 1000 in EXTRULES
    return i.op in CONSTRULES or scalarfold(m, i) or vectorfold(m, i)
def isint(m, ty): return m.types[ty][0] in (20, 21)
def scalarfold(m, i): return i.op in INTFOLD and isint(m, i.ty) and all(isint(m, m.tyof(x)) for x in i.a)
def vectorfold(m, i): return i.op in INTFOLD and m.isvec(i.ty) and isint(m, m.elem(i.ty)) and all(m.isvec(m.tyof(x)) and isint(m, m.elem(m.tyof(x))) for x in i.a)

def constant(m, i, look=lambda x: x):
    """The constant an instruction comes to, or None."""
    if not foldable(m, i): return None
    ids = [look(x) for x in i.a]; c = [x if x in m.K else None for x in ids]; op, ty = i.op, i.ty
    r = rule_constant(m, i, op, ty, c)
    if r is not None: return r
    if op >= 1000: return None
    if scalarfold(m, i):
        if None not in c: v = intop(op, [m.iv(x) for x in c]); return m.konst(ty, "b" if m.types[ty][0] == 20 else "s", v)
        if len(c) == 2:
            k = c[0] if c[0] is not None else c[1]
            if k is not None:
                v = m.iv(k)
                if op == 132 and v == 0: return m.konst(ty, "s", 0)
                if op == 199 and v == 0: return m.konst(ty, "s", 0)
                if op == 166 and v: return m.konst(ty, "b", 1)
                if op == 167 and not v: return m.konst(ty, "b", 0)
    elif vectorfold(m, i) and None not in c:
        e = m.elem(ty); kind = "b" if m.types[e][0] == 20 else "s"
        return m.konst(ty, "c", tuple(m.konst(e, kind, intop(op, [m.iv(x) for x in row])) for row in zip(*(m.comps(x) for x in c))))
    return None

def rule_constant(m, i, op, ty, c):
    if op == CONSTRUCT:
        if None in c: return None
        flat = []
        for x in c: flat += m.comps(x) if m.isvec(ty) and m.isvec(m.K[x][0]) else [x]
        return m.konst(ty, "c", tuple(flat))
    if op == EXTRACT:
        k = c[0]
        if k is None: return None
        for x in i.l:
            if m.K[k][1] == "n": return m.konst(ty, "n", None)
            k = m.K[k][2][x]
        return k
    if op == INSERT:
        if c[0] is None or c[1] is None or len(i.l) != 1: return None
        t = m.types[m.K[c[1]][0]]
        if t[0] not in (23, 24): return None
        part = [m.konst(t[1], "n", None)] * t[2] if m.K[c[1]][1] == "n" else list(m.K[c[1]][2]); part[i.l[0]] = c[0]
        return m.konst(ty, "c", tuple(part))
    if op == SHUFFLE:
        if None in c or 0xffffffff in i.l: return None
        both = m.comps(c[0]) + m.comps(c[1]); return m.konst(ty, "c", tuple(both[x] for x in i.l))
    if op in (109, 110): return each(m, ty, lambda m, t, a: m.konst(t, "s", (int(m.fv(a)) if math.isfinite(m.fv(a)) else 0) & 0xffffffff), c[0])
    if op in (111, 112): return each(m, ty, lambda m, t, a: m.fconst(t, float(s32(m.iv(a)) if op == 111 else m.iv(a))), c[0])
    if op == DOT:
        for x in c:
            if x is not None and m.iszero(x): return m.konst(ty, "s", 0)
        if None in c: return None
        s = 0.0
        for x, y in zip(m.comps(c[0]), m.comps(c[1])): s = r32(s + r32(m.fv(x) * m.fv(y)))
        return m.fconst(ty, s)
    if op in (ADD, SUB, MUL):
        r = each(m, ty, f32op(op), *c)
        if r is None and op == SUB and i.a[0] == i.a[1]: return m.konst(ty, "n", None)
        return r
    if op == ISUB and None in c and i.a[0] == i.a[1]: return m.konst(ty, "n", None)
    if op == DIV:
        r = each(m, ty, fdiv, *c)
        if r is None and c == [None, None]:
            v = 1.0 if i.a[0] == i.a[1] else -1.0 if any(m.defs[i.a[k]].op == NEG and m.defs[i.a[k]].a[0] == i.a[1 - k] for k in (0, 1)) else None
            if v is not None: k = m.fconst(m.elem(ty), v); return m.konst(ty, "c", (k,) * m.width(ty)) if m.isvec(ty) else k
        return r
    if op == SELECT:
        if c[1] is None or c[2] is None: return None
        return c[1] if c[1] == c[2] or m.iszero(c[1]) and m.iszero(c[2]) else None
    if op in CMP:
        r = each(m, ty, fcmp(op), *c)
        return r if r is not None else clamp_compare(m, i, op, ty, c)
    if op == VTS:
        if c[0] is not None and m.iszero(c[0]): return c[0]
        if c[1] is not None and m.iszero(c[1]): return m.konst(ty, "n", None)
        if None in c: return None
        return m.konst(ty, "c", tuple(m.fconst(m.elem(ty), r32(m.fv(x) * m.fv(c[1]))) for x in m.comps(c[0])))
    if op in (144, 145):
        if None in c: return None
        raise NotImplementedError("a constant matrix")
    if op == NEG: return each(m, ty, lambda m, t, a: m.konst(t, "s", m.iv(a) ^ 0x80000000), c[0])
    if op == INEG: return each(m, ty, lambda m, t, a: m.konst(t, "s", -m.iv(a) & 0xffffffff), c[0])
    if op < 1000: return None
    g = op - 1000
    if g in ONE: f = safe(ONE[g]); return each(m, ty, lambda m, t, a: m.fconst(t, f(m.fv(a))), c[0])
    if g in TWO: f = safe(TWO[g]); return each(m, ty, lambda m, t, a, b: m.fconst(t, f(m.fv(a), m.fv(b))), *c)
    if g in (37, 39, 79): return each(m, ty, fmin, *c)
    if g in (40, 42, 80): return each(m, ty, fmax, *c)
    if g in (43, 45, 81):
        x, lo, hi = c
        if None not in c: return each(m, ty, fmin, each(m, ty, fmax, x, lo), hi)
        if x is not None and lo is not None and each(m, ty, fmax, x, lo) == lo: return lo
        if x is not None and hi is not None and each(m, ty, fmin, x, hi) == hi: return hi
        return None
    if g == 46:
        if None in c: return None
        return each(m, ty, lambda m, t, a, b, w: m.fconst(t, r32(r32(m.fv(a) * r32(1.0 - m.fv(w))) + r32(m.fv(b) * m.fv(w)))), *c)
    return None

def clamp_compare(m, i, op, ty, c):
    if c[0] is None and c[1] is None: return None
    d = m.defs[i.a[1 if c[0] is not None else 0]]
    if m.types[d.ty][0] != 22 or d.op != 1043: return None
    lo, hi = (m.fv(x) if x in m.K else None for x in d.a[1:3]); k = m.fv(c[0] if c[0] is not None else c[1]); r = None
    if op in (184, 185, 190, 191):
        is_less = op in (184, 185)
        if c[0] is not None:
            if lo is not None and k < lo: r = is_less
            if hi is not None and k >= hi: r = not is_less
        else:
            if hi is not None and hi < k: r = is_less
            if lo is not None and lo >= k: r = not is_less
    elif op in (186, 187, 188, 189):
        is_le = op in (188, 189)
        if c[0] is not None:
            if lo is not None and k <= lo: r = is_le
            if hi is not None and k > hi: r = not is_le
        else:
            if hi is not None and hi <= k: r = is_le
            if lo is not None and lo > k: r = not is_le
    return None if r is None else m.konst(ty, "b", int(r))


def valid(v): return math.isfinite(v) and (v == 0 or abs(v) >= 1.17549435e-38)
def perform(m, op, a, b):
    """Two constants made one, or None where the answer would be no plain number."""
    ty = m.K[a][0]; e = m.elem(ty)
    def one(m, t, x, y):
        if m.types[e][0] == 22:
            if op == DIV and m.haszero(y): return None
            v = r32(m.fv(x) / m.fv(y)) if op == DIV else r32(arith(op, m.fv(x), m.fv(y))); return m.fconst(e, v) if valid(v) else None
        return m.konst(e, "s", intop(op, [m.iv(x), m.iv(y)]))
    return each(m, ty, one, a, b)
def negated(m, k):
    ty, kind, v = m.K[k]
    if m.isvec(ty):
        if kind == "n": return k
        return m.konst(ty, "c", tuple(negated(m, x) for x in v))
    return m.konst(ty, "s", bits_of(m.fv(k) * -1.0) if m.types[ty][0] == 22 else -m.iv(k) & 0xffffffff)
def reciprocal(m, k):
    ty, kind, v = m.K[k]
    if kind == "n" or m.iszero(k): return None
    if m.isvec(ty):
        out = [reciprocal(m, x) for x in v]; return None if None in out else m.konst(ty, "c", tuple(out))
    if m.fv(k) == 0: return None
    r = r32(1.0 / m.fv(k)); return m.fconst(ty, r) if valid(r) else None
def kind_of(m, k):
    if k is None: return None
    ty, kind, v = m.K[k]
    if kind == "n": return 0
    if kind == "c": q = {kind_of(m, x) for x in v}; return q.pop() if len(q) == 1 else None
    x = m.fv(k); return 0 if x == 0 else 1 if x == 1 else None
def put(i, op, a, l=()): i.op, i.a, i.l = op, list(a), tuple(l); return True
def ks(m, i): return [x if x in m.K else None for x in i.a]
def parts(m, i, c):
    """The constant operand of an instruction, the other's instruction, and whether the constant stands first."""
    k = c[0] if c[0] is not None else c[1]
    return (k, m.defs[i.a[1 if c[0] is not None else 0]], c[0] is not None) if k is not None else (None, None, None)

def merge_select(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op != SELECT: return False
    q = ks(m, d)
    if q[1] is None or q[2] is None: return False
    out = []
    for x in (1, 2):
        n = m.made(i.op, i.ty, [i.a[0], d.a[x]] if first else [d.a[x], i.a[1]], before=i)
        if fold(m, n):
            m.analyze(n)
            while n.op == COPY: n = m.defs[n.a[0]]
        out.append(n.id)
    return put(i, SELECT, [d.a[0], *out])
def redundant_add(m, i, c):
    a, b = kind_of(m, c[0]), kind_of(m, c[1])
    return (a == 0 or b == 0) and put(i, COPY, [i.a[1 if a == 0 else 0]])
def redundant_sub(m, i, c):
    if kind_of(m, c[0]) == 0: return put(i, NEG, [i.a[1]])
    return kind_of(m, c[1]) == 0 and put(i, COPY, [i.a[0]])
def redundant_mul(m, i, c):
    a, b = kind_of(m, c[0]), kind_of(m, c[1])
    if a == 0 or b == 0: return put(i, COPY, [i.a[0 if a == 0 else 1]])
    return (a == 1 or b == 1) and put(i, COPY, [i.a[1 if a == 1 else 0]])
def redundant_div(m, i, c): return (kind_of(m, c[0]) == 0 or kind_of(m, c[1]) == 1) and put(i, COPY, [i.a[0]])
def add_negate(m, i, c):
    x, y = m.defs[i.a[0]], m.defs[i.a[1]]; to = SUB if i.op == ADD else ISUB
    if x.op in (NEG, INEG): return put(i, to, [i.a[1], x.a[0]])
    return y.op in (NEG, INEG) and put(i, to, [i.a[0], y.a[0]])
def sub_negate(m, i, c):
    x, y = m.defs[i.a[0]], m.defs[i.a[1]]
    if y.op in (NEG, INEG): return put(i, ADD if i.op == SUB else IADD, [i.a[0], y.a[0]])
    return c[1] is not None and x.op in (NEG, INEG) and put(i, i.op, [negated(m, c[1]), x.a[0]])
def other(m, d):
    q = ks(m, d); k = q[0] if q[0] is not None else q[1]
    return (k, d.a[1] if q[0] is not None else d.a[0], q[0] is not None) if k is not None else (None, None, None)
def add_add(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op not in (ADD, IADD): return False
    k2, x, _ = other(m, d)
    if k2 is None: return False
    r = perform(m, i.op, k, k2); return r is not None and put(i, i.op, [x, r])
def add_sub(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op not in (SUB, ISUB): return False
    k2, x, front = other(m, d)
    if k2 is None: return False
    r = perform(m, i.op if front else d.op, k, k2)
    if r is None: return False
    return put(i, d.op, [r, x]) if front else put(i, i.op, [x, r])
def sub_add(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op not in (ADD, IADD): return False
    k2, x, _ = other(m, d)
    if k2 is None: return False
    r = perform(m, i.op, *((k, k2) if first else (k2, k)))
    if r is None: return False
    return put(i, i.op, [r, x]) if first else put(i, d.op, [x, r])
def sub_sub(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op not in (SUB, ISUB): return False
    k2, x, front = other(m, d)
    if k2 is None: return False
    plus = ADD if i.op == SUB else IADD
    if not front: r = perform(m, plus, k, k2)
    elif not first: r = perform(m, i.op, k2, k)
    else: r = perform(m, i.op, k, k2)
    if r is None: return False
    op = plus if first and front else i.op
    return put(i, op, [r, x] if first != front else [x, r])
def generic_add_sub(m, i, c):
    for x, y in ((0, 1), (1, 0)):
        d = m.defs[i.a[y]]
        if d.op in (SUB, ISUB) and d.a[1] == i.a[x]: put(i, COPY, [d.a[0]]); m.analyze(i); return True
    return False
def nested_add_sub(m, i, c):
    if c[0] is not None or c[1] is not None: return False
    plus, minus = (ADD, SUB) if m.isfloat(i.ty) else (IADD, ISUB); x, y = m.defs[i.a[0]], m.defs[i.a[1]]
    if x.op not in (plus, minus) or y.op not in (plus, minus): return False
    kx, vx, fx = other(m, x); ky, vy, fy = other(m, y)
    if kx is None or ky is None: return False
    ncx, ncy = not fx and x.op == minus, not fy and y.op == minus; nvx, nvy = fx and x.op == minus, fy and y.op == minus
    if i.op == minus: ncy, nvy = not ncy, not nvy
    if ncx: kx = negated(m, kx)
    if ncy: ky = negated(m, ky)
    r = perform(m, plus, kx, ky)
    if r is None: return False
    if not nvx and not nvy: n, op = m.made(plus, i.ty, [vx, vy], before=i), plus
    elif nvx and not nvy: n, op = m.made(minus, i.ty, [vy, vx], before=i), plus
    elif not nvx: n, op = m.made(minus, i.ty, [vx, vy], before=i), plus
    else: n, op = m.made(plus, i.ty, [vx, vy], before=i), minus
    return put(i, op, [r, n.id])
def factor(m, i, c):
    x, y = m.defs[i.a[0]], m.defs[i.a[1]]
    if x.op not in (MUL, IMUL) or y.op not in (MUL, IMUL) or m.uses(x.id) > 1 or m.uses(y.id) > 1: return False
    for p in (0, 1):
        for q in (0, 1):
            if x.a[p] == y.a[q]:
                n = m.made(i.op, i.ty, [x.a[1 - p], y.a[1 - q]], before=i); put(i, MUL if i.op in (ADD, SUB) else IMUL, [x.a[p], n.id]); m.analyze(i); return True
    return False
def reciprocal_div(m, i, c):
    if c[1] is None or m.K[c[1]][1] == "n": return False
    r = reciprocal(m, c[1]); return r is not None and put(i, MUL, [i.a[0], r])
def div_div(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or m.haszero(k) or d.op != DIV: return False
    k2, x, front = other(m, d)
    if k2 is None or m.haszero(k2): return False
    op = MUL if not front else DIV; r = perform(m, op, *((k, k2) if first else (k2, k)))
    if r is None: return False
    to = MUL if first and front else DIV
    return put(i, to, [x, r] if not first and not front else [r, x])
def div_mul(m, i, c):
    d = m.defs[i.a[0]]
    if d.op == MUL:
        for p in (0, 1):
            if d.a[p] == i.a[1]: return put(i, COPY, [d.a[1 - p]])
    k, d, first = parts(m, i, c)
    if k is None or m.haszero(k) or d.op != MUL: return False
    k2, x, _ = other(m, d)
    if k2 is None: return False
    r = perform(m, DIV, *((k, k2) if first else (k2, k)))
    if r is None: return False
    return put(i, DIV, [r, x]) if first else put(i, MUL, [x, r])
def div_negate(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op != NEG: return False
    n = negated(m, k); return put(i, DIV, [n, d.a[0]] if first else [d.a[0], n])
def double_negative(m, i, c):
    x, y = m.defs[i.a[0]], m.defs[i.a[1]]
    return x.op in (NEG, INEG) and y.op in (NEG, INEG) and put(i, i.op, [x.a[0], y.a[0]])
def nested_mul_div(m, i, c):
    if c[0] is not None or c[1] is not None: return False
    x, y = m.defs[i.a[0]], m.defs[i.a[1]]
    if x.op not in (MUL, DIV) or y.op not in (MUL, DIV): return False
    kx, vx, fx = other(m, x); ky, vy, fy = other(m, y)
    if kx is None or ky is None: return False
    rcx, rcy = not fx and x.op == DIV, not fy and y.op == DIV; rvx, rvy = fx and x.op == DIV, fy and y.op == DIV
    if i.op == DIV: rcy, rvy = not rcy, not rvy
    if rcx: kx = reciprocal(m, kx)
    if kx is None: return False
    if rcy: ky = reciprocal(m, ky)
    if ky is None: return False
    r = perform(m, MUL, kx, ky)
    if r is None: return False
    if not rvx and not rvy: n, op = m.made(MUL, i.ty, [vx, vy], before=i), MUL
    elif rvx and not rvy: n, op = m.made(DIV, i.ty, [vy, vx], before=i), MUL
    elif not rvx: n, op = m.made(DIV, i.ty, [vx, vy], before=i), MUL
    else: n, op = m.made(MUL, i.ty, [vx, vy], before=i), DIV
    return put(i, op, [r, n.id])
def mul_mul(m, i, c):
    k, d, first = parts(m, i, c)
    if k is None or d.op != i.op: return False
    k2, x, _ = other(m, d)
    if k2 is None: return False
    r = perform(m, i.op, k, k2); return r is not None and put(i, i.op, [x, r])
def mul_div(m, i, c):
    for p in (0, 1):
        d = m.defs[i.a[p]]
        if d.op == DIV and d.a[1] == i.a[1 - p]: return put(i, COPY, [d.a[0]])
    k, d, first = parts(m, i, c)
    if k is None or d.op != DIV: return False
    k2, x, front = other(m, d)
    if k2 is None or m.haszero(k2): return False
    r = perform(m, MUL if front else DIV, k, k2)
    if r is None: return False
    return put(i, DIV, [r, x]) if front else put(i, MUL, [x, r])
def mul_negate(m, i, c):
    k, d, first = parts(m, i, c)
    return k is not None and d.op in (NEG, INEG) and put(i, i.op, [d.a[0], negated(m, k)])
def negate_negate(m, i, c): d = m.defs[i.a[0]]; return d.op == i.op and put(i, COPY, [d.a[0]])
def negate_mul_div(m, i, c):
    d = m.defs[i.a[0]]
    if d.op not in (MUL, DIV, IMUL, SDIV): return False
    k, x, front = other(m, d)
    if k is None: return False
    n = negated(m, k)
    if d.op in (DIV, SDIV): return put(i, d.op, [n, x] if front else [x, n])
    return put(i, d.op, [x, n])
def negate_add_sub(m, i, c):
    d = m.defs[i.a[0]]
    if d.op not in (ADD, SUB, IADD, ISUB): return False
    k, x, front = other(m, d)
    if k is None: return False
    to = SUB if m.isfloat(i.ty) else ISUB
    if d.op in (ADD, IADD): return put(i, to, [negated(m, k), x])
    return put(i, to, [x, k] if front else [k, x])
def rhs0(m, i, c): return c[1] is not None and m.iszero(c[1]) and put(i, COPY, [i.a[0]])
def lhs0(m, i, c): return c[0] is not None and m.iszero(c[0]) and put(i, COPY, [i.a[1]])
def lhs0to0(m, i, c): return c[0] is not None and m.iszero(c[0]) and put(i, COPY, [i.a[0]])
def times_one(m, i, c):
    for p in (0, 1):
        if c[p] is not None and m.K[c[p]][1] == "s" and m.iv(c[p]) == 1: return put(i, COPY, [i.a[1 - p]])
    return False
def allone(m, k): ty, kind, v = m.K[k]; return all(allone(m, x) for x in v) if kind == "c" else kind != "n" and v == 1
def sdiv_one(m, i, c): return c[1] is not None and allone(m, c[1]) and put(i, COPY, [i.a[0]])
def smod_one(m, i, c): return c[1] is not None and allone(m, c[1]) and put(i, COPY, [m.konst(i.ty, "n", None)])
def extracts_construct(m, i, c):
    first = m.defs[i.a[0]] if i.a else None
    for n, x in enumerate(i.a):
        d = m.defs[x]
        if d.op != EXTRACT or len(d.l) != len(first.l) or d.l[:-1] != first.l[:-1] or d.l[-1] != n or d.a[0] != first.a[0]: return False
    ty = m.tyof(first.a[0])
    for x in first.l[:-1]: t = m.types[ty]; ty = t[1 + x] if t[0] == 30 else t[1]
    if ty != i.ty: return False
    return put(i, COPY, [first.a[0]]) if len(first.l) == 1 else put(i, EXTRACT, [first.a[0]], first.l[:-1])
def insert_extract(m, i, c):
    d = m.defs[i.a[0]]
    if d.op != INSERT: return False
    n = 0
    while n < len(i.l) and n < len(d.l) and i.l[n] == d.l[n]: n += 1
    if n == len(i.l) == len(d.l): return put(i, COPY, [d.a[0]])
    if n == len(i.l): return False
    if n == len(d.l): return put(i, EXTRACT, [d.a[0]], i.l[n:])
    return put(i, EXTRACT, [d.a[1]], i.l)
def construct_extract(m, i, c):
    d = m.defs[i.a[0]]
    if d.op != CONSTRUCT or not i.l: return False
    at = i.l[0]
    if not m.isvec(d.ty): x, l = d.a[at], ()
    else:
        for x in d.a:
            n = m.width(m.tyof(x))
            if at < n: break
            at -= n
        l = (at,) if m.isvec(m.tyof(x)) else ()
    l += i.l[1:]; return put(i, EXTRACT if l else COPY, [x], l)
def shuffle_extract(m, i, c):
    d = m.defs[i.a[0]]
    if d.op != SHUFFLE: return False
    n, at = m.width(m.tyof(d.a[0])), d.l[i.l[0]]
    if at == 0xffffffff: return put(i, UNDEF, [])
    return put(i, EXTRACT, [d.a[0 if at < n else 1]], (at if at < n else at - n,))
def mix_extract(m, i, c):
    d = m.defs[i.a[0]]
    if d.op != 1046: return False
    t = I(EXTRACT, i.ty, 0, [d.a[2]], i.l); fold(m, t)
    if t.op != COPY or t.a[0] not in m.K: return False
    v = m.fv(t.a[0])
    return v in (0.0, 1.0) and put(i, EXTRACT, [d.a[0 if v == 0 else 1]], i.l)
def load_extract(m, i, c):
    d = m.defs[i.a[0]]
    if d.op != LOAD or m.types[d.ty][0] not in (30, 28): return False
    p = m.types[m.tyof(d.a[0])]
    if p[1] in (7, 6): return False
    u = next(t for t, v in m.types.items() if v[:3] == (21, 32, 0)); ch = m.made(CHAIN, m.type_id(32, p[1], i.ty), [d.a[0], *(m.konst(u, "s", x) for x in i.l)], before=d)
    return put(i, COPY, [m.made(LOAD, i.ty, [ch.id], before=d).id])
def inserts_construct(m, i, c):
    if not i.l: return False
    got, d = {}, i
    while d.op == INSERT:
        if len(d.l) > len(i.l) and d.l[len(i.l) - 1] not in got: return False
        if len(d.l) == len(i.l) and d.l[:-1] == i.l[:-1]: got.setdefault(d.l[-1], d.a[0])
        d = m.defs[d.a[1]]
    ty = i.ty
    for x in i.l[:-1]: t = m.types[ty]; ty = t[1 + x] if t[0] == 30 else t[1]
    t = m.types[ty]; n = len(t) - 1 if t[0] == 30 else m.iv(t[2]) if t[0] == 28 else t[2]
    if len(got) != n or max(got) >= n: return False
    k = m.made(CONSTRUCT, ty, [got[x] for x in sorted(got)], before=i)
    return put(i, COPY, [k.id]) if len(i.l) == 1 else put(i, INSERT, [k.id, i.a[1]], i.l[:-1])
def dot_extract(m, i, c):
    for p in (0, 1):
        if c[p] is None: continue
        v = [m.fv(x) for x in m.comps(c[p])]
        one = [n for n, x in enumerate(v) if x == 1]
        if len(one) == 1 and all(x in (0, 1) for x in v): return put(i, EXTRACT, [i.a[1 - p]], one)
    return False
def shuffle_shuffle(m, i, c):
    d, n0, front = m.defs[i.a[0]], m.width(m.tyof(i.a[0])), True
    if d.op != SHUFFLE: d, front = m.defs[i.a[1]], False
    if d.op != SHUFFLE: return False
    n1, feeder, out = m.width(m.tyof(d.a[0])), None, []
    for x in i.l:
        if x != 0xffffffff and front == (x < n0):
            if x >= n0: x -= n0
            x = d.l[x]
            if x < n1:
                if feeder not in (None, d.a[0]): return False
                feeder = d.a[0]
            elif x != 0xffffffff:
                if feeder not in (None, d.a[1]): return False
                feeder = d.a[1]; x -= n1
            if not front and x != 0xffffffff: x += n0
        out.append(x)
    if feeder is None: feeder = m.konst(d.ty, "n", None)
    if front:
        gap = n0 - m.width(m.tyof(feeder))
        out = [y - gap if x >= n0 and x != 0xffffffff else y for x, y in zip(i.l, out)]
        return put(i, SHUFFLE, [feeder, i.a[1]], out)
    return put(i, SHUFFLE, [i.a[0], feeder], out)
def redundant_mix(m, i, c): k = kind_of(m, c[2]); return k in (0, 1) and put(i, COPY, [i.a[k]])
def redundant_mod(m, i, c): return kind_of(m, c[0]) == 0 and put(i, COPY, [i.a[0]])
def redundant_phi(m, i, c): q = {x for x in i.a if x != i.id}; return len(q) == 1 and put(i, COPY, [q.pop()])
def redundant_select(m, i, c):
    if i.a[1] == i.a[2]: return put(i, COPY, [i.a[1]])
    if c[0] is None: return False
    ty, kind, v = m.K[c[0]]
    if not m.isvec(ty): return put(i, COPY, [i.a[1 if kind != "n" and v else 2]])
    if kind == "n": return put(i, COPY, [i.a[2]])
    n = len(v); return put(i, SHUFFLE, [i.a[1], i.a[2]], [k if m.iv(x) else k + n for k, x in enumerate(v)])
def boolkind(m, k):
    if k is None: return None
    ty, kind, v = m.K[k]
    if kind == "c": q = {boolkind(m, x) for x in v}; return q.pop() if len(q) == 1 else None
    return False if kind == "n" else bool(v)
def boolean_select(m, i, c):
    if c[1] is None or c[2] is None or i.ty != m.tyof(i.a[0]): return False
    a, b = boolkind(m, c[1]), boolkind(m, c[2])
    if a is True and b is False: return put(i, COPY, [i.a[0]])
    return a is False and b is True and put(i, 168, [i.a[0]])
def and_true(m, i, c): k = parts(m, i, c); return boolkind(m, k[0]) is True and put(i, COPY, [k[1].id])
def or_false(m, i, c): k = parts(m, i, c); return boolkind(m, k[0]) is False and put(i, COPY, [k[1].id])
def not_not(m, i, c): d = m.defs[i.a[0]]; return d.op == 168 and put(i, COPY, [d.a[0]])
TURNED = {170: 171, 171: 170, 180: 183, 182: 181, 181: 182, 183: 180, 164: 165, 165: 164, 172: 178, 178: 172, 173: 179, 179: 173, 174: 176, 176: 174, 175: 177, 177: 175, 184: 191, 190: 185, 185: 190, 191: 184, 186: 189, 188: 187, 187: 188, 189: 186}
def not_compare(m, i, c): d = m.defs[i.a[0]]; return m.uses(d.id) <= 1 and d.op in TURNED and put(i, TURNED[d.op], d.a)
def equal_bool(m, i, c):
    k = parts(m, i, c); v = boolkind(m, k[0])
    if v is None: return False
    return put(i, COPY if v == (i.op == 164) else 168, [k[1].id])

RULES = {
    ADD: [merge_select, redundant_add, add_negate, add_add, add_sub, generic_add_sub, nested_add_sub, factor],
    SUB: [merge_select, redundant_sub, sub_negate, sub_add, sub_sub, nested_add_sub, factor],
    MUL: [merge_select, redundant_mul, mul_mul, mul_div, mul_negate, double_negative, nested_mul_div],
    DIV: [merge_select, redundant_div, reciprocal_div, div_div, div_mul, div_negate, double_negative, nested_mul_div],
    IADD: [rhs0, lhs0, merge_select, add_negate, add_add, add_sub, generic_add_sub, nested_add_sub, factor],
    ISUB: [rhs0, merge_select, sub_negate, sub_add, sub_sub, nested_add_sub, factor],
    IMUL: [merge_select, times_one, mul_mul, mul_negate, double_negative],
    SDIV: [lhs0to0, merge_select, sdiv_one, double_negative], 134: [lhs0to0, merge_select, sdiv_one], 139: [lhs0to0, smod_one], 137: [lhs0to0, smod_one],
    VTS: [merge_select, double_negative], NEG: [negate_negate, negate_add_sub, negate_mul_div], INEG: [negate_negate, negate_mul_div, negate_add_sub],
    CONSTRUCT: [extracts_construct], EXTRACT: [insert_extract, construct_extract, shuffle_extract, mix_extract, load_extract], INSERT: [inserts_construct],
    DOT: [dot_extract], 141: [redundant_mod], PHI: [redundant_phi], SELECT: [redundant_select, boolean_select], 167: [merge_select, and_true], 166: [merge_select, or_false],
    168: [not_not, not_compare], 164: [merge_select, equal_bool], 165: [merge_select, equal_bool], SHUFFLE: [shuffle_shuffle], 1046: [redundant_mix],
    **{op: [merge_select] for op in range(170, 192)}, **{op: [merge_select] for op in (197, 198, 199)},
}
FIRED = {}
def fold(m, i):
    changed = False
    while i.op != COPY:
        k = constant(m, i)
        if k is not None: put(i, COPY, [k]); changed = True; continue
        c = ks(m, i)
        for rule in RULES.get(i.op, ()):
            if rule(m, i, c): FIRED[rule.__name__] = FIRED.get(rule.__name__, 0) + 1; break
        else: return changed
        changed = True
    return changed
