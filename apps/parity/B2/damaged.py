"""Folders of a game in which something is missing or damaged: damaged.py OUT GAME [COMMAND ...]. Prints their paths. On
Windows two more hold a documentation that this program keeps for itself, whole or its first bytes, while COMMAND runs."""
import os, pathlib, subprocess, sys
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools" / "blood"))
import own_folder
out, game = own_folder.emptied(sys.argv[1], __file__), pathlib.Path(sys.argv[2])
FILE = 'documentation/dynamic_variables_documentation.md'
whole = (game / FILE).read_bytes()
lines = whole.split(b'\n')
heads = [i for i, line in enumerate(lines) if line.startswith(b'## Scope') or b'cope' in line and line.startswith(b'#')]
names = [i for i, line in enumerate(lines) if line.startswith(b'### ') and not line.startswith(b'### Example')]
fences = [i for i, line in enumerate(lines) if line.lstrip().startswith(b'```')]
def with_line(at, new): return b'\n'.join([*lines[:at], new, *lines[at + 1:]])
def twice(*places):
    rows = list(lines)
    for at in sorted(places, reverse=True): rows.insert(at, rows[at])
    return b'\n'.join(rows)
documents = {
    'whole': whole, 'without-mark': whole.removeprefix(b'\xef\xbb\xbf'), 'with-mark': b'\xef\xbb\xbf' + whole.removeprefix(b'\xef\xbb\xbf'), 'windows-lines': whole.replace(b'\r\n', b'\n').replace(b'\n', b'\r\n'),
    'empty': b'', 'not-text': whole[:3000] + b'\xff' + whole[3000:], 'half': b'\n'.join(lines[:len(lines) // 2]), 'no-first-scope': with_line(heads[0], b'text'),
    'odd-scope': with_line(heads[1], lines[heads[1]] + b' and more'), 'scope-twice': with_line(heads[2], lines[heads[1]]), 'renamed': with_line(names[5], b'### renamed_name'),
    'name-gone': with_line(names[-1], b''), 'one-twice': twice(names[3]), 'three-twice': twice(names[3], names[4], names[-2]), 'later-twice': twice(names[-2]), 'open-fence': with_line(fences[-1], b'text') if fences else whole + b'\n```\n',
    'more-fence': whole + b'\n````text\n```\n### not_a_name\n````\n', 'tildes': whole + b'\n~~~\n### hidden\n~~~~\n### Example\n### two words\n', 'other-heading': whole + b'\n# Other\n### not_in_a_scope\n',
}
def folder(name, executable=b'x'):
    made = out / name; made.mkdir(parents=True)
    if executable is not None: (made / 'hoi4.exe').write_bytes(executable)
    print(made.as_posix(), flush=True); return made
folder('no-executable', None); folder('no-documentation'); (folder('no-file') / 'documentation').mkdir(); (folder('a-folder') / FILE).mkdir(parents=True)
def documented(name, text):
    made = folder(name); (made / 'documentation').mkdir(); (made / FILE).write_bytes(text); return made / FILE
for name, text in documents.items(): documented(name, text)
if len(sys.argv) > 3 and os.name == 'nt':
    import _winapi, msvcrt
    held = _winapi.CreateFile(str(documented('held', whole)), _winapi.GENERIC_READ, 0, 0, _winapi.OPEN_EXISTING, 0, 0)
    locked = open(documented('locked', whole), 'rb'); msvcrt.locking(locked.fileno(), msvcrt.LK_NBLCK, 4096)
if len(sys.argv) > 3: sys.exit(subprocess.run(sys.argv[3:]).returncode)
