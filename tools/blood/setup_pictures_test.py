from pathlib import Path
import re
import struct
import sys
import tempfile
import unittest
import zlib

sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
import setup_pictures as pictures

SCRIPTS = pictures.ROOT / "packaging" / "windows"


class Names(unittest.TestCase):
    def test_setup_knows_every_page_and_message_that_can_be_asked_for(self):
        include = (SCRIPTS / "setup_pictures.nsh").read_text(encoding="utf-8")
        script = (SCRIPTS / "BattlePlan.nsi").read_text(encoding="utf-8")
        self.assertEqual(tuple(re.findall(r'!insertmacro BP_PICTURE_MESSAGE "([\w-]+)"', include)), pictures.MESSAGES)
        for name in pictures.PAGES:
            self.assertIn(f'"{pictures.HEADS[name]}"', script)
            # The finished page is what comes when a name is none of the others.
            self.assertTrue(name == "ready" or f'$BpPicture == "{name}"' in include or f'$BpPicture != "{name}"' in include, name)

    def test_an_unknown_page_is_refused_before_anything_starts(self):
        with tempfile.TemporaryDirectory() as folder, self.assertRaisesRegex(pictures.Refused, "licence is none of shortcuts"):
            pictures.take("setup.exe", Path(folder) / "out", names=("licence",))


class Pictures(unittest.TestCase):
    def test_a_picture_holds_the_pixels_that_windows_gave(self):
        blue_and_green, red_and_white = bytes([255, 0, 0, 0, 0, 255, 0, 0]), bytes([0, 0, 255, 0, 255, 255, 255, 0])
        file = pictures.png(2, 2, blue_and_green + red_and_white)
        self.assertEqual(file[:8], b"\x89PNG\r\n\x1a\n")
        at, chunks = 8, {}
        while at < len(file):
            length, name = struct.unpack_from(">I4s", file, at)
            data = file[at + 8:at + 8 + length]
            self.assertEqual(struct.unpack_from(">I", file, at + 8 + length)[0], zlib.crc32(name + data))
            chunks[name] = data
            at += 12 + length
        self.assertEqual(struct.unpack(">IIBBBBB", chunks[b"IHDR"]), (2, 2, 8, 2, 0, 0, 0))
        self.assertEqual(zlib.decompress(chunks[b"IDAT"]), b"\0" + bytes([0, 0, 255, 0, 255, 0]) + b"\0" + bytes([255, 0, 0, 255, 255, 255]))


if __name__ == "__main__":
    unittest.main()
