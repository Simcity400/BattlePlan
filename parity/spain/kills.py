"""Kills the pass at many moments:   python kills.py PROGRAM MARKED WORK FROM TO COUNT GAME USER CACHE

MARKED is a recording of ours that needs the pass (`parity_spain mark`). After each kill the recording has to open and to tell the same as MARKED in every cell at every hour, nothing may
lie beside it, and the next pass has to go through."""
import collections, pathlib, shutil, subprocess, sys, time

program, marked, work, first, end, count, *content = sys.argv[1:]
first, end, count, work = int(first), int(end), int(count), pathlib.Path(work)
work.mkdir(parents=True, exist_ok=True)
start = [shutil.which("wine"), program] if sys.platform != "win32" else [program]
path = work / "killed.battleplan"
beside = sorted(one.name for one in work.iterdir() if one != path)


def ask(*words):
    run = subprocess.run([*start, *map(str, words)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    out = run.stdout.decode(errors="replace").strip()
    assert run.returncode == 0, f"{words[0]}: {out}"
    return out


def fresh(): shutil.copyfile(marked, path)
def begin(): return subprocess.Popen([*start, "complete", str(path), *content], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


fresh()
ask("complete", path, *content)  # with a cold cache
fresh()
begun = time.monotonic()
said = ask("complete", path, *content)
takes = time.monotonic() - begun
assert '"completed"' in said, said
old, done, seen = pathlib.Path(marked).stat().st_size, path.stat().st_size, collections.Counter()
for i in range(first, end):
    fresh()
    running = begin()
    time.sleep(takes * (2 * i + 1) / (2 * count))
    was_running = running.poll() is None
    running.kill()
    running.communicate()
    length = path.stat().st_size
    seen["came after the end" if not was_running else "nothing written" if length == old else "packed" if length <= done else "something behind the old state"] += 1
    ask("same", marked, path)
    said = ask("complete", path, *content)
    assert '"completed"' in said or '"already"' in said, f"kill {i}: the next pass says {said}"
    ask("same", marked, path)
    assert '"already"' in ask("complete", path, *content) and path.stat().st_size < done * 1.01, f"kill {i}: {path.stat().st_size} bytes where {done} were due"
    assert sorted(one.name for one in work.iterdir() if one != path) == beside, f"kill {i}: something lies beside the recording"
print(f"the pass takes {takes:.1f} s; kills {first} to {end - 1} of {count}: {dict(seen)}; every cell was there after each of them, and every next pass went through", flush=True)
