"""Refuse unit tests outside the crates that keep them (Python 3.11+).

usage: python tools/check-unit-tests.py [--root DIR]

The product is checked end to end: the tests in crates/app-shell/tests drive the real app and
command line. Unit tests live only in the collector and engine crates, whose game-memory readers
no end-to-end test can reach without the game, and in the recording format crates
(recording-format, recording-writer, replay-data, replay-rows*, replay-journal), whose codecs, compaction and
recovery have more byte-level cases than a recorded campaign meets (crates/test-unify is the
generated crate that gives the collector and engine test builds one feature set). Anywhere else
this fails, by file and line, on:

  a test, bench or test-only item in Rust source (`#[test]`, `#[cfg(test)]`, `cfg!(test)`,
  `#[bench]`, `proptest!`);
  a `tests/` or `benches/` folder holding Rust;
  a manifest with dev-dependencies or a `[[test]]` or `[[bench]]` target, or whose library does
  not say `test = false` and `bench = false`, so a test module added later would never even be
  built.

Test what you changed through crates/app-shell/tests, or delete the test.
"""

import argparse
import re
import sys
import tomllib
from pathlib import Path

KEEPS_UNIT_TESTS = ("collector", "engine", "test-unify", "replay-rows")
ALSO_KEEP_UNIT_TESTS = ("recording-format", "recording-writer", "replay-data", "replay-journal")
END_TO_END = "app-shell"
ATTRIBUTE = re.compile(r"#!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]")
TEST_ATTRIBUTE = re.compile(r"^#!?\[(?:[a-z_]+::)*test\]$|^#!?\[bench\]$|^#!?\[cfg(?:_attr)?\(.*(?<![\w\"-])test(?![\w-])")
TEST_MACRO = re.compile(r"\bcfg!\([^\n]*?(?<![\w\"-])test(?![\w-])|\bproptest!\s*[{(]")
MESSAGE = "unit tests live only in the collector, engine and recording format crates; test this through crates/app-shell/tests, or delete it"


def keeps_unit_tests(crate):
    return crate.startswith(KEEPS_UNIT_TESTS) or crate in ALSO_KEEP_UNIT_TESTS


def source_findings(relative, text):
    lines = {text.count("\n", 0, found.start()) + 1 for found in ATTRIBUTE.finditer(text) if TEST_ATTRIBUTE.search(" ".join(found.group().split()))}
    lines |= {number for number, line in enumerate(text.splitlines(), 1) if TEST_MACRO.search(line)}
    return [f"{relative}:{number}: {MESSAGE}" for number in sorted(lines)]


def manifest_findings(relative, manifest, has_library):
    found = []
    tables = [manifest] + list((manifest.get("target") or {}).values())
    if any("dev-dependencies" in table for table in tables):
        found.append(f"{relative}: dev-dependencies outside the crates that keep unit tests; {MESSAGE}")
    if "test" in manifest or "bench" in manifest:
        found.append(f"{relative}: a [[test]] or [[bench]] target outside the crates that keep unit tests; {MESSAGE}")
    library = manifest.get("lib") or {}
    if has_library and not (library.get("test") is False and library.get("bench") is False):
        found.append(f"{relative}: [lib] must say `test = false` and `bench = false`; {MESSAGE}")
    return found


def findings(root):
    found = []
    for crate_dir in sorted(path for path in (root / "crates").iterdir() if (path / "Cargo.toml").is_file()):
        crate = crate_dir.name
        if keeps_unit_tests(crate):
            continue
        manifest = tomllib.loads((crate_dir / "Cargo.toml").read_text(encoding="utf-8"))
        relative = (crate_dir / "Cargo.toml").relative_to(root).as_posix()
        if crate != END_TO_END:
            found += manifest_findings(relative, manifest, (crate_dir / "src" / "lib.rs").is_file() or "lib" in manifest)
        for path in sorted(crate_dir.rglob("*.rs")):
            parts = path.relative_to(crate_dir).parts
            if crate == END_TO_END and parts[0] == "tests":
                continue
            name = path.relative_to(root).as_posix()
            if parts[0] in ("tests", "benches"):
                found.append(f"{name}:1: a {parts[0]} folder outside crates/app-shell; {MESSAGE}")
                continue
            found += source_findings(name, path.read_text(encoding="utf-8", errors="replace"))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    found = findings(parser.parse_args().root)
    for line in found:
        print(line)
    if found:
        print(f"FAIL {len(found)} unit test(s) or test wiring outside the crates that keep unit tests")
        return 1
    print("ok unit tests: only where they are kept")
    return 0


if __name__ == "__main__":
    sys.exit(main())
