"""Builds the Rust side: session.rs beside the Rust app's own crates, on Boat, and the app's own `journal-encode`.

    python blood/parity/Q5/reference.py TREE OUT

TREE: a worktree of the Rust app at the reference commit; it gets the file as an example of recorder. OUT gets journal-encode.exe and q5_session.exe:

    q5_session.exe made RECORDING ROOM [hours=N] [each=N] [from=RUN] [capture=HOURS] [loads=EVERY,BACK] [campaign=ID] [open]
        the journals and the game facts from which a recording was made, ROOM/session-1 and so on, one folder for each of its sessions. With
        `loads` the player loads the save of BACK hours ago after every EVERY hours
    q5_session.exe run ROOM SESSION STEP ..
        does one thing after the other to a session of a room, says what came of each, and ends without letting go of anything
    q5_session.exe room ROOM
        what lies in a room, and what its recordings say beside their cells
    q5_session.exe inspect RECORDING, characters RECORDING NEEDLE HOUR BRANCH
        what `dev inspect` prints
"""
from pathlib import Path
import shutil
import subprocess
import sys

tree, out = map(Path, sys.argv[1:3])
crate = tree / "crates/recorder"
(crate / "examples").mkdir(exist_ok=True)
shutil.copyfile(Path(__file__).with_name("session.rs"), crate / "examples/q5_session.rs")
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "dev-dependencies" not in text:
    more = "\n[dev-dependencies]\nblake3.workspace = true\nrecording-format.workspace = true\nreplay-columnar.workspace = true\n"
    manifest.write_text(text.replace("\n[lints]", more + "\n[lints]", 1), encoding="utf-8", newline="\n")
subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "recorder", "--example", "q5_session", "--bin", "journal-encode", "--out", str(out)], cwd=tree, check=True)
