"""The file dialogs and the message box on Linux, with a `zenity` of ours in place of the real one.

Without a portal both SDL and the library of the Rust app (rfd) start zenity and read what it prints. Ours writes down what it is asked
and gives the answer of the case. WANTED follows from what rfd asks of it for the same call (its zenity.rs), in SDL's spelling, and from
what the program has to say then. SDL lets an ending count in capitals too, which rfd does not and Windows does everywhere.
"""
import os
from pathlib import Path
import subprocess

STAND_IN = """#!/bin/sh
if [ "$1" = --version ]; then echo 4.0.1; exit 0; fi
for word in "$@"; do printf '%s\\n' "$word"; done > "$X7_ASKED"
printf '%s' "$X7_ANSWER"
exit "$X7_CODE"
"""
FILE = "/tmp/x7 Übung/Straße 日本 [1].json"
ENDING = "*.[jJ][sS][oO][nN]"
CASES = [
    ("a file", ["pick", "file", "Choose A Theme", "json"], FILE + "\n", 0, ["--title", "Choose A Theme", f"--file-filter=json | {ENDING}"], [FILE]),
    ("none", ["pick", "file", "Choose A Theme", "json"], "", 1, ["--title", "Choose A Theme", f"--file-filter=json | {ENDING}"], ["nothing"]),
    ("any program", ["pick", "any", "Choose A Program"], "/usr/bin/env\n", 0, ["--title", "Choose A Program"], ["/usr/bin/env"]),
    (
        "a place to save", ["pick", "save", "Export Theme", "json", "Page 1.json"], "/tmp/new.json\n", 0,
        ["--save", "--confirm-overwrite", "--filename", "Page 1.json", "--title", "Export Theme", f"--file-filter=JSON | {ENDING}"], ["/tmp/new.json"],
    ),
    ("a folder", ["pick", "folder", "Choose A Folder", "/tmp"], "/tmp/x7 Übung\n", 0, ["--directory", "--filename", "/tmp/", "--title", "Choose A Folder"], ["/tmp/x7 Übung"]),
    ("a failure", ["alert", "X7 ä", "It didn’t work.\n\n/tmp/a & b"], "", 0,
     ["--question", "--switch", "--no-wrap", "--no-markup", "--icon", "dialog-error", "--title", "X7 ä", "--text", "It didn’t work.", "/tmp/a & b", "--extra-button", "OK"], []),
    ("zenity breaks off", ["pick", "any", "Choose A Program"], "", 5, ["--title", "Choose A Program"], ["failed: Could not run zenity: exit code 5"]),
]
WANTED = [line for name, _, _, _, words, said in CASES for line in (f"-- {name}", *words, "says", *said)]


def ask(program):
    folder = Path("/tmp/x7-zenity")
    folder.mkdir(exist_ok=True)
    (folder / "zenity").write_text(STAND_IN)
    (folder / "zenity").chmod(0o755)
    out = []
    for name, command, answer, code, _, _ in CASES:
        written = folder / "asked.txt"
        written.unlink(missing_ok=True)
        given = dict(os.environ, PATH=f"{folder}:{os.environ['PATH']}", X7_ASKED=str(written), X7_ANSWER=answer, X7_CODE=str(code))
        said = subprocess.run([program, *command], env=given, capture_output=True, text=True, timeout=30).stdout.splitlines()
        words = written.read_text().splitlines() if written.exists() else ["zenity was never asked"]
        out += [f"-- {name}", *[word for word in words if word not in ("--file-selection", "--separator=", "")], "says", *said]
    return out
