"""Every technique of the game's shader files with every set of defines the app hands it: its text, DXC's plain form (-fcgl) and its finished form.
Equal pairs of forms are kept once. `python3 make.py OUT.pickle` on a sandbox, beside libdxcompiler.so."""
import ctypes as C, hashlib, multiprocessing as M, os, pickle, re, sys
import keys
sys.path.insert(0, ".")
PROLOGUE = "#undef __has_include\n#undef __has_include_next\n#line 1\n"
class Guid(C.Structure): _fields_ = [("a", C.c_uint32), ("b", C.c_uint16), ("c", C.c_uint16), ("d", C.c_uint8 * 8)]
class Text(C.Structure): _fields_ = [("p", C.c_void_p), ("n", C.c_size_t), ("e", C.c_uint32)]
def guid(v): return Guid(v >> 96, v >> 80 & 0xffff, v >> 64 & 0xffff, (C.c_uint8 * 8)(*(v & 2**64 - 1).to_bytes(8, "big")))
def method(this, place, result, *types): return C.CFUNCTYPE(result, C.c_void_p, *types)(C.cast(this, C.POINTER(C.POINTER(C.c_void_p)))[0][place])
class Compiler:
    def __init__(self):
        self.lib = C.CDLL(os.environ.get("DXC", "./libdxcompiler.so")); out = C.c_void_p()
        c = guid(0x73e22d93_e6ce_47f3_b5bf_f0664f39c1b0); i = guid(0x228b4687_5a6a_4730_900c_9702b2203f54)
        assert self.lib.DxcCreateInstance(C.byref(c), C.byref(i), C.byref(out)) >= 0; self.this = out.value
    def __call__(self, text, words):
        data = text.encode(); held = C.create_string_buffer(data, len(data)); t = Text(C.addressof(held), len(data), 65001)
        args = (C.c_wchar_p * len(words))(*words); out = C.c_void_p(); r = guid(0x58346cda_dde7_4497_9461_6f87af5e0659)
        hr = method(self.this, 3, C.c_int32, C.c_void_p, C.c_void_p, C.c_uint32, C.c_void_p, C.c_void_p, C.c_void_p)(self.this, C.byref(t), args, len(words), None, C.byref(r), C.byref(out))
        if hr < 0: return b"", f"HRESULT {hr & 0xffffffff:08x}"
        res = out.value; status = C.c_int32(); method(res, 3, C.c_int32, C.c_void_p)(res, C.byref(status))
        b = self.blob(res, 4); e = self.blob(res, 5); method(res, 2, C.c_uint32)(res)
        return (b if status.value >= 0 else b""), e.decode("utf-8", "replace").rstrip("\0")
    def blob(self, res, place):
        out = C.c_void_p()
        if method(res, place, C.c_int32, C.c_void_p)(res, C.byref(out)) < 0 or not out.value: return b""
        p = method(out.value, 3, C.c_void_p)(out.value); n = method(out.value, 4, C.c_size_t)(out.value)
        data = C.string_at(p, n) if p and n else b""; method(out.value, 2, C.c_uint32)(out.value); return data
def words(text, stage):
    out = ["-spirv", "-fspv-target-env=vulkan1.0", "-fvk-use-dx-layout", "-HV", "2016", "-E", "main", "-T", f"{stage}_6_0", "effect.hlsl"]; odd = stage == "ps"
    for slot in re.findall(r"^cbuffer dx11_cb\d+ : register\(b(\d+)\)", text, re.M): out += ["-fvk-bind-register", f"b{slot}", "0", str(int(slot) * 2 + odd), "0"]
    for slot in re.findall(r"^Texture(?:2D|Cube) \w+_Texture : register\(t(\d+)\);", text, re.M):
        for r, g in (("t", "1"), ("s", "2")): out += ["-fvk-bind-register", f"{r}{slot}", "0", str(int(slot) * 2 + odd), g]
    return out
def one(job):
    global dxc
    if "dxc" not in globals(): dxc = Compiler()
    name, s, text = job; w = words(text, s); plain, why = dxc(PROLOGUE + text, w + ["-fcgl"]); done, why2 = dxc(PROLOGUE + text, w)
    return name, s, text, plain, done, why or why2
if __name__ == "__main__":
    jobs, seen = [], set(); files = sorted(p.name for p in (keys.GAME / "gfx/FX").glob("*.shader"))
    for path in [f"gfx/FX/{n}" for n in files] + ["gfx/models/supply/railroad.shader"]:
        p = keys.program(path)
        for t in p["techniques"]:
            for extra in keys.CHOICES:
                for q, e in ((p, ""), (keys.edit(p), " edited")) if (path, t["name"].lower()) in keys.EDITED else ((p, ""),):
                    for i, s in ((1, "vs"), (2, "ps")):
                        try: text = keys.hlsl(q, t, i, keys.GLOBALS + extra)
                        except KeyError as why: print("no entry", path, t["name"], why); continue
                        h = hashlib.sha256((s + text).encode()).digest()
                        if h not in seen: seen.add(h); jobs.append((f"{path.split('/')[-1]}:{t['name']}{e} {','.join(extra)}", s, text))
    print(len(jobs), "texts", flush=True); out, forms, failed = [], set(), {}
    with M.Pool(8) as pool:
        for row in pool.imap(one, jobs, 4):
            if not row[3] or not row[4]: failed.setdefault((row[0].split()[0], row[1]), row[5][:300]); continue
            k = (row[1], row[3], row[4])
            if k not in forms: forms.add(k); out.append(row[:5])
    for k, v in failed.items(): print("refused", k, v)
    print(len(out), "stages with forms of their own, plain", sum(len(r[3]) for r in out), "done", sum(len(r[4]) for r in out)); pickle.dump(out, open(sys.argv[1], "wb"))
