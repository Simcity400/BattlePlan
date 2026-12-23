"""Compares unit E1 with the Rust crates (Python 3.11+): the constants of the engine package, the types of the game's fields
and what else only the text of the Rust sources says (fields.py), what the readers of `engine.memory`, `engine.deploy` and
`engine.parts` answer for made-up memory, a third of it damaged, and what `engine.deploy` answers for the memory of a real game.

    python blood/apps/parity/E1/compare.py OUT [--count N] [--ship] [--trace FILE ...]

OUT gets the programs, the cases and both sides' answers. The Rust side is built on Boat from this checkout's crates, in a
crate that is there only for the build, and kept in OUT until those sources change. `--ship` builds the Blood side as it is
shipped. `--trace` is a packed trace of the game, as Z6 records them (traced.py); what comes out of it stays in OUT.

Every constant of `engine.memory`, `engine.parts` and `engine.deploy` is compared here, and of the other folders those that E1
wrote down; what their owners added is compared by their owners. Every reason for which a reader of `engine.memory` or `engine.deploy`
refuses has to come up in the made-up memory, but for those in NEVER.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

here = Path(__file__).resolve().parent
root = here.parents[3]
options = argparse.ArgumentParser()
options.add_argument("out", type=Path)
options.add_argument("--count", default="6000")
options.add_argument("--ship", action="store_true")
options.add_argument("--trace", type=Path, nargs="*", default=[])
options = options.parse_args()
out = options.out.resolve()
out.mkdir(parents=True, exist_ok=True)
NEVER = {
    "requested content address overflow": "the list was read whole with the same stride",
    "table address overflow": "a list that was read as one of pointers has an address for its second slot",
}


def rust():
    """Builds the two programs of the Rust side, unless those in OUT are of the same sources."""
    names = ("constants", "vectors")
    texts = {name: (here / f"{name}.rs").read_bytes() for name in names}
    git = lambda *words: subprocess.run(["git", *words], cwd=root, capture_output=True, text=True, check=True).stdout
    if git("status", "--porcelain", "--", "crates", "Cargo.toml", "Cargo.lock").strip():
        sys.exit("crates has changes of its own: the Rust side has to be the reference")
    state = hashlib.sha256(b"".join(texts.values()) + git("rev-parse", "HEAD:crates").encode()).hexdigest()
    ending = ".exe" if os.name == "nt" else ""
    programs, stamp = [out / f"e1-{name}{ending}" for name in names], out / "rust.txt"
    if stamp.exists() and stamp.read_text(encoding="utf-8") == state and all(program.exists() for program in programs):
        return programs
    crate, lock = root / "crates" / "e1-oracle", (root / "Cargo.lock").read_bytes()
    used = sorted({word.replace("_", "-") for text in texts.values() for word in re.findall(r"\b(engine_\w+)::", text.decode("utf-8"))})
    manifest = ['[package]', 'name = "e1-oracle"', 'version = "0.0.0"', 'edition = "2024"', 'publish = false', '', '[dependencies]',
                *[f"{name}.workspace = true" for name in used], *[line for name in names for line in ("", "[[bin]]", f'name = "e1-{name}"', f'path = "{name}.rs"')]]
    bins = [word for name in names for word in ("--bin", f"e1-{name}")]
    try:
        crate.mkdir()
        (crate / "Cargo.toml").write_text("\n".join(manifest) + "\n", encoding="utf-8")
        for name, text in texts.items():
            (crate / f"{name}.rs").write_bytes(text)
        if os.name == "nt":
            subprocess.run([sys.executable, "tools/boat.py", "build", "--release", "-p", "e1-oracle", *bins, "--out", str(out)], cwd=root, check=True)
        else:
            subprocess.run([sys.executable, "tools/cargo.py", "--local", "build", "--release", "-p", "e1-oracle", *bins], cwd=root, check=True)
            for program in programs:
                shutil.copy2(root / "target" / "release" / program.name, program)
    finally:
        shutil.rmtree(crate, ignore_errors=True)
        (root / "Cargo.lock").write_bytes(lock)
    stamp.write_text(state, encoding="utf-8")
    return programs


def refusals():
    """The refusals of the two folders that no answer of the made-up memory has."""
    texts = [path.read_text(encoding="utf-8") for folder in ("memory", "deploy") for path in (root / "blood" / "pkg" / "engine" / folder).glob("*.blood") if not path.name.endswith("_tests.blood")]
    quoted = [re.sub(r"///[^\n]*", "", text) for text in texts]
    reasons = {why for text in quoted for why in re.findall(r'"([a-zA-Z/]+(?: [\w/-]+){2,})"', text)}
    reasons |= {name for text in quoted for cases in re.findall(r"enum SetError \{([^}]*)\}", text) for name in re.findall(r"\w+", cases)}
    answers = (out / "vectors.rust").read_text(encoding="utf-8")
    never = sorted(why for why in reasons if f"!{why}" not in answers and why not in NEVER)
    print(f"refusals: {len(reasons)} reasons, {len(reasons & NEVER.keys())} cannot come up, {len(never)} never did", *never, sep="\n    ")
    return not never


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


for old in [*out.glob("*.blood"), *out.glob("*.rust")]:
    old.unlink()
fields = subprocess.run([sys.executable, str(here / "fields.py")]).returncode == 0
constants, vectors = map(str, rust())
subprocess.run([constants, str(out / "constants.rust")], check=True)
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
sys.exit(not all([fields, refusals(), *[agree(name) for name in compared]]))
