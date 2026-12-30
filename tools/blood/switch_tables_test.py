"""Wide-looking bytes from switch offsets must never excuse another instruction."""
import struct
import unittest

import microsoft_copy
import switch_tables


class SwitchTables(unittest.TestCase):
    def test_a_runtime_suffix_is_still_an_instruction(self):
        suffix = bytes.fromhex("c5f877 c3")
        self.assertFalse(microsoft_copy.matches(0, suffix, {}, {}))

    def test_only_the_offsets_selected_by_a_bounded_dispatch_are_data(self):
        offsets = bytes.fromhex("c505 d305 e105 ef05")
        dispatch = bytes.fromhex("81f8 03000000 7718 488d0d") + struct.pack("<i", 1600 - 15) + bytes.fromhex("0fb70441 4829c1 ffe1")
        body = dispatch.ljust(1600, b"\x90") + offsets
        self.assertEqual(switch_tables.tables(0, body), [(1600, 1608)])
        for broken in (body[:-1], body.replace(b"\x77", b"\x76"), body.replace(b"\x48\x29", b"\x48\x01"),
                       body[:-2] + b"\0\0", body[:-2] + b"\xff\xff", body.replace(b"\x03", b"\x04")):
            self.assertEqual(switch_tables.tables(0, broken), [])

    def test_a_later_switch_cannot_default_into_an_earlier_table(self):
        def dispatch(start, table, default):
            head = bytes.fromhex("81f8 01000000 77")
            return head + struct.pack("<b", default - start - 8) + bytes.fromhex("488d0d") + struct.pack("<i", table - start - 15) + bytes.fromhex("0fb70441 4829c1 ffe1")

        first = dispatch(0, 64, 48)
        for default in (48, 64):
            body = (first + dispatch(24, 68, default)).ljust(64, b"\x90") + struct.pack("<HHHH", 16, 12, 20, 16)
            self.assertEqual(switch_tables.tables(0, body), [(64, 68), (68, 72)] if default == 48 else [])

    def test_a_signed_table_cannot_jump_into_itself_or_the_previous_function(self):
        dispatch = bytes.fromhex("81f8 01000000 0f87 14000000 488d0d") + struct.pack("<i", 40 - 19) + bytes.fromhex("48630481 4801c8 ffe0")
        code = dispatch.ljust(40, b"\x90")
        self.assertEqual(switch_tables.tables(100, code + struct.pack("<ii", -40, -8)), [(140, 148)])
        for offset in (-41, 0, 4):
            self.assertEqual(switch_tables.tables(100, code + struct.pack("<ii", offset, -8)), [])


if __name__ == "__main__":
    unittest.main()
