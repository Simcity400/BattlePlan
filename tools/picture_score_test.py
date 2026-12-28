import contextlib
import io
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest
from unittest import mock
import zlib

import numpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
import picture_score as tool


def png(picture, kinds=(0,), depth=8):
    """A PNG whose rows are filtered in turn by `kinds`."""
    high, wide, step = picture.shape
    rows, above = [], [0] * (wide * step)
    for at, line in enumerate(picture.reshape(high, -1).tolist()):
        how, packed = kinds[at % len(kinds)], []
        for place, byte in enumerate(line):
            left, corner = (line[place - step], above[place - step]) if place >= step else (0, 0)
            over = above[place]
            near = min((abs(left + over - corner - value), order, value) for order, value in enumerate((left, over, corner)))[2]
            packed.append(byte - (0, left, over, (left + over) // 2, near)[how] & 255)
        rows.append(bytes([how, *packed]))
        above = line

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    head = struct.pack(">IIBBBBB", wide, high, depth, 2 if step == 3 else 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(b"".join(rows))) + chunk(b"IEND", b"")


def noise(high, wide, step=3, seed=7):
    return numpy.random.default_rng(seed).integers(0, 256, (high, wide, step), numpy.uint8)


class Pictures(unittest.TestCase):
    def test_a_png_is_read_with_every_kind_of_row_and_with_or_without_alpha(self):
        for step in (3, 4):
            picture = noise(11, 9, step)
            self.assertTrue((tool.pixels(png(picture, (4, 3, 1, 2, 0))) == picture[:, :, :3]).all())

    def test_what_is_no_such_picture_is_refused_by_name(self):
        good = png(noise(4, 4))
        short = good.replace(struct.pack(">II", 4, 4), struct.pack(">II", 4, 5))
        for bad, why in ((b"GIF89a", "no PNG"), (png(noise(4, 4), depth=16), "8 bits"), (short, "not 4x5"), (good[:8], "8 bits"),
                         (png(noise(4, 4), (0,)).replace(b"IDAT", b"IDAX"), "damaged")):
            with self.assertRaisesRegex(tool.Refused, why):
                tool.pixels(bad)

    def test_a_smaller_picture_is_scaled_between_its_pixels(self):
        line = numpy.array([[[0] * 3, [100] * 3]], numpy.uint8)
        self.assertEqual(tool.scaled(line, 2)[:, :, 0].tolist(), [[0, 25, 75, 100]] * 2)
        self.assertIs(tool.scaled(line, 1.0), line)


class Score(unittest.TestCase):
    def test_equal_pictures_are_equal_and_a_shift_is_measured(self):
        picture = noise(64, 80) // 2
        same = tool.score(picture, picture)["overall"]
        self.assertEqual((same["pixels"], same["mae"], same["delta_e"]), (64 * 80, 0, 0))
        numpy.testing.assert_allclose(same["ssim_levels"], [1, 1, 1])
        brighter = picture + numpy.array([10, 0, 20], numpy.uint8)
        moved = tool.score(picture, brighter)["overall"]
        self.assertEqual((moved["mae_channels"], moved["mae"]), ([10, 0, 20], 10))
        self.assertLess(tool.score(picture, noise(64, 80, seed=8))["overall"]["ssim_levels"][0], 0.2)

    def test_delta_e_is_the_distance_in_lab(self):
        white, black, red = (numpy.full((4, 4, 3), colour, numpy.uint8) for colour in ((255, 255, 255), (0, 0, 0), (255, 0, 0)))
        numpy.testing.assert_allclose(tool.lab(white)[0, 0], [100, 0, 0], atol=0.01)
        numpy.testing.assert_allclose(tool.lab(red)[0, 0], [53.24, 80.09, 67.20], atol=0.02)
        self.assertAlmostEqual(tool.score(white, black)["overall"]["delta_e"], 100, places=2)

    def test_what_is_covered_counts_nowhere(self):
        game = numpy.zeros((64, 64, 3), numpy.uint8)
        ours = game.copy()
        ours[:16, :16] = 255
        told = tool.score(game, ours, [(0, 0, 16, 16)])
        self.assertEqual((told["excluded_pixels"], told["overall"]["mae"]), (256, 0))
        numpy.testing.assert_allclose(told["overall"]["ssim_levels"], [1, 1, 1])
        self.assertEqual(told["regions"][0]["metrics"], {"pixels": 0, "mae_channels": [None] * 3, "mae": None, "delta_e": None, "ssim_levels": [None] * 3})
        self.assertEqual(told["regions"][5]["rect"], {"x": 16, "y": 16, "width": 16, "height": 16})
        self.assertGreater(tool.score(game, ours)["regions"][0]["metrics"]["mae"], 254)

    def test_the_command_refuses_a_window_nobody_has_measured_and_writes_the_figures_of_one_that_is_known(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stderr(io.StringIO()) as said, contextlib.redirect_stdout(io.StringIO()) as shown:
            game, ours, out = (Path(folder, name) for name in ("game.png", "ours.png", "score.json"))
            game.write_bytes(png(noise(8, 8)))
            ours.write_bytes(png(noise(8, 8)))
            self.assertEqual(tool.main([str(game), str(ours), "--out", str(out)]), 2)
            self.assertIn("2560x1440 and 3440x1440", said.getvalue())
            self.assertEqual(tool.main([str(game), str(Path(folder, "none.png")), "--out", str(out)]), 2)
            self.assertFalse(out.exists())
            with mock.patch.dict(tool.GAME_UI, {(16, 16): ((0, 0, 16, 4),)}):
                game.write_bytes(png(tool.scaled(noise(8, 8), 2)))
                self.assertEqual(tool.main([str(game), str(ours), "--out", str(out)]), 0, said.getvalue())
                ours.write_bytes(png(noise(8, 9)))
                self.assertEqual(tool.main([str(game), str(ours), "--out", str(out)]), 2, "another shape")
            told = json.loads(out.read_text(encoding="utf-8"))
            self.assertEqual((told["width"], told["excluded_pixels"], told["overall"]["mae"]), (16, 64, 0))
            self.assertIn("mae=0.0000", shown.getvalue())


if __name__ == "__main__":
    unittest.main()
