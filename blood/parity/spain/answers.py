"""The Rust app's exporter answers every dataset from two recordings of the same campaign:   python answers.py REFERENCE ONE OTHER WORK GAME USER 'RUN HOUR' ..

A dataset is left out of nothing: what one side answers and the other does not counts as a difference. Settings and caches of the exporter lie in WORK only."""
import hashlib, os, pathlib, shutil, subprocess, sys, time

reference, one, other, work, game, user, *hours = sys.argv[1:]
work = pathlib.Path(work).resolve()
shutil.rmtree(work, ignore_errors=True)
(work / "home").mkdir(parents=True)
(work / "hours.txt").write_text("\n".join(hours) + "\n")
env = dict(os.environ, LOCALAPPDATA=str(work / "home"), APPDATA=str(work / "home"), BATTLEPLAN_CACHE=str(work / "home"))


def ask(path, out):
    begun = time.monotonic()
    done = subprocess.run([reference, "answers", path, "--hours", "hours.txt", "--game", game, "--user", user, "--cache", "cache", "--threads", "6", "--out", out], cwd=work, env=env,
                          stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", errors="replace")
    print(f"{out}: exit {done.returncode} after {time.monotonic() - begun:.0f} s {'' if done.returncode == 0 else (done.stdout + done.stderr)[-1500:]}", flush=True)
    return {str(p.relative_to(work / out)): hashlib.sha256(p.read_bytes()).hexdigest() for p in (work / out).rglob("*") if p.is_file()}


ask(one, "warm")  # the exporter's list of what it looked up is shorter with a warm cache, so both sides get one
a, b = ask(one, "one"), ask(other, "other")
differ = sorted(name for name in a.keys() | b.keys() if a.get(name) != b.get(name))
print(f"{len(a)} and {len(b)} answers, {len(differ)} differ or are missing", differ[:12])
sys.exit(bool(differ) or not a)
