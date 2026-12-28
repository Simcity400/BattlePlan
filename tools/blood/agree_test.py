"""What an allowed difference covers, and what it does not (python tools/blood/agree_test.py)."""
import json
import tempfile
import unittest
from pathlib import Path

import agree


class Agree(unittest.TestCase):
    def folders(self, ours, theirs, allowed=()):
        with tempfile.TemporaryDirectory() as folder:
            for side, files in (("ours", ours), ("theirs", theirs)):
                for name, held in files.items():
                    path = Path(folder) / side / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(held)
                (Path(folder) / side).mkdir(exist_ok=True)
            return agree.folders(Path(folder) / "ours", Path(folder) / "theirs", allowed)

    def test_an_allowed_line_is_left_out_whole_and_counted(self):
        allowed = agree.rules([{"line": r"made by \w+"}])
        self.assertEqual(self.folders({"a.txt": b"1\nmade by us\n"}, {"a.txt": b"1\nmade by them\n"}, allowed).differ, 0)
        self.assertEqual(allowed[0].used, 2)
        self.assertEqual(self.folders({"a.txt": b"1\nnot made by us\n"}, {"a.txt": b"1\nmade by them\n"}, agree.rules([{"line": r"made by \w+"}])).differ, 1)

    def left(self, ours, theirs, *entries):
        """What differs in two replies, and what each allowed entry has covered."""
        rules = agree.rules(entries)
        return self.folders({"reply.json": ours}, {"reply.json": theirs}, rules).differ, [rule.used for rule in rules]

    def test_an_allowed_value_of_a_reply_in_one_line_covers_no_other(self):
        theirs = b'{"ok":true,"result":{"from":7,"rows":[[1,"a, b"],[2,"c"]],"gaps":2,"keys":[]}}\n'
        ours = theirs.replace(b'"gaps":2', b'"gaps":3')
        for entry in ({"at": "result.gaps"}, {"at": "result.gaps", "line": "[23]"}):
            self.assertEqual(self.left(ours, theirs, entry), (0, [2]))
            for old, new in ((b'"from":7', b'"from":null'), (b'"c"', b'"d"'), (b"true", b"false"), (b"[2,", b"[3,"), (b"]]", b"],[]]"), (b"[]}", b"null}"), (b'"a, b"', b'"a,b"'),
                             (b'"gaps":3', b'"gapz":3'), (b'"gaps":3', b'"gaps": 3'), (b'"gaps":3,', b""), (b'"gaps":3', b'"gaps":[3]')):
                self.assertIn(old, ours)
                self.assertTrue(self.left(ours.replace(old, new), theirs, entry)[0], new)
        self.assertEqual(self.left(ours, theirs, {"at": "result.gaps", "line": "[24]"}), (1, [1]))
        self.assertEqual(self.left(ours, theirs, {"at": "result"}, {"at": "result.rows"}, {"line": ".*"}), (1, [0, 0, 0]))
        self.assertIn("result.rows[1][0]:", self.folders({"reply.json": theirs.replace(b"[2,", b"[9,")}, {"reply.json": theirs}).first)

    def test_an_allowed_value_is_named_in_every_row_or_in_one(self):
        theirs = b'{"rows":[{"hour":1,"n":5},{"hour":2,"n":5}]}'
        ours = theirs.replace(b'"n":5', b'"n":6')
        self.assertEqual(self.left(ours, theirs, {"at": "rows[].n"}), (0, [4]))
        self.assertEqual(self.left(ours, theirs, {"at": "rows[1].n"}), (1, [2]))
        self.assertEqual(self.left(ours, theirs, {"at": "rows[].n", "file": "reply.*"}, {"at": "rows[].n", "file": "a.json"}), (0, [4, 0]))

    def test_a_row_that_one_side_alone_has_goes_with_its_comma_and_nothing_else(self):
        rows = [{"hour": at, "of": [at, {"kind": "war"}]} for at in range(3)]
        for way in ({"indent": 1}, {"separators": (",", ":")}):
            whole = json.dumps({"rows": rows, "n": 3}, **way).encode()
            for at in range(3):
                fewer = json.dumps({"rows": rows[:at] + rows[at + 1:], "n": 3}, **way).encode()
                self.assertEqual(self.left(whole, fewer, {"at": f"rows[{at}]", "side": "ours"}), (0, [9]))
                self.assertEqual(self.left(fewer, whole, {"at": f"rows[{at}]", "side": "theirs"}), (0, [9]))
                self.assertTrue(self.left(whole.replace(b"war", b"wax"), fewer, {"at": f"rows[{at}]", "side": "ours"})[0])
                self.assertTrue(self.left(whole, fewer, {"at": f"rows[{at}]", "side": "theirs"})[0])
        named = {"at": "rows[]", "side": "ours", "line": '.*"hour":1,.*'}
        self.assertEqual(self.left(b'{"rows":[{"hour":0},{"hour":1,"n":2}]}', b'{"rows":[{"hour":0}]}', named), (0, [4]))

    def test_an_allowed_row_of_a_table_in_a_reply_covers_no_other(self):
        theirs = b'{"csv":"hour,value\\n1,C:\\\\new\\n2,\\"x\\"\\n","unmatchedKeys":[]}'
        self.assertEqual(self.left(theirs.replace(b"new", b"old"), theirs, {"at": "csv[1]"}), (0, [2]))
        self.assertEqual(self.left(theirs.replace(b"2,", b"3,"), theirs, {"at": "csv[1]"}), (1, [2]))
        self.assertEqual(self.left(theirs.replace(b"new", b"old"), theirs, {"at": "csv"}), (1, [0]))
        for row, at in ((b"hour,value\\n", 0), (b"1,C:\\\\new\\n", 1), (b'2,\\"x\\"\\n', 2)):
            self.assertIn(row, theirs)
            self.assertEqual(self.left(theirs, theirs.replace(row, b""), {"at": f"csv[{at}]", "side": "ours"}), (0, [1]))

    def test_json_taken_apart_is_the_same_bytes_and_every_value_knows_its_place(self):
        value = {"a": [], "b": {}, "c": [{"d": "x\ny\\n\"z", "e": [1, [2.5, None]]}], "f": "[{,}]"}
        texts = [json.dumps(value, **way).encode() + end for way in ({}, {"indent": 2}, {"separators": (",", ":")}) for end in (b"", b"\n", b"\r\n", b"\n\n")]
        for text in texts:
            self.assertEqual({piece.place: piece.text[piece.start:piece.end] for piece in agree.values(text) if piece.kind in ("value", "row")},
                             {"a": b"[]", "b": b"{}", "c[0].d[0]": b"x", "c[0].d[1]": b'y\\\\n\\"z', "c[0].e[0]": b"1", "c[0].e[1][0]": b"2.5", "c[0].e[1][1]": b"null", "f": b'"[{,}]"'})
        texts += [b'{"cut":"in the mid', b"]]}}[[,,", b'\n\n{\n"a"\n}', b"\xff\x00{\r}", b'{"a":1}\n{"a":2}\n', b'{"a":1 2,"b"}', b"", b"{}", b"7"]
        for text in texts:
            pieces = [piece.text for piece in agree.values(text)]
            self.assertEqual((b"".join(pieces), b"" in pieces), (text, False))
        for at, one in enumerate(texts):
            for other in texts[at + 1:]:
                self.assertTrue(self.folders({"a.json": one}, {"a.json": other}).differ, (one, other))


if __name__ == "__main__":
    unittest.main()
