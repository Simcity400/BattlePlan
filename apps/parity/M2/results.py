"""Judge uk8's past naval battle icons in three live map views. See parity/M2.toml."""
import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools" / "blood"))
from alike import changed, pixels


# Rust centres at 1500 x 950. The last column accounts for run12 truncating
# the left edge of the page. A fixed build must match the original positions.
WORLD = [(779, 206, 0), (761, 245, 0), (832, 281, -1), (890, 247, 0),
         (925, 225, -1), (950, 224, -1), (1130, 417, -1), (613, 541, -1)]
NORTH = [(715, 287, -1)]
SOUTH = [(1198, 536, -1)]


def view(folder, name, camera):
    path = folder / name
    saved = json.loads(path.with_suffix(".json").read_text(encoding="utf-8"))
    report = saved["report"]
    shown = report["shown"]
    if (saved["camera"] != {"x": camera[0], "z": camera[1], "height": 1800}
            or shown["branch"] != 0 or shown["hour"]["hour"] != 60800060
            or shown["stale"] or report["modeShown"] != "default"
            or not report["loaded"] or report["waiting"]):
        sys.exit(f"{path}: wrong or unfinished view")
    on = pixels(path.with_suffix(".png").read_bytes())[:, :, :3]
    off = pixels((folder / f"{name}-off.png").read_bytes())[:, :, :3]
    if on.shape != (950, 1500, 3) or off.shape != on.shape:
        sys.exit(f"{path}: expected two 1500 x 950 colour pictures")
    return on, off


def compare(ours, rust, name, camera, centres, run12):
    actual, hidden = view(ours, name, camera)
    expected, background = view(rust, name, camera)
    faults = []

    def check(label, left, top, right, bottom, shift):
        dx = shift if run12 else 0
        here = (slice(top, bottom), slice(left + dx, right + dx))
        there = (slice(top, bottom), slice(left, right))
        if not changed(expected[there], background[there]).any():
            sys.exit(f"{name}: Rust reference has no marker at {label}")
        if not changed(actual[here], hidden[here]).any():
            faults.append(f"{name}: missing marker at {label}")
        elif changed(actual[here], expected[there]).any():
            faults.append(f"{name}: different marker at {label}")

    # Opaque interiors exclude the moving water behind the soft edges.
    for x, y, shift in centres:
        check(f"{x},{y}", x - 9, y - 9, x + 9, y + 9, shift)
    if name == "01-world":
        check("Channel overlap", 935, 217, 943, 231, -1)
        # The clipped rim is translucent. Its shadow darkens every channel
        # of the water underneath, which moves between captures.
        left = 709 if run12 else 710
        if not (expected[114, 710:720] < background[114, 710:720]).all():
            sys.exit("01-world: Rust reference lacks the northern rim")
        if not (actual[114, left:left + 10] < hidden[114, left:left + 10]).all():
            faults.append("01-world: missing northern rim")
    return faults


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ours", type=Path)
    parser.add_argument("rust", type=Path)
    parser.add_argument("--run12", action="store_true", help="use the old page origin")
    args = parser.parse_args()
    faults = compare(args.ours, args.rust, "01-world", (2700, 1100), WORLD, args.run12)
    faults += compare(args.ours, args.rust, "north", (2700, 1360), NORTH, args.run12)
    # In 01-world the mode picker covers the icon off East Africa.
    faults += compare(args.ours, args.rust, "south", (3040, 600), SOUTH, args.run12)
    if faults:
        sys.exit("\n".join(faults))
    print("uk8: 10 naval results agree, including the Channel overlap and the clipped northern rim")


if __name__ == "__main__":
    main()
