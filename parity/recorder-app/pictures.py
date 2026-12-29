"""pictures.py OURS RUST [--sheet OUT.png NAME ..]: holds the panel's pictures and spoken nodes of both programs against each other, case by case.
A pixel counts as another when a channel differs by more than NEAR: the two draw letters with different rasterizers (D3's comparison holds those)."""
import json
import pathlib
import sys

import numpy
from PIL import Image

NEAR = 24
# As many pixels may differ: egui sets a dot, a ring that turns or the last row of a flag a part of a pixel elsewhere.
FEW = 80
ours, rust = map(pathlib.Path, sys.argv[1:3])


def picture(folder, name):
    told = json.loads((folder / f"{name}.json").read_text(encoding="utf-8"))
    raw = folder / f"{name}.rgba"
    if raw.is_file():
        return numpy.frombuffer(raw.read_bytes(), "u1").reshape(told["height"], told["width"], 4)[..., :3], told
    return numpy.asarray(Image.open(folder / f"{name}.png").convert("RGB")), told


CONTROLS = {"button", "switch", "radioButton"}
SILENT = {"textRun", "genericContainer", "window", "pane", "scrollBar", "unknown", "other"}


def said(told):
    """What a reader can press, with its state, in no order (egui has none), and all words that it hears. Ours says two texts that stand beside each other as one, titles as headings,
    and a whole name or path where the panel shows a part of it."""
    small = lambda text: text[:1].lower() + text[1:]
    controls = sorted((small(node["role"]), node["name"], node.get("toggled"), node.get("disabled"), node.get("focused")) for node in told["nodes"] if small(node["role"]) in CONTROLS)
    words = {word for node in told["nodes"] if small(node["role"]) not in SILENT for text in (node["name"], node.get("value"), node.get("description")) for word in (text or "").replace(",", " ").replace(".", " ").replace("\\", " ").split()}
    return controls, words


if "--sheet" in sys.argv:
    at = sys.argv.index("--sheet")
    tiles = []
    for name in sys.argv[at + 2:]:
        pair = [picture(folder, name)[0] for folder in (rust, ours) if (folder / f"{name}.json").is_file()]
        height = max(one.shape[0] for one in pair)
        tiles.append(numpy.hstack([numpy.pad(one, ((0, height - one.shape[0]), (0, 8), (0, 0)), constant_values=255) for one in pair]))
    width = max(one.shape[1] for one in tiles)
    Image.fromarray(numpy.vstack([numpy.pad(one, ((0, 8), (0, width - one.shape[1]), (0, 0)), constant_values=255) for one in tiles]).astype("u1")).save(sys.argv[at + 1])
    sys.exit()
bad = 0
for path in sorted(rust.glob("*.json")):
    name = path.stem
    if not (ours / f"{name}.json").is_file():
        print(f"{name}: not drawn")
        bad += 1
        continue
    (a, ta), (b, tb) = picture(ours, name), picture(rust, name)
    wrong = []
    if a.shape != b.shape:
        wrong.append(f"size {a.shape[1]}x{a.shape[0]}, Rust {b.shape[1]}x{b.shape[0]}")
    else:
        off = (numpy.abs(a.astype("i2") - b) > NEAR).any(axis=2)
        if off.sum() > FEW:
            rows, columns = numpy.nonzero(off)
            wrong.append(f"{off.sum()} pixels, x {columns.min()}..{columns.max()}, y {rows.min()}..{rows.max()}")
    (mine, my_words), (theirs, their_words) = said(ta), said(tb)
    if mine != theirs:
        wrong.append(f"controls: only ours {[one for one in mine if one not in theirs][:4]}, only Rust {[one for one in theirs if one not in mine][:4]}")
    if their_words - my_words:
        wrong.append(f"words that ours doesn't say: {sorted(their_words - my_words)[:12]}")
    if wrong:
        bad += 1
        print(f"{name}: {'; '.join(wrong)}")
print(f"{bad} of {len(list(rust.glob('*.json')))} cases differ")
sys.exit(bad > 0)
