"""Refuse new instances of code patterns review keeps finding (Python 3.11+).

usage: python tools/check-patterns.py --against REF [--head REV]
       python tools/check-patterns.py --count [--head REV]

Rules, over first-party files (vendor/ is not read):
- test-clock: test code that sleeps or reads the wall clock. Rust `thread::sleep`, `Instant::now`
  and `SystemTime::now` in test code; `setTimeout` or `setInterval` in a JS or TS `*.test.*`
  file; `Start-Sleep` or `::Sleep(` in a PowerShell `*.tests.ps1` file.
- box-leak: `Box::leak` in Rust code outside tests.
- debug-hash: a Rust hash or digest fed with `Debug` output, outside tests: a `format!`,
  `format_args!`, `write!` or `writeln!` with a `{:?}` placeholder inside the arguments of a
  hashing call (`hash*(`, `digest*(`, a hasher's `update` or `write`, or any call handed `&mut`
  a hasher, along a chain of a hasher's calls), heading a method chain that calls `hash`, alone
  or in a tuple or array, or writing to a hasher. An error message (`map_err`, `expect`, ...)
  is not hashed input. Debug output is not an identity.
- test-support-branch: `cfg!` checks of `test-support` and `#[cfg]` predicates that negate it,
  outside test and fixture code in `crates/`.

Test code is a `tests/` target, an item under a test-only `cfg` or `#[test]`, or a file the
crate's targets reach only through such items (`mod` declarations, `#[path]` included). Files
no target reaches are not test code.

Most of the tree predates these rules, so `--against REF` compares, per file that REV (default:
the working tree, untracked files included) changes or adds against its merge base with REF,
each rule's count with the same file at the merge base (at its old name when renamed). It fails
when any file has more, and names the matches on lines the change added. `--count` prints each
rule's total at REV. Comments and string contents are never read as Rust code. Exits 1 on any
failure.
"""
import argparse
import difflib
import re
import subprocess
import sys
import tomllib
from functools import cache
from pathlib import Path, PurePosixPath

_TOOLS = str(Path(__file__).resolve().parent)
if _TOOLS not in sys.path:
    sys.path.insert(0, _TOOLS)
import check_support

ROOT = Path(__file__).resolve().parents[1]
SCRIPT_DIGEST = check_support.script_digest(__file__)
RULES = ("test-clock", "box-leak", "debug-hash", "test-support-branch", "local-contrast-ink", "local-tick-engine", "family-locale-string", "family-measure-text-loop", "family-hand-percent", "family-at-least-wording", "family-private-art-cache", "widget-stored-option")
RULE_HINTS = {
    "local-contrast-ink": "use contrastInkForFill from ui/src/draw/kit.ts",
    "local-tick-engine": "use computeTimeAxisTicks from ui/src/draw/kit.ts or linearTicks from ui/src/charts/valueAxis.ts",
    "family-locale-string": "use formatScalar, formatCompactScalar, or formatValueState from ui/src/families/valueFormat.ts",
    "family-measure-text-loop": "use textWidth or measureCanvasText from ui/src/charts/textWidth.ts, or fitLabelWidth / fitLabel from ui/src/charts/labels.ts",
    "family-hand-percent": "use formatShare, formatProgress, or formatRecordedPercent from ui/src/families/valueFormat.ts",
    "family-at-least-wording": "show the figure with the partial mark and a plain missing reason; never print 'at least', '≥', or '+ means'",
    "family-private-art-cache": "use resolveCachedArt, toArtSlotState, and toFlagSlotState from ui/src/families/art/adapters.ts, and collectArtUrls from ui/src/families/art/provider.ts",
    "widget-stored-option": "read the options the host hands the view (props.options), or widgetViewOptions from ui/src/widgets/manifest.ts, and write through props.setOption",
}
JS_TEST = re.compile(r"\.test\.(?:ts|tsx|mts|js|mjs|cjs)$")
TS_FIXTURE = re.compile(r"\.fixtures?\.tsx?$")
FAMILY_OR_WIDGET_TS = re.compile(r"^ui/src/(?:families|widgets)/.+\.tsx?$")
WIDGET_TS = re.compile(r"^ui/src/widgets/.+\.tsx?$")
OPTION_MAPPING_MODULE = "ui/src/widgets/manifest.ts"
STORED_OPTION_READ = re.compile(r"\b(?:widget|spec)\s*\??\.\s*options\s*(?:\?\.\s*\[|\?\.\s*[A-Za-z_$]|\[|\.\s*[A-Za-z_$])|\bresolveOptions\s*\(")
TS_FN_RHS = r"(?:async\s+)?(?:function\b|\([^)]*\)\s*(?::[^=]+)?=>|[A-Za-z_$]\w*\s*=>)"
AT_LEAST_STRING = re.compile(r"\bat\s+least\b|\u2265|\\u2265|\+\s*means\b", re.IGNORECASE)
AT_LEAST_JSX = re.compile(r"\bat\s+least\b|\u2265|\+\s*means\b", re.IGNORECASE)
LOCAL_CONTRAST_INK = re.compile(
    rf"\b(?:function\s+(?:inkOn|contrastInk|relativeLuminance|readableText)\w*|(?:const|let)\s+(?:inkOn|contrastInk|relativeLuminance|readableText)\w*\s*=\s*{TS_FN_RHS}|\breadableText\s*\()"
)
LOCAL_TICK_ENGINE = re.compile(
    rf"\b(?:function\s+(?:compute\w*Ticks|nice\w*Ticks|linearTicks|timeAxisTicks|axisTicks|ticksForStep)\w*|(?:const|let)\s+(?:compute\w*Ticks|nice\w*Ticks|linearTicks|timeAxisTicks|axisTicks|ticksForStep)\w*\s*=\s*{TS_FN_RHS})"
)
FAMILY_LOCALE_CODE = re.compile(r"""\.toLocaleString\s*\(|\.toFixed\s*\(|\bnew\s+Intl\.NumberFormat\s*\(""")
FAMILY_LOCALE_IMPORT = re.compile(r"""from\s+['"][^'"]*charts/numberFormat(?:\.ts)?['"]""")
TS_REGEX_PRECEDING_KEYWORDS = frozenset({
    "return", "throw", "case", "delete", "void", "typeof", "yield", "await",
    "in", "instanceof", "of", "new", "else", "do", "export", "default",
    "extends", "as", "satisfies",
})
STYLE_ATTR_OPEN = re.compile(r"""(?<![.\w$])style\s*=\s*$""")
CSS_PROPS_DECL = re.compile(r""":\s*(?:React\.)?CSSProperties\s*=\s*$""")
CSS_PROPS_SUFFIX = re.compile(r"""\s*(?:satisfies|as)\s+(?:React\.)?CSSProperties\b""")
DOM_STYLE_ASSIGN = re.compile(r"""\.style\.[A-Za-z_$]\w*\s*=\s*$""")
DOM_STYLE_SET_PROP = re.compile(r"""\.style\.setProperty\s*$""")
LOCAL_VAR_ASSIGN = re.compile(r"""\b(?:const|let)\s+([A-Za-z_$]\w*)\s*(?::\s*(?:[^=;]|=>)+)?=\s*$""")
EXPORTED_VAR_ASSIGN = re.compile(r"""\bexport\s+(?:const|let)\s+[A-Za-z_$]\w*\s*(?::\s*(?:[^=;]|=>)+)?=\s*$""")
CSS_PERCENT_FN_OPEN = re.compile(
    r"""\b(?:rgb|rgba|hsl|hsla|oklch|oklab|lch|lab|color-mix|linear-gradient|radial-gradient|conic-gradient|translate[XY]?|scale[XY]?)\("""
)
HAND_PERCENT_CONCAT = re.compile(
    r"""[A-Za-z0-9_$)\]]\s*\+\s*['"`]"""
)
TEMPLATE_PERCENT_SUFFIX = re.compile(r"""\s*%""")
FAMILY_PRIVATE_ART_CACHE = re.compile(
    rf"\.stateOfUrl\s*\(|\b(?:function\s+(?:resolve(?:Art|Flag)State|collect(?:Visible)?(?:Cell)?Icons)\b|(?:const|let)\s+(?:resolve(?:Art|Flag)State|collect(?:Visible)?(?:Cell)?Icons)\s*=\s*{TS_FN_RHS})"
)
TS_LOOP_HEAD = re.compile(r"\b(?:for|while)\s*\(|\bdo\s*\{|\.(?:forEach|map|reduce|flatMap|filter|some|every)\s*\(")
TS_MEASURE_TEXT = re.compile(r"\.measureText\s*\(")
TS_MEASURE_BOX_METRIC = re.compile(r"\s*\.\s*(?:actual|font)BoundingBox(?:Ascent|Descent)\b")
PS_TEST = re.compile(r"\.tests\.ps1$", re.IGNORECASE)
JS_CLOCK = re.compile(r"\bset(?:Timeout|Interval)\s*\(")
PS_CLOCK = re.compile(r"\bStart-Sleep\b|::Sleep\s*\(", re.IGNORECASE)
RUST_CLOCK = re.compile(r"\bthread\s*::\s*sleep\b|\bInstant\s*::\s*now\b|\bSystemTime\s*::\s*now\b")
RUST_LEAK = re.compile(r"\bBox\s*(?:::\s*<[^;{}]*?>\s*)?::\s*leak\b")
FORMAT_MACRO = re.compile(r"\b(?:format|format_args|write|writeln)!\s*[(\[{]")
DEBUG_PLACEHOLDER = re.compile(r"(?<!\{)\{[^{}:]*:[^{}]*\?\}")
HASHER = r"\w*(?:hash|digest|sha\d*|blake\d*|xxh\w*|fnv|crc\d*)\w*"
HASHER_WORD = re.compile(r"(?:hash|digest|sha\d*|blake\d*|xxh\w*|fnv|crc\d*)\w*", re.IGNORECASE)
HASHER_CALL_TAIL = re.compile(r"\s*(?:\.\s*(?:update|write\w*|chain\w*)|::\s*new)\s*\(", re.IGNORECASE)
OPEN_PAREN_TAIL = re.compile(r"\s*\(")
FN_PREFIX = re.compile(r"(?<![\w.])fn\s+$", re.IGNORECASE)
DOT_PREFIX = re.compile(r"\.\s*$")
HASHER_ARGUMENT = re.compile(rf"&\s*mut\s+(?:self\s*\.\s*)?{HASHER}\b", re.IGNORECASE)
WRITE_TO_HASHER = re.compile(rf"\b(?:write|writeln)!\s*\(\s*(?:&\s*mut\s+)?(?:self\s*\.\s*)?{HASHER}\s*,", re.IGNORECASE)
HASHER_METHOD = re.compile(r"update|write\w*|chain\w*")
DIAGNOSTIC_CALLS = {"map_err", "ok_or_else", "with_context", "context", "expect"}
CHAIN_LINK = re.compile(r"\s*(?:\?|\.\s*(\w+)\s*(?:::\s*<[^()]*?>\s*)?\()")
TOKEN = check_support.RUST_TOKEN
BLOCK = check_support.RUST_BLOCK
STRING_END = check_support.RUST_STRING_END
ATTRIBUTE = re.compile(r"#\s*(!?)\s*\[")
INNER_ATTR_HINT = re.compile(r"#\s*!\s*\[")
MOD_WORD = re.compile(r"\bmod\b")
MOD_SEMI_HINT = re.compile(r"\bmod\s+(?:r#)?\w+\s*(?:;|//|/\*)")
ITEM_END_PLAIN = re.compile(r"[()\[\]{};]")
ITEM_END_GENERIC = re.compile(r"[()\[\]{};<>]")
CFG_ATTR_FULL = re.compile(r"cfg\s*\((.*)\)", re.DOTALL)
TEST_ATTR_FULL = re.compile(r"(?:\w+\s*::\s*)*test")
CFG_FEATURE_PRED = re.compile(r'feature\s*=\s*"([^"]+)"')
CFG_CALL_PRED = re.compile(r"(all|any|not)\s*\((.*)\)", re.DOTALL)
CFG_GATE = re.compile(r"\bcfg\s*!\s*([([{])|#\s*!?\s*\[\s*cfg\s*\(")
CFG_NOT = re.compile(r"\bnot\s*\(")
CFG_FEATURE = re.compile(r'\bfeature\s*=\s*(?:r#*)?"(\s*)"#*')
STRINGIFY = re.compile(r"\bstringify\s*!\s*[(\[{]")
TEST_ITEM = re.compile(
    r'(?:pub\s*(?:\([^)]*\)\s*)?)?'
    r'(?:(?:const|async|unsafe|safe|extern(?:\s*"\s*")?)\s+)*'
    r'(?:(?:fn|mod|trait|enum|struct)\s+(?:r#)?\w+|impl\b)'
)
MOD_DECLARATION = re.compile(r"\bmod\s+(?:r#)?(\w+)\s*([;{])")
PATH_START = re.compile(r'#\s*\[\s*path\s*=\s*"')


def mask(text):
    """The Rust text with comments and the insides of string and char literals blanked, newlines
    and length kept, so what is left is code."""
    return check_support.mask_rust(text)


def closing(code, start, opening="(", close=")"):
    """The index after the bracket that closes the one at `start`."""
    depth = 0
    find = code.find
    pos = start
    length = len(code)
    while pos < length:
        nxt_close = find(close, pos)
        if nxt_close < 0:
            return length
        nxt_open = find(opening, pos, nxt_close)
        if nxt_open >= 0:
            depth += 1
            pos = nxt_open + 1
        else:
            depth -= 1
            if not depth:
                return nxt_close + 1
            pos = nxt_close + 1
    return length


def delimiter_end(code, start):
    opening = code[start]
    return closing(code, start, opening, {"(": ")", "[": "]", "{": "}"}[opening])


def mask_stringify(code):
    """Blank the token trees that stringify turns into text, preserving offsets and lines."""
    if "stringify" not in code:
        return code
    chunks, at = [], 0
    for macro in STRINGIFY.finditer(code):
        if macro.start() < at:
            continue
        end = delimiter_end(code, macro.end() - 1)
        chunks += [code[at:macro.end()], check_support.blank_keep_newlines(code[macro.end():end - 1])]
        at = end - 1
    if not chunks:
        return code
    chunks.append(code[at:])
    return "".join(chunks)


def cfg_value(predicate, test_features=("test-support",)):
    """Whether a `cfg` predicate holds in a build that is not a test and has no `test-support`
    feature: True, False, or None when other configuration decides it."""
    predicate = predicate.strip()
    if predicate == "test":
        return False
    feature = CFG_FEATURE_PRED.fullmatch(predicate)
    if feature and feature.group(1) in test_features:
        return False
    call = CFG_CALL_PRED.fullmatch(predicate)
    if not call:
        return None
    parts, depth, begun = [], 0, 0
    body = call.group(2)
    for index, char in enumerate(body):
        depth += char == "("
        depth -= char == ")"
        if char == "," and not depth:
            parts.append(body[begun:index])
            begun = index + 1
    parts = [part for part in [*parts, body[begun:]] if part.strip()]
    values = [cfg_value(part, test_features) for part in parts]
    if call.group(1) == "not":
        return None if values[0] is None else not values[0]
    if call.group(1) == "all":
        return False if False in values else None if None in values else True
    return True if True in values else None if None in values else False


def item_end(code, at, *, skip_generics=False):
    """The end of the item starting at `at`, after its attributes: its `;` or closing brace. A
    field, an argument or a field of a literal ends where the block or list around it closes."""
    depth, angles = 0, 0
    search = ITEM_END_GENERIC.search if skip_generics else ITEM_END_PLAIN.search
    pos = at
    length = len(code)
    while (found := search(code, pos)) is not None:
        index = found.start()
        char = found.group()
        if char in "([":
            depth += 1
        elif not depth and char in ")]}":
            return index
        elif char in ")]":
            depth -= 1
        elif skip_generics and not depth and char == "<":
            angles += 1
        elif angles and not depth and char == ">" and code[index - 1] != "-":
            angles -= 1
        elif not depth and char == ";":
            return index + 1
        elif not depth and char == "{":
            end = closing(code, index, "{", "}")
            if not angles:
                return end
            pos = end
            continue
        pos = index + 1
    return length


def test_support_features(text, code, start, end, test_features=("test-support",)):
    return (feature for feature in CFG_FEATURE.finditer(code, start, end)
            if text[feature.start(1):feature.end(1)] in test_features)


def cfg_attribute_text(text, code, start, end, test_features=("test-support",)):
    """Read the attribute with comments and unrelated literal contents still masked."""
    parts, at = [], start
    for feature in test_support_features(text, code, start, end, test_features):
        parts += [code[at:feature.start()], f'feature = "{text[feature.start(1):feature.end(1)]}"']
        at = feature.end()
    parts.append(code[at:end])
    return "".join(parts)


def test_spans(text, code, *, branch_rule=False, test_features=("test-support",)):
    """Test-only spans and whether the whole file is test code. The branch rule groups outer
    attributes and extends spans past them only when it recognizes the item boundary."""
    if "#" not in code or ("cfg" not in code and "test" not in code):
        return [], False
    spans, whole = [], False
    group_start, previous_end, previous_inner = 0, 0, None
    for found in ATTRIBUTE.finditer(code):
        end = closing(code, found.end() - 1, "[", "]")
        if branch_rule:
            if found.start() < previous_end:
                continue
            if found.group(1) != previous_inner or found.start() != skip_space(code, previous_end):
                group_start = found.start()
            previous_inner = found.group(1)
            previous_end = end
            inside = cfg_attribute_text(text, code, found.end(), end - 1, test_features).strip()
        else:
            group_start = found.start()
            inside = text[found.end():end - 1].strip()
        cfg = CFG_ATTR_FULL.fullmatch(inside)
        test_only = (cfg and cfg_value(cfg.group(1), test_features) is False) or TEST_ATTR_FULL.fullmatch(inside)
        if not test_only:
            continue
        if found.group(1):
            if cfg:
                block = enclosing_block(code, found.start())
                if block is None:
                    whole = True
                else:
                    spans.append(block)
            continue
        at = end
        while (more := ATTRIBUTE.match(code, skip_space(code, at))) and not more.group(1):
            at = closing(code, more.end() - 1, "[", "]")
        if not branch_rule or TEST_ITEM.match(code, skip_space(code, at)):
            at = item_end(code, at, skip_generics=branch_rule)
        spans.append((group_start, at))
    return spans, whole


def enclosing_block(code, offset):
    """The (start, end) span of the innermost braces around `offset`, or None at the top level."""
    depth = 0
    for index in range(offset - 1, -1, -1):
        if code[index] == "}":
            depth += 1
        elif code[index] == "{":
            if not depth:
                return index, closing(code, index, "{", "}")
            depth -= 1
    return None


def path_attribute(text, code, start, end):
    """The file a `#[path = ".."]` attribute between `start` and `end` names, or None. The
    attribute is found in code, so a comment that quotes one is not read."""
    found = PATH_START.search(code, start, end)
    if found is None:
        return None
    rest = STRING_END.match(text, found.end())
    return text[found.end():rest.end() - 1] if rest else None


def attribute_start(code, offset):
    """Where the attributes and visibility of the item starting at `offset` begin."""
    return max(code.rfind(mark, 0, offset) for mark in ";{}") + 1


def skip_space(code, at):
    while at < len(code) and code[at].isspace():
        at += 1
    return at


def within(spans, offset):
    return any(start <= offset < end for start, end in spans)


class Revision:
    """Files at a Git revision, or in the working tree when `rev` is None."""

    TEST_FEATURES = ("test-support",)

    def __init__(self, rev, *, shared=None, fallback=None, unchanged=None, disk_cache=None):
        self.rev = rev
        self.batch = None
        self._preloaded = {}
        self._crate_files = None
        self._shared = shared if shared is not None else {}
        self._fallback = fallback
        self._unchanged = unchanged
        self._disk_cache = disk_cache
        self._mod_cache = {}
        self._mod_dirty = {}

    def prefetch(self, names):
        """Fetch many files at once for a Git revision so subsequent `text()` calls hit memory."""
        if self.rev is None:
            return
        unchanged = self._unchanged
        missing = [
            name for name in dict.fromkeys(names)
            if name not in self._preloaded and (unchanged is None or name not in unchanged)
        ]
        if not missing:
            return
        specs = [f"{self.rev}:{name}" for name in missing]
        blobs = check_support.git_cat_batch(ROOT, specs)
        for name, spec in zip(missing, specs):
            raw = blobs.get(spec)
            self._preloaded[name] = None if raw is None else raw.decode("utf-8", errors="replace")

    @cache
    def text(self, name):
        if self.rev is None:
            path = ROOT / name
            return path.read_text(encoding="utf-8", errors="replace") if path.is_file() else None
        if self._fallback is not None and self._unchanged is not None and name in self._unchanged:
            return self._fallback.text(name)
        if name in self._preloaded:
            return self._preloaded[name]
        if self.batch is None:
            self.batch = subprocess.Popen(["git", "cat-file", "--batch"], cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.batch.stdin.write(f"{self.rev}:{name}\n".encode())
        self.batch.stdin.flush()
        header = self.batch.stdout.readline().split()
        if len(header) != 3 or header[1] != b"blob":
            return None
        data = self.batch.stdout.read(int(header[2]))
        self.batch.stdout.read(1)
        return data.decode("utf-8", errors="replace")

    @cache
    def code(self, name, branch_rule=False):
        if branch_rule:
            code = self.code(name, False)
            return None if code is None else mask_stringify(code)
        text = self.text(name)
        if text is None:
            return None
        key = ("code", hash(text), len(text))
        cached = self._shared.get(key)
        if cached is not None and cached[0] == text:
            return cached[1]
        masked = mask(text)
        self._shared[key] = (text, masked)
        return masked

    @cache
    def spans(self, name, branch_rule=False):
        code = self.code(name, branch_rule)
        if code is None:
            return ([], False)
        text = self.text(name)
        key = ("spans", branch_rule, self.TEST_FEATURES, hash(text), len(text))
        cached = self._shared.get(key)
        if cached is not None and cached[0] == text:
            return cached[1]
        result = test_spans(text, code, branch_rule=branch_rule, test_features=self.TEST_FEATURES)
        self._shared[key] = (text, result)
        return result

    def prime_mod_cache(self, names):
        """Batch-load cached mod topology entries for `names` from `self._disk_cache`."""
        if self._disk_cache is None or not names:
            return
        ns = f"patterns_mod:{SCRIPT_DIGEST}:{','.join(self.TEST_FEATURES)}"
        digests = []
        for name in names:
            text = self.text(name)
            if not text:
                continue
            if ("mod " not in text and "mod\n" not in text and "mod\t" not in text and "mod\r" not in text) and ("cfg" not in text or INNER_ATTR_HINT.search(text) is None):
                continue
            digest = check_support.content_digest(text)
            if digest not in self._mod_cache:
                digests.append(digest)
        if digests:
            self._mod_cache.update(self._disk_cache.get_many(ns, digests))

    def flush_mod_cache(self):
        if self._disk_cache is not None and self._mod_dirty:
            ns = f"patterns_mod:{SCRIPT_DIGEST}:{','.join(self.TEST_FEATURES)}"
            self._disk_cache.put_many(ns, self._mod_dirty)
            self._mod_dirty.clear()

    def _file_mod_info(self, name):
        """Return `(whole_f, whole_t, decls_f, decls_t)` for `name`, using disk/shared cache."""
        text = self.text(name)
        if not text:
            return (False, False, (), ())
        has_mod = "mod " in text or "mod\n" in text or "mod\t" in text or "mod\r" in text
        has_inner = "cfg" in text and INNER_ATTR_HINT.search(text) is not None
        if not has_mod and not has_inner:
            return (False, False, (), ())
        skey = ("mod_info", self.TEST_FEATURES, hash(text), len(text))
        cached_mem = self._shared.get(skey)
        if cached_mem is not None and cached_mem[0] == text:
            return cached_mem[1]
        digest = None
        if self._disk_cache is not None:
            digest = check_support.content_digest(text)
            hit = self._mod_cache.get(digest)
            if hit is not None:
                res = (
                    bool(hit[0]),
                    bool(hit[1]),
                    tuple((m, bool(t), g, tuple(n)) for m, t, g, n in hit[2]),
                    tuple((m, bool(t), g, tuple(n)) for m, t, g, n in hit[3]),
                )
                self._shared[skey] = (text, res)
                return res
        whole_f = self.spans(name, False)[1] if has_inner else False
        whole_t = self.spans(name, True)[1] if has_inner else False
        decls_f = self._compute_raw_mod_decls(name, text, False) if has_mod else ()
        if not decls_f:
            decls_t = ()
        elif "stringify" not in text and "cfg" not in text and "test" not in text:
            decls_t = decls_f
        else:
            decls_t = self._compute_raw_mod_decls(name, text, True)
        res = (whole_f, whole_t, decls_f, decls_t)
        self._shared[skey] = (text, res)
        if digest is not None:
            encoded = [
                whole_f,
                whole_t,
                [[m, t, g, list(n)] for m, t, g, n in decls_f],
                [[m, t, g, list(n)] for m, t, g, n in decls_t],
            ]
            self._mod_cache[digest] = encoded
            self._mod_dirty[digest] = encoded
        return res

    def _compute_raw_mod_decls(self, name, text, branch_rule):
        if MOD_SEMI_HINT.search(text) is None:
            return ()
        code = self.code(name, branch_rule)
        if code is None or "mod" not in code:
            return ()
        decls = list(MOD_DECLARATION.finditer(code))
        if not any(found.group(2) == ";" for found in decls):
            return ()
        spans = self.spans(name, branch_rule)[0]
        inline = [(found.group(1), found.start(), closing(code, found.end() - 1, "{", "}")) for found in decls if found.group(2) == "{"]
        entries = []
        for found in decls:
            if found.group(2) != ";":
                continue
            nesting = tuple(module for module, start, end in inline if start < found.start() < end)
            given = path_attribute(text, code, attribute_start(code, found.start()), found.start())
            test = within(spans, found.start())
            entries.append((found.group(1), test, given, nesting))
        return tuple(entries)

    @cache
    def whole_test_file(self, name, branch_rule=False):
        """Whether the file itself carries a top-level test-only `#![cfg(...)]`."""
        info = self._file_mod_info(name)
        return info[1] if branch_rule else info[0]

    @cache
    def _raw_mod_decls(self, name, branch_rule=False):
        """Cached `[(mod_name, is_test, path_attr_or_none, nesting_tuple), ...]` for external `mod` declarations."""
        info = self._file_mod_info(name)
        return info[3] if branch_rule else info[2]

    def _load_crate_files(self):
        if self._crate_files is not None:
            return self._crate_files
        buckets = {}
        if self.rev is None:
            snapshot = check_support.load_ci_snapshot(ROOT)
            if snapshot and "tree" in snapshot:
                listed = snapshot["tree"]
            else:
                listed = subprocess.run(
                    ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "crates"],
                    cwd=ROOT, capture_output=True, text=True, encoding="utf-8",
                ).stdout.split("\0")
                deleted = set(subprocess.run(
                    ["git", "ls-files", "-z", "--deleted", "--", "crates"],
                    cwd=ROOT, capture_output=True, text=True, encoding="utf-8",
                ).stdout.split("\0"))
                listed = [n for n in listed if n and n not in deleted]
        else:
            listed = subprocess.run(
                ["git", "ls-tree", "-r", "-z", "--name-only", self.rev, "--", "crates"],
                cwd=ROOT, capture_output=True, text=True, encoding="utf-8",
            ).stdout.split("\0")
        for name in listed:
            if not name or not name.startswith("crates/"):
                continue
            parts = name.split("/", 2)
            if len(parts) >= 3:
                crate = f"crates/{parts[1]}"
                buckets.setdefault(crate, set()).add(name)
        self._crate_files = {crate: frozenset(names) for crate, names in buckets.items()}
        return self._crate_files

    @cache
    def files(self, crate):
        """The crate's files at the revision, as repository paths."""
        if crate.startswith("crates/") and crate.count("/") == 1:
            return self._load_crate_files().get(crate, frozenset())
        command = ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", crate] if self.rev is None else ["git", "ls-tree", "-r", "-z", "--name-only", self.rev, "--", crate]
        listed = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8").stdout.split("\0")
        return frozenset(name for name in listed if name and (self.rev is not None or (ROOT / name).is_file()))

    @cache
    def _manifest_roots(self, crate):
        manifest_path = f"{crate}/Cargo.toml"
        files = self.files(crate)
        if manifest_path not in files:
            return ()
        manifest_text = self.text(manifest_path)
        if not manifest_text or "path" not in manifest_text or not any(
            marker in manifest_text for marker in ("[lib", "[bin", "[test", "[bench", "[example")
        ):
            return ()
        try:
            manifest = tomllib.loads(manifest_text)
        except tomllib.TOMLDecodeError:
            return ()
        out = []
        for kind in ("lib", "bin", "test", "bench", "example"):
            for target in (lambda value: value if isinstance(value, list) else [value])(manifest.get(kind, [])):
                if isinstance(target, dict) and isinstance(target.get("path"), str):
                    out.append((str(PurePosixPath(*_normal(PurePosixPath(crate, target["path"]).parts))), kind == "test"))
        return tuple(out)

    @cache
    def tests_only(self, crate, branch_rule=False):
        """{Rust file: whether only tests compile it} for each file the crate's targets reach
        through `mod` declarations. A file several declarations reach is test-only when all are."""
        files = self.files(crate)
        roots = {}

        def root(name, test):
            roots[name] = test and roots.get(name, True)

        for target_path, is_test in self._manifest_roots(crate):
            root(target_path, is_test)
        for name in files:
            inner = name[len(crate) + 1:].split("/")
            if not name.endswith(".rs"):
                continue
            if inner in (["src", "lib.rs"], ["src", "main.rs"], ["build.rs"]) or (inner[:2] == ["src", "bin"] and (len(inner) == 3 or inner[3:] == ["main.rs"])):
                root(name, False)
            elif inner[0] in ("tests", "benches", "examples") and (len(inner) == 2 or inner[2:] == ["main.rs"]):
                root(name, inner[0] == "tests")
        state = {name: test for name, test in roots.items() if name in files}
        owner = {name: True for name in state}
        pending = list(state)
        while pending:
            parent = pending.pop()
            parent_children = self.children(parent, owner[parent], branch_rule)
            if not parent_children:
                continue
            parent_whole = state[parent] or self.whole_test_file(parent, branch_rule)
            for child, declared_test, by_path in parent_children:
                if child not in files:
                    continue
                test = parent_whole or declared_test
                owner[child] = owner.get(child, False) or by_path or child.endswith("/mod.rs")
                if child not in state or (state[child] and not test):
                    state[child] = test
                    pending.append(child)
        return state

    def children(self, name, owns_directory, branch_rule=False):
        """[(child file, whether its declaration is test-only, whether `#[path]` names it)] for
        each `mod x;` in the file. A crate root, a `mod.rs` and a file `#[path]` loads own their
        directory; another file's children live in the folder of its name."""
        entries = self._raw_mod_decls(name, branch_rule)
        if not entries:
            return []
        path = PurePosixPath(name)
        here = path.parent if owns_directory else path.parent / path.stem
        out = []
        for mod_name, test, given, nesting in entries:
            if given is not None:
                folder = path.parent if not nesting else here.joinpath(*nesting)
                out.append((str(PurePosixPath(*_normal((folder / given).parts))), test, True))
            else:
                folder = here.joinpath(*nesting)
                out += [(f"{folder}/{mod_name}.rs", test, False), (f"{folder}/{mod_name}/mod.rs", test, False)]
        return out

    @cache
    def test_file(self, name, branch_rule=False):
        """Whether only tests compile the Rust file: anything under a crate's `tests/`, or a file
        its crate's targets reach only through test-only items. A file no target reaches is not
        a test file."""
        parts = PurePosixPath(name).parts
        if len(parts) < 3 or parts[0] != "crates":
            return False
        if parts[2] == "tests":
            return True
        return self.tests_only("/".join(parts[:2]), branch_rule).get(name, False) or self.whole_test_file(name, branch_rule)

    def close(self):
        if self.batch is not None:
            self.batch.communicate()
            self.batch = None


def _normal(parts):
    out = []
    for part in parts:
        if part == "..":
            out.pop()
        elif part != ".":
            out.append(part)
    return out


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def enclosing_parenthesis(code, offset, brackets="("):
    """The index of the innermost unclosed `(` (or other of `brackets`) before `offset`, or None
    when a brace or another bracket encloses it first."""
    depth = 0
    for index in range(offset - 1, -1, -1):
        if code[index] in ")]}":
            depth += 1
        elif code[index] in "([{":
            if not depth:
                return index if code[index] in brackets else None
            depth -= 1
    return None


def called(code, opening):
    """The name of the function or method whose arguments open at `opening`, or ''."""
    end = opening
    while end > 0 and code[end - 1].isspace():
        end -= 1
    start = end
    while start > 0 and (code[start - 1].isalnum() or code[start - 1] == "_"):
        start -= 1
    return code[start:end]


def hashes_on(code, at):
    """Whether a method chain going on from `at` calls `hash`, as in `format!(..).hash(state)`."""
    while (link := CHAIN_LINK.match(code, at)) is not None:
        if link.group(1) is None:
            at = link.end()
            continue
        if link.group(1).lower().startswith("hash"):
            return True
        at = closing(code, link.end() - 1)
    return False


def hashed_regions(code):
    """The (start, end) spans whose contents reach a hash: the arguments of a hashing call, and
    of any call handed `&mut` a hasher."""
    regions = []
    pos = 0
    while (word := HASHER_WORD.search(code, pos)) is not None:
        start, end_word = word.start(), word.end()
        lower = word.group().lower()
        open_paren = None
        if lower.startswith(("hash", "digest")):
            if start == 0 or not (code[start - 1].isalnum() or code[start - 1] in ("_", ".")):
                paren = OPEN_PAREN_TAIL.match(code, end_word)
                if paren is not None:
                    before = code[max(0, start - 16):start]
                    if not FN_PREFIX.search(before):
                        open_paren = paren.end() - 1
            if open_paren is None and DOT_PREFIX.search(code[max(0, start - 16):start]):
                paren = OPEN_PAREN_TAIL.match(code, end_word)
                if paren is not None:
                    open_paren = paren.end() - 1
        if open_paren is None:
            tail = HASHER_CALL_TAIL.match(code, end_word)
            if tail is not None:
                open_paren = tail.end() - 1
        if open_paren is not None:
            end = closing(code, open_paren)
            regions.append((open_paren, end))
            while (link := CHAIN_LINK.match(code, end)) is not None and link.group(1) is not None and HASHER_METHOD.fullmatch(link.group(1)):
                end = closing(code, link.end() - 1)
                regions.append((link.end() - 1, end))
            pos = end
        else:
            pos = end_word
    if "&" in code and "mut" in code:
        for argument in HASHER_ARGUMENT.finditer(code):
            opening = enclosing_parenthesis(code, argument.start())
            if opening is not None:
                regions.append((opening, closing(code, opening)))
    return regions


def debug_hashes(text, code, spans):
    """The offsets of `Debug` format macros outside tests whose output reaches a hash."""
    found, regions = [], None
    for macro in FORMAT_MACRO.finditer(code):
        opening = macro.end() - 1
        if within(spans, macro.start()) or not debug_format(text, code, opening):
            continue
        inner = enclosing_parenthesis(code, macro.start(), "([{")
        while inner is not None and code[inner] == "{":
            inner = enclosing_parenthesis(code, inner, "([{")
        if inner is not None and called(code, inner) in DIAGNOSTIC_CALLS:
            continue
        if regions is None:
            regions = hashed_regions(code)
        if within(regions, macro.start()) or WRITE_TO_HASHER.match(code, macro.start()) or chained_hash(code, macro.start(), opening):
            found.append(macro.start())
    return found


def chained_hash(code, start, opening):
    """Whether the macro's value, or a tuple, array or call holding it, heads a chain that calls
    `hash`, as in `(key, format!(..)).hash(state)`."""
    end = closing(code, opening, code[opening], {"(": ")", "[": "]", "{": "}"}[code[opening]])
    while True:
        if hashes_on(code, end):
            return True
        outer = enclosing_parenthesis(code, start, "([")
        if outer is None:
            return False
        start, end = outer, closing(code, outer, code[outer], ")" if code[outer] == "(" else "]")


def debug_format(text, code, opening):
    """Whether the format string of the macro whose arguments open at `opening` has a Debug
    placeholder."""
    pair = {"(": ")", "[": "]", "{": "}"}[code[opening]]
    literal = code.find('"', opening, closing(code, opening, code[opening], pair))
    if literal < 0:
        return False
    rest = STRING_END.match(text, literal + 1)
    body = text[literal + 1:rest.end() - 1] if rest else text[literal + 1:]
    return bool(DEBUG_PLACEHOLDER.search(body.replace("{{", "")))


def test_support_branches(text, code, spans):
    """Offsets of runtime checks and negated feature gates in production code."""
    for gate in CFG_GATE.finditer(code):
        if within(spans, gate.start()):
            continue
        start = gate.end()
        end = delimiter_end(code, start - 1) - 1
        if gate.group(1):
            if any(test_support_features(text, code, start, end)):
                yield gate.start()
            continue
        for negation in CFG_NOT.finditer(code, start, end):
            negation_end = closing(code, negation.end() - 1) - 1
            if any(test_support_features(text, code, negation.end(), negation_end)):
                yield gate.start()
                break


def _rust_file_facts(text, revision, name):
    """Per-file Rust rule line numbers split by whether the file is test-only, pure in file content."""
    may_clock = "sleep" in text or "Instant" in text or "SystemTime" in text
    may_leak = "Box" in text and "leak" in text
    may_debug_hash = "?" in text and ("format" in text or "write" in text)
    may_ts_branch = "test-support" in text
    if not (may_clock or may_leak or may_debug_hash or may_ts_branch):
        return None
    clock_all = []
    clock_spans = []
    leak_prod = []
    debug_prod = []
    ts_branch_prod = []
    if may_clock or may_leak or may_debug_hash:
        code = revision.code(name, False)
        clock_hits = list(RUST_CLOCK.finditer(code)) if may_clock else []
        leak_hits = list(RUST_LEAK.finditer(code)) if may_leak else []
        has_fmt = may_debug_hash and FORMAT_MACRO.search(code) is not None
        if clock_hits or leak_hits or has_fmt:
            spans, _ = revision.spans(name, False)
            if clock_hits:
                for match in clock_hits:
                    ln = line_of(text, match.start())
                    clock_all.append(ln)
                    if within(spans, match.start()):
                        clock_spans.append(ln)
            if leak_hits:
                for match in leak_hits:
                    if not within(spans, match.start()):
                        leak_prod.append(line_of(text, match.start()))
            if has_fmt:
                debug_prod = [line_of(text, offset) for offset in debug_hashes(text, code, spans)]
    if may_ts_branch:
        branch_code = revision.code(name, True)
        branch_spans, _ = revision.spans(name, True)
        ts_branch_prod = [line_of(text, offset) for offset in test_support_branches(text, branch_code, branch_spans)]
    if not (clock_all or clock_spans or leak_prod or debug_prod or ts_branch_prod):
        return None
    return [clock_all, clock_spans, leak_prod, debug_prod, ts_branch_prod]


def _facts_to_matches(name, revision, facts):
    found = {rule: [] for rule in RULES}
    if not facts:
        return found
    clock_all, clock_spans, leak_prod, debug_prod, ts_branch_prod = facts
    if clock_all or leak_prod or debug_prod:
        test = revision.test_file(name, False)
        if test:
            if clock_all:
                found["test-clock"] = list(clock_all)
        else:
            if clock_spans:
                found["test-clock"] = list(clock_spans)
            if leak_prod:
                found["box-leak"] = list(leak_prod)
            if debug_prod:
                found["debug-hash"] = list(debug_prod)
    if ts_branch_prod and name.startswith("crates/") and not revision.test_file(name, True):
        found["test-support-branch"] = list(ts_branch_prod)
    return found


def rust_matches(name, revision):
    """{rule: [line, ...]} for a Rust file at a revision."""
    text = revision.text(name)
    if not text:
        return {rule: [] for rule in RULES}
    facts = _rust_file_facts(text, revision, name)
    return _facts_to_matches(name, revision, facts)


def is_family_or_widget(name):
    if JS_TEST.search(name) or TS_FIXTURE.search(name):
        return False
    return bool(FAMILY_OR_WIDGET_TS.match(name))


def _blank_slice(text, start, end):
    return check_support.blank_keep_newlines(text[start:end])


def _skip_ws_and_comments(text, at, end):
    cursor = at
    while cursor < end:
        ch = text[cursor]
        if ch.isspace():
            cursor += 1
        elif ch == "/" and cursor + 1 < end and text[cursor + 1] == "/":
            nl = text.find("\n", cursor + 2, end)
            cursor = end if nl < 0 else nl + 1
        elif ch == "/" and cursor + 1 < end and text[cursor + 1] == "*":
            close = text.find("*/", cursor + 2, end)
            cursor = end if close < 0 else close + 2
        else:
            break
    return cursor


def _skip_angle_group(text, at, end):
    depth = 0
    brace_depth = 0
    cursor = at
    while cursor < end:
        c = text[cursor]
        if c == "/" and cursor + 1 < end and text[cursor + 1] == "/":
            nl = text.find("\n", cursor + 2, end)
            cursor = end if nl < 0 else nl + 1
            continue
        if c == "/" and cursor + 1 < end and text[cursor + 1] == "*":
            close = text.find("*/", cursor + 2, end)
            cursor = end if close < 0 else close + 2
            continue
        if c in ("'", '"'):
            quote = c
            cursor += 1
            while cursor < end:
                if text[cursor] == "\\":
                    cursor += 2
                    continue
                if text[cursor] == quote or text[cursor] == "\n":
                    if text[cursor] == quote:
                        cursor += 1
                    break
                cursor += 1
            continue
        if c == "{":
            brace_depth += 1
        elif c == "}":
            if brace_depth == 0:
                return -1
            brace_depth -= 1
        elif c == "<" and brace_depth == 0:
            depth += 1
        elif c == ">" and brace_depth == 0:
            if cursor > at and text[cursor - 1] == "=":
                cursor += 1
                continue
            depth -= 1
            if depth == 0:
                return cursor + 1
        elif c == ";" and brace_depth == 0:
            return -1
        cursor += 1
    return -1


def _looks_like_jsx_start(text, at, end):
    if at + 1 >= end:
        return False
    nxt = text[at + 1]
    if nxt == ">":
        return True
    if not (nxt.isalpha() or nxt in ("_", "$")):
        return False
    cursor = at + 1
    while cursor < end and (text[cursor].isalnum() or text[cursor] in ("_", "$", ".", "-")):
        cursor += 1
    tag = text[at + 1:cursor]
    ws_end = _skip_ws_and_comments(text, cursor, end)
    if ws_end >= end:
        return False
    after = text[ws_end]
    if after in (",", "="):
        return False
    if after == ">":
        if ws_end + 1 < end and text[ws_end + 1] == "(" and f"</{tag}>" not in text[ws_end + 1:end]:
            return False
        return True
    if after == "/" and ws_end + 1 < end and text[ws_end + 1] == ">":
        return True
    if after == "<":
        after_generic = _skip_angle_group(text, ws_end, end)
        if after_generic < 0:
            return False
        after_generic = _skip_ws_and_comments(text, after_generic, end)
        if after_generic >= end:
            return False
        c = text[after_generic]
        return c in (">", "{") or (c == "/" and after_generic + 1 < end and text[after_generic + 1] == ">") or c.isalpha() or c in ("_", "$")
    if ws_end > cursor:
        if after == "{":
            return True
        if after.isalpha() or after in ("_", "$"):
            w_end = ws_end + 1
            while w_end < end and (text[w_end].isalnum() or text[w_end] in ("_", "$")):
                w_end += 1
            word = text[ws_end:w_end]
            if word == "extends" and (w_end >= end or text[w_end] != "="):
                return False
            if tag == "const" and (w_end >= end or text[w_end] not in ("=", ">", "/")):
                return False
            return True
    return False


def _scan_jsx_element(text, at, end, *, blank_strings=False, on_plain=None, on_string=None, on_template_chunk=None, on_template_interp=None, on_jsx_text=None):
    out = []
    if at + 1 < end and text[at + 1] == ">":
        out.append("<>")
        cursor = at + 2
    else:
        cursor = at + 1
        while cursor < end and (text[cursor].isalnum() or text[cursor] in ("_", "$", ".", "-")):
            cursor += 1
        out.append(text[at:cursor])
        ws = _skip_ws_and_comments(text, cursor, end)
        if ws < end and text[ws] == "<":
            generic_end = _skip_angle_group(text, ws, end)
            if generic_end > 0:
                out.append(_blank_slice(text, cursor, ws))
                generic_masked, _ = _scan_ts_range(text, ws, generic_end, blank_strings=blank_strings, is_tsx=False)
                out.append(generic_masked)
                cursor = generic_end
        while cursor < end:
            c = text[cursor]
            if c == "/" and cursor + 1 < end and text[cursor + 1] == ">":
                out.append("/>")
                return "".join(out), cursor + 2
            if c == ">":
                out.append(">")
                cursor += 1
                break
            if c == "/" and cursor + 1 < end and text[cursor + 1] == "/":
                nl = text.find("\n", cursor + 2, end)
                stop = end if nl < 0 else nl
                out.append(_blank_slice(text, cursor, stop))
                cursor = stop
                continue
            if c == "/" and cursor + 1 < end and text[cursor + 1] == "*":
                close = text.find("*/", cursor + 2, end)
                stop = end if close < 0 else close + 2
                out.append(_blank_slice(text, cursor, stop))
                cursor = stop
                continue
            if c in ("'", '"'):
                quote = c
                q_end = text.find(quote, cursor + 1, end)
                stop = end if q_end < 0 else q_end + 1
                if on_string is not None and q_end >= 0:
                    on_string(cursor + 1, text[cursor + 1:q_end])
                if blank_strings and q_end >= 0:
                    out.append(quote + _blank_slice(text, cursor + 1, q_end) + quote)
                else:
                    out.append(text[cursor:stop])
                cursor = stop
                continue
            if c == "{":
                out.append("{")
                inner_masked, close_brace = _scan_ts_range(
                    text,
                    cursor + 1,
                    end,
                    blank_strings=blank_strings,
                    stop_brace=True,
                    is_tsx=True,
                    on_plain=on_plain,
                    on_string=on_string,
                    on_template_chunk=on_template_chunk,
                    on_template_interp=on_template_interp,
                    on_jsx_text=on_jsx_text,
                )
                out.append(inner_masked)
                if close_brace < end:
                    out.append("}")
                    cursor = close_brace + 1
                else:
                    cursor = end
                continue
            out.append(c)
            cursor += 1
        else:
            return "".join(out), end

    text_start = cursor
    after_expr = False
    last_expr_start = -1

    def flush_text(upto):
        nonlocal text_start
        if upto > text_start:
            chunk = text[text_start:upto]
            if on_jsx_text is not None:
                on_jsx_text(text_start, chunk, after_expr, last_expr_start)
            if on_plain is not None:
                on_plain(text_start, chunk)
            out.append(_blank_slice(text, text_start, upto) if blank_strings else chunk)
        text_start = upto

    while cursor < end:
        c = text[cursor]
        if c == "{":
            flush_text(cursor)
            brace_pos = cursor
            out.append("{")
            inner_masked, close_brace = _scan_ts_range(
                text,
                cursor + 1,
                end,
                blank_strings=blank_strings,
                stop_brace=True,
                is_tsx=True,
                on_plain=on_plain,
                on_string=on_string,
                on_template_chunk=on_template_chunk,
                on_template_interp=on_template_interp,
                on_jsx_text=on_jsx_text,
            )
            out.append(inner_masked)
            if inner_masked.strip():
                after_expr = True
                last_expr_start = brace_pos
            if close_brace < end:
                out.append("}")
                cursor = close_brace + 1
            else:
                cursor = end
            text_start = cursor
        elif c == "<":
            if cursor + 1 < end and text[cursor + 1] == "/":
                flush_text(cursor)
                gt = text.find(">", cursor + 2, end)
                stop = end if gt < 0 else gt + 1
                out.append(text[cursor:stop])
                return "".join(out), stop
            if _looks_like_jsx_start(text, cursor, end):
                flush_text(cursor)
                after_expr = False
                nested, cursor = _scan_jsx_element(
                    text,
                    cursor,
                    end,
                    blank_strings=blank_strings,
                    on_plain=on_plain,
                    on_string=on_string,
                    on_template_chunk=on_template_chunk,
                    on_template_interp=on_template_interp,
                    on_jsx_text=on_jsx_text,
                )
                out.append(nested)
                text_start = cursor
            else:
                cursor += 1
        else:
            cursor += 1
    flush_text(end)
    return "".join(out), end


def _scan_ts_range(text, start, end, *, blank_strings=False, stop_brace=False, is_tsx=False, on_plain=None, on_string=None, on_template_chunk=None, on_template_interp=None, on_jsx_text=None):
    out = []
    at = start
    brace_depth = 0
    plain_start = start
    expect_expr = True
    after_dot = False
    last_keyword = ""
    paren_stack = []

    def flush_plain(upto):
        nonlocal plain_start
        if upto > plain_start:
            chunk = text[plain_start:upto]
            out.append(chunk)
            if on_plain is not None:
                on_plain(plain_start, chunk)
        plain_start = upto

    while at < end:
        ch = text[at]
        if stop_brace:
            if ch == "{":
                brace_depth += 1
                expect_expr = True
                after_dot = False
                last_keyword = ""
                at += 1
                continue
            if ch == "}":
                if brace_depth == 0:
                    flush_plain(at)
                    return "".join(out), at
                brace_depth -= 1
                expect_expr = False
                after_dot = False
                last_keyword = ""
                at += 1
                continue
        if is_tsx and ch == "<" and expect_expr and _looks_like_jsx_start(text, at, end):
            flush_plain(at)
            jsx_out, at = _scan_jsx_element(
                text,
                at,
                end,
                blank_strings=blank_strings,
                on_plain=on_plain,
                on_string=on_string,
                on_template_chunk=on_template_chunk,
                on_template_interp=on_template_interp,
                on_jsx_text=on_jsx_text,
            )
            out.append(jsx_out)
            plain_start = at
            expect_expr = False
            after_dot = False
            last_keyword = ""
        elif ch == "/" and at + 1 < end and text[at + 1] == "/":
            flush_plain(at)
            nl = text.find("\n", at + 2, end)
            stop = end if nl < 0 else nl
            out.append(_blank_slice(text, at, stop))
            at = stop
            plain_start = at
        elif ch == "/" and at + 1 < end and text[at + 1] == "*":
            flush_plain(at)
            close = text.find("*/", at + 2, end)
            stop = end if close < 0 else close + 2
            out.append(_blank_slice(text, at, stop))
            at = stop
            plain_start = at
        elif ch == "/" and expect_expr:
            cursor = at + 1
            in_class = False
            slash_end = -1
            while cursor < end:
                c = text[cursor]
                if c == "\\" and cursor + 1 < end and text[cursor + 1] != "\n":
                    cursor += 2
                    continue
                if c == "\n":
                    break
                if c == "[" and not in_class:
                    in_class = True
                    cursor += 1
                    continue
                if c == "]" and in_class:
                    in_class = False
                    cursor += 1
                    continue
                if c == "/" and not in_class:
                    slash_end = cursor
                    cursor += 1
                    while cursor < end and text[cursor].isalpha():
                        cursor += 1
                    break
                cursor += 1
            if slash_end >= 0:
                flush_plain(at)
                if blank_strings:
                    out.append("/" + _blank_slice(text, at + 1, slash_end) + text[slash_end:cursor])
                else:
                    out.append(text[at:cursor])
                at = cursor
                plain_start = at
                expect_expr = False
            else:
                expect_expr = True
                at += 1
        elif ch in ("'", '"'):
            flush_plain(at)
            quote = ch
            cursor = at + 1
            while cursor < end:
                c = text[cursor]
                if c == "\\":
                    cursor += 2
                    continue
                if c == quote or c == "\n":
                    if c == quote:
                        cursor += 1
                    break
                cursor += 1
            if on_string is not None and cursor >= at + 2 and text[cursor - 1] == quote:
                on_string(at + 1, text[at + 1:cursor - 1])
            if blank_strings and cursor >= at + 2 and text[cursor - 1] == quote:
                out.append(quote + _blank_slice(text, at + 1, cursor - 1) + quote)
            else:
                out.append(text[at:cursor])
            at = cursor
            plain_start = at
            expect_expr = False
        elif ch == "`":
            flush_plain(at)
            tpl_start = at
            out.append("`")
            cursor = at + 1
            chunk_start = cursor
            after_interp = False
            prev_chunk = ""
            interp_start = tpl_start
            while cursor < end:
                c = text[cursor]
                if c == "\\":
                    cursor += 2
                    continue
                if c == "`":
                    chunk_body = text[chunk_start:cursor]
                    if on_template_chunk is not None:
                        on_template_chunk(chunk_start, chunk_body, after_interp)
                    if after_interp and on_template_interp is not None:
                        on_template_interp(tpl_start, prev_chunk, interp_start, chunk_start, chunk_body)
                    out.append(_blank_slice(text, chunk_start, cursor) if blank_strings else chunk_body)
                    out.append("`")
                    cursor += 1
                    break
                if c == "$" and cursor + 1 < end and text[cursor + 1] == "{":
                    chunk_body = text[chunk_start:cursor]
                    if on_template_chunk is not None:
                        on_template_chunk(chunk_start, chunk_body, after_interp)
                    if after_interp and on_template_interp is not None:
                        on_template_interp(tpl_start, prev_chunk, interp_start, chunk_start, chunk_body)
                    out.append(_blank_slice(text, chunk_start, cursor) if blank_strings else chunk_body)
                    out.append("${")
                    prev_chunk = chunk_body
                    interp_start = cursor
                    inner_masked, close_brace = _scan_ts_range(
                        text,
                        cursor + 2,
                        end,
                        blank_strings=blank_strings,
                        stop_brace=True,
                        is_tsx=is_tsx,
                        on_plain=on_plain,
                        on_string=on_string,
                        on_template_chunk=on_template_chunk,
                        on_template_interp=on_template_interp,
                        on_jsx_text=on_jsx_text,
                    )
                    out.append(inner_masked)
                    if close_brace < end:
                        out.append("}")
                        cursor = close_brace + 1
                    else:
                        cursor = end
                    chunk_start = cursor
                    after_interp = True
                    continue
                cursor += 1
            else:
                chunk_body = text[chunk_start:cursor]
                if on_template_chunk is not None:
                    on_template_chunk(chunk_start, chunk_body, after_interp)
                if after_interp and on_template_interp is not None:
                    on_template_interp(tpl_start, prev_chunk, interp_start, chunk_start, chunk_body)
                out.append(_blank_slice(text, chunk_start, cursor) if blank_strings else chunk_body)
            at = cursor
            plain_start = at
            expect_expr = False
        elif ch.isspace():
            at += 1
        elif ch.isalpha() or ch in ("_", "$"):
            cursor = at + 1
            while cursor < end and (text[cursor].isalnum() or text[cursor] in ("_", "$")):
                cursor += 1
            word = text[at:cursor]
            expect_expr = (not after_dot) and (word in TS_REGEX_PRECEDING_KEYWORDS)
            last_keyword = "" if after_dot else word
            after_dot = False
            at = cursor
        elif ch.isdigit():
            cursor = at + 1
            while cursor < end and (text[cursor].isalnum() or text[cursor] in ("_", ".")):
                cursor += 1
            expect_expr = False
            after_dot = False
            last_keyword = ""
            at = cursor
        elif ch == ".":
            expect_expr = False
            after_dot = True
            last_keyword = ""
            at += 1
        elif ch == "(":
            paren_stack.append(last_keyword in ("if", "while", "for", "with"))
            expect_expr = True
            after_dot = False
            last_keyword = ""
            at += 1
        elif ch == ")":
            expect_expr = paren_stack.pop() if paren_stack else False
            after_dot = False
            last_keyword = ""
            at += 1
        elif ch in ("]", "}"):
            expect_expr = False
            after_dot = False
            last_keyword = ""
            at += 1
        elif ch == "=" and at + 1 < end and text[at + 1] == ">":
            expect_expr = True
            after_dot = False
            last_keyword = ""
            at += 2
        elif ch == ">" and at + 1 < end and text[at + 1] == "=":
            expect_expr = True
            after_dot = False
            last_keyword = ""
            at += 2
        elif ch == "!" and not (at + 1 < end and text[at + 1] == "="):
            after_dot = False
            last_keyword = ""
            at += 1
        elif ch in ("+", "-") and at + 1 < end and text[at + 1] == ch:
            after_dot = False
            last_keyword = ""
            at += 2
        else:
            expect_expr = True
            after_dot = False
            last_keyword = ""
            at += 1
    flush_plain(end)
    return "".join(out), end


def at_least_wording_lines(text, *, is_tsx=False):
    lines = []

    def on_plain(offset, chunk):
        for hit in AT_LEAST_JSX.finditer(chunk):
            lines.append(line_of(text, offset + hit.start()))

    def on_string(offset, body):
        for hit in AT_LEAST_STRING.finditer(body):
            lines.append(line_of(text, offset + hit.start()))

    def on_template_chunk(offset, body, after_interp):
        for hit in AT_LEAST_STRING.finditer(body):
            lines.append(line_of(text, offset + hit.start()))
        if after_interp and body.startswith("+") and (len(body) == 1 or not re.match(r"[0-9A-Za-z_+=]", body[1])):
            lines.append(line_of(text, offset))

    def on_jsx_text(offset, body, after_expr, _expr_start):
        if after_expr and body.startswith("+") and (len(body) == 1 or not re.match(r"[0-9A-Za-z_+=]", body[1])):
            lines.append(line_of(text, offset))

    _scan_ts_range(
        text,
        0,
        len(text),
        blank_strings=False,
        is_tsx=is_tsx,
        on_plain=on_plain,
        on_string=on_string,
        on_template_chunk=on_template_chunk,
        on_jsx_text=on_jsx_text,
    )
    return sorted(lines)


def _inside_open_css_fn(prefix):
    for match in CSS_PERCENT_FN_OPEN.finditer(prefix):
        depth = 1
        for ch in prefix[match.end():]:
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0:
                    break
        if depth > 0:
            return True
    return False


def _find_assignment_eq(code, pos):
    depth = 0
    cursor = pos
    while cursor >= 0:
        ch = code[cursor]
        if ch in (")", "]", "}"):
            depth += 1
        elif ch in ("(", "[", "{"):
            if depth == 0:
                if ch == "(":
                    prev_idx = cursor - 1
                    while prev_idx >= 0 and code[prev_idx].isspace():
                        prev_idx -= 1
                    if prev_idx < 0 or not (code[prev_idx].isalnum() or code[prev_idx] in ("_", "$", ")", "]")):
                        cursor -= 1
                        continue
                return -1
            depth -= 1
        elif depth == 0:
            if ch in (";", ","):
                return -1
            if ch == "=":
                prev_ch = code[cursor - 1] if cursor > 0 else ""
                next_ch = code[cursor + 1] if cursor + 1 < len(code) else ""
                if next_ch not in ("=", ">") and prev_ch not in ("=", "!", "<", ">"):
                    return cursor
        cursor -= 1
    return -1


def _in_jsx_open_tag(code, pos):
    depth = 0
    cursor = pos - 1
    while cursor >= 0:
        ch = code[cursor]
        if ch in (")", "]", "}"):
            depth += 1
        elif ch in ("(", "[", "{"):
            if depth == 0:
                return False
            depth -= 1
        elif depth == 0:
            if ch == "<":
                return True
            if ch == ">":
                if cursor > 0 and code[cursor - 1] in ("/", "="):
                    return False
                angle_depth = 1
                scan = cursor - 1
                inner_depth = 0
                while scan >= 0 and angle_depth > 0:
                    c = code[scan]
                    if c in (")", "]", "}"):
                        inner_depth += 1
                    elif c in ("(", "[", "{"):
                        if inner_depth == 0:
                            return False
                        inner_depth -= 1
                    elif inner_depth == 0:
                        if c == ">" and not (scan > 0 and code[scan - 1] == "="):
                            angle_depth += 1
                        elif c == "<":
                            angle_depth -= 1
                        elif c == ";":
                            return False
                    scan -= 1
                if angle_depth != 0:
                    return False
                if scan + 2 < len(code) and code[scan + 2] == "/":
                    return False
                while scan >= 0 and code[scan].isspace():
                    scan -= 1
                if scan < 0 or not (code[scan].isalnum() or code[scan] in ("_", "$", ".", "-")):
                    return False
                cursor = scan
                continue
            if ch == ";":
                return False
        cursor -= 1
    return False


def _is_jsx_style_attr(code, brace_pos):
    before = code[max(0, brace_pos - 96):brace_pos]
    match = STYLE_ATTR_OPEN.search(before)
    if not match:
        return False
    style_start = max(0, brace_pos - 96) + match.start()
    return _in_jsx_open_tag(code, style_start)


def _in_direct_style_context(code, pos):
    brace_depth = 0
    cursor = pos
    while cursor >= 0:
        ch = code[cursor]
        if ch == "}":
            brace_depth += 1
        elif ch == "{":
            if brace_depth == 0:
                before = code[max(0, cursor - 96):cursor]
                if _is_jsx_style_attr(code, cursor) or CSS_PROPS_DECL.search(before):
                    return True
                close_brace = closing(code, cursor, "{", "}")
                if CSS_PROPS_SUFFIX.match(code, close_brace):
                    return True
                if re.search(r"(?:=>|\))\s*$", before):
                    break
            else:
                brace_depth -= 1
        cursor -= 1

    paren_depth = 0
    cursor = pos
    while cursor >= 0:
        ch = code[cursor]
        if ch == ")":
            paren_depth += 1
        elif ch == "(":
            if paren_depth == 0:
                if DOM_STYLE_SET_PROP.search(code[max(0, cursor - 96):cursor]):
                    return True
            else:
                paren_depth -= 1
        elif ch in ("{", ";") and paren_depth == 0:
            break
        cursor -= 1

    eq_pos = _find_assignment_eq(code, pos)
    if eq_pos >= 0:
        prefix = code[max(0, eq_pos - 96):eq_pos + 1]
        if DOM_STYLE_ASSIGN.search(prefix):
            return True
    return False


def _statement_end_after(code, pos):
    depth = 0
    in_tpl = False
    cursor = pos
    length = len(code)
    while cursor < length:
        ch = code[cursor]
        if ch == "`":
            in_tpl = not in_tpl
        elif not in_tpl:
            if ch in ("(", "[", "{"):
                depth += 1
            elif ch in (")", "]", "}"):
                if depth == 0:
                    return cursor
                depth -= 1
            elif depth == 0 and ch in (";", "\n"):
                return cursor + 1
        cursor += 1
    return length


def _is_style_only_binding(code, pos):
    eq_pos = _find_assignment_eq(code, pos)
    after_expr = max(eq_pos + 1, pos)
    if eq_pos < 0:
        brace_depth = 0
        cursor = pos
        while cursor >= 0:
            ch = code[cursor]
            if ch == "}":
                brace_depth += 1
            elif ch == "{":
                if brace_depth == 0:
                    before = code[max(0, cursor - 32):cursor]
                    if not re.search(r"(?:=>|\))\s*$", before):
                        eq_pos = _find_assignment_eq(code, cursor - 1)
                        after_expr = closing(code, cursor, "{", "}")
                    break
                brace_depth -= 1
            cursor -= 1
    if eq_pos < 0:
        return False
    prefix = code[max(0, eq_pos - 96):eq_pos + 1]
    if EXPORTED_VAR_ASSIGN.search(prefix):
        return False
    match = LOCAL_VAR_ASSIGN.search(prefix)
    if not match:
        return False
    ident = match.group(1)
    decl_start = max(0, eq_pos - 96) + match.start()
    block = enclosing_block(code, decl_start)
    scope_start = block[0] if block is not None else 0
    scope_end = block[1] if block is not None else len(code)
    decl_end = _statement_end_after(code, after_expr)
    ref_pattern = re.compile(rf"\b{re.escape(ident)}\b")
    ref_count = 0
    for seg_start, seg_end in ((scope_start, decl_start), (decl_end, scope_end)):
        if seg_start >= seg_end:
            continue
        for hit in ref_pattern.finditer(code, seg_start, seg_end):
            p = hit.start() - 1
            while p >= seg_start and code[p].isspace():
                p -= 1
            if p >= seg_start and code[p] == ".":
                continue
            q = hit.end()
            while q < seg_end and code[q].isspace():
                q += 1
            if p >= seg_start and code[p] in ("{", ",") and q < seg_end and code[q] == ":":
                continue
            if q < seg_end and code[q] == "=" and (q + 1 >= seg_end or code[q + 1] not in ("=", ">")) and _in_jsx_open_tag(code, hit.start()):
                continue
            ref_count += 1
            if not _in_direct_style_context(code, hit.start()):
                return False
    return ref_count > 0


def _is_css_percent_context(code, pos):
    return _in_direct_style_context(code, pos) or _is_style_only_binding(code, pos)


def hand_percent_lines(text, code_with_strings, code, *, is_tsx=False):
    lines = []

    def on_template_interp(tpl_start, _prev_chunk, interp_start, _chunk_start, body):
        if not TEMPLATE_PERCENT_SUFFIX.match(body):
            return
        if _is_css_percent_context(code, tpl_start):
            return
        if _inside_open_css_fn(code_with_strings[tpl_start + 1:interp_start]):
            return
        lines.append(line_of(text, interp_start))

    def on_jsx_text(_offset, body, after_expr, expr_start):
        if after_expr and TEMPLATE_PERCENT_SUFFIX.match(body):
            lines.append(line_of(text, expr_start))

    _scan_ts_range(
        text,
        0,
        len(text),
        blank_strings=False,
        is_tsx=is_tsx,
        on_template_interp=on_template_interp,
        on_jsx_text=on_jsx_text,
    )
    for hit in HAND_PERCENT_CONCAT.finditer(code):
        if hit.end() >= len(text) or text[hit.end()] != "%":
            continue
        if _is_css_percent_context(code, hit.start()):
            continue
        lines.append(line_of(text, hit.start()))
    return sorted(lines)


def mask_ts_comments(text, *, blank_strings=False, is_tsx=False):
    masked, _ = _scan_ts_range(text, 0, len(text), blank_strings=blank_strings, is_tsx=is_tsx)
    return masked


def ts_loop_spans(code):
    spans = []
    for head in TS_LOOP_HEAD.finditer(code):
        token = head.group()
        if token.startswith("."):
            end = closing(code, head.end() - 1, "(", ")")
            spans.append((head.end() - 1, end))
        elif token.endswith("{"):
            end = closing(code, head.end() - 1, "{", "}")
            spans.append((head.end() - 1, end))
        else:
            after = skip_space(code, closing(code, head.end() - 1, "(", ")"))
            if after < len(code) and code[after] == "{":
                spans.append((after, closing(code, after, "{", "}")))
            else:
                semi = code.find(";", after)
                nl = code.find("\n", after)
                end = min(p for p in (semi + 1 if semi >= 0 else len(code), nl if nl >= 0 else len(code)))
                spans.append((after, end))
    return spans


def family_ts_matches(name, text):
    is_tsx = name.endswith(".tsx")
    at_least_lines = []
    tpl_interps = []
    jsx_percent_lines = []
    check_percent = name != "ui/src/families/valueFormat.ts"

    def on_plain(offset, chunk):
        for hit in AT_LEAST_JSX.finditer(chunk):
            at_least_lines.append(line_of(text, offset + hit.start()))

    def on_string(offset, body):
        for hit in AT_LEAST_STRING.finditer(body):
            at_least_lines.append(line_of(text, offset + hit.start()))

    def on_template_chunk(offset, body, after_interp):
        for hit in AT_LEAST_STRING.finditer(body):
            at_least_lines.append(line_of(text, offset + hit.start()))
        if after_interp and body.startswith("+") and (len(body) == 1 or not re.match(r"[0-9A-Za-z_+=]", body[1])):
            at_least_lines.append(line_of(text, offset))

    def on_template_interp(tpl_start, _prev_chunk, interp_start, _chunk_start, body):
        if check_percent and TEMPLATE_PERCENT_SUFFIX.match(body):
            tpl_interps.append((tpl_start, interp_start))

    def on_jsx_text(offset, body, after_expr, expr_start):
        if after_expr and body.startswith("+") and (len(body) == 1 or not re.match(r"[0-9A-Za-z_+=]", body[1])):
            at_least_lines.append(line_of(text, offset))
        if check_percent and after_expr and TEMPLATE_PERCENT_SUFFIX.match(body):
            jsx_percent_lines.append(line_of(text, expr_start))

    code_with_strings, _ = _scan_ts_range(
        text,
        0,
        len(text),
        blank_strings=False,
        is_tsx=is_tsx,
        on_plain=on_plain,
        on_string=on_string,
        on_template_chunk=on_template_chunk,
        on_template_interp=on_template_interp,
        on_jsx_text=on_jsx_text,
    )
    code = mask_ts_comments(text, blank_strings=True, is_tsx=is_tsx)
    found = {}
    contrast_lines = [line_of(text, m.start()) for m in LOCAL_CONTRAST_INK.finditer(code)]
    if contrast_lines:
        found["local-contrast-ink"] = contrast_lines
    tick_lines = [line_of(text, m.start()) for m in LOCAL_TICK_ENGINE.finditer(code)]
    if tick_lines:
        found["local-tick-engine"] = tick_lines
    if check_percent:
        locale_offsets = [m.start() for m in FAMILY_LOCALE_CODE.finditer(code)] + [m.start() for m in FAMILY_LOCALE_IMPORT.finditer(code_with_strings)]
        locale_lines = [line_of(text, offset) for offset in sorted(locale_offsets)]
        if locale_lines:
            found["family-locale-string"] = locale_lines
        percent_lines = list(jsx_percent_lines)
        for tpl_start, interp_start in tpl_interps:
            if _is_css_percent_context(code, tpl_start):
                continue
            if _inside_open_css_fn(code_with_strings[tpl_start + 1:interp_start]):
                continue
            percent_lines.append(line_of(text, interp_start))
        for hit in HAND_PERCENT_CONCAT.finditer(code):
            if hit.end() >= len(text) or text[hit.end()] != "%":
                continue
            if _is_css_percent_context(code, hit.start()):
                continue
            percent_lines.append(line_of(text, hit.start()))
        if percent_lines:
            found["family-hand-percent"] = sorted(percent_lines)
    if ".measureText" in code:
        loops = ts_loop_spans(code)
        measure_lines = [
            line_of(text, m.start())
            for m in TS_MEASURE_TEXT.finditer(code)
            if within(loops, m.start()) and not TS_MEASURE_BOX_METRIC.match(code, closing(code, m.end() - 1, "(", ")"))
        ]
        if measure_lines:
            found["family-measure-text-loop"] = measure_lines
    if at_least_lines:
        found["family-at-least-wording"] = sorted(at_least_lines)
    if not name.startswith("ui/src/families/art/"):
        art_lines = [line_of(text, m.start()) for m in FAMILY_PRIVATE_ART_CACHE.finditer(code)]
        if art_lines:
            found["family-private-art-cache"] = art_lines
    if WIDGET_TS.match(name) and name != OPTION_MAPPING_MODULE:
        stored_lines = [line_of(text, m.start()) for m in STORED_OPTION_READ.finditer(code)]
        if stored_lines:
            found["widget-stored-option"] = stored_lines
    return found


def matches(name, revision):
    """{rule: [line, ...]} for a file at a revision; empty when no rule reads the file."""
    text = revision.text(name)
    if text is None:
        return {}
    if name.endswith(".rs"):
        return rust_matches(name, revision)
    if is_family_or_widget(name):
        return family_ts_matches(name, text)
    pattern = JS_CLOCK if JS_TEST.search(name) else PS_CLOCK if PS_TEST.search(name) else None
    if pattern is None:
        return {}
    return {"test-clock": [line_of(text, found.start()) for found in pattern.finditer(text)]}


def git(*args):
    result = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if result.returncode:
        sys.exit(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def read(name):
    """Whether a rule reads the file: first-party Rust, family/widget TS, JS and TS tests, PowerShell tests."""
    if name.startswith("vendor/"):
        return False
    return name.endswith(".rs") or is_family_or_widget(name) or bool(JS_TEST.search(name) or PS_TEST.search(name))


def changes(base, head):
    """[(old name or None, new name)] for files `head` changes or adds against `base`."""
    if head is None:
        snapshot = check_support.load_ci_snapshot(ROOT)
        if snapshot and snapshot.get("ratchet_base") == base and "name_status_M" in snapshot:
            changed = [
                (old if not status.startswith("A") else None, new)
                for status, old, new in snapshot["name_status_M"]
                if not status.startswith("D")
            ]
            changed += [(None, name) for name in snapshot.get("untracked", ()) if name]
            return [(old, new) for old, new in changed if read(new)]
    fields = git("diff", "--name-status", "-M", "-z", base, *([head] if head else []), "--").split("\0")
    changed, index = [], 0
    while index < len(fields) - 1:
        status = fields[index]
        if status.startswith(("R", "C")):
            old, new = fields[index + 1], fields[index + 2]
            index += 3
        else:
            old = new = fields[index + 1]
            index += 2
        if not status.startswith("D"):
            changed.append((old if not status.startswith("A") else None, new))
    if head is None:
        changed += [(None, name) for name in git("ls-files", "-z", "--others", "--exclude-standard").split("\0") if name]
    return [(old, new) for old, new in changed if read(new)]


def added_lines(before, after):
    """The 1-based lines of `after` that are not carried over from `before`."""
    old, new = (before or "").splitlines(), after.splitlines()
    added = set()
    for tag, _, _, start, end in difflib.SequenceMatcher(None, old, new, autojunk=False).get_opcodes():
        if tag in ("replace", "insert"):
            added.update(range(start + 1, end + 1))
    return added


def against(ref, head):
    merge_base = None
    if head is None:
        snapshot = check_support.load_ci_snapshot(ROOT)
        if snapshot and snapshot.get("ratchet_base") == ref:
            merge_base = ref
    if merge_base is None:
        found = subprocess.run(["git", "merge-base", head or "HEAD", ref], cwd=ROOT, capture_output=True, text=True)
        if found.returncode:
            sys.exit(f"No merge base with {ref}: fetch it, or pass another --against.")
        merge_base = found.stdout.strip()
    shared = {}
    with check_support.CheckCache(ROOT) as disk_cache:
        now = Revision(head, shared=shared, disk_cache=disk_cache)
        base = Revision(merge_base, shared=shared, fallback=now, disk_cache=disk_cache)
        try:
            failures = compare(base, now)
        finally:
            base.close()
            now.close()
    for failure in failures:
        print(failure)
    if failures:
        print(f"\n{len(failures)} file(s) add instances of a refused pattern; see `python tools/check-patterns.py --help`.")
        return 1
    print("No new instances of refused patterns.")
    return 0


def _batch_rust_matches(names, revision):
    """Compute `{name: matches}` for Rust files, using `revision._disk_cache` when available."""
    cache_store = revision._disk_cache
    ns = f"patterns_rust:{SCRIPT_DIGEST}"
    texts = {}
    digests = {}
    need_lookup = []
    for name in names:
        text = revision.text(name)
        if not text:
            continue
        texts[name] = text
        if cache_store is not None and (
            "sleep" in text or "Instant" in text or "SystemTime" in text
            or ("Box" in text and "leak" in text)
            or ("?" in text and ("format" in text or "write" in text))
            or "test-support" in text
        ):
            digest = check_support.content_digest(text)
            digests[name] = digest
            need_lookup.append(digest)
    cached = cache_store.get_many(ns, need_lookup) if cache_store is not None and need_lookup else {}
    new_entries = {}
    out = {}
    for name in names:
        text = texts.get(name)
        if not text:
            out[name] = {}
            continue
        digest = digests.get(name)
        if digest is not None and digest in cached:
            facts = cached[digest]
        elif digest is not None and digest in new_entries:
            facts = new_entries[digest]
        else:
            facts = _rust_file_facts(text, revision, name)
            if digest is not None:
                new_entries[digest] = facts
        out[name] = _facts_to_matches(name, revision, facts)
    if cache_store is not None and new_entries:
        cache_store.put_many(ns, new_entries)
    return out


def compare(base, now):
    """A line for each file `now` gives more instances of a rule than `base`."""
    failures = []
    changed = changes(base.rev, now.rev)
    all_pairs = changed + reclassified(base, now, changed)
    if now.rev is not None:
        now.prefetch([new for _, new in all_pairs])
    rs_new = [new for _, new in all_pairs if new.endswith(".rs")]
    rs_after = _batch_rust_matches(rs_new, now)
    after_by_pair = []
    need_base = []
    for old, new in all_pairs:
        after = rs_after[new] if new.endswith(".rs") else matches(new, now)
        if any(after.values()):
            after_by_pair.append((old, new, after))
            if old and read(old):
                need_base.append(old)
    if need_base:
        base.prefetch(need_base)
    rs_old = [old for old, _, _ in after_by_pair if old and old.endswith(".rs") and read(old)]
    rs_before = _batch_rust_matches(rs_old, base) if rs_old else {}
    for old, new, after in after_by_pair:
        if old and read(old):
            before = rs_before[old] if old.endswith(".rs") else matches(old, base)
        else:
            before = {}
        for rule, lines in after.items():
            if len(lines) > len(before.get(rule, ())):
                fresh = sorted(set(lines) & added_lines(base.text(old) if old else "", now.text(new))) or lines
                hint = f" ({RULE_HINTS[rule]})" if rule in RULE_HINTS else ""
                failures.append(f"{new}: {rule}: {len(before.get(rule, ()))} at the base, {len(lines)} now; new at line {', '.join(map(str, fresh))}{hint}")
    return failures


def _diff_paths(base_rev, head_rev):
    if head_rev is None:
        snapshot = check_support.load_ci_snapshot(ROOT)
        if snapshot and snapshot.get("ratchet_base") == base_rev and "name_status_M" in snapshot:
            out = set()
            for _, old, new in snapshot["name_status_M"]:
                out.add(old)
                out.add(new)
            out.update(snapshot.get("untracked", ()))
            return out
    names = set(n for n in git("diff", "--name-only", "--no-renames", "-z", base_rev, *([head_rev] if head_rev else []), "--").split("\0") if n)
    if head_rev is None:
        names.update(n for n in git("ls-files", "-z", "--others", "--exclude-standard").split("\0") if n)
    return names


def reclassified(base, now, changed):
    """[(name, name)] for Rust files outside `changed` that the change moves into or out of test
    code, as when a parent's `#[cfg(test)]` on its `mod` declaration goes."""
    names = {new for _, new in changed}
    diff_all = _diff_paths(base.rev, now.rev)
    manifests = [path for path in diff_all if path.startswith("crates/") and path.endswith("/Cargo.toml") and path.count("/") == 2]
    crates = sorted({"/".join(name.split("/")[:2]) for name in [*names, *manifests] if name.startswith("crates/") and name.endswith((".rs", "/Cargo.toml"))})
    if not crates:
        return []
    diff_by_crate = {}
    for path in diff_all:
        if path.startswith("crates/"):
            parts = path.split("/", 2)
            if len(parts) >= 3:
                diff_by_crate.setdefault(f"crates/{parts[1]}", []).append(path)
    unchanged = set()
    base_changed_prefetch = []
    now_changed_prefetch = []
    for crate in crates:
        base_files = base.files(crate)
        now_files = now.files(crate)
        for path in base_files:
            if not path.endswith((".rs", "/Cargo.toml")):
                continue
            if path not in diff_all and path in now_files:
                unchanged.add(path)
            else:
                base_changed_prefetch.append(path)
        if now.rev is not None:
            for path in now_files:
                if path.endswith((".rs", "/Cargo.toml")):
                    now_changed_prefetch.append(path)
    if base._fallback is now:
        base._unchanged = unchanged
    base.prefetch(base_changed_prefetch)
    if now_changed_prefetch:
        now.prefetch(now_changed_prefetch)
    walk_crates = []
    for crate in crates:
        base_rs = {p for p in base.files(crate) if p.endswith(".rs")}
        now_rs = {p for p in now.files(crate) if p.endswith(".rs")}
        crate_diffs = diff_by_crate.get(crate, ())
        manifest_changed = f"{crate}/Cargo.toml" in diff_all
        if not manifest_changed and base_rs == now_rs:
            topology_same = True
            for path in crate_diffs:
                if not path.endswith(".rs"):
                    continue
                if base._file_mod_info(path) != now._file_mod_info(path):
                    topology_same = False
                    break
            if topology_same:
                continue
        walk_crates.append(crate)
    if walk_crates:
        prime_now = [p for crate in walk_crates for p in now.files(crate) if p.endswith(".rs")]
        prime_base = [p for crate in walk_crates for p in base.files(crate) if p.endswith(".rs") and p not in unchanged]
        now.prime_mod_cache(prime_now)
        base.prime_mod_cache(prime_base)
    moved = []
    for crate in walk_crates:
        base_files = base.files(crate)
        now_files = now.files(crate)
        base_to_f = base.tests_only(crate, False)
        now_to_f = now.tests_only(crate, False)
        base_to_t = base.tests_only(crate, True)
        now_to_t = now.tests_only(crate, True)
        reached = (base_to_f.keys() | now_to_f.keys() | base_to_t.keys() | now_to_t.keys()) - names
        for name in sorted(reached):
            if name not in base_files or name not in now_files:
                continue
            parts = PurePosixPath(name).parts
            if len(parts) >= 3 and parts[2] == "tests":
                continue
            diff_f = base_to_f.get(name, False) != now_to_f.get(name, False)
            diff_t = base_to_t.get(name, False) != now_to_t.get(name, False)
            if not (diff_f or diff_t):
                continue
            if (diff_f and not now.whole_test_file(name, False)) or (diff_t and not now.whole_test_file(name, True)):
                moved.append((name, name))
    now.flush_mod_cache()
    base.flush_mod_cache()
    return moved


def count(head):
    revision = Revision(head)
    listing = git("ls-files", "-z", "--cached", "--others", "--exclude-standard") if head is None else git("ls-tree", "-r", "--name-only", "-z", head)
    names = [name for name in listing.split("\0") if name and read(name)]
    totals = {rule: 0 for rule in RULES}
    try:
        for name in names:
            for rule, lines in matches(name, revision).items():
                totals[rule] += len(lines)
    finally:
        revision.close()
    for rule in RULES:
        print(f"{rule}: {totals[rule]}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--against", metavar="REF", help="refuse files with more instances than at the merge base with REF")
    mode.add_argument("--count", action="store_true", help="print each rule's total")
    parser.add_argument("--head", metavar="REV", help="check a revision instead of the working tree")
    args = parser.parse_args()
    return count(args.head) if args.count else against(args.against, args.head)


if __name__ == "__main__":
    sys.exit(main())
