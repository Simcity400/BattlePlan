"""The one result format of local runs: a JSON record per run in `<results>/<id>/record.json`, the same record as one
line of `<results>/runs.jsonl` (the ledger of every run), and a Markdown row. Load-independent figures (`work`,
`counts`) come before wall-clock ones (`wall`) and the machine's state (`machine`)."""

import datetime
import json
import os
import re
import subprocess
from pathlib import Path

import scratch
from stats import fmt

SCHEMA = 1
RESULTS_ENV = "BATTLEPLAN_DEV_RESULTS"
LEDGER = "runs.jsonl"
ROOT = Path(__file__).resolve().parents[2]
ORDER = ("schema", "id", "task", "label", "started", "seconds", "commit", "build", "recording", "scenario", "work",
         "counts", "wall", "machine", "accepted", "loaded", "reasons", "artifacts", "detail")


def results_dir(given=None, env=None):
    folder = given or (os.environ if env is None else env).get(RESULTS_ENV)
    if not folder:
        raise ValueError(f"name the results folder with --results or {RESULTS_ENV}")
    path = scratch.check(Path(folder).resolve(), env)
    path.mkdir(parents=True, exist_ok=True)
    return path


def commit(root=ROOT):
    def git(*arguments):
        return subprocess.run(["git", *arguments], cwd=root, capture_output=True, text=True, check=True).stdout.strip()
    return {"sha": git("rev-parse", "HEAD"), "dirty": bool(git("status", "--porcelain", "--untracked-files=no"))}


def new_id(task, label, now=None):
    stamp = (now or datetime.datetime.now(datetime.timezone.utc)).strftime("%Y%m%dT%H%M%S%fZ")
    slug = re.sub(r"[^A-Za-z0-9._-]+", "-", label).strip("-") or "run"
    return f"{stamp}-{task}-{slug}"[:120]


def new(task, label, **fields):
    started = datetime.datetime.now(datetime.timezone.utc)
    return {"schema": SCHEMA, "id": new_id(task, label, started), "task": task, "label": label,
            "started": started.isoformat(timespec="seconds"), "accepted": None, "loaded": None, "reasons": [], **fields}


def ordered(record):
    return {**{key: record[key] for key in ORDER if key in record}, **{key: value for key, value in record.items() if key not in ORDER}}


def write(results, record):
    """Writes the record beside its artifacts and appends it to the ledger; returns the record's folder."""
    folder = Path(results) / record["id"]
    folder.mkdir(parents=True, exist_ok=True)
    record = ordered(record)
    (folder / "record.json").write_text(json.dumps(record, indent=1) + "\n", encoding="utf-8")
    with open(Path(results) / LEDGER, "a+b") as ledger:
        if ledger.tell():
            ledger.seek(-1, os.SEEK_END)
            if ledger.read(1) != b"\n":
                ledger.write(b"\n")
        ledger.write(json.dumps(record, separators=(",", ":")).encode("utf-8") + b"\n")
    return folder


def read(results):
    """Every record in the ledger, oldest first; a line cut short by a crash is left out."""
    path = Path(results) / LEDGER
    if not path.is_file():
        return []
    records = []
    for line in path.read_text(encoding="utf-8").splitlines():
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    return records


def lookup(record, dotted):
    value = record
    for part in dotted.split("."):
        if not isinstance(value, dict) or part not in value:
            return None
        value = value[part]
    return value


def markdown(heads, rows):
    widths = [max(len(str(cell)) for cell in column) for column in zip(heads, *rows)]
    lines = ["| " + " | ".join(str(cell).ljust(width) for cell, width in zip(cells, widths)) + " |"
             for cells in [heads, ["-" * width for width in widths], *rows]]
    return "\n".join(lines)


def status(record):
    if record.get("accepted") is None:
        return "not judged"
    verdict = "accepted" if record["accepted"] else "refused"
    return f"{verdict}, loaded" if record.get("loaded") else verdict


COLUMNS = (
    ("run", "id"), ("task", "task"), ("label", "label"), ("build", "build.commit"), ("recording", "recording.name"),
    ("renderer main ms/frame", "work.perFrame.rendererMain"), ("renderer main ms/game h", "work.perHour.rendererMain"),
    ("app ms/game h", "work.perHour.app"), ("frames", "counts.playingFrames"), ("game h", "counts.gameHours"),
    ("pictures", "counts.pictures"), ("outside-job %", "machine.outsidePercent"), ("cores", "scenario.cores"),
)


def table(records, columns=COLUMNS):
    rows = []
    for record in records:
        cells = []
        for _, path in columns:
            value = lookup(record, path)
            cells.append(value[:10] if path == "build.commit" and value else fmt(value))
        rows.append([*cells, status(record)])
    return markdown([head for head, _ in columns] + ["status"], rows)
