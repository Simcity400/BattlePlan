"""Asks the Rust programs what two folders of recordings hold: the ones the Rust tests wrote and what our writer made of them.

    python judge.py RUST OURS REFERENCE CLI WORK [PART OF]

Each recording below RUST has to be in OURS under the same path. REFERENCE and CLI are the programs of `reference`, the CLI with the
app beside it. Of both files are compared, byte for byte: a digest of every column over every hour, of the facts, the words and the
standings; the answer of every dataset with every parameter at two hours of each history, read with the installation beside the
recording when there is one; what `recording info`, `recording branches` and `dev inspect` say. What may differ is where and how often
the file was written. A question that either program refuses is a fault, also when both files are refused alike: no damaged recording
belongs into RUST. PART OF takes one part of the recordings, from 0. It needs nothing of the repository, so it runs on Boat as well,
under Wine.
"""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

# How the file lies on the disk: its format and revision, the link of a chain that says where the one before it lies, and what a writer notes for itself.
OF_THE_FILE = re.compile(r'^(file format .* runs|named "(recorder\.records|recorder\.resume|format\.[a-z]+)" bytes .*$)')
ASKED = ("digests", "hours", "answers", "recording info", "recording branches", "dev inspect")
# The exporter refuses map-world-unrecorded one time in twelve, with the same file: some of its threads read the content before the recording's own tables
# stand, and it says that one question was answered in two ways. A refusal that is the file's comes every time.
TRIES = 4
OF_THE_REPLY = ("path", "bytes", "revision")


def main(rust, ours, reference, cli, work, part=0, of=1):
    rust, ours, work = (Path(folder).resolve() for folder in (rust, ours, work))
    environment = {**os.environ, **{name: str(work / "apart") for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE", "BATTLEPLAN_FORM_CACHE", "BATTLEPLAN_AGENT_DIR")}}
    (work / "apart").mkdir(parents=True, exist_ok=True)

    def ask(program, *words):
        asked = subprocess.run([*([] if os.name == "nt" else ["wine"]), program, *map(str, words)], env=environment, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", errors="replace")
        return asked.returncode, asked.stdout, asked.stderr

    def told(file, folder):
        """Everything the programs say of a file, by the name of the question, and what they say beside it."""
        shutil.rmtree(folder, ignore_errors=True)
        game, user = (file.parent / "game", file.parent / "user")
        user = user if user.is_dir() else game / "user"
        for place, name in ((game, "game"), (user, "user")):
            if not place.is_dir():
                (work / "none" / name).mkdir(parents=True, exist_ok=True)
        game, user = (place if place.is_dir() else work / "none" / name for place, name in ((game, "game"), (user, "user")))
        said, beside = {}, {}
        for question, words in {"digests": ["digests", file, "--out", folder / "digests"], "hours": ["hours", "x", file, "--out", folder / "hours"]}.items():
            said[question], _, beside[question] = ask(reference, *words)
        chosen, hours = {}, folder / "hours" / "two.txt"
        some = folder / "hours" / "x.20.txt"
        for line in some.read_text(encoding="utf-8").splitlines() if some.is_file() else []:
            chosen.setdefault(line.split()[0], []).append(line)
        hours.parent.mkdir(parents=True, exist_ok=True)
        hours.write_text("".join(f"{lines[at]}\n" for lines in chosen.values() for at in sorted({len(lines) // 2, len(lines) - 1})), encoding="utf-8", newline="\n")
        for _ in range(TRIES):
            shutil.rmtree(folder / "answers", ignore_errors=True)
            said["answers"], _, beside["answers"] = ask(reference, "answers", file, "--hours", hours, "--game", game, "--user", user, "--cache", work / "cache", "--out", folder / "answers")
            if not said["answers"]:
                break
        for path in sorted(folder.rglob("*")):
            if path.is_file():
                text = path.read_text(encoding="utf-8", errors="replace")
                if path.name == "digests.txt":
                    text = "\n".join(line for line in text.split("\n") if not OF_THE_FILE.match(line))
                said[path.relative_to(folder).as_posix()] = text
        for words in (["recording", "info"], ["recording", "branches"]):
            code, out, beside[" ".join(words)] = ask(cli, *words, file, "--data", work / "apart")
            reply = json.loads(out)
            if isinstance(reply.get("result"), dict):
                reply["result"] = {name: value for name, value in reply["result"].items() if name not in OF_THE_REPLY}
            said[" ".join(words)] = code, json.dumps(reply, sort_keys=True).replace(json.dumps(str(file))[1:-1], "FILE")
        code, out, beside["dev inspect"] = ask(cli, "dev", "inspect", file)
        said["dev inspect"] = code, re.sub(r"(?m)^.*(revision|bytes)=.*$", "", out).replace(str(file), "FILE")
        return said, beside

    files = sorted(path.relative_to(rust).as_posix() for path in rust.rglob("*.battleplan") if "recordings" not in path.relative_to(rust).parts)[part::of]
    wrong = 0
    for file in files:
        (one, why), (two, why_ours) = (told(folder / file, work / side) for side, folder in (("rust", rust), ("ours", ours)))
        apart = [question for question in {**one, **two} if one.get(question) != two.get(question)]
        refused = [question for question in ASKED if any((code[0] if isinstance(code := side[question], tuple) else code) for side in (one, two))]
        wrong += bool(apart or refused)
        print(f"{file}: {len(one)} answers, {'the same' if not apart else 'APART in ' + ', '.join(apart[:12])}{'; REFUSED ' + ', '.join(refused) if refused else ''}", flush=True)
        for question in refused:
            print(*(f"    {question}: {side} {said[question].strip()[-300:]}" for side, said in (("rust", why), ("ours", why_ours))), sep="\n", flush=True)
        if apart:
            for question in apart[:3]:
                lines = [(a, b) for a, b in zip(str(one.get(question)).split("\n"), str(two.get(question)).split("\n")) if a != b][:3]
                print(*(f"    {question}\n      rust {a[:300]}\n      ours {b[:300]}" for a, b in lines), sep="\n", flush=True)
    print(f"{len(files) - wrong} of {len(files)} recordings say the same")
    return 1 if wrong or not files else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:6], *map(int, sys.argv[6:8])))
