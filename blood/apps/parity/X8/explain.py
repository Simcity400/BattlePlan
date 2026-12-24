"""Shows where two WebP files of one case part, stage by stage and from the files alone: the plan (rectangles, times, blending), then the alpha
plane (alpha.py reads both), then the VP8 data (the reference program reads both: headers, probabilities, modes and levels of each macroblock).
With the program `watched` the C side's passes, scores and tokens of that macroblock are written beside it.
"""
import struct
import subprocess

from alpha import told
from ask import NoSuchMode, ask
from build import started

CLEAR_PIXEL_SIZE, CLEAR_PIXEL_BEGINS = 0x18, bytes.fromhex("300100")


def file_of(program, folder, line, name):
    """The file one program makes of one case, or None."""
    (folder / name).mkdir(parents=True, exist_ok=True)
    out = folder / name / "0.webp"
    out.unlink(missing_ok=True)
    (folder / f"{name}.cases").write_text(line + "\n", encoding="utf-8", newline="\n")
    subprocess.run([*started(program), "files", f"{name}.cases", name], cwd=folder, capture_output=True)
    return out.read_bytes() if out.exists() else None


def chunks(data, at=0):
    while at + 8 <= len(data):
        size = struct.unpack_from("<I", data, at + 4)[0]
        yield data[at:at + 4].decode("latin-1"), data[at + 8:at + 8 + size]
        at += 8 + size + (size & 1)


def opened(data):
    """What a file says about itself, and its pictures: (width, height, {chunk: bytes}). A single picture stands alone in the file."""
    if len(data) < 12:
        return [f"only {len(data)} bytes"], []
    said, pictures, alone, canvas = [f"{data[:4]!r} {data[8:12]!r}, the size it tells is {struct.unpack_from('<I', data, 4)[0]}"], [], {}, None
    for name, body in chunks(data, 12):
        if name == "VP8X":
            canvas = [int.from_bytes(body[k:k + 3], "little") + 1 for k in (4, 7)]
            said.append(f"VP8X: flags {body[0]:02x}, canvas {canvas[0]}x{canvas[1]}, rest {body[1:4].hex()}")
        elif name == "ANIM":
            said.append(f"ANIM: background {body[:4].hex()}, loops {int.from_bytes(body[4:6], 'little')}")
        elif name == "ANMF":
            x, y, width, height, time = (int.from_bytes(body[k:k + 3], "little") for k in range(0, 15, 3))
            inner = dict(chunks(body, 16))
            said.append(f"picture {len(pictures)}: {width + 1}x{height + 1} at {x * 2} {y * 2}, lasts {time}, {'replaces' if body[15] & 2 else 'blends'}, "
                        f"then {'cleared' if body[15] & 1 else 'stays'}, chunks {' '.join(inner)}")
            pictures.append((width + 1, height + 1, inner))
        else:
            alone[name] = body
    if alone:
        said.append(f"one picture without an animation, chunks {' '.join(alone)}")
        vp8 = alone.get("VP8 ", bytes(10))
        pictures.append((*(canvas or [int.from_bytes(vp8[k:k + 2], "little") & 0x3fff for k in (6, 8)]), alone))
    return said, pictures


def first_difference(ours, theirs):
    """The first line that differs, and how many do."""
    at = next((i for i, (a, b) in enumerate(zip(ours, theirs)) if a != b), min(len(ours), len(theirs)))
    return at, sum(a != b for a, b in zip(ours, theirs)) + abs(len(ours) - len(theirs))


def show(title, c, blood, count="lines"):
    at, many = first_difference(c, blood)

    def cut(lines, others):
        """The place where the two part, with a little before it."""
        line, other = (some[at] if at < len(some) else "(nothing more)" for some in (lines, others))
        start = max(0, first_difference(line, other)[0] - 60) if len(line) > 160 else 0
        return ("..." if start else "") + line[start:start + 200]

    print(f"    {title}: {many} of {max(len(c), len(blood))} {count} differ, the first is\n      C      {cut(c, blood)}\n      Blood  {cut(blood, c)}")
    return at


def blocks(reference, folder, data, name):
    (folder / f"{name}.vp8").write_bytes(data)
    subprocess.run([*started(reference), "blocks", f"{name}.vp8", f"{name}.txt"], cwd=folder, check=True)
    return (folder / f"{name}.txt").read_text(encoding="utf-8", errors="replace").splitlines()


def show_vp8(reference, watched, blood, folder, line, encoded, title, one, other):
    room = folder / "differ"
    in_c, in_blood = blocks(reference, room, one, "c"), blocks(reference, room, other, "blood")
    if in_c == in_blood:
        size = int.from_bytes(one[:3], "little") >> 5
        byte = first_difference(one, other)[0]
        part = "the head" if byte < 10 else f"partition 0, which ends at {10 + size}" if byte < 10 + size else "the partition of the tokens"
        print(f"    {title}: every mode and level is the same. Byte {byte} is the first that differs: {part}")
        return
    place = show(title, in_c, in_blood)
    found = next((i for i in range(place, min(len(in_c), len(in_blood))) if in_c[i].startswith("macroblock") and in_c[i] != in_blood[i]), None)
    if found is None:
        return
    x, y = in_c[found].split(":")[0].split()[1:]
    if found != place:
        show("  its first macroblock that differs", [in_c[found]], [in_blood[found]])
    if watched:
        traces = [room / "c.trace", room / "blood.trace"]
        for program, trace in zip((watched, blood), traces):
            trace.unlink(missing_ok=True)
            subprocess.run([*started(program), "trace", line, f"differ/{trace.name}", str(encoded), x, y], cwd=folder, capture_output=True)
        texts = [trace.read_text(encoding="utf-8").splitlines() if trace.exists() else None for trace in traces]
        if None not in texts:
            show("trace", *texts)
        print(f"      passes, scores and tokens of macroblock {x} {y} on the C side: {traces[0]}")


def explain(reference, blood, watched, folder, line):
    """One case, stage by stage, until the first one that differs."""
    room = folder / "differ"
    room.mkdir(exist_ok=True)
    c, ours = (file_of(program, room, line.replace("films/", "../films/"), name) for program, name in ((reference, "c"), (blood, "blood")))
    if c is None or ours is None:
        print("    one side has no file to look into")
        return
    if c == ours:
        print("    asked alone, both write the same file: what differs comes from the cases before, the number of threads or chance")
        return
    try:
        planes = [ask(program, "planes", folder, [line])[0][0].split("; ") for program in (reference, blood)]
        if planes[0] != planes[1]:
            show("planes (size and SHA-256 of Y, U, V and A of each picture that was encoded)", *planes, "pictures")
    except NoSuchMode:
        pass
    (said_c, pictures_c), (said_blood, pictures_blood) = opened(c), opened(ours)
    if said_c[1:] != said_blood[1:]:
        show("plan", said_c[1:], said_blood[1:])
    encoded = -1
    for at, ((width, height, one), (width_blood, height_blood, other)) in enumerate(zip(pictures_c, pictures_blood)):
        vp8 = one.get("VP8 ", b"")
        put_in_by_the_library = (width, height) == (1, 1) and len(vp8) == CLEAR_PIXEL_SIZE and vp8.startswith(CLEAR_PIXEL_BEGINS)
        encoded += not put_in_by_the_library
        if one == other:
            continue
        if "ALPH" in one and "ALPH" in other and one["ALPH"] != other["ALPH"]:
            show(f"alpha of picture {at}, {width}x{height}", told(one["ALPH"], width, height), told(other["ALPH"], width_blood, height_blood))
        if vp8 and "VP8 " in other and vp8 != other["VP8 "]:
            packed_again_as_a_whole = len(pictures_c) == 1 and "picture 0" not in said_c[-1] and ask(reference, "planes", folder, [line])[0][0].count(";")
            show_vp8(reference, watched, blood, folder, line, 1 if packed_again_as_a_whole else encoded, f"VP8 data of picture {at}, {width}x{height}", vp8, other["VP8 "])
        return
    if said_c == said_blood:
        show("bytes outside the pictures", [c.hex(" ")], [ours.hex(" ")])
