"""Compares `parity_ns8` output against pull request #2060's `navy` / `battleplan-cli` output (Python 3.11+).

    python compare.py setups OURS.jsonl RUST.jsonl[,RUST2.jsonl...]
    python compare.py listed OURS.json RUST_REPLY.json
    python compare.py side OURS.json EXPECTED.json
"""
import json
import sys
from collections import Counter
from pathlib import Path


def diff_json(a, b, path="", out=None, limit=50):
    if out is None:
        out = []
    if len(out) >= limit:
        return out
    if type(a) is not type(b):
        out.append((path or "<root>", a, b))
        return out
    if isinstance(a, dict):
        for key in sorted(set(a) | set(b)):
            p = f"{path}.{key}" if path else key
            if key not in a:
                out.append((p, "<missing>", b[key]))
            elif key not in b:
                out.append((p, a[key], "<missing>"))
            else:
                diff_json(a[key], b[key], p, out, limit)
    elif isinstance(a, list):
        if len(a) != len(b):
            out.append((f"{path}.len", len(a), len(b)))
        for i in range(min(len(a), len(b))):
            diff_json(a[i], b[i], f"{path}[{i}]", out, limit)
    elif a != b:
        out.append((path or "<root>", a, b))
    return out


def normalize_path(path):
    out = []
    i = 0
    while i < len(path):
        if path[i] == "[":
            j = path.find("]", i)
            if j != -1:
                out.append("[*]")
                i = j + 1
                continue
        out.append(path[i])
        i += 1
    return "".join(out)


def load_jsonl(path):
    items = []
    for part in str(path).split(","):
        for line in Path(part).read_text(encoding="utf-8-sig").splitlines():
            if line.strip():
                obj = json.loads(line)
                items.append((obj["name"], obj["setup"]))
    return items


def cmp_setups(ours_path, rust_path):
    ours = load_jsonl(ours_path)
    rust = load_jsonl(rust_path)
    ours_map = dict(ours)
    rust_map = dict(rust)
    names = list(dict.fromkeys([n for n, _ in rust] + [n for n, _ in ours]))
    same = 0
    missing_ours = 0
    missing_rust = 0
    differ = 0
    kinds = Counter()
    examples = {}
    for name in names:
        if name not in ours_map:
            missing_ours += 1
            if "<missing-in-ours>" not in examples:
                examples["<missing-in-ours>"] = (name, None, None)
            continue
        if name not in rust_map:
            missing_rust += 1
            if "<extra-in-ours>" not in examples:
                examples["<extra-in-ours>"] = (name, None, None)
            continue
        diffs = diff_json(ours_map[name], rust_map[name])
        if not diffs:
            same += 1
        else:
            differ += 1
            for p, a, b in diffs:
                np = normalize_path(p)
                kinds[np] += 1
                if np not in examples:
                    examples[np] = (name, p, a, b)
    print(f"setups: ours={len(ours)} rust={len(rust)} same={same} differ={differ} missing_ours={missing_ours} extra_ours={missing_rust}")
    for np, count in kinds.most_common(30):
        name, p, a, b = examples[np]
        print(f"  {count:5d}x {np}  (e.g. {name} {p}: ours={a!r} vs rust={b!r})")
    return 0 if (differ == 0 and missing_ours == 0 and missing_rust == 0) else 1


def cmp_listed(ours_path, rust_path):
    ours = json.loads(Path(ours_path).read_text(encoding="utf-8"))
    rust_raw = json.loads(Path(rust_path).read_text(encoding="utf-8"))
    if "result" in rust_raw and "recorded" in rust_raw["result"]:
        rust = rust_raw["result"]["recorded"]
    elif "recorded" in rust_raw:
        rust = rust_raw["recorded"]
    else:
        rust = rust_raw
    diffs = diff_json(ours, rust, limit=100)
    print(
        f"listed: ours(fleets={len(ours.get('fleets', []))}, battles={len(ours.get('battles', []))}) "
        f"rust(fleets={len(rust.get('fleets', []))}, battles={len(rust.get('battles', []))}) "
        f"diffs={len(diffs)}"
    )
    for p, a, b in diffs[:30]:
        print(f"  {p}: ours={a!r} vs rust={b!r}")
    return 0 if not diffs else 1


def cmp_side(ours_path, expected_path):
    ours = json.loads(Path(ours_path).read_text(encoding="utf-8"))
    expected = json.loads(Path(expected_path).read_text(encoding="utf-8"))
    diffs = diff_json(ours, expected, limit=100)
    print(
        f"side: ours(nations={len(ours.get('nations', []))}, gaps={len(ours.get('gaps', []))}) "
        f"expected(nations={len(expected.get('nations', []))}, gaps={len(expected.get('gaps', []))}) "
        f"diffs={len(diffs)}"
    )
    for p, a, b in diffs[:30]:
        print(f"  {p}: ours={a!r} vs expected={b!r}")
    return 0 if not diffs else 1


def main(argv):
    if len(argv) != 4 or argv[1] not in ("setups", "listed", "side"):
        sys.exit(__doc__)
    if argv[1] == "setups":
        return cmp_setups(argv[2], argv[3])
    if argv[1] == "side":
        return cmp_side(argv[2], argv[3])
    return cmp_listed(argv[2], argv[3])


if __name__ == "__main__":
    sys.exit(main(sys.argv))
