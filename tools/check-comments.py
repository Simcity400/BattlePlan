"""Ban new comments in the languages of our tools, C sources and settings (Python 3.11+).

usage: python tools/check-comments.py --against REF | --count | --list [PATH...]

A name says what code does, a test what it must do and an ADR why it is so. Blood's own `///` and `//` are not read here: what a
Blood file says of itself stands beside the code that the compiler reads with it.
"""
import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from functools import cache
import os
from pathlib import Path
import re
import subprocess
import sys
import threading

_TOOLS = str(Path(__file__).resolve().parent)
if _TOOLS not in sys.path:
    sys.path.insert(0, _TOOLS)
import check_support

try:
    from tree_sitter import Query, QueryCursor
    from tree_sitter_language_pack import get_parser
except ModuleNotFoundError as error:
    sys.exit(f"{error}. Install the comment lint with python -m pip install -r tools/comment-lint-requirements.txt")

ROOT = Path(__file__).resolve().parents[1]
SCRIPT_DIGEST = check_support.script_digest(__file__)
_THREAD_PARSERS = threading.local()
LANGUAGES = {
    ".asm": "asm", ".s": "asm", ".c": "c", ".h": "c", ".cpp": "cpp", ".hpp": "cpp",
    ".css": "css", ".htm": "html", ".html": "html", ".svg": "html", ".js": "javascript",
    ".cjs": "javascript", ".mjs": "javascript", ".json": "json",
    ".jsonc": "json", ".nsh": "nsis", ".nsi": "nsis", ".ps1": "powershell", ".psm1": "powershell",
    ".py": "python", ".pyi": "python", ".sh": "bash", ".bash": "bash",
    ".toml": "toml", ".wgsl": "wgsl", ".yaml": "yaml", ".yml": "yaml",
    ".gitignore": "hash", ".gitattributes": "hash", ".allow": "hash",
}
COMMENT_NODES = {
    "asm": "(line_comment) @comment (block_comment) @comment",
    "wgsl": "(line_comment) @comment (block_comment) @comment",
    "javascript": "(comment) @comment (html_comment) @comment",
}
PREPROCESSOR = re.compile(rb"#[ \t]*(?:include|define|undef|if|ifdef|ifndef|elif|else|endif|error)\b")
HASH_COMMENT = re.compile(rb"^[ \t]*(#[^\r\n]*)", re.MULTILINE)
NSIS_TOKEN = re.compile(rb'''"(?:\$\\.|[^"\r\n])*"|'(?:\$\\.|[^'\r\n])*'|`(?:\$\\.|[^`\r\n])*`|(/\*[\s\S]*?\*/|[;#][^\r\n]*)''')
SHELLS = {b"bash": "bash", b"sh": "bash", b"pwsh": "powershell", b"powershell": "powershell", b"python": "python"}


def language_of(name):
    if name.startswith("LICENSES/"):
        return None
    path = Path(name)
    return LANGUAGES.get(path.suffix.lower() or path.name)


def parser_for(language):
    parsers = getattr(_THREAD_PARSERS, "parsers", None)
    if parsers is None:
        parsers = {}
        _THREAD_PARSERS.parsers = parsers
    parser = parsers.get(language)
    if parser is None:
        parser = get_parser(language)
        parsers[language] = parser
    return parser


@cache
def query_for(language, pattern):
    return Query(parser_for(language).language, pattern)


def captures(language, pattern, root, name):
    return QueryCursor(query_for(language, pattern)).captures(root).get(name, ())


def has_possible_comment(language, source):
    """Cheap byte check that rejects files syntactically unable to contain a comment."""
    if language in ("c", "cpp", "wgsl", "json"):
        return b"//" in source or b"/*" in source
    if language == "javascript":
        return b"//" in source or b"/*" in source or b"<!--" in source or b"-->" in source or b"#!" in source
    if language in ("python", "toml", "yaml", "bash", "hash", "powershell"):
        return b"#" in source
    if language == "css":
        return b"/*" in source or b"//" in source
    return True


def _comment_spans_from_root(language, source, root, workflow=False):
    spans = [(node.start_byte, node.end_byte) for node in captures(
        language, COMMENT_NODES.get(language, "(comment) @comment"), root, "comment",
    )]
    if language == "html":
        for tag, embedded in (("script", "javascript"), ("style", "css")):
            pattern = f"({tag}_element (raw_text) @body)"
            for body in captures(language, pattern, root, "body"):
                start = body.parent.child_by_field_name("start_tag") or body.parent.named_children[0]
                type_attribute = re.search(rb'''\btype\s*=\s*['"]([^'"]+)['"]''', start.text, re.I)
                types = (b"module", b"text/javascript", b"application/javascript") if tag == "script" else (b"text/css",)
                if type_attribute is None or type_attribute[1].lower() in types:
                    spans.extend((body.start_byte + a, body.start_byte + b) for a, b in comment_spans(embedded, body.text))
    if workflow:
        spans.extend(workflow_comments(root, source))
    return sorted(spans)


def comment_spans(language, source, workflow=False):
    if not has_possible_comment(language, source):
        return []
    if language in ("hash", "nsis"):
        pattern = HASH_COMMENT if language == "hash" else NSIS_TOKEN
        return [match.span(1) for match in pattern.finditer(source) if match[1] is not None]

    root = parser_for(language).parse(source).root_node
    return _comment_spans_from_root(language, source, root, workflow=workflow)


def yaml_value(mapping, key):
    if mapping is None:
        return None
    for pair in mapping.named_children:
        name = pair.child_by_field_name("key")
        if name is not None and name.text.strip(b"'\"") == key:
            value = pair.child_by_field_name("value")
            return next((node for node in value.named_children if node.type != "comment"), None) if value is not None else None
    return None


def workflow_comments(root, source):
    def default_shell(mapping):
        return yaml_value(yaml_value(yaml_value(mapping, b"defaults"), b"run"), b"shell")

    top = "(document (block_node (block_mapping) @workflow))"
    steps = "(block_sequence_item (block_node (block_mapping) @step))"
    for workflow in captures("yaml", top, root, "workflow"):
        jobs = yaml_value(workflow, b"jobs")
        if jobs is None:
            continue
        for pair in jobs.named_children:
            value = pair.child_by_field_name("value")
            if value is None or not value.named_children:
                continue
            job = value.named_children[0]
            sequence = yaml_value(job, b"steps")
            if sequence is None or sequence.type != "block_sequence":
                continue
            runner = yaml_value(job, b"runs-on")
            default = "powershell" if runner is not None and b"windows" in runner.text.lower() else "bash"
            for step in captures("yaml", steps, sequence, "step"):
                scalar = yaml_value(step, b"run")
                if scalar is None or scalar.type != "block_scalar":
                    continue
                shell = yaml_value(step, b"shell") or default_shell(job) or default_shell(workflow)
                command = shell.text.strip(b"'\"").split() if shell is not None else []
                language = SHELLS.get(command[0], default) if command else default
                yield from script_comments(language, source, scalar)


def script_comments(language, source, scalar):
    start = source.find(b"\n", scalar.start_byte, scalar.end_byte) + 1
    if start == 0:
        return
    lines = source[start:scalar.end_byte].splitlines(keepends=True)
    indent = min((len(line) - len(line.lstrip(b" ")) for line in lines if line.strip()), default=0)
    script, source_offsets, script_offsets = [], [], []
    source_offset, script_offset = start, 0
    for line in lines:
        prefix = min(indent, len(line) - len(line.lstrip(b" ")))
        script.append(line[prefix:])
        source_offsets.append(source_offset + prefix)
        script_offsets.append(script_offset)
        source_offset += len(line)
        script_offset += len(line) - prefix
    script_text = re.sub(rb"\$\{\{[^\r\n]*?\}\}", lambda match: b"x" * len(match[0]), b"".join(script))
    for begin, end in comment_spans(language, script_text):
        first = bisect_right(script_offsets, begin) - 1
        last = bisect_right(script_offsets, end - 1) - 1
        yield source_offsets[first] + begin - script_offsets[first], source_offsets[last] + end - script_offsets[last]


def exempt(name, start, comment, source=b""):
    if start == 0 and comment.startswith(b"#!/") and language_of(name) in ("bash", "python"):
        return True
    if start == 0 and name.endswith(".ps1") and re.match(rb"<#[ \t]*\n[ \t]*\.SYNOPSIS[ \t]*\n", comment, re.I):
        return True
    if name.endswith(".S") and PREPROCESSOR.match(comment):
        return True
    if re.fullmatch(rb"// quarantine: #[1-9][0-9]* \S.*", comment):
        following = source[start + len(comment):].lstrip(b"\r\n").split(b"\n", 1)[0]
        return bool(re.search(r"\.test\.[cm]?js$", name)) and b"test.skip(" in following
    if name.startswith(".github/workflows/") and re.fullmatch(rb"# v\d+(?:\.\d+)*", comment):
        line = source[source.rfind(b"\n", 0, start) + 1:start]
        return bool(re.fullmatch(rb"\s*(?:- )?uses: [\w.-]+/[\w./-]+@[0-9a-f]{40}\s+", line))
    return bool(re.fullmatch(rb"(?:#|//|/\*)\s*SPDX-License-Identifier: [\w.+() -]+(?:\*/)?", comment))


def _raw_comment_spans(language, source, workflow=False):
    if not has_possible_comment(language, source):
        return []
    if language in ("hash", "nsis"):
        pattern = HASH_COMMENT if language == "hash" else NSIS_TOKEN
        return [match.span(1) for match in pattern.finditer(source) if match[1] is not None]
    root = parser_for(language).parse(source).root_node
    return _comment_spans_from_root(language, source, root, workflow=workflow)


def comments(name, source):
    language = language_of(name)
    if language is None:
        return []
    workflow = name.startswith(".github/workflows/") and language == "yaml"
    spans = _raw_comment_spans(language, source, workflow=workflow)
    return [(a, b) for a, b in spans if not exempt(name, a, source[a:b], source)]


def added_comments(name, before, after, old_name=None):
    after_spans = comments(name, after)
    if not after_spans:
        return
    previous = Counter(before[a:b] for a, b in comments(old_name or name, before))
    for start, end in after_spans:
        body = after[start:end]
        if previous[body]:
            previous[body] -= 1
        else:
            yield after.count(b"\n", 0, start) + 1


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout


def paths(*args):
    return git(*args).decode("utf-8").rstrip("\0").split("\0")


def changes(base):
    snapshot = check_support.load_ci_snapshot(ROOT)
    if snapshot and snapshot.get("ratchet_base") == base and "name_status_M" in snapshot:
        changed = {}
        for status, old, name in snapshot["name_status_M"]:
            if status[0] in "ACMRT":
                changed[name] = old if status[0] in "MRT" and language_of(old) else None
        for name in snapshot.get("untracked", ()):
            changed.setdefault(name, None)
        return sorted(changed.items())
    fields = iter(paths("diff", "--name-status", "-z", "-M", "--diff-filter=ACMRT", base, "--"))
    changed = {}
    for status in filter(None, fields):
        old = next(fields)
        name = next(fields) if status[0] in "RC" else old
        changed[name] = old if status[0] in "MRT" and language_of(old) else None
    for name in filter(None, paths("ls-files", "--others", "--exclude-standard", "-z")):
        changed.setdefault(name, None)
    return sorted(changed.items())


def read_source(name):
    return (ROOT / name).read_bytes().replace(b"\r\n", b"\n")


def _extract_spans_cached(entries, cache_store):
    """Resolve non-exempt comment spans for `[(key, name, source), ...]` using the content cache."""
    results = {}
    by_ns = defaultdict(list)
    for key, name, source in entries:
        language = language_of(name)
        if language is None or not has_possible_comment(language, source):
            results[key] = []
            continue
        workflow = name.startswith(".github/workflows/") and language == "yaml"
        digest = check_support.content_digest(source)
        ns = f"comments:{SCRIPT_DIGEST}:{language}:{int(workflow)}"
        by_ns[(ns, language, workflow)].append((key, name, source, digest))
    for (ns, language, workflow), items in by_ns.items():
        cached = cache_store.get_many(ns, [item[3] for item in items])
        misses = {}
        for _, _, source, digest in items:
            if digest not in cached and digest not in misses:
                misses[digest] = source
        if misses:
            miss_list = list(misses.items())
            if len(miss_list) >= 4:
                workers = max(1, min(len(miss_list), os.cpu_count() or 1))
                with ThreadPoolExecutor(max_workers=workers) as pool:
                    computed = list(pool.map(
                        lambda pair: (pair[0], _raw_comment_spans(language, pair[1], workflow=workflow)),
                        miss_list,
                    ))
            else:
                computed = [(d, _raw_comment_spans(language, s, workflow=workflow)) for d, s in miss_list]
            new_entries = {d: [[a, b] for a, b in spans] for d, spans in computed}
            cache_store.put_many(ns, new_entries)
            cached.update(new_entries)
        for key, name, source, digest in items:
            raw = cached.get(digest, ())
            results[key] = [(a, b) for a, b in raw if not exempt(name, a, source[a:b], source)]
    return results


def check(base):
    failed = False
    eligible = [(name, old) for name, old in changes(base) if language_of(name)]
    after_sources = {name: read_source(name) for name, _ in eligible}
    with check_support.CheckCache(ROOT) as cache_store:
        after_spans = _extract_spans_cached([(name, name, after_sources[name]) for name, _ in eligible], cache_store)
        need_before = [(name, old) for name, old in eligible if after_spans.get(name) and old is not None]
        before_sources = {}
        before_spans = {}
        if need_before:
            blobs = check_support.git_cat_batch(ROOT, [f"{base}:{old}" for _, old in need_before])
            before_entries = []
            for name, old in need_before:
                raw = blobs.get(f"{base}:{old}")
                src = raw.replace(b"\r\n", b"\n") if raw is not None else b""
                before_sources[name] = src
                before_entries.append((name, old, src))
            before_spans = _extract_spans_cached(before_entries, cache_store)
    for name, old in eligible:
        spans = after_spans.get(name)
        if not spans:
            continue
        after = after_sources[name]
        before = before_sources.get(name, b"")
        previous = Counter(before[a:b] for a, b in before_spans.get(name, ()))
        for start, end in spans:
            body = after[start:end]
            if previous[body]:
                previous[body] -= 1
            else:
                line = after.count(b"\n", 0, start) + 1
                print(f"{name}:{line}: new comment. Remove it or record the decision in docs/adr/.")
                failed = True
    return int(failed)


def comment_lines(source, spans):
    lines = set()
    chunks = []
    previous = line = 0
    for start, end in spans:
        code = source[previous:start]
        line += code.count(b"\n")
        height = source.count(b"\n", start, end)
        lines.update(range(line, line + height + int(source[end - 1] != 10)))
        chunks.extend((code, b"\n" * height))
        line += height
        previous = end
    chunks.append(source[previous:])
    stripped = b"".join(chunks).split(b"\n")
    return len(lines), sum(not stripped[line].strip() for line in lines)


def inventory(show, selected):
    totals = defaultdict(Counter)
    names = paths("ls-files", "--cached", "--others", "--exclude-standard", "-z", "--", *selected)
    for name in sorted(set(names) - {""}):
        if not language_of(name) or not (ROOT / name).is_file():
            continue
        source = read_source(name)
        spans = comments(name, source)
        if show:
            for start, end in spans:
                line = source.count(b"\n", 0, start) + 1
                print(f"{name}:{line}: {source[start:end].decode('utf-8', errors='replace')!a}")
        touched, standalone = comment_lines(source, spans)
        totals[language_of(name)].update(files=1, comments=len(spans), lines=touched, standalone=standalone)
    if not show:
        print(f"{'Language':<15} {'Files':>6} {'Comments':>9} {'Lines':>9} {'Comment-only':>13}")
        for language, counts in sorted(totals.items()) + [("Total", sum(totals.values(), Counter()))]:
            print(f"{language:<15} {counts['files']:>6} {counts['comments']:>9} {counts['lines']:>9} {counts['standalone']:>13}")
    return 0


def main():
    parser = argparse.ArgumentParser(description="Ban new source comments and inventory existing ones.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--against", metavar="REF", help="refuse new comments since REF (without options: since origin/main)")
    mode.add_argument("--count", action="store_true", help="count comment tokens and physical lines")
    mode.add_argument("--list", action="store_true", help="list comments with their file and line")
    parser.add_argument("paths", nargs="*", metavar="PATH", help="limit inventory to Git pathspecs")
    args = parser.parse_args()
    if args.against is None and not (args.count or args.list):
        args.against = "origin/main"
    if args.against is not None and args.paths:
        parser.error("paths only apply to --count and --list")
    try:
        return check(args.against) if args.against is not None else inventory(args.list, args.paths)
    except subprocess.CalledProcessError as error:
        print(error.stderr.decode("utf-8", errors="replace"), file=sys.stderr, end="")
        return 1


if __name__ == "__main__":
    sys.exit(main())
