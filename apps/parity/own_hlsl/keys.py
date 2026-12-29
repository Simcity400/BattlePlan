"""Which programs a saved shader cache of the Rust app holds: every technique of the game's shader files is put together as the app does it,
its cache key worked out, and the key looked up. Writes list.json: name, file, technique, defines of each program found."""
import hashlib, itertools, json, os, re, sys
from pathlib import Path

GAME = Path(os.environ.get("GAME", "game"))
ABI = b"pdxshader-14/dxc-1.9.0.5402-0d3ee6b55/hlsl2016/dx-layout/naga-30.0.1"
HEADER = "gfx/FX/defines_hlsl_dx11.fxh"
FILES = {}
INDEX = {p.relative_to(GAME).as_posix().lower(): p.relative_to(GAME).as_posix() for top in ("gfx/FX", "gfx/models/supply") for p in (GAME / top).rglob("*") if p.is_file()}


def read(path):
    key = re.sub(r"/+", "/", path.replace("\\", "/")).lower()
    if key not in FILES:
        file = GAME / INDEX.get(key, key)
        FILES[key] = file.read_bytes() if file.is_file() else None
    return FILES[key]


class Reader:
    def __init__(self, data): self.t, self.at = data.decode("utf-8"), 0

    def next(self):
        t, n = self.t, len(self.t)
        while self.at < n:
            c = t[self.at]
            if c in " \t\n\r\v\f": self.at += 1
            elif c in "#;!":
                while self.at < n and t[self.at] != "\n": self.at += 1
            else: break
        if self.at >= n: return ("end", "")
        c, start = t[self.at], self.at
        self.at += 1
        if c in "=<>{}(),": return ("mark", c)
        if c == '"':
            while self.at < n and t[self.at] != '"': self.at += 1
            self.at += 1
            return ("word", t[start + 1:self.at - 1])
        while self.at < n and t[self.at] not in ' \t\n\r\v\f=<>{}(),#;!"': self.at += 1
        word = t[start:self.at]
        if word == "[[":
            a = self.at
            while a < n and t[a] in " \t\r\v\f": a += 1
            if a < n and t[a] == "\n": a += 1
            end = t.find("]]", a)
            end = n if end < 0 else end
            self.at = min(end + 2, n)
            return ("code", t[a:end])
        return ("word", word)

    def word(self):
        while True:
            kind, text = self.next()
            if kind == "word": return text
            if kind == "end" or kind == "mark" and text == "}": return ""

    def words(self):
        out = []
        while word := self.word(): out.append(word)
        return out

    def code(self):
        kind, text = self.next()
        return text if kind == "code" else ""


def stage(): return {"samplers": [], "structs": [], "buffers": [], "code": "", "entries": []}


def declaration(r, key, s):
    if key == "samplers":
        while name := r.word():
            row = {"name": name, "index": 0, "type": "2d"}
            while k := r.word().lower():
                v = r.word().lower()
                row[k] = int(v) if k == "index" else v
            s["samplers"].append(row)
    elif key == "vertexstruct":
        name, body = r.word(), ""
        while kind := r.word():
            if kind.startswith("@"):
                body += f"#ifdef {r.word()}\n" if kind == "@ifdef" else f"#{kind[1:]}\n"
                continue
            member = r.word(); r.word(); body += f"{kind} {member} : {r.word()};\n"
        s["structs"].append((name, body))
    elif key == "constantbuffer":
        slot = int(r.word()); r.word(); w = r.words()
        s["buffers"].append((slot, "".join(f"{a} {b};\n" for a, b in zip(w[::2], w[1::2]))))
    elif key == "maincode":
        name = r.word(); s["entries"].append((name, r.code()))
    elif key == "code": s["code"] += r.code()


def parse(data):
    r, f = Reader(data), {"includes": [], "stages": [stage(), stage(), stage()], "techniques": []}
    while r.at < len(r.t):
        key = r.word().lower()
        if key == "includes": f["includes"] += r.words()
        elif key in ("vertexshader", "pixelshader"):
            while k := r.word().lower(): declaration(r, k, f["stages"][1 if key == "vertexshader" else 2])
        elif key == "effect":
            t = {"name": r.word(), "vertexshader": "", "pixelshader": "", "defines": []}
            while k := r.word().lower():
                t[k] = r.words() if k == "defines" else r.word()
            f["techniques"].append(t)
        elif key in ("blendstate", "depthstencilstate", "rasterizerstate"): r.words()
        elif key: declaration(r, key, f["stages"][0])
    return f


def program(effect):
    digest, seen, files = hashlib.sha256(), set(), []

    def load(path):
        data = read(path); p = path.encode()
        digest.update(len(p).to_bytes(8, "little") + p + bytes([data is not None]))
        if data is not None: digest.update(len(data).to_bytes(8, "little") + data)
        return data

    root_path = effect.replace(".lua", ".shader")
    data = load(root_path)
    if data is None: return None
    root = parse(data)

    def walk(name):
        path = "gfx/FX/" + name
        if path in seen: return
        seen.add(path)
        data = load(path)
        if data is None: return
        f = parse(data)
        for child in f["includes"]: walk(child)
        files.append((path, f))

    for name in root["includes"]: walk(name)
    files.append((root_path, root))
    header = load(HEADER).decode("utf-8")
    return {"identity": digest.digest(), "files": files, "techniques": root["techniques"], "header": header}


def hlsl(p, t, index, defines):
    out = f"#define {'VERTEX_SHADER' if index == 1 else 'PIXEL_SHADER'}\n" + "".join(f"#define {d}\n" for d in [*defines, *t["defines"]])
    source = lambda path, text: "\n#line 1 \"" + path.replace("\\", "/") + "\"\n" + text + "\n"
    out += source(HEADER, p["header"])
    for _, f in p["files"]:
        for s in f["stages"][index]["samplers"]:
            kind, n, i = "Cube" if s["type"] == "cube" else "2D", s["name"], s["index"]
            out += f"Texture{kind} {n}_Texture : register(t{i});\nSamplerState {n}_Sampler : register(s{i});\n#define {n} CreateSampler{kind}({n}_Texture, {n}_Sampler)\n"
    for g in (0, index):
        for _, f in p["files"]:
            for slot, body in f["stages"][g]["buffers"]: out += f"cbuffer dx11_cb{slot} : register(b{slot}) {{\n{body}\n}}\n"
    for g in (0, index):
        for _, f in p["files"]:
            for name, body in f["stages"][g]["structs"]: out += f"struct {name} {{\n{body}\n}};\n"
    for g in (0, index):
        for path, f in p["files"]: out += source(path, f["stages"][g]["code"])
    want = t["vertexshader" if index == 1 else "pixelshader"].lower()
    for g in (0, index):
        for path, f in p["files"]:
            for name, code in f["stages"][g]["entries"]:
                if name.lower() == want: return out + source(path, code)
    raise KeyError(want)


def edit(p):
    """viewer-gpu/src/zero_work.rs: three functions of the land and water shaders with the empty layers left out."""
    ours = {"gradient_border_multisample_alpha": (True, [(0, 21)]), "gradient_border_process_channel": (True, [(0, 45)]),
            "gradient_border_apply": (False, [(0, 25), (27, 28), (32, 33), "float vAlpha1 = 0.0f;\nif ( TranspA > 0.0f )\n{", 25, (28, 29),
                                              "}\nfloat vAlpha2 = 0.0f;\nif ( TranspB > 0.0f )\n{", 31, (33, 34), "}", (34, 43)])}
    out = {**p, "files": [(path, {**f, "stages": [dict(s) for s in f["stages"]]}) for path, f in p["files"]]}
    for name, (top, pieces) in ours.items():
        for index, (path, f) in itertools.product((0, 2), out["files"]):
            text = f["stages"][index]["code"]
            m = next((m for m in re.finditer(r"(?<![A-Za-z0-9_])" + name + r"\s*\(", text) if definition(text, m)), None)
            if m: break
        else: raise KeyError(name)
        a, b = definition(text, m)
        lines, made = text[a:b].split("\n"), []
        lines = [line[:-1] if line.endswith("\r") else line for line in lines]
        for piece in pieces:
            if isinstance(piece, tuple): made += lines[piece[0]:piece[1]]
            elif isinstance(piece, int): made.append(lines[piece].lstrip().removeprefix("float "))
            else: made.append(piece)
        new = "\n".join(made)
        f["stages"][index]["code"] = text[:a] + (new.replace("tex2D(", "tex2Dlod0(") if top else new) + text[b:]
    return out


def closing(text, at, opening, close):
    depth = 0
    for i in range(at, len(text)):
        if text[i] == opening: depth += 1
        elif text[i] == close:
            depth -= 1
            if depth == 0: return i + 1


def definition(text, m):
    end = closing(text, m.start() + len(re.match(r"\w+", m.group())[0]), "(", ")")
    if not end or not text[end:].lstrip().startswith("{"): return None
    return text.rfind("\n", 0, m.start()) + 1, closing(text, end, "{", "}")


def key(p, t, defines):
    h = hashlib.sha256(ABI + p["identity"])
    for index in (1, 2):
        text = hlsl(p, t, index, defines).encode()
        h.update(len(text).to_bytes(8, "little") + text)
    return h.hexdigest()


GLOBALS = ["MAP_SIZE_X 5632.000", "MAP_SIZE_Y 2048.000", "GRADIENT_BORDERS", "MAP_POW2_X 1.000", "MAP_POW2_Y 1.000", "FOW_POW2_X 1.000", "FOW_POW2_Y 1.000"]
CHOICES = [[], ["PDX_MESH_UV1"], ["LUMINANCE_SAMPLE_ALPHA"], ["HDR", "COLOR_LUT"], ["MASKING"], *([["ANIMATED", f"NUM_ANIMATIONS_{n}"] for n in range(1, 5)]),
           *([["MASKING", "ANIMATED", f"NUM_ANIMATIONS_{n}"] for n in range(1, 5)])]
EDITED = {("gfx/FX/pdxmap.shader", "terrain"): "4a1d9980beac2328aec9f7f4e0ff7b199b7755f21519b2096313d6f17f396d6b",
          ("gfx/FX/pdxwater.shader", "water"): "8ca6f998996e83389c41a38117acc41bddbc846afbf4bf0ae53186a39ec4ef5f"}


def everything():
    """Every program that could be in a cache: (key, file, technique, defines, edited, program)."""
    names = sorted(path.name for path in (GAME / "gfx/FX").glob("*.shader"))
    paths = [f"gfx{a}{b}{a}{n}" for a in ("/", "//", "\\", "\\\\") for b in ("FX", "fx") for n in names]
    paths += ["gfx/models/supply/railroad.shader"]
    for path in paths:
        try: p = program(path)
        except Exception as e: print("not read", path, repr(e)); continue
        for t in p["techniques"]:
            for extra in CHOICES:
                q, edited = p, False
                if p["identity"].hex() == EDITED.get((path, t["name"].lower())): q, edited = edit(p), True
                try: yield key(q, t, GLOBALS + extra), path, t, GLOBALS + extra, edited, q
                except KeyError: pass


if __name__ == "__main__":
    folders = [Path(a) for a in sys.argv[2:]]
    held = {f: {p.stem: p.stat().st_size for p in f.glob("*.bin")} for f in folders}
    found, texts = {}, Path(sys.argv[1])
    for k, path, t, defines, edited, p in everything():
        if any(k in h for h in held.values()) and k not in found:
            found[k] = {"file": path, "technique": t["name"], "vertex": t["vertexshader"], "pixel": t["pixelshader"], "own": t["defines"], "extra": defines[7:], "edited": edited}
            for index, stage_name in ((1, "vs"), (2, "ps")):
                (texts / f"{k[:12]}.{stage_name}.hlsl").write_bytes(hlsl(p, t, index, defines).encode())
    for f, h in held.items(): print(f, len(h), "programs,", sum(k in found for k in h), "named; not named:", [k[:12] for k in h if k not in found])
    json.dump(found, open(texts / "list.json", "w"), indent=1)
    for k, v in sorted(found.items(), key=lambda kv: (kv[1]["file"], kv[1]["technique"])): print(k[:12], v["file"], v["technique"], v["extra"], "edited" if v["edited"] else "", ["x" if k in h else "-" for h in held.values()])
