"""compare.py OURS.txt RUST.txt [LEAST_MB]: what both programs had on the graphics card at one still, as card_layer.c wrote it down: the images and buffers that lived when they were the
most, grouped by shape, largest difference first. Ends with 1 when ours has more than the Rust app."""
import collections, sys
F = {9: "R8", 13: "R8Uint", 37: "RGBA8", 43: "RGBA8s", 44: "BGRA8", 50: "BGRA8s", 70: "R16", 74: "R16Uint", 76: "R16F", 77: "RG8..", 83: "RG16F", 97: "RGBA16F", 98: "R32Uint", 100: "R32F", 109: "RGBA32F", 126: "D32", 129: "D24S8", 130: "D32S8", 133: "BC1", 134: "BC1s", 135: "BC2", 136: "BC2s", 137: "BC3", 138: "BC3s", 145: "BC7", 146: "BC7s"}

def read(path):
    live, now, best, most = {}, 0, {}, 0; pipes = collections.Counter()
    for row in open(path):
        w = row.split()
        if len(w) < 3: continue
        op, h = w[1], w[2]
        if op in ("+I", "+B"):
            size = int(w[3]); live[op[1] + h] = (size, (F.get(int(w[4]), w[4]), w[5], w[7], w[9]) if op == "+I" else None); now += size
            if now >= most: most, best = now, dict(live)
        elif op in ("-I", "-B"): now -= live.pop(op[1] + h, (0, None))[0]
        elif op == "+P": pipes[w[4]] += int(w[3])
    groups = collections.Counter(); counts = collections.Counter()
    for size, shape in best.values():
        # What lies in one buffer here lies in many there, so buffers are only told apart by their size.
        name = "buffers" if shape is None else f"{shape[0]} pictures" if shape[0][:2] == "BC" or size < 1.5e6 else f"{shape[0]} {shape[1]} mips {shape[2]} samples {shape[3]}"
        groups[name] += size; counts[name] += 1
    return most, groups, counts, pipes
least = float(sys.argv[3]) if len(sys.argv) > 3 else 1.0
(ours, a, na, pa), (rust, b, nb, pb) = read(sys.argv[1]), read(sys.argv[2])
print(f"{'':46} {'ours':>8} {'':5} {'Rust':>8}")
for name in sorted(set(a) | set(b), key=lambda n: b[n] - a[n]):
    if max(a[name], b[name]) >= least * 1e6: print(f"{name:46} {a[name]/1e6:8.1f} {na[name]:5} {b[name]/1e6:8.1f} {nb[name]:5}")
print(f"{'all together':46} {ours/1e6:8.1f} {sum(na.values()):5} {rust/1e6:8.1f} {sum(nb.values()):5}   pipelines {dict(pa)} and {dict(pb)}")
print("PASS" if ours <= rust else "FAIL: ours has more"); sys.exit(ours > rust)
