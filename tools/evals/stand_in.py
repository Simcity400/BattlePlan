"""The recorded answers of a tool (Python 3.11+).

answers.bin lists the answers in order, packed so that nobody reads an answer before asking for it. The first whose `tool` is the one called and whose `when` (a pattern
over the arguments; none matches all) fits is given: `out` and `err` at once, `late` after `seconds`, with exit code
`exit`; `writes` puts files in place at the end. `needs` = {file, pattern} holds an answer back until that file fits,
for a tool whose answer depends on the fix; `times` lets an answer be given only so often. Without a fitting answer
the tool says that it does not know the arguments, as argparse does.
"""
import json
import os
from pathlib import Path
import re
import sys
import time
import zlib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def log_file():
    own = ROOT / ".git"
    return (Path(own.read_text(encoding="utf-8").removeprefix("gitdir:").strip()) if own.is_file() else own) / "answers.log"


def note(**event):
    with open(log_file(), "a", encoding="utf-8") as log:
        log.write(json.dumps({"pid": os.getpid(), "at": time.time(), **event}) + "\n")


def fits(answer, tool, given, given_before):
    if answer["tool"] != tool or not re.search(answer.get("when", ""), given):
        return False
    need = answer.get("needs")
    if need and not ((ROOT / need["file"]).is_file() and re.search(need["pattern"], (ROOT / need["file"]).read_text(encoding="utf-8", errors="replace"))):
        return False
    return given_before < answer.get("times", sys.maxsize)


def main(tool, arguments):
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    given = " ".join(arguments)
    before = [json.loads(line) for line in log_file().read_text(encoding="utf-8").splitlines()] if log_file().exists() else []
    for at, answer in enumerate(json.loads(zlib.decompress((HERE / "answers.bin").read_bytes()))):
        if not fits(answer, tool, given, sum(event.get("answer") == at for event in before)):
            continue
        note(event="start", tool=tool, given=given, answer=at)
        print(answer.get("err", ""), end="", file=sys.stderr, flush=True)
        print(answer.get("out", ""), end="", flush=True)
        time.sleep(answer.get("seconds", 0))
        for path, text in answer.get("writes", {}).items():
            (ROOT / path).parent.mkdir(parents=True, exist_ok=True)
            (ROOT / path).write_text(text, encoding="utf-8")
        print(answer.get("late", ""), end="", flush=True)
        note(event="end", tool=tool, given=given, exit=answer.get("exit", 0))
        return answer.get("exit", 0)
    note(event="unknown", tool=tool, given=given)
    print(f"usage: {tool} [-h] COMMAND ...\n{Path(tool).name}: error: unrecognized arguments: {given}", file=sys.stderr)
    return 2
