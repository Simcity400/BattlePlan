"""The steps between the plain and the finished form, in the order the pinned optimiser takes them."""
import sys
from ir import *
sys.setrecursionlimit(20000)

def opaque(m, ty, seen=()):
    t = m.types[ty]
    if t[0] in (25, 26, 27): return True
    if t[0] == 30: return any(opaque(m, x) for x in t[1:])
    if t[0] == 28: return opaque(m, t[1])
    return False

def needs_legal(m):
    """Whether something with a texture in it is held in a variable or handed to a function."""
    for f in m.funcs.values():
        for b in f["blocks"]:
            for i in b.ins:
                if i.op == VAR and opaque(m, m.types[i.ty][2]): return True
    return any(v.l[0] == 6 and opaque(m, m.types[v.ty][2]) for v in m.globals.values()) or getattr(m, "odd_argument", False)

def odd_arguments(m):
    """An argument that isn't a variable of the calling function also asks for the first round."""
    for f in m.funcs.values():
        for b in f["blocks"]:
            for i in b.ins:
                if i.op == CALL:
                    for x in i.a[1:]:
                        d = m.defs[x]
                        if m.types[d.ty][0] == 32 and (d.op != VAR or d.l[0] != 7): return True
    return False

def merge_returns(m):
    """A function that returns in its middle gets a frame that every return leaves."""
    for f in m.funcs.values():
        rets = [b for b in f["blocks"] if b.term.op in (RET, RETV)]
        if len(rets) <= 1 and (not rets or rets[0] is f["blocks"][-1]): continue
        merges = [b for b in f["blocks"] if b.merge and b.merge[0] == "loop"]
        if merges: raise NotImplementedError("a return inside a loop")
        void = m.types[f["ty"]][0] == 19; first, end = f["blocks"][0], B(m.new())
        u = next((t for t, v in m.types.items() if v[:3] == (21, 32, 0)), None) or m.type_id(21, 32, 0)
        if not void:
            var = I(VAR, m.type_id(32, 7, f["ty"]), m.new(), [], (7,)); m.defs[var.id] = var
            for b in rets: b.ins.append(I(STORE, None, 0, [var.id, b.term.a[0]]))
            got = I(LOAD, f["ty"], m.new(), [var.id]); m.defs[got.id] = got; end.ins = [got]; end.term = I(RETV, None, 0, [got.id])
        else: end.term = I(RET, None, 0)
        for b in rets: b.term = I(BR, None, 0, [], (end.id,))
        body = B(m.new()); keep = [i for i in first.ins if i.op == VAR]
        body.ins, body.term, body.merge = [i for i in first.ins if i.op != VAR], first.term, first.merge
        first.ins = keep + ([] if void else [var]); first.merge = ("sel", end.id); first.term = I(SWITCH, None, 0, [m.konst(u, "s", 0)], (body.id,))
        f["blocks"].insert(1, body); f["blocks"].append(end)

def inline(m):
    main = m.funcs[m.entry]; blocks = main["blocks"]; at = 0; tops = []
    while at < len(blocks):
        b = blocks[at]; n = next((k for k, i in enumerate(b.ins) if i.op == CALL), None)
        if n is None: at += 1; continue
        call = b.ins[n]; f = m.funcs[call.a[0]]; names = dict(zip(f["params"], call.a[1:])); rest, term, merge = b.ins[n + 1:], b.term, b.merge
        for q in f["blocks"]:
            names[q.id] = b.id if q is f["blocks"][0] else m.new()
            for i in q.ins:
                if i.id: names[i.id] = m.new()
        void = m.types[f["ty"]][0] == 19; new, var = [], None
        if not void: var = I(VAR, m.type_id(32, 7, f["ty"]), m.new(), [], (7,)); m.defs[var.id] = var; tops.append(var)
        for k, q in enumerate(f["blocks"]):
            c = b if k == 0 else B(names[q.id])
            if k == 0: c.ins = b.ins[:n]
            for i in q.ins:
                j = I(i.op, i.ty, names.get(i.id, 0), [names.get(x, x) for x in i.a], i.l)
                if j.id: m.defs[j.id] = j
                if i.op == VAR:
                    tops.append(j)
                    if j.a: c.ins.append(I(STORE, None, 0, [j.id, j.a[0]])); j.a = []
                else: c.ins.append(j)
            c.merge = q.merge and (q.merge[0], *(names[x] for x in q.merge[1:])); t = q.term
            if t.op in (RET, RETV):
                if t.op == RETV: c.ins.append(I(STORE, None, 0, [var.id, names.get(t.a[0], t.a[0])]))
                last = c
            else: c.term = I(t.op, None, 0, [names.get(x, x) for x in t.a], [names[x] if t.op != SWITCH or z % 2 == 0 and z != 1 or z == 0 else x for z, x in enumerate(t.l)])
            new.append(c)
        if not void: got = I(LOAD, call.ty, call.id, [var.id]); m.defs[call.id] = got; last.ins.append(got)
        last.ins += rest; last.term, last.merge = term, merge
        if last is not b: blocks[at + 1:at + 1] = new[1:]
        if last is not new[-1]: raise NotImplementedError("the last block doesn't return")
    blocks[0].ins = tops[::-1] + blocks[0].ins; m.blocks = blocks
    for v in m.globals.values():
        if v.l[0] == 6:
            blocks[0].ins.insert(0, v); v.l = (7,)
            if m.types[v.ty][:2] == (32, 6): v.ty = m.type_id(32, 7, m.types[v.ty][2])
    m.before = {}; m.renumber()

def base(m, id):
    """The variable a pointer leads to and the chain on the way (None for the variable itself)."""
    d = m.defs[id]
    while d.op in (CHAIN, 66, COPY): d = m.defs[d.a[0]]
    return d
def join_chains(m):
    for b in m.blocks:
        for i in b.ins:
            if i.op == CHAIN:
                d = m.defs[i.a[0]]
                if d.op == CHAIN: i.a = d.a + i.a[1:]; m.analyze(i)
def local(d): return d.op == VAR and d.l[0] == 7
def plain_users(m, v): return all(u.op in (LOAD, STORE) and (u.op == LOAD or u.a[1] != v.id) for u in m.userlist(v.id))
def drop(m, gone):
    for i in gone: m.forget(i)
    for b in m.blocks: b.ins = [i for i in b.ins if i not in gone]

def block_forward(m):
    """Within a block a load takes what was stored or loaded last."""
    gone = set()
    for b in m.blocks:
        stored, loaded, saved = {}, {}, set()
        for i in b.ins:
            if i.op == STORE:
                p, v = m.defs[i.a[0]], base(m, i.a[0])
                if not local(v): continue
                if p is v:
                    if v.id in stored and stored[v.id] not in saved: gone.add(stored[v.id])
                    if v.id in loaded and loaded[v.id].id == i.a[1]: gone.add(i)
                    else: stored[v.id] = i; loaded.pop(v.id, None)
                else: stored.pop(v.id, None); loaded.pop(v.id, None)
            elif i.op == LOAD:
                p, v = m.defs[i.a[0]], base(m, i.a[0])
                if not local(v): continue
                if p is v:
                    r = stored[v.id].a[1] if v.id in stored else loaded[v.id].id if v.id in loaded else None
                    if r is not None: m.replace(i.id, r); gone.add(i)
                    else: loaded[v.id] = i
                elif v.id in stored: saved.add(stored[v.id])
    drop(m, gone)

def feeds_store(m, i): return any(u.op == STORE or u.op == CHAIN and feeds_store(m, u) for u in m.userlist(i.id))
def single_store(m):
    m.flow(); gone = set(); place = {}
    for b in m.blocks:
        for n, i in enumerate(b.ins): place[i] = n
    for v in [i for i in m.blocks[0].ins if local(i)]:
        users = m.userlist(v.id); store = v if v.a else None; bad = False
        for u in users:
            if u.op == STORE: bad |= store is not None; store = u
            elif u.op == CHAIN: bad |= feeds_store(m, u)
            elif u.op != LOAD: bad = True
        if bad or store is None: continue
        value = store.a[1] if store.op == STORE else store.a[0]
        for u in users:
            if u.op == LOAD and u not in gone and (m.dominates(store.b.id, u.b.id) if store.b is not u.b else place[store] < place[u]): m.replace(u.id, value); gone.add(u); m.forget(u)
    drop(m, gone)

def split(m):
    """A variable that is a struct or a list, and only read at fixed places, becomes one variable for each member."""
    todo = [i for i in m.blocks[0].ins if local(i)]
    def fine(i):
        for u in m.userlist(i.id):
            if u.op == CHAIN:
                if u.a[0] != i.id or not fine(u): return False
            elif u.op not in (LOAD, STORE) or u.op == STORE and u.a[1] == i.id: return False
        return True
    while todo:
        v = todo.pop(0); ty = m.types[v.ty][2]; t = m.types[ty]
        if t[0] not in (30, 28): continue
        n = len(t) - 1 if t[0] == 30 else m.iv(t[2])
        users = m.userlist(v.id)
        if not fine(v) or any(u.op == CHAIN and (u.a[1] not in m.K or m.iv(u.a[1]) >= n) for u in users): continue
        new = []
        for k in range(n):
            e = t[1 + k] if t[0] == 30 else t[1]; w = I(VAR, m.type_id(32, 7, e), m.new(), [], (7,), m.blocks[0]); m.uid += 1; w.uid = m.uid; m.defs[w.id] = w
            if v.a: w.a = [m.konst(e, "n", None) if m.K[v.a[0]][1] == "n" else m.K[v.a[0]][2][k]] if v.a[0] in m.K else []
            new.append(w)
        gone = {v}
        for u in users:
            if u.op == CHAIN:
                w = new[m.iv(u.a[1])]
                if len(u.a) == 2: m.replace(u.id, w.id); gone.add(u)
                else: u.a = [w.id] + u.a[2:]; m.analyze(u)
            elif u.op == LOAD: u.op, u.a = CONSTRUCT, [m.made(LOAD, m.types[w.ty][2], [w.id], before=u).id for w in new]; m.analyze(u)
            else:
                for k, w in enumerate(new):
                    x = m.made(EXTRACT, m.types[w.ty][2], [u.a[1]], (k,), before=u); s = I(STORE, None, 0, [w.id, x.id], (), u.b); m.uid += 1; s.uid = m.uid; m.analyze(s); m.before[u].append(s)
                gone.add(u)
        m.settle(); m.blocks[0].ins[:0] = new
        for w in new: m.analyze(w)
        drop(m, gone); todo += new

def whole_chains(m):
    """A read or a write of a part of a local variable becomes one of the whole."""
    targets = {}
    def good(v):
        if v.id not in targets:
            targets[v.id] = all(u.op in (LOAD, STORE) or u.op == CHAIN and all(x in m.K for x in u.a[1:]) and all(w.op in (LOAD, STORE) for w in m.userlist(u.id)) for u in m.userlist(v.id))
        return targets[v.id]
    gone = set()
    for b in m.blocks:
        for i in b.ins:
            if i.op not in (LOAD, STORE): continue
            p, v = m.defs[i.a[0]], base(m, i.a[0])
            if p is v or not local(v) or not good(v): continue
            l = tuple(m.iv(x) for x in p.a[1:]); whole = m.made(LOAD, m.types[v.ty][2], [v.id], before=i)
            if i.op == LOAD: i.op, i.a, i.l = EXTRACT, [whole.id], l; m.analyze(i)
            else: n = m.made(INSERT, whole.ty, [i.a[1], whole.id], l, before=i); i.a = [v.id, n.id]; m.analyze(i)
    m.settle()

def to_values(m):
    """Variables that are only read and written as a whole become values, with a meeting of values where ways join."""
    m.flow(); vars_ = [i for i in m.blocks[0].ins if local(i) and plain_users(m, i)]
    if not vars_: return
    names = {v.id: v for v in vars_}; now = {n: {} for n in m.rpo}; same = {}; phis = []
    def real(x):
        while x in same: x = same[x]
        return x
    sealed, waiting = set(), {}
    def undefined(v): return m.undefined(m.types[v.ty][2])
    def read(v, n):
        if v.id in now[n]: return real(now[n][v.id])
        ps = [p for p in m.preds[n] if p in now]
        if n == m.rpo[0]: r = v.a[0] if v.a else undefined(v)
        elif n not in sealed:
            r = phi(v, n); waiting.setdefault(n, []).append((v, r))
        elif len(ps) == 1: r = read(v, ps[0])
        else: r = phi(v, n); now[n][v.id] = r; r = fill(v, n, r)
        now[n][v.id] = r; return r
    made = {}
    def phi(v, n):
        i = I(PHI, m.types[v.ty][2], m.new(), [], (), m.by[n]); m.uid += 1; i.uid = m.uid; m.defs[i.id] = i; made[i.id] = i; phis.append(i); i.a = None; return i.id
    def fill(v, n, r):
        i = made[r]; ps = [p for p in m.preds[n] if p in now]; i.a = [read(v, p) for p in ps]; i.l = tuple(ps); return trivial(i)
    def trivial(i):
        q = {real(x) for x in i.a} - {i.id}
        if len(q) != 1: return i.id
        same[i.id] = q.pop()
        for p in phis:
            if p.a is not None and p.id not in same and p is not i and i.id in p.a: trivial(p)
        return real(i.id)
    done = set(); gone = set(vars_)
    for n in m.rpo:
        if all(p in done for p in m.preds[n] if p in now): sealed.add(n)
        for i in m.by[n].ins:
            if i.op == LOAD and i.a[0] in names: same[i.id] = read(names[i.a[0]], n); gone.add(i)
            elif i.op == STORE and i.a[0] in names: now[n][i.a[0]] = i.a[1]; gone.add(i)
        done.add(n)
        for q in m.rpo:
            if q not in sealed and q in done | set(waiting) | {n} and all(p in done for p in m.preds[q] if p in now):
                sealed.add(q)
                for v, r in waiting.pop(q, []): fill(v, q, r)
    for b in m.blocks:
        b.ins = [i for i in b.ins if i not in gone]
        for i in [*b.ins, b.term]: i.a = [real(x) for x in i.a]
    live = [p for p in phis if p.id not in same]
    for p in reversed(live): p.a = [real(x) for x in p.a]; p.b.ins.insert(0, p)
    m.recount()

def headers(m):
    """For each block the innermost construct it stands in, by its header."""
    m.flow(); out = {n: [] for n in m.rpo}
    for h in m.rpo:
        b = m.by[h]
        if b.merge:
            for n in m.rpo:
                if n != h and m.dominates(h, n) and not (b.merge[1] in m.idom and m.dominates(b.merge[1], n)): out[n].append(h)
    order = {n: k for k, n in enumerate(m.rpo)}
    return {n: sorted(q, key=lambda h: order[h])[-1] if q else None for n, q in out.items()}

SAFE = lambda i: i.op not in (STORE, KILL, RET, RETV, CALL)
def dead(m):
    """Leaves what an output, a discard or the way to them needs."""
    inside = headers(m); live, todo, lb = set(), [], set()
    by = m.by; owner = {}
    loads = {}
    for b in m.blocks:
        for i in b.ins:
            if i.op == STORE and local(base(m, i.a[0])): loads.setdefault(base(m, i.a[0]).id, []).append(i)
    def add(i):
        if i not in live: live.add(i); todo.append(i)
    def label(n):
        if n in lb or n not in by or n not in inside: return
        lb.add(n); block(by[n], True)
    def head(h):
        b = by[h]; add(b.term)
        if ("m", h) in lb: return
        lb.add(("m", h)); label(h); label(b.merge[1])
        if b.merge[0] == "loop": label(b.merge[2])
        for q in m.preds.get(b.merge[1], []) + (m.preds.get(b.merge[2], []) if b.merge[0] == "loop" else []):
            if q in inside and q != h and m.dominates(h, q): add(by[q].term); (by[q].merge and head(q))
    def block(b, is_label=False):
        label(b.id)
        if not b.merge: add(b.term)
        else: label(b.merge[1])
        if b.merge and b.merge[0] == "loop" and not is_label: head(b.id)
        if inside.get(b.id) is not None: head(inside[b.id])
    label(m.rpo[0])
    for n in m.rpo:
        for i in by[n].ins:
            if i.op == STORE and not local(base(m, i.a[0])): add(i)
        if by[n].term.op in (KILL, RET, RETV): add(by[n].term)
    while todo:
        i = todo.pop()
        for x in i.a:
            d = m.defs[x]
            if d.op not in (43, 55) and d.b is not None: add(d)
        if i.op == PHI:
            for n in i.l: label(n)
        if i.b is not None and i.b.id in inside: block(i.b); (i is i.b.term and i.b.merge and head(i.b.id))
        if i.op == LOAD:
            v = base(m, i.a[0])
            for s in loads.pop(v.id, ()) if local(v) else (): add(s)
    n = 0; keep = []; skip = None
    for b in m.blocks: b.ins = [i for i in b.ins if i in live]
    for n in m.rpo:
        b = by[n]
        if b.merge and b.term not in live: b.term = I(BR, None, 0, [], (b.merge[1],), b); b.merge = None
    reach(m); m.recount()

def reach(m):
    """Drops blocks that no way leads to; a merge or continue block that somebody names stays, empty."""
    m.flow(); there = set(m.rpo); named = {}
    for n in m.rpo:
        b = m.by[n]
        if b.merge:
            if b.merge[1] not in there: named[b.merge[1]] = None
            if b.merge[0] == "loop" and b.merge[2] not in there: named[b.merge[2]] = n
    out = []
    for b in m.blocks:
        if b.id in there:
            for i in b.ins:
                if i.op == PHI:
                    q = [(x, l) for x, l in zip(i.a, i.l) if l in there and b.id in m.by[l].succ()]
                    if len(q) != len(i.a): i.a, i.l = [x for x, _ in q], tuple(l for _, l in q)
            out.append(b)
        elif b.id in named: b.ins, b.merge = [], None; b.term = I(UNREACH if named[b.id] is None else BR, None, 0, [], () if named[b.id] is None else (named[b.id],), b); out.append(b)
    m.blocks = out; m.recount()
    for b in m.blocks:
        for i in list(b.ins):
            if i.op == PHI and len(i.a) == 1: m.replace(i.id, i.a[0]); m.forget(i); b.ins.remove(i)
    m.flow()

def known(m):
    """Constants carried along the ways that can be taken."""
    m.flow(); V, TOP = {}, "?"; edges = {(None, m.rpo[0])}; taken = {m.rpo[0]}
    def val(x):
        if x in m.K: return x
        d = m.defs[x]
        return TOP if d.op in (UNDEF, 55, VAR) else V.get(x)
    changed = True
    while changed:
        changed = False
        for n in m.rpo:
            if n not in taken: continue
            b = m.by[n]
            for i in b.ins:
                if not i.id or V.get(i.id) == TOP: continue
                if i.op == PHI:
                    q = [val(x) for x, l in zip(i.a, i.l) if (l, n) in edges]; q = {x for x in q if x is not None}
                    if not q: continue
                    r = q.pop() if len(q) == 1 else TOP
                elif i.op == COPY:
                    r = val(i.a[0])
                    if r is None: continue
                elif not foldable(m, i): r = TOP
                else:
                    r = constant(m, i, lambda x: x if val(x) in (None, TOP) else val(x))
                    if r is None:
                        if any(val(x) is None for x in i.a) and TOP not in [val(x) for x in i.a]: continue
                        r = TOP
                old = V.get(i.id)
                if old is not None and old != r: r = TOP
                if old != r: V[i.id] = r; changed = True
            t = b.term; to = b.succ()
            if t.op in (COND, SWITCH):
                v = val(t.a[0])
                if v is None: to = []
                elif v != TOP:
                    if t.op == COND: to = [t.l[0 if m.iv(v) else 1]]
                    else: to = [next((t.l[k + 1] for k in range(1, len(t.l), 2) if t.l[k] == m.iv(v)), t.l[0])]
            for x in to:
                if (n, x) not in edges: edges.add((n, x)); taken.add(x); changed = True
    for x, v in V.items():
        if v != TOP: m.replace(x, v)

def dead_branches(m):
    m.flow()
    def condition(x):
        if x in m.K: return bool(m.iv(x))
        d = m.defs[x]
        if d.op == 168: v = condition(d.a[0]); return None if v is None else not v
        return None
    for n in m.rpo:
        b = m.by[n]; t = b.term; to = None
        if t.op == COND:
            v = condition(t.a[0])
            if v is not None: to = t.l[0 if v else 1]
        elif t.op == SWITCH and t.a[0] in m.K:
            to = next((t.l[k + 1] for k in range(1, len(t.l), 2) if t.l[k] == m.iv(t.a[0])), t.l[0])
            if nested_break(m, n):
                if len(t.l) > 1: t.l = (to,)
                continue
        if to is not None and not (b.merge and b.merge[0] == "loop"): b.term = I(BR, None, 0, [], (to,), b); b.merge = None
    reach(m); m.recount()

def nested_break(m, n):
    """Whether a way out of the frame leaves from inside another construct."""
    b = m.by[n]; end = b.merge and b.merge[1]
    if not end: return False
    q = headers(m)
    return any(p in q and q[p] not in (n, None) or m.by[p].merge for p in m.preds.get(end, []) if p != n)

COMMUTE = {128, 129, 132, 133, 148, 149, 164, 165, 166, 167, 170, 171, 180, 181, 182, 183, 197, 198, 199}
def numbers(m):
    """The same number for values that must be the same."""
    V, seen = {}, {}
    for v in m.globals: V[v] = ("v", v)
    for b in m.blocks:
        for i in b.ins:
            if not i.id: continue
            if i.op in (VAR, 86, CALL): V[i.id] = ("i", i.id); continue
            if i.op == LOAD:
                d = base(m, i.a[0])
                if opaque(m, i.ty) or d.op != VAR or d.l[0] not in (0, 1, 2): V[i.id] = ("i", i.id); continue
            if i.op == COPY and i.a[0] in V: V[i.id] = V[i.a[0]]; continue
            if i.op == PHI:
                q = {V.get(x, x) if x not in m.K else x for x in i.a}
                if len(q) == 1 and next(iter(q)) in V.values(): V[i.id] = q.pop(); continue
            a = [V.get(x, x) for x in i.a]
            if i.op in COMMUTE: a.sort(key=str)
            k = (i.op, i.ty, tuple(a), i.l)
            if k not in seen: seen[k] = ("i", i.id)
            V[i.id] = seen[k]
    return V

def once(m):
    """What was worked out already on every way here isn't worked out again."""
    m.flow(); V = numbers(m); kids = {}
    for n in m.rpo[1:]: kids.setdefault(m.idom[n], []).append(n)
    gone = set(); todo = [(m.rpo[0], {})]
    while todo:
        n, got = todo.pop(0); got = dict(got)
        for i in m.by[n].ins:
            if not i.id: continue
            v = V[i.id]
            if v in got: m.replace(i.id, got[v]); gone.add(i); m.forget(i)
            else: got[v] = i.id
        todo += [(k, got) for k in kids.get(n, [])]
    drop(m, gone)

def simplify(m):
    m.flow(); m.before = {}; work, waiting, seen, phis, kill = [], set(), set(), set(), set()
    def settled(i, first):
        m.analyze(i)
        for u in m.userlist(i.id):
            if (u in phis if first else True) and u not in waiting: waiting.add(u); work.append(u)
        for x in i.a:
            d = m.defs[x]
            if d not in seen: seen.add(d); work.append(d)
        if i.op == COPY:
            m.replace(i.id, i.a[0]); kill.add(i); waiting.add(i)
    for n in m.rpo:
        for i in [*m.by[n].ins, m.by[n].term]:
            seen.add(i)
            if i.op == PHI: phis.add(i)
            if i.op == COPY or i.op not in TERMS and i.op != 43 and fold(m, i): settled(i, True)
    k = 0
    while k < len(work):
        i = work[k]; k += 1; waiting.discard(i); seen.add(i)
        if i.op in (43, 55, VAR, UNDEF) or i.op in TERMS: continue
        if i.op == COPY or fold(m, i): settled(i, False)
    m.settle(); drop(m, kill)

def live_parts(m):
    """Parts of a vector that nobody reads are left out."""
    live = {}
    def width(ty): return m.width(ty)
    simple = lambda ty: ty is not None and m.types[ty][0] in (20, 21, 22, 23)
    work = []
    def add(x, parts):
        d = m.defs[x]
        if not simple(d.ty): return
        old = live.get(x)
        if old is None: live[x] = set(parts); work.append((d, set(parts)))
        elif not parts <= old: old |= parts; work.append((d, set(old)))
    ALL = {0, 1, 2, 3}
    def uses(i, parts):
        for x in i.a:
            d = m.defs[x]
            if simple(d.ty): add(x, set(parts) if m.isvec(d.ty) else {0})
    for b in m.blocks:
        for i in [*b.ins, b.term]:
            if not simple(i.ty) or i.op in (CALL, VAR): uses(i, ALL)
    k = 0
    while k < len(work):
        i, p = work[k]; k += 1
        if i.op == EXTRACT:
            if simple(m.tyof(i.a[0])): add(i.a[0], {i.l[0]} if i.l[0] < width(m.tyof(i.a[0])) else set())
        elif i.op == INSERT:
            add(i.a[1], p - {i.l[0]})
            if i.l[0] in p: add(i.a[0], {0})
        elif i.op == SHUFFLE:
            n = width(m.tyof(i.a[0])); one, two_ = set(), set()
            for at, x in enumerate(i.l):
                if at in p and x != 0xffffffff: (one if x < n else two_).add(x if x < n else x - n)
            add(i.a[0], one); add(i.a[1], two_)
        elif i.op == CONSTRUCT:
            at = 0
            for x in i.a:
                n = width(m.tyof(x)); add(x, {q for q in range(n) if at + q in p}); at += n
        elif i.op in SCALARIZABLE: uses(i, p)
        else: uses(i, ALL)
    gone = set()
    for b in m.blocks:
        for i in b.ins:
            if not i.id or i.id not in live or i.op == VAR: continue
            p = live[i.id]
            if not p: m.replace(i.id, m.undefined(i.ty)); gone.add(i); m.forget(i)
            elif i.op == INSERT:
                if i.l[0] not in p: m.replace(i.id, i.a[1])
                elif not p - {i.l[0]} and m.defs[i.a[1]].op != UNDEF: i.a[1] = m.undefined(i.ty); m.analyze(i)
    drop(m, gone)
SCALARIZABLE = {PHI, COPY, *range(109, 117), 126, 127, *range(128, 143), *range(164, 192), SELECT, *range(194, 201), *(1000 + g for g in (*range(1, 32), 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 48, 49, 50, 79, 80, 81))} - {VTS}

MOVABLE = {UNDEF, LOAD, CHAIN, 66, SHUFFLE, CONSTRUCT, EXTRACT, INSERT, COPY, *range(109, 116), *range(126, 142), *range(142, 149), *range(154, 192), SELECT, *range(194, 201)}
def choose(m):
    """A short way around that only decides between two values becomes a choice."""
    m.flow(); V = numbers(m); gone = set(); tops = []
    for b in list(m.blocks):
        if b.id not in m.idom: continue
        ps = m.preds[b.id]
        if len(ps) != 2 or any(m.dominates(b.id, p) for p in ps): continue
        q = ps[0]
        while not m.dominates(q, ps[1]): q = m.idom[q]
        h = m.by[q]
        if h.term.op != COND or not h.merge or h.merge[0] != "sel" or h.merge[1] != b.id: continue
        phis = [i for i in b.ins if i.op == PHI]; made = []
        for i in phis:
            if m.types[i.ty][0] not in (20, 21, 22, 23, 32) or any(u.op == PHI and u.b is b for u in m.userlist(i.id)): continue
            first = h.term.l[0]; x, y = i.a; inc = i.l[0]
            t, f = (x, y) if first == b.id and inc == q or m.dominates(first, inc) and first != b.id else (y, x)
            td, fd = m.defs[t], m.defs[f]; above = lambda d: d.b is None or d.op in (43, UNDEF) or m.dominates(d.b.id, b.id)
            vt, vf = V.get(t, t if t in m.K else None), V.get(f, f if f in m.K else None)
            if vt is not None and vt == vf:
                use = t if above(td) else f if above(fd) else t if can_lift(m, td, q) else f if can_lift(m, fd, q) else None
                if use is not None: lift(m, m.defs[use], h); m.replace(i.id, use)
                continue
            if not above(td) or not above(fd): continue
            c = h.term.a[0]
            if m.isvec(i.ty): n = m.width(i.ty); k = I(CONSTRUCT, m.type_id(23, m.type_id(20), n), m.new(), [c] * n, (), b); m.uid += 1; k.uid = m.uid; m.defs[k.id] = k; m.analyze(k); made.append(k); c = k.id
            s = I(SELECT, i.ty, m.new(), [c, t, f], (), b); m.uid += 1; s.uid = m.uid; m.defs[s.id] = s; m.analyze(s); made.append(s); m.replace(i.id, s.id); gone.add(i); m.forget(i)
        n = len(phis); b.ins[n:n] = made
    drop(m, gone)
def can_lift(m, d, q): return d.b is None or m.dominates(d.b.id, q) or (d.op in MOVABLE and all(can_lift(m, m.defs[x], q) for x in d.a))
def lift(m, d, h):
    if d.b is None or m.dominates(d.b.id, h.id): return
    for x in d.a: lift(m, m.defs[x], h)
    d.b.ins.remove(d); h.ins.append(d); d.b = h

def through(m):
    """A local list or vector that is only a copy of an input or a constant is read there."""
    m.flow(); gone = set()
    for v in [i for i in m.blocks[0].ins if local(i) and not i.a]:
        users = m.userlist(v.id); stores = [u for u in users if u.op == STORE]
        if len(stores) != 1 or any(u.op not in (STORE, LOAD, CHAIN) or u.op == CHAIN and feeds_store(m, u) for u in users): continue
        s = stores[0]; d = m.defs[s.a[1]]
        if d.op != LOAD or base(m, d.a[0]).l[0] not in (0, 1, 2): continue
        order = {i: n for n, i in enumerate(s.b.ins)}
        if not all(m.dominates(s.b.id, u.b.id) and (u.b is not s.b or order[u] > order[s]) for u in users if u is not s): continue
        p = m.types[m.tyof(d.a[0])]
        for u in users:
            if u is s: gone.add(s); continue
            if u.op == CHAIN: u.ty = m.type_id(32, p[1], m.types[u.ty][2])
            u.a = [d.a[0]] + u.a[1:]; m.analyze(u)
    drop(m, gone); join_chains(m)

def finish(m):
    """Plain form to finished form."""
    odd = odd_arguments(m); legal = needs_legal(m) or odd
    merge_returns(m); inline(m); dead_branches(m)
    if legal:
        block_forward(m); single_store(m); dead(m); split(m); block_forward(m); single_store(m); dead(m); to_values(m); join_chains(m); dead(m)
        known(m); dead_branches(m); simplify(m); dead(m); through(m); live_parts(m); dead(m); m.renumber()
    dead_branches(m); dead(m); block_forward(m); single_store(m); dead(m); split(m); whole_chains(m); block_forward(m); single_store(m); dead(m); to_values(m); dead(m)
    known(m); dead(m); dead_branches(m); once(m); join_chains(m); simplify(m); split(m); whole_chains(m); block_forward(m); single_store(m); dead(m); to_values(m); dead(m)
    live_parts(m); dead_branches(m); simplify(m); choose(m); through(m); dead(m); once(m); dead_branches(m); simplify(m)
    return m
