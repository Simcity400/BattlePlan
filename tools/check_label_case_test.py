"""Tests for tools/check-label-case.py: python tools/check_label_case_test.py"""

import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("check_label_case", Path(__file__).with_name("check-label-case.py"))
lc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lc)


class Labels(unittest.TestCase):
    def refused(self, text, package="views", **more):
        """The labels refused in a workspace of one file, and of `more` files by package."""
        with tempfile.TemporaryDirectory() as folder, patch.dict(lc.check_support.os.environ, {lc.check_support.CACHE_ENV: "off"}):
            root = Path(folder)
            for name, held in {package: text, **more}.items():
                path = root / "pkg" / name / "file.blood"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(held, encoding="utf-8")
            (root / "workspace.blood").write_text("Workspace { members: [] }\n", encoding="utf-8")
            return [line.split(": ", 1)[1].split("'")[1] for line in lc.scan(root)]

    def test_a_label_in_sentence_case_is_refused_where_labels_stand(self):
        for text in ("fn f() { Offer { label: \"Number of ships\" } }", "fn f() { Sheet { title: .Some(if x { \"Number of ships\" } else { \"Ships\" }) } }",
                     "fn f() { toggle_offer(KEY, \"Number of ships\", true) }", "fn f() { Notice.failed(\"Number of ships\") }",
                     "const NAME: str = \"Number of ships\"\nfn f() { Offer { key: \"a\", label: NAME } }", "fn f() { Row { label: names.first() ?? \"Number of ships\" } }",
                     "fn f() { Row { label: match x { \"a key\" => \"Number of ships\", _ => \"Ships\" } } }"):
            with self.subTest(text=text):
                self.assertEqual(self.refused(text), ["Number of ships"])
        self.assertEqual(self.refused("fn f() { Offer { label: NAME } }", ui='pub const NAME: str = "Number of ships"\n'), ["Number of ships"], "a constant of one other file")

    def test_what_is_no_label_is_not_read(self):
        for text in ("fn f() { Offer { label: \"Number Of Ships\" } }", "fn f() { Reason { why: \"No ships are recorded\" } }", "fn f() { Row { label: words.of(\"ship count\") } }",
                     "fn f() { IconButton { label: \"Close the list\" } }", "fn f() { Row { label: if kind == \"a kind\" { \"Ships\" } else { \"Km/h\" } } }",
                     "fn f() { Offer { unit: \"km/h\" } }", "fn f() { Row { label: \"Couldn\\u{2019}t Start Hearts of Iron IV\" } }", "fn f() { Row { label: \"${count of(x)} Ships\" } }",
                     "// Offer { label: \"Number of ships\" }\nfn toggle_offer(a: str, b: str) {}", "fn f() { Offer { name: \"ship-count\" } }",
                     "test \"a list\" { let a = Offer { label: \"a made up one\" } }", "fn f() { Offer { label: SHIPS[at].1 } }\nconst SHIPS: str = \"ship names\""):
            with self.subTest(text=text):
                self.assertEqual(self.refused(text), [])
        self.assertEqual(self.refused("fn f() { TextureAsk { label: \"snow and mud\" } }", package="map"), [], "a name for the graphics card")

    def test_a_column_of_facts_has_its_key_or_a_label(self):
        self.assertEqual(self.refused('fn f() { [Column { key: "ships", label: "ships" }, Column { key: "size", label: "Fleet size", unit: .Some("Ships") }, Descriptor { title: "Ships by country" }] }',
                                      package="facts"), ["Fleet size"])

    def test_the_repository_has_no_other_label(self):
        self.assertEqual(lc.scan(lc.ROOT), [])


if __name__ == "__main__":
    unittest.main()
