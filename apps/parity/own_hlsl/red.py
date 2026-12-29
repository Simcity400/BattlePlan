"""red.py EXE SEED ..: a made-up stage made as short as it can be while the two still differ"""
import re, struct, subprocess, sys, os, multiprocessing as M
import gen, make, ours
exe = sys.argv[1]
def differs(texts, n):
    global dxc
    if "dxc" not in globals(): dxc = make.Compiler()
    out = []
    for t in texts:
        full = make.PROLOGUE + t
        try: done, why = dxc(full, make.words(full, "ps"))
        except OSError: out.append(None); continue
        if not done: out.append(None); continue
        b = full.encode(); open(f"r{n}.bin", "wb").write(struct.pack("<BI", 1, len(b)) + b); subprocess.run([exe, f"r{n}.bin", f"r{n}.out", "1"], stdout=subprocess.DEVNULL); d = open(f"r{n}.out", "rb").read()
        w = ours.one(("x", "ps", done, (d[0], d[5:])))[2]; out.append(w if w != "equal" and not w.startswith("REFUSED") else None)
        if out[-1]: return out
    return out
def groups(s):
    st = []; out = []
    for i, c in enumerate(s):
        if c == "(": st.append(i)
        if c == ")": out.append((st.pop(), i + 1))
    return out
def cands(t):
    h, b = t[:len(gen.Net.HEAD)], t[len(gen.Net.HEAD):]
    a = b.index("{") + 1; z = b.rindex("}"); body = b[a:z]
    for m in re.finditer(r"[^;{}]*;", body):
        if "return" not in m[0]: yield h + b[:a] + body[:m.start()] + body[m.end():] + b[z:]
    for i, j in sorted(groups(body), key=lambda g: g[0] - g[1]):
        k = i
        while k > 0 and re.match(r"\w", body[k - 1]): k -= 1
        if body[k:i] in ("if", "for"): continue
        inner = body[i + 1:j - 1]
        for r in ("1", "0.5", "u1", "k1", "q1", "u2", "k2", inner if k == i else None):
            if r and r != body[k:j]: yield h + b[:a] + body[:k] + r + body[j:] + b[z:]
        dep = 0; last = 0; parts = []
        for x, c in enumerate(inner + ","):
            if c == "(": dep += 1
            if c == ")": dep -= 1
            if dep == 0 and (c in "?:," or c == " " and re.match(r" (\+|-|\*|/|%|<|>|<=|>=|==|!=|&&|\|\|) ", inner[x:x + 4])): parts.append(inner[last:x]); last = x + (len(re.match(r" \S+ ", inner[x:])[0]) if c == " " else 1)
        for r in parts:
            if r.strip(): yield h + b[:a] + body[:k] + "(" + r.strip() + ")" + body[j:] + b[z:]
def job(seed):
    t = gen.made(seed)[0].whole(); why = differs([t], seed)[0]
    if not why: return seed, "no longer", ""
    while True:
        found = None
        for c in cands(t):
            if len(c) >= len(t): continue
            w = differs([c], seed)[0]
            if w: found = c; why = w; break
        if not found: break
        t = found
    return seed, why, t[len(gen.Net.HEAD):]
if __name__ == "__main__":
    with M.Pool(8) as p:
        for s, w, t in p.imap_unordered(job, map(int, sys.argv[2:])): print("##", s, w[:140]); print(t.strip(), flush=True)
