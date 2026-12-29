"""Wrong words planted into what our reader wrote: the comparison has to see each kind. One of a kind in each stage that has it. `python3 wrong.py stages.pickle OUT`"""
import pickle, random, struct, sys, collections, multiprocessing as M
import ours
def words(d): return list(struct.unpack(f"<{len(d)//4}I", d))
def places(w):
    at = 5
    while at < len(w): n = w[at] >> 16; yield at, w[at] & 0xffff, n; at += n
KINDS = {
 "a constant's last bit": lambda w, at, op, n: op == 43 and n == 4 and w[at+3] > 256 and (at+3, w[at+3] ^ 1),
 "a difference turned round": lambda w, at, op, n: op == 131 and w[at+3] != w[at+4] and ("swap", at+3, at+4),
 "a product's sides": lambda w, at, op, n: op == 133 and w[at+3] != w[at+4] and ("swap", at+3, at+4),
 "a sum for a difference": lambda w, at, op, n: op == 129 and (at, w[at] & 0xffff0000 | 131),
 "a component": lambda w, at, op, n: op == 81 and n == 5 and (at+4, w[at+4] ^ 1),
 "ways changed": lambda w, at, op, n: op == 250 and ("swap", at+2, at+3),
 "a comparison": lambda w, at, op, n: op == 184 and (at, w[at] & 0xffff0000 | 188),
 "a place in a block": lambda w, at, op, n: op == 72 and w[at+3] == 35 and w[at+4] > 0 and (at+4, w[at+4] + 4),
 "a binding": lambda w, at, op, n: op == 71 and w[at+2] == 33 and (at+3, w[at+3] + 1),
 "a level without its place": lambda w, at, op, n: op == 88 and ("swap", at+4, at+6),
 "values joined over the wrong way": lambda w, at, op, n: op == 245 and n == 7 and w[at+3] != w[at+5] and ("swap", at+3, at+5),
 "clamp for smallest": lambda w, at, op, n: op == 12 and w[at+4] == 80 and (at+4, 79),
}
def job(a):
    kind, row, got = a; w = words(got[1]); f = [q for q in (KINDS[kind](w, *p) for p in places(w)) if q]
    if not f: return kind, None, ""
    q = random.Random(row[0] + kind).choice(f)
    if q[0] == "swap": w[q[1]], w[q[2]] = w[q[2]], w[q[1]]
    else: w[q[0]] = q[1]
    r = ours.one((row[0], row[1], row[4], (1, struct.pack(f"<{len(w)}I", *w)))); return kind, r[2] != "equal", row[0] + "." + row[1] + str(q)
if __name__ == "__main__":
    rows = pickle.load(open(sys.argv[1], "rb")); d = open(sys.argv[2], "rb").read(); at = 0; got = []
    while at < len(d): ok, n = struct.unpack_from("<BI", d, at); got.append((ok, d[at + 5:at + 5 + n])); at += 5 + n
    with M.Pool(8) as pool: out = pool.map(job, [(k, r, g) for k in KINDS for r, g in zip(rows, got)], 8)
    for k in KINDS: q = [o for o in out if o[0] == k and o[1] is not None]; print(f"{k}: seen {sum(o[1] for o in q)} of {len(q)}", [o[2] for o in q if not o[1]][:3])
