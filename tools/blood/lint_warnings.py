"""Compare a complete linter run with the remaining warnings from the compiler switch."""
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys


LIST = Path("toolchain/lint-warnings.txt")


def counts(text):
    result = Counter()
    for number, line in enumerate(text.splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        path, rule, count = line.rsplit(" ", 2)
        if (path, rule) in result or int(count) <= 0:
            raise ValueError(f"{LIST}:{number}: expected a unique file and rule with a positive count")
        result[path, rule] = int(count)
    return result


def compare(found, listed, prior):
    changes = [
        ("new warning", found - listed),
        ("remove from the list", listed - found),
        ("list grew since the base", listed - prior),
    ]
    for reason, differences in changes:
        for (file, rule), count in sorted(differences.items()):
            print(f"{file}: {rule}: {reason} ({count})", file=sys.stderr)
    return int(any(differences for _, differences in changes))


def check(command, base):
    done = subprocess.run([*command, "--json"], stdout=subprocess.PIPE, encoding="utf-8")
    if done.returncode not in (0, 1):
        print(done.stdout, end="")
        return done.returncode
    try:
        report = json.loads(done.stdout)
    except json.JSONDecodeError:
        print(done.stdout, end="")
        raise SystemExit("The linter did not return a complete report")
    if report["refused"] or report["unseen"]:
        print(done.stdout, end="")
        return 1
    found = Counter()
    for item in report["findings"]:
        if item["severity"] == "warning":
            found[item["file"], item["rule"]] += 1
            print(f"{item['file']}:{item['line']}:{item['column']}: warning {item['rule']}: {item['message']}")
            if item["suggestion"]:
                print(f"    {item['suggestion']}")
    if done.returncode != int(bool(found)):
        raise SystemExit("The linter's exit status disagrees with its report")
    listed = counts(LIST.read_text(encoding="utf-8"))
    present = subprocess.check_output(["git", "ls-tree", "--name-only", base, "--", LIST])
    if present:
        prior = counts(subprocess.check_output(["git", "show", f"{base}:./{LIST.as_posix()}"], encoding="utf-8"))
    else:
        print(f"{LIST} is introduced in this change")
        prior = listed
    sys.stdout.flush()
    return compare(found, listed, prior)
