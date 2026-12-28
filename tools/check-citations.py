"""Report executable addresses, native offsets and decompiler names in comments, strings and docs.

usage: python tools/check-citations.py [--summary] [--code] [--revision REV] [paths...]

Default paths: pkg, apps, tools, docs and the top-level Markdown files, but for data (DATA): numbers
in vectors, the comparisons with the Rust app, and pkg/x86, whose subject is registers.

- `address`: an executable address (`0x14xxxxxxx`, a bare `14xxxxxxx`, `Name@14xxxxxxx`) in a
  comment, string literal or doc. One used as a code value is counted (`code-address`) and
  reported only with `--code`, unless it is the value of a constant (`const NAME: T = 0x...;`)
  or the image base.
- `offset`: native memory-layout notation. In a comment or doc: a field offset (`+0x2A8`,
  `record + 0x30`, `army+0x340`, `+D0`, `this - 0xB8`), a decimal offset placed as one
  (`at +8`, `header +8`, `(+12)`, `+20/+24`, `+0..`), one attached to a name (`order+8`,
  `following+818`), a dereference (`[0x30]`), a register operand (`[rsp+0x28]`), an
  `offset 0x30`, a slot (`slot 0x2E`, `vslot 0xD8`), a bare code address in either case
  (`F3A90`, `f3a90`), and any hexadecimal cell under an `Offset` column of a table. In a string
  literal: `+0x2A8`, `offset 0x30`, `slot 0x2E` and register
  operands such as `[rax + 0x28]`, `[rsp + 8]` or `[RBP-0x29]`. Code that needs an offset
  names it with a constant, and text names the constant or describes the field.
- `decompiler`: decompiler names (`FUN_`, `DAT_`, `LAB_`, `PTR_`, `sub_`, `loc_`, `unk_`, `off_`,
  `byte_`, `word_`, `dword_`, `qword_`, `stru_`, `vtable_` with a hex suffix) anywhere, and
  numbered virtual-function slots (`vf22`) in comments and docs.
- `native-name`: native `CClass::Method` names in text.

Not reported, deliberately:
- key chords and code points: `Shift+F10`, `U+E000`;
- arithmetic: `+1`, `+2`, `+3` (also attached, as in `index+1`), a signed number in prose
  without an offset context (`+20`, `hours +2 to +4`), `+5%`, `(-1, +1)`, a call argument
  (`zigzag(+99)`), and a `+` displacement, spaced or attached, whose left operand is a number,
  constant or parenthesis or which another operator follows (`UINT_MAX + 0x4A2 - 1`,
  `UINT_MAX+5`, `(raw + 0x4000) >> 15`, `(count+8) >> 3`);
- sizes, strides, counts and indices (`stride 0x20`, `0x30-byte entries`, `index 0x2E`);
- values: sentinels (`0xFFFFFFFF`), masks, bit patterns, colours, save and lexer tokens,
  modifier and enum numbers, file-format bytes, negative literals (`-0x8000`);
- synthetic addresses in test fixtures written without an offset sign (`one province at
  0x4000`);
- register and calling-convention names (`RBX`, `RDX`);
- decimal or bare numbers in strings, which are displayed values and test data;
- decimal byte positions in a table of one of our own buffers (a WGSL uniform register map);
- code: values in code (test data and named constants) and whole lines of scripts outside
  their `#` comments.
Exits 1 when anything is reported.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys

_TOOLS = str(Path(__file__).resolve().parent)
for _FOLDER in (_TOOLS, str(Path(_TOOLS, 'blood'))):
    if _FOLDER not in sys.path:
        sys.path.insert(0, _FOLDER)
import check_support
import source

SCRIPT_DIGEST = check_support.script_digest(__file__, source.__file__)

ADDRESS = re.compile(r'(?<![0-9A-Za-z_])(?:0x)?14[0-9A-Fa-f]{7}(?![0-9A-Za-z_])')
CONST_DEF = re.compile(r'^\s*(?:pub\s+|priv\s+)?const\s+(?:\w+\.)*[A-Z][A-Z0-9_]*\s*:')
DECOMPILER = re.compile(
    r'\b(?:FUN|DAT|LAB|PTR|vtable)_[0-9A-Fa-f]{6,}\b|\bsub_14[0-9A-Fa-f]{7}\b'
    r'|\b(?:sub|loc|unk|off|byte|word|dword|qword|stru|nullsub|j_sub)_[0-9A-Fa-f]{3,}\b')
VIRTUAL_SLOT = re.compile(r'\bvf[0-9]{1,3}\b')
NATIVE_METHOD = re.compile(r'\bC[A-Z][A-Za-z0-9]+::[A-Z~][A-Za-z0-9_]*')
IMAGE_BASE = {'0x140000000', '140000000'}

HEX = r'[0-9A-Fa-f]'
PLUS_HEX = re.compile(r'\+ ?0x' + HEX + r'[0-9A-Fa-f_]*')
OFFSET_WORD = re.compile(r'\b(?:offsets?|displacement)(?: of)? `?0x' + HEX, re.IGNORECASE)
SLOT = re.compile(r'\b(?:v|vtable |virtual |virtual-function )?slots? `?0x' + HEX + r'+',
                  re.IGNORECASE)
REGISTER_OPERAND = re.compile(r'\[ ?r[a-z0-9]{1,3} ?[+-] ?(?:0x[0-9A-Fa-f_]+|[0-9A-Fa-f_]*[0-9]'
                              r'[0-9A-Fa-f_]*)(?![\w])', re.IGNORECASE)
OFFSETS = [
    PLUS_HEX,
    re.compile(r'(?<=[\w)`] )- ?0x' + HEX + r'{1,4}(?![0-9A-Za-z_])'),
    re.compile(r'(?<![\w)\]+])\+(?=' + HEX + r'{0,4}[A-Fa-f])(?=' + HEX + r'{0,4}[0-9])'
               + HEX + r'{2,5}(?![\w])'),
    re.compile(r'(?<=/)\+[A-F]{1,3}(?![\w])|(?<![\w)\]+])\+[A-F]{1,3}(?=/\+)'),
    re.compile(r'\[ ?0x' + HEX + r'+ ?\]'),
    OFFSET_WORD,
    SLOT,
    REGISTER_OPERAND,
    re.compile(r'(?<![\w#&+-])(?=' + HEX + r'*[0-9])(?=' + HEX + r'+[A-Fa-f])(?!D3D11\b)'
               r'(?![0Ff]+\b)' + HEX + r'{5,7}(?![\w])'),
]
DECIMAL_OFFSET = re.compile(
    r'(?<![\w)\]+\-])(?<!\w\()\+(?:([0-9]+)(?![\w]|[.,][0-9])'
    r'(?!\s*(?:%|percent|days?|hours?|weeks?|months?|years?)\b|\s*%)|([A-F])(?![\w]))')
ARITHMETIC_VALUES = {'1', '2', '3'}
ARITHMETIC_LEFT = re.compile(r'(?:\b[0-9A-Z_]+|\))\s$')
ARITHMETIC_RIGHT = re.compile(r'^\)?\s*(?:>>|<<|[-*/%&|^])\s')
STRING_OFFSETS = [PLUS_HEX, OFFSET_WORD, SLOT, REGISTER_OPERAND]
REGISTER_BEFORE = re.compile(r'\[ ?r[a-z0-9]{1,3} ?$', re.IGNORECASE)
ATTACHED = re.compile(r'\b(?!(?:[Ss]hift|[Cc]trl|[Aa]lt|Cmd|Meta|U)\+)[A-Za-z_][A-Za-z0-9_]*\+('
                      + HEX + r'*[0-9]' + HEX + r'*)(?!\w|\.[0-9])')
OFFSET_HEADER = re.compile(r'^\s*`?offsets?`?\s*$', re.IGNORECASE)
TABLE_HEX = re.compile(r'0x' + HEX + r'+|(?=' + HEX + r'*[A-Fa-f])' + HEX + r'*[0-9]' + HEX + r'*')

EXTENSIONS = {'.blood', '.c', '.cc', '.h', '.cpp', '.md', '.py', '.mjs', '.js',
              '.ps1', '.toml', '.json', '.wgsl', '.hlsl', '.txt', '.tsv'}
DOC_EXTENSIONS = {'.md', '.txt'}
HASH_COMMENTS = {'.py', '.ps1', '.toml'}
CODE_EXTENSIONS = {'.c', '.cc', '.h', '.cpp', '.mjs', '.js', '.wgsl', '.hlsl'}
DEFAULT_PATHS = ['pkg', 'apps', 'tools', 'docs']
SELF = 'tools/check-citations.py'
DATA = (':!parity', ':!apps/parity', ':!pkg/x86', ':(exclude,glob)**/vectors/**')

PREFILTER = (r'14[0-9A-Fa-f]{7}|_[0-9A-Fa-f]{3}|C[A-Z][A-Za-z0-9]+::|\bvf[0-9]'
             r'|[+-] ?0x|\+[0-9A-Fa-f]|\[ ?0x|\[ ?[Rr][A-Za-z0-9]{1,3} ?[+-]'
             r'|[Oo]ffset|[Dd]isplacement|[Ss]lot'
             r'|[0-9A-Fa-f]{5}')


def candidate_files(revision, paths):
    """Every file under `paths` with a line the cheap prefilter matches."""
    command = ['git', 'grep', '-l', '-z', '-I', *([] if revision else ['--untracked']), '-E', PREFILTER]
    if revision:
        command.append(revision)
    top_level = [':(glob)*.md'] if paths == DEFAULT_PATHS else []
    command += ['--', *paths, *top_level, f':!{SELF}', *DATA]
    result = subprocess.run(command, capture_output=True)
    if result.returncode not in (0, 1):
        raise SystemExit(f'git grep failed ({result.returncode}): '
                         + result.stderr.decode('utf-8', 'replace').strip())
    out = result.stdout.decode('utf-8', 'replace')
    for name in filter(None, out.split('\0')):
        if revision:
            name = name[len(revision) + 1:]
        if os.path.splitext(name)[1] in EXTENSIONS:
            yield name


def read_files(revision, names):
    """(name, lines) of each file, from the working tree or, in one batch, from `revision`."""
    if not revision:
        for name in names:
            with open(name, 'rb') as handle:
                yield name, handle.read().decode('utf-8', 'replace').split('\n')
        return
    request = ''.join(f'{revision}:{name}\n' for name in names).encode()
    result = subprocess.run(['git', 'cat-file', '--batch'], input=request, capture_output=True)
    if result.returncode:
        raise SystemExit(f'git cat-file failed ({result.returncode}): '
                         + result.stderr.decode('utf-8', 'replace').strip())
    out = result.stdout
    at = 0
    for name in names:
        end = out.index(b'\n', at)
        size = int(out[at:end].split()[2])
        yield name, out[end + 1:end + 1 + size].decode('utf-8', 'replace').split('\n')
        at = end + 1 + size + 1


WGSL_CODE_SCAN = re.compile(r'//|/\*|"')
JS_CODE_SCAN = re.compile(r'//|/\*|["\'`]')
STR_SCAN = {q: re.compile(rf'[\\{re.escape(q)}]') for q in '"\'`'}
LINE_PREFILTER = re.compile(PREFILTER, re.IGNORECASE)
TABLE_PREFIX = re.compile(r'^\s*(?://[/!]?|#|\*)?\s*')
TABLE_SEP = re.compile(r':?-+:?')
UPPER_NAME = re.compile(r'[0-9A-Z_]+')


def blood_spans(lines):
    """Per line of Blood, its comments, docs and the letters of its literals."""
    result, begins, at = [[] for _ in lines], [], 0
    for line in lines:
        begins.append(at)
        at += len(line) + 1
    row = 0
    for what, start, end in source.pieces('\n'.join(lines)):
        kind = {'comment': 'comment', 'doc': 'comment', 'letters': 'string'}.get(what)
        if kind is None or start == end:
            continue
        while row + 1 < len(begins) and begins[row + 1] <= start:
            row += 1
        for number in range(row, len(lines)):
            if begins[number] >= end:
                break
            first, last = max(start - begins[number], 0), min(end - begins[number], len(lines[number]))
            if first < last:
                result[number].append((first, last, kind))
    return result


def text_spans(lines, extension):
    """Per line, the (start, end, kind) parts that are comments (and docs) or string literals,
    tracking block comments and multi-line strings across lines."""
    if extension == '.blood':
        return blood_spans(lines)
    if extension not in CODE_EXTENSIONS:
        if extension in HASH_COMMENTS:
            return [[(0, len(line), 'line')] + ([(line.index('#'), len(line), 'comment')]
                                                  if '#' in line else []) for line in lines]
        kind = 'comment' if extension in DOC_EXTENSIONS else 'string'
        return [[(0, len(line), kind)] for line in lines]
    scanner = WGSL_CODE_SCAN if extension in ('.wgsl', '.hlsl') else JS_CODE_SCAN
    result, state, closing = [], 'code', ''
    for line in lines:
        spans, index, start = [], 0, 0
        while index < len(line):
            if state == 'block':
                end = line.find('*/', index)
                if end == -1:
                    break
                index, state = end + 2, 'code'
                spans.append((start, index, 'comment'))
                continue
            if state == 'string':
                m = STR_SCAN[closing].search(line, index)
                if m is None:
                    break
                if m.group() == '\\':
                    index = m.start() + 2
                    continue
                index, state = m.end(), 'code'
                spans.append((start, index, 'string'))
                continue
            m = scanner.search(line, index)
            if m is None:
                break
            start = m.start()
            if m.group() == '//':
                spans.append((start, len(line), 'comment'))
                break
            state, closing, index = ('block', '', m.end()) if m.group() == '/*' else ('string', m.group(), m.end())
        if state != 'code':
            spans.append((start, len(line), 'comment' if state == 'block' else 'string'))
        result.append(spans)
    return result


def offsets(text, kind='comment'):
    """Offset notation in a comment, or the prefixed forms in a string literal."""
    if kind == 'line':
        return []
    patterns = OFFSETS if kind == 'comment' else STRING_OFFSETS
    found = []
    for pattern in patterns:
        for match in pattern.finditer(text):
            before = text[:match.start()]
            if pattern is PLUS_HEX and REGISTER_BEFORE.search(before):
                continue
            if pattern is PLUS_HEX and match.group(0).startswith('+ ') and (
                    ARITHMETIC_LEFT.search(before)
                    or ARITHMETIC_RIGHT.match(text[match.end():])):
                continue
            found.append(match.group(0))
    if kind == 'comment':
        for match in DECIMAL_OFFSET.finditer(text):
            if (match.group(1) or match.group(2)) not in ARITHMETIC_VALUES:
                found.append(match.group(0))
        for match in ATTACHED.finditer(text):
            name = match.group(0)[:-len(match.group(1)) - 1]
            if (match.group(1) in ARITHMETIC_VALUES or UPPER_NAME.fullmatch(name)
                    or ARITHMETIC_RIGHT.match(text[match.end():])):
                continue
            found.append(match.group(0))
    return found


def table_cells(text):
    """The cells of a Markdown table row (`| a | b |`) in a doc line or comment, else None."""
    if '|' not in text:
        return None
    body = TABLE_PREFIX.sub('', text).strip()
    if not body.startswith('|'):
        return None
    return [cell.strip() for cell in body.strip('|').split('|')]


def scan_line(line, spans, table):
    """(kind, text) findings: `text` findings sit in comments, strings or docs; `code`
    addresses are values the code uses. `table` carries the offset columns of the table the
    previous lines opened."""
    if '|' not in line and LINE_PREFILTER.search(line) is None:
        table.clear()
        return []
    in_text = lambda position: any(a <= position < b for a, b, _ in spans)
    found = []
    for match in ADDRESS.finditer(line):
        if match.group(0) in IMAGE_BASE:
            continue
        if not in_text(match.start()):
            if CONST_DEF.match(line):
                continue
            found.append(('code-address', match.group(0)))
        else:
            found.append(('address', match.group(0)))
    found += [('decompiler', m.group(0)) for m in DECOMPILER.finditer(line)]
    cells = None
    for a, b, kind in spans:
        text = line[a:b]
        found += [('native-name', m.group(0)) for m in NATIVE_METHOD.finditer(text)]
        if kind == 'comment':
            found += [('decompiler', m.group(0)) for m in VIRTUAL_SLOT.finditer(text)]
            cells = cells or table_cells(text)
        found += [('offset', m) for m in offsets(text, kind)]
    if cells is None:
        table.clear()
    elif all(TABLE_SEP.fullmatch(cell) for cell in cells if cell):
        pass
    elif not table.get('open'):
        table['open'] = True
        table['columns'] = {n for n, cell in enumerate(cells) if OFFSET_HEADER.match(cell)}
    else:
        for n in table['columns']:
            if n < len(cells) and TABLE_HEX.fullmatch(cells[n].strip('`')):
                found.append(('offset', cells[n]))
    return found


def _scan_file_bytes(raw, ext):
    text = raw.decode('utf-8', 'replace')
    lines = text.split('\n')
    table = {}
    hits = []
    for number, (line, spans) in enumerate(zip(lines, text_spans(lines, ext)), 1):
        for kind, found_text in scan_line(line, spans, table):
            hits.append([number, kind, found_text])
    return hits


def _read_raw_files(revision, names):
    if not revision:
        for name in names:
            with open(name, 'rb') as handle:
                yield name, handle.read()
        return
    request = ''.join(f'{revision}:{name}\n' for name in names).encode()
    result = subprocess.run(['git', 'cat-file', '--batch'], input=request, capture_output=True)
    if result.returncode:
        raise SystemExit(f'git cat-file failed ({result.returncode}): '
                         + result.stderr.decode('utf-8', 'replace').strip())
    out = result.stdout
    at = 0
    for name in names:
        end = out.index(b'\n', at)
        size = int(out[at:end].split()[2])
        yield name, out[end + 1:end + 1 + size]
        at = end + 1 + size + 1


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--revision')
    parser.add_argument('--summary', action='store_true', help='print counts per file only')
    parser.add_argument('--code', action='store_true',
                        help='also fail on addresses used as code values outside named constants')
    parser.add_argument('paths', nargs='*', default=DEFAULT_PATHS)
    args = parser.parse_args()
    total = 0
    kinds = {}
    per_file = {}
    candidates = list(candidate_files(args.revision, args.paths))
    raw_items = list(_read_raw_files(args.revision, candidates))
    by_ext = {}
    digests = []
    for name, raw in raw_items:
        ext = os.path.splitext(name)[1]
        digest = check_support.content_digest(raw)
        digests.append((name, ext, raw, digest))
        by_ext.setdefault(ext, []).append((digest, raw))
    results_by_key = {}
    with check_support.CheckCache(Path.cwd()) as cache_store:
        for ext, group in by_ext.items():
            ns = f'citations:{SCRIPT_DIGEST}:{ext}'
            cached = cache_store.get_many(ns, [d for d, _ in group])
            new_entries = {}
            for digest, raw in group:
                if digest in cached:
                    results_by_key[(ext, digest)] = cached[digest]
                elif digest in new_entries:
                    results_by_key[(ext, digest)] = new_entries[digest]
                else:
                    hits = _scan_file_bytes(raw, ext)
                    new_entries[digest] = hits
                    results_by_key[(ext, digest)] = hits
            if new_entries:
                cache_store.put_many(ns, new_entries)
    for name, ext, _, digest in digests:
        for number, kind, text in results_by_key[(ext, digest)]:
            kinds[kind] = kinds.get(kind, 0) + 1
            if kind == 'code-address' and not args.code:
                continue
            total += 1
            per_file[name] = per_file.get(name, 0) + 1
            if not args.summary:
                print(f'{name}:{number}: {kind} {text}')
    if args.summary:
        for name, count in sorted(per_file.items()):
            print(f'{count:5} {name}')
    print(f'{total} finding(s); by kind {kinds}', file=sys.stderr)
    return 1 if total else 0


if __name__ == '__main__':
    sys.exit(main())
