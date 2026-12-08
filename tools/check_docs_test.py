"""Tests for tools/check-docs.py: python tools/check_docs_test.py"""

import importlib.util
import os
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_docs", os.path.join(ROOT, "tools", "check-docs.py"))
docs = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(docs)


def run(files):
    return docs.check(sorted(files), files.__getitem__)


class Check(unittest.TestCase):
    def test_a_link_to_a_file_or_folder_that_exists_passes_and_a_missing_one_fails(self):
        files = {
            "docs/adr/0001-a.md": "[code](../../crates/a/src/lib.rs) [gone](../../crates/a/src/old.rs) [dir](../../crates/a/)\n",
            "crates/a/src/lib.rs": "",
        }
        self.assertEqual(run(files), ["docs/adr/0001-a.md:1: dead-link: ../../crates/a/src/old.rs"])

    def test_a_heading_anchor_must_exist_in_the_linked_file(self):
        files = {
            "docs/adr/0001-a.md": "# 0001. A\n\n## Kept `rows` stay\n\n[s](#kept-rows-stay) [t](0002-b.md#missing) [u](0002-b.md#why)\n",
            "docs/adr/0002-b.md": "# 0002. B\n## Why\n",
        }
        self.assertEqual(run(files), ["docs/adr/0001-a.md:5: dead-link: 0002-b.md#missing (no such heading)"])

    def test_links_in_code_spans_fences_and_urls_are_not_files(self):
        files = {"README.md": "`[a](nope.md)`\n```\n[b](nope.md)\n```\n[c](https://example.com/x.md) [d](mailto:a@b)\n"}
        self.assertEqual(run(files), [])

    def test_an_adr_mention_names_an_existing_number(self):
        files = {"docs/adr/1001-cache.md": "# 1001\n", "tools/a.py": '"""ADR 1001 and ADR 1402 item 5."""\n'}
        self.assertEqual(run(files), ["tools/a.py: adr-number: ADR 1402 has no file in docs/adr/"])

    def test_two_adrs_may_not_share_a_number_but_a_lettered_one_or_an_old_series_may(self):
        files = {name: "" for name in ("docs/adr/1418-cutover.md", "docs/adr/1418-foot.md", "docs/adr/1418b-cache.md", "docs/adr/1419-map.md",
                                        "docs/adr/1393-host.md", "docs/adr/1393-viewer.md")}
        self.assertEqual(run(files), ["docs/adr/1418-foot.md: adr-duplicate: ADR 1418 is already docs/adr/1418-cutover.md; take the next free number"])

    def test_markdown_outside_the_adrs_is_refused_except_the_named_few(self):
        files = {name: "" for name in ("README.md", "AGENTS.md", ".github/pull_request_template.md", "docs/adr/0001-a.md",
                                        "vendor/x/README.md", "crates/a/notes.md")}
        self.assertEqual([f.split(": ")[1] for f in run(files)], ["doc-file"])
        self.assertTrue(run(files)[0].startswith("crates/a/notes.md"))


if __name__ == "__main__":
    unittest.main()
