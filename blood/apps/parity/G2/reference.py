"""Builds the Rust side of G2 on Boat (Python 3.11+): python blood/apps/parity/G2/reference.py [OUT]

Lays the folder `oracle` out as crates/g2-oracle, with a copy of crates/app-update/src around it, and builds g2-oracle.exe
into the folder OUT; without OUT it only lays the crate out. The updater's version is one that the native setup can follow; it
takes its feed from the environment, as a development build does. The crate is never committed: delete it afterwards.
"""
from pathlib import Path
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
VERSION = "0.1.1-nightly.20261220.5000"


STAGE = """
pub(crate) fn stage_for_tests(root: &Path, version: &str, package: &[u8]) -> Result<String, String> {
    stage_exclusive(root, version, package).map(|staged| staged.path.display().to_string())
}
"""


def lay_out():
    app, crate = ROOT / "crates" / "app-update", ROOT / "crates" / "g2-oracle"
    shutil.rmtree(crate, ignore_errors=True)
    shutil.copytree(app / "src", crate / "src")
    shutil.copyfile(app / "updater.pub", crate / "updater.pub")
    shutil.copyfile(HERE / "oracle" / "Cargo.toml", crate / "Cargo.toml")
    (crate / "src" / "main.rs").write_text((app / "src" / "lib.rs").read_text(encoding="utf-8") + (HERE / "oracle" / "entry.rs").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
    (crate / "src" / "lib.rs").unlink()
    windows = crate / "src" / "windows" / "mod.rs"
    windows.write_text(windows.read_text(encoding="utf-8") + STAGE, encoding="utf-8", newline="\n")
    library = crate / "src" / "main.rs"
    asked = 'option_env!("BATTLEPLAN_VERSION")'
    text = library.read_text(encoding="utf-8")
    assert text.count(asked) == 1
    library.write_text(text.replace(asked, f'Some("{VERSION}")'), encoding="utf-8", newline="\n")
    for file in (HERE / "oracle").glob("*.rs"):
        if file.name != "entry.rs":
            shutil.copyfile(file, crate / "src" / file.name)


if __name__ == "__main__":
    lay_out()
    if len(sys.argv) > 1:
        sys.exit(subprocess.run([sys.executable, str(ROOT / "tools" / "boat.py"), "build", "--release", "-p", "g2-oracle", "--bin", "g2-oracle", "--out", sys.argv[1]], cwd=ROOT).returncode)
