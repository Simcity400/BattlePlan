"""Runs two forms of a compiled stage side by side on the same made-up inputs, in 32-bit floats, and compares every output: its
bits, and the expression that made it. The operands keep their order, also those of sums and products, because a card may answer
another number for another order. Constants are named by where they lie in memory, so layouts count and numbers of values don't.
What both work out has to come in the same order too, because a driver joins a product with a sum by it: the arithmetic on floats.
Comparisons of whole numbers don't count there: the text leaves out the right side of `||` where ours works it out, and no bit hangs on it.
Both also have to count a loop's rounds alike, in the forms whose text the Rust app doesn't write by hand.
The side of a picture is the same number with a sign and without one. A written number plus nothing is that number, and so is the
least or the largest of written numbers: no driver can round there. In a text that the Rust app writes by hand a sum of written numbers
counts as worked out as well, because every card has to give the nearest float for a sum.
A step of texels counts by its bits, written down or worked out; beside the place of a texel read it is added to the place, as a card does it.
A buffer of plain words holds what a vertex brings, floats most of the time.

    python walk.py OURS THEIRS PIXELS [PART PARTS]

OURS holds ID.FORM.STAGE.spv and ID.FORM.places from `parity_x4 wgsl`, THEIRS the same names from the Rust side: what the wgpu
crate's own translator would hand the driver. A pass of which Rust refuses one stage is left out."""
import collections, hashlib, math, os, random, struct, sys
from pathlib import Path
import numpy as np

np.seterr(all="ignore")
F = np.float32
OPS = {204: "reverse", 205: "count", 126: "ineg", 127: "neg", 128: "iadd", 129: "add", 130: "isub", 131: "sub", 132: "imul", 133: "mul", 134: "udiv", 135: "sdiv", 136: "div", 137: "umod", 138: "srem", 139: "smod", 140: "rem", 141: "mod",
       166: "or", 167: "and", 168: "not", 164: "leq", 165: "lne", 170: "ieq", 171: "ine", 172: "ugt", 173: "sgt", 174: "uge", 175: "sge", 176: "ult", 177: "slt", 178: "ule", 179: "sle", 180: "eq", 182: "ne", 184: "lt", 186: "gt", 188: "le", 190: "ge",
       194: "ushr", 195: "sshr", 196: "shl", 197: "bor", 198: "bxor", 199: "band", 200: "bnot"}
GLSL = {11: "radians", 12: "degrees", 16: "asin", 17: "acos", 19: "sinh", 20: "cosh", 21: "tanh", 53: "ldexp", 73: "lsb", 74: "smsb", 75: "umsb", 2: "round", 3: "trunc", 4: "abs", 5: "iabs", 6: "sign", 8: "floor", 9: "ceil", 10: "fract", 13: "sin", 14: "cos", 15: "tan", 18: "atan", 25: "atan2", 26: "pow", 27: "exp", 28: "log", 29: "exp2", 30: "log2", 31: "sqrt", 32: "isqrt", 37: "min", 38: "umin", 39: "smin", 40: "max", 41: "umax", 42: "smax", 43: "clamp", 44: "uclamp", 45: "sclamp", 46: "mix", 48: "step", 49: "smoothstep", 79: "min", 80: "max", 81: "clamp"}


def real(f):
    def g(*a):
        try: return F(f(*map(float, a)))
        except OverflowError: return F(math.inf)
        except (ValueError, ZeroDivisionError): return F(math.nan)
    return g


def signed(x): x = int(x) & 0xffffffff; return x - 2**32 if x >> 31 else x
def bits(x): return int(x) & 0xffffffff
def least(a, b): return b if a != a else a if b != b else min(a, b)
def most(a, b): return b if a != a else a if b != b else max(a, b)


CALC = {"radians": lambda a: a * F(0.017453292), "degrees": lambda a: a * F(57.29578), "asin": real(math.asin), "acos": real(math.acos), "sinh": real(math.sinh), "cosh": real(math.cosh), "tanh": real(math.tanh),
        "ldexp": lambda a, b: F(math.ldexp(float(a), int(b))), "lsb": lambda a: (bits(a) & -bits(a)).bit_length() - 1, "smsb": lambda a: (bits(a) if a >= 0 else bits(~a)).bit_length() - 1, "umsb": lambda a: bits(a).bit_length() - 1,
        "count": lambda a: bin(bits(a)).count("1"), "reverse": lambda a: signed(int(format(bits(a), "032b")[::-1], 2)),
        "add": lambda a, b: a + b, "sub": lambda a, b: a - b, "mul": lambda a, b: a * b, "div": lambda a, b: a / b, "neg": lambda a: -a, "rem": real(math.fmod), "mod": lambda a, b: a - b * np.floor(a / b),
        "iadd": lambda a, b: signed(a + b), "isub": lambda a, b: signed(a - b), "imul": lambda a, b: signed(a * b), "ineg": lambda a: signed(-a), "sdiv": lambda a, b: signed(abs(a) // abs(b) * (1 if (a < 0) == (b < 0) else -1)) if b else 0,
        "srem": lambda a, b: signed(int(math.fmod(a, b))) if b else 0, "smod": lambda a, b: a % b if b else 0, "umod": lambda a, b: signed(bits(a) % bits(b)) if b else 0, "udiv": lambda a, b: signed(bits(a) // bits(b)) if b else 0,
        "or": lambda a, b: a or b, "and": lambda a, b: a and b, "not": lambda a: not a, "leq": lambda a, b: a == b, "lne": lambda a, b: a != b, "ieq": lambda a, b: bits(a) == bits(b), "ine": lambda a, b: bits(a) != bits(b),
        "slt": lambda a, b: a < b, "sle": lambda a, b: a <= b, "sgt": lambda a, b: a > b, "sge": lambda a, b: a >= b, "ult": lambda a, b: bits(a) < bits(b), "ule": lambda a, b: bits(a) <= bits(b), "ugt": lambda a, b: bits(a) > bits(b), "uge": lambda a, b: bits(a) >= bits(b),
        "ushr": lambda a, b: signed(bits(a) >> (b & 31)), "sshr": lambda a, b: signed(signed(a) >> (b & 31)), "shl": lambda a, b: signed(a << (b & 31)), "bor": lambda a, b: signed(a | b), "bxor": lambda a, b: signed(a ^ b), "band": lambda a, b: signed(a & b), "bnot": lambda a: signed(~a),
        "eq": lambda a, b: bool(a == b), "ne": lambda a, b: bool(a != b and a == a and b == b), "lt": lambda a, b: bool(a < b), "gt": lambda a, b: bool(a > b), "le": lambda a, b: bool(a <= b), "ge": lambda a, b: bool(a >= b),
        "round": real(lambda x: float(round(x))), "trunc": np.trunc, "abs": abs, "iabs": abs, "sign": np.sign, "floor": np.floor, "ceil": np.ceil, "fract": lambda a: a - np.floor(a), "sin": real(math.sin), "cos": real(math.cos), "tan": real(math.tan), "atan": real(math.atan), "atan2": real(math.atan2),
        "pow": real(math.pow), "exp": real(math.exp), "log": real(math.log), "exp2": real(lambda x: 2.0 ** x), "log2": real(math.log2), "sqrt": np.sqrt, "isqrt": lambda a: F(1) / np.sqrt(a), "min": least, "max": most, "umin": lambda a, b: signed(min(bits(a), bits(b))), "smin": min, "umax": lambda a, b: signed(max(bits(a), bits(b))), "smax": max,
        "clamp": lambda x, a, b: least(most(x, a), b), "sclamp": lambda x, a, b: min(max(x, a), b), "uclamp": lambda x, a, b: signed(min(max(bits(x), bits(a)), bits(b))), "mix": lambda a, b, t: a * (F(1) - t) + b * t, "step": lambda e, x: F(1) if x >= e else F(0),
        "smoothstep": lambda a, b, x: (lambda t: t * t * (F(3) - F(2) * t))(least(most((x - a) / (b - a), F(0)), F(1)))}
WHOLE = {name for name in CALC if name[0] in "iu" and name != "isqrt" or name in ("slt", "sle", "sgt", "sge", "shl", "bor", "bxor", "band", "bnot", "sshr", "sdiv", "srem", "smod", "and", "or", "not", "leq", "lne")}
# The Rust app asks another way round whether a picture is magnified, and holds texels inside a picture in another order.
QUESTIONS = {"lt", "gt", "le", "ge", "slt", "sgt", "sle", "sge", "smin", "smax", "sclamp"}
nodes, texts, work, turns = {}, [], [], []
by_hand = [False]


def node(*key):
    if key not in nodes: nodes[key] = len(texts); texts.append(key)
    return nodes[key]


def const(v): return (v, node("c", struct.pack("<f", v).hex() if isinstance(v, np.floating) else repr(v)))


def apply(name, *a):
    if name in ("add", "min", "max") and all(texts[x[1]][0] == "c" and str(x[0]) != "-0.0" for x in a):
        if name != "add" or by_hand[0]: return const(CALC[name](a[0][0], a[1][0]))
        if a[0][0] == 0 or a[1][0] == 0: return a[0] if a[1][0] == 0 else a[1]
    if name == "iadd":
        for one, other in (a, a[::-1]):
            if texts[one[1]][0] == "c" and one[0] == 0: return other
    v = CALC[name](*(x[0] for x in a))
    if isinstance(v, (float, np.float64)): v = F(v)
    if isinstance(v, np.bool_): v = bool(v)
    n = node(name, *(x[1] for x in a)); work.append(n)
    return (v, n)


def whole(name, args, results):
    n = node(name, *(tuple(x[1] for x in a) for a in args)); work.append(n)
    return [(F(r), node("part", n, i)) for i, r in enumerate(results)] if isinstance(results, list) else (F(results), n)


def dot(a, b):
    s = a[0][0] * b[0][0]
    for x, y in zip(a[1:], b[1:]): s = s + x[0] * y[0]
    return s


class Module:
    def __init__(self, data, places=None):
        w = struct.unpack(f"<{len(data) // 4}I", data)
        self.types, self.consts, self.vars, self.deco, self.member, self.functions = {}, {}, {}, collections.defaultdict(dict), collections.defaultdict(dict), {}
        at, f, block, self.places = 5, None, None, places
        while at < len(w):
            op, n = w[at] & 0xffff, w[at] >> 16; a = w[at + 1:at + n]; at += n
            if op == 15: self.entry = a[1]
            elif op == 71: self.deco[a[0]][a[1]] = a[2] if len(a) > 2 else True
            elif op == 72: self.member[a[0], a[1]][a[2]] = a[3] if len(a) > 3 else True
            elif 19 <= op <= 33: self.types[a[0]] = (op, *a[1:])
            elif op in (41, 42): self.consts[a[1]] = const(op == 41)
            elif op == 43: self.consts[a[1]] = const(F(struct.unpack("<f", struct.pack("<I", a[2]))[0])) if self.types[a[0]][0] == 22 else const(signed(a[2]))
            elif op == 44: self.consts[a[1]] = [self.consts[x] for x in a[2:]]
            elif op == 46 or op == 1 and f is None: self.consts[a[1]] = self.zero(a[0])
            elif op == 59 and f is None: self.vars[a[1]] = (a[0], a[2], a[3] if len(a) > 3 else None)
            elif op == 54: f = self.functions[a[1]] = {"params": [], "blocks": {}, "first": None}
            elif op == 55: f["params"].append(a[1])
            elif op == 56: f = None
            elif f is not None:
                if op == 248: block = f["blocks"][a[0]] = []; f["first"] = f["first"] or a[0]
                elif op not in (8, 317): block.append((op, a))

    def zero(self, t):
        k = self.types[t]
        if k[0] == 22: return const(F(0))
        if k[0] == 21: return const(0)
        if k[0] == 20: return const(False)
        n = k[2] if k[0] in (23, 24) else self.consts[k[2]][0] if k[0] == 28 else 0
        if n: return [self.zero(k[1]) for _ in range(n)]
        return [self.zero(x) for x in k[1:]] if k[0] == 30 else None

    def binding(self, v):
        s, b = self.deco[v].get(34), self.deco[v].get(33)
        return s, self.places[s][b] if self.places and s is not None else b

    def lies(self, t, path):
        """Where a part of a block lies, and its type. A matrix lies by rows or by columns, as its member says."""
        at, by_rows, stride = 0, False, 16
        for n, i in enumerate(path):
            k = self.types[t]
            if k[0] == 30:
                m = self.member[t, i]; at += m.get(35, 0); by_rows, stride, t = 4 in m, m.get(7, 16), k[i + 1]
            elif k[0] in (28, 29): at += i * self.deco[t].get(6, 0); t = k[1]
            elif k[0] == 24:
                if n + 1 < len(path):
                    r = path[n + 1]; return at + (r * stride + i * 4 if by_rows else i * stride + r * 4), self.types[k[1]][1]
                return (at, by_rows, stride, i), k[1]
            else: at += i * 4; t = k[1]
        return (at, by_rows, stride, None) if self.types[t][0] == 24 else at, t

    def given(self, v, t, path, rnd):
        """What lies in a block we made up: a number is named by its bytes."""
        at, ty = self.lies(t, path); k = self.types[ty]
        if k[0] in (22, 21):
            name = "s%sb%s@%d" % (*self.binding(v), at); x = rnd(name)
            if k[0] == 22: return (F(x), node("in", name))
            return (signed(struct.unpack("<I", struct.pack("<f", x))[0]) if name.startswith("s0b29") else int(abs(x)) % 60, node("in", name))
        n = k[2] if k[0] in (23, 24) else self.consts[k[2]][0] if k[0] == 28 else len(k) - 1 if k[0] == 30 else 0
        return [self.given(v, t, (*path, i), rnd) for i in range(n)]

    def input(self, t, name, rnd):
        k = self.types[t]
        if k[0] == 22: return (F(rnd(name)), node("in", name))
        if k[0] == 21: return (int(abs(rnd(name))) % 7, node("in", name))
        if k[0] == 20: return (rnd(name) > 0.5, node("in", name))
        return [self.input(k[1], f"{name}.{i}", rnd) for i in range(k[2])]


def copy(v): return [copy(x) for x in v] if isinstance(v, list) else v
def each(f, *x): return [f(*v) for v in zip(*x)] if isinstance(x[0], list) else f(*x)
def flat(x): return [z for y in x for z in flat(y)] if isinstance(x, list) else [x]


class Killed(Exception): pass


def run(m, rnd):
    memory, out = {}, {}
    for v, (pt, storage, init) in m.vars.items():
        t = m.types[pt][2]; d = m.deco[v]
        if storage == 0: memory[v] = ("object", "s%sb%s" % m.binding(v))
        elif storage in (2, 12): memory[v] = ("block", v, t)
        elif storage == 1: memory[v] = m.input(t, f"i{d.get(30, 'b' + str(d.get(11)))}", rnd)
        else:
            memory[v] = copy(m.consts[init]) if init else m.zero(t)
            if storage == 3: out[f"o{d.get(30, 'b' + str(d.get(11)))}"] = v
    steps = [0]

    def read(place):
        var, path = place; v = memory[var]
        if isinstance(v, tuple) and v[0] == "block": return m.given(v[1], v[2], path, rnd)
        for i in path: v = v[i]
        return copy(v)

    def call(fid, args):
        f = m.functions[fid]; e = dict(m.consts); e.update({v: (v, ()) for v in m.vars}); e.update(zip(f["params"], args))
        now, before = f["first"], None
        while True:
            e.update({a[1]: next(e[a[i]] for i in range(2, len(a), 2) if a[i + 1] == before) for op, a in f["blocks"][now] if op == 245})
            for op, a in f["blocks"][now]:
                steps[0] += 1
                if steps[0] > 1500000: raise RuntimeError("no end")
                if op in (245, 246, 247, 0): continue
                if op == 249: before, now = now, a[0]; break
                if op == 250:
                    if texts[e[a[0]][1]][0] == "all": turns.append((e[a[0]][1], e[a[0]][0]))
                    before, now = now, a[1] if e[a[0]][0] else a[2]; break
                if op == 251:
                    to = next((a[i + 1] for i in range(2, len(a), 2) if a[i] == bits(e[a[0]][0])), a[1])
                    before, now = now, to; break
                if op == 252: raise Killed
                if op == 253: return None
                if op == 254: return e[a[0]]
                if op == 255: raise RuntimeError("unreachable")
                if op == 59: memory[id(e), a[1]] = copy(e[a[3]]) if len(a) > 3 else m.zero(m.types[a[0]][2]); e[a[1]] = ((id(e), a[1]), ()); keep.append(e); continue
                if op == 62:
                    var, path = e[a[0]]; value = copy(e[a[1]])
                    if not path: memory[var] = value
                    else:
                        x = memory[var]
                        for i in path[:-1]: x = x[i]
                        x[path[-1]] = value
                    continue
                if op == 57: e[a[1]] = call(a[2], [e[x] for x in a[3:]]); continue
                e[a[1]] = value_of(op, a, e)

    def value_of(op, a, e):
        x = [e.get(i) for i in a[2:]]
        if op == 1: return m.zero(a[0])
        if op == 61: return read(x[0])
        if op in (65, 66): return (x[0][0], (*x[0][1], *(bits(i[0]) for i in x[1:])))
        if op == 79: both = x[0] + x[1]; return [both[i if i != 0xffffffff else 0] for i in a[4:]]
        if op == 80:
            if m.types[a[0]][0] != 23: return list(x)
            return [z for v in x for z in (v if isinstance(v, list) else [v])]
        if op == 77: return x[0][bits(x[1][0])]
        if op == 81:
            v = x[0]
            for i in a[3:]: v = v[i]
            return v
        if op == 82:
            v = copy(x[1]); y = v
            for i in a[4:-1]: y = y[i]
            y[a[-1]] = x[0]; return v
        if op == 83: return x[0]
        if op == 84: return [list(r) for r in zip(*x[0])]
        if op == 86: return ("sampled", x[0][1], x[1][1])
        if op == 100: return ("object", x[0][1])
        if op in (87, 88, 96):
            how = a[5:] if op == 96 else a[4:]; more = [flat(e[i]) for i in how[1:]] + ([[x[2]]] if op == 96 else [])
            seed = sum(float(c[0]) * (1.7 + 0.31 * i) for i, c in enumerate(x[1])); shift = sum(map(ord, x[0][1])) * 0.37
            kinds = (how[0] & ~24 | (8 if how[0] & 24 else 0)) if how else 0
            what = node("picture", x[0][1], x[0][2], op, kinds)
            return whole("sample", [[(0, what)], x[1], *more], [0.5 + 0.49 * math.sin(seed * (i + 1) + shift + i) if math.isfinite(seed) else 0.0 for i in range(4)])
        if op == 95:
            # Of the mask the bits for a level and for what moves the place, written down or worked out; their values follow in this order.
            how = a[4:]; kinds = (how[0] & ~24 | (8 if how[0] & 24 else 0)) if how else 2
            more = [flat(e[i]) for i in how[1:]] if how else [[const(0)]]; level = more[0] if kinds & 2 else [const(0)]
            place = x[1]
            if kinds & 8:
                step = more.pop(1 if kinds & 2 else 0); kinds &= ~8
                place = [apply("iadd", p, s) for p, s in zip(place, step)] + place[len(step):]
            seed = sum(c[0] * (1.7 + 0.31 * i) for i, c in enumerate(place))
            return whole("texel", [[(0, node("picture", x[0][1], kinds))], place, *more], [0.5 + 0.49 * math.sin(seed * (i + 1) + level[0][0] + i) for i in range(4)])
        if op in (103, 104):
            n = m.types[a[0]][2] if m.types[a[0]][0] == 23 else 1; level = flat(x[1]) if op == 103 else [const(0)]
            v = [(64 >> min(max(level[0][0], 0), 6) or 1, node("size", x[0][1], level[0][1], i)) for i in range(n)]; return v if n > 1 else v[0]
        if op == 106: return (7, node("levels", x[0][1]))
        if op in (109, 110): return each(lambda v: (signed(int(v[0])) if math.isfinite(v[0]) else 0, node("tou" if op == 109 else "tos", v[1])), x[0])
        if op in (111, 112): return each(lambda v: (F(v[0] if op == 111 else bits(v[0])), node("sto" if op == 111 or texts[v[1]][0] == "size" else "uto", v[1])) if texts[v[1]][0] != "c" else const(F(v[0])), x[0])
        if op == 124:
            to = m.types[a[0]]; to = m.types[to[1]] if to[0] == 23 else to
            def turn(v):
                if isinstance(v[0], np.floating): return v if to[0] == 22 else (signed(struct.unpack("<I", struct.pack("<f", v[0]))[0]), node("bits", v[1]))
                return v if to[0] == 21 else (F(struct.unpack("<f", struct.pack("<I", bits(v[0])))[0]), node("float", v[1]))
            return each(turn, x[0])
        if op in OPS: return arith(OPS[op], *x)
        if op == 142: return [apply("mul", v, x[1]) for v in x[0]]
        if op == 143: return [[apply("mul", v, x[1]) for v in c] for c in x[0]]
        if op == 144: return [whole("dot", [x[0], c], dot(x[0], c)) for c in x[1]]
        if op == 145: return [whole("dot", [r, x[1]], dot(r, x[1])) for r in ([c[k] for c in x[0]] for k in range(len(x[0][0])))]
        if op == 146: return [[whole("dot", [[c[r] for c in x[0]], col], dot([c[r] for c in x[0]], col)) for r in range(len(x[0][0]))] for col in x[1]]
        if op == 148: return whole("dot", x, dot(*x))
        if op == 156: return each(lambda v: (bool(v[0] != v[0]), node("isnan", v[1])), x[0])
        if op == 157: return each(lambda v: (bool(np.isinf(v[0])), node("isinf", v[1])), x[0])
        if op in (154, 155): v = (any if op == 154 else all)(c[0] for c in x[0]); return (v, node("any" if op == 154 else "all", *(c[1] for c in x[0])))
        if op == 169:
            many = isinstance(x[1], list); c = x[0] if isinstance(x[0], list) or not many else [x[0]] * len(x[1])
            return each(lambda c, p, q: p if c[0] else q, c, x[1], x[2])
        if op in (207, 208, 209, 210, 211, 212, 213, 214, 215): return each(lambda v: (F(v[0] * F(0.001)), node("slope", op, v[1])), x[0])
        if op == 12:
            g, x = a[3], [e[i] for i in a[4:]]
            if g == 66: return whole("length", [flat(x[0])], np.sqrt(dot(flat(x[0]), flat(x[0]))))
            if g == 69: n = np.sqrt(dot(x[0], x[0])); return whole("normalize", x, [v[0] / n for v in x[0]])
            if g == 68: p, q = [[v[0] for v in y] for y in x]; return whole("cross", x, [p[1] * q[2] - q[1] * p[2], p[2] * q[0] - q[2] * p[0], p[0] * q[1] - q[0] * p[1]])
            if g == 67: d = [apply("sub", p, q) for p, q in zip(*x)]; return whole("length", [d], np.sqrt(dot(d, d)))
            if g == 70: return [whole("faceforward", x, v[0]) for v in x[0]]
            if g == 72: return whole("refract", [x[0], x[1], [x[2]]], [v[0] for v in x[0]])
            if g == 33: return whole("determinant", x[0], F(1))
            if g == 71: d = F(2) * dot(x[1], x[0]); return whole("reflect", x, [i[0] - d * n[0] for i, n in zip(*x)])
            return arith(GLSL[g], *x)
        raise KeyError(op)

    keep = []
    try: call(m.entry, [])
    except Killed: return {"killed": (True, node("killed"))}
    found = {}
    for name, v in out.items():
        for i, x in enumerate(flat(memory[v])): found[f"{name}.{i}"] = x
    return found


def arith(name, *x): return each(lambda *v: apply(name, *v), *x)


def say(n, depth=4):
    k = texts[n]
    if k[0] == "c": return f"{struct.unpack('<f', bytes.fromhex(k[1]))[0]:.9g}" if len(k[1]) == 8 and all(c in "0123456789abcdef" for c in k[1]) else k[1]
    if k[0] == "in": return k[1]
    if depth == 0: return "#"
    if k[0] == "part": return f"{say(k[1], depth)}.{k[2]}"
    if k[0] in ("picture", "size", "levels"): return str(k)
    return f"{k[0]}(" + ", ".join("[" + " ".join(say(y, depth - 1) for y in x) + "]" if isinstance(x, tuple) else say(x, depth - 1) for x in k[1:]) + ")"


def inside(key):
    """The expressions an expression is made of."""
    kind = key[0]
    if kind in ("c", "in", "picture", "levels", "killed"): return []
    if kind in ("part", "size", "slope"): return [key[1] if kind == "part" else key[2]]
    return [y for x in key[1:] for y in (x if isinstance(x, tuple) else (x,))]


def differing(a, b):
    """The innermost place where two expressions part."""
    while True:
        p, q = texts[a], texts[b]
        inner = [(x, y) for x, y in zip(inside(p), inside(q)) if x != y]
        if p[0] != q[0] or len(p) != len(q) or not inner: return a, b
        a, b = inner[0]


def main():
    ours, theirs, pixels = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3])
    part, parts = (int(sys.argv[4]), int(sys.argv[5])) if len(sys.argv) > 5 else (0, 1)
    done, tally, shown, lost = {}, collections.Counter(), collections.Counter(), 0
    # The forms by hand come last: most of them hold the words of a plain one, which are looked at once and then with every question.
    names = sorted((p.name for p in theirs.glob("*.spv")), key=lambda name: (".manual" in name, name))
    for name in names:
        if int(hashlib.sha256(name.split(".")[0].encode()).hexdigest(), 16) % parts != part: continue
        identity, form, stage, _ = name.split(".")
        if not all((theirs / f"{identity}.{form}.{one}.spv").exists() for one in ("vs", "ps")):
            continue
        own = ours / name
        if not own.exists(): lost += 1; print("missing", name); continue
        a, b = own.read_bytes(), (theirs / name).read_bytes()
        places = [[int(x) for x in group.split()] for group in (ours / f"{identity}.{form}.places").read_text().split("|")]
        key = hashlib.sha256(a + b"|" + b + repr(places).encode()).digest()
        if key in done: tally["again"] += 1; continue
        done[key] = True; tally["stages"] += 1; tally["form " + form] += 1
        by_hand[0] = form.startswith("manual")
        p, q = Module(a, places), Module(b)
        for pixel in range(pixels):
            nodes.clear(); texts.clear()
            for m, data, own_places in ((p, a, places), (q, b, None)): m.__init__(data, own_places)
            made = {}
            def rnd(path):
                if path not in made: r = random.Random(f"{path}/{pixel}"); made[path] = r.choice([r.uniform(0, 1), r.uniform(0, 1), r.uniform(-1, 1), r.uniform(0, 60), 0.0 if r.random() < .3 else r.uniform(0, 2000)])
                return made[path]
            try:
                work.clear(); turns.clear(); x = run(p, rnd); order, rounds = work[:], turns[:]; work.clear(); turns.clear(); y = run(q, rnd)
            except RuntimeError as why: tally["stopped: " + str(why)] += 1; print("not compared", name, pixel, why); continue
            except (KeyError, TypeError) as why: tally["DIFFERENT unknown"] += 1; shown[repr(why)] += 1; shown[repr(why)] < 3 and print("unknown", name, repr(why)); break
            if x.keys() != y.keys(): tally["DIFFERENT outputs"] += 1; print("outputs", name, sorted(set(x) ^ set(y))[:6]); break
            tally["rounds"] += len(rounds)
            if rounds != turns and not form.startswith("manual"):
                tally["DIFFERENT rounds"] += 1
                if shown["rounds"] < 6: shown["rounds"] += 1; print("rounds", name, len(rounds), "of ours,", len(turns), "of theirs", [say(n, 3) for n, _ in rounds[:2]], [say(n, 3) for n, _ in turns[:2]])
            both, theirs_order = {n for n in set(order) & set(work) if texts[n][0] not in WHOLE}, work[:]
            # The Rust app writes some steps of a filter by hand twice.
            if by_hand[0]: order, theirs_order = ([n for n in dict.fromkeys(one) if texts[n][0] not in QUESTIONS] for one in (order, work))
            order, theirs_order = ([n for n in one if n in both] for one in (order, theirs_order))
            if order != theirs_order:
                tally["DIFFERENT order of work"] += 1
                at = next((i for i, (u, v) in enumerate(zip(order, theirs_order)) if u != v), 0)
                if shown["order " + identity] < 1 and len([k for k in shown if str(k).startswith("order ")]) < 12: shown["order " + identity] += 1; print("order", name, at, len(order), "ours", say(order[at], 2)[:200], "| theirs", say(theirs_order[at], 2)[:200])
            wrong = [k for k in x if x[k][1] != y[k][1] or not (x[k][0] == y[k][0] or x[k][0] != x[k][0] and y[k][0] != y[k][0])]
            tally["outputs"] += len(x)
            if wrong:
                tally["DIFFERENT"] += 1
                for k in reversed(wrong): u, v = differing(x[k][1], y[k][1]); kind = (texts[u][0], texts[v][0]); tally[f"{kind[0]} for {kind[1]}"] += 1
                if shown[kind] < 4: shown[kind] += 1; print(name, k, "ours", say(u)[:300], "| theirs", say(v)[:300], "|", x[k][0], y[k][0])
                break
    print("parts of the comparison", part, "of", parts, dict(tally), "missing", lost)
    sys.exit(1 if lost or any(k.startswith("DIFFERENT") for k in tally) or not tally["stages"] else 0)


main()
