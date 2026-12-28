"""The repository of after the switch, made out of a small one: python tools/blood/switch_test.py"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path[:0] = [str(Path(__file__).resolve().parent)]

import switch
from tickets import Refused

GONE = "Cargo.toml the Rust app\ncrates/** the Rust app\ntools/cargo.py queues builds\n"
FILES = {
    "Cargo.toml": "[workspace]\n", "crates/replay/src/lib.rs": "fn x() {}\n", "tools/cargo.py": "pass\n", "README.md": "blood/pkg stays here\n",
    "tools/ci.toml": "today\n", "tools/keep.py": 'TREE = ROOT / "blood" / "pkg"\nSEEN = [".rs"]\nRUST = 1\nMORE = 2\nLAST = 3\n',
    "tools/x.allow": "crates/a/b.ttf a font\nblood/pkg/record/x.rows made-up rows, see blood/pkg/record\nblood/switch/new/tools/new.bin ours\nLICENSE ours\n",
    ".gitignore": "/blood/build/\nC:/blood/pkg\n",
    "blood/workspace.blood": "Workspace {}\n", "blood/pkg/record/rows.blood": "/// Written by blood/parity/R1/rows.py, not tools/blood/pkg.\n",
    "blood/pkg/record/raw.bin": b"\0blood/pkg/x", "blood/parity/R1/rows.py": 'OUT = root / "blood" / "pkg"\n', "blood/parity/R1.done": "blood/pkg passed\n",
    "blood/switch/gone.txt": GONE, "blood/switch/gone-later.txt": "parity/** the comparisons\n",
    "blood/switch/edits.toml": '[[edit]]\npath = "tools/keep.py"\nold = \'".rs"\'\nnew = \'".blood"\'\n[[edit]]\npath = "tools/keep.py"\nfrom = "RUST ="\nuntil = "LAST ="\nnew = ""\n',
    "blood/switch/new/tools/ci.toml": "of that day, blood/pkg\n", "blood/switch/new/tools/new.bin": "ours\n",
}


class Switch(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(temp.cleanup)
        self.root, self.into = Path(temp.name).resolve() / "repo", Path(temp.name).resolve() / "laid"
        self.root.mkdir()
        self.git("init", "--quiet", "--initial-branch", "main")
        self.commit(FILES)

    def git(self, *arguments):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false", *arguments],
                       cwd=self.root, check=True, capture_output=True)

    def commit(self, files):
        for path, text in files.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_bytes(text if isinstance(text, bytes) else text.encode())
        self.git("add", "--all", "--force")
        self.git("commit", "--quiet", "--allow-empty", "--message", "files")

    def laid(self):
        count = switch.lay(self.root, self.into)
        found = {path.relative_to(self.into).as_posix(): path.read_bytes() for path in self.into.rglob("*") if path.is_file()}
        self.assertEqual(count, len(found))
        return found

    def refusal(self, files, why):
        self.commit(files)
        with self.assertRaisesRegex(Refused, why):
            switch.lay(self.root, self.into)
        self.assertFalse(self.into.exists() and any(self.into.iterdir()), "a refusal leaves nothing behind")

    def test_each_file_lies_where_it_belongs_and_says_so(self):
        (self.root / "blood/pkg/uncommitted.blood").write_text("x", encoding="utf-8")
        found = self.laid()
        self.assertEqual(sorted(found), [".gitignore", "README.md", "parity/R1.done", "parity/R1/rows.py", "pkg/record/raw.bin", "pkg/record/rows.blood",
                                         "tools/blood/gone-later.txt", "tools/ci.toml", "tools/keep.py", "tools/new.bin", "tools/x.allow", "workspace.blood"])
        self.assertEqual(found["pkg/record/rows.blood"], b"/// Written by parity/R1/rows.py, not tools/blood/pkg.\n")
        self.assertEqual(found["parity/R1/rows.py"], b'OUT = root / "pkg"\n')
        self.assertEqual(found["tools/keep.py"], b'TREE = ROOT / "pkg"\nSEEN = [".blood"]\nLAST = 3\n')
        self.assertEqual(found[".gitignore"], b"/build/\nC:/blood/pkg\n", "a folder of a disk is no path of ours")
        self.assertEqual(found["tools/x.allow"], b"pkg/record/x.rows made-up rows, see pkg/record\ntools/new.bin ours\nLICENSE ours\n")
        for path, why in (("tools/ci.toml", "a file of blood/switch/new is taken as it is"), ("README.md", "nobody asked for a change there"),
                          ("parity/R1.done", "a record of what a comparison printed"), ("pkg/record/raw.bin", "no text")):
            source = next(FILES[name] for name in (f"blood/switch/new/{path}", f"blood/{path}", path) if name in FILES)
            self.assertEqual(found[path], source if isinstance(source, bytes) else source.encode(), why)

    def test_command_tables_find_their_inputs_in_the_moved_workspace(self):
        case = "e2e/panel/asks/open.json"
        self.commit({f"blood/{case}": """{"steps": ["read_json(repository + '/blood/e2e/panel/data.json')"]}\n"""})
        schema = "e2e/commands/asks/schema.json"
        self.commit({f"blood/{schema}": """{"steps": ["committed('blood/pkg/agent/schema-v3.json')"]}\n"""})
        found = self.laid()
        self.assertIn(b"repository + '/e2e/panel/data.json'", found[case])
        self.assertIn(b"committed('pkg/agent/schema-v3.json')", found[schema])

    def test_comparisons_find_the_checkout_and_protect_its_sources_after_the_move(self):
        self.commit({
            "blood/apps/parity/B1/compare.py": 'ROOT = Path(__file__).resolve().parents[4]\nif folder.is_relative_to(ROOT / "blood"): refuse()\n',
            "blood/parity/Z4/play_on.py": 'HERE = Path(__file__).resolve().parent\nTOOLS = HERE.parents[2] / "tools" / "blood"\n',
            "blood/apps/parity/D3/wrong.py": 'path = tree / "blood" / file\n',
            "blood/apps/parity/Z5/run.py": 'PACKAGE = Path(__file__).resolve().parents[3] / "pkg"\n',
        })
        found = self.laid()
        self.assertEqual(found["apps/parity/B1/compare.py"], b'ROOT = Path(__file__).resolve().parents[3]\nif folder.is_relative_to(ROOT): refuse()\n')
        self.assertIn(b'HERE.parents[1] / "tools" / "blood"', found["parity/Z4/play_on.py"])
        self.assertEqual(found["apps/parity/D3/wrong.py"], b'path = tree / file\n')
        self.assertIn(b'parents[3] / "pkg"', found["apps/parity/Z5/run.py"])

    def test_the_released_schemas_follow_their_readers(self):
        self.commit({"crates/app-agent/schema-v3.json": "commands\n", "crates/recording-format/schema-v1.json": "tables\n"})
        found = self.laid()
        self.assertEqual(found["pkg/agent/schema-v3.json"], b"commands\n")
        self.assertEqual(found["pkg/record/schema-v1.json"], b"tables\n")
        self.assertFalse(any(path.startswith("crates/") for path in found))

    def test_the_launchers_outlive_the_comparisons_and_a_new_schema_wins(self):
        self.commit({"crates/app-agent/schema-v3.json": "released\n", "blood/pkg/agent/schema-v3.json": "current\n",
                     "blood/apps/parity/X7/apart.py": "desktop\n", "blood/parity/Z4/standin/program.c": "recorder\n"})
        found = self.laid()
        self.assertEqual(found["pkg/agent/schema-v3.json"], b"current\n")
        self.assertEqual(found["tools/blood/apart.py"], found["apps/parity/X7/apart.py"])
        self.assertEqual(found["tools/blood/recorder_standin.c"], found["parity/Z4/standin/program.c"])

    def test_places(self):
        gone = switch.read_gone(GONE)
        self.assertEqual([switch.place(path, gone) for path in ("blood/pkg/a.blood", "blood/switch/new/tools/ci.toml", "crates/a/b.rs", "docs/a.md", "blood/switch/gone.txt")],
                         ["pkg/a.blood", "tools/ci.toml", None, "docs/a.md", None])

    def test_a_list_that_is_wrong_is_refused(self):
        for text, why in (("crates/**\n", "a space and why"), ("b x\na y\n", "a belongs before b"), ("a x\na y\n", "a belongs once"), ("\n", "a space and why")):
            with self.subTest(text=text), self.assertRaisesRegex(Refused, why):
                switch.read_gone(text)
        self.refusal({"blood/switch/gone.txt": GONE + "zz/* nothing\n"}, r"zz/\* covers no file")
        self.refusal({"blood/switch/gone.txt": GONE, "blood/switch/gone-later.txt": "blood/parity/** the comparisons\n"}, "gone-later.txt: blood/parity.* covers no file")

    def test_two_files_at_one_place_are_refused_unless_a_new_one_lies_there(self):
        self.refusal({"blood/tools/ci.toml": "ours too\n", "blood/README.md": "Blood\n"}, "README.md and README.md|blood/README.md and README.md|README.md and blood/README.md")
        self.commit({"blood/switch/new/README.md": "for both\n"})
        self.assertEqual(self.laid()["README.md"], b"for both\n")

    def test_an_edit_that_finds_other_words_is_refused(self):
        edit = '[[edit]]\npath = "{}"\n{}new = ""\n'
        for path, words, why in (("tools/keep.py", 'old = "gone"\n', "stands 0 times"), ("tools/keep.py", 'old = "1"\nfrom = "x"\n', "either old or from and until"),
                                 ("tools/keep.py", 'old = "= "\n', "stands 5 times"), ("tools/none.py", 'old = "a"\n', "which is no file after the switch"),
                                 ("tools/ci.toml", 'old = "of"\n', "lies in blood/switch/new"), ("tools/keep.py", 'from = "LAST"\nuntil = "RUST"\n', "stands before")):
            with self.subTest(words=words):
                self.commit({"blood/switch/edits.toml": edit.format(path, words)})
                with self.assertRaisesRegex(Refused, why):
                    switch.lay(self.root, self.into / words.encode().hex())
        self.commit({"tools/odd.txt": b"\xff a\n", "blood/switch/edits.toml": edit.format("tools/odd.txt", 'old = "a"\n')})
        with self.assertRaisesRegex(Refused, "no text in UTF-8"):
            switch.lay(self.root, self.into / "odd")

    def test_only_an_empty_folder_outside_a_checkout_is_filled(self):
        with self.assertRaisesRegex(Refused, "lies in a checkout"):
            switch.lay(self.root, self.root / "out")
        self.into.mkdir()
        (self.into / "mine.txt").write_text("x", encoding="utf-8")
        with self.assertRaisesRegex(Refused, "not empty"):
            switch.lay(self.root, self.into)

    def test_library_manifests_retire_with_their_destinations(self):
        self.commit({"blood/libs/libwebp.toml": 'into = "parity/X8/native/libwebp"\n',
                     "blood/libs/zstd.toml": 'into = "parity/zstd-adopt/native/zstd"\n',
                     "blood/libs/kept.toml": 'into = "pkg/codec/native/zstd"\n'})
        files = self.laid()
        later = switch.read_gone(files[switch.LATER].decode())
        self.assertEqual(sorted(path for path in files if path.startswith("libs/") and switch.covering(path, later)),
                         ["libs/libwebp.toml", "libs/zstd.toml"])

    def test_the_second_commit_is_named_after_the_switch(self):
        self.laid()
        for path in self.root.iterdir():
            if path.name != ".git":
                self.git("rm", "-r", "--quiet", path.name)
        for path in self.into.iterdir():
            os.rename(path, self.root / path.name)
        self.commit({})
        self.assertEqual(switch.later(self.root), ["parity/R1.done", "parity/R1/rows.py"])


if __name__ == "__main__":
    unittest.main()
