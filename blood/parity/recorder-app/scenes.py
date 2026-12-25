"""scenes.py SCENE KIND: leads one recorder program through a scene under Wine and writes what it answered, saved and showed into out-SCENE-KIND.

Beside it lie the folder `reference` with the Rust app's programs of 19f46a0997, `ours` with our battleplan-recorder.exe and its libraries, ask.exe (blood/apps/parity/recorder-app), and `made`
with recordings. Every scene has folders of its own and a Wine of its own, so no recorder of a person is ever met. No game runs there. blood/parity/recorder-app/compare.py runs both."""
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

scene, kind = sys.argv[1:3]
room = pathlib.Path.cwd()
out, data = room / f"out-{scene}-{kind}", room / f"data-{scene}-{kind}"
for folder in (out, data / "local", data / "roaming", data / "cache", data / "user"):
    folder.mkdir(parents=True)
log = open(out / "log.txt", "w", encoding="utf-8")
win = lambda path: "Z:" + str(path).replace("/", "\\")
# Each program has the Rust app's own command line beside it, which starts the recorder that lies there.
home = room / f"programs-{kind}-{scene}"
home.mkdir()
for source in ([room / "ours"] if kind == "ours" else []) + [room / "reference"]:
    for path in source.iterdir():
        if not (home / path.name).exists() and path.suffix in (".exe", ".dll"):
            os.symlink(path.resolve(), home / path.name)
running = []


def bat(name, program, words=""):
    path = data / f"{name}.bat"
    lines = ["@echo off", f"set LOCALAPPDATA={win(data / 'local')}", f"set APPDATA={win(data / 'roaming')}", f"set BATTLEPLAN_CACHE={win(data / 'cache')}", f"\"{win(program)}\" {words}", "exit /b %ERRORLEVEL%"]
    path.write_text("\r\n".join(lines) + "\r\n")
    return ["wine", "cmd", "/c", win(path)]


def note(line):
    log.write(line.replace(f"data-{scene}-{kind}", "DATA").replace(win(home), "PROGRAMS") + "\n")
    log.flush()


def start(words="", name="recorder"):
    err = open(out / f"{name}.err", "w")
    program = subprocess.Popen(bat(name, home / "battleplan-recorder.exe", words), stdout=err, stderr=err, stdin=subprocess.DEVNULL)
    running.append(program)
    return program


def ask(*lines):
    questions = data / "questions.txt"
    questions.write_text("\n".join(one if isinstance(one, str) else json.dumps(one) for one in lines), encoding="utf-8")
    try:
        said = subprocess.run(bat("ask", room / "ask.exe", win(questions)), capture_output=True, timeout=200, check=False).stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as late:
        said = "too late: " + (late.stdout or b"").decode("utf-8", "replace")
    for line in said.replace("\r", "").splitlines():
        note(line)
    return said


def word(command, **args):
    return {"command": f"record {command}", "args": args}


def picture(name):
    time.sleep(1.5)
    subprocess.run(["import", "-window", "root", str(out / f"{name}.png")], check=False)
    titles = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "."], capture_output=True, text=True, check=False).stdout.split()
    named = sorted(subprocess.run(["xdotool", "getwindowname", one], capture_output=True, text=True, check=False).stdout.strip() for one in titles)
    note(f"windows at {name}: {[one for one in named if one]}")


def tree(folder):
    for path in sorted(folder.rglob("*")):
        if path.is_file():
            text = path.read_text(encoding="utf-8", errors="replace") if path.suffix == ".json" else f"{path.stat().st_size} bytes"
            note(f"file {path.relative_to(folder).as_posix()}: {text}")


def ended(program, name, seconds=30):
    try:
        note(f"{name} ended with {program.wait(seconds)}")
    except subprocess.TimeoutExpired:
        note(f"{name} still runs after {seconds} s")


def cli(*words):
    done = subprocess.run(bat("cli", home / "battleplan-cli.exe", " ".join(words)), capture_output=True, timeout=120, check=False)
    note(f"cli {' '.join(words)}: {done.returncode} {done.stdout.decode('utf-8', 'replace').strip()}")


def first():
    """First use, a second start, what the pipe answers without a game, and the end that setup asks for."""
    program = start()
    ask(word("status"))
    picture("open")
    second = start(name="second")
    ended(second, "a second start")
    third = start("--startup", "third")
    ended(third, "a second start at sign-in")
    ask(word("settings"), word("stop"), word("stop", discard=True), word("finish", waiting="nothing"), word("start", timeout=1), {"command": "record nonsense"}, {"args": 3}, {}, "setup Q", "setup X")
    picture("asked")
    tree(data / "local")
    tree(data / "roaming")
    ask("setup C", "gone")
    ended(program, "the recorder")


def settings():
    """Every setting from the pipe, good ones and bad ones, and what stands in the files afterwards."""
    program = start("--startup")
    ask(word("status"))
    picture("quiet")
    user, saves = data / "user", data / "saves"
    good, uuid = win(user), "a65471ca-a1de-4239-976c-b1ea62fd4460"
    for name in ("recordEveryCampaign", "autoSave", "showAfterSave", "startWithBattlePlan", "startWithWindows"):
        for value in ("on", "off", "true", "maybe"):
            ask(word("settings", set={name: value}))
    ask(word("settings", set={"saveFolder": win(saves)}), word("settings", set={"saveFolder": "relative"}), word("settings", set={"gameUserFolder": good}), word("settings", set={"gameUserFolder": good + "\\none"}),
        word("settings", set={"nothing": "on"}), word("settings", set={"autoSave": "off", "saveFolder": "bad"}), word("settings", campaign={uuid: "off,new-file"}), word("settings", campaign={uuid: "on, continue"}),
        word("settings", campaign={uuid: "off"}), word("settings", campaign={"x": "on"}), word("settings", campaign={uuid: "often"}), word("settings", set={"autoSave": 3}), word("settings"), word("status"))
    tree(data / "local")
    tree(data / "roaming")
    path = next((data / "local").rglob("settings.json"), None)
    if path:
        path.write_text("{ broken", encoding="utf-8")
        ask(word("settings"), word("status"), word("settings", set={"autoSave": "on"}))
        note(f"after a broken file: {path.read_text(encoding='utf-8', errors='replace')}")
    ask("setup C", "gone")
    ended(program, "the recorder")


def listed():
    """Recordings in the folder: the list, opened by the keyboard, and the pass that packs finished ones."""
    saves = data / "local" / "BattlePlan" / "captures"
    saves.mkdir(parents=True)
    for path in sorted((room / "made").glob("*.battleplan")):
        shutil.copy2(path, saves / path.name)
        os.utime(saves / path.name, (1_766_000_000, 1_766_000_000))
    (saves / "broken.battleplan").write_bytes(b"nothing")
    program = start()
    ask(word("status"))
    picture("open")
    for key in ("Tab", "Tab", "Tab", "Return"):
        subprocess.run(["xdotool", "key", key], check=False)
        time.sleep(0.4)
    picture("list")
    time.sleep(float(os.environ.get("PACKING", "75")))
    import hashlib
    for path in sorted(saves.rglob("*")):
        if path.is_file():
            note(f"recording {path.relative_to(saves).as_posix()}: {path.stat().st_size} bytes, {hashlib.sha256(path.read_bytes()).hexdigest()[:16]}, dated {int(path.stat().st_mtime)}")
    picture("later")
    shutil.copytree(saves, out / "recordings")
    ask("setup C", "gone")
    ended(program, "the recorder")


def commands():
    """`battleplan-cli record ..` of the Rust app, which finds the recorder beside itself, asks it, and starts it."""
    program = start("--startup")
    ask(word("status"))
    for words in (["status"], ["settings"], ["settings", "--set", "autoSave=off"], ["settings", "--set", "autoSave=often"], ["stop"], ["stop", "--waiting", "none"], ["start", "--timeout", "1"]):
        cli("record", *words)
    ask("setup C", "gone")
    ended(program, "the recorder")
    cli("record", "status")
    cli("record", "settings")


try:
    {"first": first, "settings": settings, "listed": listed, "commands": commands}[scene]()
finally:
    subprocess.run(["wineserver", "-k"], check=False)
    log.close()
