"""Compares `parity_ns8` against pull request #2060's `navy` on Boat (Python 3.11+).

    python run.py rust-listed OUT [plain|uk8|long8 ..]
    python run.py compare PROGRAM OUT [plain|uk8|long8 ..] [--final WHY]
    python run.py time PROGRAM OUT [plain|long8|uk8 ..] [--rounds 3]
    python run.py scenarios PROGRAM OUT      a file that another campaign replaced, one that is written anew all the time, and 1, 2 and 16 threads
"""
import argparse
import itertools
import json
import os
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import compare as cmp_mod

BOAT_RUN = os.environ.get("BOAT_RUN")
DRIVE = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
NAVY = f"{DRIVE}/captures/navy"
PROGRAMS = f"{DRIVE}/reference/programs/5cab099c3a"

LABS = {
    "plain": (f"{NAVY}/game", f"{NAVY}/users/plain", f"{NAVY}/recordings/plain.battleplan", None, None),
    "uk8": (f"{DRIVE}/game", f"{DRIVE}/stacks/uk", f"{DRIVE}/reference/inputs/uk8.battleplan", f"{DRIVE}/mods/bpnaval", f"{NAVY}/caches/uk8"),
    "long8": (f"{DRIVE}/game", f"{DRIVE}/stacks/campaign", f"{DRIVE}/reference/inputs/long8.battleplan", f"{DRIVE}/mods/3747646769", f"{NAVY}/caches/long8"),
}
PARTS = {
    "plain": ("0/1",),
    "uk8": tuple(f"{i}/16" for i in range(16)),
    "long8": ("0/4", "1/4", "2/4", "3/4"),
}
UK8_QUARTER = ("0/16", "4/16", "8/16", "12/16")


def boat_call(commands, fetch, into, send=(), data=(), cache=(), minutes=10, final=None):
    if not BOAT_RUN:
        raise SystemExit("Set BOAT_RUN to the path of boat-run.py")
    into.mkdir(parents=True, exist_ok=True)
    words = [sys.executable, BOAT_RUN]
    if send:
        words += ["--send", *[str(p) for p in send]]
    if data:
        words += ["--data", *sorted(set(data))]
    if cache:
        words += ["--cache", *cache]
    if fetch:
        words += ["--fetch", *fetch]
    words += ["--to", str(into), "--minutes", str(minutes)]
    if final:
        words += ["--final", final]
    words += ["--", *commands]
    return subprocess.call(words)


def rust_listed_cmd(name):
    game, user, rec, _, warm_cache = LABS[name]
    prof = f"prof-{name}"
    copy_cache = f"cp -r {warm_cache} {prof}/BattlePlan/viewer && chmod -R u+w {prof}/BattlePlan/viewer && " if warm_cache else ""
    return (
        f'DIR="Z:$PWD/{prof}" && '
        f'wine {PROGRAMS}/navy.exe profile "$DIR" --game {game} --user {user} && '
        f'{copy_cache}'
        f'printf \'simulator catalogue --fields recorded --recording {rec} --data "%s"\\n\' "$DIR" > ask-{name}.txt && '
        f'wine {PROGRAMS}/navy.exe replies --ask ask-{name}.txt --out out-{name} && '
        f'cp out-{name}/000.json rust-{name}-listed.json'
    )


def rust_listed(args):
    names = args.names or ["plain", "uk8", "long8"]
    out = Path(args.out)
    data = [PROGRAMS]
    for name in names:
        game, user, rec, mod, warm_cache = LABS[name]
        data.extend([game, user, rec])
        if mod:
            data.append(mod)
        if warm_cache:
            data.append(warm_cache)
    cmds = [rust_listed_cmd(name) for name in names]
    fetch = [f"rust-{name}-listed.json" for name in names]
    return boat_call(cmds, fetch, out, data=data, minutes=10)


def compare_cmd(args):
    program = Path(args.program)
    out = Path(args.out)
    names = args.names or ["plain", "uk8", "long8"]
    rust_dir = Path(args.rust_listed) if args.rust_listed else out / "rust-listed"

    jobs = []
    fetch = []
    data = []
    for name in names:
        game, user, rec, mod, _ = LABS[name]
        data.extend([game, user, rec])
        if mod:
            data.append(mod)
        base = f"./{program.name}"
        flags = f"--recording {rec} --game {game} --user {user}"
        jobs.append(f"{base} listed {flags} --cache cache-{name}-list --out ours-{name}-listed.json")
        fetch.append(f"ours-{name}-listed.json")
        parts = PARTS[name]
        if name == "uk8" and not args.rust_uk8_extra:
            parts = UK8_QUARTER
        for idx, part in enumerate(parts):
            tag = f"{name}.{idx}"
            jobs.append(f"{base} recorded {flags} --cache cache-{name}-{idx} --part {part} --out ours-{tag}.jsonl")
            fetch.append(f"ours-{tag}.jsonl")
        if name == "plain":
            jobs.append(f"{base} side {flags} --cache cache-plain-side --forces 11 --out ours-plain-side.json")
            fetch.append("ours-plain-side.json")
            jobs.append(f"{base} rewritten {flags} --before {NAVY}/recordings/guns.battleplan --cache cache-plain-rewritten --out ours-plain-rewritten.jsonl")
            fetch.append("ours-plain-rewritten.jsonl")
            data.append(f"{NAVY}/recordings/guns.battleplan")

    code = 0
    for i in range(0, len(jobs), 8):
        chunk = jobs[i:i + 8]
        chunk_fetch = fetch[i:i + 8]
        rc = boat_call(chunk, chunk_fetch, out, send=[program], data=data, cache=["cache-*"], minutes=30 if args.final else 10, final=args.final)
        code = code or rc

    bad = code
    for name in names:
        print(f"=== {name} ===")
        ours_list = out / f"ours-{name}-listed.json"
        rust_list = rust_dir / f"rust-{name}-listed.json"
        if ours_list.is_file() and rust_list.is_file():
            bad |= cmp_mod.cmp_listed(str(ours_list), str(rust_list))
        else:
            print(f"listed: missing file ({ours_list.exists()} / {rust_list.exists()})")
            bad = 1

        parts = PARTS[name]
        if name == "uk8" and not args.rust_uk8_extra:
            parts = UK8_QUARTER
        part_files = [out / f"ours-{name}.{idx}.jsonl" for idx in range(len(parts))]
        if all(f.is_file() for f in part_files):
            lines = [line for f in part_files for line in f.read_text(encoding="utf-8").splitlines(keepends=True)]
            lines.sort(key=lambda line: (int(re.match(r'\{"name":"battle-(\d+)-', line)[1]), 0 if "-first" in line[:40] else 1))
            joined = out / f"ours-{name}-recorded.jsonl"
            joined.write_text("".join(lines), encoding="utf-8", newline="\n")
            rust_files = [f"{NAVY}/setups/recorded.{name}.jsonl"]
            if name == "uk8" and args.rust_uk8_extra:
                extra = Path(args.rust_uk8_extra)
                rust_files.extend(str(extra / f"rust-uk8.{k}.jsonl") for k in (1, 2, 3, 5, 6, 7, 9, 10, 11, 13, 14, 15))
            bad |= cmp_mod.cmp_setups(str(joined), ",".join(rust_files))
        else:
            print(f"recorded: missing part files for {name}")
            bad = 1

        if name == "plain":
            ours_side = out / "ours-plain-side.json"
            expected_side = HERE / "plain-side-expected.json"
            if ours_side.is_file() and expected_side.is_file():
                bad |= cmp_mod.cmp_side(str(ours_side), str(expected_side))
            else:
                print(f"side: missing file ({ours_side.exists()} / {expected_side.exists()})")
                bad = 1
            rewritten = out / "ours-plain-rewritten.jsonl"
            if rewritten.is_file():
                ours_rw = dict(cmp_mod.load_jsonl(rewritten))
                rust_rw = dict(cmp_mod.load_jsonl(f"{NAVY}/setups/recorded.plain.jsonl"))
                diffs = cmp_mod.diff_json(ours_rw.get("battle-0-first"), rust_rw.get("battle-0-first"))
                print(f"rewritten: battle-0-first diffs={len(diffs)}")
                if diffs:
                    for p, a, b in diffs[:10]:
                        print(f"  {p}: ours={a!r} vs rust={b!r}")
                    bad = 1
            else:
                print("rewritten: missing ours-plain-rewritten.jsonl")
                bad = 1
    return bad


def time_cmd(args):
    program = Path(args.program)
    out = Path(args.out)
    names = args.names or ["uk8"]
    rounds = args.rounds
    steps = []
    data = [PROGRAMS]
    caches = []
    for name in names:
        game, user, rec, mod, warm_cache = LABS[name]
        data.extend([game, user, rec])
        if mod:
            data.append(mod)
        if warm_cache:
            data.append(warm_cache)
            steps.append(f"cp -r {warm_cache} cache-rust-{name} && chmod -R u+w cache-rust-{name}")
        else:
            steps.append(f"mkdir -p cache-rust-{name}/own")
        caches.append(f"cache-ours-{name}")
        steps.append(f"./{program.name} listed --recording {rec} --game {game} --user {user} --cache cache-ours-{name} --out warm-{name}.json")
        for r in range(rounds):
            steps.append(
                f'wine {PROGRAMS}/navy-shipped.exe setups recorded --part 9999/10000 --game {game} --user {user} --cache cache-rust-{name} --own cache-rust-{name}/own --recording {rec} --out rust.{name}.{r}.jsonl 2> rust.{name}.{r}.err'
            )
            steps.append(
                f"./{program.name} time-list --rounds 2 --recording {rec} --game {game} --user {user} --cache cache-ours-{name} > ours.{name}.{r}.txt 2> ours.{name}.{r}.err"
            )
            steps.append("uptime")
    steps.append("grep -H . rust.*.err ours.*.err ours.*.txt")
    cmd = " && ".join(steps)
    return boat_call([cmd], ["rust.*.err", "ours.*.err", "ours.*.txt"], out, send=[program], data=data, cache=caches, minutes=10)


def scenarios_cmd(args):
    """The answers must not depend on the number of threads, nor on who writes the file meanwhile."""
    program, out = Path(args.program), Path(args.out)
    game, user, rec, _, _ = LABS["plain"]
    guns, other = f"{NAVY}/recordings/{args.before}.battleplan", f"{DRIVE}/reference/inputs/made/{args.other}.battleplan"
    base = f"./{program.name}"
    flags = f"--recording {rec} --game {game} --user {user}"
    data = [game, user, rec, guns, other]
    zedland = f"{DRIVE}/reference/inputs/made/navy-of-zedland.battleplan"
    data.append(zedland)
    # With the same campaign the program opens the file again and goes on. With another one it may not, and as the two are answered otherwise in
    # everything, an answer that is made of both would be seen.
    pairs = {"same": (guns, ""), "other": (zedland, " --differ yes")}
    write = {
        # In place, so that a reader also meets half a file, and by another file under the same name.
        "in-place": f"cat B > W; sleep 0.004; cat {rec} > W; sleep 0.004",
        "renamed": f"cat B > W.new; mv -f W.new W; sleep 0.004; cat {rec} > W.new; mv -f W.new W; sleep 0.004",
    }
    jobs = [f"{base} replaced {flags} --cache cache-replaced --after {other}"]
    for (name, step), (pair, (before, more)), threads in itertools.product(write.items(), pairs.items(), (1, 16)):
        work = f"work-{name}-{pair}.battleplan"
        own = f"{threads}-{work}"
        loop = step.replace("W", own).replace("B", before)
        jobs.append(
            f"cat {rec} > {own}; ( while [ ! -e stop-{own} ]; do {loop}; done ) & "
            f"BLOOD_THREADS={threads} wine {base} churn {flags} --before {before}{more} --work {own} --rounds 1000 --cache cache-churn-{name}-{pair}-{threads}; code=$?; touch stop-{own}; wait; exit $code"
        )
    for lab in ("uk8", "long8"):
        lab_game, lab_user, lab_rec, mod, _ = LABS[lab]
        data += [lab_game, lab_user, lab_rec, mod]
        lab_flags = f"--recording {lab_rec} --game {lab_game} --user {lab_user}"
        steps = []
        for threads in (1, 2, 16):
            env = f"BLOOD_THREADS={threads}"
            steps.append(f"{env} {base} listed {lab_flags} --cache cache-threads-{lab} --out list-{lab}-{threads}.json")
            steps.append(f"{env} {base} recorded {lab_flags} --cache cache-threads-{lab} --part 0/64 --out setups-{lab}-{threads}.jsonl")
        for threads in (2, 16):
            steps.append(f"cmp list-{lab}-1.json list-{lab}-{threads}.json && cmp setups-{lab}-1.jsonl setups-{lab}-{threads}.jsonl")
        steps.append(f"echo {lab}: the same with 1, 2 and 16 threads, $(wc -l < setups-{lab}-1.jsonl) setups")
        jobs.append(" && ".join(steps))
    fetch = [f"{kind}-{lab}-1.{end}" for lab in ("uk8", "long8") for kind, end in (("list", "json"), ("setups", "jsonl"))]
    jobs = [job for job in jobs if args.only in job]
    return boat_call(jobs, [] if args.only else fetch, out, send=[program], data=data, cache=["cache-*"], minutes=10)


def main(argv):
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)

    p1 = sub.add_parser("rust-listed")
    p1.add_argument("out")
    p1.add_argument("names", nargs="*")

    p2 = sub.add_parser("compare")
    p2.add_argument("program")
    p2.add_argument("out")
    p2.add_argument("names", nargs="*")
    p2.add_argument("--rust-listed")
    p2.add_argument("--rust-uk8-extra")
    p2.add_argument("--final")

    p3 = sub.add_parser("time")
    p3.add_argument("program")
    p3.add_argument("out")
    p3.add_argument("names", nargs="*")
    p3.add_argument("--rounds", type=int, default=3)

    p4 = sub.add_parser("scenarios")
    p4.add_argument("program")
    p4.add_argument("out")
    p4.add_argument("--other", default="campaign-alpha")
    p4.add_argument("--before", default="no-admiral", help="a recording of the same campaign as plain")
    p4.add_argument("--only", default="", help="only the commands with this word")

    args = p.parse_args(argv)
    if args.cmd == "rust-listed":
        return rust_listed(args)
    if args.cmd == "compare":
        return compare_cmd(args)
    if args.cmd == "scenarios":
        return scenarios_cmd(args)
    return time_cmd(args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
