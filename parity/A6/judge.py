"""Compare the public envelopes and the console around them. Preserve the order of lists and of output lines."""

import json
from pathlib import Path


def decode(text):
    try:
        return json.loads(text)
    except ValueError:
        return text


def lines(text):
    """A tool may print text or several JSON lines before the closing envelope."""
    whole = decode(text)
    if not isinstance(whole, str):
        return whole
    return [decode(line) for line in text.splitlines(keepends=True)]


def stable(value, root, key=""):
    if isinstance(value, dict):
        if key == "io.modelcontextprotocol/serverInfo" and isinstance(value.get("version"), str):
            value = dict(value, version=value["version"].split("+", 1)[0])
        return {name: stable(item, root, name) for name, item in value.items()}
    if isinstance(value, list):
        return [stable(item, root) for item in value]
    if key == "pid" and isinstance(value, int) and value > 0:
        return "<pid>"
    if isinstance(value, str):
        if key == "text" and value.startswith("{"):
            parsed = decode(value)
            if isinstance(parsed, dict):
                return stable(parsed, root)
        if key == "build" and "+" in value:
            return value.split("+", 1)[0] + "+<built>"
        for prefix in ("Z:" + root.as_posix(), "Z:" + root.as_posix().replace("/", "\\"), str(root), root.as_posix()):
            value = value.replace(prefix, "<run>")
        return value
    return value


def first(left, right, path="$"):
    if type(left) is not type(right):
        return path, left, right
    if isinstance(left, dict):
        # Show a different reply before a different build number, even when both changed.
        for key in sorted(left.keys() | right.keys(), key=lambda k: (k in {"_meta", "build", "version"}, k)):
            if key not in left or key not in right:
                return f"{path}.{key}", left.get(key, "<absent>"), right.get(key, "<absent>")
            diff = first(left[key], right[key], f"{path}.{key}")
            if diff:
                return diff
    elif isinstance(left, list):
        if len(left) != len(right):
            return path + ".length", len(left), len(right)
        for i, (a, b) in enumerate(zip(left, right)):
            diff = first(a, b, f"{path}[{i}]")
            if diff:
                return diff
    elif left != right:
        return path, left, right
    return None


def planted():
    answer = {"id": 7, "result": {"ok": False, "error": {"code": "path.protected", "message": "closed"},
                                  "rows": [1, 2], "answer": None}}
    line = json.dumps(answer)
    before = {"stdout": lines(line), "stderr": lines("first\nsecond\n"), "exit": 4}
    changes = [
        {"exit": 0}, {"stderr": lines("second\nfirst\n")}, {"stdout": lines("usage")},
        {"stdout": lines(line.replace("7", "8"))}, {"stdout": lines(line.replace("closed", "open"))},
        {"stdout": lines(line.replace("path.protected", "path.exists"))},
        {"stdout": lines(line.replace("[1, 2]", "[2, 1]"))},
        {"stdout": lines(line.replace("false", "0"))}, {"stdout": lines(line.replace(', "answer": null', ""))},
        {"stdout": lines(line.replace("null", "9"))},
    ]
    for change in changes:
        if not first(stable(before, Path.cwd()), stable(before | change, Path.cwd())):
            raise AssertionError(change)
    return len(changes)


def compare(left, right):
    """Keep both replies on disk so that the next difference can be read without another run."""
    differences = []
    for name in dict.fromkeys([*left, *right]):
        if name not in left or name not in right:
            differences.append((name, "absent", "rust" if name not in left else "ours"))
            continue
        diff = first(left[name], right[name])
        if diff:
            path, rust, ours = diff
            differences.append((name, path, repr(rust)[:180], repr(ours)[:180]))
    return differences
