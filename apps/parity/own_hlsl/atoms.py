"""Every operator and function of the language by every pair of kinds of number, each alone in a stage, bare and where its type shows: halved, beside a
written number, called and stored. `python atoms.py [own.exe] [WORD ..]`, with words only what holds one of them. What differs is a fault."""
import collections, multiprocessing as M, multiprocessing.pool as T, struct, subprocess, sys
import make, ours
HEAD = "cbuffer dx11_cb1 : register(b1) { int k1; int2 k2; uint w1; uint2 w2; bool q1; bool2 q2; float u1; float2 u2; }\nstatic const float C1 = 0.25f;\nfloat kind( bool a ) { return 1; }\nfloat kind( int a ) { return 2; }\nfloat kind( uint a ) { return 3; }\nfloat kind( float a ) { return 4; }\n"
LEAVES = ("k1", "w1", "q1", "u1", "3", "0.1", "(0.3 + 0.1)", "(1.0/3.0)", "(2 - 7)", "(-0)", "true", "3u", "0.7f", "C1", "k2", "w2", "q2", "u2")
NEAR = ("k1", "w1", "q1", "u1", "3", "0.1", "(1.0/3.0)", "(-0)", "k2", "q2", "u2")
ONE = ("(-{})", "(!{})", "((int){})", "((uint){})", "((bool){})", "((float){})", *(f"{f}({{}})" for f in "saturate abs floor ceil frac round trunc sqrt sin exp any all length normalize ddx".split()), "(-(-{}))", "(!(!{}))")
TWO = (*(f"({{}} {o} {{}})" for o in "+ - * / % < > <= >= == != && ||".split()), *(f"{f}({{}}, {{}})" for f in "min max mul dot pow step fmod atan2 distance".split()))
THREE = ("(q1 ? {} : {})", "(k1 ? {} : {})", "(true ? {} : {})", "(0.1 ? {} : {})", "(3u ? {} : {})", "(0u ? {} : {})", "(0.7f ? {} : {})", "(1 < 2 ? {} : {})", "(C1 > 0.1 ? {} : {})", "(C1 ? {} : {})", "((bool)3 ? {} : {})", "(!0u ? {} : {})", "(1u < 2 && true ? {} : {})", "(saturate(3) ? {} : {})", "(-1 ? {} : {})", "(q2 ? {} : {})", "(u2 ? {} : {})", "lerp({}, {}, u1)", "lerp({}, {}, 0.1)", "lerp(0.1, {}, {})", "clamp({}, 0, {})", "clamp({}, {}, 0.1)", "clamp(2, {}, {})", "smoothstep(0.1, {}, {})", "smoothstep({}, 3, {})")
AROUND = ("{}", "(true ? {} : 0.1)", "(3u ? 0.1 : {})", "({} / 2)", "(1e-3 + {})", "({} * 0.1 * u1)", "(-{})", "(q1 ? {} : 0.3)", "max({}, 0.1)", "kind({})")
def stages(words):
    for e, own in [*((e, (a,)) for e in ONE for a in LEAVES), *((e, (a, b)) for e in TWO for a in LEAVES for b in LEAVES), *((e, (a, b)) for e in THREE for a in NEAR for b in NEAR)]:
        n = 2 if any(x[1] == "2" for x in own if len(x) == 2) or "q2" in e or "u2" in e else 1; text = e.format(*own)
        if words and not any(w in text for w in words): continue
        single = n == 1 or e.startswith(("any", "all", "length", "dot", "mul", "distance"))
        for k, around in enumerate(AROUND):
            if around.startswith("kind") and not single: continue
            to = "float" if n == 1 or around.startswith("kind") else "float2"
            yield (e, own, around), f"{HEAD}float4 main() : SV_TARGET {{ {to} r = {around.format(text)}; return r{'.xxxx' if to == 'float' else '.xyxy'}; }}\n"
def said(text):
    global dxc
    if "dxc" not in globals(): dxc = make.Compiler()
    return dxc(make.PROLOGUE + text, make.words(text, "ps"))
def send(pipe, own):
    for text in own: pipe.send(said(text))
def several(own):
    """DXC falls over some of them and takes its process with it, so another one goes on behind."""
    out = []
    while len(out) < len(own):
        here, there = M.Pipe(False); p = M.Process(target=send, args=(there, own[len(out):])); p.start(); there.close()
        try:
            while True: out.append(here.recv())
        except EOFError: p.join()
        if len(out) < len(own): out.append((b"", "DXC falls over it"))
    return out
if __name__ == "__main__":
    exe = sys.argv[1] if len(sys.argv) > 1 else "./own.exe"; keys, texts = zip(*stages(sys.argv[2:])); step = len(texts) // 32 + 1
    with T.ThreadPool(8) as pool: right = sum(pool.map(several, [texts[k:k + step] for k in range(0, len(texts), step)], 1), [])
    whole = [(make.PROLOGUE + t).encode() for t in texts]; open("atoms.bin", "wb").write(b"".join(struct.pack("<BI", 1, len(t)) + t for t in whole)); subprocess.run([exe, "atoms.bin", "atoms.out", "1"], check=True, stdout=subprocess.DEVNULL)
    d = open("atoms.out", "rb").read(); at = 0; jobs = []; c = collections.Counter(); show = collections.defaultdict(list); refused = collections.defaultdict(list); looser = collections.Counter()
    for key, (done, why) in zip(keys, right):
        ok, n = struct.unpack_from("<BI", d, at); own = d[at + 5:at + 5 + n]; at += 5 + n
        if ok and done: jobs.append((key, "ps", done, (1, own)))
        elif ok: c["ours reads what DXC refuses"] += 1; looser[(key[0], next((l.split("error: ")[-1] for l in why.split("\n") if "error" in l), why)[:60])] += 1
        else: c["ours refuses" if done else "both refuse"] += 1; done and refused[(key[0], own.decode().split(": ", 1)[-1])].append(" ".join(key[1]))
    with M.Pool(8) as pool: out = pool.map(ours.one, jobs, 64)
    for key, _, why in out: c["equal" if why == "equal" else "DIFFERENT"] += 1; why == "equal" or show[(key[0], key[2])].append((" ".join(key[1]), why[:110]))
    print(len(keys), dict(c))
    for k, v in show.items(): print("DIFFERENT", *k, len(v), "|", "; ".join(a for a, _ in v[:40]), "|", v[0][1])
    for k, v in refused.items(): print("refused", *k, len(v), "|", ", ".join(sorted(set(v))[:12]))
    for k, v in looser.items(): print("looser", *k, v)
