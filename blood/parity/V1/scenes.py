"""python scenes.py RUST OURS FOLDER [NAME ..]: plays the scenes of FOLDER (blood/pkg/derived/scenes) with both programs. RUST writes NAME.told,
what the unit tests expect, and a case that OURS answers too. Ends with 1 when the answers differ. WINE=wine in front runs Windows
programs on Linux."""
import os, pathlib, subprocess, sys

rust, ours, folder = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
wine = os.environ.get("WINE", "").split()
names = sys.argv[4:] or sorted(path.stem for path in folder.glob("*.scene"))
bad = 0


def run(*words):
    try:
        said = subprocess.run([*wine, *words], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60)
    except subprocess.TimeoutExpired:
        return f"{words[0]} {words[1]} did not end in a minute"
    return "" if said.returncode == 0 else (said.stdout + said.stderr).strip()[-600:]


for name in names:
    at = str(folder / name)
    why = run(rust, "scene", at + ".scene", name + ".case", at + ".told") or run(rust, "answer", name + ".case", name + ".rust") or run(ours, "answer", name + ".case", name + ".ours")
    if why:
        print(f"{name}: {why}")
        bad += 1
        continue
    told = pathlib.Path(at + ".told")
    told.write_bytes(told.read_bytes().replace(b"\r", b""))
    a, b = (pathlib.Path(name + end).read_text("utf-8", "replace").split("\n") for end in (".rust", ".ours"))
    differ = [(x, y) for x, y in zip(a, b) if x != y] + ([("lines", (len(a), len(b)))] if len(a) != len(b) else [])
    bad += bool(differ)
    print(f"{name}: {len(told.read_text('utf-8').splitlines())} lines told, {len(a) - 1} answers, {len(differ)} differ")
    for pair in differ[:4]:
        print("   rust %s\n   ours %s" % pair)
print(f"{len(names)} scenes, {bad} differ")
sys.exit(1 if bad else 0)
