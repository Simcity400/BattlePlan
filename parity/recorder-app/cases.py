"""cases.py OURS.json RUST.json: every state of the recorder's panel that can be told without a game, for `dev panel` of both programs. Made up; no Blood code is asked.
They are the same but for one thing: in the Rust panel the first stop of the keyboard is the title bar, which shows nothing there and does nothing. Ours has no such stop, so Rust gets a Tab more."""
import base64
import json
import sys

HOUR = 43_817_880
CLOCK = 1_766_620_800_000
UUID = "a65471ca-a1de-4239-976c-b1ea62fd4460"
FLAG = {"number": 7, "width": 82, "height": 52, "pixels": base64.b64encode(bytes(b for at in range(82 * 52) for b in (at % 251, at // 82 * 4, 90, 255))).decode()}
LONG = "A campaign with a name that goes on and on until nothing of it fits any more"


def shot(phase, **more):
    base = {"phase": phase, "isGameRunning": phase != "noGame", "campaign": UUID, "recording": "C:/games/recordings/SPR 1936.battleplan", "name": "SPR 1936", "hour": HOUR, "firstHour": HOUR - 17_880,
            "savedBytes": 1_044_380_912, "spoolBytes": 83_112_004, "sizeBytes": 1_044_380_912, "startedAt": CLOCK - 5_025_000, "isAutomatic": True, "session": "s", "sessionKey": 4, "flag": 7, "waiting": 0, "revision": 1}
    return {name: value for name, value in {**base, **more}.items() if value is not None}


def updates(status, **more):
    return {"enabled": True, "status": status, "channel": "nightly", "build": "nightly", "currentVersion": "0.9.1-nightly.4", "releases": [], "unlisted": False, "checkedAt": CLOCK - 7_200_000, "downgrade": False, "revision": 1, **more}


def settings(**more):
    return {"recordEveryCampaign": True, "autoSave": True, "showAfterSave": False, "firstSaveSeen": True, "startWithReplay": True, "campaigns": {}, "recordingsFolder": "C:\\games\\recordings", "startsWithWindows": True, **more}


def unsaved(status, **more):
    return {"session": "s" + status, "campaign": UUID, "recording": None, "name": "ITA 1937", "firstHour": HOUR - 17_880, "lastHour": HOUR, "spoolBytes": 83_112_004, "status": status, "flag": None, **more}


def saved(at):
    return {"path": f"C:\\games\\recordings\\Campaign {at} {'long ' * (at % 9)}.battleplan", "firstHour": HOUR - 17_880, "lastHour": HOUR + at * 24, "bytes": 1_044_380_912 // (at + 1), "flag": 7 if at % 2 == 0 else None}


def notice(tone, title, **more):
    return {"tone": tone, "title": title, **more}


cases = []


def case(name, snapshot, **more):
    cases.append({"name": name, "snapshot": snapshot, "flags": [FLAG], "scheme": "dark", "scale": 1.0, "clock": CLOCK, "seconds": 0.0, **more})


for phase in ("noGame", "notRecording", "waitingForCampaign", "connecting", "recording", "saving", "saved", "discarded", "unsaved"):
    case(f"phase-{phase}", shot(phase))
    case(f"bare-{phase}", shot(phase, campaign=None, recording=None, name=None, hour=None, firstHour=None, savedBytes=None, spoolBytes=None, sizeBytes=None, flag=None, isAutomatic=False, sessionKey=None, session=None))
    case(f"compact-{phase}", shot(phase), isCompact=True)
case("trying", shot("notRecording", isTrying=True))
case("trying-connecting", shot("connecting", isTrying=True))
case("long-name", shot("recording", name=LONG, flag=None, isContinued=True))
case("stopping", shot("recording", isStopping=True))
for name, prompt in {"quit": (True, False), "discard": (False, True), "both": (True, True)}.items():
    case(f"asked-{name}", shot("recording", prompt={"id": 3, "isQuitting": prompt[0], "isDiscarding": prompt[1], "sessionKey": 4}))
    case(f"asked-{name}-compact", shot("recording", isContinued=True, prompt={"id": 3, "isQuitting": prompt[0], "isDiscarding": prompt[1], "sessionKey": 4}), isCompact=True)
case("stop", shot("recording"), acts=["toggleAsk"])
case("stop-discard", shot("recording"), acts=["toggleAsk", "askDiscard"])
case("stop-saving", shot("recording"), acts=["toggleAsk", {"stop": False}])
case("stop-discarding", shot("recording"), acts=["toggleAsk", "askDiscard", {"stop": True}])
case("stop-refused", shot("recording"), acts=["toggleAsk", {"stop": False}], replies=[{"prompt": {"fault": {"cause": "inUse", "details": "sharing violation (32)\nat spool.rs:41"}, "discard": False, "sessionKey": 4}}])
for name, problem in {
    "stopped-early": notice("error", "Recording Stopped Early", problem="stoppedEarly", fix="showFiles", reason="Another program is using it.", details="sharing violation (32)\nat spool.rs:41"),
    "hours": notice("warning", "Hours Not Recorded", problem="hoursNotRecorded", quantity="3 Hours", details="dropped_frames 3"),
    "not-connected": notice("warning", "Not Connected Yet", problem="notConnected", reason="It keeps trying.", fix="again"),
    "folder": notice("error", "Recordings Folder Unwritable", fix="chooseFolder"),
    "disk": notice("error", "Disk Full", fix="showFolder", details="os error 112"),
}.items():
    for phase in ("recording", "unsaved", "notRecording"):
        case(f"problem-{name}-{phase}", shot(phase, problem=problem))
case("waiting", shot("noGame", waiting=2, waitingName="GER 1939"))
case("waiting-one", shot("recording", waiting=1, waitingName="GER 1939"))
case("behind", shot("recording", behind=17))
case("unknown-build", shot("recording", buildWarning="This version of the game isn\u2019t known yet."))
case("folders-unread", shot("noGame", foldersUnread="denied"))
for reason in ("off", "elsewhere", "settings", "notAdmitted"):
    case(f"omitted-{reason}", shot("saved", omitted={"loads": 2, "hours": 31, "reason": reason}))
case("everything", shot("recording", behind=17, buildWarning="Unknown.", waiting=2, waitingName="GER 1939", foldersUnread="denied", problem=notice("error", "Recording Stopped Early", problem="stoppedEarly", fix="showFiles")), updatesUnread="The feed can\u2019t be reached.")
for name, state in {
    "disabled": updates("disabled", enabled=False, build="development", message="Updates are off in builds made outside the release pipeline."), "idle": updates("idle"), "checking": updates("checking"), "none": updates("no-stable-release", channel="stable"),
    "current": updates("up-to-date"), "available": updates("available", availableVersion="0.9.2-nightly.1"), "downloading": updates("downloading", availableVersion="0.9.2-nightly.1", downloadPercent=41.0),
    "downloaded": updates("downloaded", availableVersion="0.9.2-nightly.1", downloadedVersion="0.9.2-nightly.1"), "blocked": updates("downloaded", availableVersion="0.9.2-nightly.1", downloadedVersion="0.9.2-nightly.1", installBlocked="A campaign is being recorded."),
    "failed-check": updates("error", errorContext="check", message="The feed can\u2019t be reached."), "failed-download": updates("error", availableVersion="0.9.2-nightly.1", errorContext="download", message="The download stopped."),
    "switch": updates("downloaded", availableVersion="0.9.0", downloadedVersion="0.9.0", downgrade=True),
}.items():
    case(f"update-{name}", shot("noGame", campaign=None, name=None), updates=state)
    case(f"update-{name}-settings", shot("noGame", campaign=None, name=None), updates=state, settings=settings(), acts=[{"view": "settings"}])
case("update-asked", shot("noGame"), updates=updates("downloaded", availableVersion="0.9.2-nightly.1", downloadedVersion="0.9.2-nightly.1"), acts=["updatePress"])
case("settings-reading", shot("noGame"), acts=[{"view": "settings"}])
case("settings", shot("recording"), settings=settings(), acts=[{"view": "settings"}])
case("settings-off", shot("noGame"), settings=settings(recordEveryCampaign=False, autoSave=False, showAfterSave=True, startWithReplay=False, startsWithWindows=False, recordingsFolder="C:\\games\\recordings\\a folder with a long name\\and another one"), acts=[{"view": "settings"}])
case("settings-unread", shot("noGame"), settings=settings(foldersUnread="denied", warning="The old settings were kept."), acts=[{"view": "settings"}])
case("settings-campaign", shot("recording"), settings=settings(campaigns={UUID: {"record": False, "next": "newFile"}}))
case("settings-refused", shot("noGame"), acts=[{"view": "settings"}], replies=[{"settings": {"asked": 0, "fault": {"cause": "denied", "details": "settings.json: Access is denied. (os error 5)"}}}])
case("list-reading", shot("recording"), acts=[{"view": "recordings"}])
for count in (0, 2, 40):
    rows = {"unsaved": [unsaved(one) for one in ("recording", "waiting", "recovered", "saving")] if count else [], "saved": [saved(at) for at in range(count)], "unreadable": {"isWhole": False, "detail": "3 files"} if count == 2 else None}
    case(f"list-{count}", shot("recording"), recordings=rows, settings=settings(), acts=[{"view": "recordings"}])
two = {"unsaved": [unsaved("waiting")], "saved": [saved(0), saved(1)], "unreadable": None}
case("list-unreadable", shot("noGame"), recordings={"unsaved": [], "saved": [], "unreadable": {"isWhole": True, "detail": "Access is denied."}}, acts=[{"view": "recordings"}])
case("list-menu", shot("noGame"), recordings=two, acts=[{"view": "recordings"}, {"rowMenu": saved(1)["path"]}])
case("list-discard", shot("noGame"), recordings=two, acts=[{"view": "recordings"}, {"askDiscardWaiting": "swaiting/" + UUID}])
case("list-refused", shot("noGame"), acts=[{"view": "recordings"}], replies=[{"listed": {"fault": {"cause": "denied", "details": "x"}}}])
case("open-refused", shot("saved"), replies=[{"opened": {"what": {"recording": "C:/x.battleplan"}, "fault": {"cause": "missing", "details": "x"}}}])
case("record-refused", shot("notRecording"), replies=[{"recorded": {"fault": {"cause": "said", "words": "The game has just ended."}}}])
case("wait-by-tag", shot("saved"), replies=[{"waiting": {"session": "s", "campaign": UUID, "discard": False, "why": "the content stack could not be read"}}])
for name, snapshot, more in (("recording", shot("recording"), {}), ("settings", shot("noGame"), {"settings": settings(), "acts": [{"view": "settings"}]}), ("list", shot("noGame"), {"recordings": two, "acts": [{"view": "recordings"}]})):
    case(f"light-{name}", snapshot, scheme="light", **more)
    case(f"scale-{name}", snapshot, scale=1.5, **more)
    case(f"large-{name}", snapshot, typeSize=1.2, **more)
    for keys in (1, 2, 4):
        case(f"tab{keys}-{name}", snapshot, keys=["Tab"] * keys, **more)
for name, at in {"title": (340, 16), "card": (300, 80), "foot": (340, 200)}.items():
    case(f"hover-{name}", shot("recording"), pointer=list(at))
open(sys.argv[1], "w", encoding="utf-8").write(json.dumps(cases, indent=1))
open(sys.argv[2], "w", encoding="utf-8").write(json.dumps([{**one, "keys": ["Tab", *one["keys"]]} if "keys" in one else one for one in cases], indent=1))
print(len(cases), "cases")
