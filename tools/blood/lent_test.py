"""What a test file lends to the tests of another package comes along whole.

Tests of a package are built without the other packages' tests, but for the files that show something to others. Such a file may not lean on what is
private in a neighbour that stays behind: then a change that touches only the borrower builds no tests, although everything is right
when both packages are asked together.
"""
from collections import defaultdict
from pathlib import Path
import re
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SHOWS = re.compile(r"(?m)^(?:pub |fn |struct |enum |const |layer |service |trait |type |bundle |linear |impl )")
HEAD = re.compile(r"(?:pub |priv )?(?:shareable |linear |extern |inline )*(?:fn|struct|enum|const|layer|service|trait|type|bundle)\s+([\w.]+)")
QUIET = re.compile(r'"(?:[^"\\\n]|\\.)*"|//[^\n]*')
NAME = re.compile(r"(?<![\w.])([A-Za-z_]\w*)")
FULL = re.compile(r"(?<![\w.])((?:[a-z_]\w*\.)+)([A-Za-z_]\w*)")
BOUND = re.compile(r"\b(?:let|for|mut|move|is)\s+(?:mut\s+)?\(?([\w, ]+)|(?:\.\w+\(|\||[(,{]\s*)([a-z_]\w*)\s*(?=[:,)|=]|=>)|<(\w+)[:,>]")


def declarations(text):
    """Each declaration that begins a line, tests apart: its name, whether others see it, and its text."""
    starts = [found.start() for found in re.finditer(r"(?m)^(?=[a-z])", text)] + [len(text)]
    for start, end in zip(starts, starts[1:]):
        if head := HEAD.match(text, start, end):
            yield head[1], not text.startswith("priv ", start), text[start:end]


def free_names(text):
    """The names that stand by themselves and that the text does not bind itself, or that it calls."""
    bound = {name for found in BOUND.finditer(text) for part in found.groups() if part for name in re.findall(r"\w+", part)}
    called = set(re.findall(r"(?<![\w.])([A-Za-z_]\w*)\(", text))
    return {name for name in NAME.findall(text) if name not in bound or name in called}


def left_behind(root):
    """(file, what it lends, what that leans on, the neighbour that has it) for everything that does not come along."""
    folders, texts, users = defaultdict(list), {}, defaultdict(set)
    for base in ("pkg", "apps"):
        for path in sorted((root / base).rglob("*_tests.*")):
            if path.suffix in (".blood", ".linux"):
                texts[path] = QUIET.sub(lambda found: '""' if found[0].startswith('"') else "", path.read_text(encoding="utf-8"))
                folders[path.parent].append(path)
                for space, name in FULL.findall(texts[path]):
                    users[space + name].add(path.relative_to(root).parts[:2])
    for files in folders.values():
        parts = {path: list(declarations(texts[path])) for path in files}
        shown = [path for path in files if SHOWS.search(texts[path])]
        there = {name for path in shown for name, _, _ in parts[path]}
        away = {name: path.name for path in files if path not in shown for name, _, _ in parts[path]}
        for path in shown:
            space = re.search(r"(?m)^namespace ([\w.]+)", texts[path])
            if not space:
                continue
            leans = defaultdict(set)
            for name, _, text in parts[path]:
                leans[name] |= free_names(text)
            for lent in {name for name, seen, _ in parts[path] if seen and users[f"{space[1]}.{name}"] - {path.relative_to(root).parts[:2]}}:
                reached, pending = set(), [lent]
                while pending:
                    if (name := pending.pop()) in reached:
                        continue
                    reached.add(name)
                    pending += leans[name] & leans.keys()
                    for missing in leans[name] & away.keys() - there:
                        yield path.relative_to(root).as_posix(), lent, missing, away[missing]


class Lent(unittest.TestCase):
    def test_a_helper_that_leans_on_a_neighbour_that_stays_behind_is_found(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name, text in (("pkg/campaign/open/battle_tests.blood", "namespace campaign.open\n\nfn at_sea(path: str) -> u64 { written(path) }\npriv fn written(path: str) -> u64 {\n    let count = declared(path)\n    count\n}\nfn own() { stays() }\n"),
                               ("pkg/campaign/open/hour_tests.blood", 'namespace campaign.open\n\npriv fn declared(path: str) -> u64 { 1 }\npriv fn count() {}\npriv fn stays() {}\ntest "x" { assert declared("a") == 1 }\n'),
                               ("pkg/app/read_tests.blood", 'namespace app\n\ntest "y" { assert campaign.open.at_sea("a") == 1 }\n')):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            self.assertEqual(list(left_behind(root)), [("pkg/campaign/open/battle_tests.blood", "at_sea", "declared", "hour_tests.blood")])

    def test_everything_that_tests_lend_to_another_package_comes_along(self):
        self.assertEqual(sorted(set(left_behind(ROOT))), [])


if __name__ == "__main__":
    unittest.main()
