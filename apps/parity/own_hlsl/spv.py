"""Runs a finished SPIR-V module on made-up inputs, number for number in 32 bits, so that two modules can be held against each other by what they
give and not by how they are written. An independent check: nothing here comes from same.py or steps.py."""
import struct, math, ctypes, hashlib, random
def f32(x):
    try: return ctypes.c_float(x).value
    except OverflowError: return math.inf if x > 0 else -math.inf
def bits(x): return struct.unpack("<I", struct.pack("<f", x))[0]
def unbits(b): return struct.unpack("<f", struct.pack("<I", b & 0xffffffff))[0]
class Undef:
    def __repr__(s): return "undef"
U = Undef()
class Kill(Exception): pass
class Hang(Exception): pass
M32 = 0xffffffff
def sg(x): return x - (1 << 32) if x >> 31 else x
def h01(*k):
    d = hashlib.blake2b(repr(k).encode(), digest_size=16).digest(); return [f32((v & 0xffffff) / 0x1000000) for v in struct.unpack("<4I", d)]
def fdiv(a, b):
    if b == 0:
        if a != a or a == 0: return math.nan
        return math.copysign(math.inf, a) * math.copysign(1, b)
    return a / b
def frem(a, b):
    try: return math.fmod(a, b)
    except ValueError: return math.nan
def safe(f):
    def g(*a):
        try: return f(*a)
        except (ValueError, ZeroDivisionError): return math.nan
        except OverflowError: return math.inf
    return g
def rnd_even(x):
    if x != x or math.isinf(x): return x
    return math.copysign(float(round(x)), x)
def fl(f): return lambda x: x if x != x or math.isinf(x) else math.copysign(float(f(x)), x) if f(x) == 0 else float(f(x))
def lt(a, b): return a < b
def fmin(a, b): return b if a != a else a if b != b else (b if b < a else a)
def fmax(a, b): return b if a != a else a if b != b else (b if a < b else a)
def fclamp(x, a, b): return fmin(fmax(x, a), b)
def smooth(a, b, x):
    t = f32(fdiv(f32(x - a), f32(b - a))); t = fclamp(t, 0.0, 1.0); return f32(f32(t * t) * f32(3 - f32(2 * t)))
def power(x, y):
    try: r = math.pow(x, y)
    except ValueError: return math.nan if x < 0 else math.inf
    except OverflowError: return math.inf
    return r
G1 = {1: rnd_even, 2: rnd_even, 3: fl(math.trunc), 4: abs, 6: lambda x: math.copysign(1.0, x) if x else x, 8: fl(math.floor), 9: fl(math.ceil), 10: lambda x: x - math.floor(x) if math.isfinite(x) else math.nan,
      13: safe(math.sin), 14: safe(math.cos), 15: safe(math.tan), 16: safe(math.asin), 17: safe(math.acos), 18: safe(math.atan), 27: safe(math.exp), 28: lambda x: -math.inf if x == 0 else safe(math.log)(x), 29: safe(lambda x: 2.0 ** x), 30: lambda x: -math.inf if x == 0 else safe(math.log2)(x), 31: safe(math.sqrt), 32: lambda x: math.inf if x == 0 else safe(lambda q: 1 / math.sqrt(q))(x)}
class Mod:
    def __init__(s, data):
        w = struct.unpack(f"<{len(data)//4}I", data); s.t = {}; s.k = {}; s.deco = {}; s.mdeco = {}; s.vars = {}; s.blocks = {}; s.names = {}; at = 5; s.first = None; cur = None; s.fn = 0
        while at < len(w):
            op, n = w[at] & 0xffff, w[at] >> 16; a = w[at+1:at+n]; at += n
            if op == 5: s.names[a[0]] = b"".join(x.to_bytes(4, "little") for x in a[1:]).split(b"\0")[0].decode()
            elif op == 71: s.deco.setdefault(a[0], {})[a[1]] = a[2] if len(a) > 2 else True
            elif op == 72: s.mdeco.setdefault((a[0], a[1]), {})[a[2]] = a[3] if len(a) > 3 else True
            elif 19 <= op <= 33: s.t[a[0]] = (op, *a[1:])
            elif op in (41, 42): s.k[a[1]] = op == 41
            elif op == 43: t = s.t[a[0]]; s.k[a[1]] = unbits(a[2]) if t[0] == 22 else a[2]
            elif op == 44: s.k[a[1]] = tuple(s.k[x] for x in a[2:])
            elif op == 46: s.k[a[1]] = s.zero(a[0])
            elif op == 1 and cur is None: s.k[a[1]] = s.undef(a[0])
            elif op == 59 and cur is None: s.vars[a[1]] = (a[0], a[2], a[3] if len(a) > 3 else None)
            elif op == 54: s.fn += 1; assert s.fn == 1, "several functions"
            elif op == 56: cur = None
            elif op == 248: cur = s.blocks[a[0]] = []; s.first = s.first or a[0]
            elif cur is not None: cur.append((op, a))
    def zero(s, ty):
        t = s.t[ty]
        if t[0] == 22: return 0.0
        if t[0] == 21: return 0
        if t[0] == 20: return False
        return tuple(s.zero(x) for x in s.parts(ty))
    def undef(s, ty):
        t = s.t[ty]
        return U if t[0] in (20, 21, 22, 25, 26, 27) else tuple(s.undef(x) for x in s.parts(ty))
    def parts(s, ty):
        t = s.t[ty]
        if t[0] in (23, 24): return [t[1]] * t[2]
        if t[0] == 28: return [t[1]] * s.k[t[2]]
        if t[0] == 30: return list(t[1:])
        raise KeyError(t)
    def outside(s, ty, off, get, stride=16, major=None):
        """A value among the constants, by where its bytes lie."""
        t = s.t[ty]
        if t[0] in (20, 21, 22): return get(off, t[0], t[2] if t[0] == 21 else 0)
        if t[0] == 23: return tuple(s.outside(t[1], off + 4 * k, get) for k in range(t[2]))
        if t[0] == 24:
            rows = s.t[t[1]][2]; e = s.t[t[1]][1]
            return tuple(tuple(s.outside(e, off + (k * stride + 4 * r if major != 4 else r * stride + 4 * k), get) for r in range(rows)) for k in range(t[2]))
        if t[0] == 28: return tuple(s.outside(t[1], off + k * s.deco[ty][6], get, stride, major) for k in range(s.k[t[2]]))
        if t[0] == 30:
            out = []
            for k, x in enumerate(t[1:]): d = s.mdeco.get((ty, k), {}); out.append(s.outside(x, off + d[35], get, d.get(7, 16), 4 if 4 in d else 5))
            return tuple(out)
        raise KeyError(t)
def vec(f, *a):
    if any(isinstance(x, tuple) for x in a):
        n = max(len(x) for x in a if isinstance(x, tuple)); return tuple(vec(f, *(x[k] if isinstance(x, tuple) else x for x in a)) for k in range(n))
    if any(x is U for x in a): return U
    return f(*a)
def dot(a, b):
    if any(x is U for x in a + b): return U
    s = 0.0
    for x, y in zip(a, b): s = f32(s + f32(x * y))
    return s
def put(v, path, new):
    if not path: return new
    k = path[0]
    if k is U or not 0 <= k < len(v): return v
    return v[:k] + (put(v[k], path[1:], new),) + v[k+1:]
def get(v, path):
    for k in path:
        if v is U or k is U or not 0 <= k < len(v): return U
        v = v[k]
    return v
def f2i(x, lo, hi): return U if x != x or not lo - 1 < x < hi else int(x) & M32
F2 = {129: lambda a, b: f32(a + b), 131: lambda a, b: f32(a - b), 133: lambda a, b: f32(a * b), 136: lambda a, b: f32(fdiv(a, b)), 140: lambda a, b: f32(frem(a, b)), 141: lambda a, b: f32(a - b * math.floor(fdiv(a, b))) if b else math.nan,
      128: lambda a, b: a + b & M32, 130: lambda a, b: a - b & M32, 132: lambda a, b: a * b & M32, 134: lambda a, b: a // b if b else U, 137: lambda a, b: a % b if b else U,
      135: lambda a, b: U if not b else int(abs(sg(a)) // abs(sg(b))) * (1 if (sg(a) < 0) == (sg(b) < 0) else -1) & M32, 138: lambda a, b: U if not b else (abs(sg(a)) % abs(sg(b))) * (-1 if sg(a) < 0 else 1) & M32,
      164: lambda a, b: a == b, 165: lambda a, b: a != b, 166: lambda a, b: a or b, 167: lambda a, b: a and b,
      170: lambda a, b: a == b, 171: lambda a, b: a != b, 172: lambda a, b: a > b, 173: lambda a, b: sg(a) > sg(b), 174: lambda a, b: a >= b, 175: lambda a, b: sg(a) >= sg(b), 176: lambda a, b: a < b, 177: lambda a, b: sg(a) < sg(b), 178: lambda a, b: a <= b, 179: lambda a, b: sg(a) <= sg(b),
      194: lambda a, b: a >> b if b < 32 else U, 195: lambda a, b: sg(a) >> b & M32 if b < 32 else U, 196: lambda a, b: a << b & M32 if b < 32 else U, 197: lambda a, b: a | b, 198: lambda a, b: a ^ b, 199: lambda a, b: a & b}
for o, f in ((180, lambda a, b: a == b), (182, lambda a, b: a != b), (184, lt), (186, lambda a, b: a > b), (188, lambda a, b: a <= b), (190, lambda a, b: a >= b)):
    F2[o] = lambda a, b, f=f: a == a and b == b and f(a, b); F2[o + 1] = lambda a, b, f=f: a != a or b != b or f(a, b)
def ext(g, a):
    if g in G1: return vec(lambda x: f32(G1[g](x)), a[0])
    if g == 5: return vec(lambda x: abs(sg(x)) & M32, a[0])
    if g == 7: return vec(lambda x: (sg(x) > 0) - (sg(x) < 0) & M32, a[0])
    if g == 25: return vec(lambda y, x: f32(math.atan2(y, x)), *a)
    if g == 26: return vec(lambda x, y: f32(power(x, y)), *a)
    if g in (37, 79): return vec(fmin, *a)
    if g in (40, 80): return vec(fmax, *a)
    if g == 38: return vec(min, *a)
    if g == 39: return vec(lambda x, y: x if sg(x) < sg(y) else y, *a)
    if g == 41: return vec(max, *a)
    if g == 42: return vec(lambda x, y: x if sg(x) > sg(y) else y, *a)
    if g in (43, 81): return vec(fclamp, *a)
    if g == 44: return vec(lambda x, l, h: min(max(x, l), h), *a)
    if g == 45: return vec(lambda x, l, h: min(max(sg(x), sg(l)), sg(h)) & M32, *a)
    if g == 46: return vec(lambda x, y, k: f32(f32(x * f32(1 - k)) + f32(y * k)), *a)
    if g == 48: return vec(lambda e, x: 0.0 if x < e else 1.0, *a)
    if g == 49: return vec(smooth, *a)
    if g in (66, 67, 68, 69, 71):
        v = a[0]
        if g == 67: v = vec(lambda x, y: f32(x - y), a[0], a[1])
        if g == 68:
            x, y = a; m = lambda i, j: vec(lambda p, q, r, t: f32(f32(p * q) - f32(r * t)), x[i], y[j], x[j], y[i]); return (m(1, 2), m(2, 0), m(0, 1))
        if g == 71: k = dot(a[1], a[0]); return vec(lambda i, n, k: f32(i - f32(f32(2 * k) * n)), a[0], a[1], k)
        if not isinstance(v, tuple): v = (v,)
        d = dot(v, v); l = U if d is U else f32(math.sqrt(d)) if d == d and d >= 0 else math.nan
        return vec(lambda x, l: f32(fdiv(x, l)), a[0], l) if g == 69 else l
    raise KeyError(f"ext {g}")
def run(m, seed, most=60000):
    """What the module gives for the inputs of a seed: by location the numbers, or that the pixel is thrown away."""
    ways = random.Random(seed); mode = seed % 4
    def number(*k):
        r = random.Random(repr((seed, *k)))
        if mode == 0: return f32(r.uniform(0, 1))
        if mode == 1: return f32(r.choice((0.0, 1.0, -1.0, 0.5, 2.0, 0.25, 3.0)))
        return f32(r.gauss(0, 3)) if mode == 2 else f32(math.ldexp(r.uniform(-1, 1), r.randint(-6, 12)))
    def outer(b):
        def one(off, kind, signed): return number(b, off) if kind == 22 else random.Random(repr((seed, "w", b, off))).randint(0, 4)
        return one
    mem = {}; v = dict(m.k); ptr = {}
    for id, (pt, storage, init) in m.vars.items():
        ty = m.t[pt][2]; d = m.deco.get(id, {})
        if storage == 2: mem[id] = m.outside(ty, 0, outer((d[34], d[33])))
        elif storage == 1:
            key = ("b", d[11]) if 11 in d else ("l", d[30]); t = m.t[ty]; one = lambda k: number(*key, k) if m.t[t[1] if t[0] == 23 else ty][0] == 22 else random.Random(repr((seed, key, k))).randint(0, 4)
            mem[id] = tuple(one(k) for k in range(t[2])) if t[0] == 23 else one(0)
        elif storage == 0: mem[id] = ("res", d.get(34), d.get(33))
        else: mem[id] = v[init] if init else m.undef(ty)
        ptr[id] = (id, ())
    at = m.first; prev = None; steps = 0
    def load(p):
        b = mem[p[0]]; return b if isinstance(b, tuple) and b and b[0] == "res" else get(b, p[1])
    while True:
        phis = {}
        for op, a in m.blocks[at]:
            steps += 1
            if steps > most: raise Hang()
            if op == 245: phis[a[1]] = next((v[a[k]] for k in range(2, len(a), 2) if a[k + 1] == prev), U); continue
            if phis: v.update(phis); phis = {}
            if op in (246, 247, 8, 317): continue
            if op == 249: nxt = a[0]; break
            if op == 250:
                if v[a[0]] is U: raise Hang("a way by nothing")
                nxt = a[1] if v[a[0]] else a[2]; break
            if op == 251:
                nxt = a[1]
                for k in range(2, len(a), 2):
                    if a[k] == v[a[0]]: nxt = a[k + 1]
                break
            if op == 252: raise Kill()
            if op == 253:
                out = {}
                for id, (pt, storage, _) in m.vars.items():
                    if storage == 3: d = m.deco.get(id, {}); out[("b", d[11]) if 11 in d else ("l", d[30])] = mem[id]
                return out
            if op == 59: ptr[a[1]] = (a[1], ()); mem.setdefault(a[1], None); mem[a[1]] = v[a[3]] if len(a) > 3 else m.undef(m.t[a[0]][2]); continue
            if op == 61: v[a[1]] = load(ptr[a[2]]); continue
            if op == 62: p = ptr[a[0]]; mem[p[0]] = put(mem[p[0]], p[1], v[a[1]]); continue
            if op in (65, 66): p = ptr[a[2]]; ptr[a[1]] = (p[0], p[1] + tuple(v[x] for x in a[3:])); continue
            id = a[1]; q = a[2:]
            if op == 1: v[id] = m.undef(a[0])
            elif op == 83: v[id] = v[q[0]]
            elif op == 80:
                if m.t[a[0]][0] == 23:
                    o = []
                    for x in q: o += list(v[x]) if isinstance(v[x], tuple) else [v[x]]
                    v[id] = tuple(o)
                else: v[id] = tuple(v[x] for x in q)
            elif op == 81: v[id] = get(v[q[0]], q[1:])
            elif op == 82: v[id] = put(v[q[1]], q[2:], v[q[0]])
            elif op == 79: s = v[q[0]] + v[q[1]]; v[id] = tuple(U if k == M32 else s[k] for k in q[2:])
            elif op == 77: v[id] = get(v[q[0]], (v[q[1]],))
            elif op == 78: v[id] = put(v[q[0]], (v[q[2]],), v[q[1]])
            elif op == 86: v[id] = ("si", v[q[0]], v[q[1]])
            elif op in (87, 88):
                c = v[q[1]]; more = tuple(v[x] for x in q[3:]); k = q[2] if len(q) > 2 else 0
                v[id] = (U,) * 4 if any(x is U for x in c + more) else tuple(h01(v[q[0]], tuple(bits(x) for x in c), k, tuple(bits(x) for x in more), op))
            elif op == 12: v[id] = ext(q[1], [v[x] for x in q[2:]])
            elif op == 109: v[id] = vec(lambda x: f2i(x, 0, 2**32), v[q[0]])
            elif op == 110: v[id] = vec(lambda x: f2i(x, -2**31, 2**31), v[q[0]])
            elif op == 111: v[id] = vec(lambda x: f32(float(sg(x))), v[q[0]])
            elif op == 112: v[id] = vec(lambda x: f32(float(x)), v[q[0]])
            elif op == 124: v[id] = vec(lambda x: x, v[q[0]])
            elif op == 126: v[id] = vec(lambda x: -x & M32, v[q[0]])
            elif op == 127: v[id] = vec(lambda x: -x, v[q[0]])
            elif op == 200: v[id] = vec(lambda x: x ^ M32, v[q[0]])
            elif op == 168: v[id] = vec(lambda x: not x, v[q[0]])
            elif op == 142 or op == 143: v[id] = vec(lambda x, y: f32(x * y), v[q[0]], v[q[1]])
            elif op == 144: x, y = v[q[0]], v[q[1]]; v[id] = tuple(dot(x, c) for c in y)
            elif op == 145: x, y = v[q[0]], v[q[1]]; v[id] = tuple(dot(tuple(c[r] for c in x), y) for r in range(len(x[0])))
            elif op == 146: x, y = v[q[0]], v[q[1]]; v[id] = tuple(tuple(dot(tuple(c[r] for c in x), col) for r in range(len(x[0]))) for col in y)
            elif op == 148: v[id] = dot(v[q[0]], v[q[1]])
            elif op == 154: x = v[q[0]]; v[id] = U if U in x and True not in x else any(k is True for k in x)
            elif op == 155: x = v[q[0]]; v[id] = U if U in x and False not in x else all(k is True for k in x)
            elif op == 169:
                c = v[q[0]]; x, y = v[q[1]], v[q[2]]
                v[id] = tuple(U if c[k] is U else x[k] if c[k] else y[k] for k in range(len(c))) if isinstance(c, tuple) else m.undef(a[0]) if c is U else x if c else y
            elif 207 <= op <= 209 or 210 <= op <= 215: v[id] = vec(lambda x: f32(h01("slope", op, bits(x))[0] - 0.5), v[q[0]])
            elif op in F2: v[id] = vec(F2[op], v[q[0]], v[q[1]])
            else: raise KeyError(op)
        prev, at = at, nxt
def flat(x):
    if isinstance(x, tuple): return [q for y in x for q in flat(y)]
    return [x]
def say(x): return "undef" if x is U else f"{x:.9g}" if isinstance(x, float) else str(x)
def outcome(m, seed):
    try: return run(m, seed)
    except Kill: return "thrown away"
    except Hang as e: return "hang " + str(e)
def held(a, b, seeds):
    """Two modules: '' when they give the same, else where not. a: ours, b: DXC's. What DXC itself leaves undefined is no difference."""
    a, b = Mod(a), Mod(b); soft = ""
    for seed in seeds:
        x, y = outcome(a, seed), outcome(b, seed)
        if isinstance(x, str) or isinstance(y, str):
            if x != y: return f"seed {seed}: ours {x if isinstance(x, str) else 'colour'}, DXC {y if isinstance(y, str) else 'colour'}"
            continue
        if x.keys() != y.keys(): return f"other outputs {sorted(x)} {sorted(y)}"
        for k in y:
            p, q = flat(x[k]), flat(y[k])
            if len(p) != len(q): return "another width"
            for i, (r, t) in enumerate(zip(p, q)):
                if t is U: soft = soft or ("" if r is U else "~DXC undefined"); continue
                if r is U: return f"seed {seed} {k}[{i}]: ours undefined, DXC {say(t)}"
                if isinstance(t, float) and (r != r and t != t or bits(r) == bits(t)): continue
                if r == t and not isinstance(t, float): continue
                if r == t == 0: soft = soft or "~sign of nothing"; continue
                return f"seed {seed} {k}[{i}]: ours {say(r)}, DXC {say(t)}"
    return soft
