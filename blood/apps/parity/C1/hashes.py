"""Compares the file of content hashes with the Rust app's (main from #2137 on, form 4): what each program reads anew, the
layers' digests, and every row of the files both leave. Each also goes on from a file that the other wrote.

usage: hashes.py --rust BUILD_DIR --work DIR --blood PROGRAM [--game GAME --mod MOD]
DIR/stacks comes from stacks.py. BUILD_DIR is target/release/build of a checkout of main."""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys

NAME = "content-hashes-v4.bin"
CRATES = ["content_reader_layers", "blake3"]


def rows(path):
    """Every row by its path: stamp and digest. Whether the file has one name only is Rust's to know."""
    if not path.is_file():
        return None
    data = path.read_bytes()
    assert data[:12] == b"BPCACHE\1" + struct.pack("<I", 4), path
    count, at, found = struct.unpack_from("<Q", data, 76)[0], 84, {}
    while at < len(data):
        length = struct.unpack_from("<I", data, at)[0]
        key = data[at + 4 : at + 4 + length].decode()
        at += 4 + length
        found[key] = (*struct.unpack_from("<5Q", data, at + 1), data[at + 41 : at + 73].hex())
        at += 73
    assert len(found) == count, path
    return found


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--blood", type=Path, required=True)
    parser.add_argument("--game", type=Path)
    parser.add_argument("--mod", type=Path)
    args = parser.parse_args()
    work = args.work.resolve() / "hashes"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    libraries = [x for folder in sorted(args.rust.glob("*/*/out")) for x in ("-L", f"dependency={folder.as_posix()}")]
    for name in CRATES:
        found = max(args.rust.glob(f"*/*/out/lib{name}-*.rlib"), key=lambda path: path.stat().st_mtime)
        libraries += ["--extern", f"{name}={found.as_posix()}"]
    (work / "args.txt").write_text("\n".join(libraries))
    rust = work / "hashes.exe"
    subprocess.run(["rustc", "+1.100.1", "--edition", "2024", "-C", "linker=lld-link", "-O", str(Path(__file__).with_name("hashes.rs")), f"@{work / 'args.txt'}", "-o", str(rust)], check=True)
    own = os.environ | {name: str(work / "data") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}

    # An installation of our own, because files in it change and go.
    game, player, mods = work / "game", work / "player", work / "mods"
    shutil.copytree(args.work / "stacks/game", game)
    for name in ("whole", "order_a", "order_b"):
        shutil.copytree(args.work / "stacks/mods" / name, mods / name)
    for name in ("stored.zip", "packed.zip"):
        shutil.copy(args.work / "stacks/mods" / name, mods / name)

    def enable(folder, names):
        (folder / "mod").mkdir(parents=True, exist_ok=True)
        (folder / "settings.txt").write_text('language="l_english"\n')
        (folder / "dlc_load.json").write_text('{"enabled_mods":[' + ",".join(f'"mod/{name}.mod"' for name in names) + '],"disabled_dlcs":[]}')

    enable(player, ["whole", "order_a", "order_b", "stored", "packed"])
    for name in ("whole", "order_a", "order_b"):
        (player / f"mod/{name}.mod").write_text(f'name="{name}"\npath="{(mods / name).as_posix()}"\n')
    for name in ("stored", "packed"):
        (player / f"mod/{name}.mod").write_text(f'name="{name}"\narchive="{(mods / name).as_posix()}.zip"\n')

    compared = different = 0

    def step(name, cases, compare_rows=True):
        """Runs both programs on the same cases, each in cache folders of its own, and compares what they say and leave."""
        nonlocal compared, different
        said = {}
        for who, program in (("rust", [rust, "gather"]), ("blood", [args.blood, "hashes"])):
            source, out = work / f"{name}.{who}.list", work / f"{name}.{who}.txt"
            source.write_text("".join(f"{g}\t{u}\t{(work / 'cache' / who / case).as_posix()}\t{how}\n" for case, g, u, how in cases).replace("\\", "/"), encoding="utf-8", newline="\n")
            subprocess.run([*program, source, out], check=True, env=own)
            said[who] = out.read_text(encoding="utf-8").splitlines()
        a, b = said["rust"], said["blood"]
        compared += max(len(a), len(b))
        wrong = [(x, y) for x, y in zip(a, b) if x != y] + [("", "")] * abs(len(a) - len(b))
        for case in dict.fromkeys(case for case, *_ in cases) if compare_rows else ():
            x, y = (rows(work / "cache" / who / case / NAME) for who in ("rust", "blood"))
            compared += len(x or {})
            wrong += [(key, (x or {}).get(key), (y or {}).get(key)) for key in sorted({*(x or {}), *(y or {})}) if (x or {}).get(key) != (y or {}).get(key)]
            # The lock file only tells that a program has saved: Rust saves once more what Blood wrote, to note which files have one name.
            left = [sorted(p.name for p in (work / "cache" / who / case).glob("*") if p.name != "content-hashes.lock") for who in ("rust", "blood")]
            wrong += [] if left[0] == left[1] else [left]
        different += len(wrong)
        print(f"{name}: {len(a)} lines, {len(wrong)} differ")
        for one in wrong[:6]:
            print("  ", *one, sep="\n     ")
        return a

    def folders(case):
        found = [work / "cache" / who / case for who in ("rust", "blood")]
        for folder in found:
            folder.mkdir(parents=True, exist_ok=True)
        return found

    def craft(lines, case):
        (work / "rows.txt").write_text("".join("\t".join(map(str, line)) + "\n" for line in lines), encoding="utf-8", newline="\n")
        for folder in folders(case):
            subprocess.run([rust, "craft", work / "rows.txt", folder / NAME], check=True, env=own)

    # A folder stands where the file belongs: it can't be saved. And the files of earlier versions go.
    for folder in folders("blocked"):
        (folder / NAME).mkdir()
    for folder in folders("earlier"):
        for name in ("content-hashes-v1.json", "content-hashes-v2.bin", "content-hashes-v3.bin", "something-else.bin"):
            (folder / name).write_bytes(b"earlier")
    folders("held")
    for line in step("new", [(case, game, player, how) for case, how in (("fresh", "once"), ("fresh", "once"), ("earlier", "once"), ("held", "held"), ("held", "once"), ("blocked", "once"))]):
        if line.startswith("files"):
            print("   ", line)

    # Each goes on from the other's file, and from files with a damaged byte, a cut, a tail, a row twice, a wrong flag.
    theirs = {who: (work / "cache" / who / "fresh" / NAME).read_bytes() for who in ("rust", "blood")}
    cases = ["swapped"]
    for folder, data in zip(folders("swapped"), (theirs["blood"], theirs["rust"])):
        (folder / NAME).write_bytes(data)
    whole = theirs["rust"]
    for at in (0, 7, 8, 12, 43, 44, 75, 76, 84, 88, len(whole) // 2, len(whole) - 1):
        cases.append(f"flipped-{at}")
        for folder in folders(cases[-1]):
            (folder / NAME).write_bytes(whole[:at] + bytes([whole[at] ^ 1]) + whole[at + 1 :])
    for name, data in (("cut", whole[:-1]), ("head", whole[:76]), ("empty", b""), ("tail", whole + b"\0")):
        cases.append(name)
        for folder in folders(name):
            (folder / NAME).write_bytes(data)
    held = [(key.replace("\0", "|"), 1, *words, digest) for key, (*words, digest) in rows(work / "cache/rust/fresh" / NAME).items()]
    for name, lines in (("twice", held + held[:1]), ("flag", [(held[0][0], 2, *held[0][2:])] + held[1:]), ("two-names", [(row[0], 0, *row[2:]) for row in held])):
        cases.append(name)
        craft(lines, name)
    # A wrong digest is believed as long as the stamp fits, and no longer: that is what the stamp is for.
    lie = "ab" * 32
    craft([(*row[:7], lie) for row in held], "believed")
    for at, name in enumerate(("length", "volume", "identity", "modified", "changed")):
        craft([(*row[: 2 + at], row[2 + at] + 1, *row[3 + at : 7], lie) for row in held], name)
        cases.append(name)
    step("found", [(case, game, player, "once") for case in [*cases, "believed"]])

    # A file changes and keeps its length and date; an archive changes; a mod is taken away. On a drive that isn't there everything stays.
    for case in ("changed", "uninstalled"):
        for folder in folders(case):
            (folder / NAME).write_bytes(whole)
    def as_before(file, write):
        date, size = file.stat().st_mtime_ns, file.stat().st_size
        write(file)
        os.utime(file, ns=(date, date))
        assert (file.stat().st_mtime_ns, file.stat().st_size) == (date, size)

    def moved_over(file):
        file.with_suffix(".other").write_text("y")
        file.with_suffix(".other").replace(file)

    as_before(mods / "order_a/common/shared.txt", lambda file: file.write_text("z"))
    as_before(mods / "order_b/common/shared.txt", moved_over)
    os.link(mods / "order_b/common/ideas/b.txt", work / "another-name.txt")
    as_before(work / "another-name.txt", lambda file: file.write_text("x"))
    os.utime(mods / "stored.zip")
    os.utime(mods / "whole/common/ideas/new.txt", ns=(-8_500_000_000 * 10**9, -8_500_000_000 * 10**9))
    for line in step("changed", [("changed", game, player, "once"), ("changed", game, player, "once")]):
        if line.startswith("files"):
            print("   ", line)
    # Before 1677 Blood knows no dates: such a file counts by its other marks, and its row reads otherwise than Rust's.
    subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Item -LiteralPath '{mods / 'whole/common/ideas/new.txt'}').LastWriteTimeUtc = [DateTime]::FromFileTimeUtc(10000000)"], check=True)
    for line in step("impossible date", [("changed", game, player, "once"), ("changed", game, player, "once")], compare_rows=False):
        if line.startswith("files"):
            print("   ", line)
    shutil.rmtree(mods / "whole")
    enable(player, ["order_a", "order_b", "stored"])
    gone = [(key, 1, 1, 2, 3, 4, 5, "cd" * 32) for key in (r"\\?\Q:\gone\a.txt", r"\\?\UNC\nobody\share\gone\a.txt", rf"\\?\{mods}\never\a.txt", rf"\\?\{mods}\order_a\common\was.txt", rf"archive-record-digest-2|\\?\{mods}\never\a.zip|common/a.txt", rf"archive-record-digest-2|\\?\Q:\gone\a.zip|common/a.txt")]
    craft(held + gone, "uninstalled")
    step("uninstalled", [("uninstalled", game, player, "once")])
    kept = rows(work / "cache/rust/uninstalled" / NAME)
    print(f"    of {len(held) + len(gone)} rows {len(kept)} stay, {sum('gone' in key for key in kept)} of them on drives that aren't there")

    if args.game:
        vanilla, campaign = args.work / "stacks/vanilla", args.work / "stacks/campaign"
        for line in step("game", [("game", args.game, vanilla, "once"), ("game", args.game, campaign, "once"), ("game", args.game, vanilla, "once")]):
            if line.startswith("files"):
                print("   ", line)
    print(f"hashes: {different} of {compared} lines and rows differ")
    raise SystemExit(1 if different else 0)


main()
