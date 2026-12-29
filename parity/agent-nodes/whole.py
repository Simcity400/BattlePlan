"""Every command of the app and every MCP tool once over fixture8, ours beside Rust, and each field that differs. See agent-nodes.toml.

    python whole.py play SIDE PROGRAM INPUTS PROFILE OUT [--only NAME ..]   one program; SIDE is `rust` or `ours`
    python whole.py siblings PROGRAM INPUTS OUT                             Windows developer tools with and without the CLI
    python whole.py compare OUT [--all]                                     every path that differs, once, with an example

`play` keeps every answer in OUT/SIDE/answers.jsonl, and the file of `app state --debug` beside it. What differs on purpose is a line of
MEANT with its reason. A play without a window needs the card: run it below `tools/blood.py ticket card`."""

import argparse
import json
from pathlib import Path
import re
import shutil
import sys
import time
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "A6"))
from compare import GROUPS, Run, envelope  # noqa: E402

HOUR = 60759371
LATER = HOUR + 24 * 30


def steps(recording, out):
    """Name, tool, arguments. Between two answers of the same tool the name says which."""
    app = lambda tool, **args: (f"app {tool}", args)
    yield "library", "library list", {"folder": str(recording.parent)}
    yield "info", "recording info", {"recording": str(recording)}
    yield "branches", "recording branches", {"recording": str(recording)}
    yield "datasets", "data datasets", {}
    yield "describe", "data describe", {"dataset": "world.countries"}
    yield "read", "data read", {"recording": str(recording), "dataset": "world.score", "hour": LATER, "limit": 20}
    yield "read a history", "data read", {"recording": str(recording), "dataset": "world.score", "from": HOUR, "to": LATER, "every": "week", "keys": ["GER"]}
    yield "schema", "schema", {}
    yield "sessions", "session list", {}
    yield "open", *app("open", recording=str(recording), hour=LATER, state=True)
    yield "state", *app("state")
    yield "debug", *app("state", debug=True)
    yield "ui", *app("ui", all=True, limit=0)
    yield "ui, first ones", *app("ui")
    yield "ui, one role", *app("ui", role="button", limit=5)
    yield "ui, within a widget", *app("ui", within="Factories")
    yield "ui, a word", *app("ui", match="factories")
    yield "ui, not deep", *app("ui", depth=2)
    yield "pages", *app("page")
    for page in ("overview", "country-overview", "politics", "diplomacy", "economy", "research", "army", "air", "navy", "occupation", "intelligence"):
        yield f"show {page}", *app("show", place=f"page:{page}")
        yield f"ui of {page}", *app("ui", all=True, limit=0)
        yield f"widget of {page}", *app("widget", widget=f"{page}/1", values=True)
    yield "show overview again", *app("show", place="page:overview")
    yield "menu", *app("widget", widget="overview/1", menu="settings", ui=True)
    yield "state with a menu", *app("state")
    yield "menu closed", *app("widget", widget="overview/1", menu="close")
    yield "option", *app("widget", widget="overview/1", title="Named here", zoom=110)
    yield "option undone", *app("widget", widget="overview/1", reset=True)
    yield "expand", *app("widget", widget="overview/1", expand=True)
    yield "ui expanded", *app("ui", all=True, limit=0)
    yield "debug expanded", *app("state", debug=True)
    yield "restore", *app("widget", widget="overview/1", restore=True)
    yield "hover", *app("hover", target="at:400,300")
    yield "click", *app("click", target="Country Overview", state=True)
    yield "click by a name twice there", *app("click", target="Factories")
    yield "key", *app("key", combo="Escape")
    yield "type unfocused", *app("type", text="zoom")
    yield "scroll", *app("scroll", target="at:900,700", by=300)
    yield "drag", *app("drag", target="at:900,700", by="20,0")
    yield "wait", *app("wait", seconds=0.1)
    yield "wait for a picture", *app("wait", pictured=True)
    yield "seek", *app("playback", seek=str(LATER + 5))
    yield "step", *app("playback", step=-1)
    yield "speed", *app("playback", speed=3)
    yield "settings", *app("settings")
    yield "settings, a word", *app("settings", match="motion")
    yield "set", *app("settings", set={"appearance.motion": "Reduced"})
    for section in ("folders", "appearance", "map", "widgets", "key-bindings", "about"):
        yield f"show {section}", *app("show", place=f"settings:{section}")
        yield f"ui of {section}", *app("ui", all=True, limit=0)
    yield "click Settings beside its dialog", *app("click", target="Settings")
    yield "show the map", *app("show", place="map", timeout=100)
    yield "map pictured", *app("wait", pictured=True, timeout=100)
    yield "report", *app("map", report=True, timeout=60)
    yield "state on the map", *app("state")
    yield "debug on the map", *app("state", debug=True)
    yield "ui of the map", *app("ui", all=True, limit=0)
    yield "map moved", *app("map", move="1000.5,900.25,300.1")
    yield "map framed", *app("map", frame="province:3838")
    yield "map mode", *app("map", mode="terrain", report=True, timeout=60)
    yield "map mode unknown", *app("map", mode="no-such-mode")
    yield "hover the map", *app("hover", target="map:1000,900")
    yield "map mode back", *app("map", mode="default")
    yield "new page", *app("page", new="Mine")
    yield "page added to", *app("page", page="Mine", add="factories/race")
    yield "debug after it", *app("state", debug=True)
    yield "key Space after it", *app("key", combo="Space", state=True)
    yield "paused after it", *app("playback", pause=True)
    yield "resize", *app("resize", size="1280x720", scale=1.1)
    yield "ui after it", *app("ui", limit=3)
    yield "shot", *app("shot", maxEdge=320)
    yield "sessions with one", "session list", {}
    yield "render", "render", {"recording": str(recording), "target": "page:overview", "hour": LATER, "size": "960x600", "out": str(out / "frame.png")}
    yield "render a map", "render", {"recording": str(recording), "target": "map", "hour": LATER, "size": "960x600", "camera": "1000,900,600", "out": str(out / "map.png")}
    yield "export", "export", {"recording": str(recording), "target": "page:overview", "from": LATER, "to": LATER + 1, "size": "480x270", "out": str(out / "clip.gif")}
    yield "export data", "data export", {"recording": str(recording), "dataset": "world.countries", "hour": LATER, "out": str(out / "countries.csv")}
    yield "widgets", "dev widgets", {"recording": str(recording), "widget": ["overview/1"], "hour": LATER, "out": str(out / "widgets"), "scheme": ["dark"], "state": ["default"], "parallel": 1, "size": "960x600"}
    yield from developer_tools(recording)
    yield "edit", "recording edit", {"recording": str(recording), "name": "Test campaign"}


def developer_tools(recording):
    yield "features", "dev features", {"args": []}
    yield "sizes", "dev sizes", {"args": [str(recording), "--json"]}
    yield "commands", "dev commands", {"args": [str(recording)]}


SESSIONED = re.compile(r"app |data read|data export|recording |render|export")


def play(options):
    limited()
    options.lane = "session"
    run = Run(SimpleNamespace(lane="session", profile=options.profile), options.side, options.program, options.out, time.monotonic() + 900)
    recording = run.root / "library/fixture8.battleplan"
    shutil.copyfile(options.inputs / "fixture8.battleplan", recording)
    run.begin(GROUPS)
    started = run.call("session start", "session start", {"id": "nodes", "fromProfile": True, "size": "1500x950", "scale": 0.9, "idle": 5})
    try:
        for name, tool, args in steps(recording, run.root):
            if options.only and name not in options.only and name != "open":
                continue
            if SESSIONED.match(tool) and envelope(started).get("ok"):
                args = {**args, "session": "nodes"}
            reply = envelope(run.call(name, tool, args))
            if args.get("debug") and reply.get("ok"):
                text = Path(reply["result"]["path"]).read_text(encoding="utf-8")
                run.keep(f"file of {name}", json.loads(text))
    finally:
        run.call("session stop", "session stop", {"id": "nodes"})
        run.server.close()


def limited():
    """This process and all that it starts share 8 GB and end with it."""
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = kernel.GetCurrentProcess.restype = wintypes.HANDLE
    kernel.SetInformationJobObject.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [wintypes.HANDLE, wintypes.HANDLE]
    job, limits = kernel.CreateJobObjectW(None, None), (ctypes.c_uint64 * 18)()
    limits[2], limits[15] = 0x200 | 0x2000, 8 << 30
    if not (kernel.SetInformationJobObject(job, 9, limits, ctypes.sizeof(limits)) and kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess())):
        raise OSError(ctypes.get_last_error())
    limited.job = job


# Paths, as `walk` writes them, that differ on purpose, and why. Third element: whether the field may be missing on one side.
MEANT = [
    (r"\.nodes.*\.depth$|accessibility\[\]\.depth$", "how deep a node lies in its own window", True),
    (r"\.(modified|started|waitedSeconds|seconds|pid|bytes|ref)$|sessions\[\]\.started", "a time, a size on the disk or a number of this one run", False),
    (r"^(?:recording info|mcp info) \.result\.analytics\.", "ours works its analytics out anew, so none in the file is stale", True),
    (r"^file of .* \.(flags|meter|intents|repaintCauses|dueFor|nextDue|failedSeen|filesTouchedOnFrame|heldWhilePlaying|colourUsage|memory|pagesSent.*|visible)$", "debug only: counts of work that ours doesn't have", True),
    (r"^file of .* \.(frames|resources|dashboard\.stats)\.", "debug only: what this run drew, read and kept", True),
    (r"^file of .* \.map\.landBattles$", "debug only: battles are read where the map shows them, below a height of 1500; null above it", True),
]
# What stops an answer altogether is told before all else and is never meant, except here: the program's folder needs battleplan-cli.exe for it.
NEEDS_CLI = {tool for _, tool, _ in developer_tools(Path("fixture8"))}


def siblings(options):
    """Run the same MCP requests on the desktop and on a private copy missing just its CLI."""
    program = options.program.resolve()
    cli = program.with_name("battleplan-cli.exe")
    out = options.out.resolve()
    deadline = time.monotonic() + 120
    developer = SimpleNamespace(lane="developer", profile=None)
    paired = Run(developer, "paired", program, out, deadline)
    console = Run(developer, "cli", cli, out, deadline)
    version = console.console("version", ["--version"])
    desktop_version = paired.console("version", ["--version"])
    assert version and desktop_version == version
    assert console.replies["cli version"]["exit"] == paired.replies["cli version"]["exit"] == 0

    alone = out / "without-cli"
    alone.mkdir()
    for path in program.parent.iterdir():
        if path.suffix.lower() == ".dll" or path == program or path.name == "battleplan-recorder.exe":
            shutil.copyfile(path, alone / path.name)
    missing = Run(developer, "missing", alone / program.name, out, deadline)
    outputs = {}
    fixture = options.inputs / "fixture8.battleplan"
    for run in (missing, paired):
        recording = run.root / "library" / fixture.name
        shutil.copyfile(fixture, recording)
        run.data_args = ["--data", str(run.root / "home")]
        try:
            run.begin("dev")
            for label, tool, args in developer_tools(recording):
                reply = envelope(run.call(label, tool, args))
                assert reply["command"] == tool
                if run is missing:
                    assert not reply["ok"] and reply["error"]["code"] == "dev.failed"
                    assert cli.name in reply["error"]["message"] and str(alone) in reply["error"]["message"]
                else:
                    assert reply["ok"] and reply["result"]["exitCode"] == 0
                    outputs[label] = reply["result"]["output"].strip()
        finally:
            if run.server:
                run.server.close()
        assert run.replies["mcp exit"]["exit"] == 0
    assert outputs["features"].startswith("features:")
    sizes = json.loads(outputs["sizes"].splitlines()[0])
    assert sizes["file_bytes"] == fixture.stat().st_size and sizes["hours"] == 1015
    assert "analysis" in json.loads(outputs["commands"].splitlines()[0])


def walk(a, b, path=""):
    """Every place where two answers part: its path without the numbers of lists, and the two values."""
    if isinstance(a, dict) and isinstance(b, dict):
        for key in [*a, *(key for key in b if key not in a)]:
            if key not in b:
                yield f"{path}.{key}", a[key], "<missing in ours>"
            elif key not in a:
                yield f"{path}.{key}", "<missing in Rust>", b[key]
            else:
                yield from walk(a[key], b[key], f"{path}.{key}")
    elif isinstance(a, list) and isinstance(b, list):
        if path.endswith(".nodes"):
            yield from nodes(a, b, path)
            return
        sides = [{one[key]: one for one in side} for side in (a, b) for key in ("name", "token", "n", "tag") if side and all(isinstance(one, dict) and key in one for one in side)]
        if len(sides) == 2 and len(sides[0]) == len(a) and len(sides[1]) == len(b):
            for name in [*sides[0], *(name for name in sides[1] if name not in sides[0])]:
                if name in sides[0] and name in sides[1]:
                    yield from walk(sides[0][name], sides[1][name], f"{path}[]")
                else:
                    yield f"{path}[]", sides[0].get(name, f"<{name}: missing in Rust>"), sides[1].get(name, f"<{name}: missing in ours>")
            if list(sides[0]) != list(sides[1]) and set(sides[0]) == set(sides[1]):
                yield f"{path}.order", list(sides[0]), list(sides[1])
            return
        if len(a) != len(b):
            yield f"{path}.length", len(a), len(b)
        for one, other in zip(a, b):
            yield from walk(one, other, f"{path}[]")
    elif type(a) is not type(b) or a != b:
        yield path, a, b


def nodes(a, b, path):
    """Nodes by role and name, whatever their order: both programs list them in the order in which their own window is laid."""
    sides = []
    for side in (a, b):
        held = {}
        for node in side:
            held.setdefault((node["role"], node["name"]), []).append(node)
        sides.append(held)
    left, right = sides
    for key in [*left, *(key for key in right if key not in left)]:
        ours, theirs = right.get(key, []), left.get(key, [])
        if len(ours) != len(theirs):
            yield f"{path}[{key[0]}].count", (key[1], len(theirs), theirs[-1:]), (len(ours), ours[-1:])
            continue
        for one, other in zip(theirs, ours):
            if "ref" in one or "ref" in other:
                r_ref, b_ref = one.get("ref", "<missing in Rust>"), other.get("ref", "<missing in ours>")
                if not (isinstance(r_ref, str) and r_ref.strip() and r_ref != "<missing in Rust>"
                        and isinstance(b_ref, str) and b_ref.strip() and b_ref != "<missing in ours>"):
                    yield f"{path}[{key[0]}].ref", (key[1], r_ref), b_ref
            for part in sorted((one.keys() | other.keys()) - {"ref", "depth"}):
                if (part == "box" and isinstance(one.get("box"), list) and isinstance(other.get("box"), list)
                        and len(one["box"]) == len(other["box"]) == 4
                        and all(abs(x - y) < 1.05 for x, y in zip(one["box"], other["box"]))):
                    continue
                if one.get(part) != other.get(part):
                    yield f"{path}[{key[0]}].{part}", (key[1], one.get(part)), other.get(part)


def body(reply):
    """What a caller reads: the envelope without the wrapping of the protocol, or the file. `stable` has read its text already."""
    content = reply.get("result", {}).get("content") if isinstance(reply, dict) and "jsonrpc" in reply else None
    return content[0]["text"] if content else reply


def answers(path):
    out = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        name, _, reply = json.loads(line)
        out[name] = body(reply)
    return out


def succeeded(answer):
    return not isinstance(answer, dict) or (answer.get("ok", True) is True and "error" not in answer)


def compare(options):
    rust, ours = (answers(options.out / side / "answers.jsonl") for side in ("rust", "ours"))
    found, meant, refused, tools = {}, {}, [], {f"mcp {name}": tool for name, tool, _ in steps(Path("fixture8"), Path())}
    if not rust or not ours:
        found.setdefault("no answers", []).append(("<empty>", len(rust), len(ours)))
    for name in [*rust, *(name for name in ours if name not in rust)]:
        if name not in rust or name not in ours:
            found.setdefault("answer missing", []).append((name, name in rust, name in ours))
            continue
        if succeeded(rust[name]) != succeeded(ours[name]):
            refused.append((name, *(side[name] for side in (rust, ours) if not succeeded(side[name]))))
        for path, a, b in walk(rust[name], ours[name]):
            line = f"{tools.get(name, name) if options.short else name} {path}"
            a_val = a[1] if isinstance(a, tuple) and len(a) == 2 and ".nodes[" in path else a
            missing = a_val == "<missing in Rust>" or b == "<missing in ours>"
            empty_bytes = path.endswith(".bytes") and ((a_val == 0) != (b == 0))
            bad_ref = path.endswith(".ref") and not (isinstance(a_val, str) and a_val.strip() and isinstance(b, str) and b.strip())
            reason = None if (empty_bytes or bad_ref) else next((why for pattern, why, may_miss in MEANT if (may_miss or not missing) and re.search(pattern, line)), None)
            (found if reason is None else meant).setdefault(line if reason is None else reason, []).append((name, a, b))
    cut = lambda value: json.dumps(value, ensure_ascii=False)[: options.width]
    alone = [(name, why) for name, why in refused if tools.get(name) not in NEEDS_CLI]
    for name, why in refused:
        print(f"REFUSED BY ONE ALONE  {name}: {cut(why.get('error'))}")
    for line, all_of in found.items():
        print(f"{len(all_of):5} {line}\n        Rust {cut(all_of[0][1])}\n        ours {cut(all_of[0][2])}")
    print(f"{len(rust)} answers, {len(found)} places differ, {len(meant)} kinds are meant:")
    for reason, all_of in meant.items():
        print(f"{len(all_of):5} {reason}, for example {cut(all_of[0][1])} and {cut(all_of[0][2])}")
    return 2 if alone else int(bool(found))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ways = parser.add_subparsers(dest="way", required=True)
    one = ways.add_parser("play")
    one.add_argument("side", choices=["rust", "ours"])
    for name in ("program", "inputs", "profile", "out"):
        one.add_argument(name, type=Path)
    one.add_argument("--only", nargs="*")
    pair = ways.add_parser("siblings")
    for name in ("program", "inputs", "out"):
        pair.add_argument(name, type=Path)
    two = ways.add_parser("compare")
    two.add_argument("out", type=Path)
    two.add_argument("--width", type=int, default=260)
    two.add_argument("--short", action="store_true", help="answers of one tool are told together")
    options = parser.parse_args()
    if options.way == "siblings":
        if sys.platform != "win32":
            parser.error("siblings needs the Windows desktop and its CLI")
        return siblings(options)
    return play(options) if options.way == "play" else compare(options)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
