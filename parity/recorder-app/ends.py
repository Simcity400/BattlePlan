"""ends.py HELPER ROOM OUT [every=40] [rounds=3] [ways=hand,closed,killed] [game=FOLDER user=FOLDER]: from the game's last hour to the helper's word that the recording is saved.

HELPER  our battleplan-recorder.exe, ROOM a session that q5_session.exe made of a recording (parity/Q5/session.rs), OUT a folder that is made anew.
leaves  milliseconds that the collector takes to let go once the helper rests (0; in the real game 200 to 600)
most    how many hours are played, all of them unless said. Stopped shortly behind a commit (hours 100 to 144 of a new run, 34 ms an hour) the helper is still at it
every   milliseconds from one hour to the next, 0 for all of them at once
ways    hand    somebody stops the recording: the collector ends its journal, the game goes on
        closed  the game is closed: the collector ends its journal, and the program is gone
        killed  the game is killed in the middle of an hour: half a record lies at the journal's end
wait    how many hours wait at Stop: the last ones come all at once (0; with every=0 all of them do)
cut     milliseconds behind the word that the recording is saved, at which the helper is killed while it adds the hours that waited; then another one ends the session, as at the next start.
        Several with commas: one end for each
power   IMAGE:MOUNT, Linux: OUT lies on this mounted ext4 image, and at `cut` the power goes: nothing that isn't on the disk by then is there when it is mounted anew
who     tray    as the tray's recorder orders it (the usual way): loads are let in one by one, and campaigns are saved by themselves
        dev     as `dev record` does: everything is recorded and nobody is asked
load    the game's mark of the load that the journal tells of (0; what the helper asks about tells it). `let=no`: nobody has decided about it when the end comes, so the helper asks
word    flat: the collector says all the time that the game takes all that it can get (`game-rests`). HOUR:MS: from that hour on it rests for so many milliseconds. Without it no collector says anything.
same    PROGRAM: `PROGRAM same A B` compares what is there at the end with the recording `than`, or with what the first end left when there is none

The helper is told what the recorder tells it (session/crew.blood, record.blood): write, promote, rest, and once it rests, finish. On Linux it runs by Wine. Put `taskset -c 0-3` before it for
four threads. For each end: how long it rested after the last hour, when it said that the recording is saved, how many hours it added behind that and until when, and what it wrote. The recorder's own part (it looks for the game's end, has the
collector let go, writes the session's record) is not in it. Exit 1 when an end takes a second or longer, fails finalization, or saves nothing."""
import json, os, pathlib, shutil, struct, subprocess, sys, threading, time

helper, room, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(), pathlib.Path(sys.argv[3]).resolve()
options = dict(word.split("=", 1) for word in sys.argv[4:])
leaves = float(options.get("leaves", 0))
most = int(options.get("most", 1_000_000))
wait, cuts, same = int(options.get("wait", 0)), [float(one) for one in options.get("cut", "").split(",") if one], options.get("same")
power = [str(pathlib.Path(one).resolve()) for one in options["power"].split(":")] if "power" in options else None
is_tray, load, is_let_in = options.get("who", "tray") == "tray", int(options.get("load", 0)), options.get("let", "yes") == "yes"
every, rounds, ways = float(options.get("every", 40)), int(options.get("rounds", 3)), options.get("ways", "hand,closed,killed").split(",")
says = options.get("word")
IS_LINUX, HOUR, FINISH = os.name != "nt", 3, 6


def path_of(path):
    return "Z:" + str(path).replace("/", "\\") if IS_LINUX and not str(path)[1:2] == ":" else str(path)


def records(path):
    data = path.read_bytes()
    at, found = 8, []
    while at + 9 <= len(data):
        kind, length = data[at], struct.unpack_from("<I", data, at + 1)[0]
        if kind == 0 or at + 9 + length > len(data):
            break
        found.append((kind, data[at:at + 9 + length]))
        at += 9 + length
    return data[:8], found


source = next(one for one in room.iterdir() if one.name.startswith("session-"))
campaign = next(one.name for one in source.iterdir() if one.is_dir() and one.name != "bin")
number = json.loads((source / "bin" / "collector.json").read_text(encoding="utf-8"))["session_id"]
shutil.rmtree(out, ignore_errors=True)
all_hours = sum(kind == HOUR for path in (source / campaign).glob("columnar.0.*.h4j") for kind, _ in records(path)[1])
measure = [pathlib.Path(options["than"]).resolve()] if "than" in options else []


def start(root, env):
    log = open(root / "helper.log", "ab")
    return subprocess.Popen([*(["wine"] if IS_LINUX else []), str(helper), "--recorder-helper"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, env=env), log


def work_of(process):
    """Seconds of processor that the helper has taken."""
    if IS_LINUX:
        pids, total = [process.pid], 0.0
        for path in pathlib.Path("/proc").iterdir():
            if path.name.isdigit():
                try:
                    line = (path / "cmdline").read_bytes()
                    if b"--recorder-helper" in line and pathlib.Path.cwd().name.encode() in line:
                        stat = (path / "stat").read_text().rsplit(")", 1)[1].split()
                        total += (int(stat[11]) + int(stat[12])) / os.sysconf("SC_CLK_TCK")
                except OSError:
                    pass
        return total
    import ctypes
    times = [ctypes.c_ulonglong() for _ in range(4)]
    ctypes.windll.kernel32.GetProcessTimes(ctypes.c_void_p(int(process._handle)), *[ctypes.byref(one) for one in times])
    return (times[2].value + times[3].value) / 1e7


def end_again(root, session, installation, env):
    """What the next start does with a session whose helper is gone."""
    process, log = start(root, env)
    order = {"end": {"root": path_of(root), "session": path_of(session), "settings": path_of(root / "settings.json"), "installation": installation, "process_exited": True, "collector_loaded": False, "restart": None}}
    said, _ = process.communicate(json.dumps(order).encode() + b"\n", timeout=300)
    log.close()
    return [json.loads(line[1:]) for line in said.splitlines() if line[:1] == b"\x01"]


def ends(way, turn, cut=None):
    root = out / (f"{way}-{turn}" if cut is None else f"{way}-{turn}-cut{cut:g}")
    session = root / "sessions" / "134427205939344247-1798247151536027400"
    (session / campaign).mkdir(parents=True)
    (root / "recordings").mkdir()
    shutil.copytree(source / "bin", session / "bin")
    told = json.loads((session / "bin" / "collector.json").read_text(encoding="utf-8"))
    (session / "bin" / "collector.json").unlink()  # the copy of a file that nobody may write is one too
    (session / "bin" / "collector.json").write_text(json.dumps({**told, "replay_dir": path_of(root / "recordings")}), encoding="utf-8")
    shutil.copy(source / "collector-failure.bin", session)
    (root / "cache").mkdir()

    def let_in(load):
        (session / "admitted.json").write_text(json.dumps({"loads": [{"campaign": campaign, "load": load, "target": path_of(root / "recordings")}], "refused": []}), encoding="utf-8")
    if is_tray:
        (session / "bin" / "recorder.json").write_text(json.dumps({"admission": "admitted.json", "first_campaign_asked_for": False}), encoding="utf-8")
        (session / "admitted.json").write_text(json.dumps({"loads": [], "refused": []}), encoding="utf-8")
        if is_let_in:
            let_in(load)
    installation = {"game_dir": options.get("game", ""), "user_dir": options.get("user", ""), "cache_dir": path_of(root / "cache"), "why": None if "game" in options else "no game here"}
    env = {**os.environ, "LOCALAPPDATA": path_of(root / "local"), "APPDATA": path_of(root / "roaming"), "WINEDEBUG": "-all"}
    process, log = start(root, env)
    news, came = [], threading.Condition()

    def listen():
        for line in process.stdout:
            if line[:1] == b"\x01":
                word = json.loads(line[1:])
                if isinstance(word, dict) and "undecided" in word:
                    let_in(word["undecided"][0]["load"])
                    tell("decided")
                with came:
                    news.append((time.perf_counter(), word))
                    came.notify_all()
            else:
                log.write(line)
    threading.Thread(target=listen, daemon=True).start()

    def tell(order):
        process.stdin.write(json.dumps(order).encode() + b"\n")
        process.stdin.flush()

    def hear(word, seconds=240, behind=0):
        end = time.monotonic() + seconds
        with came:
            while True:
                for at, one in news[behind:]:
                    if one == word or (isinstance(one, dict) and (word in one or "failed" in one)):
                        return at, one
                if process.poll() is not None or time.monotonic() > end:
                    raise RuntimeError(f"the helper never said {word}: {process.poll()}, {(root / 'helper.log').read_bytes()[-1500:]!r}")
                came.wait(1.0)

    if "game" in options:
        tell({"gather": {"program": options["game"] + "/hoi4.exe", "running": options["game"] + "/hoi4.exe", "installation": installation, "recorder_version": "1"}})
        hear("gathered")
    tell({"write": {"root": path_of(root), "session": path_of(session), "recordings": path_of(root / "recordings"), "settings": path_of(root / "settings.json"), "installation": installation, "saves": True if is_tray else None,
                    "now": {"loaded": campaign if is_tray else None, "saves_by_itself": True, "wants_names": False, "left": []}}})
    resting = [0.0]

    def say(beat=[0]):
        if says:
            beat[0] += 1
            (session / "game-rests").write_bytes(b"BPW1" + struct.pack("<IQ", time.perf_counter() < resting[0], beat[0]))
    is_playing = threading.Event()

    def speak():
        while not is_playing.wait(0.5):
            say()
    say()
    threading.Thread(target=speak, daemon=True).start()
    began_play = None
    hours, due, last, finish, is_over = 0, None, 0.0, None, False
    for path in sorted((source / campaign).glob("columnar.0.*.h4j"), key=lambda one: int(one.name.split(".")[2])):
        magic, held = records(path)
        if is_over:
            # Nothing is played any more, but the collector's last word is wanted.
            finish = next(((newest, data) for kind, data in held if kind == FINISH), finish)
            continue
        with open(session / campaign / path.name, "ab", buffering=0) as journal:
            journal.write(magic)
            for kind, data in held:
                if kind == FINISH:
                    finish = (newest if is_over else path.name, data)
                    break
                if is_over := is_over or (kind == HOUR and hours == most):
                    continue
                if kind == HOUR:
                    hours += 1
                    if hours == 30:
                        began_play = (hours, time.perf_counter(), work_of(process))
                    if says and ":" in says and hours == int(says.split(":")[0]):
                        resting[0] = time.perf_counter() + float(says.split(":")[1]) / 1000
                        say()
                    if hours > 1 and every and hours <= min(most, all_hours) - wait:
                        due = (due or time.perf_counter() + 3.0) + every / 1000
                        while (left := due - time.perf_counter()) > 0:
                            time.sleep(left)
                journal.write(data)
                last = time.perf_counter()
                newest = path.name
    if way == "killed":
        with open(session / campaign / newest, "ab", buffering=0) as journal:
            journal.write(bytes([HOUR]) + struct.pack("<I", 5000) + b"\1" * 1000)
    asked = time.perf_counter()
    is_playing.set()
    if began_play:
        played = f"; beside the game {(work_of(process) - began_play[2]) * 1000 / max(hours - began_play[0], 1):.3f} ms an hour of a processor for {hours - began_play[0]} hours in {asked - began_play[1]:.1f} s"
    else:
        played = ""
    (session / "status.json").write_text(json.dumps({"hours": hours}))
    tell("promote")
    tell("rest")
    if way != "killed" and finish:
        with open(session / campaign / finish[0], "ab", buffering=0) as journal:
            journal.write(finish[1])
    rested, _ = hear("rested")
    if power:
        os.sync()  # the collector's last word is on the disk before it lets go
    time.sleep(leaves / 1000)
    tell({"finish": {"decisions": [], "admitted": ([campaign] if is_let_in else []) if is_tray else None, "ending": {"discard": False, "campaign": campaign} if way == "hand" else None, "was_read_at_stop": False, "read_at_stop": None, "current": campaign if is_tray else None, "saves_by_itself": True if is_tray else None,
                     "terminal": {"session": number, "drain_complete": None if way == "killed" else True, "issues": [], "warnings": [], "witness": None, "recovery_allowed": True, "capture_failed": False},
                     "requested_detach": way == "hand", "process_exited": way != "hand", "nothing_recorded_is_ok": False, "is_refusal_noted": False, "is_refusal_read": False}})
    saved, word = hear("finished")
    done = word["finished"] if "finished" in word else {}
    later, first_recording = done.get("later", []), [one.stat().st_size for one in (root / "recordings").glob("*.battleplan")]
    failed, added, more = word.get("failed") if "failed" in word else done["failed"], None, ""
    if later:
        # The recorder writes the session's record, and only then the rest comes.
        record = {**done["completed"], "detached": False, "collector_loaded": False, "process_exited": True, "unload_pending": False}
        with open(session / "completed.json", "w", encoding="utf-8") as file:
            file.write(json.dumps(record))
            file.flush()
            os.fsync(file.fileno())
        with came:
            behind = len(news)
        tell("addLater")
        if cut is None:
            added, last_word = hear("finished", 600, behind)
            failed = failed or (last_word.get("failed") if "failed" in last_word else last_word["finished"]["failed"])
        else:
            time.sleep(cut / 1000)
            if power:
                subprocess.run(["sudo", "-n", "python3", "-c", "import fcntl,os,struct,sys; fcntl.ioctl(os.open(sys.argv[1], os.O_RDONLY), 0x8004587D, struct.pack('I', 2))", power[1]], check=True)
            process.kill()
            process.wait(60)
            if IS_LINUX:
                subprocess.run(["wineserver", "-w"], env=env, timeout=60)
            if power:
                try:
                    log.close()
                except OSError:
                    pass
                subprocess.run(["sudo", "-n", "umount", power[1]], check=True)
                subprocess.run(["sudo", "-n", "mount", "-o", "loop", *power], check=True)
            said = end_again(root, session, installation, env)
            more = f"; {'the power gone' if power else 'killed'} {cut:g} ms behind that, and the next start says {json.dumps(said)}"
            failed = failed or (None if said == [{"ended": "settled"}] else f"the next start: {said}")
        record = json.loads((session / "completed.json").read_text(encoding="utf-8"))
        if record.get("unfinished") or record.get("waiting"):
            failed = failed or f"the session's record says {record.get('unfinished')} are unfinished and {record.get('waiting')} wait"
    if process.poll() is None:
        process.stdin.close()
        process.wait(60)
    if later:
        more = f"; {done.get('hoursLater', done.get('hours_later'))} hours came behind it{f' until {added - last:.3f} s' if added else ''}; then {first_recording} bytes" + more
    written = [one.stat().st_size for one in (root / "recordings").glob("*.battleplan")]
    recording = next((root / "recordings").glob("*.battleplan"), None)
    if same and recording:
        if not measure:
            measure.append(recording)
        else:
            ran = subprocess.run([same if "/" in same else f"./{same}", "same", str(measure[0]), str(recording)], capture_output=True, text=True)
            more += f"; {ran.stdout.strip()}"
            failed = failed or (None if ran.returncode == 0 else "another recording than without a wait")
    is_good = saved - last < 1.0 and len(written) == 1 and failed is None
    is_busy = os.getloadavg()[0] if IS_LINUX else 0.0
    print(f"load {is_busy:.0f} {'PASS' if is_good else 'FAIL'} {room.name} {way}: {hours} hours; rested after {rested - last:.3f} s, saved after {saved - last:.3f} s{more}; {written} bytes{played}{'; ' + str(failed) if failed else ''}"
          + (f"; {json.dumps(word['finished']['phases'])}" if "finished" in word and "phases" in word["finished"] else ""), flush=True)
    asked = [f"{at - last:.3f} s: {one['undecided'][0]['load']}" for at, one in news if isinstance(one, dict) and "undecided" in one]
    if asked:
        print(f"    asked about a load after {asked}", flush=True)
    left = [one["hoursLeft"] for _, one in news if isinstance(one, dict) and "hoursLeft" in one]
    if left:
        print(f"    hours left, told once a second: {left}", flush=True)
    if not log.closed:
        log.flush()
    for line in (root / "helper.log").read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith(("The end of the capture", "Before it, since")) or "the end with it" in line:
            print("    " + line, flush=True)
    return is_good


failures = 0
for turn in range(rounds):
    for way, cut in [(way, cut) for way in ways for cut in (cuts or [None])]:
        try:
            failures += not ends(way, turn, cut)
        except RuntimeError as fault:
            failures += 1
            print(f"FAIL {room.name} {way}: {fault}", flush=True)
sys.exit(1 if failures else 0)
