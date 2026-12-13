"""Tests for tools/check-design-tokens.py: python tools/check_design_tokens_test.py"""

import importlib.util
import os
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_design_tokens", os.path.join(ROOT, "tools", "check-design-tokens.py"))
dt = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(dt)

STYLES = {
    "use": "a note, not a family",
    "frame": {"rowHeight": 28, "heldOpacity": 0.4, "titleInk": {"role": "text-primary", "on": ["panel", "frame+chipBand"], "opacity": "heldOpacity"}, "chipBand": "fill-control", "oldGap": 6},
    "chrome": {"navItemRadius": 13, "sidebarFooterHeight": 40},
}
SOURCE = "let h = st.row_height; let ink = st.title_ink; let r = c.nav_item_radius;"


class DesignTokens(unittest.TestCase):
    def test_a_key_no_source_names_fails_and_one_a_binding_names_passes(self):
        self.assertEqual(dt.unread(STYLES, [SOURCE]), ["chrome.sidebarFooterHeight", "frame.oldGap"])

    def test_a_field_is_the_keys_snake_case(self):
        self.assertEqual(dt.field("navItemRadius"), "nav_item_radius")
        self.assertEqual(dt.unread({"chrome": {"navItemRadius": 13}}, ["nav_item_radiuses"]), ["chrome.navItemRadius"])


if __name__ == "__main__":
    unittest.main()
