"""talk.py RUST BLOOD WORK: MCP, the channel between processes and the session folders, with both programs.

MCP gets the same lines on both sides. The channel is tried with each program serving the other and itself, with who may open it
and with callers that send rubbish. The folders get the same steps, and each program finds what the other holds. Prints what differs and how much was compared; exits 1 on a difference.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

import native
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools" / "blood"))
import own_folder

rust, blood, work = Path(sys.argv[1]), Path(sys.argv[2]), own_folder.emptied(sys.argv[3], __file__)
sides = {"rust": rust, "blood": blood}
own = work / "home"
env = {**os.environ, "LOCALAPPDATA": str(own), "APPDATA": str(own), "BATTLEPLAN_CACHE": str(own / "cache"), "BATTLEPLAN_AGENT_DIR": ""}
bad = compared = 0


def differ(what, want, got):
    """Compares two lists of lines."""
    global bad, compared
    compared += len(want)
    if want == got:
        return
    bad += 1
    print(f"DIFFERS: {what}")
    for at in range(max(len(want), len(got))):
        if want[at:at + 1] != got[at:at + 1]:
            print(f"   line {at + 1}\n     want {(want[at] if at < len(want) else '(none)')[:1500]}\n     got  {(got[at] if at < len(got) else '(none)')[:1500]}")
            break


META = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}


def asks(id, method, **params):
    return {"jsonrpc": "2.0", "id": id, "method": method, "params": {"_meta": META, **params}}


def call(id, name, arguments=None, token=None):
    made = asks(id, "tools/call", name=name, **({} if arguments is None else {"arguments": arguments}))
    if token is not None:
        made["params"]["_meta"] = {**META, "progressToken": token}
    return made


quick = [
    "not json", "", "   ", "[]", "{}", '{"id":1}', '{"id":1,"result":1}', '{"id":1,"error":1}', '{"method":3}', '{"method":"x"}', '{"id":null,"method":"tools/list"}', '{"id":[1],"method":"tools/list"}', '{"id":1,"method":"tools/list"}',
    {"id": "a", "method": "initialize", "params": {"protocolVersion": "2024-01-01"}}, {"id": 1e3, "method": "initialize"}, {"id": 1, "method": "tools/list", "params": {"_meta": {**META, "io.modelcontextprotocol/protocolVersion": "1"}}},
    {"id": 1, "method": "tools/list", "params": {"_meta": {**META, "io.modelcontextprotocol/protocolVersion": 7}}}, {"id": 1, "method": "tools/list", "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}},
    '{"id":1.50,"method":"bogus","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}',
    asks(1, "server/discover"), asks("x", "tools/list"), asks(2, "tools/none"), asks(3, "tools/call"), call(4, "nothing"), call(5, "library_lst"), call(6, "dev_inspect"), call(7, "session_list"), call(8, "app_ui", []), call(9, "app_ui", {"limt": 3}),
    call(10, "data_read"), call(11, "data_read", {"recording": "r.battleplan"}), call(12, "app_resize", {"size": "1x1"}), call(13, "app_click", {"target": None}), {"method": "notifications/cancelled", "params": {"requestId": 99}},
]
slow = [
    [call(1, "app_ui", {}), 1], [call(2, "app_ui", {"match": "refuse"}), 1], [call("p", "app_ui", {"match": "picture"}), 1], [call(3, "app_ui", {"limit": 4}, token="t"), 5], [call(4, "app_ui", {"limit": 3}), 1],
    [call(5, "library_list", {"limit": 2, "folder": "x"}, token=7), 3], [call(6, "app_ui", {"match": "wait"}), {"method": "notifications/cancelled", "params": {"requestId": 6}}, call(7, "app_ui", {"match": "after"}), 1],
    [call("8", "app_ui", {"match": "wait"}), {"method": "notifications/cancelled", "params": {"requestId": 8}}, asks(1, "server/discover"), 1, {"method": "notifications/cancelled", "params": {"requestId": "8"}}], ["\u00e9".join(['{"id":"', '","method":"q"}'])],
    [call(9, "app_ui", {"match": "wait"})],
    [call(1, "app_ui", {}), 1, asks(2, "server/discover"), 2, call(3, "app_ui", {"limit": 2}, token="u"), 5, asks(4, "tools/list"), 6, call(5, "app_ui", {}), 7, "not json", 8, call(6, "library_lst"), 9],
]


def talk(program, groups, steps, end="\n"):
    """Sends the steps. A number waits until so many lines have come back; a server that is silent for a minute gets no more."""
    ran = subprocess.Popen([program, "mcp", *groups], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    lines = []
    reading = threading.Thread(target=lambda: [lines.append(line.decode().rstrip("\n")) for line in iter(ran.stdout.readline, b"")])
    reading.start()
    for step in steps:
        if isinstance(step, int):
            until = time.time() + 60
            while len(lines) < step and time.time() < until:
                time.sleep(0.01)
            if len(lines) < step:
                break
            continue
        ran.stdin.write(((step if isinstance(step, str) else json.dumps(step, ensure_ascii=False)) + end).encode())
        ran.stdin.flush()
    ran.stdin.close()
    err = ran.stderr.read().decode().strip()
    ran.wait()
    reading.join()
    return lines + ["stderr " + err, f"exit {ran.returncode}"]


answered = 0
for groups in ([], ["dev", "app", "session"], ["schema"]):
    whole = [*quick, answered]
    answers = {side: sorted(talk(program, groups, whole)) if "dev" in groups else talk(program, groups, quick) for side, program in sides.items()}
    answered = len(answers["rust"]) - 2
    differ(f"mcp {groups}", answers["rust"], answers["blood"])
answers = {side: talk(program, [], quick, "\r\n") for side, program in sides.items()}
differ("mcp with \\r\\n", answers["rust"], answers["blood"])
for steps in slow:
    answers = {side: talk(program, [], steps) for side, program in sides.items()}
    differ(f"mcp {str(steps)[:90]}", answers["rust"], answers["blood"])
print("mcp compared,", compared, "lines", flush=True)

name = subprocess.run([rust, "endpoint", "agent", "a folder", "default"], capture_output=True, text=True, env=env).stdout.strip()
differ("endpoint", [name], [subprocess.run([blood, "endpoint", "agent", "a folder", "default"], capture_output=True, text=True, env=env).stdout.strip()])
requests = [
    {"request": {"command": "app ui", "args": {"reply": {"b": 1, "a": [1.5, "\u00e9"]}}}},
    {"request": {"command": "app ui", "args": {"reply": None, "notes": 3}}},
    {"request": {"command": "app ui", "args": {"silent": True}}},
    {"request": {"args": {"reply": 5}}},
    {"request": {"command": "data read", "args": {"large": 268435400}}},
    {"request": {"command": "data read", "args": {"large": 1000000}}},
    {"request": {"command": "app ui", "args": {"reply": 1, "notes": 2}}, "cancel": "never"},
    {"request": {"command": "app ui", "args": {"reply": 1}}, "cancel": "before"},
    {"request": {"command": "app ui", "args": {"wait": True, "reply": "late"}}, "cancel": 250},
    {"request": {"command": "library list", "args": {"wait": True, "reply": "late"}}, "cancel": 250},
    {"request": {"command": "app ui", "args": {"silent": True}}, "cancel": "never"},
]
(work / "requests.jsonl").write_text("".join(json.dumps(one) + "\n" for one in requests), encoding="utf-8")
connections = str(len(requests) - 1)
heard = {}
for server in sides:
    for client in sides:
        pipe = subprocess.run([rust, "endpoint", "agent", server, client, str(os.getpid())], capture_output=True, text=True, env=env).stdout.strip()
        serving = subprocess.Popen([sides[server], "serve", pipe, connections], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
        first = [serving.stdout.readline(), serving.stdout.readline()]
        asked = subprocess.run([sides[client], "ask", pipe, work / "requests.jsonl"], capture_output=True, env=env, timeout=600)
        rest, err = serving.communicate(timeout=60)
        heard[server, client] = [line.rstrip("\r") for line in (b"".join(first) + rest).decode().split("\n")], [line.rstrip("\r") for line in asked.stdout.decode().split("\n")], err.decode(), asked.stderr.decode()
for pair, (served, asked, *errors) in heard.items():
    differ(f"{pair[0]} serves {pair[1]}: the server", heard["rust", "rust"][0], served)
    differ(f"{pair[0]} serves {pair[1]}: the client", heard["rust", "rust"][1], asked)
    differ(f"{pair[0]} serves {pair[1]}: errors", ["", ""], errors)
for folder, id in ((r"C:\agents \u00e9", "default"), ("x", "b-1")):
    for side, other in (("rust", "blood"), ("blood", "rust")):
        named = subprocess.Popen([sides[side], "pipe", folder, id], stdout=subprocess.PIPE, env=env)
        own = named.communicate()[0].decode().strip()
        assert own.startswith("\\\\.\\pipe\\BattlePlan.") and own.endswith(".agent"), own
        differ(f"the name of a session's pipe in {side}, as {other} makes it for that process", [subprocess.run([sides[other], "pipe", folder, id, str(named.pid)], capture_output=True, env=env).stdout.decode().strip()], [own])
rubbish = [(b"\x01\x00\x00\x10",), (b"\xff\xff\xff\xff",), (b"\x05\x00",), (b"",), (b"\x0a\x00\x00\x00", b"{}"), (b"\x02\x00\x00\x00", b"{]"), (b"\x00\x00\x00\x00",), (b"\xc8\x00\x00\x00", b"[" * 200), (b"\x04\x00\x00\x00", b"\"\xff\xfe\""), (b"\x01\x00\x00\x00", b"7", b"\x02\x00\x00\x00", b"{]")]
met = {}
for side, program in sides.items():
    pipe = rf"\\.\pipe\BattlePlan.test.{os.getpid()}.{side}.rubbish"
    serving = subprocess.Popen([program, "serve", pipe, str(len(rubbish) + 1)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    first = serving.stdout.readline() + serving.stdout.readline()
    met[side] = [native.rights_of(pipe, lines=True)]
    for parts in rubbish:
        native.say_raw(pipe, *parts)
    try:
        out, err = serving.communicate(timeout=60)
    except subprocess.TimeoutExpired:
        serving.kill()
        out, err = serving.communicate()
    met[side] += (first + out).decode().replace("\r\n", "\n").split("\n") + [err.decode(), f"exit {serving.returncode}"]
differ("who may open the channel, and callers that send rubbish", met["rust"], met["blood"])
for side, program in sides.items():
    pipe = rf"\\.\pipe\BattlePlan.test.{os.getpid()}.{side}.seen"
    met[side] = native.client_seen(pipe, lambda: subprocess.Popen([program, "ask", pipe, work / "requests.jsonl"], stdout=subprocess.PIPE, env=env))
differ("how much a caller gives away of itself", met["rust"], met["blood"])


def frame(value):
    text = json.dumps(value).encode()
    return len(text).to_bytes(4, "little") + text


def host(program, side, parts):
    """A host is told to stop while a client holds on to its line. How it ends, and what that client hears at last."""
    pipe = rf"\\.\pipe\BattlePlan.test.{os.getpid()}.{side}.host"
    serving = subprocess.Popen([program, "hosts", pipe], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    said = [serving.stdout.readline().decode().strip()]
    client = native.opened(pipe)
    native.say(client, *parts)
    time.sleep(0.3)
    stopping = native.opened(pipe)
    native.say(stopping, frame({"control": "stop"}))
    length = int.from_bytes(native.hear(stopping, 4)[0], "little")
    said.append(native.hear(stopping, length)[0].decode())
    try:
        err = serving.communicate(timeout=20)[1].decode()
        said += [err, f"exit {serving.returncode}"]
    except subprocess.TimeoutExpired:
        serving.kill()
        serving.communicate()
        said.append("it went on for as long as its client held on")
    said.append(f"error {native.hear(client, 1 << 30)[1]}")
    for line in (client, stopping):
        native.kernel.CloseHandle(line)
    return said


for what, parts in {
    "says nothing": (), "breaks off in the middle of a question": (b"\x10\x00",), "doesn't read a long answer": (frame({"command": "data read", "args": {"large": 5000000}}),),
    "waits for an answer that nobody gives": (frame({"command": "app ui", "args": {"hold": True}}),), "doesn't say whether it still wants the answer": (frame({"command": "app ui", "args": {"hold": True}, "cancellable": True}),),
}.items():
    met = {side: host(program, side, parts) for side, program in sides.items()}
    differ(f"a host ends while its client {what}", met["rust"], met["blood"])


def conversation(program, side):
    """Several questions over one line, one after the other. How often the host asks whether to go on depends on the time, so that
    counts once."""
    pipe = rf"\\.\pipe\BattlePlan.test.{os.getpid()}.{side}.line"
    serving = subprocess.Popen([program, "hosts", pipe], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
    said = [serving.stdout.readline().decode().strip()]
    line = native.opened(pipe)
    for asked in ({"command": "app ui", "args": {"reply": 1}}, {"command": "app ui", "args": {"reply": {"a": [1, None]}}, "cancellable": True}, {"command": "library list", "args": {"reply": "x" * 100000}}, {"args": {"reply": 2}, "cancellable": True}, {"control": "stop"}):
        native.say(line, frame(asked))
        while True:
            length = int.from_bytes(native.hear(line, 4)[0], "little")
            heard = native.hear(line, length)[0].decode()
            if heard != said[-1]:
                said.append(heard)
            if "cancelCheck" not in heard:
                break
            native.say(line, frame({"cancelled": False}))
    err = serving.communicate(timeout=60)[1].decode()
    native.kernel.CloseHandle(line)
    return [*said, err, f"exit {serving.returncode}"]


met = {side: conversation(program, side) for side, program in sides.items()}
differ("several questions over one line", met["rust"], met["blood"])
crowd = subprocess.Popen([blood, "crowd", "9"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env={**env, "BLOOD_THREADS": "2"})
try:
    ran = crowd.communicate(timeout=60)[0].decode().replace("\r\n", "\n").split("\n")
except subprocess.TimeoutExpired:
    crowd.kill()
    ran = ["nothing else ran while they waited"]
differ("nine of each kind of wait on two threads, and a task besides", ["all wait", "ran 42", "stopped true", ""], ran)
missing = {side: subprocess.run([program, "ask", name + "x", work / "requests.jsonl"], capture_output=True, text=True, env=env).stdout.split("\n") for side, program in sides.items()}
differ("nobody serves the name", missing["rust"], missing["blood"])
print("channel compared,", compared, "lines", flush=True)

steps = ["tree", "standing a", "hold a", "hold a", "standing a", "prepare a", "write a 0", "standing a", "tree", "drop a", "standing a", "hold a", "prepare a", "tree", "write a 1", "file a 1", "discard a 1", "tree", "standing a", "hold a", "prepare a", "drop a", "hold a",
         "prepare a", "write a 3", "drop a", "hold a", "prepare a", "write a 4", "tree", "discard a 4", "tree", "standing a", "hold b-1", "write b-1 7", "hold c", "list", "remove b-1", "discard c 0", "list", "tree", "hold a", "remove a", "tree", "hold z", "discard z 9", "tree", "drop z"]
told = {}
for side, program in sides.items():
    folder = work / f"folders-{side}"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir()
    ran = subprocess.run([program, "folders", folder, *steps], capture_output=True, text=True, env=env)
    told[side] = ran.stdout.split("\n") + [ran.stderr]
differ("folders", told["rust"], told["blood"])
for holder in sides:
    for other in sides:
        folder = work / f"held-{holder}-{other}"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir()
        holding = subprocess.Popen([sides[holder], "folders", folder, "hold a", "prepare a", "write a 0", "hold b", "say ready", "wait", "drop a"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env)
        while "say ready" not in holding.stdout.readline():
            pass
        seen = subprocess.run([sides[other], "folders", folder, "hold a", "standing a", "standing b", "list"], capture_output=True, text=True, env=env).stdout.split("\n")
        holding.communicate("\n")
        told[holder, other] = seen + subprocess.run([sides[other], "folders", folder, "standing a", "hold a", "prepare a", "tree"], capture_output=True, text=True, env=env).stdout.split("\n")
        differ(f"folders held by {holder}, seen by {other}", told["rust", "rust"], told[holder, other])
for given in ({}, {"BATTLEPLAN_AGENT_DIR": "relative"}, {"BATTLEPLAN_AGENT_DIR": str(work), "BATTLEPLAN_AGENT": " "}, {"BATTLEPLAN_AGENT": "Bob"}, {"LOCALAPPDATA": "x"}, {"XDG_DATA_HOME": "x", "HOME": "y"}):
    places = {side: subprocess.run([program, "place"], capture_output=True, text=True, env={**env, **given}).stdout.split("\n") for side, program in sides.items()}
    differ(f"place {given}", places["rust"], places["blood"])
own_folder.emptied(sys.argv[3], __file__)
print(f"talk: {compared} lines compared, {bad} differences")
sys.exit(bool(bad))
