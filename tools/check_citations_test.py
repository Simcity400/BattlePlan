"""Tests for tools/check-citations.py: python tools/check_citations_test.py"""

import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location('check_citations', os.path.join(ROOT, 'tools', 'check-citations.py'))
cc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cc)


class CandidateFiles(unittest.TestCase):
    def setUp(self):
        self.cwd = os.getcwd()
        os.chdir(ROOT)

    def tearDown(self):
        os.chdir(self.cwd)

    def test_a_revision_git_rejects_fails_the_check_instead_of_scanning_nothing(self):
        with self.assertRaises(SystemExit) as raised:
            list(cc.candidate_files('refs/heads/no-such-revision-for-this-test', ['tools']))
        self.assertIn('git grep failed', str(raised.exception))


    def test_untracked_files_are_scanned_whatever_their_names(self):
        with tempfile.TemporaryDirectory() as folder:
            subprocess.run(['git', 'init', '-q', folder], check=True)
            os.chdir(folder)
            names = ['untracked.md', 'caf\u00e9.md']
            for name in names:
                Path(folder, name).write_text('Offset only', encoding='utf-8')
            self.assertEqual(sorted(cc.candidate_files(None, ['.'])), sorted(names))
            os.chdir(self.cwd)


class Spans(unittest.TestCase):
    AT = '0x14' + '0001000'

    def found(self, text, extension='.blood'):
        return [(number, kind, found) for number, kind, found in cc._scan_file_bytes(text.encode('utf-8'), extension)]

    def test_blood_is_read_in_its_comments_docs_and_texts_and_not_in_its_code(self):
        text = '\n'.join(['/// The army is at +0x2A8 of its owner.', 'let army = base + 0x340 // record + 0x30', 'let why = "no owner at +0x2A8 of ${base + 0x18}"', 'pub const ARMY: u64 = 0x340'])
        self.assertEqual(self.found(text), [(1, 'offset', '+0x2A8'), (2, 'offset', '+ 0x30'), (3, 'offset', '+0x2A8')])
        block = 'let a = """\n    first\n    slot 0x2E\n    """\nlet b = AT\nconst Site.ENTRY: u64 = AT\n'.replace('AT', self.AT)
        self.assertEqual(self.found(block), [(3, 'offset', 'slot 0x2E'), (5, 'code-address', self.AT)])

    def test_the_c_beside_it_is_read_across_lines(self):
        self.assertEqual(self.found('/* first\n at slot 0x2E */ x = 0x2E;\nputs("sub_AT +0x18"); // FUN_AT\n'.replace('AT', self.AT[2:]), '.c'),
                         [(2, 'offset', 'slot 0x2E'), (3, 'decompiler', 'sub_' + self.AT[2:]), (3, 'decompiler', 'FUN_' + self.AT[2:]), (3, 'offset', '+0x18')])


if __name__ == '__main__':
    unittest.main()
