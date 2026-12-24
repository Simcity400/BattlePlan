"""What small.py takes out of a recorded run, on made-up ones: python tools/test-python.py blood/apps/parity/E4/small_test.py"""
from pathlib import Path
import struct
import tempfile
import unittest

import zstandard

import small

WORD, STATE = 0x5_0000, 0x7_0000
HOOK = 3


def changed(before, now):
    return (before ^ now).to_bytes(8, "little")


def trace(mark, steps):
    """A trace of these steps: kind, reads as changes, reads that the game refused."""
    raw = bytearray()
    for number, (kind, spans, refused) in enumerate(steps):
        body = struct.pack("<Q", STATE) if kind == small.GATE_CLOSED else b""
        raw += struct.pack("<QIIIiIIII", number, kind, 1, 7, 100, len(body), len(spans), len(refused), sum(len(data) for _, data in spans)) + body
        end = 0
        for address, data in spans:
            raw += struct.pack("<Q", address - end)
            end = address + len(data)
        raw += b"".join(struct.pack("<I", len(data)) for _, data in spans)
        raw += b"".join(struct.pack("<Q", address) for address, _ in refused) + b"".join(struct.pack("<I", count) for _, count in refused)
        raw += b"".join(data for _, data in spans)
    packed = zstandard.ZstdCompressor().compress(bytes(raw))
    return mark + struct.pack("<QII", 0, len(raw), len(packed)) + packed + bytes(8)


class LastCapture(unittest.TestCase):
    def word(self, mark, steps, last=()):
        """What the 26th capture knows of WORD, whose reads in that capture are `last`."""
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "made.trace"
            path.write_bytes(trace(mark, [*steps, *[(small.GATE_CLOSED, [], [])] * 25, (small.GATE_CLOSED, [*last], [])]))
            return small.last_capture(path)[0].get(WORD, 8)

    def test_a_late_read_holds_at_its_own_place_alone(self):
        steps = [(small.LOOSE, [(WORD, changed(0, 5))], []), (HOOK, [], []), (small.LATE, [(WORD, changed(5, 7))], [])]
        self.assertEqual(self.word(b"BPTRACK2", steps, [(WORD, changed(5, 7))]), changed(0, 7))
        self.assertEqual(self.word(b"BPTRACK2", steps), changed(0, 5))

    def test_what_it_does_not_know_is_refused(self):
        steps = [(small.LOOSE, [(WORD, changed(0, 5))], [])]
        self.assertEqual(self.word(b"BPTRACK1", steps), changed(0, 5))
        for mark, more in ((b"NOTATRAC", []), (b"BPTRACK3", []), (b"BPTRACK1", [(small.LATE, [], [])]), (b"BPTRACK2", [(104, [], [])])):
            with self.assertRaises(SystemExit):
                self.word(mark, [*steps, *more])

    def test_a_refused_read_is_not_known_until_it_is_read_again(self):
        steps = [(small.LOOSE, [(WORD, changed(0, 5))], []), (small.LOOSE, [], [(WORD, 8)])]
        self.assertIsNone(self.word(b"BPTRACK2", steps))
        self.assertEqual(self.word(b"BPTRACK2", steps, [(WORD, changed(5, 7))]), changed(0, 7))

    def test_a_trace_with_fewer_captures_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "made.trace"
            path.write_bytes(trace(b"BPTRACK2", [(small.GATE_CLOSED, [], [])] * 25))
            with self.assertRaises(SystemExit):
                small.last_capture(path)


class Taking(unittest.TestCase):
    def test_what_the_world_has_changed_stays(self):
        world = object.__new__(small.World)
        world.recorded, world.memory = small.Memory(), small.Memory()
        world.recorded.put(WORD, bytes(range(1, 65)))
        world.memory.put(WORD + 8, changed(0, 5))
        world.take(WORD, 0x100, 1)
        self.assertEqual(world.memory.get(WORD, 64), bytes([*range(1, 9), 5, *bytes(7), *range(17, 65)]))


if __name__ == "__main__":
    unittest.main()
