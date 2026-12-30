"""Words of our own reader against DXC's finished form. `python3 ours.py texts stages.pickle TEXTS`, `python3 ours.py hold stages.pickle OUT [WORD ..]`"""
import collections, multiprocessing as M, pickle, struct, sys, traceback
from steps import *
import same
PROLOGUE = "#undef __has_include\n#undef __has_include_next\n#line 1\n"
def preamble(data):
    """What a module says before its names: who made it, what it needs of a card, and how it is run. The numbers of values are left out,
    and so is the import of GLSL's functions, which DXC leaves standing where it has worked the only one out itself."""
    w = struct.unpack(f"<{len(data) // 4}I", data); at = 5; out = [w[:3], w[4]]
    while w[at] & 0xffff in (3, 10, 11, 14, 15, 16, 17):
        op, n = w[at] & 0xffff, w[at] >> 16; a = w[at + 1:at + n]; at += n
        if op != 11: out.append((op, *(a[1:] if op == 16 else (a[0], *a[2:4]) if op == 15 else a)))
    return out
def outer(m):
    """What a stage asks from outside: bindings, places in blocks, inputs and outputs."""
    out = {}
    for v in m.globals.values():
        d = m.deco.get(v.id, {}); t = m.types[m.types[v.ty][2]]; key = (v.l[0], *(d.get(k) for k in (11, 30, 33, 34)))
        def shape(ty):
            t = m.types[ty]
            if t[0] == 30: return ("record", *((shape(x), tuple(sorted(m.mdeco.get(ty, {}).get(k, {}).items()))) for k, x in enumerate(t[1:])))
            if t[0] == 28: return ("list", shape(t[1]), m.iv(t[2]), tuple(sorted(m.deco.get(ty, {}).items())))
            if t[0] in (23, 24, 27): return (t[0], shape(t[1]), *t[2:])
            if t[0] == 25: return (25, shape(t[1]), *t[2:])
            return t
        out[key] = (shape(m.types[v.ty][2]), m.names.get(v.id), tuple(sorted((k, x) for k, x in d.items())))
    return out
def one(job):
    name, s, done, ours = job
    if not ours[0]: return name, s, "REFUSED " + ours[1].decode()
    try:
        if preamble(ours[1]) != preamble(done): return name, s, f"PREAMBLE {preamble(ours[1])} {preamble(done)}"
        a, b = same.single(ours[1]), same.single(done)
        for f in a.blocks:
            for i in f.ins:
                if i.op == 87 and not i.l: i.l = (0,)
        p = same.Pair(a, b)
        if not p.run(): return name, s, p.why
        x, y = outer(a), outer(b)
        if x != y: return name, s, "OUTSIDE " + str([(k, x.get(k), y.get(k)) for k in x.keys() | y.keys() if x.get(k) != y.get(k)])[:600]
        return name, s, "equal"
    except Exception: return name, s, "BROKEN " + " / ".join(traceback.format_exc().strip().split("\n")[-5:])
if __name__ == "__main__":
    rows = pickle.load(open(sys.argv[2], "rb"))
    if sys.argv[1] == "texts":
        with open(sys.argv[3], "wb") as f:
            for r in rows: t = (PROLOGUE + r[2]).encode(); f.write(struct.pack("<BI", r[1] == "ps", len(t)) + t)
        sys.exit()
    d = open(sys.argv[3], "rb").read(); at = 0; got = []
    while at < len(d): ok, n = struct.unpack_from("<BI", d, at); got.append((ok, d[at + 5:at + 5 + n])); at += 5 + n
    assert len(got) == len(rows)
    with M.Pool(8) as pool: out = pool.map(one, [(r[0], r[1], r[4], g) for r, g in zip(rows, got) if all(w in r[0] + "." + r[1] for w in sys.argv[4:])], 2)
    print(sum(r[2] == "equal" for r in out), "of", len(out), "equal"); why = collections.defaultdict(list)
    for name, s, w in out:
        if w != "equal": why[w[:90]].append((name + "." + s, w))
    for k, v in sorted(why.items(), key=lambda q: -len(q[1])): print(len(v), v[0][0], v[0][1][:500])
