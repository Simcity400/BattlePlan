"""Whether two forms of a stage work out the same: both are walked side by side from the first block, and what they store, where they turn and
what they throw away must be the same expression, part for part, in the same order of operands. `python3 same.py stages.pickle [WORD ..]`"""
import collections, multiprocessing as M, pickle, sys, traceback
from steps import *

def single(data):
    m = Mod(data); m.blocks = m.funcs[m.entry]["blocks"]; m.before = {}; m.renumber(); return m

class Pair:
    def __init__(s, a, b): s.m = (a, b); s.met = {}; s.sure = {}; s.vars = {}; s.why = None; s.deep = 0; a.flow(); b.flow()
    def part(s, w, id, path):
        """A value and the place in it, followed through what only puts parts together."""
        m = s.m[w]; path = tuple(path)
        while True:
            if id in m.K:
                ty, kind, v = m.K[id]
                if kind == "n": return ("k", 0)
                if kind == "c" and path: id, path = v[path[0]], path[1:]; continue
                return ("k", v if kind != "c" else None)
            d = m.defs[id]
            if d.op == UNDEF: return ("u",)
            if d.op == EXTRACT: id, path = d.a[0], d.l + path
            elif d.op == CONSTRUCT and path:
                if m.types[d.ty][0] == 23:
                    at = path[0]
                    for x in d.a:
                        n = m.width(m.tyof(x))
                        if at < n: break
                        at -= n
                    id, path = x, ((at,) if m.isvec(m.tyof(x)) else ()) + path[1:]
                else: id, path = d.a[path[0]], path[1:]
            elif d.op == INSERT and path:
                n = len(d.l)
                if path[:n] == d.l: id, path = d.a[0], path[n:]
                elif d.l[:len(path)] == path: return (d, path)
                else: id = d.a[1]
            elif d.op == SHUFFLE and path:
                x, n = d.l[path[0]], m.width(m.tyof(d.a[0]))
                if x == 0xffffffff: return ("u",)
                id, path = (d.a[0], (x,)) if x < n else (d.a[1], (x - n,))
            elif d.op == COPY: id = d.a[0]
            else: return (d, path)
    def parts(s, w, ty):
        m = s.m[w]; t = m.types[ty]
        if t[0] == 23: return [(k,) for k in range(t[2])]
        if t[0] == 24: return [(k,) + q for k in range(t[2]) for q in s.parts(w, t[1])]
        if t[0] == 28: return [(k,) + q for k in range(m.iv(t[2])) for q in s.parts(w, t[1])]
        if t[0] == 30: return [(k,) + q for k, x in enumerate(t[1:]) for q in s.parts(w, x)]
        return [()]
    def whole(s, x, y):
        a, b = s.m; p, q = s.parts(0, a.tyof(x)), s.parts(1, b.tyof(y))
        return p == q and all(s.same(x, r, y, r) for r in p) or s.no("shape", x, y) if p != q else all(s.same(x, r, y, r) for r in p)
    def no(s, what, x=None, y=None):
        if s.why is None: s.why = f"{what}: {s.say(0, x)}  |  {s.say(1, y)}"
        return False
    def say(s, w, x, deep=4):
        if x is None: return ""
        if isinstance(x, tuple):
            if x[0] in ("k", "u"): return f"{x[0]}{x[1:]}" if x[0] == "u" or not x[1] or x[1] < 1 << 20 else f"{f_of(x[1]):.9g}"
            return s.say(w, x[0].id, deep) + "." + ".".join(map(str, x[1]))
        m = s.m[w]
        if x in m.K:
            ty, kind, v = m.K[x]; return "null" if kind == "n" else "(" + " ".join(s.say(w, q) for q in v) + ")" if kind == "c" else f"{f_of(v):.9g}" if m.types[ty][0] == 22 else str(v)
        d = m.defs[x]
        if d.op == VAR: return "&" + m.names.get(x, "?")
        if deep == 0: return "#"
        return {129: "add", 131: "sub", 133: "mul", 136: "div", 127: "neg", 142: "scale", 148: "dot", 245: "phi", 169: "select", 81: "part", 80: "make", 79: "mix", 61: "load", 65: "at"}.get(d.op, f"op{d.op}") + "(" + ", ".join([s.say(w, q, deep - 1) for q in d.a]) + ")" + (str(list(d.l)) if d.l and d.op != 245 else "")
    def same(s, x, p, y, q):
        u, v = s.part(0, x, p), s.part(1, y, q)
        if u[0] == "u" or v[0] == "u": return True if u[0] == v[0] else s.no("undefined", u, v)
        if u[0] == "k" or v[0] == "k": return u == v or s.no("constant", u, v)
        (d, p), (e, q) = u, v; k = (d.id, p, e.id, q)
        if k in s.sure: return s.sure[k]
        s.sure[k] = True; r = s.made_same(d, p, e, q)
        if not r: s.sure[k] = False
        return r
    def made_same(s, d, p, e, q):
        a, b = s.m; op, other = d.op, e.op
        if op == LOAD and other == LOAD: return s.place(d.a[0], p, e.a[0], q) or s.no("another place", (d, p), (e, q))
        if op == PHI and other == PHI:
            if s.met.get(d.b.id) != e.b.id: return s.no("ways join elsewhere", (d, p), (e, q))
            by = dict(zip(e.l, e.a)); mine = {}
            for x, l in zip(d.a, d.l):
                to = s.ends.get(l)
                if to not in by: return s.no("another way in", (d, p), (e, q))
                if not s.same(x, p, by[to], q): return s.no("joined", (d, p), (e, q))
            return True
        wide = {VTS, *range(126, 142), *range(164, 192), SELECT, *range(109, 113), 207, 208, 209, *(1000 + g for g in (*range(1, 32), 37, 40, 43, 46, 48, 49, 79, 80, 81))}
        if op in wide and other in wide:
            op, other = MUL if op == VTS else op, MUL if other == VTS else other
            if op != other: return s.no("another step", (d, p), (e, q))
            if p != q and len(p) == len(q) and False: return False
            f = lambda m, x, r: r if m.isvec(m.tyof(x)) else ()
            pairs = [(x, f(a, x, p), y, f(b, y, q)) for x, y in zip(d.a, e.a)]
            if len(d.a) != len(e.a): return s.no("another step", (d, p), (e, q))
            return all(s.same(*r) for r in pairs)
        if op != other or p != q or len(d.a) != len(e.a) or d.l != e.l: return s.no("another step", (d, p), (e, q))
        if op == 86: return s.whole(d.a[0], e.a[0]) and s.whole(d.a[1], e.a[1])
        return all(s.whole(x, y) for x, y in zip(d.a, e.a))
    def place(s, x, p, y, q):
        def lead(w, id, rest):
            m = s.m[w]; d = m.defs[id]; way = []
            while d.op in (CHAIN, 66): way = d.a[1:] + way; d = m.defs[d.a[0]]
            return d, [("k", s.m[w].iv(k)) if k in m.K else k for k in way] + [("k", k) for k in rest]
        (v, i), (w, j) = lead(0, x, p), lead(1, y, q)
        if len(i) != len(j): return False
        for m, n in zip(i, j):
            if isinstance(m, tuple) != isinstance(n, tuple): return False
            if m != n if isinstance(m, tuple) else not s.whole(m, n): return False
        return s.variable(v, w)
    def variable(s, v, w):
        a, b = s.m
        if v.l[0] != w.l[0]: return False
        if v.l[0] != 7:
            x, y = a.deco.get(v.id, {}), b.deco.get(w.id, {}); return all(x.get(k) == y.get(k) for k in (11, 30, 33, 34)) and any(k in x for k in (11, 30, 33))
        if v.id in s.vars: return s.vars[v.id] == w.id
        s.vars[v.id] = w.id; return (not v.a and not w.a) or bool(v.a) == bool(w.a) and s.whole(v.a[0], w.a[0])
    def chain(s, w, n):
        """A block with those that simply follow it, as one."""
        m = s.m[w]; ins, last = [], n
        while True:
            b = m.by[last]; ins += b.ins; to = b.succ()
            if b.term.op == BR and m.preds[to[0]] == [last] and not any(i.op == PHI for i in m.by[to[0]].ins): last = to[0]; continue
            if b.term.op == SWITCH and len(b.term.l) == 1: last = to[0]; continue
            return ins, last
    def run(s):
        a, b = s.m; s.ends = {}; todo = [(a.rpo[0], b.rpo[0])]; order = []
        while todo:
            x, y = todo.pop()
            if x in s.met:
                if s.met[x] != y: return s.no("the ways part")
                continue
            s.met[x] = y; (i, xe), (j, ye) = s.chain(0, x), s.chain(1, y); s.ends[xe] = ye
            t, u = a.by[xe].term, b.by[ye].term; order.append((i, j, t, u))
            if t.op != u.op: return s.no(f"the ways end otherwise ({t.op} {u.op})")
            p, q = a.by[xe].succ(), b.by[ye].succ()
            if len(p) != len(q): return s.no("another number of ways")
            todo += list(zip(p, q))
        for i, j, t, u in order:
            i, j = [k for k in i if k.op == STORE], [k for k in j if k.op == STORE]
            if len(i) != len(j): return s.no(f"{len(i)} stores against {len(j)}")
            key = lambda w, k: (lambda v: (v.l[0], tuple(sorted((n, z) for n, z in s.m[w].deco.get(v.id, {}).items() if n in (11, 30)))))(base(s.m[w], k.a[0]))
            i.sort(key=lambda k: key(0, k)); j.sort(key=lambda k: key(1, k))
            for k, l in zip(i, j):
                if not s.place(k.a[0], (), l.a[0], ()): return s.no("stored elsewhere", k.a[1], l.a[1])
                if not s.whole(k.a[1], l.a[1]): return s.no("stored")
            if t.a and not s.whole(t.a[0], u.a[0]): return s.no("turned")
        return True

def one(job):
    name, s, plain, done = job
    try:
        m = Mod(plain); finish(m); p = Pair(m, single(done)); r = p.run()
        return name, s, "equal" if r else p.why, dict(FIRED)
    except NotImplementedError as why: return name, s, "NOT YET " + str(why), {}
    except Exception: return name, s, "BROKEN " + " / ".join(traceback.format_exc().strip().split("\n")[-5:]), {}

if __name__ == "__main__":
    rows = [r for r in pickle.load(open(sys.argv[1], "rb")) if all(w in r[0] + r[1] for w in sys.argv[2:])]
    with M.Pool(8) as pool: out = pool.map(one, [(r[0], r[1], r[3], r[4]) for r in rows], 1)
    good = sum(r[2] == "equal" for r in out); print(good, "of", len(out), "equal")
    for name, s, why, _ in out:
        if why != "equal": print(f"{name}.{s}: {why[:420]}")
