"""Keep new desktop drawing in the editable dev-app packages (ADR 1416)."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

from check_support import blank_keep_newlines, mask_rust
from dev_visual import production_source, separate_crates, visual_crates, workspace_graph


ROOT = Path(__file__).resolve().parents[1]
BASELINE = "tools/visual-drawing-ratchet.json"
PRIMITIVES = {
    "scene-style": "the tokens and family styles every mark is drawn from",
    "scene-marks": "the marks and the scene builder every leaf emits",
    "scene-text": "the text shaping and measuring every text mark uses",
    "scene-render": "the renderer that rasterises a scene's marks",
    "scene-controls": "the controls kit's faces, metrics, timings and steps, without egui (ADR 1423)",
    "chrome-controls": "the controls kit's egui painters, egui style, focus ring and accessible roles (ADR 1423)",
    "widget-core": "the widget frame, panel, states, flags, icons, drawing context and paints every family draws with",
}
FOUNDATIONS = {
    "widget-data": "the values, formats and models a mark shows; it draws nothing and reads no dataset",
    "game-base": "the game's calendar and plain value types",
    "unheld": "the held-option type widget values carry",
    "replay-spool": "the encoding game-base's value types derive; it opens no recording",
    "replay-spool-derive": "the derive macro of that encoding",
}
SCREENS = ("SETTINGS", "CAMPAIGN_MAP", "ANALYTICS", "CAMPAIGNS", "COUNTRIES", "LIBRARY")
SCREEN_SOURCE = "crates/app-ui/src/chrome.rs"
DESIGN_COPY = {"crates/scene-style/src/generated.rs": "design.py's copy of the design sources, whose notes say where each role is drawn"}
STRING = re.compile(r'"[ \n]*"')
MARK = (r"(?:rect|gradient|radial|text|art(?:_lifted)?|line|dashed|area|tiled_area|band|sector|"
        r"turning_arc|arc|image|hatch|shadow|glass|group)")
SIGNALS = {
    "scene": r"\b(?:SceneBuilder|RectStyle)\s*::\s*(?:new|default|fill|stroke)\b|"
             r"&\s*(?:'\w+\s+)?mut\s+(?:scene_marks\s*::\s*)?SceneBuilder\b|"
             r"\bimpl\s+(?:widget_core\s*::\s*)?Family\s+for\b|"
             rf"\bout\s*\.\s*b\s*\.\s*{MARK}\s*\(|"
             rf"\.\s*{MARK}\s*\(\s*(?:scene_marks\s*::\s*)?Key\s*::",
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
BUILDER = re.compile(r"\b(\w+)\s*(?::\s*&\s*(?:'\w+\s+)?mut\s+|=\s*)"
                     r"(?:scene_marks\s*::\s*)?SceneBuilder\b")
TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
DELIMITER = re.compile(r"[{};]")


def mask(text, spans):
    parts = []
    start = 0
    for left, right in spans:
        parts.extend((text[start:left], blank_keep_newlines(text[left:right])))
        start = right
    return "".join(parts) + text[start:]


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
    code = mask_rust(text)
    code = mask(code, test_items(code))
    names = sorted(set(BUILDER.findall(code)))
    pattern = SITE
    if names:
        call = rf"\b(?:{'|'.join(names)})\s*\.\s*{MARK}\s*\("
        pattern = re.compile(SITE.pattern + rf"|(?P<builder>{call})")
    found = []
    for match in pattern.finditer(code):
        kind, operation = match.lastgroup, match[0]
        if kind == "builder":
            kind, operation = "scene", "SceneBuilder." + operation.split(".", 1)[1].lstrip()
        found.append((kind, code.count("\n", 0, match.start()) + 1, operation))
    return found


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
    compact = re.compile("|".join(SIGNALS.values()).replace(r"\b", "").replace(r"\s*", "").replace(r"\s+", ""))
    return [path for path in paths if production_source(path) and (root / path).is_file()
            and compact.search("".join((root / path).read_text(encoding="utf-8").split()))]


def screens(root):
    source = (root / SCREEN_SOURCE).read_text(encoding="utf-8") if (root / SCREEN_SOURCE).is_file() else ""
    titles = {}
    for name in SCREENS:
        found = re.search(rf"\bpub const {name}: &str = \"([^\"]+)\";", source)
        if not found:
            raise SystemExit(f"{SCREEN_SOURCE}: name the screen title {name}, which {Path(__file__).name} reads")
        titles[name] = found[1]
    return titles


def strings(text):
    code = mask(mask_rust(text), test_items(mask_rust(text)))
    for match in STRING.finditer(code):
        yield code.count("\n", 0, match.start()) + 1, text[match.start() + 1:match.end() - 1]


def primitive_problems(root, graph, visual, separate, titles, primitives=PRIMITIVES, foundations=FOUNDATIONS):
    problems = []
    allowed = set(primitives) | set(foundations)
    for name in sorted(set(primitives) | set(foundations)):
        if name not in graph:
            problems.append(f"{name}: named in {Path(__file__).name} but no workspace crate has that name")
    for name in sorted(primitives):
        if name in visual or name in separate:
            problems.append(f"{name}: a drawing primitive is not also a registered visual leaf or a separate binary")
        if name not in graph:
            continue
        pending, seen = [(name, [name])], {name}
        while pending:
            crate, path = pending.pop()
            for dependency in sorted(graph[crate]):
                if dependency in seen:
                    continue
                seen.add(dependency)
                if dependency not in allowed:
                    problems.append(f"{' -> '.join(path + [dependency])}: a drawing primitive depends only on primitives and foundations, "
                                    f"so it holds no view logic and reads no dataset; move what needs {dependency} out of {name}")
                    continue
                pending.append((dependency, path + [dependency]))
        folder = root / "crates" / name
        for source in sorted(folder.rglob("*.rs")) if folder.is_dir() else ():
            relative = source.relative_to(root)
            if not production_source(relative) or relative.as_posix() in DESIGN_COPY:
                continue
            for line, literal in strings(source.read_text(encoding="utf-8")):
                for title in titles.values():
                    if re.search(rf"(?<!\w){re.escape(title)}(?!\w)", literal):
                        problems.append(f"{relative.as_posix()}:{line}: names the screen {title!r}; a drawing primitive names no product screen")
    return problems


def check(root, paths, visual, baseline, separate=frozenset(), primitives=frozenset()):
    problems = []
    for path in sorted(paths):
        if len(path.parts) < 3 or path.parts[0] != "crates" or not production_source(path):
            continue
        name = path.as_posix()
        owner = path.parts[1]
        if owner in visual or owner in separate or owner in primitives:
            if name in baseline:
                kind = "registered visual crate" if owner in visual else "separate binary" if owner in separate else "drawing primitive"
                problems.append(f"{name}: {kind}; remove the obsolete entry from {BASELINE}")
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
    separate = separate_crates(ROOT)
    graph, _ = workspace_graph(ROOT)
    errors = primitive_problems(ROOT, graph, visual, separate, screens(ROOT))
    errors += check(ROOT, paths, visual, baseline, separate, set(PRIMITIVES))
    if errors:
        sys.exit("\n".join(errors))
    print(f"PASS: desktop drawing stays within the {len(visual)} registered visual crates, the {len(PRIMITIVES)} drawing primitives and the recorded sites.")


if __name__ == "__main__":
    main()
