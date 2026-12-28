"""What is code in Blood's source: python tools/blood/source_test.py"""
from pathlib import Path
import sys
import unittest

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]

from check_support import workspace
import source


def words(text):
    return [value for _, value, _ in source.lex(text)]


class Source(unittest.TestCase):
    def test_what_is_left_is_code_and_nothing_moves(self):
        for text, code in (
            ('let a = "Red ${side.name}" // why "x"\n', 'let a = "    ${side.name}"           \n'),
            ('/// A doc: "x"\nlet b = b"a\\"b"\n', "              \nlet b = b\"    \"\n"),
            ("let c = '\"' + '\\'' + '\\u{2014}'\n", "let c = ' ' + '  ' + '        '\n"),
            ('let d = "$name of $$5 ${f("in ${g()} $h", \'}\')}"; e()', 'let d = "$name        ${f("   ${g()} $h", \' \')}"; e()'),
            ('let e = r#"a " ${no}"#; f(r"\\")', 'let e = r#"         "#; f(r" ")'),
            ('let f = """\n    One "two" ${x}\n    """\ng()', 'let f = """\n              ${x}\n    """\ng()'),
            ("let r = std.r#test.x(Row { a: 'a', b: 1 })", "let r = std.r#test.x(Row { a: ' ', b: 1 })"),
        ):
            with self.subTest(text=text):
                masked = source.mask(text)
                self.assertEqual((len(masked), masked.count("\n")), (len(text), text.count("\n")))
                self.assertEqual(masked, code)

    def test_a_text_that_never_ends_takes_the_rest(self):
        for text in ('a("b ${c', 'a("b', "a(r#\"b\"", 'a(b"c', 'a("${f("x'):
            with self.subTest(text=text):
                self.assertEqual(len(source.mask(text)), len(text))
                self.assertEqual(words(text)[:2], ["a", "("])

    def test_tokens(self):
        self.assertEqual(words('.title("At ${hour(1, "x")} by $who", b"raw") => 1_000.5f32'),
                         [".", "title", "(", "At ${} by ${}", "${", "hour", "(", "1", ",", "x", ")", "}", "${", "who", "}", ",", "raw", ")", "=>", "1_000.5f32"])
        self.assertEqual([(token.kind, token.at) for token in source.lex("a '\"' /// d\n 0x1F // e\n->", docs=True)],
                         [("word", 0), ("character", 2), ("doc", 6), ("number", 13), ("sign", 23)])
        self.assertEqual(words("std.r#test.x pair.0.1"), ["std", ".", "test", ".", "x", "pair", ".", "0.1"])
        tokens = source.lex('f(a, "x ${g(b, c)}", Row { d, e })')
        self.assertEqual(source.closing(tokens, 1), len(tokens) - 1)
        self.assertEqual([tokens[first].value for first, _ in source.items(tokens, 2, len(tokens) - 1)], ["a", "x ${}", "Row"])

    def test_the_fields_of_struct_literals(self):
        tokens = source.lex('f(widget.bars.Row { name: "a, b: c", inner: Of { deep: 1 }, ..base }, match x { a => b }, Row { n, m: .Some(2) })')
        self.assertEqual([(kind, field, [token.value for token in tokens[start:end] if token.value != ","]) for kind, field, start, end in source.struct_fields(tokens)],
                         [("Row", "name", ["a, b: c"]), ("Row", "inner", ["Of", "{", "deep", ":", "1", "}"]), ("Of", "deep", ["1"]), ("Row", "m", [".", "Some", "(", "2", ")"])])

    def test_which_code_is_a_test(self):
        self.assertEqual([source.is_test(path) for path in ("pkg/a/a_tests.blood", "pkg/a/tests.blood", "pkg/a/a_spec.blood", "pkg/a/latests.blood", "pkg/tests/a.blood")],
                         [True, True, True, False, False])
        text = 'pub fn test() {}\ntest "a { b" (seed: u64) {\n    let x = "}"\n    if y { z() }\n}\npub fn after() {}\n'
        (start, end), = source.test_spans(text)
        self.assertEqual((text[start:start + 8], text[end:]), ('test "a ', "\npub fn after() {}\n"))
        self.assertEqual(source.test_spans('let a = "\ntest \\"b\\" {"\n'), [])

    def test_our_own_source_is_read_to_its_end(self):
        tree = workspace(Path(__file__).resolve().parents[2])
        for path in (tree / "pkg" / "agent" / "mcp" / "tools.blood", tree / "pkg" / "sys" / "errors" / "errors.blood"):
            if path.is_file():
                text = path.read_text(encoding="utf-8")
                code = source.mask(text)
                self.assertEqual((len(code), code.count("{"), code.rstrip()[-1]), (len(text), code.count("}"), "}"), path.name)


if __name__ == "__main__":
    unittest.main()
