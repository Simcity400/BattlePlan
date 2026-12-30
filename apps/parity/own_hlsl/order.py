"""Whether our reader's steps stand in DXC's order. Equal expressions in another order are other words to a card's compiler. `python3 order.py stages.pickle OUT`"""
import collections, difflib, pickle, struct, sys
def steps(d):
    w = struct.unpack(f"<{len(d) // 4}I", d); at = 5; out = []
    while at < len(w): out.append(w[at] & 0xffff); at += w[at] >> 16
    return out[out.index(54):]
if __name__ == "__main__":
    rows = pickle.load(open(sys.argv[1], "rb")); d = open(sys.argv[2], "rb").read(); at = good = 0; seen = collections.defaultdict(list)
    for r in rows:
        n = struct.unpack_from("<BI", d, at)[1]; a, b = steps(r[4]), steps(d[at + 5:at + 5 + n]); at += 5 + n
        if a == b: good += 1; continue
        q = [(t, a[i:j], b[k:l]) for t, i, j, k, l in difflib.SequenceMatcher(None, a, b, False).get_opcodes() if t != "equal"]
        seen[str(q[:2])[:200]].append(f"{r[0]}.{r[1]} {len(q)} of {len(a)}")
    print(good, "of", len(rows), "in the same order")
    for k, v in sorted(seen.items(), key=lambda q: -len(q[1])): print(len(v), k, v[0])
