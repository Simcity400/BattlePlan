"""A torn last hour of fixture8, brought into a recording by both apps: the same hours, cell for cell. Then damage in the middle, ours alone.

    python torn.py first BYTES ..   damage in the first hour of a run, which holds whole tables: how long each app takes, and what ours keeps. The segment has
                                    120 hours of fixture8, and the later ones again and again until it has so many bytes: the search behind the damage
                                    has to end in the longest segment too"""
import pathlib, shutil, struct, sys, time
import rooms
rooms.sys.stdout.reconfigure(encoding="utf-8", errors="replace")
def records(data):
    at, out = 8, []
    while at < len(data):
        size = struct.unpack_from("<I", data, at + 1)[0] + 9
        out.append((data[at], at, size)); at += size
    return out
def first_hour(least):
    good = True
    for harm in ("cut", "page", "flip"):
        for who in ("r", "o"):
            room = f"first-{harm}-{who}"
            rooms.make("fixture8", room)
            path, *more = sorted(pathlib.Path(room).rglob("*.h4j"))[1:]
            for one in more: one.unlink()
            data = path.read_bytes(); hours = [one for one in records(data) if one[0] == 3][:120]
            data = data[:hours[-1][1] + hours[-1][2]]; later = data[hours[1][1]:]
            data = bytearray(data + later * ((max(least - len(data), 0) + len(later) - 1) // len(later)))
            _, at, size = hours[0]
            if harm == "cut": data = data[:at + size - 1]
            if harm == "page": data[at + size // 2:at + size // 2 + 4096] = bytes(4096)
            if harm == "flip": data[at + size // 2] ^= 1
            path.write_bytes(data)
            began = time.monotonic()
            answers = rooms.play(room, [("1", ["finish:recording"])], who)
            took = time.monotonic() - began
            kept = [one.read_bytes() == data for one in pathlib.Path(room).rglob("*.kept")]
            good = good and (who == "r" or kept == ([] if harm == "cut" else [True]) and not any("PROGRAM ENDED" in line for line in answers))
            print(f"{len(data):,} bytes, first hour of {size:,}, {harm}, {who}: {took:.2f} s, kept byte for byte {kept}", answers[-1][:200], flush=True)
            shutil.rmtree(room, ignore_errors=True)
    return good
if sys.argv[1:2] == ["first"]: sys.exit(0 if all([first_hour(int(least)) for least in sys.argv[2:]]) else 1)
good = True
for name in ("cut", "zeros", "hole", "flip"):
    said = {}
    for who in ("r", "o") if name != "flip" else ("o",):
        room = f"torn-{name}-{who}"
        rooms.make("fixture8", room)
        path = sorted(pathlib.Path(room).rglob("*.h4j"))[-1]
        data = bytearray(path.read_bytes()); hours = [one for one in records(data) if one[0] == 3]
        _, at, size = hours[60 if name == "flip" else -1]
        if name == "cut": data = data[:at + size // 2]
        if name == "zeros": data = data[:at + size]; data[at + size // 2:] = bytes(size - size // 2)
        if name == "hole": data = data[:at + size]; data[at + size // 4:at + size // 2] = bytes(size // 2 - size // 4)
        if name == "flip": data[at + size // 2] ^= 1
        path.write_bytes(data)
        began = time.monotonic()
        answers = rooms.play(room, [("1", ["finish:recording", "room"])], who)
        left = sorted(one.name for one in pathlib.Path(room).rglob("*.h4j*"))
        said[who] = (answers, rooms.run(rooms.RUST, "room", room), rooms.digests(rooms.recordings(room)[0]), left, time.monotonic() - began)
        print(name, who, "left", left, f"{said[who][4]:.1f} s")
        print("   ", [line[:260] for line in answers if "failed" in line or "  run " in line or " note " in line or " stop " in line])
        kept = [one for one in pathlib.Path(room).rglob("*.kept")]
        if name == "flip":
            good = good and [one.read_bytes() for one in kept] == [bytes(data)]
            print("    kept byte for byte:", good, rooms.run("r3.exe", "verify", rooms.recordings(room)[0].as_posix())[:2])
    if name != "flip":
        wrong = rooms.differing(rooms.without_532(said["o"][2]), rooms.without_532(said["r"][2])) + rooms.differing(said["o"][1], said["r"][1])
        good = good and not wrong and len(said["o"][2]) > 100
        print(f"{name}: {'DIFFERS' if wrong else '0 differ'}; {len(said['o'][2])} digests, {len(said['o'][1])} lines about the room")
        print("\n".join(wrong), end="\n" if wrong else "", flush=True)
sys.exit(0 if good else 1)
