"""What `own_folder` empties, and what it leaves alone."""
import ast
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from own_folder import MARK, emptied


TREE = Path(__file__).resolve().parents[2]
WRAPPERS = ("resolve", "absolute", "expanduser")


def from_line(node, given):
    """Whether it is a folder just as the command line named it, and not one inside it."""
    match node:
        case ast.Attribute(value=ast.Name(id="args" | "options" | "o")) | ast.Attribute(attr="argv"): return True
        case ast.Attribute(value=held, attr=name): return name in WRAPPERS and from_line(held, given)
        case ast.Call(func=ast.Name(id="str" | "Path" | "map") | ast.Attribute(attr="Path" | "abspath"), args=words): return any(from_line(one, given) for one in words)
        case ast.Call(func=ast.Attribute() as held): return from_line(held, given)
        case ast.Name(id=name): return name in given
        case ast.Subscript(value=held) | ast.Starred(value=held) | ast.GeneratorExp(elt=_, generators=[ast.comprehension(iter=held), *_]): return from_line(held, given)
    return False


def own_nodes(scope):
    """What stands in a file or a function, without the functions in it."""
    waiting = list(ast.iter_child_nodes(scope))
    while waiting:
        node = waiting.pop()
        yield node
        if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
            waiting += ast.iter_child_nodes(node)


def named_so(nodes, given):
    """The names that such a folder has among these."""
    given = set(given)
    for _ in range(3):
        for node in nodes:
            for target in node.targets if isinstance(node, ast.Assign) else ():
                pairs = [(target, node.value)]
                if isinstance(target, ast.Tuple):
                    values = node.value.elts if isinstance(node.value, ast.Tuple) else [node.value]
                    one_each = len(values) == len(target.elts) and not any(isinstance(one, ast.Starred) for one in values)
                    pairs = list(zip(target.elts, values)) if one_each else [(name, value) for name in target.elts for value in values]
                given |= {name.id for name, value in pairs if isinstance(name, ast.Name) and from_line(value, given)}
    return given


def deletes_what_it_was_given(text):
    """The lines that delete a folder from the command line with all that is in it."""
    tree = ast.parse(text)
    everywhere, found = named_so(list(own_nodes(tree)), ()), set()
    for scope in [tree, *(one for one in ast.walk(tree) if isinstance(one, (ast.FunctionDef, ast.AsyncFunctionDef)))]:
        nodes = list(own_nodes(scope))
        given = named_so(nodes, everywhere)
        found |= {one.lineno for one in nodes if isinstance(one, ast.Call) and isinstance(one.func, ast.Attribute) and one.func.attr == "rmtree" and one.args and from_line(one.args[0], given)}
    return sorted(found)


class OwnFolder(unittest.TestCase):
    def setUp(self):
        room = tempfile.TemporaryDirectory()
        self.addCleanup(room.cleanup)
        self.room = Path(room.name).resolve()

    def point(self, link, folder):
        if os.name == "nt":
            subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(folder)], check=True, capture_output=True)
        else:
            link.symlink_to(folder, target_is_directory=True)

    def refused(self, folder, script="one.py"):
        with self.assertRaises(SystemExit) as told:
            emptied(folder, script)
        self.assertIn("Nothing was deleted", str(told.exception))

    def test_makes_a_new_one_and_empties_its_own(self):
        out = self.room / "a" / "out"
        emptied(out, "x/one.py")
        (out / "in").mkdir()
        (out / "in" / "file").write_text("1")
        (out / "file").write_text("1")
        for one in (out / "file", out / "in" / "file"):
            one.chmod(0o444)
        self.assertEqual([one.name for one in emptied(out, "one.py").iterdir()], [MARK])

    def test_refuses_what_it_did_not_make(self):
        kept = self.room / "recordings"
        kept.mkdir()
        (kept / "a.battleplan").write_text("years")
        self.refused(kept)
        self.refused(kept / "a.battleplan")
        self.assertEqual([one.name for one in kept.iterdir()], ["a.battleplan"])

    def test_refuses_what_another_script_made(self):
        out = emptied(self.room / "out", "one.py")
        (out / "file").write_text("1")
        self.refused(out, "two.py")
        self.assertTrue((out / "file").is_file())

    def test_leaves_a_mark_alone_that_is_not_its_own(self):
        out = self.room / "out"
        out.mkdir()
        (out / MARK).write_text("somebody's")
        self.refused(out)
        self.assertEqual((out / MARK).read_text(), "somebody's")

    def test_follows_no_link(self):
        kept, out = self.room / "recordings", emptied(self.room / "out", "one.py")
        kept.mkdir()
        (kept / "a.battleplan").write_text("years")
        for link in (self.room / "link", out / "link"):
            self.point(link, kept)
        self.refused(self.room / "link")
        other = emptied(self.room / "other", "one.py")
        (other / "file").write_text("1")
        self.point(self.room / "to-other", other)
        self.refused(self.room / "to-other")
        self.assertTrue((other / "file").is_file())
        emptied(out, "one.py")
        self.assertFalse((out / "link").exists())
        self.assertEqual((kept / "a.battleplan").read_text(), "years")

    def test_no_script_deletes_the_folder_it_is_given(self):
        self.assertEqual(deletes_what_it_was_given("a, out = (Path(one).resolve() for one in sys.argv[1:3])\nshutil.rmtree(out)\nshutil.rmtree(out / 'x')"), [2])
        named = subprocess.run(["git", "ls-files", "*.py"], cwd=TREE, capture_output=True, text=True, check=True).stdout.split("\n")
        texts = {name: (TREE / name).read_text(encoding="utf-8") for name in named if name and (TREE / name).is_file()}
        found = [f"{name}:{line}" for name, text in texts.items() if "rmtree" in text for line in deletes_what_it_was_given(text)]
        self.assertEqual(found, [], "use tools/blood/own_folder.py")
        asked = [(name, ast.unparse(one.args[0])) for name, text in texts.items() if "own_folder.emptied(" in text and name != "tools/blood/own_folder_test.py"
                 for one in ast.walk(ast.parse(text)) if isinstance(one, ast.Call) and ast.unparse(one.func) == "own_folder.emptied"]
        self.assertGreater(len(asked), 10)
        self.assertEqual([one for one in asked if not one[1].startswith("sys.argv[") and " / " not in one[1]], [], "give it the folder as the command line has it")


if __name__ == "__main__":
    unittest.main()
