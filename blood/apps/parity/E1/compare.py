"""Compares unit E1 with the Rust crates (Python 3.11+): every constant of the engine package, the types of the game's
fields (fields.py), what the readers of `engine.memory`, `engine.deploy` and `engine.parts` answer for made-up memory, a
third of it damaged, and what `engine.deploy` answers for the memory of a real game.

    python tools/cargo.py --local build --release -p engine-dlc -p engine-research ...     (all crates named in CRATES)
    python blood/apps/parity/E1/compare.py OUT [--crates DIR] [--count N] [--ship] [--trace FILE ...]

`DIR` is the `build` folder of a release build of the same sources, target/release/build of this checkout if left out.
OUT gets the programs, the cases and both sides' answers. `--ship` builds the Blood side as it is shipped. `--trace` is a
packed trace of the game, as Z6 records them (traced.py); what comes out of it stays in OUT.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("--crates", type=Path, default=root / "target" / "release" / "build")
options.add_argument("--count", default="6000")
options.add_argument("--ship", action="store_true")
options.add_argument("--trace", type=Path, nargs="*", default=[])
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
CRATES = sorted(set(re.findall(r"\b(engine_\w+)::", (here / "constants.rs").read_text(encoding="utf-8"))) | {"engine_dlc", "engine_native_memory", "engine_native_parts"})


def rust(name):
    arguments = [f"-Ldependency={folder.as_posix()}" for folder in options.crates.glob("*/*/out")]
    for crate in CRATES:
        found = [*options.crates.glob(f"{crate.replace('_', '-')}/*/out/lib{crate}-*.rlib")]
        if not found:
            sys.exit(f"{crate} is not built: see the head of this file")
        arguments += ["--extern", f"{crate}={max(found, key=lambda path: path.stat().st_mtime).as_posix()}"]
    (out / "arguments.txt").write_text("\n".join(arguments), encoding="utf-8")
    toolchain = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    program = out / f"{name}.exe"
    linker = ["-C", "linker=lld-link"] if os.name == "nt" else []
    subprocess.run(["rustc", f"+{toolchain}", "--edition", "2024", "-O", "-A", "warnings", *linker, str(here / f"{name}.rs"), f"@{out / 'arguments.txt'}", "-o", str(program)], check=True)
    return program


def agree(name):
    """Whether both sides wrote the same lines."""
    want, got = ((out / f"{name}.{side}").read_bytes().split(b"\n") for side in ("rust", "blood"))
    wrong = [at for at in range(max(len(want), len(got))) if want[at:at + 1] != got[at:at + 1]]
    print(f"{name}: {len(want) - 1} lines, {len(wrong)} differ")
    for at in wrong[:4]:
        a, b = (want[at] if at < len(want) else b"", got[at] if at < len(got) else b"")
        start = max(0, next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))) - 60)
        print(f"  line {at + 1} from character {start}\n    rust  {a[start:start + 160].decode('utf-8', 'replace')}\n    blood {b[start:start + 160].decode('utf-8', 'replace')}")
    return not wrong


# An old answer must never stand for a new one.
for old in [*out.glob("*.blood"), *out.glob("*.rust")]:
    old.unlink()
fields = subprocess.run([sys.executable, str(here / "fields.py")]).returncode == 0
subprocess.run([str(rust("constants")), str(out / "constants.rust")], check=True)
vectors = str(rust("vectors"))
subprocess.run([vectors, str(out / "cases"), str(out / "vectors.rust"), options.count], check=True)
program = out / "parity_e1.exe"
subprocess.run([sys.executable, str(root / "tools" / "blood.py"), "build", "parity_e1.main", *([] if options.ship else ["--dev"]), "-o", str(program)], check=True, cwd=root)
subprocess.run([str(program), "constants", str(out / "constants.blood")], check=True)
subprocess.run([str(program), "vectors", str(out / "cases"), str(out / "vectors.blood")], check=True)
compared = ["constants", "vectors"]
for trace in options.trace:
    name = f"deploy-{trace.stem}"
    memory = str(out / f"{name}.memory")
    subprocess.run([sys.executable, str(here / "traced.py"), str(trace), memory], check=True)
    subprocess.run([vectors, "deploy", memory, str(out / f"{name}.rust")], check=True)
    subprocess.run([str(program), "deploy", memory, str(out / f"{name}.blood")], check=True)
    compared.append(name)
sys.exit(not all([fields, *[agree(name) for name in compared]]))
