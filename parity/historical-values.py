"""Check historical figures with an unchanged stack and a numerical mod update.

Run from parity with a private uk8 fixture tree (game, stacks/uk,
mods/bpnaval, reference/inputs). The data program is battleplan or parity_datasets.
The windows program is parity_map_windows, with its graphics library beside it.
Output, the recording, settings and editable mods all go under a fresh work folder.

python historical-values.py APP FIXTURES PROFILE WORK --windows WINDOWS
Use --only data or --only windows to run the two comparisons separately.
"""
import argparse
import collections
from decimal import Decimal
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from urllib.parse import unquote

from datasets import CASES, COUNT, in_words, server, windows


TOKEN = re.compile(
    rb'"(?:[^"\\]|\\.)*"|(?:#|--)[^\r\n]*|'
    rb'(?<![\w.])(?P<number>(?:\d+(?:\.\d*)?|\.\d+)(?:[Ee][+-]?\d+)?)(?![\w.]|[ \t]*=)'
)
NOTICE = re.compile(r"withheld|changed since|is refused|unavailable|not recorded|not installed", re.I)
DEFINITIONS = ("common", "events", "history/states", "map/strategicregions",
               "map/adjacency_rules.txt", "map/seasons.txt", "map/weatherpositions.txt")


def override(game, mod, changed):
    """Patch the winning file, including definitions the recorded mod supplied."""
    files = {}
    for source in (game, mod):
        for name in DEFINITIONS:
            entry = source / name
            for path in ([entry] if entry.is_file() else entry.rglob("*")):
                if path.suffix.lower() in (".txt", ".lua") and path.is_file():
                    rel = path.relative_to(source)
                    files[rel.as_posix().lower()] = source, rel
    counts = collections.Counter()

    def multiply(match):
        number = match["number"]
        if number is None:
            return match[0]
        counts["literals"] += 1
        return format(Decimal(number.decode("ascii")) * 13, "f").encode("ascii")

    for source, rel in files.values():
        raw = (source / rel).read_bytes()
        new = TOKEN.sub(multiply, raw)
        if new != raw:
            destination = changed / rel
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(new)
            counts["files"] += 1
    if not counts["files"]:
        raise ValueError("No numerical definitions changed")
    print("overrides", dict(counts), flush=True)


def copy_files(source, destination):
    """Create writable directories even when the fixture tree is read-only."""
    for path in source.rglob("*"):
        if path.is_file():
            target = destination / path.relative_to(source)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)


def with_stack(fixtures, work, with_windows=False):
    """Return an isolated recording and profiles pointing at different copies."""
    rec = work / "uk8.battleplan"
    shutil.copyfile(fixtures / "reference/inputs/uk8.battleplan", rec)
    for stage in (("original", "changed", "tables") if with_windows else ("original", "changed")):
        place = work / stage
        user, mod = place / "user", place / "bpnaval"
        copy_files(fixtures / "stacks/uk", user)
        copy_files(fixtures / "mods/bpnaval", mod)
        descriptor = user / "mod/bpnaval.mod"
        text = descriptor.read_text(encoding="utf-8")
        text, count = re.subn(r'(?m)^([ \t]*path\s*=\s*)"[^"]*"', lambda m: m[1] + json.dumps(windows(mod).replace("\\", "/")), text)
        if count != 1:
            raise ValueError("Ambiguous mod path")
        descriptor.write_text(text, encoding="utf-8")
    override(fixtures / "game", work / "original/bpnaval", work / "changed/bpnaval")
    if with_windows:
        for path in (work / "changed/bpnaval").rglob("*.txt"):
            target = work / "tables/bpnaval" / path.relative_to(work / "changed/bpnaval")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
    return rec


def index_for(source, destination):
    """Give the new process only what the desktop learned from the original stack."""
    if not any(source.glob("name-sources-*")):
        source = source.parent
    destination.mkdir(exist_ok=True, parents=True)
    for pattern in ("name-sources-*", "define-sources-*", "map-sources-*"):
        for path in source.glob(pattern):
            if path.is_file():
                shutil.copyfile(path, destination / path.name)
    if not any(destination.glob("name-sources-*")):
        raise ValueError(f"The original reader did not finish its comparison in {source}")


def rows_of(answer):
    for reading in answer.get("readings", []):
        for row in reading["rows"]:
            yield (reading["hour"], row[0]), row[2:], row[1]
    for occurrence in answer.get("occurrences", []):
        key = (occurrence["id"], occurrence["born"])
        yield key, occurrence["cells"], None
        for index, child in enumerate(occurrence.get("children") or []):
            yield (*key, index), child["cells"], None
    for row in answer.get("runs", []):
        yield (row[0], row[1], row[3]), (row[2], row[4]), None


def numbers(answer):
    result = answer.get("result") or {}
    columns = [column["key"] for column in result.get("columns", [])]
    if "runs" in result:
        columns = ["id", "end"]
    values = {}
    withheld = {}
    seen = collections.Counter()
    for key, row, label in rows_of(result):
        seen[key] += 1
        key = (*key, seen[key])
        for name, cell in zip(["@label", *columns], [label, *row], strict=True):
            if isinstance(cell, dict):
                reason = cell.get("notRecorded") or cell.get("reason")
                if reason:
                    withheld[key, name] = reason
            if name == "composition" and isinstance(cell, str) and cell.startswith("Spending breakdown withheld:"):
                withheld[key, name] = cell
            number = cell.get("partial", cell.get("atLeast")) if isinstance(cell, dict) else cell
            if type(number) in (int, float):
                values[key, name] = number
    return values, withheld


def ask(call, rec, name, kind):
    start, end = CASES["uk8"][3][0]
    query = {"hour": end}
    if name == "politics.decisions":
        query = {"from": start, "to": end}
    elif kind in ("log", "history"):
        query = {"from": end - 47, "to": end}
    reply, _ = call("data_read", recording=windows(rec), dataset=name, limit=0, showHidden=True, **query)
    if reply["ok"]:
        if reply["result"].get("truncated"):
            raise ValueError(f"{name} was truncated")
        return in_words(reply)
    if reply["error"]["code"] != "data.notRecorded":
        raise ValueError((name, reply["error"]))
    return reply


def explained_child(name, key, reasons):
    """Check the particular parent cell from which this list is made."""
    parents = {
        "research.doctrine": ("/r/", "max"),
        "land.training": ("/e", "equipment"),
        "land.leader-trait-values": ("/", "status"),
        "production.stockpile": ("/v#", "stored"),
        "politics.power-spending": ("/", "composition"),
    }
    if name not in parents:
        return False
    marker, column = parents[name]
    root, found, _ = key[1].partition(marker)
    return found and ((key[0], root, 1), column) in reasons


def unseated_advisors(old, result):
    """A recorded payment outlives the definition that grouped it by seat."""
    columns = [column["key"] for column in result.get("columns", [])]
    if "composition" not in columns:
        return {}
    composition = columns.index("composition")
    current = collections.Counter()
    unseated = set()
    for (hour, key), row, _ in rows_of(result):
        current[hour, key] += 1
        reason = row[composition]
        if (isinstance(reason, str) and "common/idea_tags/" in reason
                and "another file lies in its place" in reason):
            unseated.add((hour, key, 1))
    if not unseated:
        return {}
    prior = {key for key, _ in old}
    moves = collections.defaultdict(list)
    for key in prior:
        hour, path, _ = key
        item = re.fullmatch(r"([^/]+)/advisor:[^/]+/([0-9a-f]{32})", path)
        if item:
            parent = f"{item[1]}/advisors/{item[2]}"
            moves[hour, parent, 1].append(key)
    renamed = {}
    for key in unseated - prior:
        sources = moves.get(key, [])
        if len(sources) != 1 or current[key[:2]] != 1:
            continue
        source, = sources
        if source[:2] not in current:
            renamed[source] = key
    return renamed


def compare(name, old, answer, totals, failures):
    values, withheld = numbers(answer)
    moved = set()
    if name == "politics.power-spending":
        renamed = unseated_advisors(old, answer.get("result") or {})
        moved = set(renamed.values())
        old = {(renamed.get(key, key), column): value for (key, column), value in old.items()}
    totals["datasets"] += 1
    totals["figures"] += len(values)
    bounds = set()
    if name in ("economy.trade-totals", "economy.licence-totals", "production.civilian-use"):
        result = answer.get("result") or {}
        for key, row, _ in rows_of(result):
            for column, cell in zip(result["columns"], row, strict=True):
                if isinstance(cell, dict) and "atLeast" in cell and cell.get("reason"):
                    bounds.add(((*key, 1), column["key"]))
    for (key, column), value in values.items():
        prior = old.get((key, column))
        if prior == value:
            continue
        if (key, column) in bounds and prior is not None and value <= prior:
            continue
        if prior is None and name == "production.stockpile" and value == 0 and (key, "stored") in withheld:
            continue
        if name == "land.equipment-losses-months" and key[1].endswith("/unclassified") and (key, "@label") in withheld:
            prefix = key[1].rsplit("/", 1)[0] + "/"
            if column == "amount":
                amounts = [v for (k, col), v in old.items() if k[0] == key[0] and k[1].startswith(prefix)
                           and col == column and (k, col) not in values]
                if sum(Decimal(str(v)) for v in amounts) == Decimal(str(value)):
                    continue
            elif column in ("slot", "month") and value == int(prefix.split("/")[int(column == "month")][1:]):
                continue
        failures.append([name, key, column, prior, value])
    lost = old.keys() - values.keys()
    totals["removed"] += len(lost)
    result = answer.get("result") or {}
    dark = {item["hour"] for item in result.get("readings", [])
            if (item.get("notes") or {}).get("missing")}
    refused = {item["hour"]: (item.get("notes") or {}).get("refused") or {}
               for item in result.get("readings", [])}
    for key, column in lost:
        if key in moved:
            failures.append([name, key, column, "payment lost a figure when grouped under advisors"])
            continue
        if (key, column) in withheld or key[0] in dark or not answer["ok"]:
            continue
        if explained_child(name, key, withheld):
            continue
        if name == "land.leader-skill-values":
            component = key[1].split("/")[1]
            if f"leader_{component}_skills is withheld" in refused.get(key[0], {}).get("notRecorded", ""):
                continue
        if name == "land.equipment-losses-months":
            group = (key[0], key[1].rsplit("/", 1)[0] + "/unclassified", 1)
            if (group, "@label") in withheld and (group, "amount") in values:
                continue
        failures.append([name, key, column, "disappeared without a reason"])
    control = {"politics.decisions": "price", "politics.focus": "duration", "research.doctrine": "max"}.get(name)
    if control:
        missing = [key for key, col in lost if col == control and "withheld" in str(withheld.get((key, col)))]
        print(name, control, len(missing), "withheld", flush=True)
        if not missing:
            failures.append([name, control, "no withholding control"])
    if name == "politics.decisions":
        target = next((item for item in old if item[0][0] == 75 and item[1] == "price"), None)
        if old.get(target) != 25 or target not in withheld or "withheld" not in str(withheld[target]):
            failures.append([name, "decision 75", old.get(target), values.get(target)])
        else:
            print("decision 75", old[target], str(withheld[target])[:240], flush=True)
    if name == "production.designs":
        convoy = ((CASES["uk8"][3][0][1], "GER#1/4294967366", 1), "speed")
        if old.get(convoy) != 12 or values.get(convoy) != 12:
            failures.append([name, "recorded convoy speed", old.get(convoy), values.get(convoy)])


def inspect_data(args, rec):
    prior = {}
    failures = []
    totals = collections.Counter()
    for stage in ("original", "changed", "restored"):
        folder = args.work / stage
        source = "original" if stage == "restored" else stage
        user = windows(args.work / source / "user")
        with server(args.program, folder, args.game, user, args.profile) as call:
            if stage != "original":
                index_for(args.work / "original/home/BattlePlan/viewer", folder / "home/BattlePlan/viewer")
            listing, _ = call("data_datasets")
            kinds = {item["name"]: item["kind"] for item in listing["result"]["datasets"]}
            if len(kinds) < COUNT or stage != "original" and kinds.keys() != prior.keys():
                raise ValueError("Incomplete or changed catalogue")
            for name, kind in kinds.items():
                if stage == "restored" and name not in ("politics.decisions", "politics.focus", "research.doctrine"):
                    continue
                answer = ask(call, rec, name, kind)
                if stage == "original":
                    prior[name], _ = numbers(answer)
                elif stage == "changed":
                    compare(name, prior[name], answer, totals, failures)
                elif numbers(answer)[0] != prior[name]:
                    failures.append([name, "failed to restore"])
            print(stage, len(kinds) if stage != "restored" else 3, "datasets", flush=True)
    print("data", dict(totals), "differences", len(failures), collections.Counter(x[0] for x in failures), failures[:4], flush=True)
    return failures


def seed_windows(args, rec):
    """With separate jobs, let the data reader prepare the original index once."""
    original = args.work / "original"
    with server(args.program, original, args.game, windows(original / "user"), args.profile) as call:
        ask(call, rec, "politics.focus", "table")
    index_for(original / "home/BattlePlan/viewer", args.work / "changed/home/BattlePlan/viewer")


CASES_TEXT = """combat battle 51311974290025
land battle 77309411390
tactics battle 77309411390 tactics
result battle 46535970656873
raid raid 1894080577620
report report 1894080577620
sea sea 16
pacific sea 94
air air 16
state state 6521
battles list
raids raids
controls controls 1000,1000,100 London
"""
FIGURE = re.compile(r"(?<!\w)[+-]?\d+(?:[,.]\d+)*(?:%|\b)")


def window_values(path):
    values = collections.defaultdict(list)
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("value "):
            _, key, *fields = line.split()
            for name, raw in zip(fields[::2], fields[1::2], strict=True):
                text = unquote(raw)
                if name in ("fill", "progress") or (name in ("text", "hover", "later") and FIGURE.search(text)):
                    values[key + " " + name].append(text)
        elif line.startswith("chart "):
            values["chart"].append(line)
        elif path.stem in ("battles", "raids") and not line.startswith(("case ", "warning ", "nothing ", "refused ")):
            values["entries"].append(line)
        elif path.stem == "controls" and line.startswith(("control ", "hover ")):
            key = " ".join(line.split()[:2]) if line.startswith("control ") else "hover"
            values[key].append(unquote(line))
    return dict(values)


def inspect_windows(args, rec):
    cases = args.work / "cases.txt"
    cases.write_text(CASES_TEXT, encoding="utf-8")
    outputs = []
    for stage in ("original", "changed", "tables"):
        folder = args.work / stage
        cache = folder / "home/BattlePlan/viewer"
        if stage == "tables":
            index_for(args.work / "original/home/BattlePlan/viewer", cache)
        out = folder / "windows"
        out.mkdir()
        env = dict(os.environ, LOCALAPPDATA=windows(folder / "home"), APPDATA=windows(folder / "home"),
                   WGPU_BACKEND="vulkan",
                   BATTLEPLAN_AGENT_DIR=windows(folder / "agent"), BATTLEPLAN_CACHE=windows(folder / "cache"))
        command = [str(args.windows.resolve()), args.game, windows(folder / "user"), windows(cache),
                   windows(out), windows(rec), "60793200", windows(cases), "1280", "720", "ITA"]
        if os.name != "nt":
            command.insert(0, "wine")
        with (out / "stderr").open("wb") as errors:
            result = subprocess.run(command, env=env, cwd=folder, stdin=subprocess.DEVNULL, stderr=errors)
        if result.returncode:
            lines = (out / "stderr").read_text(encoding="utf-8").splitlines()
            if stage == "changed" and lines and re.fullmatch(
                    r"refused: NDefines\.\w+\.\w+ is withheld: its value changed since the recording", lines[-1]):
                print(stage, lines[-1], flush=True)
                continue
            raise RuntimeError((stage, result.returncode, (out / "stderr").read_bytes()[-680:]))
        outputs.append(out)
        print(stage, "map windows", flush=True)
        for listing in ("battles", "raids"):
            entries = (out / (listing + ".txt")).read_text().splitlines()[1:]
            print(listing, len(entries), entries[:2], flush=True)
    failures = []
    for out in outputs[1:]:
        failures.extend(compare_windows(outputs[0], out))
    return failures


def compare_windows(original, changed):
    failures = []
    for request in CASES_TEXT.splitlines():
        name = request.split()[0]
        before, after = [out / (name + ".txt") for out in (original, changed)]
        old, new = window_values(before), window_values(after)
        for path in (before, after):
            for line in path.read_text(encoding="utf-8").splitlines():
                if line.startswith("failed "):
                    failures.append([name, str(path), unquote(line)])
        lines = after.read_text(encoding="utf-8").splitlines()
        notice = any(NOTICE.search(unquote(line)) for line in lines if line.startswith(("refused ", "nothing ")))
        missing_state = any(re.match(r"warning Find view: state \d+ is left out: .*definition name is unknown:", unquote(line))
                            for line in lines if line.startswith("warning "))
        for key in old.keys() | new.keys():
            prior, current = old.get(key, []), new.get(key, [])
            if prior == current:
                continue
            extra = collections.Counter(current) - collections.Counter(prior)
            for text in extra:
                if not NOTICE.search(text):
                    failures.append([name, key, prior, text])
            if not extra and not notice:
                if key.startswith("control find:result:") and not current and missing_state:
                    print(key, "absent with a state lookup refusal", flush=True)
                else:
                    failures.append([name, key, "removed or reordered without notice"])
        print(name, len(old), len(new), "window fields", flush=True)
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("program", type=Path)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("profile", type=Path)
    parser.add_argument("work", type=Path)
    parser.add_argument("--only", choices=("data", "windows"))
    parser.add_argument("--windows", type=Path)
    args = parser.parse_args()
    if args.only != "data" and not args.windows:
        parser.error("Supply --windows WINDOWS for the map comparison or select --only data")
    args.work.mkdir(parents=True)
    game = args.fixtures / "game"
    args.game = game.as_posix() if re.match(r"^[A-Za-z]:/", game.as_posix()) else windows(game)
    rec = with_stack(args.fixtures, args.work, args.only != "data")
    failures = []
    if args.only == "windows":
        seed_windows(args, rec)
    else:
        failures.extend(inspect_data(args, rec))
    if args.only != "data":
        failures.extend(inspect_windows(args, rec))
    print("unexplained differences", len(failures))
    (args.work / "differences.json").write_text(json.dumps(failures, indent=1), encoding="utf-8")
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
