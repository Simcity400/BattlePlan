"""Keep new desktop drawing in the editable dev-app packages (ADR 1416)."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

from dev_visual import production_source, visual_crates


ROOT = Path(__file__).resolve().parents[1]
BASELINE = "tools/visual-drawing-ratchet.json"
SIGNALS = {
    "scene": r"\b(?:SceneBuilder|RectStyle)\s*::\s*(?:new|default|fill|stroke)\b|"
             r"&\s*(?:'\w+\s+)?mut\s+(?:scene_marks\s*::\s*)?SceneBuilder\b|"
             r"\bimpl\s+(?:widget_core\s*::\s*)?Family\s+for\b|"
             r"\bout\s*\.\s*b\s*\.\s*(?:rect|text|area|glass|line|image|group|arc|hatch)\s*\(|"
             r"\.\s*(?:rect|text|area|glass|line|image|group|arc|hatch)\s*\(\s*(?:scene_marks\s*::\s*)?Key\s*::",
    "layout": r"\b(?:TaffyTree|LayoutJob)\s*::|\.\s*(?:new_leaf(?:_with_context)?|new_with_children|compute_layout(?:_with_measure)?)\s*\(|"
              r"\bStyle\s*\{\s*(?:display|position|size|padding|flex_direction|align_items)\s*:",
    "style": r"\b(?:FamilyStyles|Tokens)\s*::\s*(?:at|new)\b|\bstyles\s*\.\s*(?:chrome|frame|legend|bars|table|card|meter|heat_matrix|heat_lanes|breakdown|flow|timeline|time_chart|missing)\b|"
             r"\btokens\s*\.\s*(?:colour|space|radius|type_scale|motion|stroke)\b",
    "egui": r"\b(?:egui\s*::\s*)?(?:CentralPanel|SidePanel|TopBottomPanel|RichText|ScrollArea|TextEdit|ComboBox)\s*::|"
            r"\begui\s*::\s*(?:Ui|Painter|Button|Label|Frame|Window|Area|Layout)\b|"
            r"\bui\s*\.\s*(?:add|label|button|horizontal|vertical|allocate_response|allocate_exact_size|menu_button)\s*\(|"
            r"\.\s*(?:painter|rect_filled|rect_stroke|circle_filled|line_segment)\s*\(",
    "menu": r"\b(?:Menu|MenuItem|PickerConfig)\s*::\s*(?:new|button|action|submenu)\b|"
            r"\b(?:m|menu)\s*\.\s*(?:button_as|field_with|search|boxed|keyed|button|add)\s*\(",
}
SITE = re.compile("|".join(f"(?P<{kind}>{expr})" for kind, expr in SIGNALS.items()))
TRIVIA = re.compile(r'''//[^\n]*|/\*|(?:b|c)?r(?P<hash>[#]{0,255})"[\s\S]*?"(?P=hash)|"(?:\\[\s\S]|[^"\\])*"|'(?:\\u\{[\da-fA-F_]+\}|\\.|[^'\\\n])' ''', re.X)
BLOCK = re.compile(r"/\*|\*/")
TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
DELIMITER = re.compile(r"[{};]")


def mask(text, spans):
    parts = []
    start = 0
    for left, right in spans:
        parts.extend((text[start:left], re.sub(r"[^\n]", " ", text[left:right])))
        start = right
    return "".join(parts) + text[start:]


def trivia_spans(text):
    start = 0
    while match := TRIVIA.search(text, start):
        start = match.end()
        if match[0] == "/*":
            depth = 1
            start = len(text)
            for token in BLOCK.finditer(text, match.end()):
                depth += 1 if token[0] == "/*" else -1
                if not depth:
                    start = token.end()
                    break
        yield match.start(), start


def test_items(text):
    end = 0
    for match in TEST.finditer(text):
        if match.start() < end:
            continue
        depth = 0
        for token in DELIMITER.finditer(text, match.end()):
            depth += (token[0] == "{") - (token[0] == "}")
            if not depth:
                end = token.end()
                yield match.start(), end
                break


def sites(text):
    code = mask(text, trivia_spans(text))
    code = mask(code, test_items(code))
    return [(m.lastgroup, code.count("\n", 0, m.start()) + 1, m[0]) for m in SITE.finditer(code)]


def candidates(root):
    fast = shutil.which("rg")
    if fast:
        command = ["rg", "-Ul0", "-g", "*.rs", "|".join(SIGNALS.values()), "crates"]
    else:
        command = ["git", "ls-files", "-zco", "--exclude-standard", "--", "crates/**/*.rs"]
    result = subprocess.run(command, cwd=root, capture_output=True)
    if result.returncode not in ((0, 1) if fast else (0,)):
        raise RuntimeError(result.stderr.decode(errors="replace"))
    paths = [Path(name) for name in result.stdout.decode("utf-8").split("\0") if name]
    if fast:
        return paths
    # Git lists the same tracked and untracked sources. Without ripgrep, narrow the
    # scan cheaply before masking Rust strings, comments and test items.
    compact = re.compile("|".join(SIGNALS.values()).replace(r"\b", "").replace(r"\s*", "").replace(r"\s+", ""))
    return [path for path in paths if production_source(path) and (root / path).is_file()
            and compact.search("".join((root / path).read_text(encoding="utf-8").split()))]


def check(root, paths, visual, baseline):
    problems = []
    for path in sorted(paths):
        if len(path.parts) < 3 or path.parts[0] != "crates" or not production_source(path):
            continue
        name = path.as_posix()
        if path.parts[1] in visual:
            if name in baseline:
                problems.append(f"{name}: registered visual crate; remove the obsolete entry from {BASELINE}")
            continue
        text = (root / path).read_text(encoding="utf-8") if (root / path).is_file() else ""
        found = sites(text) if SITE.search(text) else []
        counts = Counter()
        for kind, line, signal in found:
            operation = "".join(signal.split())
            counts[operation] += 1
            if counts[operation] > baseline.get(name, {}).get(operation, 0):
                problems.append(f"{name}:{line}: {kind} drawing {' '.join(signal.split())!r}; move the drawing to a registered visual leaf")
        for operation, allowed in baseline.get(name, {}).items():
            if counts[operation] < allowed:
                problems.append(f"{name}: {counts[operation]} {operation!r} sites remain; lower {BASELINE} from {allowed}")
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="*", type=Path, help="repository source paths (default: the whole workspace)")
    args = parser.parse_args()
    visual = visual_crates(ROOT)
    baseline = json.loads((ROOT / BASELINE).read_text(encoding="utf-8"))
    paths = set(args.files) if args.files else set(candidates(ROOT)) | {Path(name) for name in baseline}
    errors = check(ROOT, paths, visual, baseline)
    if errors:
        sys.exit("\n".join(errors))
    print(f"PASS: desktop drawing stays within the {len(visual)} registered visual crates and the recorded sites.")


if __name__ == "__main__":
    main()
