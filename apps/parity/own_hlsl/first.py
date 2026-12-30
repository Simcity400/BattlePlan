"""The 142 stages of the first map load: `first.py make STAGES.json` writes first.bin, `first.py dxc ROUNDS` times the shipped DXC on one thread."""
import json, pickle, struct, sys, time
import keys, make
def rows():
    out = []
    for r in json.load(open(sys.argv[2])):
        s, file, tech, extra = r[4], r[5], r[6], [e for e in r[7].split(",") if e]; path = ("gfx/models/supply/" if file == "railroad.shader" else "gfx/FX/") + file
        p = keys.program(path); t = next(t for t in p["techniques"] if t["name"] == tech)
        q = keys.edit(p) if (path, tech.lower()) in keys.EDITED else p
        out.append((s, make.PROLOGUE + keys.hlsl(q, t, 1 if s == "vs" else 2, keys.GLOBALS + extra)))
    return out
if sys.argv[1] == "make": R = rows(); open("first.bin", "wb").write(b"".join(struct.pack("<BI", s == "ps", len(t.encode())) + t.encode() for s, t in R)); pickle.dump(R, open("first.pickle", "wb")); print(len(R), "stages", len(set(R)), "different", sum(len(t) for _, t in R) // 1000, "kB")
else:
    n = int(sys.argv[2]); dxc = make.Compiler(); R = pickle.load(open("first.pickle", "rb")); got = []
    for _ in range(n):
        a = time.thread_time(); w = time.perf_counter()
        for s, t in R: d, why = dxc(t, make.words(t, s)); assert d, why
        got.append((round((time.thread_time() - a) * 1000), round((time.perf_counter() - w) * 1000)))
    print("DXC, thread and wall ms by round:", got)
