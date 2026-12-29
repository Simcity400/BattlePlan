"""How opening, reading, listing and closing behave while the drive of a recording stalls, fails, goes away and comes back.

    python3 run.py stall EXE RECORDING [--rounds N]         Linux: on a drive of our own (stalling_share.py). For Boat:
        python scripts/boat-run.py --send EXE run.py stalling_share.py -- "python3 run.py stall ./EXE reference/inputs/fixture8.battleplan"
    python3 run.py opening EXE RECORDING                    Linux: the drive pauses once, before each question of a campaign's opening in turn
    python run.py share EXE RECORDING \\\\SERVER\\SHARE\\FOLDER [--rounds N]   Windows: a share under a letter of its own, taken away and given back
    python run.py relay EXE RECORDING \\\\SERVER\\SHARE\\FOLDER              Windows: a share behind a relay of our own that stops passing bytes on
    python run.py bench EXE RUST_CLI RECORDING ..           `dev sizes` in pairs: ours beside the Rust app's

No answer may take longer than LIMIT_MS, a refusal has to say what it is, and after the drive came back everything has to be as it was."""
import argparse
import os
import pathlib
import re
import select
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time

LIMIT_MS = 2400    # 2 s for a question to an open file, and what starting a thread takes on a full machine
NAMED_MS = 16400   # 16 s for one that is asked by name
AT_ONCE_MS = 100
HERE = pathlib.Path(__file__).resolve().parent


class Program:
    def __init__(self, exe, path):
        self.run = subprocess.Popen([str(exe), *(["bare"] if asked.bare else ["hasty"] if asked.what == "opening" else []), str(path)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
        self.first = self.run.stdout.readline().strip()

    def ask(self, line):
        self.run.stdin.write(line + "\n")
        self.run.stdin.flush()
        waiting = threading.Timer(30, lambda: (print(f"{line}: no answer after 30 s", flush=True), os._exit(1)))
        waiting.start()
        told = self.run.stdout.readline().strip()
        waiting.cancel()
        if not told:
            raise SystemExit(f"the program ended at '{line}' with {self.run.wait()}")
        return told, int(re.search(r"us=(\d+)$", told)[1]) / 1000

    def threads(self):
        """What each of its threads waits for (Linux)."""
        told = []
        for thread in pathlib.Path(f"/proc/{self.run.pid}/task").glob("*"):
            stack = subprocess.run(["sudo", "-n", "cat", thread / "stack"], capture_output=True, text=True).stdout.split("\n")
            told.append(" < ".join(line.split()[-1].split("+")[0] for line in stack[:7] if line))
        return " | ".join(told)

    def quit(self):
        began = time.monotonic()
        self.run.stdin.write("quit\n")
        self.run.stdin.flush()
        self.run.stdin.close()
        try:
            code = self.run.wait(timeout=20)
        except subprocess.TimeoutExpired:
            code = "it does not end: " + self.threads()
            self.run.kill()
        return code, (time.monotonic() - began) * 1000


faults, longest = [], {}


def must(program, line, wanted, limit=None):
    limit = limit or (LIMIT_MS if line.startswith("read") else NAMED_MS)
    told, ms = program.ask(line)
    word = line.split()[0]
    longest[word] = max(longest.get(word, 0), ms)
    if not re.search(wanted, told) or ms > limit:
        faults.append(f"{line}: wanted /{wanted}/ within {limit} ms: {told}")
    return told


def until(program, line, wanted, seconds):
    """What was refused has to come right by itself, whoever asks."""
    end = time.monotonic() + seconds
    while True:
        told, _ = program.ask(line)
        if re.search(wanted, told):
            return
        if time.monotonic() > end:
            faults.append(f"{line}: still not /{wanted}/ after {seconds} s: {told}")
            return
        time.sleep(0.05)


SILENT = "unreadable: .*answer"


def stall(exe, recording, rounds):
    room = pathlib.Path(tempfile.mkdtemp(prefix="stall-"))
    source, mount, control = (room / name for name in ("source", "mount", "control"))
    for folder in (source, mount, control):
        folder.mkdir()
    shutil.copyfile(recording, source / "a.battleplan")
    path = mount / "a.battleplan"

    def serve():
        server = subprocess.Popen([sys.executable, str(HERE / "stalling_share.py"), str(source), str(mount), str(control)], stdout=subprocess.PIPE, text=True)
        assert server.stdout.readline().strip() == "serving"
        return server

    def leave(server):
        subprocess.run(["fusermount3", "-uz", str(mount)], check=True)
        server.kill()
        server.wait()

    server = serve()
    try:
        for turn in range(rounds):
            program = Program(exe, path)
            if program.first != "ready false":
                raise SystemExit(f"the drive is taken for one of this computer: {program.first}")
            must(program, "open", "open ok")
            whole = must(program, "read 1", "read ok hour").split(" us=")[0]
            must(program, "list", f"list ok files={turn + 1}")
            # It stalls: the first question waits its time, all others are refused at once, whatever they ask.
            (control / "stall").touch()
            must(program, "read 2", SILENT)
            for line, wanted in (("read 3", SILENT), ("list", "refused system: .*(timed out|answer)"), ("about", "refused system"), ("name", "refused system"), ("folder", "refused system"), ("small", "refused system"), ("open", "refused .*answer")):
                must(program, line, wanted, AT_ONCE_MS)
            must(program, "close", "close ok", AT_ONCE_MS)
            # It answers again: a new file lies there by now, and nobody may get the listing from before.
            shutil.copyfile(recording, source / f"b{turn}.battleplan")
            (control / "stall").unlink()
            until(program, "list", f"ok files={turn + 2}", 5)
            until(program, "open", "open ok", 5)
            must(program, "name", f"name ok name={re.escape(str(mount))} us")
            must(program, "folder", "folder ok")
            must(program, "small", f"small ok length={path.stat().st_size} us")
            if must(program, "read 1", "read ok hour").split(" us=")[0] != whole:
                faults.append("another answer after the stall")
            # Every question fails, and then none any more: the open recording goes on.
            (control / "fail").touch()
            must(program, "read 4", "refused unreadable")
            must(program, "read 4", "refused unreadable", AT_ONCE_MS)
            (control / "fail").unlink()
            must(program, "read 4", "read ok")
            # The drive goes and comes back while the recording is open.
            leave(server)
            must(program, "read 5", "refused unreadable")
            must(program, "list", "refused|files=0")
            server = serve()
            until(program, "read 5", "read ok", 5)
            until(program, "list", f"ok files={turn + 2}", 5)
            # The recorder's own first questions, each to a drive that has just stopped.
            for line in ("name", "folder"):
                (control / "stall").touch()
                must(program, line, "refused system")
                (control / "stall").unlink()
                until(program, line, f"{line} ok", 5)
            # Opening while it stalls, and ending the program while a call still hangs.
            (control / "stall").touch()
            must(program, "open", "refused .*answer")
            code, ms = program.quit()
            longest["quit"] = max(longest.get("quit", 0), ms)
            if code or ms > 1000:
                faults.append(f"quit while a call hangs: {code} after {ms:.0f} ms")
            (control / "stall").unlink()
    finally:
        (control / "stall").unlink(missing_ok=True)
        leave(server)
        shutil.rmtree(room, ignore_errors=True)


def opening(exe, recording):
    """Whichever question of the opening waits too long: the campaign is the right one or refused, and right once the drive answers."""
    room = pathlib.Path(tempfile.mkdtemp(prefix="opening-"))
    source, mount, control = (room / name for name in ("source", "mount", "control"))
    for folder in (source, mount, control):
        folder.mkdir()
    shutil.copyfile(recording, source / "a.battleplan")
    server = subprocess.Popen([sys.executable, str(HERE / "stalling_share.py"), str(source), str(mount), str(control)], stdout=subprocess.PIPE, text=True)
    assert server.stdout.readline().strip() == "serving"
    without_time = lambda told: told.split(" us=")[0]
    counts = {"right": 0, "refused": 0, "wrong": 0}
    try:
        program = Program(exe, mount / "a.battleplan")
        right = without_time(program.ask("start")[0])
        if not right.startswith("start ok") or "=true" not in right or not re.search(r"player=\d", right):
            raise SystemExit(f"nothing can be seen in this recording: {right}")
        print(right)
        for after in range(400):
            (control / "pause.new").write_text(f"{after} 0.35")
            (control / "pause.new").rename(control / "pause")
            told = without_time(program.ask("start")[0])
            if (control / "pause").exists():
                break    # it was over before
            kind = "refused" if told.startswith("start refused") else "right" if told == right else "wrong"
            counts[kind] += 1
            if kind == "wrong":
                faults.append(f"paused after {after} questions: {told}")
            until(program, "start", re.escape(right), 10)
        else:
            faults.append("the opening never came to its end")
        print(f"paused at {sum(counts.values())} questions: {counts}")
        if not counts["refused"]:
            faults.append("no pause ever met the opening")
        program.quit()
    finally:
        subprocess.run(["fusermount3", "-uz", str(mount)], check=True)
        server.kill()
        server.wait()
        shutil.rmtree(room, ignore_errors=True)


def share(exe, recording, place, rounds):
    letter = next(f"{one}:" for one in "ZYXWVUTSRQPONM" if not os.path.exists(f"{one}:\\") and subprocess.run(["net", "use", f"{one}:"], capture_output=True).returncode)
    use = lambda *words: subprocess.run(["net", "use", letter, *words], capture_output=True, text=True, check=True)
    use(place, "/persistent:no")
    try:
        program = Program(exe, f"{letter}\\{recording}")
        if program.first != "ready false":
            raise SystemExit(f"the share is taken for a drive of this computer: {program.first}")
        for turn in range(rounds):
            must(program, "open", "open ok")
            whole = must(program, "read 1", "read ok hour").split(" us=")[0]
            use("/delete", "/y")
            must(program, f"read {turn % 20 + 2}", "refused unreadable")
            must(program, "list", "list refused")
            must(program, "open", "refused")
            use(place, "/persistent:no")
            until(program, "read 1", re.escape(whole), 5)
            until(program, "list", "ok files=[1-9]", 5)
        code, ms = program.quit()
        longest["quit"] = ms
        if code:
            faults.append(f"quit: {code}")
    finally:
        subprocess.run(["net", "use", letter, "/delete", "/y"], capture_output=True)


class Relay:
    """Stands between Windows and a file server and passes bytes on, until it is told to hold them back."""

    def __init__(self, server):
        self.server, self.holds, self.pairs = server, False, {}
        self.door = socket.create_server(("127.0.0.1", 0))
        self.port = self.door.getsockname()[1]
        threading.Thread(target=self.work, daemon=True).start()

    def work(self):
        while True:
            if self.holds:
                time.sleep(0.01)
                continue
            for one in select.select([self.door, *self.pairs], [], [], 0.05)[0]:
                if one is self.door:
                    came = self.door.accept()[0]
                    there = socket.create_connection((self.server, 445))
                    self.pairs[came], self.pairs[there] = there, came
                    continue
                if one not in self.pairs:
                    continue
                other = self.pairs[one]
                try:
                    got = one.recv(1 << 20)
                    if got:
                        other.sendall(got)
                        continue
                except OSError:
                    pass
                for end in (one, other):
                    self.pairs.pop(end, None)
                    end.close()


def relay(exe, recording, place, rounds):
    letter = next(f"{one}:" for one in "ZYXWVUTSRQPONM" if not os.path.exists(f"{one}:\\") and subprocess.run(["net", "use", f"{one}:"], capture_output=True).returncode)
    _, _, server, name, *folders = place.split("\\")
    between = Relay(server)
    subprocess.run(["net", "use", letter, f"\\\\127.0.0.1\\{name}", f"/TCPPORT:{between.port}", "/persistent:no"], capture_output=True, text=True, check=True)
    try:
        program = Program(exe, "\\".join([letter, *folders, recording]))
        if program.first != "ready false":
            raise SystemExit(f"the share is taken for a drive of this computer: {program.first}")
        # Each of the recorder's own questions is the first one to a share that has just stopped, and all that follow are refused at once.
        for line in ("name", "folder", "list")[: max(rounds, 1)]:
            must(program, "open", "open ok")
            must(program, line, f"{line} ok")
            between.holds = True
            must(program, line, "refused")
            for other in ("name", "folder", "list", "about", "small", "open"):
                must(program, other, "refused", AT_ONCE_MS)
            must(program, "close", "close ok", AT_ONCE_MS)
            between.holds = False
            for other in (line, "open", "small"):
                until(program, other, f"{other} ok", 60)
        code, ms = program.quit()
        longest["quit"] = ms
        if code:
            faults.append(f"quit: {code}")
    finally:
        between.holds = False
        subprocess.run(["net", "use", letter, "/delete", "/y"], capture_output=True)


def bench(exe, rust, recordings, rounds):
    for path in recordings:
        times = ([], [])
        for turn in range(rounds):
            for which in (0, 1) if turn % 2 == 0 else (1, 0):
                command = [exe, "sizes", path] if which == 0 else [rust, "dev", "sizes", path]
                began = time.perf_counter()
                subprocess.run(command, check=True, capture_output=True)
                times[which].append((time.perf_counter() - began) * 1000)
        ours, theirs = times
        print(f"{path}: ours {statistics.median(ours):.0f} ms ({min(ours):.0f} to {max(ours):.0f}), Rust {statistics.median(theirs):.0f} ({min(theirs):.0f} to {max(theirs):.0f})")


words = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
words.add_argument("what", choices=["stall", "opening", "share", "relay", "bench"])
words.add_argument("exe")
words.add_argument("rest", nargs="+")
words.add_argument("--rounds", type=int, default=3)
words.add_argument("--bare", action="store_true", help="without the layer that waits for a drive: this has to fail")
asked = words.parse_args()
if asked.what == "bench":
    bench(asked.exe, asked.rest[0], asked.rest[1:], asked.rounds)
else:
    opening(asked.exe, asked.rest[0]) if asked.what == "opening" else stall(asked.exe, asked.rest[0], asked.rounds) if asked.what == "stall" else (relay if asked.what == "relay" else share)(asked.exe, *asked.rest[:2], asked.rounds)
    print(f"{asked.what}: {asked.rounds} rounds, {len(faults)} not as they must be; the longest answers in ms: " + ", ".join(f"{word} {ms:.0f}" for word, ms in longest.items()))
    for one in faults[:12]:
        print("  " + one)
    sys.exit(bool(faults))
