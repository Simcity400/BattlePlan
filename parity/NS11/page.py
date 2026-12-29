"""The page of the naval simulator in both programs, step by step: the same clicks, then the nodes that a reader hears and the picture (Python 3.11+, Pillow).

    python page.py OURS RUST OUT [--recording FILE --hour H] [--size 1600x1000] [--scheme Dark|Light] [--only battle,play]

OURS and RUST are the two `battleplan.exe` with their libraries beside them, GAME_COPY the folder of a copy of the game. It needs a graphics card: run it inside
`python tools/blood.py ticket card -- ..`. Each program gets a home of its own below OUT, so nothing of a user is read or written. Exit 1 when a step's nodes differ.
A node that only one side has is a difference unless ALLOWED names it. The pictures lie in OUT/STEP.png, ours above Rust's, with how many pixels differ.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

from PIL import Image, ImageChops

ENEMY = "United States "
EDITORS = {"forces": "Task Forces", "designs": "Ship Designs", "research": "Research", "doctrine": "Doctrine", "admiral": "Admiral", "spirits": "Spirits And Advisors", "wings": "Air Wings", "support": "Sea And Air Support"}
STEPS = [
    ("battle", [("wait", "--seconds", "3"), ("click", "Naval Simulator"), ("wait", "--shown", "Add To Compare", "--timeout", "120"), ("wait", "--seconds", "8")]),
    ("search", [("click", "Find Best Fleet"), ("wait", "--seconds", "2")]),
    ("compare", [("click", "Compare"), ("wait", "--seconds", "2")]),
    ("added", [("click", "Add This Battle"), ("wait", "--seconds", "2")]),
    ("advanced", [("click", "Advanced"), ("wait", "--seconds", "2")]),
    *[(name, [("click", "Battle")] * (name == "forces") + [("click", ENEMY + title), ("wait", "--seconds", "2")]) for name, title in EDITORS.items()],
    ("fleet", [("click", "Back To The Battle"), ("click", "Choose A Fleet: United States"), ("wait", "--seconds", "2")]),
    ("saved", [("key", "Escape"), ("click", "Saved Battles"), ("wait", "--seconds", "2")]),
    ("recorded", [("key", "Escape"), ("click", "Recorded Battles"), ("wait", "--seconds", "20")]),
    ("share", [("key", "Escape"), ("click", "Share"), ("wait", "--seconds", "2")]),
    # Longer than any battle lasts on the page: both stand at its last hour then. Nothing is touched meanwhile.
    ("play", [("key", "Escape"), ("click", "Play The Battle"), ("wait", "--seconds", "60")]),
]
# What only one side tells: ours names groups, windows and dialogs for a reader; egui tells the letters inside a field a second time.
OURS_ALONE = {"window", "radio-group", "group", "dialog"}
RUST_ALONE = {"text-run"}


def session(side, program, out, asked):
    home = out / side
    shutil.rmtree(home, ignore_errors=True)
    (home / "home/BattlePlan").mkdir(parents=True)
    settings = {"version": 2, "document": json.loads((Path(__file__).with_name("settings.json")).read_text(encoding="utf-8"))}
    settings["document"]["folders"] = {"game": os.environ["GAME_COPY"]}
    settings["document"]["appearance"]["scheme"] = asked.scheme
    (home / "home/BattlePlan/settings.json").write_text(json.dumps(settings), encoding="utf-8")
    places = {name: str(home / "home") for name in ("LOCALAPPDATA", "APPDATA", "USERPROFILE")}
    env = {**os.environ, **places, "BATTLEPLAN_AGENT_DIR": str(home / "agent"), "BATTLEPLAN_CACHE": str(out / f"cache-{side}"), "HERE": "card"}

    def say(*words):
        done = subprocess.run([str(program), *words], cwd=Path(program).parent, env=env, capture_output=True, timeout=300)
        answer = json.loads(done.stdout or b"{}")
        if done.returncode:
            print(f"{side}: {' '.join(words)}: {done.returncode} {json.dumps(answer.get('error', {}))[:300]}")
        return answer.get("result", {})

    say("session", "start", "one", "--size", asked.size, "--idle", "10", "--keep", "--from-profile")
    try:
        if asked.recording:
            copy = home / Path(asked.recording).name
            shutil.copyfile(asked.recording, copy)
            say("app", "open", str(copy), "--session", "one")
            say("app", "playback", "--seek", asked.hour, "--session", "one")
        for name, words in steps_of(asked):
            for one in words:
                say("app", *one, "--session", "one")
            if asked.only and name not in asked.only:
                continue
            shutil.copyfile(say("app", "shot", "--session", "one")["path"], home / f"{name}.png")
            (home / f"{name}.json").write_text(json.dumps(say("app", "ui", "--all", "--limit", "0", "--session", "one").get("nodes", [])), encoding="utf-8")
    finally:
        say("session", "stop", "one")


def steps_of(asked):
    return [step for step in STEPS if step[0] != "recorded" or asked.recording]


def told(node):
    return node.get("role"), node.get("name"), json.dumps(node.get("value")), tuple(node.get("actions", []))


def main():
    asked = argparse.ArgumentParser(description=__doc__)
    for name in ("ours", "rust", "out"):
        asked.add_argument(name, type=Path)
    asked.add_argument("--recording")
    asked.add_argument("--hour", default="")
    asked.add_argument("--size", default="1600x1000")
    asked.add_argument("--scheme", default="Dark")
    asked.add_argument("--only", type=lambda text: text.split(","))
    asked = asked.parse_args()
    out = asked.out.resolve()
    for side, program in (("rust", asked.rust), ("ours", asked.ours)):
        session(side, program.resolve(), out, asked)
    bad = 0
    for name, _ in steps_of(asked):
        if asked.only and name not in asked.only:
            continue
        ours, rust = ([told(node) for node in json.loads((out / side / f"{name}.json").read_text(encoding="utf-8"))] for side in ("ours", "rust"))
        differ = [("ours", one) for one in ours if one not in rust and one[0] not in OURS_ALONE] + [("rust", one) for one in rust if one not in ours and one[0] not in RUST_ALONE]
        a, b = (Image.open(out / side / f"{name}.png").convert("RGB") for side in ("ours", "rust"))
        both = Image.new("RGB", (max(a.width, b.width), a.height + b.height))
        both.paste(a, (0, 0))
        both.paste(b, (0, a.height))
        both.save(out / f"{name}.png")
        pixels = sum(ImageChops.difference(a, b).convert("L").point(lambda level: 1 if level > 24 else 0).histogram()[1:2])
        print(f"{name}: {len(ours)} and {len(rust)} nodes, {len(differ)} differ, {pixels} pixels" + "".join(f"\n  only {side}: {str(one)[:200]}" for side, one in differ[:20]))
        bad += bool(differ)
    print(f"{bad} steps differ")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
