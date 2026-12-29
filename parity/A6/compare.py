"""Command and MCP parity. See A6.toml for the runs and the reference builds."""

import argparse
import json
import os
from pathlib import Path
import queue
import shutil
import subprocess
import threading
import time

from cases import GROUPS, SIMULATOR, command_line, examples, missing
from judge import compare, lines, planted, stable


RECORDINGS = {"fixture8": 60759371, "long8": 60811158, "damaged-fixture8": 60759371}
BRANCHES = {"fixture8": 0, "long8": 7, "damaged-fixture8": 0}
TRAY = {"record start", "record stop", "record settings", "record status"}


def native(path):
    return str(path) if os.name == "nt" else "Z:" + path.resolve().as_posix()


def local(path):
    if os.name != "nt" and str(path).startswith("L:/"):
        return Path(os.environ["WINEPREFIX"]) / "dosdevices/l:" / str(path)[3:]
    return path


def arguments_for_windows(value, root):
    if os.name == "nt":
        return value
    if isinstance(value, dict):
        return {key: arguments_for_windows(item, root) for key, item in value.items()}
    if isinstance(value, list):
        return [arguments_for_windows(item, root) for item in value]
    if isinstance(value, str) and value.startswith(str(root)):
        return native(Path(value))
    return value


def envelope(reply):
    if isinstance(reply, dict) and "jsonrpc" in reply:
        content = reply.get("result", {}).get("content", [])
        if not content:
            return {}
        return json.loads(content[0]["text"])
    return reply if isinstance(reply, dict) else {}


class Server:
    def __init__(self, run, groups):
        self.run = run
        # A developer tool can print enough diagnostics to fill an unread pipe.
        self.errors = run.root / "mcp.stderr"
        with self.errors.open("wb") as errors:
            self.process = subprocess.Popen(
                [*run.cli, "mcp", "--groups", groups, *run.data_args], cwd=run.root, env=run.env,
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors,
            )
        self.inbox = queue.Queue()
        self.reader = threading.Thread(target=self.listen, daemon=True)
        self.reader.start()
        self.ident = 0

    def listen(self):
        for line in self.process.stdout:
            self.inbox.put(line)
        self.inbox.put(None)

    def send(self, method, params):
        self.ident += 1
        if method != "initialize":
            params = dict(params, _meta={"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                                         "io.modelcontextprotocol/clientCapabilities": {}})
        request = {"jsonrpc": "2.0", "id": self.ident, "method": method, "params": params}
        self.process.stdin.write(json.dumps(request).encode() + b"\n")
        self.process.stdin.flush()
        return self.ident

    def receive(self):
        try:
            line = self.inbox.get(timeout=self.run.remaining())
        except queue.Empty:
            raise TimeoutError(f"MCP stopped answering at request {self.ident}") from None
        if line is None:
            raise RuntimeError(f"MCP ended at request {self.ident}: {self.process.poll()}")
        return json.loads(line)

    def ask(self, key, method, params):
        start = time.perf_counter()
        ident = self.send(method, params)
        reply = self.receive()
        if reply.get("id") != ident:
            raise AssertionError((ident, reply))
        self.run.keep(key, reply, start)
        return reply

    def close(self):
        start = time.perf_counter()
        self.process.stdin.close()
        try:
            status = self.process.wait(timeout=max(0, self.run.deadline - time.monotonic()))
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
            if time.monotonic() >= self.run.deadline:
                return
            raise
        self.reader.join()
        self.run.keep("mcp exit", {"exit": status, "stderr": lines(self.errors.read_bytes().decode())}, start)


class Run:
    def __init__(self, options, side, program, folder, deadline):
        self.root = folder / side
        self.root.mkdir(parents=True)
        self.cli = [program.resolve()] if os.name == "nt" else ["wine", program.resolve()]
        self.deadline = deadline
        self.replies, self.times, self.failures = {}, {}, []
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("BATTLEPLAN_")}
        home = self.root / "home"
        self.data_args = ["--data", native(home)] if options.lane == "simulator" else []
        for name in ["library", "player", "agent", "cache", "home/BattlePlan"]:
            (self.root / name).mkdir(parents=True)
        if options.profile:
            shutil.copyfile(options.profile, home / "BattlePlan/settings.json")
        if options.lane == "simulator":
            launcher = {"enabled_mods": [], "disabled_dlcs": []}
            (self.root / "player/dlc_load.json").write_text(json.dumps(launcher), encoding="utf-8")
            (self.root / "player/settings.txt").write_text("language=l_english\n", encoding="utf-8")
        folders = {"version": 1, "recordings": native(self.root / "library"), "user": native(self.root / "player")}
        (home / "BattlePlan/folders.json").write_text(json.dumps(folders), encoding="utf-8")
        self.env.update(LOCALAPPDATA=native(home), APPDATA=native(home), USERPROFILE=native(home),
                        BATTLEPLAN_CACHE=native(self.root / "cache"), BATTLEPLAN_AGENT_DIR=native(self.root / "agent"),
                        BATTLEPLAN_RECORDER_PIPE=rf"\\.\pipe\battleplan-a6-{os.getpid()}-{side}")
        if program.stem == "battleplan":
            self.env["BATTLEPLAN_CLI_SHIM"] = "1"
        if options.lane in {"recorder", "invalid"}:
            # This lane runs in boat-run's private Wine server. The signed-in user's recorder is unreachable.
            # With no tray beside the app, record start tests the missing-program failure. Developer tools find it separately.
            if os.name == "nt" or not os.environ.get("WINEPREFIX"):
                raise RuntimeError("the recorder and invalid-argument comparisons need their own Wine prefix")
            for item in program.resolve().parent.iterdir():
                if item.name in {"battleplan.exe", "battleplan-cli.exe"} or item.suffix == ".dll":
                    shutil.copyfile(item, self.root / item.name)
            self.cli = ["wine", self.root / program.name]
            self.env["BATTLEPLAN_RECORDER_DIR"] = native(program.resolve().parent)
        if options.lane in {"offline", "invalid", "developer"}:
            self.env["BATTLEPLAN_HEADLESS_NO_DRAW"] = "1"
        self.server = None

    def remaining(self):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("comparison budget elapsed")
        return left

    def keep(self, key, reply, began=None):
        elapsed = None if began is None else round((time.perf_counter() - began) * 1000, 3)
        if key in self.replies:
            raise AssertionError(f"duplicate case {key}")
        if elapsed is not None:
            self.times[key] = elapsed
        self.replies[key] = stable(reply, self.root)
        with (self.root / "answers.jsonl").open("a", encoding="utf-8") as out:
            print(json.dumps([key, elapsed, self.replies[key]], ensure_ascii=False), file=out)
        print(self.root.name, key, elapsed, flush=True)

    def require(self, key, holds):
        if not holds:
            self.failures.append(key)
            print(self.root.name, "failed", key, flush=True)

    def console(self, key, words):
        words = arguments_for_windows(words, self.root)
        start = time.perf_counter()
        result = subprocess.run([*self.cli, *words, *self.data_args], cwd=self.root, env=self.env, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=self.remaining())
        reply = {"exit": result.returncode, "stdout": lines(result.stdout.decode()), "stderr": lines(result.stderr.decode())}
        self.keep("cli " + key, reply, start)
        return reply["stdout"]

    def begin(self, groups):
        self.server = Server(self, groups)
        self.server.ask("mcp initialize", "initialize", {"protocolVersion": "2025-03-26", "capabilities": {},
                                                        "clientInfo": {"name": "A6", "version": "1"}})
        self.server.ask("mcp discover", "server/discover", {})
        listed = self.server.ask("mcp tools/list", "tools/list", {})
        return [tool["name"] for tool in listed["result"]["tools"]]

    def call(self, key, name, arguments):
        params = {"name": name.replace(" ", "_"), "arguments": arguments_for_windows(arguments, self.root)}
        return self.server.ask("mcp " + key, "tools/call", params)

    def both(self, key, row, arguments):
        self.console(key, command_line(row, arguments))
        self.call(key, row["name"], arguments)

    def together(self, stem, args):
        start = time.perf_counter()
        params = {"name": "data_read", "arguments": arguments_for_windows(args, self.root)}
        ids = [self.server.send("tools/call", params) for _ in range(2)]
        replies = sorted([self.server.receive(), self.server.receive()], key=lambda reply: reply["id"])
        if [reply["id"] for reply in replies] != ids:
            raise AssertionError("lost concurrent reply")
        self.keep(f"mcp {stem} concurrent data read", replies, start)


def checked_registry(run, options, registry):
    """The ordinary registry is the released build. The naval simulator has its own Rust reference."""
    simulator = options.lane == "simulator"
    doc = run.console("registry", ["schema"])
    commands = doc["result"]["commands"]
    tools = run.begin("simulator" if simulator else GROUPS)
    rows = [c for c in commands if c["name"].startswith("simulator ") == simulator]
    run.keep("registry commands in scope", rows)
    if registry is None:
        registry = {c["name"]: c for c in rows}
    expected = set(SIMULATOR if simulator else examples(run.root, "", 0))
    if expected != registry.keys():
        raise AssertionError(f"uncovered command(s): {expected ^ registry.keys()}")
    wanted = [name.replace(" ", "_") for name in registry]
    run.require("registry tools in order", wanted == tools)
    return registry


def exercise(run, options, registry):
    if options.lane == "crash":
        # Return the Windows access violation status without actually faulting or opening a crash dialog.
        stub = run.root / "battleplan-recorder.exe"
        subprocess.run(["clang", "-x", "c", "-", "-o", stub], input=b"int main(void) { return -1073741819; }\n",
                       cwd=run.root, check=True, env=run.env)
        run.env["BATTLEPLAN_RECORDER_DIR"] = str(run.root)
        run.begin("dev")
        run.console("crashed dev features", ["dev", "features"])
        run.call("crashed dev features", "dev features", {"args": []})
        return registry
    registry = checked_registry(run, options, registry)
    if options.lane == "recorder":
        for name, values in examples(run.root, "", 0).items():
            if name in TRAY:
                run.both(name, registry[name], values)
        out = native(run.root / "capture")
        run.both("dev record", registry["dev record"], {"args": ["--out", out, "--invalid"]})
        run.console("wrong dev record", ["dev", "record", "--unknown", "--out", out])
        return registry
    if options.lane == "simulator":
        for name, args in SIMULATOR.items():
            if options.only and name not in options.only:
                continue
            run.both(name, registry[name], args)
            for via in ("cli", "mcp"):
                reply = run.replies[via + " " + name]
                data = reply["stdout"] if via == "cli" else reply.get("result", {}).get("content", [{}])[0].get("text")
                run.require(via + " " + name + " answered", isinstance(data, dict) and data.get("ok"))
            if not options.only:
                run.console("wrong " + name, [*name.split(), "--unknown"])
                run.call("wrong " + name, name, {"unknown": True})
        return registry
    if options.lane == "invalid":
        for words in (["--help"], ["dev", "--help"], ["dev", "record", "--help"], ["mcp", "--groups", "wrong"]):
            run.console(" ".join(words), words)
        for name in registry:
            if name != "dev record":
                run.console("wrong " + name, [*name.split(), "--unknown"])
            run.call("wrong " + name, name, {"unknown": True})
        run.console("wrong dev widgets-job", ["dev", "widgets-job", "--unknown"])
        return registry
    selected = options.recording or ("fixture8" if options.lane in {"guards", "sample"} else None)
    recordings = {selected: RECORDINGS[selected]} if selected else RECORDINGS
    for stem in recordings:
        recording = run.root / "library" / (stem + ".battleplan")
        original = options.inputs / recording.name
        shutil.copyfile(original, recording)
        stamp = original.stat()
        os.utime(recording, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    for stem, hour in recordings.items():
        recording = run.root / "library" / (stem + ".battleplan")
        args = examples(run.root, str(recording), hour)
        if options.lane == "sample":
            for name in ["recording branches", "dev features"]:
                run.both(name, registry[name], args[name])
            run.console("dev record --help", ["dev", "record", "--help"])
            return registry
        if options.lane in {"session", "guards"}:
            session(run, registry, stem, args, options.lane == "guards", options.via, options.only)
            continue
        for name, values in args.items():
            if name.startswith("dev ") != (options.lane == "developer"):
                continue
            if options.only and name not in options.only:
                continue
            if name.startswith(("app ", "session ")) or name in {"recording edit", "render", "export", "dev widgets"}:
                continue
            # Rust uses the signed-in user's global pipe even with a private profile.
            if name in TRAY or name == "dev record":
                continue
            absent = missing(values, str(recording), str(run.root / "missing.battleplan"))
            if stem != "fixture8" and not absent:
                continue
            if name == "data read":
                run.together(stem, values)
                if stem == "long8":
                    year = {"recording": str(recording), "dataset": "world.score",
                            "from": hour - 365 * 24 + 1, "to": hour, "keys": ["GER"], "columns": ["total"]}
                    run.both(stem + " year data read", registry[name], year)
            if stem == "fixture8" and absent:
                run.both("missing " + name, registry[name], absent)
            if name == "data export":
                for via in ("cli", "mcp"):
                    path = run.root / f"{stem}-{via}.csv"
                    export = dict(values, out=str(path))
                    if via == "cli":
                        run.console(stem + " " + name, command_line(registry[name], export))
                    else:
                        run.call(stem + " " + name, name, export)
                    run.keep(f"{via} {stem} csv", path.read_text(encoding="utf-8") if path.exists() else None)
            else:
                run.both(stem + " " + name, registry[name], values)
    return registry


def session(run, registry, stem, args, focused, transport=None, only=None):
    # Give CLI and MCP private IDs so neither can modify the other's recording.
    transports = ("mcp",) if focused else ("mcp", "cli")
    for via in ([transport] if transport else transports):
        session_id = f"{via}-{stem}"
        recording = run.root / f"{session_id}.battleplan"
        shutil.copyfile(args["app open"]["recording"], recording)

        def ask(name, values, prefix=""):
            key = f"{stem} {prefix}{name}"
            if via == "cli":
                return envelope(run.console(key, command_line(registry[name], values)))
            return envelope(run.call(key, name, values))

        try:
            started = ask("session start", dict(args["session start"], id=session_id))
            run.require(session_id + " started", started.get("ok"))
            if not started.get("ok"):
                continue
            ask("session list", {"id": session_id})
            if not focused and not only and stem == "fixture8":
                for name in ("render", "export", "recording edit", "app open", "dev widgets"):
                    invalid = dict(args[name], recording=str(run.root / "missing.battleplan"))
                    if name != "dev widgets":
                        invalid["session"] = session_id
                    ask(name, invalid, "missing ")
            names = ["app open", "data export", "app map"]
            if not focused:
                names += [name for name in args if name.startswith("app ") and name not in names]
                names += ["recording info", "recording branches", "data read", "render", "export", "recording edit"]
            for name in names:
                if only and name != "app open" and name not in only:
                    continue
                values = dict(args[name], session=session_id)
                if "recording" in values:
                    values["recording"] = str(recording)
                if "out" in values:
                    values["out"] = str(run.root / (session_id + Path(values["out"]).suffix))
                if name == "recording edit":
                    values["name"] = "Edited " + session_id
                if name == "app type":
                    ask(name, values, "unfocused ")
                    ask("app show", {"session": session_id, "place": "settings:key-bindings"}, "input ")
                    tree = ask("app ui", {"session": session_id, "limit": 0}, "input ")
                    nodes = tree.get("result", {}).get("nodes", [])
                    field = next((node for node in nodes if "input" in node["role"]), None)
                    if field:
                        ask("app click", {"session": session_id, "target": "ref:" + str(field["ref"])}, "input ")
                if name == "app map":
                    ask("app show", {"session": session_id, "place": "map"}, "map ")
                    ask("app wait", {"session": session_id, "pictured": True}, "map ")
                    before = ask(name, values, "before refused ")
                    report = before.get("result", {}).get("report") or {}
                    mode = report.get("mode")
                    wanted = next((item["token"] for item in report.get("modes", [])
                                   if item["token"] != mode and not item.get("unavailable")), "terrain")
                    refused = ask(name, {"session": session_id, "mode": wanted, "frame": "province:4294967295"}, "refused ")
                    after = ask(name, values)
                    current = after.get("result", {}).get("report") or {}
                    if stem != "damaged-fixture8":
                        run.require(session_id + " refused missing frame", refused.get("error", {}).get("code") == "map.frameMissing")
                        run.require(session_id + " preserved mode", mode and wanted != mode and current.get("mode") == mode)
                    continue
                reply = ask(name, values)
                if name == "app type":
                    run.require(session_id + " typed into key bindings", reply.get("ok"))
                    ask("app show", {"session": session_id, "place": "page:overview"}, "return ")
                if name == "data export":
                    guarded = run.root / "agent/cache" / (session_id + ".csv")
                    refused = ask(name, dict(values, out=str(guarded)), "guarded ")
                    run.require(session_id + " cache protected", not guarded.exists()
                                and refused.get("error", {}).get("code") == "path.protected")
                if name in {"data export", "render", "export"}:
                    check_output(run, f"{via} {stem} {name}", Path(values["out"]), reply)
                if via == "cli" and name == "app page":
                    plan = dict(job=1, recording=str(recording), guard=[], branch=BRANCHES[stem], hour=args["app open"]["hour"],
                                country=None, scheme="dark", least=False, page="overview", placements=[1],
                                states=["default"], hovers=0, size=[960, 600], scale=1.0)
                    run.console(stem + " dev widgets-job", ["dev", "widgets-job", "--plan", json.dumps(plan), "--session", session_id])
        finally:
            # Always ask the host to exit, including when a slow command exhausted the comparison budget.
            deadline = run.deadline
            run.deadline = max(deadline, time.monotonic() + 30)
            try:
                if via == "mcp" and time.monotonic() >= deadline:
                    run.console(stem + " cleanup", ["session", "stop", session_id])
                else:
                    ask("session stop", {"id": session_id})
            finally:
                run.deadline = deadline
        if focused:
            continue
        for name in (() if only else ("render", "export")):
            path = run.root / (session_id + "-direct" + Path(args[name]["out"]).suffix)
            # 'recording edit' can rename the session's own copy. Use the original private input here.
            reply = ask(name, dict(args[name], out=str(path)), "direct ")
            check_output(run, f"{via} {stem} direct {name}", path, reply)
        if not only or "dev widgets" in only:
            ask("dev widgets", dict(args["dev widgets"], out=str(run.root / (session_id + "-widgets"))))


def check_output(run, key, path, reply):
    present = path.is_file() and path.stat().st_size > 0
    run.require(key + " file or named refusal", present if reply.get("ok") else not present and reply.get("error", {}).get("code"))
    if not present:
        content = None
    elif path.suffix == ".csv":
        content = path.read_text(encoding="utf-8")
    else:
        with path.open("rb") as file:
            content = file.read(6).hex()
    run.keep(key + " written", content)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("rust", "ours", "inputs", "work"):
        parser.add_argument(name, type=lambda text: local(Path(text)))
    parser.add_argument("--profile", type=Path)
    parser.add_argument("--recording", choices=RECORDINGS, help="focus on one recording")
    parser.add_argument("--via", choices=["cli", "mcp"], help="focus on one hidden-session client")
    parser.add_argument("--only", action="append", help="select a command for offline, developer, session or simulator")
    parser.add_argument("--lane", choices=["offline", "invalid", "developer", "session", "guards", "simulator", "recorder", "sample", "crash"], default="offline")
    options = parser.parse_args()
    if options.only:
        names = set(examples(Path(), "", 0))
        developer = {name for name in names if name.startswith("dev ")} - {"dev widgets", "dev record"}
        hidden = {name for name in names if name.startswith(("app ", "session "))}
        files = {"recording info", "recording branches", "data read", "data export"}
        session_only = {"recording edit", "render", "export", "dev widgets"}
        choices = {"simulator": set(SIMULATOR), "developer": developer,
                   "session": hidden | files | session_only,
                   "offline": names - hidden - developer - TRAY - session_only - {"dev record"}}
        unknown = set(options.only) - choices.get(options.lane, set())
        if unknown:
            parser.error(f"unsupported selection for {options.lane}: {sorted(unknown)}")
    if options.inputs.is_file():
        options.inputs = options.inputs.parent
    print("planted differences found", planted(), flush=True)
    folder = options.work.resolve() / options.lane
    sample = options.recording or options.only or options.lane in {"sample", "guards", "crash", "recorder"}
    deadline = time.monotonic() + (120 if sample else 600)
    runs = [Run(options, side, program, folder, deadline) for side, program in (("rust", options.rust), ("ours", options.ours))]
    registry = None
    for run in runs:
        try:
            registry = exercise(run, options, registry)
        except (TimeoutError, subprocess.TimeoutExpired, BrokenPipeError, RuntimeError) as error:
            run.require(str(error), False)
        finally:
            if run.server:
                run.server.close()
        if time.monotonic() >= deadline:
            break
    rust, ours = runs
    differences = compare(rust.replies, ours.replies)
    (folder / "differences.json").write_text(json.dumps(differences, indent=2), encoding="utf-8")
    failures = {run.root.name: run.failures for run in runs if run.failures}
    (folder / "failures.json").write_text(json.dumps(failures, indent=2), encoding="utf-8")
    slower = []
    with (folder / "times.tsv").open("w", encoding="utf-8") as out:
        print("case", "Rust ms", "Blood ms", "slower", sep="\t", file=out)
        for name in dict.fromkeys([*rust.times, *ours.times]):
            elapsed, other = rust.times.get(name), ours.times.get(name)
            is_slower = elapsed is not None and other is not None and other > elapsed
            print(name, elapsed, other, "yes" if is_slower else "", sep="\t", file=out)
            if is_slower:
                slower.append(name)
    print(len(rust.replies), "cases,", len(differences), "differences,", len(slower), "slower")
    for row in differences:
        print(*row)
    return int(bool(differences or rust.failures or ours.failures))


if __name__ == "__main__":
    raise SystemExit(main())
