"""Drives the taping Rust app headless through its eleven built-in pages, with folders of its own, and leaves what its renderer was
told and drew in a tape (Python 3.11+). Imported by compare.py; nothing of the user's own folders is read or written."""
import json
import os
from pathlib import Path
import shutil
import subprocess

PAGES = "overview country-overview politics diplomacy economy research army air navy occupation intelligence".split()
FOLDERS = {"LOCALAPPDATA": "local", "APPDATA": "roaming", "XDG_DATA_HOME": "local", "XDG_CONFIG_HOME": "roaming", "XDG_CACHE_HOME": "cache",
           "BATTLEPLAN_AGENT_DIR": "agent", "BATTLEPLAN_CACHE": "cache", "BATTLEPLAN_FORM_CACHE": "forms", "BATTLEPLAN_CAPTURES": "captures"}
FIRST, LATER = "60801000", "60850000"


def record(app, recording, game, user, scheme, scale, home, tape):
    """Every page: shown, scrolled, hovered, stepped by a day; then the economy played, two widgets expanded with a menu open, and a far
    jump. Answers how many commands the app refused."""
    home.mkdir(parents=True)
    for part in {*FOLDERS.values(), "data"}:
        (home / part).mkdir(exist_ok=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith("BATTLEPLAN_")}
    env |= {key: str(home / part) for key, part in FOLDERS.items()}
    env |= {"BATTLEPLAN_CLI_SHIM": "1", "BATTLEPLAN_REFERENCE_CARD": str(tape), "BATTLEPLAN_REFERENCE_CLOCK": "1", "BATTLEPLAN_SHADER_COMPILER_DIR": str(app.parent)}
    refused = []

    def ask(*words, session=True):
        done = subprocess.run([str(app), *words, *(["--session", "d2"] if session else []), "--data", str(home / "data")], env=env, capture_output=True, stdin=subprocess.DEVNULL, timeout=900)
        said = done.stdout.decode("utf-8", "replace").strip().splitlines()
        reply = json.loads(said[-1]) if said else {}
        if not reply.get("ok"):
            refused.append(" ".join(words))
            print("refused:", " ".join(words), json.dumps(reply.get("error")) if reply else done.stderr.decode("utf-8", "replace")[-300:], flush=True)

    wide, high = (round(edge * float(scale)) for edge in (1500, 950))
    ask("session", "start", "d2", "--size", f"{wide}x{high}", "--scale", scale, "--scheme", scheme, "--idle", "15", session=False)
    try:
        ask("app", "settings", "--set", f"folders.game={game}", "--set", f"folders.user={user}")
        ask("app", "show", "analytics")
        ask("app", "open", str(recording), "--hour", FIRST, "--timeout", "600")
        for page in PAGES:
            ask("app", "show", f"page:{page}", "--timeout", "120")
            ask("app", "wait", "--seconds", "0.3")
            ask("app", "scroll", "at:900,500", "--by", "-3")
            ask("app", "scroll", "at:900,500", "--by", "3")
            ask("app", "hover", "at:700,420")
            ask("app", "playback", "--step", "24", "--timeout", "60")
            ask("app", "wait", "--seconds", "0.2")
        ask("app", "show", "page:economy", "--timeout", "120")
        ask("app", "playback", "--play", "--speed", "3")
        ask("app", "wait", "--seconds", "1")
        ask("app", "playback", "--pause")
        for widget in ("economy/1", "economy/2"):
            ask("app", "widget", widget, "--expand")
            ask("app", "wait", "--seconds", "0.4")
            ask("app", "widget", widget, "--menu", "settings")
            ask("app", "wait", "--seconds", "0.2")
            ask("app", "widget", widget, "--menu", "close")
            ask("app", "widget", widget, "--restore")
        ask("app", "playback", "--seek", LATER, "--timeout", "60")
        ask("app", "wait", "--seconds", "0.3")
    finally:
        ask("session", "stop", "d2", session=False)
    shutil.rmtree(home, ignore_errors=True)
    return len(refused)
