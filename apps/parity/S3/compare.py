"""Compares unit S3 (effect descriptions and power-balance range effects) against `reference.exe texts`.

    python apps/parity/S3/compare.py diff RUST BLOOD [--toml parity/S3.toml] [--kinds effects,extra,localisation,triggers,cards,ranges] [--only PREFIX] [--language english] [--limit 40]
    python apps/parity/S3/compare.py check-strict
    python apps/parity/S3/compare.py wrong-tree CHECKOUT
    python apps/parity/S3/compare.py wrongs RUST WRONG.EXE GAME USER RECORDING HOURS [ONLY]
"""
import argparse
import collections
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib

SWITCH = "s3-wrong-value-on="
SWITCHED = f"""
/// Which wrong value is on: a byte of the finished program that the comparison changes.
priv const WRONG_VALUE: str = "{SWITCH}!"
fn is_wrong(at: u8) -> bool {{ WRONG_VALUE.byte(std.u64.black_box({len(SWITCH)})).black_box() == at }}
"""

WRONG = [
    ("blocks", "if several { inner = indent + 1 }", "if several && !ON { inner = indent + 1 }"),
    ("blocks", "if lines_in(text) < 2 { indented(", "if lines_in(text) < (if ON { 1 } else { 2 }) { indented("),
    ("buildings", 'let instant = content.parser.read_bool_field(fields, "instant_build", true)', 'let instant = content.parser.read_bool_field(fields, "instant_build", !ON)'),
    ("decisions", 'if days < 0 { "REMOVE_DAYS_TO_MISSION" }', 'if (days < 0) != ON { "REMOVE_DAYS_TO_MISSION" }'),
    ("diplomacy", "let target = telling.country_name(mut w, aimed, false)?", "let target = telling.country_name(mut w, aimed, ON)?"),
    ("ideas", 'let count = whole_time(telling.scoped_value(mut w, own.value.scalar() ?? b"", scopes)?)', 'let count = whole_time(telling.scoped_value(mut w, own.value.scalar() ?? b"", scopes)?) + (if ON { 1 } else { 0 })'),
    ("politics", 'key.push_str("_noun")', 'key.push_str(if ON { "" } else { "_noun" })'),
    ("states", 'if value > 0 { "EFFECT_ADD_EXTRA_STATE_SHARED_BUILDING_SLOTS" }', 'if (value > 0) != ON { "EFFECT_ADD_EXTRA_STATE_SHARED_BUILDING_SLOTS" }'),
    ("designs", 'if amount > 0 { "EFFECT_ADD_EQUIPMENT_TO_STOCKPILE" }', 'if (amount > 0) != ON { "EFFECT_ADD_EQUIPMENT_TO_STOCKPILE" }'),
    ("technology", "if defined { telling.localised(mut w, candidate, [], scopes, false)? }", "if defined && !ON { telling.localised(mut w, candidate, [], scopes, false)? }"),
]

REQUIRED_EFFECT_CATEGORIES = (
    "common/national_focus/",
    "common/decisions/",
    "events/",
    "common/ideas/",
    "common/technologies/",
    "common/special_projects/",
    "common/bop/",
)

EMPTY_SHA256 = "0\te3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
SCIENTIST_REFUSAL_SUFFIX = "effect every_active_scientist: key every_active_scientist: effect key every_active_scientist description is unsupported"
REFUSAL_LINE_RE = re.compile(r"^refused (\d+): (.*)$")


def program(exe):
    return [*(["wine"] if sys.platform == "linux" else []), exe]


def unquote_rust_str(raw):
    if len(raw) < 2 or raw[0] != '"' or raw[-1] != '"':
        return None
    inner = raw[1:-1]
    out = []
    i = 0
    n = len(inner)
    while i < n:
        ch = inner[i]
        if ch != "\\":
            out.append(ch)
            i += 1
            continue
        i += 1
        if i >= n:
            return None
        esc = inner[i]
        i += 1
        if esc == "n":
            out.append("\n")
        elif esc == "r":
            out.append("\r")
        elif esc == "t":
            out.append("\t")
        elif esc == "\\":
            out.append("\\")
        elif esc == '"':
            out.append('"')
        elif esc == "'":
            out.append("'")
        elif esc == "0":
            out.append("\0")
        elif esc == "x" and i + 2 <= n:
            out.append(chr(int(inner[i : i + 2], 16)))
            i += 2
        elif esc == "u" and i < n and inner[i] == "{":
            end = inner.find("}", i + 1)
            if end < 0:
                return None
            out.append(chr(int(inner[i + 1 : end], 16)))
            i = end + 1
        else:
            out.append(esc)
    return "".join(out)


def split_body_and_refusals(ended, payload):
    text = unquote_rust_str(payload)
    if text is None:
        return None, None
    if ended == "said":
        return text, {}
    lines = text.split("\n")
    refusals = {}
    cut = len(lines)
    while cut > 0:
        m = REFUSAL_LINE_RE.match(lines[cut - 1])
        if not m:
            break
        if m.group(2) in refusals:
            return None, None
        refusals[m.group(2)] = int(m.group(1))
        cut -= 1
    body = "\n".join(lines[:cut])
    return body, refusals


def is_empty_said(val):
    if val is None or val[0] != "said":
        return False
    return val[1] == '""' or val[1] == EMPTY_SHA256


def is_refused_val(val):
    return val is not None and val[0] in ("partly", "refused")


def lost_duration(rules, key, answer):
    """Rust leaves NUM blank. Matching that text would lose the game's duration again."""
    if not any(kind == "timed_modifier_days" and approved and (not days or key[0] in days)
               for _, approved, kind, _, days in rules):
        return False
    body, _ = split_body_and_refusals(*answer)
    return body is not None and any(blank in body for blank in ("( days)", "(\xa0д.)", "（日）"))


def load_lines(path, only=""):
    held = {}
    duplicates = collections.Counter()
    malformed = 0
    if not path.exists():
        return held, duplicates, malformed
    kind = path.parent.name.partition("@")[0]
    statuses = {
        "localisation": ("said", "refused"),
        "ranges": ("said", "refused"),
        "triggers": ("true", "false", "unknown"),
    }.get(kind, ("said", "partly"))
    for line in path.read_text(encoding="utf8").split("\n"):
        if not line:
            continue
        parts = line.split("\t", 3)
        if (len(parts) < 4 or not parts[0] or not parts[1].isascii() or not parts[1].isdecimal()
                or parts[2] not in statuses or not parts[3]):
            malformed += 1
            continue
        if not parts[0].startswith(only):
            continue
        key = (parts[0], parts[1])
        if key in held:
            duplicates[key] += 1
        held[key] = (parts[2], parts[3])
    return held, duplicates, malformed


def load_allowed(toml_path, language="english"):
    if not toml_path:
        return []
    data = tomllib.loads(pathlib.Path(toml_path).read_text(encoding="utf8"))
    rules = []
    for entry in data.get("allowed", []):
        kind = entry.get("kind", "regex")
        pat = entry.get("pattern", "")
        rx = re.compile(pat) if pat else None
        replacements = entry.get("replacements", [])
        if kind == "timed_modifier_days":
            replacements = entry.get("days", {})
        if kind in ("country_name_pools", "building_by_tag", "told_beside_a_refusal"):
            replacements = [
                {**review, "sha256": review["sha256"][language]}
                for review in replacements if language in review["sha256"]
            ]
        rules.append((entry.get("where", ""), entry.get("approved") is True, kind, rx, replacements))
    return rules


def matches_scientist_rule(replacements, hour, key, rust_val, blood_val):
    r_body, r_refs = split_body_and_refusals(rust_val[0], rust_val[1])
    b_body, b_refs = split_body_and_refusals(blood_val[0], blood_val[1])
    if r_body is None or b_body is None:
        return False
    if rust_val[0] != "partly":
        return False
    sci_keys = [k for k in r_refs if k.endswith(SCIENTIST_REFUSAL_SUFFIX)]
    if len(sci_keys) != 1 or r_refs[sci_keys[0]] != 1:
        return False
    if any(k.endswith(SCIENTIST_REFUSAL_SUFFIX) for k in b_refs):
        return False
    other_r_refs = {k: v for k, v in r_refs.items() if not k.endswith(SCIENTIST_REFUSAL_SUFFIX)}
    if other_r_refs != b_refs:
        return False
    expected_blood_ended = "partly" if b_refs else "said"
    if blood_val[0] != expected_blood_ended:
        return False
    # A refusal identifies the missing renderer, but supplies no evidence of the
    # right replacement. Require the reviewed row and both bodies verbatim.
    return r_body != b_body and dict(hour=hour, name=key[0], country=key[1], before=r_body, after=b_body) in replacements


# The NUM argument of EFFECT_ADD_DYMAMIC_MODIFIER_WITH_DAYS, with its native punctuation.
BLANK_DAYS = re.compile(r"(?<=\()(?=(?: days|\xa0д\.)\))|(?<=（)(?=日）)")
TAGGED = "multiple matching targets need the ordered building roster"


def filled_days(expected, rust_val, blood_val):
    """Only fill a blank NUM. Repeated scopes can apply the same script value to several states."""
    if not expected or rust_val[0] != blood_val[0]:
        return False
    r_body, r_refs = split_body_and_refusals(*rust_val)
    b_body, b_refs = split_body_and_refusals(*blood_val)
    if r_body is None or b_body is None or r_refs != b_refs:
        return False
    if rust_val[0] != ("partly" if r_refs else "said"):
        return False
    blanks = len(BLANK_DAYS.findall(r_body))
    wanted = [expected] * blanks if isinstance(expected, int) else expected
    if not blanks or blanks != len(wanted):
        return False
    days = iter(wanted)
    return BLANK_DAYS.sub(lambda _: f"\x11H{next(days)}\x11!", r_body) == b_body


def matches_allowed(rules, hour, key, rust_val, blood_val):
    if not hour.startswith(("effects@", "extra@", "cards@")):
        return None
    hay = f"{key[0]}\t{rust_val[0]}\t{rust_val[1]}\t{blood_val[0]}\t{blood_val[1]}"
    for where, approved, kind, rx, replacements in rules:
        if kind == "rust_missing_every_active_scientist":
            if matches_scientist_rule(replacements, hour, key, rust_val, blood_val):
                return where, approved
        elif kind == "timed_modifier_days":
            if SCIENTIST_REFUSAL_SUFFIX not in rust_val[1] and filled_days(replacements.get(key[0]), rust_val, blood_val):
                return where, approved
        elif rx is not None and rx.search(hay):
            return where, approved
    return None


def reviewed_blocks(rules, hour, rust, blood, names, errors, only):
    """Rust omitted these lines. Compare each reviewed (key, country) pair including all text and refusals."""
    present_countries = {key[1] for key in rust} | {key[1] for key in blood}
    accepted = {}
    for where, approved, kind, _, replacements in rules:
        if kind not in ("building_by_tag", "told_beside_a_refusal"):
            continue
        for review in replacements:
            if hour not in review["hours"]:
                continue
            name = review["name"]
            if only and not name.startswith(only):
                continue
            for country, digest in sorted(review["sha256"].items()):
                key = (name, country)
                if only and country not in present_countries and key not in rust and key not in blood:
                    continue
                if key in names:
                    continue
                encoded = json.dumps([key, rust.get(key), blood.get(key)], separators=(",", ":")).encode()
                if hashlib.sha256(encoded).hexdigest() != digest:
                    errors.append(f"{hour}: changed or missing reviewed {kind} in {name} (country {country})")
                    continue
                accepted[key] = (where, approved)
    return accepted


def reviewed_names(rules, hour, rust, blood, errors, only):
    """Check the selected blocks even when both renderers now give the same answer."""
    names = {}
    for where, approved, kind, _, replacements in rules:
        if kind != "country_name_pools":
            continue
        for review in replacements:
            if hour not in review["hours"] or not review["name"].startswith(only):
                continue
            keys = [(review["name"], country) for country in review["countries"]]
            pairs = [(key, rust.get(key), blood.get(key)) for key in keys]
            encoded = json.dumps(pairs, separators=(",", ":")).encode()
            if hashlib.sha256(encoded).hexdigest() != review["sha256"]:
                errors.append(f"{hour}: changed or missing reviewed advisor names in {review['name']}")
                continue
            names.update(dict.fromkeys(keys, (where, approved)))
    return names


def cmd_diff(args):
    rust_dir, blood_dir = pathlib.Path(args.rust), pathlib.Path(args.blood)
    rules = load_allowed(args.toml, getattr(args, "language", "english"))
    kinds = [k.strip() for k in args.kinds.split(",") if k.strip()]
    only = args.only if args.only and args.only != "-" else ""
    total_compared = 0
    total_equal = 0
    total_empty_both = 0
    total_refused_both = 0
    total_allowed = 0
    total_unapproved = 0
    total_diff = 0
    strict_errors = []
    allowed_counts = collections.Counter()
    unapproved_counts = collections.Counter()
    diff_groups = collections.Counter()
    diff_samples = {}
    schedule = collections.defaultdict(set)

    for kind in kinds:
        r_folders = {p.name for p in rust_dir.glob(f"{kind}@*") if p.is_dir()}
        b_folders = {p.name for p in blood_dir.glob(f"{kind}@*") if p.is_dir()}
        for extra in sorted(b_folders - r_folders):
            strict_errors.append(f"extra blood folder: {extra}")
        for missing in sorted(r_folders - b_folders):
            strict_errors.append(f"missing blood folder: {missing}")
        if not r_folders and not b_folders:
            strict_errors.append(f"no folders found for kind '{kind}'")

        for folder in sorted(r_folders | b_folders):
            if not re.fullmatch(rf"{re.escape(kind)}@[0-9]+", folder):
                strict_errors.append(f"invalid branch in {folder}")
            rf = rust_dir / folder
            bf = blood_dir / folder
            r_files = {p.name for p in rf.glob("*.txt")} if rf.is_dir() else set()
            b_files = {p.name for p in bf.glob("*.txt")} if bf.is_dir() else set()
            for fname in r_files | b_files:
                if not re.fullmatch(r"-?[0-9]+\.txt", fname):
                    strict_errors.append(f"invalid hour in {folder}/{fname}")
                schedule[(folder.split("@", 1)[1], fname)].add(kind)
            if not r_files and not b_files:
                strict_errors.append(f"no hours in {folder}")
            for extra in sorted(b_files - r_files):
                strict_errors.append(f"extra blood hour: {folder}/{extra}")
            for missing in sorted(r_files - b_files):
                strict_errors.append(f"missing blood hour: {folder}/{missing}")

            for fname in sorted(r_files & b_files):
                rfile = rf / fname
                bfile = bf / fname
                a, a_dups, a_bad = load_lines(rfile, only)
                b, b_dups, b_bad = load_lines(bfile, only)
                for side, rows in (("rust", a), ("blood", b)):
                    if not rows:
                        strict_errors.append(f"no requested rows in {side} {folder}/{fname} (prefix {only!r})")
                if (only or kind == "localisation") and a and a == b and all(map(is_empty_said, a.values())):
                    strict_errors.append(f"only empty answers in {folder}/{fname} (prefix {only!r})")
                if a_bad:
                    strict_errors.append(f"malformed rows in rust {folder}/{fname}: {a_bad}")
                if b_bad:
                    strict_errors.append(f"malformed rows in blood {folder}/{fname}: {b_bad}")
                for key, extra_n in sorted(a_dups.items()):
                    strict_errors.append(f"duplicate row in rust {folder}/{fname}: {key[0]} (country {key[1]}) repeated {extra_n + 1}x")
                for key, extra_n in sorted(b_dups.items()):
                    strict_errors.append(f"duplicate row in blood {folder}/{fname}: {key[0]} (country {key[1]}) repeated {extra_n + 1}x")

                if kind == "effects" and not only:
                    for side_name, rows in (("rust", a), ("blood", b)):
                        for cat in REQUIRED_EFFECT_CATEGORIES:
                            if not any(k[0].startswith(cat) for k in rows):
                                strict_errors.append(f"missing category {cat} in {side_name} {folder}/{fname}")
                if kind == "extra" and not only:
                    for side_name, rows in (("rust", a), ("blood", b)):
                        endings = {name.rsplit(".", 1)[-1].lower() for name, _ in rows}
                        for effect in ("on_research_complete", "on_activate", "on_deactivate"):
                            if effect not in endings:
                                strict_errors.append(f"missing {effect} in {side_name} {folder}/{fname}")

                keys = sorted(set(a.keys()) | set(b.keys()))
                hour = f"{folder}/{fname}"
                names = reviewed_names(rules, hour, a, b, strict_errors, only)
                names.update(reviewed_blocks(rules, hour, a, b, names, strict_errors, only))
                k_eq = k_al = k_un = k_df = k_emp = k_ref = 0
                for key in keys:
                    total_compared += 1
                    ra = a.get(key)
                    rb = b.get(key)
                    if ra == rb:
                        if kind == "effects" and lost_duration(rules, key, rb):
                            strict_errors.append(f"{hour}: missing duration in {key[0]} (country {key[1]})")
                        total_equal += 1
                        k_eq += 1
                        if is_empty_said(ra):
                            total_empty_both += 1
                            k_emp += 1
                        if is_refused_val(ra):
                            total_refused_both += 1
                            k_ref += 1
                        continue
                    if ra is not None and rb is not None:
                        hit = names.get(key) or matches_allowed(rules, hour, key, ra, rb)
                        if hit is not None:
                            where, approved = hit
                            if approved:
                                total_allowed += 1
                                k_al += 1
                                allowed_counts[where] += 1
                            else:
                                total_unapproved += 1
                                k_un += 1
                                unapproved_counts[where] += 1
                            continue
                    total_diff += 1
                    k_df += 1
                    sig_r = "(missing)" if ra is None else f"{ra[0]}:{re.sub(r'[0-9]+', '#', ra[1][:120])}"
                    sig_b = "(missing)" if rb is None else f"{rb[0]}:{re.sub(r'[0-9]+', '#', rb[1][:120])}"
                    gkey = (kind, sig_r, sig_b)
                    diff_groups[gkey] += 1
                    if gkey not in diff_samples:
                        diff_samples[gkey] = (f"{folder}/{fname}", key, ra, rb)
                print(
                    f"{folder}/{fname}: compared={len(keys)} equal={k_eq} empty_both={k_emp} "
                    f"refused_both={k_ref} allowed={k_al} unapproved={k_un} different={k_df}"
                )

    for (branch, fname), present in sorted(schedule.items()):
        for kind in sorted(set(kinds) - present):
            strict_errors.append(f"missing on both sides: {kind}@{branch}/{fname} (present for {', '.join(sorted(present))})")
    print(
        f"TOTAL: compared={total_compared} equal={total_equal} empty_both={total_empty_both} "
        f"refused_both={total_refused_both} allowed={total_allowed} unapproved={total_unapproved} "
        f"different={total_diff} strict_errors={len(strict_errors)}"
    )
    for err in strict_errors[: args.limit]:
        print(f"  STRICT ERROR: {err}")
    for where, count in allowed_counts.most_common():
        print(f"  allowed (approved): {count}  [{where}]")
    for where, count in unapproved_counts.most_common():
        print(f"  UNAPPROVED rule hit: {count}  [{where}]")
    for gkey, count in diff_groups.most_common(args.limit):
        where, (name, country), ra, rb = diff_samples[gkey]
        print(f"--- [{count}x] {where} {name} (country {country}) ---")
        print(f"  rust : {None if ra is None else ra[0]} {None if ra is None else ra[1][:300]}")
        print(f"  blood: {None if rb is None else rb[0]} {None if rb is None else rb[1][:300]}")
    if strict_errors or total_diff or total_unapproved or total_compared == 0:
        return 1
    return 0


def cmd_check_strict(_args):
    """Prove the judge accepts the reviewed pair and rejects changes on either side."""
    base_rows = [
        ("common/national_focus/a.txt:1 focus.completion_reward", "1", "said", '"Gain 10 PP"'),
        ("common/decisions/a.txt:1 dec.complete_effect", "1", "said", '""'),
        ("events/a.txt:1 ev.option", "1", "said", '"Option text"'),
        ("common/ideas/a.txt:1 idea.on_add", "1", "said", '"Idea text"'),
        ("common/technologies/a.txt:1 tech.effect", "1", "said", '"Tech text"'),
        ("common/special_projects/a.txt:1 sp.effect", "1", "said", '"Project text"'),
        ("common/bop/a.txt:1 bop.effect", "1", "said", '"Bop text"'),
        (
            "common/decisions/sci.txt:2 sci.complete_effect",
            "1",
            "partly",
            f'"Before line\\nrefused 1: a block of effects {SCIENTIST_REFUSAL_SUFFIX}"',
        ),
    ]
    blood_base_rows = list(base_rows[:-1]) + [
        (
            "common/decisions/sci.txt:2 sci.complete_effect",
            "1",
            "said",
            '"Before line\\nEvery Active Scientist:\\n   Gain 10 XP"',
        ),
    ]
    approved_toml = (
        '[[allowed]]\n'
        'where = "every_active_scientist"\n'
        'kind = "rust_missing_every_active_scientist"\n'
        'approved = true\n'
        '[[allowed.replacements]]\n'
        'hour = "effects@0/60760000.txt"\n'
        'name = "common/decisions/sci.txt:2 sci.complete_effect"\n'
        'country = "1"\n'
        'before = "Before line"\n'
        'after = "Before line\\nEvery Active Scientist:\\n   Gain 10 XP"\n'
    )

    def write_dir(root, rows, hour="60760000.txt"):
        d = root / "effects@0"
        d.mkdir(parents=True, exist_ok=True)
        (d / hour).write_text("\n".join("\t".join(r) for r in rows) + "\n", encoding="utf8")

    def run_case(rust_d, blood_d, toml_p, kinds="effects", only=""):
        ns = argparse.Namespace(rust=str(rust_d), blood=str(blood_d), toml=str(toml_p), kinds=kinds, only=only, limit=20)
        return cmd_diff(ns)

    with tempfile.TemporaryDirectory(prefix="s3-strict-") as td:
        tmp = pathlib.Path(td)
        toml_ok = tmp / "ok.toml"
        toml_ok.write_text(approved_toml, encoding="utf8")

        # 0. Clean baseline with only the approved scientist exception must PASS.
        r0, b0 = tmp / "r0", tmp / "b0"
        write_dir(r0, base_rows)
        write_dir(b0, blood_base_rows)
        rc0 = run_case(r0, b0, toml_ok)
        assert rc0 == 0, f"clean baseline failed with rc={rc0}"
        print("OK [baseline]: clean run with approved scientist exception passed (rc=0)")

        # Equal renderings are a regression too if both now leave the number blank.
        duration = tmp / "duration.toml"
        duration.write_text(approved_toml + '[[allowed]]\nkind = "timed_modifier_days"\napproved = true\n'
                            f'days."{base_rows[0][0]}" = 70\n', encoding="utf8")
        for blank in ("( days)", r"(\u{a0}д.)", "（日）"):
            same = (*base_rows[0][:2], "partly", f'"Add X {blank}\\nrefused 1: unknown"')
            write_dir(r0, [same, *base_rows[1:]])
            write_dir(b0, [same, *blood_base_rows[1:]])
            assert run_case(r0, b0, duration) != 0
        write_dir(r0, base_rows)
        write_dir(b0, blood_base_rows)

        # 1. Extra hour in Blood must FAIL.
        r1, b1 = tmp / "r1", tmp / "b1"
        write_dir(r1, base_rows)
        write_dir(b1, blood_base_rows)
        write_dir(b1, blood_base_rows, hour="99999999.txt")
        rc1 = run_case(r1, b1, toml_ok)
        assert rc1 != 0, "FAILED to catch extra hour!"
        print("OK [1/5 extra hour]: caught (rc=1)")

        # 2. Missing category (drop common/bop/) must FAIL.
        r2, b2 = tmp / "r2", tmp / "b2"
        write_dir(r2, [r for r in base_rows if not r[0].startswith("common/bop/")])
        write_dir(b2, [r for r in blood_base_rows if not r[0].startswith("common/bop/")])
        rc2 = run_case(r2, b2, toml_ok)
        assert rc2 != 0, "FAILED to catch missing category!"
        print("OK [2/5 missing category]: caught (rc=1)")

        # 3. Duplicate row must FAIL.
        r3, b3 = tmp / "r3", tmp / "b3"
        write_dir(r3, base_rows)
        write_dir(b3, blood_base_rows + [blood_base_rows[0]])
        rc3 = run_case(r3, b3, toml_ok)
        assert rc3 != 0, "FAILED to catch duplicate row!"
        print("OK [3/5 duplicate row]: caught (rc=1)")

        # 4. Other change beside the one agreed every_active_scientist exception must FAIL.
        r4, b4 = tmp / "r4", tmp / "b4"
        write_dir(r4, base_rows)
        tampered = list(blood_base_rows[:-1]) + [
            (
                "common/decisions/sci.txt:2 sci.complete_effect",
                "1",
                "said",
                '"CHANGED line\\nEvery Active Scientist:\\n   Gain 10 XP"',
            ),
        ]
        write_dir(b4, tampered)
        rc4 = run_case(r4, b4, toml_ok)
        assert rc4 != 0, "FAILED to catch extra text change beside every_active_scientist!"
        r4b, b4b = tmp / "r4b", tmp / "b4b"
        write_dir(r4b, base_rows)
        tampered_ref = list(blood_base_rows[:-1]) + [
            (
                "common/decisions/sci.txt:2 sci.complete_effect",
                "1",
                "partly",
                '"Before line\\nEvery Active Scientist:\\n   Gain 10 XP\\nrefused 1: extra unrelated refusal"',
            ),
        ]
        write_dir(b4b, tampered_ref)
        rc4b = run_case(r4b, b4b, toml_ok)
        assert rc4b != 0, "FAILED to catch extra refusal beside every_active_scientist!"
        print("OK [4/5 extra change beside exception]: caught both text and refusal tampering (rc=1)")

        # 5. Unapproved rule (approved = false) must FAIL.
        r5, b5 = tmp / "r5", tmp / "b5"
        write_dir(r5, base_rows)
        write_dir(b5, blood_base_rows)
        toml_un = tmp / "unapproved.toml"
        toml_un.write_text(approved_toml.replace("approved = true", "approved = false"), encoding="utf8")
        rc5 = run_case(r5, b5, toml_un)
        assert rc5 != 0, "FAILED to reject unapproved rule!"
        print("OK [5/5 unapproved rule]: caught (rc=1)")

        for text in ['"Before line"', '"Before line\\nInvented reward"', '"Before line\\nEvery Active Scientist:\\n   Gain 11 XP"']:
            write_dir(b0, base_rows[:-1] + [(*blood_base_rows[-1][:3], text)])
            assert run_case(r0, b0, toml_ok) != 0, f"accepted unreviewed scientist replacement {text}"
        print("OK missing, invented and changed scientist rewards rejected")

        # An advisor name is the only change, and every byte of it was reviewed.
        r_name, b_name = tmp / "r-name", tmp / "b-name"
        key = ("common/scripted_effects/PRC_a.txt:1 upgrade.hidden_effect", "1")
        blank = ("said", r'"Add \u{11}Y\u{11}!"')
        filled = ("said", r'"Add \u{11}YFirst Last\u{11}!"')
        pair = json.dumps([(key, blank, filled)], separators=(",", ":")).encode()
        toml_name = tmp / "names.toml"
        toml_name.write_text(
            '[[allowed]]\nkind = "country_name_pools"\napproved = true\n'
            '[[allowed.replacements]]\nhours = ["effects@0/60760000.txt"]\n'
            f'name = "{key[0]}"\ncountries = ["1"]\nsha256 = {{ english = "{hashlib.sha256(pair).hexdigest()}" }}\n', encoding="utf8"
        )
        write_dir(r_name, [(*key, *blank), *base_rows])
        write_dir(b_name, [(*key, *filled), *base_rows])
        assert run_case(r_name, b_name, toml_name) == 0
        for value in (blank, ("said", filled[1].replace("First", "Wrong")), ("said", filled[1].replace("Add", "Lose"))):
            write_dir(b_name, [(*key, *value), *base_rows])
            assert run_case(r_name, b_name, toml_name) != 0
        prefix = "common/scripted_effects/PRC_"
        write_dir(r_name, [(*key, *blank)])
        write_dir(b_name, [(*key, *blank)])
        assert run_case(r_name, b_name, toml_name, only=prefix) != 0
        write_dir(b_name, [(*key, *filled)])
        assert run_case(r_name, b_name, toml_name, only=prefix) == 0
        assert run_case(r_name, b_name, toml_name, only="events/SEA_") != 0
        print("OK missing, altered or unrelated changes to advisor rows rejected")

        # The three mends of the raid windows: what the app tells and refuses has to stay.
        key = base_rows[0][:2]
        r_mend, b_mend, toml_mend = tmp / "r-mend", tmp / "b-mend", tmp / "mend.toml"
        no = "\\nrefused 1: a block of effects effect"
        partial = ("partly", f'"First{no} a: key a: unknown"')
        told = ("partly", f'"First\\nGER:\\n   Second{no} a: unknown"')
        tagged = ("partly", f'"First{no} damage_building: {TAGGED}"')
        repaired = ("said", '"First\\nDamage"')

        def reviewed(kind, before, after, pair_key=key):
            encoded = json.dumps([pair_key, before, after], separators=(",", ":")).encode()
            return (f'[[allowed]]\nkind = "{kind}"\napproved = true\n'
                    '[[allowed.replacements]]\nhours = ["effects@0/60760000.txt"]\n'
                    f'name = "{pair_key[0]}"\n'
                    f'sha256.english = {{ "{pair_key[1]}" = "{hashlib.sha256(encoded).hexdigest()}" }}\n')

        duration_rule = ('[[allowed]]\nkind = "timed_modifier_days"\napproved = true\n'
                         f'days."{key[0]}" = 70\n')
        for before, after, good in [
            (("said", r'"Add X ( days)\nEnd"'), ("said", r'"Add X (\u{11}H70\u{11}! days)\nEnd"'), True),
            (("said", r'"Add X ( days)\nEnd"'), ("said", r'"Add Y (\u{11}H70\u{11}! days)\nEnd"'), False),
            (("said", r'"Да (\u{a0}д.)"'), ("said", r'"Да (\u{11}H70\u{11}!\u{a0}д.)"'), True),
            (("said", r'"获得（日）"'), ("said", r'"获得（\u{11}H70\u{11}!日）"'), True),
            (("said", r'"获得（日）"'), ("said", r'"减少（\u{11}H70\u{11}!日）"'), False),
            (("said", r'"Add X (\u{11}H10\u{11}! days)"'), ("said", r'"Add X (\u{11}H70\u{11}! days)"'), False),
            (partial, told, True),
            (partial, ("partly", told[1].replace("refused 1:", "refused 2:")), False),
            (partial, ("partly", told[1].replace(no, "\\nLost 999 factories" + no)), False),
            (partial, ("partly", told[1][:-1] + no + ' b: unknown"'), False),
            (partial, ("partly", told[1].replace("Second", "Third")), False),
            (("said", r'"Add X ( days)\nEnd"'), ("said", r'"Add X (\u{11}H71\u{11}! days)\nEnd"'), False),
            (("said", r'"A ( days) B ( days)"'), ("said", r'"A (\u{11}H70\u{11}! days) B ( days)"'), False),
            (("partly", f'"First (\\u{{11}}H10\\u{{11}}! days){no} a: unknown"'), ("partly", f'"First (\\u{{11}}H70\\u{{11}}! days){no} a: unknown"'), False),
            (("partly", f'"{no} a: key a: unknown"'), ("partly", f'"{no} a: different"'), False),
            (("partly", f'"{no} a: key a: unknown"'), ("partly", f'"{no} a: unknown{no} b: unknown"'), False),
            (("partly", f'"First{no} a: key a: unknown"'), ("partly", f'"GER:\\n   Second{no} a: unknown"'), False),
            (("partly", f'"First{no} a: key a: unknown"'), ("partly", f'"First\\nSecond{no} b: unknown"'), False),
            (("partly", f'"First{no} a: key a: unknown"'), ("said", '"First\\nSecond"'), False),
            (tagged, repaired, True),
            (("partly", f'"First{no} damage_building: {TAGGED}{no} a: unknown"'), ("said", '"First\\nDamage"'), False),
        ]:
            rule = duration_rule
            if before[0] == "partly":
                rule += reviewed("building_by_tag", tagged, repaired) if TAGGED in before[1] else reviewed("told_beside_a_refusal", partial, told)
            toml_mend.write_text(rule, encoding="utf8")
            write_dir(r_mend, [(*key, *before), *base_rows[1:]])
            write_dir(b_mend, [(*key, *after), *base_rows[1:]])
            assert (run_case(r_mend, b_mend, toml_mend) == 0) == good, (before, after)
        print("OK mended rows: altered durations, inserted lines, missing and extra refusals rejected")

        # Filtered --only compares each selected (key, country) pair against its reviewed digest.
        other_key = ("common/national_focus/other.txt:9 focus.completion_reward", "1")
        other_key_220 = (other_key[0], "220")
        key_220 = (key[0], "220")
        filt_toml = tmp / "filt.toml"
        h_p1 = hashlib.sha256(json.dumps([key, partial, told], separators=(",", ":")).encode()).hexdigest()
        h_p220 = hashlib.sha256(json.dumps([key_220, partial, told], separators=(",", ":")).encode()).hexdigest()
        h_o1 = hashlib.sha256(json.dumps([other_key, partial, told], separators=(",", ":")).encode()).hexdigest()
        h_t1 = hashlib.sha256(json.dumps([other_key, tagged, repaired], separators=(",", ":")).encode()).hexdigest()
        filt_toml.write_text(
            '[[allowed]]\nkind = "told_beside_a_refusal"\napproved = true\n'
            '[[allowed.replacements]]\nhours = ["effects@0/60760000.txt"]\n'
            f'name = "{key[0]}"\nsha256.english = {{ "1" = "{h_p1}", "220" = "{h_p220}" }}\n'
            '[[allowed.replacements]]\nhours = ["effects@0/60760000.txt"]\n'
            f'name = "{other_key[0]}"\nsha256.english = {{ "1" = "{h_o1}" }}\n',
            encoding="utf8",
        )
        # Subset matching only `key` passes for both countries and for a single country, and rejects blank or altered output.
        write_dir(r_mend, [(*key, *partial), (*key_220, *partial)])
        write_dir(b_mend, [(*key, *told), (*key_220, *told)])
        assert run_case(r_mend, b_mend, filt_toml, only=key[0]) == 0
        write_dir(b_mend, [(*key, *partial), (*key_220, *told)])
        assert run_case(r_mend, b_mend, filt_toml, only=key[0]) != 0
        write_dir(r_mend, [(*key, *partial)])
        write_dir(b_mend, [(*key, *told)])
        assert run_case(r_mend, b_mend, filt_toml, only=key[0]) == 0
        write_dir(b_mend, [(*key, *partial)])
        assert run_case(r_mend, b_mend, filt_toml, only=key[0]) != 0
        # Same for building_by_tag under --only.
        filt_tag = tmp / "filt-tag.toml"
        filt_tag.write_text(
            '[[allowed]]\nkind = "building_by_tag"\napproved = true\n'
            '[[allowed.replacements]]\nhours = ["effects@0/60760000.txt"]\n'
            f'name = "{other_key[0]}"\nsha256.english = {{ "1" = "{h_t1}" }}\n',
            encoding="utf8",
        )
        write_dir(r_mend, [(*other_key, *tagged)])
        write_dir(b_mend, [(*other_key, *repaired)])
        assert run_case(r_mend, b_mend, filt_tag, only=other_key[0]) == 0
        write_dir(b_mend, [(*other_key, *tagged)])
        assert run_case(r_mend, b_mend, filt_tag, only=other_key[0]) != 0
        print("OK filtered --only reviewed blocks: valid subset accepted, blank and altered rejected per key and country")

        write_dir(b0, blood_base_rows)
        for root in (r0, b0):
            folder = root / "extra@0"
            folder.mkdir()
            (folder / "60760000.txt").write_text(
                'common/technologies/a.txt:3 t.on_research_complete\t1\tsaid\t"Reward"\n'
                'common/bop/a.txt:5 b.on_activate\t1\tsaid\t"Start"\n'
                'common/bop/a.txt:6 b.on_deactivate\t1\tsaid\t"End"\n', encoding="utf8"
            )
        assert run_case(r0, b0, toml_ok, "effects,extra") == 0
        changed = b0 / "extra@0/60760000.txt"
        changed.write_text(changed.read_text(encoding="utf8").replace("Reward", "Invented reward"), encoding="utf8")
        assert run_case(r0, b0, toml_ok, "effects,extra") != 0
        print("OK changed research reward rejected")

        changed.write_bytes((r0 / "extra@0/60760000.txt").read_bytes())
        for root in (r0, b0):
            (root / "localisation@0").mkdir()
            (root / "localisation@0/60760000.txt").write_bytes(b"")
        kinds = "effects,extra,localisation"
        assert run_case(r0, b0, toml_ok, kinds) != 0
        for root in (r0, b0):
            (root / "localisation@0/60760000.txt").write_text('key\t1\tsaid\t"Words"\n', encoding="utf8")
        assert run_case(r0, b0, toml_ok, kinds) == 0
        for root in (r0, b0):
            (root / "localisation@0/60760000.txt").write_text('key\t1\tsaid\t""\n', encoding="utf8")
        assert run_case(r0, b0, toml_ok, "localisation", only="key") != 0
        assert run_case(r0, b0, toml_ok, kinds) != 0
        for root in (r0, b0):
            (root / "localisation@0/60760000.txt").write_text('key\t1\tsaid\t"Words"\n', encoding="utf8")
            (root / "extra@0/60760000.txt").rename(root / "extra@0/60760001.txt")
        assert run_case(r0, b0, toml_ok, kinds) != 0
        print("OK empty localisation and jointly shifted extra hour rejected")

        option = ("events/SEA_a.txt:3 event.option", "1", "said", '"Chosen reward"')
        write_dir(r0, [*base_rows, option])
        write_dir(b0, [*blood_base_rows, option])
        assert run_case(r0, b0, toml_ok) == 0
        extra = ("events/SEA_a.txt:4 event.option", *option[1:])
        for tail in [[], [option, extra], [(*option[:3], '"Wrong reward"')], [(option[0], "", *option[2:])]]:
            write_dir(b0, [*blood_base_rows, *tail])
            assert run_case(r0, b0, toml_ok) != 0
            assert run_case(r0, b0, toml_ok, only="events/SEA_") != 0
        write_dir(r0, [*base_rows, (option[0], "", *option[2:])])
        assert run_case(r0, b0, toml_ok) != 0
        print("OK missing, extra and altered answers after the scientist refusal rejected")

        for root in (r0, b0):
            (root / "triggers@0").mkdir()
            (root / "triggers@0/60760000.txt").write_text(
                'events/SEA_a.txt:2 event.trigger\t1\ttrue\t"One of:\\n  Has reserves"\n', encoding="utf8"
            )
        assert run_case(r0, b0, toml_ok, "triggers", "events/SEA_") == 0
        trigger = b0 / "triggers@0/60760000.txt"
        before = trigger.read_text(encoding="utf8")
        for old, new in [("true", "false"), ("Has reserves", "No reserves"), ("true", "")]:
            trigger.write_text(before.replace(old, new), encoding="utf8")
            assert run_case(r0, b0, toml_ok, "triggers", "events/SEA_") != 0
        print("OK altered truth, nested words and missing status rejected")

    print("All strict-judge checks caught.")
    return 0


def cmd_wrong_tree(args):
    folder = pathlib.Path(args.checkout) / "pkg/script/effects"
    for at, (name, right, wrong) in enumerate(WRONG):
        path = folder / f"{name}.blood"
        text = path.read_text(encoding="utf8")
        if text.count(right) != 1:
            sys.exit(f"{name}.blood: expected 1 occurrence of {right!r}, found {text.count(right)}")
        letter = chr(65 + at)  # 'A'..'J' so switch-letters.py recognizes every byte
        path.write_text(text.replace(right, re.sub(r"\bON\b", f"script.effects.is_wrong({ord(letter)})", wrong)), encoding="utf8", newline="\n")
    work = folder / "work.blood"
    work.write_text(work.read_text(encoding="utf8") + SWITCHED, encoding="utf8", newline="\n")
    print(f"planted {len(WRONG)} mistakes (letters A..{chr(64 + len(WRONG))})")
    return 0


def cmd_wrongs(args):
    rust_dir = pathlib.Path(args.rust)
    held = pathlib.Path(args.exe).read_bytes()
    needle = (SWITCH + "!").encode()
    if held.count(needle) != 1:
        sys.exit(f"expected switch {needle!r} once in {args.exe}, found {held.count(needle)}")
    rust_files = sorted(rust_dir.glob("effects@*/*.txt"))
    if not rust_files:
        sys.exit(f"no effects@*/*.txt in {rust_dir}")
    first_line = next((ln for ln in rust_files[0].read_text(encoding="utf8").splitlines() if ln), "")
    full_flag = "on" if len(first_line.split("\t")) == 4 else "off"
    baseline_diffs = set()
    found = 0
    for at in [-1, *range(len(WRONG))]:
        tag = "none" if at < 0 else chr(65 + at)
        own = pathlib.Path(f"wrong-{tag}.exe")
        out = pathlib.Path(f"wrong-out-{tag}")
        own.write_bytes(held if at < 0 else held.replace(needle, (SWITCH + tag).encode(), 1))
        own.chmod(0o755)
        cmd = [*program(f"./{own}"), args.game, args.user, "cache-wrong", args.recording, args.hours, str(out), "effects", full_flag, args.only]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        own.unlink()
        diffs = set()
        for rfile in rust_files:
            rel = rfile.relative_to(rust_dir)
            a, _, _ = load_lines(rfile)
            b, _, _ = load_lines(out / rel)
            for k in set(a.keys()) | set(b.keys()):
                if a.get(k) != b.get(k):
                    diffs.add((str(rel), k))
        if at < 0:
            baseline_diffs = diffs
            print(f"none on: {len(diffs)} differ", flush=True)
            continue
        newly = diffs - baseline_diffs
        if newly:
            found += 1
        print(f"{'FOUND ' if newly else 'MISSED'} [{tag}] {WRONG[at][0]}: {WRONG[at][2][:90]!r} -> {len(newly)} blocks changed", flush=True)
    print(f"{found} of {len(WRONG)} planted mistakes caught")
    return 0 if found == len(WRONG) else 1


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    d = sub.add_parser("diff")
    d.add_argument("rust")
    d.add_argument("blood")
    d.add_argument("--toml", default="")
    d.add_argument("--kinds", default="effects,extra,localisation")
    d.add_argument("--only", default="")
    d.add_argument("--language", default="english", help="language of both sets of answers, for language-specific reviews")
    d.add_argument("--limit", type=int, default=40)
    sub.add_parser("check-strict")
    wt = sub.add_parser("wrong-tree")
    wt.add_argument("checkout")
    wr = sub.add_parser("wrongs")
    wr.add_argument("rust")
    wr.add_argument("exe")
    wr.add_argument("game")
    wr.add_argument("user")
    wr.add_argument("recording")
    wr.add_argument("hours")
    wr.add_argument("only", nargs="?", default="-")
    args = ap.parse_args()
    if args.cmd == "diff":
        return cmd_diff(args)
    if args.cmd == "check-strict":
        return cmd_check_strict(args)
    if args.cmd == "wrong-tree":
        return cmd_wrong_tree(args)
    if args.cmd == "wrongs":
        return cmd_wrongs(args)
    return 2


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    sys.exit(main())
