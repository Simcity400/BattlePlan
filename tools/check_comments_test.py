import importlib.util
import io
from pathlib import Path
import unittest
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location("check_comments", Path(__file__).with_name("check-comments.py"))
lint = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lint)


def bodies(name, source):
    return [source[start:end] for start, end in lint.comments(name, source)]


class Comments(unittest.TestCase):
    def test_source_tokens_distinguish_literals_and_comments(self):
        c = b'int a = 1; /* one */ const char *b = "// text"; // two\n'
        js = b'const pattern = /[//]/; const s = `// template ${0 /* expression */}`;'
        self.assertEqual(bodies("pkg/sys/native/file.c", c), [b"/* one */", b"// two"])
        self.assertEqual(bodies("tools/file.py", b'a = "# text"  # why\n'), [b"# why"])
        self.assertEqual(bodies("libs/zstd.toml", b'a = "# text"\n# why\n'), [b"# why"])
        self.assertEqual(bodies("file.mjs", js), [b"/* expression */"])
        self.assertEqual(bodies("index.html", b"<!-- page --><style>/* css */</style><script>// js\n</script>"),
                         [b"<!-- page -->", b"/* css */", b"// js"])

    def test_what_a_blood_file_says_of_itself_is_not_read(self):
        self.assertIsNone(lint.language_of("pkg/record/rows/rows.blood"))
        self.assertEqual(list(lint.added_comments("pkg/record/rows/rows.blood", b"", b"/// One row.\n// Why it is so.\nnamespace record.rows\n")), [])
        self.assertIsNone(lint.language_of("LICENSES/SDL.c"))

    def test_workflow_scripts_respect_shell_and_literals(self):
        workflow = b"""jobs:
  build:
    runs-on: windows-latest
    defaults:
      run:
        shell: bash
    steps:
      - run: | # YAML
          cat <<'EOF'
          # literal
          EOF
          echo '${{ env.EXAMPLE }}' # Bash
      - shell: powershell
        run: |
          Write-Output '# literal'
          <# PowerShell #>
"""
        self.assertEqual(bodies(".github/workflows/test.yml", workflow), [b"# YAML", b"# Bash", b"<# PowerShell #>"])

    def test_ratchet_accepts_legacy_removals_and_refuses_new_or_duplicate_comments(self):
        name = "code.c"
        before = b"// kept\nint before;\n// removed\n"
        self.assertEqual(list(lint.added_comments(name, before, b"int after;\n// kept\n")), [])
        self.assertEqual(list(lint.added_comments(name, before, b"// replacement\n// kept\n// kept\n")), [1, 3])
        self.assertEqual(list(lint.added_comments(name, b"", b"int after; // copied\n")), [1])
        quarantined = b"// quarantine: #3 why\ntest.skip('name', () => {});\n"
        self.assertEqual(list(lint.added_comments("tools/a.test.mjs", b"", quarantined)), [])
        self.assertEqual(list(lint.added_comments("tools/a.mjs", b"", quarantined)), [1])
        self.assertEqual(list(lint.added_comments("tools/a.test.mjs", b"", b"// quarantine: why\n")), [1])
        self.assertEqual(list(lint.added_comments("tools/a.test.mjs", b"", b"// quarantine: #3 why\ntest('name', () => {});\n")), [1])
        pinned = b"    steps:\n      - uses: owner/action@" + b"0123456789abcdef" * 2 + b"01234567 # v2.9.3\n"
        self.assertEqual(list(lint.added_comments(".github/workflows/ci.yml", b"", pinned)), [])
        self.assertEqual(list(lint.added_comments(".github/workflows/ci.yml", b"", pinned.replace(b"# v2.9.3", b"# why"))), [2])
        self.assertEqual(list(lint.added_comments(".github/workflows/ci.yml", b"", b"      - uses: owner/action@v2 # v2.9.3\n")), [1])
        self.assertEqual(list(lint.added_comments("tools/a.py", b"", b"x = 1 # v2.9.3\n")), [1])

    def test_powershell_script_help_is_user_facing_documentation(self):
        help_text = b"<#\n.SYNOPSIS\nShow help\n#>\nparam()\n"
        self.assertEqual(list(lint.added_comments("tools/a.ps1", b"", help_text)), [])
        self.assertEqual(list(lint.added_comments("tools/a.ps1", b"", help_text.replace(b".SYNOPSIS\n", b""))), [1])

    def test_git_status_keeps_rename_baselines_without_granting_them_to_copies(self):
        with patch.object(lint, "paths", side_effect=[
            ["R100", "old.c", "new.c", "C100", "old.c", "copy.c", "M", "edit.c", "A", "add.c"],
            ["untracked.c"],
        ]):
            self.assertEqual(dict(lint.changes("BASE")), {
                "new.c": "old.c", "copy.c": None, "edit.c": "edit.c", "add.c": None, "untracked.c": None,
            })

    def test_counts_only_comment_lines_that_can_disappear(self):
        source = b"/* first */ /* second */\nconst x = 1; /* inline\n * then standalone */\n// last\n"
        self.assertEqual(lint.comment_lines(source, lint.comments("code.mjs", source)), (4, 3))

    def test_list_escapes_comments_on_an_ascii_output_stream(self):
        with io.BytesIO() as output, io.TextIOWrapper(output, encoding="ascii", newline="\n") as stdout:
            with (patch("sys.stdout", stdout), patch.object(Path, "is_file", return_value=True),
                  patch.object(lint, "paths", return_value=["fixture.c"]),
                  patch.object(lint, "read_source", return_value="// →".encode("utf-8"))):
                lint.inventory(True, [])
            stdout.flush()
            self.assertEqual(output.getvalue(), b"fixture.c:1: '// \\u2192'\n")


if __name__ == "__main__":
    unittest.main()
