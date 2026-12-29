"""One wrong value in each kind of file is found, named and counted (python tools/blood/alike_test.py)."""
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

import numpy

import alike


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


class Alike(unittest.TestCase):
    def folders(self, ours, theirs):
        with tempfile.TemporaryDirectory() as folder:
            for side, files in (("ours", ours), ("theirs", theirs)):
                for name, held in files.items():
                    path = Path(folder) / side / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(held)
                (Path(folder) / side).mkdir(exist_ok=True)
            return alike.folders(Path(folder) / "ours", Path(folder) / "theirs")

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
        self.assertEqual(self.folders({"a.txt": b"1\n2\n", "c.txt": b"1\n"}, {"a.txt": b"3\n4\n", "b.bin": b"", "c.txt": b"1\n"}).parts, {"a.txt": 2, "b.bin": "only theirs"})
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
        self.assertTrue((alike.pixels(plain) == texels).all())
        for filters in ([1], [2], [3], [4], [0, 1, 2, 3, 4]):
            self.assertEqual(self.folders({"a.png": png(texels, filters)}, {"a.png": plain}).differ, 0, filters)
            for channels in (1, 3, 4):
                held = png(texels[:, :, :channels], filters)
                for library in {alike.Image, None}:
                    self.assertTrue((alike.pixels(held, library) == texels[:, :, :channels]).all(), (filters, channels, library))

    def test_one_step_in_one_channel_of_one_pixel_is_found(self):
        texels = numpy.random.default_rng(2).integers(0, 255, (40, 30, 4), numpy.uint8)
        wrong = texels.copy()
        wrong[31, 12, 2] += 1
        found = self.folders({"a.png": png(wrong, [4])}, {"a.png": png(texels, [1])})
        self.assertEqual((found.differ, found.compared["pixels"]), (1, 1200))
        self.assertIn("12,31:", found.first)
        self.assertEqual(found.parts, {"a.png": found.differ})
        smaller = self.folders({"a.png": png(texels[:, 1:], [0])}, {"a.png": png(texels, [0])})
        self.assertTrue(smaller.differ)
        self.assertIn(f"theirs {texels.shape[1]}x{texels.shape[0]}", smaller.parts["a.png"])

    def test_masking_takes_out_only_what_stands_at_the_named_place(self):
        value = {"build": "x", "result": [{"path": "C:/run/a", "ref": 1, "game": {"build": "1.20.2", "ref": 2}}]}
        self.assertEqual(alike.masked(value, {"build", "result[].ref"}, [("C:/run", "(run)")]),
                         {"build": "(masked)", "result": [{"path": "(run)/a", "ref": "(masked)", "game": {"build": "1.20.2", "ref": 2}}]})

    def test_two_pictures_in_turns_are_one_only_if_next_to_nothing_swings(self):
        one = numpy.full((40, 30, 3), 100, numpy.uint8)
        other = one.copy()
        other[7, 9, 0] = 101
        there, back = (alike.settled(alike.png_of(first), alike.png_of(second), 4) for first, second in ((one, other), (other, one)))
        self.assertEqual((there, bool((alike.pixels(there) == other).all())), (back, True))
        other[7, 9, 0] = 102
        self.assertIsNone(alike.settled(alike.png_of(one), alike.png_of(other), 4))
        self.assertIsNone(alike.settled(alike.png_of(one), alike.png_of(one + 1), 4))

    def test_ours_may_show_either_of_their_two_versions_and_nothing_else(self):
        one = numpy.full((40, 30, 3), 100, numpy.uint8)
        other = one.copy()
        other[7, 9] = 150
        kept = {"a.png": alike.png_of(one), "a.png.or1": alike.png_of(other)}
        self.assertEqual([self.folders({"a.png": alike.png_of(ours)}, kept).differ for ours in (one, other)], [0, 0])
        for at, value in (((7, 9), 125), ((8, 9), 150)):
            ours = one.copy()
            ours[at] = value
            self.assertEqual(self.folders({"a.png": alike.png_of(ours)}, kept).differ, 1)

    def kept(self, shown, chance=None):
        """The versions that stay beside a grey picture when a second run shows these."""
        one = numpy.full((100, 100, 3), 100, numpy.uint8)
        with tempfile.TemporaryDirectory() as folder:
            kept, again = Path(folder) / "kept", Path(folder) / "again"
            for place in (kept, again):
                place.mkdir()
            for name, texels in shown.items():
                (kept / name).write_bytes(alike.png_of(one))
                (again / name).write_bytes(alike.png_of(texels))
            wrote = alike.keep_versions(kept, again, 1, chance)
            self.assertEqual(alike.unexplained(kept, chance), [])
            return sorted(path.name for path in wrote), alike.folders(again, kept).differ, alike.unexplained(kept)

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
