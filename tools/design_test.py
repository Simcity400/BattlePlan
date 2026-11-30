"""Tests for tools/design.py: python tools/design_test.py"""

import contextlib
import difflib
import importlib.util
import io
import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("design", os.path.join(ROOT, "tools", "design.py"))
design = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(design)


def run(root, command):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = design.main([command, "--root", str(root)])
    return code, out.getvalue()


class Design(unittest.TestCase):
    def copy(self, temp):
        root = Path(temp)
        shutil.copytree(ROOT / "design", root / "design")
        (root / design.OUTPUT).parent.mkdir(parents=True)
        shutil.copy(ROOT / design.OUTPUT, root / design.OUTPUT)
        return root

    def edit(self, root, name, change):
        path = root / "design" / name
        data = json.loads(path.read_text(encoding="utf-8"))
        change(data)
        path.write_text(json.dumps(data, indent=1), encoding="utf-8")

    def test_the_committed_module_matches_the_design_source(self):
        self.assertEqual(run(ROOT, "check")[0], 0)

    def test_one_edited_value_changes_one_generated_line_and_check_fails_until_generated(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            before = (root / design.OUTPUT).read_text(encoding="utf-8").splitlines()
            self.edit(root, "tokens.json", lambda t: next(s for s in t["space"] if s["role"] == "space-md").update(value=9))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("run python tools/design.py generate", out)
            self.assertEqual(run(root, "generate")[0], 0)
            after = (root / design.OUTPUT).read_text(encoding="utf-8").splitlines()
            changed = [l for l in difflib.unified_diff(before, after, lineterm="", n=0) if l[:1] in "+-" and l[:3] not in ("+++", "---")]
            self.assertEqual(changed, ["-            md: scale.px(8.0),", "+            md: scale.px(9.0),"])
            self.assertEqual(run(root, "check")[0], 0)

    def test_a_reference_to_a_missing_role_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)
            self.edit(root, "tokens.json", lambda t: t["colour"][0].update(dark="=nothing"))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("names nothing", out)
            shutil.copy(ROOT / "design" / "tokens.json", root / "design" / "tokens.json")
            self.edit(root, "family-styles.json", lambda s: s["table"].update(nameFont="type-bodyy"))
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("type-bodyy", out)

    def test_a_cycle_between_roles_is_refused(self):
        with tempfile.TemporaryDirectory() as temp:
            root = self.copy(temp)

            def cycle(t):
                roles = {c["role"]: c for c in t["colour"]}
                roles["hairline"]["dark"] = "=grid"
                roles["hairline"].pop("derive")
                roles["grid"]["dark"] = "=hairline"
                roles["grid"].pop("derive")
                roles["hairline"]["light"] = "=grid"
                roles["grid"]["light"] = "=hairline"

            self.edit(root, "tokens.json", cycle)
            code, out = run(root, "check")
            self.assertEqual(code, 1)
            self.assertIn("cycle", out)


if __name__ == "__main__":
    unittest.main()
