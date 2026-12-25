"""Kills the pass at many moments:   python kills.py PROGRAM MARKED WORK FROM TO COUNT GAME USER CACHE

MARKED is a recording of ours that needs the pass (`parity_spain mark`). After each kill the recording has to be the old one byte for byte, or the new one byte for
byte when the kill came behind the exchange, and the next pass has to go through over whatever was left."""
import hashlib, pathlib, shutil, subprocess, sys, time

program, marked, work, first, end, count, *content = sys.argv[1:]
first, end, count, work = int(first), int(end), int(count), pathlib.Path(work)
work.mkdir(parents=True, exist_ok=True)
start = [shutil.which("wine"), program] if sys.platform != "win32" else [program]
path, left = work / "killed.battleplan", work / "killed.tighten.tmp"


def digest(): return hashlib.sha256(path.read_bytes()).hexdigest()
def treat(): return subprocess.Popen([*start, "treat", str(path).replace("\\", "/"), *content], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def whole():
    out = treat().communicate()[0].decode(errors="replace")
    return out, digest()


shutil.copyfile(marked, path)
old = digest()
whole()  # with a cold cache
shutil.copyfile(marked, path)
begun = time.monotonic()
said, new = whole()
takes = time.monotonic() - begun
assert '"treated"' in said, said
stands, exchanged, over, remains = 0, 0, 0, 0
for i in range(first, end):
    shutil.copyfile(marked, path)
    running = treat()
    time.sleep(takes * (2 * i + 1) / (2 * count))
    was_running = running.poll() is None
    running.kill()
    running.communicate()
    now = digest()
    assert now in (old, new), f"kill {i}: the recording is neither the old nor the new one"
    if not was_running: over += 1
    elif now == old: stands += 1
    else: exchanged += 1
    remains += left.exists()
    said, now = whole()
    assert now == new and ('"treated"' in said or '"already"' in said), f"kill {i}: the next pass says {said}"
    assert not left.exists(), f"kill {i}: the next pass left something behind"
print(f"the pass takes {takes:.1f} s; kills {first} to {end - 1} of {count}: {stands} times the old recording stood, {exchanged} times the new one, {over} came after the end; "
      f"{remains} times an unfinished file was left, and every next pass went through to the same bytes")
