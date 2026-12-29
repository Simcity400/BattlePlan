"""Which of several functions of one name is taken: every pair of them by every kind of value, and more made from a seed, each through DXC and
through ours. `python choice.py SEED COUNT [own.exe]`. An answer that differs is a fault; what DXC refuses may be refused by us alone."""
import collections, itertools, multiprocessing as M, multiprocessing.pool as T, random, struct, subprocess, sys
import make
KINDS = ("bool", "int", "uint", "float")
TYPES = [f"{k}{n if n > 1 else ''}" for k in KINDS for n in (1, 2, 3, 4)] + ["float4x4", "float3x3", "float2x2"]
VALUES = {**{t: "a_" + t for t in TYPES}, "whole": "1", "real": "0.5"}
HEAD = "cbuffer dx11_cb1 : register(b1) { " + " ".join(f"{t} a_{t};" for t in TYPES) + " }\n"
def text(job):
    """The function says by a number which one it is. What comes out of one is laid into a variable of the value's type."""
    functions, values = job; out = [k for k in range(len(values)) if any(f[k].startswith(("out ", "inout ")) for f in functions)]
    own = {k: f"v{k}" if k in out else VALUES[v] for k, v in enumerate(values)}
    body = "".join(f"{v} v{k} = a_{v}; " for k, v in enumerate(values) if k in out)
    def written(n, f): return f"float f( {', '.join(f'{t} p{k}' for k, t in enumerate(f))} ) {{ {''.join(f'p{k} = ({t.split()[-1]})0; ' for k, t in enumerate(f) if t.startswith('out '))}return {n + 1}; }}\n"
    return make.PROLOGUE + HEAD + "".join(written(n, f) for n, f in enumerate(functions)) + f"float4 main() : SV_TARGET {{ {body}return f( {', '.join(own[k] for k in range(len(values)))} ); }}\n"
def number(data):
    """The one number that the stage gives, wherever its words have others."""
    w = struct.unpack(f"<{len(data) // 4}I", data); at = 5; known = {}; stored = None
    while at < len(w):
        op, a = w[at] & 0xffff, w[at + 1:at + (w[at] >> 16)]; at += w[at] >> 16
        if op == 43: known[a[1]] = struct.unpack("<f", struct.pack("<I", a[2]))[0]
        if op == 44: known[a[1]] = known.get(a[2])
        if op == 62: stored = known.get(a[1], "no number")
    return stored
def said(job):
    global dxc
    if "dxc" not in globals(): dxc = make.Compiler()
    t = text(job); done, why = dxc(t, make.words(t, "ps")); return number(done) if done else "refused"
def send(pipe, own):
    for job in own: pipe.send(said(job))
def several(own):
    """DXC falls over some of them and takes its process with it, so another one goes on behind."""
    out = []
    while len(out) < len(own):
        here, there = M.Pipe(False); p = M.Process(target=send, args=(there, own[len(out):])); p.start(); there.close()
        try:
            while True: out.append(here.recv())
        except EOFError: p.join()
        if len(out) < len(own): out.append("DXC falls over it")
    return out
def jobs(seed, count):
    r = random.Random(seed); out = [(((a,), (b,)), (c,)) for a, b in itertools.combinations(TYPES, 2) for c in VALUES] + [(((a,),), (c,)) for a in TYPES for c in VALUES]
    while count:
        pool = KINDS if r.random() < .5 else TYPES; n = r.choice((2, 2, 3)); values = [r.choice((*pool, "whole", "real") if r.random() < .3 else pool) for _ in range(n)]; way = [r.choice(("out ", "inout ")) if v in TYPES and r.random() < .1 else "" for v in values]
        def near(v): w = v[-1] if v[-1].isdigit() and "x" not in v else ""; return v if v in TYPES and r.random() < .35 else r.choice(KINDS) + w if r.random() < .75 else r.choice(TYPES)
        functions = tuple(sorted({tuple(w + near(v) for v, w in zip(values, way)) for _ in range(r.choice((2, 2, 3)))}))
        if len(functions) > 1: out.append((functions, tuple(values))); count -= 1
    return out
if __name__ == "__main__":
    own = jobs(int(sys.argv[1]), int(sys.argv[2])); exe = sys.argv[3] if len(sys.argv) > 3 else "./own.exe"
    step = len(own) // 8 + 1
    with T.ThreadPool(8) as pool: right = sum(pool.map(several, [own[k:k + step] for k in range(0, len(own), step)]), [])
    texts = [text(j).encode() for j in own]; open("choice.bin", "wb").write(b"".join(struct.pack("<BI", 1, len(t)) + t for t in texts)); subprocess.run([exe, "choice.bin", "choice.out", "1"], check=True, stdout=subprocess.DEVNULL)
    d = open("choice.out", "rb").read(); at = 0; c = collections.Counter(); show = collections.defaultdict(list)
    for job, want in zip(own, right):
        ok, n = struct.unpack_from("<BI", d, at); got = number(d[at + 5:at + 5 + n]) if ok else "refused"; why = "" if ok else d[at + 5:at + 5 + n].decode(); at += 5 + n
        k = "the same" if got == want else "ours refuses" if got == "refused" else "OURS READS WHAT DXC REFUSES" if want in ("refused", "DXC falls over it") else "ANOTHER ONE"
        c[k] += 1; k == "the same" or show[k].append((job, want, got, why))
    print(len(own), dict(c))
    for k, v in show.items(): print("--", k, *v[:10], sep="\n   ")
