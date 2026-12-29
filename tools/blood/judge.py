"""Run the end-to-end tables and kept pictures against a supplied desktop build.

    python tools/blood/judge.py PROGRAM [--only SURFACE[/CASE]] [--out DIR]
    python tools/blood/judge.py PROGRAM --list
    python tools/blood/judge.py PROGRAM --part N
    python tools/blood/judge.py PROGRAM --lane here|away [--shard N/M]
    python tools/blood/judge.py PROGRAM [--other PROGRAM] --collect RESULT_DIR ...

A part is one independent table or one look of one picture script. Run each part on
one worker with the same checkout, reference collection and program. A missing input
or an unperformed step fails the part. Windows runs on a private desktop.

Parts run beside each other while memory lasts and nobody plays the game (--at-once),
the longest first. Those
that start a recorder come last, one by one, with the ticket and the lock of the game.

The reference pictures are from one graphics card, so every look belongs to the Windows
computer that has it. `--lane here` takes the looks, what draws and what only Windows
has, `--lane away` everything else, which a Linux build runs on as many sandboxes as
there are (--shard). A part that needs the other system is left to it and said so.
A receipt names the bytes of the whole release and of every file the part used.
--collect wants each part exactly once, from a system that can run it: PROGRAM is the
release of one system, --other that of the other one.
"""
import argparse
from functools import cache
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

import asks
import bill
import blood
import e2e
import inputs
import started

HERE = "windows" if os.name == "nt" else "linux"
TURN = 900


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=inputs.unique_object)


def release(program):
    """The name of a system and one digest for all that belongs to a build: the desktop, the command line, the recorder, the
    collector and the libraries beside them. A swapped recorder is another release."""
    system = "windows" if program.suffix == ".exe" else "linux"
    files = {path.relative_to(program.parent).as_posix(): blood.sha256(path) for path in sorted(program.parent.rglob("*"))
             if path.is_file() and (path.suffix.lower() in (".exe", ".dll") or re.search(r"\.so(\.\d+)*$", path.name) or path.suffix == "" and system == "linux")}
    return system, hashlib.sha256(json.dumps(files).encode()).hexdigest(), files


stack_bytes = cache(inputs.stack_bytes)


def tree(path):
    """The bytes of a file, or of every file of a folder."""
    if path.is_dir():
        return inputs.digest(inputs.hashes(path))
    return inputs.hashes(path.parent, [path.name])[path.name] if path.is_file() else None


JUDGES = ("judge.py", "asks.py", "e2e.py", "inputs.py", "alike.py", "shown.py", "started.py", "standin.py", "shapes.py")


def used(path, look):
    """Every file that decides a part besides the program, by a name without this computer's folders, and its bytes as they are
    now: its assertions, the code that judges, its fixtures, what it is compared with, and the game that it reads."""
    script = read(path)
    here = Path(__file__).parent
    sources = {part.name: part for part in (path, asks.MADE, asks.DEFAULTS, inputs.PROFILE, asks.SCRIPTS / "inputs.toml")}
    sources.update({name: here / name for name in JUDGES})
    found = {name: blood.sha256(source) if source.is_file() else None for name, source in sources.items()}
    if look:
        kept = path.with_name(f"{path.stem}.kept.json")
        found["kept/pictures.toml"] = tree(e2e.DECISIONS)
        found[e2e.MAP_REPORT.name] = tree(e2e.MAP_REPORT)
        found["kept"] = read(kept).get("looks", {}).get(look) if kept.is_file() else None
        found["pictures"] = tree(inputs.home() / "pictures" / inputs.named()["pictures"]["kept"] / path.parent.name / path.stem / look)
        if script.get("recording"):
            found["recording"] = tree(inputs.home() / "inputs" / f"{script['recording']}.battleplan")
    else:
        text = path.read_text(encoding="utf-8")
        for step in asks.inner_steps(script["steps"]):
            if isinstance(step, dict) and "collector" in step:
                found["collector_standin.py"] = blood.sha256(here / "collector_standin.py")
                if step["collector"] == "game":
                    found["standin/program.c"] = blood.sha256(here / "recorder_standin.c")
            if isinstance(step, dict) and "kept" in step:
                for ending in (".json", ".decided.json"):
                    found[f"kept/{step['kept']}{ending}"] = tree(path.parent / "kept" / f"{step['kept']}{ending}")
        for name in set(re.findall(r"(?:repository\s*\+\s*'/|committed\(')([\w./-]+)'", text)):
            found[name] = tree(asks.ROOT / name)
        named = inputs.named()["recording"]
        for kind, ending in asks.KINDS.items():
            for made in (script.get(kind) or {}).values():
                folder = inputs.home() / "inputs" / ("" if kind == "recordings" and made in named else "made")
                found[made + ending] = tree(folder / f"{made}{ending}")
        for name, variable in (script.get("given") or {}).items():
            found[name] = tree(Path(os.environ[variable])) if variable in os.environ else None
    if script.get("stack"):
        found["stack"] = stack_bytes(script["stack"]) if script["stack"] in inputs.stacks() else None
    return found


def fingerprint(path, look):
    return hashlib.sha256(json.dumps(used(path, look), sort_keys=True).encode()).hexdigest()


def asked(path, look):
    """What a part asks of a program and with which inputs, and not who judges the answers or by which pictures: as long as this is
    the same, a program does the same for it."""
    held = {name: value for name, value in used(path, look).items() if name not in JUDGES and name not in ("kept", "pictures") and not name.startswith("kept/")}
    return hashlib.sha256(json.dumps(held, sort_keys=True).encode()).hexdigest()


def system_of(script, look):
    """The only system that can run a part, or None for either."""
    return "windows" if look else script.get("only")


def lane(script, look):
    return "away" if system_of(script, look) == "linux" else "here" if look or script.get("drawn") or script.get("only") else "away"


def weight(script, look):
    """How long a part takes, roughly: the order hangs on it, no verdict. A look plays on the card, a table asks one program."""
    return e2e.weight(script) * (2 if look else 1)


def inventory(tables):
    """Every row has a disposition, including work whose only address is a surface."""
    for number, line in enumerate(asks.LIST.read_text(encoding="utf-8").splitlines(), 1):
        if " | " not in line or line.startswith("A line: "):
            continue
        parts = line.split(" | ")
        if len(parts) != 5 or parts[2] not in ("unit", "dropped", "path", "script"):
            raise inputs.Refused(f"{asks.LIST}:{number}: malformed test row")
        test, surface, fate, owner, state = parts
        if fate in ("unit", "dropped"):
            yield fate, test, owner
        elif "/" not in owner or state == "not written":
            yield "not written", test, surface
        elif owner not in tables:
            raise inputs.Refused(f"{asks.LIST}:{number}: missing table {owner} for {test}")
        else:
            yield fate, test, owner


def audit(steps):
    """Report unchecked commands, including sequences that reach teardown with no observation.

    A later assertion is a place for a reader to look, never proof of causality. Keep setup,
    polling and teardown out of the list. A binding by itself only saves a value.
    """
    following = None
    steps = list(asks.inner_steps(steps))
    for at, step in reversed(list(enumerate(steps, 1))):
        if isinstance(step, list):
            commands, checks = [step[0]], step[1:]
        else:
            commands = step.get("each", [])
            checks = step.get("so", step.get("check", []))
            if "kept" in step:
                following = at
        if any(not asks.KEPT.match(line) for line in checks):
            following = at
            continue
        for words in commands:
            if words[:1] == ["session"] or words[:2] == ["app", "wait"]:
                continue
            yield at, words, following


def cases():
    tables = asks.tables([])
    for name, path in tables.items():
        yield name, path, None
    for path in sorted(asks.SCRIPTS.glob("*/*.json")):
        if not asks.picture_script(path):
            continue
        name = f"{path.parent.name}/{path.stem}"
        script = read(path)
        looks = script.get("looks", e2e.LOOKS)
        if not looks or len(set(looks)) != len(looks):
            raise inputs.Refused(f"{name} needs a nonempty list of distinct looks")
        for look in looks:
            yield name, path, look


def collect(plan, releases, folders):
    """Require exactly one complete receipt per part, from the requested release of a system that can run it, with the inputs
    and the assertions as they are here. `releases` gives the digest of each system's build."""
    missing = set(plan)
    failed = 0
    for folder in folders:
        for path in sorted([*folder.glob("*.json"), *folder.glob("judge-*/*.json")]):
            row = read(path)
            index = row["part"]
            if type(index) is not int or index not in missing:
                raise inputs.Refused(f"{path}: unexpected or duplicate part {index}")
            missing.remove(index)
            name, source, look = plan[index]
            script = read(source)
            if row["system"] not in releases or system_of(script, look) not in (None, row["system"]):
                raise inputs.Refused(f"{path}: {name} was run on {row['system']}, which can't judge it or has no release here")
            if (row["program"], row["case"], row["look"], row["sha256"]) != (releases[row["system"]], name, look, fingerprint(source, look)):
                raise inputs.Refused(f"{path}: wrong program, case, look or table contents")
            if type(row["passed"]) is not int or type(row["planned"]) is not int:
                raise inputs.Refused(f"{path}: invalid step counts")
            if row["error"] is not None or row["passed"] != row["planned"] or row["planned"] < len(script["steps"]) or not row["passed"]:
                print(f"FAIL {index} {name} {row['passed']}/{row['planned']} {row['error'] or 'missing step'}")
                failed += 1
    if missing:
        needs = {}
        for index in sorted(missing):
            needs.setdefault(system_of(read(plan[index][1]), plan[index][2]) or "either system", []).append(str(index))
        print(f"absent {len(missing)} parts: " + "; ".join(f"for {system} {', '.join(parts)}" for system, parts in needs.items()))
    print(f"{len(plan) - len(missing) - failed} of {len(plan)} pass")
    return int(bool(missing or failed))


def judge_picture(program, path, name, look, out, result, seconds, sown=None):
    record = path.with_name(f"{path.stem}.kept.json")
    was = read(record).get("looks", {}).get(look) if record.exists() else None
    if not was:
        raise inputs.Refused(f"no kept pictures for {name} {look}")
    result["reference"] = was["program"]
    script = e2e.script_of(path)
    target = inputs.home() / "pictures" / inputs.named()["pictures"]["kept"] / name / look
    if not any(isinstance(step, dict) and "keep" in step for step in script["steps"]):
        raise inputs.Refused(f"{name} plans no picture")
    def progress(count):
        result["passed"] = count

    options = argparse.Namespace(confirm=False, marks=False, program="blood" if asks.OURS_DECIDES else "rust")
    e2e.SOWN = sown
    e2e.against(script, program, None, look, target, out, options, was, case=name, progress=progress, seconds=seconds, say=lambda line: None)


def collection_info():
    """Which reference collection and kept-pictures set a judge run actually selected."""
    root, source = inputs.home_source()
    return {"root": str(root.resolve()), "source": source, "pictures": inputs.named()["pictures"]["kept"]}


def run(part, case, program, out, args, spent=None):
    name, path, look = case
    script, spent = read(path), spent or bill.Unread()
    with spent.spent("fingerprint"):
        sha256 = fingerprint(path, look)
    result = {"part": part, "case": name, "look": look, "sha256": sha256,
              "collection": collection_info(),
              "planned": len(script["steps"]), "passed": 0, "error": None}
    began = time.monotonic()
    try:
        if (system_of(script, look) or HERE) != HERE:
            raise inputs.Refused(f"requires {system_of(script, look)}")
        if look:
            with spent.spent("look"):
                judge_picture(program, path, name, look, out / "pictures", result, args.seconds, getattr(args, "seed", None))
        else:
            _, _, trouble, _, result["passed"], result["planned"], result["wrong"] = asks.run_table(name, script, program, 0, wall=args.seconds, spent=spent, patience=getattr(args, "patience", None), schema=getattr(args, "schema", None),
                                                                                             one_server=getattr(args, "one_server", False), warm=getattr(args, "warm", None), seed=getattr(args, "seed", None))
            if trouble:
                result["error"] = str(trouble)
        if not result["error"] and (not result["passed"] or result["passed"] != result["planned"]):
            result["error"] = "incomplete steps"
        with spent.spent("fingerprint"):
            if not result["error"] and fingerprint(path, look) != result["sha256"]:
                result["error"] = "its inputs changed while it ran"
    except Exception as trouble:
        result["error"], result["wrong"] = f"{type(trouble).__name__}: {trouble}", getattr(trouble, "wrong", None)
    result["seconds"] = round(time.monotonic() - began, 3)
    return result


def apart(script, argv):
    """Run the judge or a sweep on its own desktop."""
    launcher = Path(__file__).with_name("apart.py")
    return subprocess.call([sys.executable, "-B", launcher, sys.executable, "-B", script, *argv],
                           env={**os.environ, "BATTLEPLAN_JUDGE_DESKTOP": "1", "PYTHONIOENCODING": "utf-8:replace"})


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("program", type=Path)
    parser.add_argument("--out", type=Path, default=asks.ROOT / "build/judge")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--audit", action="store_true", help="list commands without a direct assertion and the next check")
    parser.add_argument("--seconds", type=int, default=0, help="deadline for a table in wall seconds, 0 for unlimited")
    parser.add_argument("--at-once", type=int, default=4, metavar="N", help="so many parts beside each other, while memory lasts")
    parser.add_argument("--lane", choices=("here", "away"), help="what needs the card or this Windows, or everything else")
    parser.add_argument("--other", type=Path, metavar="PROGRAM", help="for --collect: the build of the other system")
    parser.add_argument("--shard", help="worker number and total workers, both counted from one, e.g. 2/8")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--collect", type=Path, nargs="+", metavar="RESULT_DIR")
    group.add_argument("--part", type=int, action="append")
    group.add_argument("--only", action="append", default=[])
    args = parser.parse_args(argv)
    program = args.program.resolve()
    if program.is_dir():
        program /= f"battleplan{inputs.EXE}"
    try:
        entries = list(inventory(asks.tables([])))
        missing = [(test, surface) for fate, test, surface in entries if fate == "not written"]
        plan = dict(enumerate(cases(), 1))
    except (inputs.Refused, ValueError) as wrong:
        parser.error(str(wrong))
    if args.part and (len(set(args.part)) != len(args.part) or not set(args.part) <= plan.keys()):
        parser.error("duplicate or unknown part")
    worker, workers = 1, 1
    if args.shard:
        try:
            worker, workers = map(int, args.shard.split("/"))
        except ValueError:
            parser.error("a shard is N/M")
        if not 1 <= worker <= workers:
            parser.error("worker number must be between 1 and the number of workers")
    incomplete = bool(missing and not (args.only or args.part or args.shard or args.lane))
    if missing and (args.list or args.collect or args.audit or os.name != "nt" or os.environ.get("BATTLEPLAN_JUDGE_DESKTOP")):
        if args.list or incomplete:
            for test, surface in missing:
                print(f"not written: {surface} / {test}", file=sys.stderr)
        print(f"{len(missing)} not written in {len(entries)} test rows", file=sys.stderr)
    for prefix in args.only:
        if not any(prefix in (name, name.split("/")[0]) for name, _, _ in plan.values()):
            parser.error(f"no such table or surface {prefix}")
    chosen = {index: case for index, case in plan.items()
              if (args.part is None or index in args.part) and (args.lane is None or lane(read(case[1]), case[2]) == args.lane)
              and (not args.only or case[0] in args.only or case[0].split("/")[0] in args.only)}
    scripts = {index: read(path) for index, (_, path, _) in chosen.items()}
    elsewhere = [] if args.part or args.list or args.audit else [index for index, (_, _, look) in chosen.items() if system_of(scripts[index], look) not in (None, HERE)]
    order = sorted(set(chosen) - set(elsewhere), key=lambda index: (-weight(scripts[index], chosen[index][2]), index))
    chosen = {index: chosen[index] for index in order[worker - 1::workers]}
    if not chosen or args.seconds < 0 or args.at_once < 1:
        parser.error("no such part or invalid deadline")
    if args.audit:
        for index, (name, path, look) in chosen.items():
            if look:
                continue
            for at, words, following in sorted(audit(read(path)["steps"])):
                print(index, name, at, " ".join(words), "->", following or "NO LATER CHECK")
        return 0
    if args.list:
        for index, (name, path, look) in sorted(chosen.items()):
            script = read(path)
            kind = "+".join(asks.ticket_kinds(script, look))
            print(index, name, look or "asks", len(script["steps"]), "top-level steps", kind, system_of(script, look) or "any", lane(script, look))
        return 0
    if not program.is_file():
        parser.error(f"{program} is missing")
    if os.name == "nt" and not args.collect and not os.environ.get("BATTLEPLAN_JUDGE_DESKTOP"):
        return apart(__file__, argv)
    system, digest, files = release(program)
    if args.collect:
        try:
            releases = dict([(system, digest), *([release(args.other.resolve())[:2]] if args.other else [])])
            return collect(plan, releases, args.collect) or int(incomplete)
        except (inputs.Refused, ValueError, KeyError) as wrong:
            parser.error(str(wrong))
    args.out.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix="judge-", dir=args.out.resolve()))
    os.environ["BATTLEPLAN_BLOOD_SCRATCH"] = str(out)
    tempfile.tempdir = str(out)
    collection = collection_info()
    print(f"{program}, {len(files)} files, release {digest}\n"
          f"reference {collection['root']} ({collection['source']}, pictures {collection['pictures']})\n"
          f"{len(chosen)} of {len(plan)} parts, results in {out}", flush=True)
    if elsewhere:
        print(f"left to the other system, not judged here: {', '.join(map(str, elsewhere))}", flush=True)
    stacks = {scripts[index]["stack"] for index in chosen if scripts[index].get("stack")}
    stack_bytes.cache_clear()
    before = {}
    for stack in stacks:
        try:
            inputs.stack(stack)
            before[stack] = stack_bytes(stack)
        except inputs.Refused as wrong:
            print(f"stack {stack}: {wrong}", flush=True)
    recorders = [index for index in chosen if "game" in asks.ticket_kinds(scripts[index])]
    others = [index for index in chosen if index not in recorders]
    kinds = sorted({kind for index in others for kind in asks.ticket_kinds(scripts[index], chosen[index][2])}) or ["light"]
    one = lambda index: run(index, chosen[index], program, out / str(index), args)
    alone = lambda index: started.beside([index], one, lambda: asks.recorder_turn(chosen[index][0], scripts[index]), 1)
    results = itertools.chain(started.beside(others, one, lambda: blood.ticket(kinds, f"judge {len(others)} parts"), args.at_once, turn=TURN, fits=e2e.alone_or_free),
                              *map(alone, recorders))
    failed, began, rows = 0, time.monotonic(), []
    for result in results:
        index, case = result["part"], chosen[result["part"]]
        result.update(system=system, program=digest, collection=collection)
        rows.append(result)
        error = result["error"]
        failed += error is not None
        print(f"{'FAIL' if error else 'pass'} {index} {case[0]} {case[2] or 'asks'} "
              f"{result['passed']}/{result['planned']} steps {result['seconds']:.1f} s"
              + (f" {error}" if error else ""), flush=True)
    # The release and the content stack are shared across the batch. An interruption
    # before their second reading must leave nothing that --collect could count.
    changed = ["the release"] if release(program)[1] != digest else []
    for stack, expected in sorted(before.items()):
        if stack not in inputs.stacks() or inputs.stack_bytes(stack) != expected:
            changed.append(f"stack {stack}")
    if changed:
        reason = f"{', '.join(changed)} changed while the judge ran"
        print(f"FAIL every part: {reason}")
        failed = len(rows)
        for row in rows:
            row["error"] = row["error"] or reason
    for row in rows:
        receipt = out / f"{row['part']}.json"
        pending = receipt.with_suffix(".pending")
        pending.write_text(json.dumps(row, indent=2) + "\n", encoding="utf-8")
        pending.replace(receipt)
    print(f"{len(chosen) - failed} pass, {failed} fail in {(time.monotonic() - began) / 60:.1f} min")
    return int(bool(failed or incomplete or elsewhere))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
