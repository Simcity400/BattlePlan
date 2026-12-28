"""Compares starting navies (`histories`) of every country at every bookmark date across vanilla, campaign and modded stacks
against PR #2060's `navy.exe` (5cab099c3a) on Boat.

    python parity/NS9/histories.py SIMULATOR_EXE OUT_DIR [--stacks vanilla campaign modded] [--final WHY]

SIMULATOR_EXE is the built `parity_simulator.main` binary. Runs `navy.exe histories` and `simulator.exe histories` side by side
on Boat using the kept caches in captures/navy/caches/ and diffs every `<year>.starts` file byte-for-byte."""
import argparse
import os
import pathlib
import subprocess
import sys

os.environ.setdefault("BATTLEPLAN_BLOOD_REFERENCE", os.environ.get("BATTLEPLAN_PARITY_DATA", ".") + "/reference")
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "NS1"))
import run as reference

STACK_DATES = {
    "vanilla": "1936.1.1,1939.8.14",
    "campaign": "1936.1.1,1939.8.14",
    "modded": "1936.1.1,1939.8.14",
}


def compare_starts_dirs(stack, rust_out, ours_out, diff_dir="."):
    import glob
    rf = sorted(os.path.basename(p) for p in glob.glob(os.path.join(rust_out, "*.starts")))
    of = sorted(os.path.basename(p) for p in glob.glob(os.path.join(ours_out, "*.starts")))
    print(f"STACK {stack}: rust files={rf} ours files={of}")
    bad = 0
    for name in sorted(set(of) - set(rf)):
        print(f"EXTRA {stack}/{name}: ours wrote a date Rust did not")
        bad += 1
    for name in rf:
        rp, op = os.path.join(rust_out, name), os.path.join(ours_out, name)
        if not os.path.exists(op):
            print(f"MISSING {stack}/{name}")
            bad += 1
            continue
        rb, ob = open(rp, "rb").read(), open(op, "rb").read()
        rc = rb.count(b"\nstart\n") + (1 if rb.startswith(b"start\n") else 0)
        oc = ob.count(b"\nstart\n") + (1 if ob.startswith(b"start\n") else 0)
        if rb == ob:
            print(f"  {stack}/{name}: EXACT MATCH ({rc} countries, {len(rb)} bytes)")
        else:
            bad += 1
            rl, ol = rb.decode("utf-8", "replace").splitlines(), ob.decode("utf-8", "replace").splitlines()
            first = next((i for i, (a, b) in enumerate(zip(rl, ol)) if a != b), min(len(rl), len(ol)))
            print(f"  {stack}/{name}: DIFFER (rust={rc} countries {len(rb)}B, ours={oc} countries {len(ob)}B, first line {first+1}: rust={rl[first:first+1]} ours={ol[first:first+1]})")
            out_diff = os.path.join(diff_dir, f"diff-{stack}-{name}.txt")
            open(out_diff, "w", encoding="utf-8").write(f"first line {first+1}\n--- rust ---\n" + "\n".join(rl[max(0, first - 5):first + 15]) + "\n--- ours ---\n" + "\n".join(ol[max(0, first - 5):first + 15]) + "\n")
    return 1 if bad or not rf else 0


def stack_command(program_name, stack, dates):
    game, user, _ = reference.LABS[stack]
    rust_cache = f"cache-rust-{stack}"
    ours_cache = f"cache-ours-{stack}"
    rust_out = f"rust-{stack}"
    ours_out = f"ours-{stack}"
    warm = reference.warm(stack, rust_cache)
    rust_cmd = reference.navy(f"histories --game {game} --user {user} --cache {rust_cache} --own {rust_cache}/own --out {rust_out}")
    ours_cmd = f"./{program_name} histories --game {game} --user {user} --cache {ours_cache} --dates {dates} --out {ours_out}"
    check_py = (
        f"python3 -c '"
        f"import glob, os, sys; "
        f"rf = sorted(os.path.basename(p) for p in glob.glob(\"{rust_out}/*.starts\")); "
        f"of = sorted(os.path.basename(p) for p in glob.glob(\"{ours_out}/*.starts\")); "
        f"print(\"STACK {stack}: rust files=\", rf, \"ours files=\", of); "
        f"bad = 0\n"
        f"for name in sorted(set(of) - set(rf)):\n"
        f"    print(\"EXTRA {stack}/\" + name + \": ours wrote a date Rust did not\"); bad += 1\n"
        f"for name in rf:\n"
        f"    rp, op = \"{rust_out}/\" + name, \"{ours_out}/\" + name\n"
        f"    if not os.path.exists(op): print(\"MISSING\", name); bad += 1; continue\n"
        f"    rb, ob = open(rp, \"rb\").read(), open(op, \"rb\").read()\n"
        f"    rc = rb.count(b\"\\nstart\\n\") + (1 if rb.startswith(b\"start\\n\") else 0)\n"
        f"    oc = ob.count(b\"\\nstart\\n\") + (1 if ob.startswith(b\"start\\n\") else 0)\n"
        f"    if rb == ob: print(f\"  {stack}/{{name}}: EXACT MATCH ({{rc}} countries, {{len(rb)}} bytes)\")\n"
        f"    else:\n"
        f"        bad += 1\n"
        f"        rl, ol = rb.decode(\"utf-8\", \"replace\").splitlines(), ob.decode(\"utf-8\", \"replace\").splitlines()\n"
        f"        first = next((i for i, (a, b) in enumerate(zip(rl, ol)) if a != b), min(len(rl), len(ol)))\n"
        f"        print(f\"  {stack}/{{name}}: DIFFER (rust={{rc}} countries {{len(rb)}}B, ours={{oc}} countries {{len(ob)}}B, first line {{first+1}}: rust={{rl[first:first+1]}} ours={{ol[first:first+1]}})\")\n"
        f"        open(f\"diff-{stack}-{{name}}.txt\", \"w\", encoding=\"utf-8\").write(f\"first line {{first+1}}\\n--- rust ---\\n\" + \"\\n\".join(rl[max(0,first-5):first+15]) + \"\\n--- ours ---\\n\" + \"\\n\".join(ol[max(0,first-5):first+15]) + \"\\n\")\n"
        f"sys.exit(1 if bad or not rf else 0)'"
    )
    return f"{warm}{rust_cmd} && {ours_cmd} && {check_py}"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("program", nargs="?")
    p.add_argument("out", nargs="?")
    p.add_argument("--stacks", nargs="+", default=["vanilla", "campaign", "modded"])
    p.add_argument("--boat", default=os.environ.get("BOAT_RUN"), help="path of boat-run.py (defaults to BOAT_RUN)")
    p.add_argument("--final", metavar="WHY")
    p.add_argument("--compare-dirs", nargs=3, metavar=("STACK", "RUST_DIR", "OURS_DIR"))
    args = p.parse_args()
    if args.compare_dirs:
        return compare_starts_dirs(args.compare_dirs[0], args.compare_dirs[1], args.compare_dirs[2])
    if not args.program or not args.out:
        p.error("program and out are required unless --compare-dirs is given")
    if not args.boat:
        p.error("pass --boat or set BOAT_RUN to the path of boat-run.py")
    program = pathlib.Path(args.program).resolve()
    out = pathlib.Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    commands = [stack_command(program.name, stack, STACK_DATES[stack]) for stack in args.stacks]
    data = [reference.PROGRAMS, *(f"{reference.NAVY}/caches/{stack}" for stack in args.stacks), *(reference.MODS[s] for s in args.stacks if s in reference.MODS)]
    words = [
        sys.executable, args.boat,
        "--send", str(program),
        "--data", *sorted(set(data)),
        "--cache", "cache-ours-*",
        "--fetch", "diff-*.txt",
        "--to", str(out),
        *(["--final", args.final] if args.final else []),
        "--", *commands,
    ]
    return subprocess.call(words)


if __name__ == "__main__":
    sys.exit(main())
