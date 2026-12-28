"""kept.py HELPER CACHE RECORDING GAME USER: whether what our recorder keeps of the game's files for the next recording is still there after the pass over finished recordings.

CACHE is what beside.py left with this HELPER (OUT-cache), RECORDING one of our recorder that is finished and has no looks yet. The pass (`recorder.after.treat`, a minute after every
game with the tray open) goes over a copy of the recording with a copy of the cache. The definitions that the writers asked for must be the same bytes behind it. Prints PASS or FAIL,
and the files before and behind.

Only behind `python tools/blood.py ticket game -- ..`, like beside.py: the helper is a battleplan-recorder.exe."""
import hashlib
import json
import pathlib
import shutil
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "tools" / "blood"))
import tickets
if "game" not in tickets.held():
    sys.exit("Only under the game's ticket: python tools/blood.py ticket game --why .. -- python parity/recorder-app/kept.py ..")
helper, cache, recording, game, user = str(pathlib.Path(sys.argv[1]).resolve()), pathlib.Path(sys.argv[2]).resolve(), *sys.argv[3:6]
work = cache.parent / f"{cache.name}-pass"
shutil.rmtree(work, ignore_errors=True)
work.mkdir()
shutil.copytree(cache, work / "cache")
shutil.copy(recording, work / "one.battleplan")


def kept():
    return {one.name: (one.stat().st_size, hashlib.sha256(one.read_bytes()).hexdigest()[:12]) for one in sorted((work / "cache").rglob("recording-definitions-*.bin"))}


before = kept()
installation = {"game_dir": game, "user_dir": user, "cache_dir": "\\\\?\\" + str(work / "cache"), "why": None}
order = {"treat": {"path": str(work / "one.battleplan"), "installation": installation, "is_whole": True}}
process = subprocess.Popen([helper, "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
process.stdin.write(json.dumps(order).encode() + b"\n")
process.stdin.flush()
told = None
for line in process.stdout:
    if line[:1] == b"\x01":
        told = json.loads(line[1:])
        break
process.stdin.close()
process.wait(60)
behind = kept()
print("the pass said", json.dumps(told)[:200])
for name in sorted({*before, *behind}):
    print(f"  {name}: {before.get(name)} -> {behind.get(name)}")
is_kept = bool(before) and all(behind.get(name) == own for name, own in before.items())
has_read = behind != before
print("PASS" if is_kept else "FAIL", "the definitions of the writers are as they were" if is_kept else "the pass wrote over the definitions that the next recording needs", "" if has_read else "(the pass read none of its own)")
sys.exit(0 if is_kept else 1)
