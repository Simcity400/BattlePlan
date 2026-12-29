"""Inputs come from the Rust registry. Every command must have a case, including a newly registered one."""

import re


GROUPS = "schema,library,data,export,session,app,record,dev"
SESSION = "proof"
FLEETS = "GER:1936 vs ENG:1936"
SIMULATOR = {
    "simulator catalogue": {"fields": ["enemies"]},
    "simulator setup": {"setup": FLEETS},
    "simulator run": {"setup": FLEETS, "battles": 1},
    "simulator search": {"setup": FLEETS, "goal": "win-chance", "fleets": 1},
}


def examples(root, recording, hour):
    read = dict(recording=recording, dataset="world.countries", hour=hour, limit=3)
    picture = dict(recording=recording, target="page:overview", size="480x270")
    out = str(root / "capture")
    absent = str(root / "absent")
    # The recorder addresses runs by their stored branch IDs. All three inputs have
    # branch 1 at this hour (R3/queries.txt). The app uses its own branch numbers.
    branch, first = "1", "60759371"
    return {
        "schema": {"command": ["data", "read"]},
        "library list": {"folder": str(root / "library")},
        "recording info": {"recording": recording},
        "recording branches": {"recording": recording},
        "data datasets": {"match": "manpower"},
        "data describe": {"dataset": "world.countries"},
        "data read": read,
        "data export": dict(recording=recording, dataset="world.countries", hour=hour, out=str(root / "countries.csv")),
        "render": dict(picture, hour=hour, out=str(root / "frame.png")),
        "export": dict(picture, **{"from": hour, "to": hour + 1}, out=str(root / "clip.gif")),
        "session start": {"id": SESSION, "fromProfile": True, "size": "960x600", "idle": 5},
        "session list": {"id": SESSION},
        "app open": {"recording": recording, "hour": hour},
        "app playback": {"seek": str(hour + 1), "pause": True},
        "app show": {"place": "page:overview"},
        "app wait": {"seconds": 0.05},
        "app state": {"fields": ["playhead", "page"]},
        "app ui": {"match": "Play"},
        "app widget": {"widget": "overview/1"},
        "app page": {"page": "overview"},
        "app settings": {"set": {"appearance.scheme": "Dark"}},
        "app hover": {"target": "at:100,200"},
        "app click": {"target": "at:100,200"},
        "app key": {"combo": "Escape"},
        "app type": {"text": "zoom"},
        "app scroll": {"target": "at:100,200", "by": -3},
        "app drag": {"target": "at:100,200", "by": "20,0"},
        "app resize": {"size": "1024x640"},
        "app shot": {"maxEdge": 320},
        "app map": {"report": True},
        "recording edit": {"recording": recording, "name": "Test campaign"},
        "session stop": {"id": SESSION},
        "record status": {},
        "record start": {"timeout": 1},
        "record stop": {},
        "record settings": {},
        # No game or live recorder. These ask the tool to validate a private capture or refuse a named prerequisite.
        "dev record": {"args": ["--out", out, "--invalid"]},
        "dev detach": {"args": ["--out", absent]},
        "dev refresh": {"args": ["--out", absent]},
        "dev finalize": {"args": [absent, "--out", out]},
        "dev inspect": {"args": [recording, "--characters", "Hein", "--hour", first, "--branch", branch]},
        "dev commands": {"args": [recording]},
        "dev features": {"args": []},
        "dev clock": {"args": ["--pid", "invalid"]},
        "dev derived": {"args": [recording, "--game-dir", absent, "--user-dir", absent]},
        "dev sizes": {"args": [recording, "--json"]},
        "dev metrics": {"args": [recording, branch, first, first]},
        "dev oracle": {"args": [recording, absent + ".hoi4", "--hour", str(hour)]},
        "dev movement-oracle": {"args": ["--report", absent + ".json", "--invalid"]},
        "dev ship-name-witness": {"args": ["--hour", "invalid"]},
        "dev widgets": {"recording": recording, "widget": ["overview/1"], "hour": hour, "out": str(root / "widgets"),
                        "state": ["default"], "scheme": ["dark"], "parallel": 1, "size": "960x600"},
    }


def command_line(command, arguments):
    words = command["name"].split()
    named = arguments.copy()
    for key in command["positional"]:
        if key in named:
            value = named.pop(key)
            words.extend(value if isinstance(value, list) else [str(value)])
    for key, value in named.items():
        flag = "--" + re.sub("[A-Z]", lambda m: "-" + m[0].lower(), key)
        if isinstance(value, dict):
            for k, v in value.items():
                words.extend([flag, f"{k}={v}"])
        elif value is True:
            words.append(flag)
        elif isinstance(value, list):
            words.extend([flag, ",".join(map(str, value))])
        else:
            words.extend([flag, str(value)])
    return words


def missing(arguments, recording, absent):
    if arguments.get("recording") == recording:
        return dict(arguments, recording=absent)
    if recording in arguments.get("args", []):
        return {"args": [absent if value == recording else value for value in arguments["args"]]}
    return None
