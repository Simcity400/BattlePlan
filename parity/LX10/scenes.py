"""scenes.py SCENE: two programs, a socket and, for `window`, a card, on a sandbox. No game: a launch comes as far as the look at the game's file, which is a made-up one.

Beside it lie `rec/` (battleplan-linux-recorder, a file called libbattleplan_collector.so, libwgpu_native.so) and `lx10` (apps/parity/LX10), which does what BattlePlan does with
`--recorder`, `record ..` and `dev ..`. Each scene has a home, a socket and a claim of its own only if it runs under its own user: so they run one after the other.

Prints a line for each point, `ok` or `NOT`, and ends with the number that did not hold."""
import json, os, pathlib, shutil, signal, subprocess, sys, tempfile, time, traceback

here = pathlib.Path(__file__).resolve().parent
bad = 0
CAMPAIGN = "0123abcd-0123-4567-89ab-0123456789ab"


def holds(what, is_so, more=""):
    global bad
    bad += not is_so
    print(("ok   " if is_so else "NOT  ") + what + (f": {more}" if more != "" and not is_so else ""), flush=True)


class Home:
    def __init__(self):
        self.root = pathlib.Path(tempfile.mkdtemp(prefix="lx10-", dir="/tmp"))
        self.home, self.run_dir, self.game, self.user = self.root / "home", self.root / "run", self.root / "games" / "hoi4", self.root / "home/.local/share/Paradox Interactive/Hearts of Iron IV"
        for folder in (self.home, self.game, self.user):
            folder.mkdir(parents=True)
        self.run_dir.mkdir(mode=0o700)
        (self.game / "hoi4").write_bytes(b"native")
        self.config = self.home / ".config/battleplan"
        self.env = {"HOME": str(self.home), "PATH": os.environ["PATH"], "XDG_RUNTIME_DIR": str(self.run_dir), "BATTLEPLAN_RECORDER_DIR": str(here / "rec"), "LD_LIBRARY_PATH": str(here / "rec"), "BATTLEPLAN_GAME_DIR": str(self.game)}
        for name in ("DISPLAY", "VK_DRIVER_FILES"):
            if name in os.environ:
                self.env[name] = os.environ[name]
        self.choose(self.config, self.game)

    def choose(self, config, game):
        """The game as BattlePlan's settings name it."""
        config.mkdir(parents=True, exist_ok=True)
        subprocess.run([str(here / "lx10"), "choose", str(config / "settings.json"), str(game)], env=self.env, check=True)

    def ask(self, *words, seconds=60):
        began = time.monotonic()
        got = subprocess.run([str(here / "lx10"), *words], env=self.env, capture_output=True, text=True, timeout=seconds, check=False)
        lines = got.stdout.strip().splitlines()
        try:
            answer = json.loads(lines[-1])
        except (IndexError, ValueError):
            answer = {"unread": got.stdout, "stderr": got.stderr}
        self.took, self.code, self.before = time.monotonic() - began, got.returncode, lines[:-1]
        return answer

    def recorder(self, *words):
        return subprocess.Popen([str(here / "rec" / "battleplan-linux-recorder"), *words], env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def running(self):
        """The recorders of this user, without their helpers."""
        found = []
        for entry in pathlib.Path("/proc").glob("[0-9]*"):
            try:
                line = (entry / "cmdline").read_bytes().split(b"\0")
                if line[0].endswith(b"battleplan-linux-recorder") and b"--recorder-helper" not in line and (entry / "stat").read_text().rsplit(")", 1)[1].split()[0] != "Z":
                    if len(line) < 3 or line[1] in (b"--data", b"--launch"):
                        found.append(int(entry.name))
            except (OSError, IndexError):
                pass
        return found

    def sockets(self):
        return [one.name for one in self.run_dir.glob("*.recorder")]

    def wait(self, is_so, seconds):
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            if is_so():
                return True
            time.sleep(0.05)
        return is_so()

    def stands(self, program):
        return self.wait(lambda: bool(self.sockets()), 15)

    def end(self):
        for pid in self.running():
            os.kill(pid, signal.SIGKILL)
        time.sleep(0.2)
        shutil.rmtree(self.root, ignore_errors=True)


def code_of(answer):
    return answer.get("error", {}).get("code", "")


def starts():
    """Two at once, a second launch while the first begins and while it ends, and a recorder that was killed."""
    at = Home()
    said = at.ask("record", "status")
    holds("status without a recorder", said.get("result") == {"recorder": "notRunning"} and at.code == 0 and not at.running(), said)
    said = at.ask("record", "stop")
    holds("stop without a recorder", code_of(said) == "recorder.notRunning" and at.code == 4 and not at.running(), said)
    both = [subprocess.Popen([str(here / "lx10"), "record", "settings", "--set", f"autoSave={word}"], env=at.env, stdout=subprocess.PIPE, text=True) for word in ("on", "off")]
    answers = [json.loads(one.communicate(timeout=60)[0].splitlines()[-1]) for one in both]
    holds("two commands at once start one recorder", all(one["ok"] for one in answers) and len(at.running()) == 1, (answers, at.running()))
    second = at.recorder()
    out = second.communicate(timeout=30)[0]
    holds("a second recorder gives back the first one's answer", second.returncode == 0 and '"recorder":"notRunning"' in out and len(at.running()) == 1, out)
    os.kill(at.running()[0], signal.SIGKILL)
    time.sleep(0.3)
    holds("a killed recorder leaves its socket", len(at.sockets()) == 1)
    said = at.ask("record", "status")
    holds("and counts as none", said.get("result") == {"recorder": "notRunning"}, said)
    said = at.ask("record", "settings", "--set", "autoSave=on")
    holds("and the next command starts another", said["ok"] and len(at.running()) == 1, said)
    first = at.running()[0]
    os.kill(first, signal.SIGTERM)
    said = at.ask("record", "settings", "--set", "autoSave=off")
    kept = at.home / ".local/share/battleplan/recorder/settings.json"
    holds("a command while it ends is done, by that one or by the next", said["ok"] and json.loads(kept.read_text(encoding="utf-8"))["autoSave"] is False, said)
    at.wait(lambda: at.running() != [first], 10)
    at.ask("record", "settings", "--set", "autoSave=off")
    holds("and the first one has gone", first not in at.running() and len(at.running()) == 1, at.running())
    os.kill(at.running()[0], signal.SIGTERM)
    launch = at.recorder("--launch")
    out = launch.communicate(timeout=40)[0]
    holds("a launch while it ends is answered with why it failed", launch.returncode == 4 and "recorder.nativeLayout" in out, (launch.returncode, out))
    holds("and nobody stays behind", at.wait(lambda: not at.running(), 10) and not at.sockets(), at.sockets())
    pair = [at.recorder("--launch"), at.recorder("--launch")]
    outs = [one.communicate(timeout=60)[0] for one in pair]
    holds("two launches at once both hear why", all("recorder.nativeLayout" in one or "already starting" in one for one in outs) and any("recorder.nativeLayout" in one for one in outs), outs)
    at.wait(lambda: not at.running(), 15)
    said = at.ask("record", "start", "--timeout", "20")
    holds("a start names the layout that is unknown", code_of(said) == "recorder.nativeLayout" and at.code == 4 and at.took < 15, (said, at.took))
    said = at.ask("record", "status")
    holds("and it stands as a problem", said["result"]["recorder"] == "notRunning" and said["result"]["problem"]["code"] == "recorder.nativeLayout", said)
    other = at.root / "games/other"
    other.mkdir()
    (other / "hoi4").write_bytes(b"another")
    at.env.pop("BATTLEPLAN_GAME_DIR")
    at.choose(at.config, other)
    said = at.ask("record", "start", "--timeout", "20")
    holds("another game that was chosen meanwhile is the one that is launched", str(other) in json.dumps(said), said)
    at.end()


def signals():
    """Each of the three ends it in order, idle and while it saves."""
    for name in ("SIGTERM", "SIGINT", "SIGHUP"):
        at = Home()
        program = at.recorder()
        at.stands(program)
        program.send_signal(getattr(signal, name))
        out = program.communicate(timeout=20)[0]
        holds(f"{name} while nothing runs", program.returncode == 0 and '"ok":true' in out and not at.sockets(), (program.returncode, out, at.sockets()))
        at.end()


def saving():
    """A session whose recorder stopped is taken up at the start; the signal comes at several moments of that. What was saved then is whole, or the next recorder saves it."""
    for wait in (0.0, 0.05, 0.15, 0.4, 1.0):
        at = Home()
        library = at.home / ".local/share/battleplan/captures"
        session = library / "sessions/session-1"
        shutil.copytree(here / "session-1", session)
        for path in session.rglob("*"):
            path.chmod(0o755)
        held = json.loads((session / "bin/collector.json").read_text(encoding="utf-8"))
        held.update(replay_dir=str(library), detach_event=str(session / "bin/collector.detach"), done_event=str(session / "bin/collector.done"))
        (session / "bin/collector.json").write_text(json.dumps(held), encoding="utf-8")
        program = at.recorder()
        at.stands(program)
        time.sleep(wait)
        program.send_signal(signal.SIGTERM)
        out, errors = program.communicate(timeout=60)
        is_in_order = program.returncode == 0 and '"ok":true' in out and not at.sockets()
        # The next one has it in its list, and saves it when somebody asks.
        said = at.ask("record", "settings", "--set", "autoSave=on")
        waits = at.wait(lambda: [one["campaign"] for one in at.ask("record", "status")["result"].get("waiting", [])] == [CAMPAIGN], 40)
        said = at.ask("record", "stop", "--waiting", CAMPAIGN)
        done = waits and at.wait(lambda: list(library.glob("*.battleplan")) != [], 20)
        whole = [subprocess.run([str(here / "lx10"), "dev", "sizes", str(one)], env=at.env, capture_output=True, check=False).returncode for one in library.glob("*.battleplan")]
        holds(f"a signal {wait} s after the start of the saving", is_in_order and said["ok"] and done and whole == [0], (said, waits, program.returncode, out, errors[-400:], whole, sorted(str(one.relative_to(library)) for one in library.rglob("*"))))
        at.end()


def idle():
    """It ends by itself a minute after the packing, and a command after that works."""
    at = Home()
    program = at.recorder()
    at.stands(program)
    began = time.monotonic()
    try:
        program.communicate(timeout=180)
        took = time.monotonic() - began
        holds("it ends by itself", program.returncode == 0 and took > 55 and not at.sockets(), (program.returncode, took, at.sockets()))
    except subprocess.TimeoutExpired:
        holds("it ends by itself", False, "still there after 180 s")
    said = at.ask("record", "status")
    holds("status after that", said.get("result") == {"recorder": "notRunning"}, said)
    said = at.ask("record", "settings", "--set", "autoSave=off")
    holds("a change after that", said["ok"] and said["result"]["settings"]["autoSave"] is False, said)
    at.end()


def profiles():
    """A recorder works for one profile, and nothing of it is changed for another."""
    at = Home()
    other = at.root / "other"
    at.choose(other / "battleplan", at.game)
    at.ask("record", "settings", "--set", "autoSave=on")
    for words in (("record", "stop", "--discard"), ("record", "start", "--timeout", "5"), ("record", "settings", "--set", "autoSave=off"), ("record", "stop", "--waiting", CAMPAIGN, "--discard")):
        said = at.ask("--data", str(other), *words)
        holds(f"`{' '.join(words)}` for another profile", code_of(said) == "recorder.busy" and at.code == 5, said)
    said = at.ask("--data", str(other), "record", "status")
    holds("status for another profile", said.get("result") == {"recorder": "notRunning"}, said)
    said = at.ask("record", "settings")
    status = at.ask("record", "status")
    holds("the first one is as it was", said["result"]["settings"]["autoSave"] is True and status["result"] == {"recorder": "notRunning"}, (said, status))
    os.kill(at.running()[0], signal.SIGTERM)
    at.wait(lambda: not at.running(), 15)
    said = at.ask("--data", str(other), "record", "settings", "--set", "autoSave=off")
    holds("alone it gets a recorder of its own", said["ok"] and said["result"]["settings"]["saveFolder"].startswith(str(other)) and (other / "battleplan/recorder/settings.json").is_file(), said)
    at.end()


def tools():
    """`dev ..`: what runs here, what goes to the recorder, and what is refused before anything is made."""
    at = Home()
    made = next(here.glob("*.battleplan"))
    for words in (("features",), ("sizes", str(made)), ("inspect", str(made)), ("commands", str(made))):
        said = at.ask("dev", *words)
        holds(f"dev {words[0]} runs here", said.get("ok") is True and not at.running(), (said, at.before[-2:]))
    out = at.root / "captures"
    for words, code, exit in (
        (("record",), "dev.outRequired", 2), (("record", "--out", "--once"), "dev.outRequired", 2), (("record", "--out", str(out), "--game-dir", "--once"), "args.invalid", 2), (("record", "--out", str(out), "--out", str(out)), "args.invalid", 2),
        (("record", "--out", str(out), "--fast"), "args.invalid", 2), (("record", "--out", str(out), "--compression", "9"), "args.invalid", 2), (("clock",), "dev.windowsOnly", 4), (("oracle",), "dev.failed", 1),
    ):
        said = at.ask("dev", *words)
        holds(f"dev {' '.join(words).replace(str(at.root), '')} is refused", code_of(said) == code and at.code == exit and not out.exists(), (said, at.code))
    said = at.ask("dev", "record", "--out", str(out), "--game-dir", str(at.game), "--user-dir", str(at.user), "--once")
    holds("dev record names the layout and leaves no session", code_of(said) == "dev.failed" and at.code == 1 and not list(out.glob("sessions/*")), said)
    at.end()


def window():
    """The window: drawn, told of a recorder that was killed and of the next one, and gone at once while the recorder stands still."""
    at = Home()
    (here / "out").mkdir(exist_ok=True)
    shown = lambda: subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "BattlePlan Recorder"], capture_output=True, text=True, check=False).stdout.split()
    picture = lambda name: subprocess.run(["import", "-window", "root", str(here / "out" / f"{name}.png")], check=False)

    def press_close():
        """The cross in the panel's own bar, for no window manager runs here."""
        told = subprocess.run(["xdotool", "getwindowgeometry", "--shell", shown()[-1]], capture_output=True, text=True, check=False).stdout.split()
        x, y, width = (int(next(one for one in told if one.startswith(name + "=")).split("=")[1]) for name in ("X", "Y", "WIDTH"))
        subprocess.run(["xdotool", "mousemove", str(x + width - 24), str(y + 18), "sleep", "0.2", "click", "1"], check=False)

    def opened():
        program = subprocess.Popen([str(here / "lx10"), "--recorder"], env=at.env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        return program, at.wait(lambda: bool(shown()), 30)

    program, is_there = opened()
    holds("the window comes up", is_there, program.communicate(timeout=1)[0] if program.poll() is not None else "")
    holds("and starts the recorder", at.wait(lambda: len(at.running()) == 1, 15))
    time.sleep(3)
    picture("idle")
    said = at.ask("record", "settings", "--set", "autoSave=off")
    said = at.ask("record", "start", "--timeout", "10")
    time.sleep(1.5)
    picture("problem")
    first = at.running()
    os.kill(first[0], signal.SIGKILL)
    holds("a killed recorder is started again", at.wait(lambda: at.running() not in ([], first), 20), at.running())
    time.sleep(2)
    picture("again")
    stands = at.running()
    press_close()
    holds("it closes", at.wait(lambda: program.poll() is not None, 10) and program.returncode == 0, program.poll())
    time.sleep(3)
    holds("and the recorder goes on without it", at.running() == stands and at.ask("record", "settings")["ok"], at.running())
    program, is_there = opened()
    time.sleep(1)
    # The system ends a program that stands still when the one that started it goes (SIGHUP), so this one was started by the first window.
    os.kill(stands[0], signal.SIGSTOP)
    time.sleep(0.5)
    began = time.monotonic()
    press_close()
    try:
        out = program.communicate(timeout=20)[0]
        took = time.monotonic() - began
        holds("it closes at once while the recorder stands still", program.returncode == 0 and took < 3, (program.returncode, took, out))
        print(f"     closed after {took:.2f} s")
    except subprocess.TimeoutExpired:
        holds("it closes at once while the recorder stands still", False, "still there after 20 s")
        program.kill()
    os.kill(at.running()[0], signal.SIGCONT)
    time.sleep(0.5)
    holds("and the recorder goes on", at.running() == stands and at.ask("record", "settings")["ok"], at.running())
    os.kill(at.running()[0], signal.SIGKILL)
    shutil.rmtree(at.user)
    program, is_there = opened()
    time.sleep(2)
    picture("unconfigured")
    began = time.monotonic()
    press_close()
    try:
        program.communicate(timeout=10)
        print(f"     closed after {time.monotonic() - began:.2f} s")
    except subprocess.TimeoutExpired:
        program.kill()
    holds("a game without a player's folder is said in the window", is_there and program.returncode == 1 and not at.running(), program.returncode)
    at.end()


def driverless():
    """No card can draw it: a box says so and waits for its reader, for whoever starts it from a menu sees no console."""
    at = Home()
    (here / "out").mkdir(exist_ok=True)
    # A desktop session has a language; without one SDL's box ends at the first letter that isn't ASCII.
    at.env.update(VK_DRIVER_FILES="/nonexistent", LANG="C.UTF-8")
    boxes = lambda: subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "BattlePlan Recorder"], capture_output=True, text=True, check=False).stdout.split()
    program = subprocess.Popen([str(here / "lx10"), "--recorder"], env=at.env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    came = at.wait(lambda: bool(boxes()), 30)
    # Longer than the window's tasks have to end.
    time.sleep(4)
    subprocess.run(["import", "-window", "root", str(here / "out" / "driverless.png")], check=False)
    holds("a box says that it can't be drawn, and waits", came and program.poll() is None and bool(boxes()), (came, program.poll(), boxes()))
    if boxes():
        told = subprocess.run(["xdotool", "getwindowgeometry", "--shell", boxes()[-1]], capture_output=True, text=True, check=False).stdout.split()
        x, y, width, height = (int(next(one for one in told if one.startswith(name + "=")).split("=")[1]) for name in ("X", "Y", "WIDTH", "HEIGHT"))
        subprocess.run(["xdotool", "mousemove", str(x + width // 2), str(y + height - 28), "sleep", "0.2", "click", "1"], check=False)
    try:
        out = program.communicate(timeout=10)[0]
        holds("and the program ends with it", program.returncode == 1 and "be drawn" in out, (program.returncode, out[-400:]))
    except subprocess.TimeoutExpired:
        holds("and the program ends with it", False, "still there after 10 s")
        program.kill()
    at.end()


for scene in sys.argv[1:]:
    if not scene.startswith("--"):
        print(f"== {scene}", flush=True)
        try:
            {"starts": starts, "signals": signals, "saving": saving, "idle": idle, "profiles": profiles, "tools": tools, "window": window, "driverless": driverless}[scene]()
        except Exception:
            traceback.print_exc(file=sys.stdout)
            holds(f"the scene {scene} came to its end", False)
print(f"{bad} did not hold")
sys.exit(bad != 0)
