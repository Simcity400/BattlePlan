"""feed.py RUST BLOOD WORK: the updater of both programs against a feed on this computer, and the pipe that setup talks to.

A small server here offers versions that are right, forged, cut, older or not there at all. Both programs run the same steps
against it, in folders of their own. Nothing else is ever asked: the programs only take a feed at 127.0.0.1. No setup is started.
Prints what differs and how much was compared; exits 1 on a difference. What the network library says of a failure is left out,
and so is the line about a client that hangs up without reading its answer: whether it is written depends on who is faster.
"""
import contextlib
import ctypes
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import threading
import time

if os.name == "nt":
    import native
from signing import Key, b64, wrapped
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools" / "blood"))
import own_folder

rust, blood, work = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), own_folder.emptied(sys.argv[3], __file__)
sides = {"rust": rust, "blood": blood}
bad = compared = 0
key, forger = Key(b"the makers"), Key(b"a forger", hashlib.sha256(b"the makers").digest()[:8])
PACKAGE = bytes(range(256)) * 900
NEW, OLD, FLOOR = "0.1.1-nightly.20261224.1", "0.1.1-nightly.20261210.7", "0.1.1-nightly.20261101.1"

LIBRARY = re.compile(r"((?:couldn’t be reached|couldn’t start|was cut off): ).*?(?=\.?[\"\\])")


def differ(what, want, got):
    global bad, compared
    compared += len(want)
    want, got = ([LIBRARY.sub(r"\1WHY", line) for line in lines] for lines in (want, got))
    if want == got:
        return
    bad += 1
    print(f"DIFFERS: {what}")
    for at in [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]][:12]:
        print(f"   line {at + 1}\n     want {(want[at] if at < len(want) else '(none)')[:1200]}\n     got  {(got[at] if at < len(got) else '(none)')[:1200]}")


def feed(version=NEW, package=PACKAGE, signer=key, signed=None, url="/package", **entry):
    """A feed whose package is right, but for what is given."""
    held = {"url": f"http://127.0.0.1:{port}{url}", "signature": wrapped(signer.signed(package, f"timestamp:1\tfile:x\tversion:{signed or version}")), "sha256": hashlib.sha256(package).hexdigest(), "bytes": len(package), **entry}
    notes = [{"version": version, "since": "0.1.1-nightly.20261220.5000", "date": "2026-12-24", "changes": 1, "highlights": None, "more": None, "pulls": []}]
    return json.dumps({"version": version, "releases": notes, "platforms": {"windows-x86_64": {k: v for k, v in held.items() if v is not None}, "appimage-x86_64": held, "deb-amd64": held}}).encode()


class Server(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    answers = {}
    agents = set()

    def do_GET(self):
        Server.agents.add((self.headers.get("User-Agent"), self.headers.get("Accept"), self.path))
        answer = Server.answers.get(self.path, (404, {}, b"nothing"))
        if callable(answer):
            return answer(self)
        status, headers, body = answer
        self.send_response(status)
        for name, value in ({"Content-Length": str(len(body))} | headers).items():
            if value is not None:
                self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)
        if headers.get("Content-Length", "x") is None or int(headers.get("Content-Length") or 0) != len(body) and "Content-Length" in headers:
            self.close_connection = True

    def log_message(self, *_):
        pass


class Quiet(ThreadingHTTPServer):
    """A program that hangs up early is no news."""

    def handle_error(self, *_):
        pass


def chunked(body):
    def write(handler):
        handler.send_response(200)
        handler.send_header("Transfer-Encoding", "chunked")
        handler.end_headers()
        for at in range(0, len(body), 50000):
            part = body[at:at + 50000]
            handler.wfile.write(f"{len(part):x}\r\n".encode() + part + b"\r\n")
        handler.wfile.write(b"0\r\n\r\n")
    return write


server = Quiet(("127.0.0.1", 0), Server)
port = server.server_address[1]
threading.Thread(target=server.serve_forever, daemon=True).start()


def run(program, words, folder, public=None, base=None, input=None, megabytes=None):
    home = work / "home"
    env = {**os.environ, "LOCALAPPDATA": str(home), "APPDATA": str(home), "BATTLEPLAN_CACHE": str(home / "cache"), "NO_PROXY": "127.0.0.1", "BATTLEPLAN_TEST_UPDATE_FEED": base if base is not None else f"http://127.0.0.1:{port}", "BATTLEPLAN_TEST_UPDATE_KEY": public if public is not None else wrapped(key.text())}
    if megabytes:
        out, err, code = native.with_little_memory([program, *words], megabytes, cwd=folder, env=env)
    else:
        ran = subprocess.run([program, *words], cwd=folder, env=env, capture_output=True, timeout=120, input=input)
        out, err, code = ran.stdout, ran.stderr, ran.returncode
    text = (out + b"\nstderr\n" + err).decode("utf-8", "replace").replace(str(folder).replace("\\", "\\\\"), "FOLDER").replace(str(folder).replace("\\", "\\\\\\\\"), "FOLDER").replace(str(folder), "FOLDER")
    return text.replace("\r\n", "\n").split("\n") + [f"exit {code}"]


def slow(body):
    def write(handler):
        time.sleep(2)
        handler.send_response(200)
        handler.send_header("Content-Length", str(len(body)))
        handler.end_headers()
        handler.wfile.write(body)
    return write


def both(what, steps, stable=None, nightly=None, files=None, package=(200, {}, PACKAGE), before=None, polls=False, hold=None, **given):
    ok = lambda body: body if body is None or callable(body) or isinstance(body, tuple) else (200, {}, body)
    name = "latest.json" if os.name == "nt" else "latest-linux.json"
    Server.answers = {path: answer for path, answer in {f"/download/stable/{name}": ok(stable), f"/download/nightly/{name}": ok(nightly), "/package": package, **(files or {})}.items() if answer}
    told = {}
    for side, program in sides.items():
        folder = work / re.sub(r"\W+", "-", what)[:60] / side
        folder.mkdir(parents=True)
        for file, text in (before or {}).items():
            (folder / file).write_text(text, encoding="utf-8") if text is not None else (folder / file).mkdir()
        with native.Held(folder / hold) if hold else contextlib.nullcontext():
            told[side] = [line.replace(f"/{side}", "").replace(f"\\{side}", "") for line in run(program, ["polls" if polls else "updates", str(folder), *steps], folder, **given)]
        if polls:
            told[side].sort()
    differ(what, told["rust"], told["blood"])
    return told["rust"]


good = feed()
all_steps = ["check", "download", "install", "state"]
said = both("right", all_steps, nightly=good)
assert any("host: install" in line for line in said) and any('"downloaded"' in line.replace("\\", "") for line in said), said
both("right, twice", ["check", "check", "download", "download", "check", "install", "install", "check", "download", "channel stable"], nightly=good)
both("nothing before a check", ["download", "install", "state"], nightly=good)
for what, body in {
    "forged": feed(signer=forger), "for another version": feed(signed=OLD), "another hash": feed(sha256="0" * 64), "another length": feed(bytes=len(PACKAGE) + 1), "no hash and length": feed(sha256=None, bytes=None),
    "a wrong signature": feed(signature="x"), "older": feed(OLD), "the same": feed("0.1.1-nightly.20261220.5000"), "before the native setup": feed(FLOOR), "cut feed": good[:-30], "empty feed": b"", "no feed": b"<html>", "not HTTPS": feed(url="/x").replace(b"127.0.0.1", b"localhost"),
    "a feed too long": b" " * (4 << 20) + good, "a missing package": feed(url="/missing"),
}.items():
    said = both(what, all_steps, nightly=body)
    assert what in ("no hash and length",) or not any("host: install" in line for line in said), what
for status in (204, 404, 410, 500, 503, 599):
    both(f"feed answers {status}", ["check", "state"], nightly=(status, {}, b"no"))
    both(f"package answers {status}", ["check", "download", "state"], nightly=good, package=(status, {}, b"no"))
both("feed has no content", ["check", "state"], nightly=(204, {"Content-Length": None}, b""))
both("package has no content", all_steps, nightly=good, package=(204, {"Content-Length": None}, b""))
both("package has no content, and nobody knows the length", all_steps, nightly=feed(bytes=None), package=(204, {"Content-Length": None}, b""))
cut = (200, {"Content-Length": str(len(PACKAGE))}, PACKAGE[:-1000])
both("cut package", all_steps, nightly=good, package=cut)
both("cut feed on the way", ["check"], nightly=(200, {"Content-Length": str(len(good) + 5)}, good))
both("no length", all_steps, nightly=good, package=chunked(PACKAGE))
both("no length, too short", all_steps, nightly=good, package=chunked(PACKAGE[:-1000]))
both("no length, too long", all_steps, nightly=good, package=chunked(PACKAGE + b"more"))
both("nobody knows the length", all_steps, nightly=feed(bytes=None), package=chunked(PACKAGE))
both("another length on the way", all_steps, nightly=good, package=(200, {}, PACKAGE + b"more"))
both("one changed byte", all_steps, nightly=good, package=(200, {}, PACKAGE[:5000] + b"\0" + PACKAGE[5001:]))
both("a feed without a length", all_steps, nightly=chunked(good))
both("a feed without a length, too long", ["check"], nightly=chunked(b" " * (4 << 20) + good))
moved = {"/moved": (302, {"Location": "/package"}, b""), "/round": (302, {"Location": "/round"}, b"")}
both("sent on", all_steps, nightly=feed(url="/moved"), files=moved)
both("sent round", ["check", "download"], nightly=feed(url="/round"), files=moved)
both("sent away", ["check", "download"], nightly=feed(url="/away"), files={"/away": (302, {"Location": f"http://localhost:{port}/package"}, b"")})
stable, newer = feed("0.1.1"), feed("0.1.2")
both("to stable", ["channel stable", "check", "download", "channel nightly", "check", "download", "install"], stable=stable, nightly=good)
both("to stable, older", ["channel stable", "check", "download", "install"], stable=feed("0.1.0"), nightly=good)
assert any('"downgrade":true' in line.replace("\\", "") for line in both("to stable, older but native", ["channel stable", "check", "download", "install"], stable=feed(OLD), nightly=good))
both("to stable, before the native setup", ["channel stable", "check"], stable=feed(FLOOR), nightly=good)
both("to stable, none", ["channel stable", "check", "channel nightly", "check"], nightly=good)
both("the other app changes the channel", ["check", 'file updates.json {"channel":"stable"}', "download", "check", "download", 'file updates.json {"channel":"nightly"}', "install", "check", "download", "install"], stable=newer, nightly=good)
both("a broken choice", ["check", "download", 'file updates.json {"channel":"beta"}', "check", "download", "install", "channel nightly", "check", "install"], nightly=good, before={"updates.json": "{"})
both("a choice that is a folder", ["check", "download", "channel stable", "state"], nightly=good, before={"updates.json": None})
both("chosen before", all_steps, stable=newer, nightly=good, before={"updates.json": '{"channel":"stable"}'})
both("can't be written", ["channel stable", "file unwritable", "file warning kept a copy", "channel stable", "channel stable"], stable=newer, nightly=good, before={"unwritable": "the disk is full"})
both("blocked", ["check", "download", "install", "file blocked", "install"], nightly=good, before={"blocked": "A campaign is being recorded."})
both("blocked later", ["check", "download", "file blocked Not now.", "install", "check", "state"], nightly=good)
both("refused by the host", ["check", "download", "install", "file refuse", "install", "check", "download"], nightly=good, before={"refuse": "The app is still saving."})
both("a feed that comes and goes", ["check", "check"], nightly=good)
both("no key", ["check"], nightly=good, public=" ")
both("a wrong key", all_steps, nightly=good, public="x")
both("another base", ["check"], nightly=good, base=f"http://localhost:{port}")
both("nobody there", ["check"], base="http://127.0.0.1:9")
both("at once", ["beside check|check", "beside check|download", "beside check|channel stable", "state", "beside check|channel nightly", "check"], stable=slow(newer), nightly=slow(good), package=slow(PACKAGE))
both("beside a download", ["check", "beside download|channel stable", "file updates.json {", "check", "file updates.json", "beside check|install", "install"], nightly=good, package=slow(PACKAGE))
both("two downloads", ["check", "beside download|download"], nightly=good, package=slow(PACKAGE))
both("a check beside a download", ["check", "beside download|check"], nightly=good, package=slow(PACKAGE))
both("an install beside a download", ["check", "beside download|install", "install", "download"], nightly=good, package=slow(PACKAGE))
both("by itself", ['until "status":"available"', "wait 1", "state"], nightly=good, polls=True)
both("by itself, blocked and free again", ['until "status":"available"', "download", "file blocked Not now.", 'until "installBlocked":"Not now."', "state", "file blocked", 'until "installBlocked":null', "state", 'file updates.json {"channel":"stable"}', "install", 'until "availableVersion":"0.1.2"', "wait 1", "state"], stable=newer, nightly=good, polls=True)
both("by itself, where updates are off", ["wait 18", "state"], nightly=good, base=f"http://localhost:{port}", polls=True)
large = bytes(range(256)) * 24000 + b"end"
both("a package of many pieces", all_steps, nightly=feed(package=large), package=(200, {}, large))
both("a package of many pieces, one bit wrong", all_steps, nightly=feed(package=large), package=(200, {}, large[:-1] + b"e"))


def silent(handler):
    """Takes the question and never answers."""
    waiting.wait(120)


def stuck(handler):
    handler.send_response(200)
    handler.send_header("Content-Length", str(len(PACKAGE)))
    handler.end_headers()
    handler.wfile.write(PACKAGE[:100000])
    waiting.wait(120)


def endless(handler):
    handler.send_response(200)
    handler.send_header("Transfer-Encoding", "chunked")
    handler.end_headers()
    part = f"{1 << 20:x}\r\n".encode() + bytes(1 << 20) + b"\r\n"
    for _ in range(8000):
        handler.wfile.write(part)


waiting = threading.Event()
if os.name == "nt":
    both("updates.json is held by another program", ["check", "download", "channel stable", "state"], nightly=good, before={"updates.json": '{"channel":"nightly"}'}, hold="updates.json")
    for what, steps, answers in (("its check", ["check"], {"nightly": silent}), ("the beginning of its download", ["check", "download"], {"nightly": good, "package": silent}), ("its download", ["check", "download"], {"nightly": good, "package": stuck})):
        name = "latest.json"
        Server.answers = {f"/download/nightly/{name}": answers["nightly"] if callable(answers["nightly"]) else (200, {}, answers["nightly"]), "/package": answers.get("package")}
        folder = work / f"closing-{len(what)}"
        folder.mkdir()
        begun = time.time()
        told = run(blood, ["closing", str(folder), *steps], folder)
        differ(f"the app closes during {what}", ["stopping", 'Err("BattlePlan is closing.")', "stderr", "exit 0", "in time"], [line for line in told if line and not line.startswith(("told", "begins", "disabled", "check: Ok"))] + ["in time" if time.time() - begun < 25 else "late"])
    begun = {}
    for side, program in sides.items():
        folder = work / f"polling-{side}"
        folder.mkdir()
        Server.answers = {"/download/nightly/latest.json": silent}
        started = time.time()
        begun[side] = sorted(run(program, ["polls", str(folder), 'until "status":"checking"', "wait 1", "state"], folder)) + ["in time" if time.time() - started < 40 else "late"]
    differ("the app closes during a check of its own", begun["rust"], begun["blood"])
    waiting.set()
    both("a download that never ends, and little memory", ["check", "download", "state"], nightly=feed(bytes=None, sha256=None), package=endless, megabytes=700)
    heavy = os.urandom(1 << 20) * 150
    both("a large package, and memory for two of them", all_steps, nightly=feed(package=heavy), package=(200, {}, heavy), megabytes=400)
seen = {entry for entry in Server.agents if entry[2] == "/package"}
differ("what the server is told", ["battleplan/0.1.1-nightly.20261220.5000 application/octet-stream"], sorted({f"{agent} {accept}" for agent, accept, _ in seen}))
texts = {side: run(program, ["texts"], work) for side, program in sides.items()}
differ("names and addresses", texts["rust"], texts["blood"])
print("updates compared,", compared, "lines", flush=True)

if os.name == "nt":
    (work / "package").write_bytes(PACKAGE)
    for version in ("1.2.3", "0.1.1-nightly.20261224.1", "", ".1", "1.", "1..2", "1/2", "a b", "é", "1+2"):
        told = {}
        for side, program in sides.items():
            folder = work / f"stage-{side}"
            shutil.rmtree(folder, ignore_errors=True)
            (folder / "update-stage" / "run-1-1" / "deep").mkdir(parents=True)
            (folder / "update-stage" / "run-1-1" / "deep" / "old").write_text("x")
            (folder / "update-stage" / "kept").mkdir()
            told[side] = run(program, ["stage", str(folder), version, str(work / "package")], folder)
            files = sorted(str(path.relative_to(folder)) for path in folder.rglob("*"))
            told[side] += [re.sub(r"run-\d+-", "run-PID-", name) for name in files] + [str(path.read_bytes() == PACKAGE) for path in folder.rglob("*.exe")]
        differ(f"stage {version!r}", told["rust"], told["blood"])
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.restype = ctypes.c_void_p
    kernel.CreateFileW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
    kernel.CloseHandle.argtypes = [ctypes.c_void_p]
    for what in ("update-stage", "update-stage/stage.lock"):
        told = {}
        for side, program in sides.items():
            folder = work / f"no-stage-{side}"
            shutil.rmtree(folder, ignore_errors=True)
            (folder / what).parent.mkdir(parents=True)
            (folder / what).write_text("") if what == "update-stage" else (folder / what).mkdir()
            told[side] = run(program, ["stage", str(folder), "1.2.3", str(work / "package")], folder)
        differ(f"stage where {what} is something else", told["rust"], told["blood"])
    held = {}
    for side, program in sides.items():
        folder = work / f"stage-{side}"
        lock = kernel.CreateFileW(str(folder / "update-stage" / "stage.lock"), 0x40000000, 0, None, 4, 0x80, None)
        held[side] = run(program, ["stage", str(folder), "1.2.3", str(work / "package")], folder)
        kernel.CloseHandle(lock)
    differ("another update holds the folder", held["rust"], held["blood"])

    kernel.ReadFile.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_void_p]
    kernel.WriteFile.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_void_p]
    kernel.WaitNamedPipeW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32]
    kernel.SetNamedPipeHandleState.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]

    def ask(name, question, reads):
        """What setup does: opens the pipe, writes a question and reads whole messages."""
        for _ in range(200):
            pipe = kernel.CreateFileW(name, 0xC0000000, 0, None, 3, 0, None)
            if pipe not in (None, 0xFFFFFFFFFFFFFFFF, -1, 2 ** 64 - 1):
                break
            time.sleep(0.02)
        else:
            return ["no pipe"]
        mode = ctypes.c_uint32(2)
        kernel.SetNamedPipeHandleState(pipe, ctypes.byref(mode), None, None)
        moved = ctypes.c_uint32()
        said = []
        if question:
            kernel.WriteFile(pipe, question, len(question), ctypes.byref(moved), None)
        for _ in range(reads):
            room = ctypes.create_string_buffer(4096)
            done = kernel.ReadFile(pipe, room, 4096, ctypes.byref(moved), None)
            said.append(room.raw[:moved.value].hex() if done else f"error {ctypes.get_last_error()}")
        kernel.CloseHandle(pipe)
        return said

    session = ctypes.c_uint32()
    kernel.ProcessIdToSessionId(os.getpid(), ctypes.byref(session))
    differ("the names of the pipes, as setup spells them", [rf"\\.\pipe\BattlePlan.{session.value}.{role}" for role in ("dashboard", "recorder")], run(blood, ["pipes"], work)[:2])
    talks = {}
    for side, program in sides.items():
        folder = work / f"control-{side}"
        folder.mkdir()
        name = rf"\\.\pipe\BattlePlan.test.{os.getpid()}.{side}"
        serving = subprocess.Popen([program, "control", name, str(folder)], cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        talk = [serving.stdout.readline().decode(), native.rights_of(name)]
        order = lambda file, text: (folder / file).write_text(text, encoding="utf-8") if text is not None else (folder / file).unlink()
        talk += ask(name, b"Q", 1) + ask(name, b"C", 1)
        order("busy", "Saving “Spain” é\U0001f600")
        order("closing", "Save or discard “Spain” é\U0001f600 first.")
        talk += ask(name, b"Q", 1) + ask(name, b"C", 2)
        order("closing", "n" * 400)
        talk += ask(name, b"C", 2)
        order("busy", "")
        order("closing", "")
        talk += ask(name, b"Q", 1) + ask(name, b"C", 2) + ask(name, b"X", 1) + ask(name, b"QQ", 1) + ask(name, b"Q" * 40, 1) + ask(name, b"", 0) + ask(name, b"Q", 0)
        for asker in sides.values():
            talk += run(asker, ["query", name], folder)
        order("busy", None)
        order("closing", None)
        for asker in sides.values():
            talk += run(asker, ["query", name], folder)
        order("busy", "y" * 600)
        for asker in sides.values():
            talk += run(asker, ["query", name], folder)
        out, err = serving.communicate(b"\n", timeout=30)
        early = [line for line in err.decode().replace("\r\n", "\n").split("\n") if "answer failed" not in line and "left before" not in line]
        talk += out.decode().replace("\r\n", "\n").split("\n") + sorted(early)
        talk += [line for asker in sides.values() for line in run(asker, ["query", name], folder)]
        talks[side] = talk
    differ("the pipe that setup asks", talks["rust"], talks["blood"])
server.shutdown()
own_folder.emptied(sys.argv[3], __file__)
print(f"feed: {compared} lines compared, {bad} differences")
sys.exit(bool(bad))
