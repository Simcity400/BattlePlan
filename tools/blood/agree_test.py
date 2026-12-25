"""One wrong value in each kind of answer is found, named and counted (python tools/blood/agree_test.py)."""
import json
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

import numpy

import agree


def png(texels, filters):
    """A PNG whose rows use the given filters in turn, so that every one of them is read."""
    high, wide, channels = texels.shape
    rows = b""
    above = numpy.zeros(wide * channels, numpy.int32)
    for at in range(high):
        line = texels[at].reshape(-1).astype(numpy.int32)
        left = numpy.concatenate([numpy.zeros(channels, numpy.int32), line[:-channels]])
        corner = numpy.concatenate([numpy.zeros(channels, numpy.int32), above[:-channels]])
        guess = left + above - corner
        far = numpy.abs(numpy.stack([guess - left, guess - above, guess - corner]))
        near = numpy.where((far[0] <= far[1]) & (far[0] <= far[2]), left, numpy.where(far[1] <= far[2], above, corner))
        how = filters[at % len(filters)]
        rows += bytes([how]) + ((line - [0, left, above, (left + above) // 2, near][how]) & 255).astype(numpy.uint8).tobytes()
        above = line
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    head = struct.pack(">IIBBBBB", wide, high, 8, {1: 0, 3: 2, 4: 6}[channels], 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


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

    def test_a_wrong_line_is_named_and_an_equal_text_counts_its_lines(self):
        lines = [f"run 0 column {at} digest {at * 7919:x}" for at in range(5000)]
        text = "\n".join(lines).encode()
        self.assertEqual((self.folders({"a.txt": text}, {"a.txt": text}).differ, self.folders({"a.txt": text}, {"a.txt": text}).compared["lines"]), (0, 5000))
        lines[4321] = lines[4321][:-1] + "z"
        found = self.folders({"a.txt": "\n".join(lines).encode()}, {"a.txt": text})
        self.assertEqual(found.differ, 1)
        self.assertIn("line 4322", found.first)

    def test_a_missing_last_line_and_a_missing_file_are_differences(self):
        self.assertEqual(self.folders({"a.txt": b"1\n2\n"}, {"a.txt": b"1\n2\n3\n"}).differ, 1)
        self.assertIn("only theirs has b.bin", self.folders({"a.txt": b"1\n"}, {"a.txt": b"1\n", "b.bin": b""}).first)

    def test_two_empty_answers_do_not_agree(self):
        self.assertTrue(self.folders({}, {}).differ)
        self.assertTrue(self.folders({"a.txt": b""}, {"a.txt": b""}).differ)

    def test_a_wrong_bit_is_named_by_its_place(self):
        held = bytes(range(256)) * 40
        wrong = bytearray(held)
        wrong[7777] ^= 1
        found = self.folders({"rows": bytes(wrong)}, {"rows": held})
        self.assertEqual(found.differ, 1)
        self.assertIn("byte 7777", found.first)
        self.assertEqual(self.folders({"rows": held + b"x"}, {"rows": held}).differ, 1)

    def test_every_filter_of_a_picture_reads_the_same_texels(self):
        texels = numpy.random.default_rng(1).integers(0, 256, (23, 17, 4), numpy.uint8)
        plain = png(texels, [0])
        self.assertTrue((agree.pixels(plain) == texels).all())
        for filters in ([1], [2], [3], [4], [0, 1, 2, 3, 4]):
            self.assertEqual(self.folders({"a.png": png(texels, filters)}, {"a.png": plain}).differ, 0, filters)

    def test_one_step_in_one_channel_of_one_pixel_is_found(self):
        texels = numpy.random.default_rng(2).integers(0, 255, (40, 30, 4), numpy.uint8)
        wrong = texels.copy()
        wrong[31, 12, 2] += 1
        found = self.folders({"a.png": png(wrong, [4])}, {"a.png": png(texels, [1])})
        self.assertEqual((found.differ, found.compared["pixels"]), (1, 1200))
        self.assertIn("12,31:", found.first)
        self.assertTrue(self.folders({"a.png": png(texels[:, 1:], [0])}, {"a.png": png(texels, [0])}).differ)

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

    def test_masking_takes_out_only_what_stands_at_the_named_place(self):
        value = {"build": "x", "result": [{"path": "C:/run/a", "ref": 1, "game": {"build": "1.20.2", "ref": 2}}]}
        self.assertEqual(agree.masked(value, {"build", "result[].ref"}, [("C:/run", "(run)")]),
                         {"build": "(masked)", "result": [{"path": "(run)/a", "ref": "(masked)", "game": {"build": "1.20.2", "ref": 2}}]})

    def test_two_pictures_in_turns_are_one_only_if_next_to_nothing_swings(self):
        one = numpy.full((40, 30, 3), 100, numpy.uint8)
        other = one.copy()
        other[7, 9, 0] = 101
        there, back = (agree.settled(agree.png_of(first), agree.png_of(second), 4) for first, second in ((one, other), (other, one)))
        self.assertEqual((there, bool((agree.pixels(there) == other).all())), (back, True))
        other[7, 9, 0] = 102
        self.assertIsNone(agree.settled(agree.png_of(one), agree.png_of(other), 4))
        self.assertIsNone(agree.settled(agree.png_of(one), agree.png_of(one + 1), 4))

    def test_ours_may_show_either_of_their_two_versions_and_nothing_else(self):
        one = numpy.full((40, 30, 3), 100, numpy.uint8)
        other = one.copy()
        other[7, 9] = 150
        kept = {"a.png": agree.png_of(one), "a.png.or1": agree.png_of(other)}
        self.assertEqual([self.folders({"a.png": agree.png_of(ours)}, kept).differ for ours in (one, other)], [0, 0])
        for at, value in (((7, 9), 125), ((8, 9), 150)):
            ours = one.copy()
            ours[at] = value
            self.assertEqual(self.folders({"a.png": agree.png_of(ours)}, kept).differ, 1)

    def kept(self, shown, chance=None):
        """The versions that stay beside a grey picture when a second run shows these."""
        one = numpy.full((100, 100, 3), 100, numpy.uint8)
        with tempfile.TemporaryDirectory() as folder:
            kept, again = Path(folder) / "kept", Path(folder) / "again"
            for place in (kept, again):
                place.mkdir()
            for name, texels in shown.items():
                (kept / name).write_bytes(agree.png_of(one))
                (again / name).write_bytes(agree.png_of(texels))
            wrote = agree.keep_versions(kept, again, 1, chance)
            self.assertEqual(agree.unexplained(kept, chance), [])
            return sorted(path.name for path in wrote), agree.folders(again, kept).differ, agree.unexplained(kept)

    def test_rounding_is_a_step_or_two_in_a_few_texels_and_somebody_has_said_so(self):
        few, many, far = (numpy.full((100, 100, 3), 100, numpy.uint8) for _ in range(3))
        few[5, :9], many[5, :11], far[5, 5] = 102, 101, 103
        shown = {"same.png": numpy.full((100, 100, 3), 100, numpy.uint8), "few.png": few, "many.png": many, "far.png": far}
        self.assertEqual(self.kept(shown, {"why": "it rounds"}), (["few.png.or1"], 12, ["few.png.or1"]))
        self.assertEqual(self.kept(shown)[:2], ([], 21))
        self.assertEqual(self.kept(shown, {"*": [[0, 0, 100, 100]]})[:2], ([], 21))

    def test_a_missing_icon_is_no_chance_unless_its_place_is_named(self):
        without = numpy.full((100, 100, 3), 100, numpy.uint8)
        without[40:43, 20:23] = 0
        self.assertEqual(self.kept({"a.png": without}, {"why": "it rounds"})[:2], ([], 9))
        self.assertEqual(self.kept({"a.png": without}, {"why": "scaled", "a.png": [[20, 40, 23, 43]]})[:2], (["a.png.or1"], 0))
        self.assertEqual(self.kept({"a.png": without}, {"why": "scaled", "b.png": [[20, 40, 23, 43]], "*": [[20, 40, 23, 42]]})[:2], ([], 9))

    def test_a_text_has_the_same_bytes(self):
        self.assertEqual(self.folders({"a.txt": b"1\r\n2\n"}, {"a.txt": b"1\n2\n"}).differ, 1)
        found = self.folders({"a.txt": b"1\n2"}, {"a.txt": b"1\n2\n"})
        self.assertEqual((found.differ, found.first), (1, "a.txt: only theirs has a line end after line 2"))
        self.assertEqual(self.folders({"a.txt": b"1\n2"}, {"a.txt": b"1\n2"}).differ, 0)


if __name__ == "__main__":
    unittest.main()
