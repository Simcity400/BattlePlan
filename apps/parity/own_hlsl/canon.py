"""Two finished modules step by step, with their numbers taken away: `python3 canon.py DXC.spv OWN.spv [all]`, with `all` the declarations too."""
import struct, sys, difflib
def ins(d):
    w = struct.unpack(f"<{len(d)//4}I", d); at = 5
    while at < len(w): n = w[at] >> 16; yield w[at] & 0xffff, list(w[at+1:at+n]); at += n
NOID = {71:[0],72:[0],5:[0],6:[0],16:[0],17:[],14:[],15:[1],11:[0],10:[]}
def lines(d, body):
    q = list(ins(d)); key = {}; names = {a[0]: b"".join(x.to_bytes(4,"little") for x in a[1:]).split(b"\0")[0].decode() for o, a in q if o == 5}; deco = {}
    for o, a in q:
        if o == 71 and a[1] in (30, 33, 34, 11): deco.setdefault(a[0], []).append((a[1], a[2]))
    num = 0; out = []; inside = False
    for o, a in q:
        g = lambda x: key.get(x, f"?")
        if o in (5, 6, 71, 72, 16, 17, 14, 15, 10, 11, 3):
            if not body: out.append(f"{o} {names.get(a[0], a[0]) if o in (71, 72) else ''} {a[1:] if o in (71, 72) else a if o != 15 else ''}")
            continue
        if o == 54: inside = True
        if not inside:
            if o == 59: key[a[1]] = names.get(a[1]) or f"var{sorted(deco.get(a[1], []))}s{a[2]}"
            elif o in (43, 50): key[a[1]] = f"c{a[2]:08x}:{g(a[0])}"
            elif o in (41, 42, 46): key[a[1]] = f"c{o}:{g(a[0])}"
            elif o == 44: key[a[1]] = "(" + " ".join(g(x) for x in a[2:]) + ")"
            else: key[a[0]] = f"t{o}[" + " ".join(g(x) if o in (23, 24, 27, 28, 29, 30, 32, 33) and x in key else str(x) for x in a[1:]) + "]"
            if o == 30: key[a[0]] = "rec" + str(len(a))
            if not body: out.append(str(key.get(a[0] if o < 41 else a[1])))
            continue
        if o in (62,): out.append(f"store {g(a[0])} {g(a[1])}"); continue
        if o in (247, 249, 250, 246, 253, 252, 255, 56): out.append(f"{o}"); continue
        if o == 248: out.append("block"); continue
        num += 1; key[a[1]] = f"%{num}"
        ext = {12: 2, 87: 3, 88: 3}.get(o)
        out.append(f"%{num} = {o} " + " ".join(g(x) if x in key and not (o == 12 and k < 2) and not (o in (81, 79, 82) and k >= {81: 1, 79: 2, 82: 2}[o]) else f"#{x}" for k, x in enumerate(a[2:]) if not (o == 12 and k == 0)))
    return out
if __name__ == "__main__":
    a, b = (open(p, "rb").read() for p in sys.argv[1:3]); body = len(sys.argv) < 4
    print("\n".join(difflib.unified_diff(lines(a, body), lines(b, body), "dxc", "own", "", "", 1)))
