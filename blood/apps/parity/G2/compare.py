"""compare.py RUST BLOOD WORK [PART ..] [--all]: unit G2, the agent contract and the updater, against the Rust program.

RUST is what reference.py builds, BLOOD is parity_g2.main; WORK is a folder of our own outside the repository. Both programs get
their data folders there, so neither touches the user's. The updater hears only the feed that feed.py serves at 127.0.0.1.

  cases   command lines, requests, answers, refusals and JSON, drawn from the Rust app's contract (inputs.py)
  whole   the contract itself, all help, the tools of MCP; and the contract against crates/app-agent/schema-v3.json
  update  versions, feeds, signatures and the chosen channel (inputs_update.py)
  crypto  signatures and hashes against libsodium (crypto.py); needs a C compiler and libsodium's archive, in WORK or from its address
  talk    MCP, the channel between processes with each program serving the other, session folders (talk.py)
  feed    the updater at work, setup's folder, the pipe that setup asks (feed.py)
  ends    a session that ends and the window while the app closes (ends.py)

--all shows every difference instead of the first ones.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
CONTRACT = HERE.parents[3] / "crates" / "app-agent" / "schema-v3.json"
PARTS = ("cases", "whole", "update", "crypto", "talk", "feed", "ends")
words = [word for word in sys.argv[1:] if word != "--all"]
rust, blood, work = (Path(word).resolve() for word in words[:3])
parts = words[3:] or PARTS
shown = "1000000" if "--all" in sys.argv else "6"
work.mkdir(parents=True, exist_ok=True)
home = work / "home"
env = {**os.environ, "LOCALAPPDATA": str(home), "APPDATA": str(home), "BATTLEPLAN_CACHE": str(home / "cache"), "BATTLEPLAN_AGENT_DIR": "", "PYTHONIOENCODING": "utf-8", "PYTHONDONTWRITEBYTECODE": "1"}
failed = []


def run(*command, limit=1800):
    return subprocess.run([str(word) for word in command], env=env, timeout=limit).returncode


def lines(part, inputs=None):
    for side, program in (("rust", rust), ("blood", blood)):
        code = run(program, {"cases": "cases", "whole": "whole", "update": "update"}[part], *([inputs] if inputs else []), work / f"{part}.{side}")
        if code:
            print(f"{part}: {side} ended with {code}")
            return code
    return run(sys.executable, HERE / "lines.py", work / f"{part}.rust", work / f"{part}.blood", *([inputs] if inputs else []), "--list", shown)


def contract():
    """What the app gives as its contract, against the file that agents and tests read."""
    said = (work / "whole.blood").read_text(encoding="utf-8")
    ours = json.loads(said[said.index("== contract\n") + 12:said.index("\n== overview\n")])
    theirs = json.loads(CONTRACT.read_text(encoding="utf-8"))
    build = ours.pop("build", None)
    theirs.pop("build", None)
    same = json.dumps(ours, sort_keys=True) == json.dumps(theirs, sort_keys=True)
    print(f"the contract {'equals' if same and build else 'DIFFERS FROM'} schema-v3.json but for `build`: {len(ours['commands'])} commands, {len(ours['$defs'])} definitions")
    return not (same and build)


for part in parts:
    if part not in PARTS:
        sys.exit(__doc__)
    if part in ("cases", "update"):
        inputs = work / f"{part}.jsonl"
        bad = run(sys.executable, HERE / ("inputs.py" if part == "cases" else "inputs_update.py"), inputs) or lines(part, inputs)
    elif part == "whole":
        bad = lines(part)
        bad = contract() or bad
    elif part == "crypto":
        rfc = work / "rfc8032.txt"
        bad = (run(sys.executable, HERE / "crypto.py", "lay", work / part, "--from", work, *(["--rfc", rfc] if rfc.is_file() else [])) or run(blood, "crypto", work / part / "crypto.txt", work / part / "crypto.blood")
               or run(sys.executable, HERE / "crypto.py", "compare", work / part))
    elif part == "ends":
        bad = os.name == "nt" and run(sys.executable, HERE / "ends.py", rust, blood)
    else:
        bad = run(sys.executable, HERE / f"{part}.py", rust, blood, work / part)
    if bad:
        failed.append(part)
print(f"G2: {len(parts)} parts compared, {f'DIFFERENT: {failed}' if failed else 'all equal'}")
sys.exit(bool(failed))
