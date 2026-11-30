"""Model-check the TLA+ specifications under formal/tla with a pinned TLC (Python 3.11+, Java 11+).

Every `<Spec>*.cfg` beside `<Spec>.tla` runs. A configuration whose name contains `_Buggy` (a mistake
the model must catch) or `_Reach` (a witness that a behaviour is reachable) must fail, and with the
invariant its `\\* Expect: <Invariant>` line names; every other one must pass. A configuration that
must fail runs on one worker, so the violation it reports does not depend on thread scheduling.
The jar is downloaded once into the cache folder and checked against its SHA-256.
"""

import argparse
import hashlib
import os
import re
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPECS = ROOT / "formal" / "tla"
JAR_URL = "https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar"
JAR_SHA256 = "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88"
EXPECT = re.compile(r"^\\\*\s*Expect:\s*(\w+)", re.MULTILINE)
VIOLATED = re.compile(r"Error: Invariant (\w+) is violated")
STATES = re.compile(r"([\d,]+) states generated, ([\d,]+) distinct states found")


def default_cache():
    configured = os.environ.get("TLA_TOOLS_CACHE")
    return Path(configured) if configured else Path.home() / ".cache" / "battleplan" / "tla"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fetch(cache):
    jar = cache / f"tla2tools-{JAR_SHA256[:16]}.jar"
    if jar.exists() and digest(jar) == JAR_SHA256:
        return jar
    cache.mkdir(parents=True, exist_ok=True)
    partial = jar.with_suffix(".part")
    with urllib.request.urlopen(JAR_URL) as response, partial.open("wb") as out:
        shutil.copyfileobj(response, out)
    found = digest(partial)
    if found != JAR_SHA256:
        partial.unlink()
        sys.exit(f"tla2tools.jar has SHA-256 {found}, expected {JAR_SHA256}")
    partial.replace(jar)
    return jar


def java():
    home = os.environ.get("JAVA_HOME")
    if home:
        candidate = Path(home) / "bin" / ("java.exe" if os.name == "nt" else "java")
        if candidate.exists():
            return str(candidate)
    found = shutil.which("java")
    if not found:
        sys.exit("TLC needs a Java runtime: put java on PATH or set JAVA_HOME")
    return found


def check(jar, cache, config):
    spec = config.with_name(config.name.split("_")[0].removesuffix(".cfg") + ".tla")
    work = cache / "work" / config.stem
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    failing = "_Buggy" in config.name or "_Reach" in config.name
    command = [
        java(), f"-Djava.io.tmpdir={work}", "-XX:+UseParallelGC", "-cp", str(jar), "tlc2.TLC",
        "-config", config.name, "-workers", "1" if failing else "auto", "-metadir", str(work / "states"), "-cleanup", spec.name,
    ]
    result = subprocess.run(command, cwd=config.parent, capture_output=True, text=True, encoding="utf-8")
    output = result.stdout + result.stderr
    shutil.rmtree(work, ignore_errors=True)
    violated = VIOLATED.findall(output)
    states = STATES.findall(output)
    counted = f"{states[-1][0]} states, {states[-1][1]} distinct" if states else "no state count"
    expected = EXPECT.findall(config.read_text(encoding="utf-8"))
    if failing:
        if not expected:
            return False, f"{config.name}: a failing configuration needs an Expect line"
        if violated == expected[:1]:
            return True, f"{config.name}: fails as intended, {violated[0]} violated ({counted})"
        return False, f"{config.name}: expected {expected[0]} to be violated, got {violated or 'no violation'}\n{output}"
    if result.returncode == 0 and "No error has been found" in output:
        return True, f"{config.name}: passes ({counted})"
    return False, f"{config.name}: failed\n{output}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, default=default_cache(), help="folder for the jar and TLC's work files")
    parser.add_argument("configs", nargs="*", type=Path, help="configurations to check; all by default")
    args = parser.parse_args()
    jar = fetch(args.cache)
    configs = [path.resolve() for path in args.configs] or sorted(SPECS.glob("*.cfg"))
    failed = False
    for config in configs:
        ok, message = check(jar, args.cache, config)
        print(message)
        failed |= not ok
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
