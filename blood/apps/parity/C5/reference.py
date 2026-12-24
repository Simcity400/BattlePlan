"""Lays the Rust side of unit C5 into a checkout, as the example `c5` of the crate aircraft-catalogue.

    python blood/apps/parity/C5/reference.py CHECKOUT

The example asks for the features of serde_json that crates/app-runtime asks for, because one program has one serde_json: with
them the app refuses 1e39 for a number of 32 bits, without them it reads it as endless. `recording` gives the function that
writes what a recording keeps of a game, for the kind `sprites:unproven-made`.
"""
from pathlib import Path
import re
import shutil
import sys

HERE, CHECKOUT = Path(__file__).parent, Path(sys.argv[1])
CRATE = CHECKOUT / "crates/aircraft-catalogue"
NEEDS = """content-reader-abilities content-reader-focus content-reader-gfx content-reader-naval-combat-defines content-reader-naval-path
content-reader-province-area content-reader-raids content-reader-regions content-reader-script content-reader-settings
content-reader-state-categories content-reader-unit-path dashboard-core dashboard-tables engine-executable platform replay-data
replay-identity serde_json sha2""".split()


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


app = (CHECKOUT / "crates/app-runtime/Cargo.toml").read_text(encoding="utf-8")
serde_json = re.search(r"^serde_json = \{.*float_roundtrip.*\}$", app, re.M).group()

example = CRATE / "examples/c5"
example.mkdir(parents=True, exist_ok=True)
for file in HERE.glob("*.rs"):
    shutil.copy(file, example / ("main.rs" if file.name == "oracle.rs" else file.name))
main = (example / "main.rs").read_text(encoding="utf-8")
write(example / "main.rs", re.sub(r"#\[path = [^\n]*\nmod province_area;\nuse content_reader_map::[^\n]*\n", "use content_reader_province_area::province_area;\n", main))

manifest = (CRATE / "Cargo.toml").read_text(encoding="utf-8")
head, _, tail = manifest.partition("[dev-dependencies]\n")
if not tail:
    head = head.partition("[lints]\n")[0]
lines = ['content-reader-layers = { workspace = true, features = ["recording"] }']
lines += [serde_json if name == "serde_json" else f"{name}.workspace = true" for name in NEEDS]
write(CRATE / "Cargo.toml", head + "[dev-dependencies]\n" + "".join(f"{line}\n" for line in lines) + "\n[lints]\n" + manifest.partition("[lints]\n")[2])

lock = (CHECKOUT / "Cargo.lock").read_text(encoding="utf-8")
own = re.findall(r"^([a-z-]+)\.workspace = true$", head.partition("[dependencies]\n")[2], re.M)
at = lock.index("dependencies = [", lock.index('name = "aircraft-catalogue"\n'))
write(CHECKOUT / "Cargo.lock", lock[:at] + "dependencies = [\n" + "".join(f' "{name}",\n' for name in sorted({*own, *NEEDS})) + lock[lock.index("]", at):])
