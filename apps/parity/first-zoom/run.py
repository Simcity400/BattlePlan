"""run.py --game GAME --stack STACK --recording RECORDING PROGRAM ..: reads the parts of the map with the mod of STACK as it was recorded and with one file of it changed since, each before and behind the comparison, with an empty cache.

STACK is a user folder whose only mod is one that the recording was made with. A copy of it with a comment more in its first text file is made in a folder of its own, which goes at the end. Ends with 1 when a program ends with a needed part missing, or when the campaign's rules are withheld in another run than the one that asks for it: the changed mod behind the comparison."""
import argparse, os, pathlib, re, shutil, subprocess, sys, tempfile


def changed(stack, work):
    user = work / "changed"
    shutil.copytree(stack, user)
    note = next((user / "mod").glob("*.mod"))
    text = note.read_text(encoding="utf-8")
    files = pathlib.Path(re.search(r'^path="([^"]+)"', text, re.M)[1])
    own = work / "mod"
    shutil.copytree(files, own)
    first = next(file for file in sorted(own.rglob("*.txt")))
    first.chmod(0o644)
    with first.open("ab") as out:
        out.write(b"\n# updated\n")
    note.chmod(0o644)
    drive = "Z:" if os.name == "posix" else ""
    note.write_text(re.sub(r'^path="[^"]+"', f'path="{drive}{own.resolve().as_posix()}"', text, flags=re.M), encoding="utf-8")
    return user


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for name in ("game", "stack", "recording"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("programs", nargs="+")
    given = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="first-zoom-", dir=".") as work:
        return judged(given, pathlib.Path(work))


def judged(given, work):
    users = {"as recorded": given.stack, "changed since": str(changed(given.stack, work))}
    bad = []
    for program in given.programs:
        for told, user in users.items():
            for when in ("before", "behind"):
                cache = work / "cache"
                shutil.rmtree(cache, ignore_errors=True)
                cache.mkdir()
                run = subprocess.run([*(["wine"] if os.name == "posix" and program.endswith(".exe") else []), program, given.game, user, str(cache), given.recording, when], capture_output=True, text=True, encoding="utf-8", errors="replace")
                print(f"== {pathlib.Path(program).stem}, the mod {told}, {when} the comparison: ended with {run.returncode}")
                print("\n".join(line for line in (run.stdout + run.stderr).splitlines() if "fixme:" not in line), flush=True)
                case = f"{pathlib.Path(program).stem}, the mod {told}, {when}"
                withheld = re.search(r"^rules withheld: (\d+)$", run.stdout, re.M)
                if run.returncode or not re.search(r"^raid content \(needed\): read$", run.stdout, re.M):
                    bad.append(f"{case}: no map is drawn")
                elif (int(withheld[1]) > 0) != (told == "changed since" and when == "behind"):
                    bad.append(f"{case}: {withheld[1]} rules withheld, so this run proves nothing")
    print("\n".join(bad) or "ok")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
