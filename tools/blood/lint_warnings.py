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


def complete(code, text):
    """The linter's report, or None, with what it printed, when it did not see everything that was asked."""
    if code not in (0, 1):
        print(text, end="")
        return None
    try:
        report = json.loads(text)
    except json.JSONDecodeError:
        print(text, end="")
        raise SystemExit("The linter did not return a complete report")
    if missed := [*report["refused"], *report["unseen"]]:
        for rule, place, *words in missed:
            print(f"{place}: {rule}: {' '.join(words)}")
        return None
    if code != int(bool(warnings(report))):
        raise SystemExit("The linter's exit status disagrees with its report")
    return report


def warnings(report):
    return Counter((item["file"], item["rule"]) for item in report["findings"] if item["severity"] == "warning")


def line(item):
    return f"{item['file']}:{item['line']}:{item['column']}: warning {item['rule']}: {item['message']}" + (f"\n    {item['suggestion']}" if item["suggestion"] else "")


def listed_at(base, listed):
    """The list as the commit `base` has it, or `listed` when this change brings it."""
    if subprocess.check_output(["git", "ls-tree", "--name-only", base, "--", LIST]):
        return counts(subprocess.check_output(["git", "show", f"{base}:./{LIST.as_posix()}"], encoding="utf-8"))
    print(f"{LIST} is introduced in this change")
    return listed


def check(command, base):
    done = subprocess.run([*command, "--json"], stdout=subprocess.PIPE, encoding="utf-8")
    report = complete(done.returncode, done.stdout)
    if report is None:
        return done.returncode or 1
    for item in report["findings"]:
        if item["severity"] == "warning":
            print(line(item))
    listed = counts(LIST.read_text(encoding="utf-8"))
    prior = listed_at(base, listed)
    sys.stdout.flush()
    return compare(warnings(report), listed, prior)
