"""Compare warm data servers against the Rust catalogue, with recorded game names.

'boat' distributes all four cases, then judges the union. 'run' writes one shard
of evidence, including mismatches. 'report' judges local files or directories,
returning nonzero for a mismatch, a failed probe or incomplete coverage.
Use a fresh work directory and a version 2 test profile with no private data.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import collections
import contextlib
import functools
import itertools
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import time
import urllib.parse


def windows(path):
    return str(path.resolve()) if os.name == "nt" else "Z:" + path.resolve().as_posix()


@contextlib.contextmanager
def server(program, folder, game, user, profile, show_hidden=False):
    """One MCP client owns one reader and one private set of settings and caches."""
    home = folder / "home"
    config = home / "BattlePlan"
    config.mkdir(parents=True)
    for name in ("library", "agent", "cache"):
        (folder / name).mkdir()
    settings = json.loads(profile.read_text(encoding="utf-8"))
    settings["document"].setdefault("folders", {})["game"] = game
    settings["document"]["show_hidden"] = show_hidden
    folders = {"version": 1, "recordings": windows(folder / "library"), "user": user}
    for name, value in [("settings", settings), ("folders", folders)]:
        (config / (name + ".json")).write_text(json.dumps(value), encoding="utf-8")
    env = {k: v for k, v in os.environ.items() if not k.startswith("BATTLEPLAN_")}
    env.update(LOCALAPPDATA=windows(home), APPDATA=windows(home), USERPROFILE=windows(home),
               BATTLEPLAN_CACHE=windows(folder / "cache"), BATTLEPLAN_AGENT_DIR=windows(folder / "agent"),
               BATTLEPLAN_CLI_SHIM="1")
    command = [str(program.resolve()), "mcp", "--groups", "library,data", "--data", windows(home)]
    if os.name != "nt":
        command.insert(0, "wine")
    with (folder / "stderr").open("wb") as errors, subprocess.Popen(
        command, env=env, cwd=folder, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors
    ) as child:
        ids = itertools.count(1)

        def call(name, **arguments):
            began = time.monotonic()
            meta = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {}}
            ident = next(ids)
            request = {"jsonrpc": "2.0", "id": ident, "method": "tools/call",
                       "params": {"name": name, "arguments": arguments, "_meta": meta}}
            child.stdin.write(json.dumps(request).encode() + b"\n")
            child.stdin.flush()
            line = child.stdout.readline()
            if not line:
                raise RuntimeError(f"{program} ended during {arguments}: {(folder / 'stderr').read_bytes()[-600:]}")
            reply = json.loads(line)
            if reply.get("id") != ident or "error" in reply:
                raise ValueError(reply)
            return json.loads(reply["result"]["content"][0]["text"]), round(time.monotonic() - began, 3)

        try:
            yield call
        finally:
            child.stdin.close()
            if child.wait():
                raise RuntimeError(f"{program} exited {child.returncode}: {(folder / 'stderr').read_bytes()[-600:]}")

# Branch ids are the command's ids, including the two late reloads on long8.
# Tables are sampled at the endpoints. Logs include every birth in the requested
# windows, and histories include runs which were already in force at the start.
CASES = {
    "fixture8": ("vanilla", "GER", 0, [(60759392, 60759748)]),
    "long8": ("campaign", "GER", 7, [(60820082, 60822765)]),
    "uk8": ("uk", "ENG", 0, [(60791237, 60803038)]),
    "open8": ("vanilla", "GER", 0, [(60787370, 60787471)]),
}
WORDS = {"politics.feed", "politics.event-choices", "politics.decisions"}
COUNT = 183
ABSENT = object()


def options(descriptor):
    parameters = descriptor["parameters"]
    choices = [p["choices"] or [p["default"]] for p in parameters]
    for values in itertools.product(*choices):
        yield {p["name"]: value for p, value in zip(parameters, values)}


SINGLE_WITNESS_TABLES = {"wars.participants", "economy.market-requests", "production.conversions"}


def questions(case, descriptor):
    _, country, branch, windows_ = CASES[case]
    name = descriptor["name"]
    for first, last in windows_:
        # Log ranges are contiguous. Ask for the full last two days, and include
        # an earlier window with a known event choice on the long recording.
        ranges = [(first, last)]
        if descriptor["kind"] == "log":
            ranges = [(max(first, last - 47), last)]
            if case == "long8":
                # The battle and service lists must account for the repeated hour itself.
                since = LOADS[-1] if name in ("land.battles-log", "land.service-record") else 60820082
                ranges += [(60808633, 60808656), (60814641, 60814664), (since, 60820105)]
                if name == "naval.sinkings-log":
                    ranges.append((first, last))
            if case == "uk8":
                ranges += [(first, first + 47), (60814045, 60814068)]
            if case == "fixture8":
                ranges = [(first, last)]
        for low, high in ranges:
            args = {"dataset": name, "branch": branch, "from": low, "to": high, "limit": 0}
            if descriptor["kind"] in ("series", "table"):
                args["every"] = high - low
            for params in options(descriptor):
                yield dict(args, param=params) if params else args
            if descriptor["kind"] in ("series", "table") and high - low > 1:
                near_windows = [(high - 1, high)]
                if name in SINGLE_WITNESS_TABLES and case in ("long8", "uk8") and high - low > 4:
                    mid = (low + high) // 2
                    near_windows.append((mid - 1, mid))
                for nlow, nhigh in near_windows:
                    near = {"dataset": name, "branch": branch, "from": nlow, "to": nhigh, "every": 1, "limit": 0}
                    for params in options(descriptor):
                        yield dict(near, param=params) if params else near
            if name in WORDS:
                yield dict(args, showHidden=True)
            if name == "world.countries":
                yield dict(args, keys=[country])


def differences(reference, candidate, path="$"):
    """No row maps. Duplicate keys, order, tails, notes, children and reasons count."""
    if reference is ABSENT or candidate is ABSENT:
        yield path, reference, candidate
    elif isinstance(reference, dict) and isinstance(candidate, dict):
        for key in sorted(reference.keys() | candidate.keys()):
            if key not in reference or key not in candidate:
                yield path + "." + key, reference.get(key, "<absent>"), candidate.get(key, "<absent>")
            else:
                yield from differences(reference[key], candidate[key], path + "." + key)
    elif isinstance(reference, list) and isinstance(candidate, list):
        if len(reference) != len(candidate):
            yield path + ".length", len(reference), len(candidate)
        for index, (left, right) in enumerate(itertools.zip_longest(reference, candidate, fillvalue=ABSENT)):
            yield from differences(left, right, f"{path}[{index}]")
    elif reference != candidate or isinstance(reference, bool) != isinstance(candidate, bool):
        yield path, reference, candidate


# What the lead has approved as faults of the app (charts.toml, F2.toml, datasets.toml). Each rule changes a copy of the app's reply where it
# meets just that fault, and everything is then compared as strictly as anywhere else.
WHY = {"reason", "notRecorded", "notApplicable", "pending"}
KEPT_FREE = {"politics.focus", "politics.active-ideas", "production.civilian-use"}
# The app's `data` skips hours of these on long recordings and then says so or counts too little (bugs-found.md, 19 and 25). They are held against
# its own mode that reads every hour, which no command offers. Here their differences are named and counted for nobody.
SKIPS_HOURS = {"land.equipment-losses-months", "land.losses-month-totals"}
LOAD_READ_AGAIN = 60820082
MONTH_DOUBTED = "Losses this month before the last load are not counted"
MONTH_DAYS = (31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
NO_SURNAME = {"notRecorded": "This text is blank in the recording"}
SCRIPT_WORD = re.compile(r"[A-Z]{3}_[a-z0-9_]+$")


def prev_month_end(hour):
    """The last hour of the month before `hour` in the game's 365-day calendar."""
    year_hour = hour % 8760
    day = year_hour // 24
    acc = 0
    for days in MONTH_DAYS:
        if day < acc + days:
            return hour - (year_hour - acc * 24) - 1
        acc += days
    return hour - 1


def name_pools(folders):
    """Parse common/names/*.txt into {tag: (male_first_names, male_surnames)} matching content/politics/names.blood."""
    raw_countries = {}
    default_entry = [set(), set(), set(), set()]  # male_names, male_surnames, female_names, female_surnames
    default_general = [set(), set()]
    token_re = re.compile(r'#[^\n]*|"([^"]*)"|([={}]|[^\s={}"#]+)')
    for folder in folders:
        names_dir = Path(folder) / "common" / "names"
        if not names_dir.is_dir():
            continue
        for path in sorted(names_dir.glob("*.txt")):
            tokens = [m.group(1) if m.group(1) is not None else m.group(2)
                      for m in token_re.finditer(path.read_text(encoding="utf-8-sig", errors="replace"))
                      if m.group(1) is not None or m.group(2) is not None]
            i, n = 0, len(tokens)

            def read_list():
                nonlocal i
                out = set()
                if i < n and tokens[i] == "{":
                    i += 1
                    depth = 1
                    while i < n and depth:
                        tok = tokens[i]
                        i += 1
                        if tok == "{":
                            depth += 1
                        elif tok == "}":
                            depth -= 1
                        elif depth == 1:
                            out.add(tok)
                return out

            def skip_block():
                nonlocal i
                if i < n and tokens[i] == "{":
                    i += 1
                    depth = 1
                    while i < n and depth:
                        tok = tokens[i]
                        i += 1
                        if tok == "{":
                            depth += 1
                        elif tok == "}":
                            depth -= 1

            def read_pool(names_out, surnames_out):
                nonlocal i
                if i < n and tokens[i] == "{":
                    i += 1
                    depth = 1
                    while i < n and depth:
                        tok = tokens[i]
                        if tok == "}":
                            depth -= 1
                            i += 1
                        elif tok == "{":
                            depth += 1
                            i += 1
                        elif depth == 1 and i + 2 < n and tokens[i + 1] == "=" and tokens[i + 2] == "{":
                            key = tok.lower()
                            i += 2
                            if key == "names":
                                names_out.update(read_list())
                            elif key == "surnames":
                                surnames_out.update(read_list())
                            else:
                                skip_block()
                        else:
                            i += 1

            while i + 2 < n:
                tag = tokens[i]
                if tokens[i + 1] == "=" and tokens[i + 2] == "{":
                    i += 3
                    is_default = tag.lower() == "default"
                    entry = default_entry if is_default else [set(), set(), set(), set()]
                    general = default_general if is_default else [set(), set()]
                    depth = 1
                    while i < n and depth:
                        tok = tokens[i]
                        if tok == "}":
                            depth -= 1
                            i += 1
                        elif tok == "{":
                            depth += 1
                            i += 1
                        elif depth == 1 and i + 2 < n and tokens[i + 1] == "=" and tokens[i + 2] == "{":
                            key = tok.lower()
                            i += 2
                            if key == "male":
                                read_pool(entry[0], entry[1])
                            elif key == "female":
                                read_pool(entry[2], entry[3])
                            elif key == "names":
                                general[0].update(read_list())
                            elif key == "surnames":
                                general[1].update(read_list())
                            else:
                                skip_block()
                        else:
                            i += 1
                    if not entry[0]:
                        entry[0].update(general[0])
                    if not entry[1]:
                        entry[1].update(general[1])
                    if not entry[2]:
                        entry[2].update(general[0])
                    if not entry[3]:
                        entry[3].update(general[1])
                    if not is_default:
                        raw_countries[tag] = entry
                else:
                    i += 1

    def has_names(entry):
        return bool(entry[0] or entry[2]) and bool(entry[1] or entry[3])

    default_pool = (set(default_entry[0]), set(default_entry[1])) if has_names(default_entry) else (set(), set())
    pools = {"default": default_pool}
    for tag, entry in raw_countries.items():
        pools[tag] = (set(entry[0]), set(entry[1])) if has_names(entry) else default_pool
    return pools


ADVISOR_NAME_PATTERN_RE = re.compile(r'^\s*POLITICS_ADVISOR_NAME_PATTERN(?::\d*)?\s*"([^"]*)"', re.MULTILINE)
LOCALISATION_LANG_RE = re.compile(r'^\s*(l_[A-Za-z0-9_]+)\s*:', re.MULTILINE)


def advisor_name_patterns(folders, language=None):
    """Resolve the recorded language's POLITICS_ADVISOR_NAME_PATTERN through the game and mods."""
    requested = None if language is None else "l_" + language.lower().removeprefix("l_")
    by_lang = {}
    for folder in folders:
        loc_dir = Path(folder) / "localisation"
        if not loc_dir.is_dir():
            continue
        files = sorted(loc_dir.rglob("*.yml"), key=lambda p: ("replace" in p.relative_to(loc_dir).parts, p.as_posix().lower()))
        for path in files:
            relative = path.relative_to(loc_dir).as_posix()
            if requested and requested not in relative and relative.lower() != "languages.yml":
                continue
            raw = path.read_bytes()
            if b"POLITICS_ADVISOR_NAME_PATTERN" not in raw:
                continue
            text = raw.decode("utf-8-sig", errors="replace")
            lang_m = LOCALISATION_LANG_RE.search(text)
            lang = lang_m.group(1).lower() if lang_m else path.stem.lower()
            for m in ADVISOR_NAME_PATTERN_RE.finditer(text):
                pat = m.group(1)
                if "$NAME$" in pat and "$SURNAME$" in pat:
                    by_lang[lang] = pat
    if requested is None:
        patterns = list(dict.fromkeys(by_lang.values())) if by_lang else ["$NAME$ $SURNAME$"]
    else:
        patterns = [by_lang[requested]] if requested in by_lang else []
    parsed = []
    for pat in patterns:
        i_name, i_sur = pat.index("$NAME$"), pat.index("$SURNAME$")
        if i_name < i_sur:
            parsed.append((pat[:i_name], True, pat[i_name + 6:i_sur], pat[i_sur + 9:]))
        else:
            parsed.append((pat[:i_sur], False, pat[i_sur + 9:i_name], pat[i_name + 6:]))
    return parsed


def make_name_checker(folders, language=None):
    """Return a predicate (tag, full_name) -> bool validating a generated advisor against game name pools."""
    pools = name_pools(folders)
    patterns = advisor_name_patterns(folders, language)
    default_pool = pools.get("default", (set(), set()))
    all_firsts = set().union(*(f for f, _ in pools.values())) if pools else set()
    all_surnames = set().union(*(s for _, s in pools.values())) if pools else set()

    def valid(tag, full):
        if not isinstance(full, str):
            return False
        if tag:
            firsts, surnames = pools.get(tag, default_pool)
        else:
            firsts, surnames = all_firsts, all_surnames
        if not firsts or not surnames:
            return False
        for prefix, first_is_name, mid, suffix in patterns:
            if len(full) < len(prefix) + len(suffix):
                continue
            if prefix and not full.startswith(prefix):
                continue
            if suffix and not full.endswith(suffix):
                continue
            body = full[len(prefix): len(full) - len(suffix) if suffix else len(full)]
            left, right = (firsts, surnames) if first_is_name else (surnames, firsts)
            if any(body.startswith(a + mid) and body[len(a) + len(mid):] in right for a in left):
                return True
        return False

    return valid


def in_words(reply):
    """The same reply with each reason in words where it is used, so that a row can go without moving the numbers of the reasons."""
    reasons = reply["result"].get("reasons", [])

    def said(value):
        if isinstance(value, list):
            return [said(one) for one in value]
        if not isinstance(value, dict):
            return value
        return {key: reasons[one] if type(one) is int and key in WHY else said(one) for key, one in value.items()}
    return {**reply, "result": {key: said(value) for key, value in reply["result"].items() if key != "reasons"}}


def approved(reference, candidate, helper):
    """Both replies in words, the app's without its approved faults. `helper(dataset, hour)`: the app's own rows of another table at the hour, by key; `helper.log(dataset, to)`: all rows of a log."""
    reference, candidate = in_words(reference), in_words(candidate)
    name = reference["result"].get("dataset")
    if name == "economy.trade-totals":
        for column, own in zip(reference["result"]["columns"], candidate["result"]["columns"]):
            if column["key"] == own["key"] and column["label"] == "Resource" and re.match(r"(banked:)?ic:.", column["key"]):
                column["label"] = own["label"]
    if name == "land.battle-details":
        # The app counts these from wherever it began to read.
        for side in (reference, candidate):
            for row in side["result"].get("occurrences", ()):
                row["id"] = None
            if reference["result"]["from"]["hour"] == LOAD_READ_AGAIN and reference["result"]["branch"] == CASES["long8"][2]:
                # In the first hour behind a load the app's battles of that hour are missing or stand as the session before left them.
                side["result"]["occurrences"] = [row for row in side["result"]["occurrences"] if row["born"] > LOAD_READ_AGAIN]
                side["result"].pop("hidden", None)
    if name in ("land.battles-log", "land.service-record") and reference["result"]["branch"] == CASES["long8"][2] and reference["result"]["to"]["hour"] >= LOADS[0] and reference["result"]["occurrences"]:
        asked = {row["position"] for row in reference["result"]["occurrences"]}
        to = reference["result"]["to"]["hour"]
        whole, began = fought_through(numbered(helper.log("land.battles-log", to)))
        if name == "land.battles-log":
            seen_more_before(whole, candidate["result"]["occurrences"])
        else:
            whole = told_once(numbered(helper.log(name, to)), began)
        reference["result"]["occurrences"] = [row for row in whole if row.pop("was") in asked]
        reference["result"]["count"] = len(reference["result"]["occurrences"])
    keys = [column["key"] for column in reference["result"].get("columns", ())]
    for theirs, ours in zip(reference["result"].get("readings", ()), candidate["result"].get("readings", ())):
        if "rows" not in theirs or "rows" not in ours:
            continue
        hour = theirs["hour"]["hour"] if isinstance(theirs.get("hour"), dict) else theirs.get("hour")
        rows, own = theirs["rows"], {row[0]: row for row in ours["rows"]}
        if name in KEPT_FREE:
            held = {int(row[0].rpartition("#")[2].partition("@")[0]) for row in helper("world.holders", hour).values()}
            theirs["rows"] = [row for row in rows if not is_free(row[0], held)]
        elif name == "politics.idea-names":
            named = {(key[:3], "#" + key.partition("/")[2]): row[1] for key, row in helper("politics.active-ideas", hour).items()}
            other = {row[0]: row for row in rows}
            theirs["rows"] = [row for row in rows if row[0] in own or not is_country_look(row, other, own, named)]
            ours["rows"] = [row for row in ours["rows"] if row[0] in other or not is_country_look(row, own, other, named)]
        elif name in ("economy.trade-totals", "economy.licence-totals"):
            for side in (rows, ours["rows"]):
                for row in side:
                    sum_at_hour(row, keys, hour)
        elif name == "politics.power-spending":
            other = {row[0] for row in rows}
            # Two kinds of one category were paid for the same thing: the app lost one of the two rows, and ours has the kind in the keys of both.
            # Prove both the surviving row and every extra row against the app's own parent subtotal row.
            def amount(cell):
                if isinstance(cell, (int, float)) and not isinstance(cell, bool):
                    return float(cell)
                if isinstance(cell, dict):
                    for field in ("atLeast", "partial", "value"):
                        if isinstance(cell.get(field), (int, float)) and not isinstance(cell.get(field), bool):
                            return float(cell[field])
                return None

            has_totals = all(col in keys for col in ("owner", "part", "parent", "value"))
            has_last = "last" in keys
            if has_totals:
                i_owner, i_part, i_parent, i_val = (2 + keys.index(col) for col in ("owner", "part", "parent", "value"))
                i_last = 2 + keys.index("last") if has_last else None
                parent_rows = {(row[i_owner], row[i_part]): row for row in rows if len(row) > max(i_owner, i_part, i_val)}
            by_pair_blood = collections.defaultdict(list)
            for row in ours["rows"]:
                if row[0].count("/") == 2:
                    by_pair_blood[tuple(row[0].split("/")[::2])].append(row)
            by_pair_rust = collections.defaultdict(list)
            for row in rows:
                if row[0].count("/") == 2:
                    by_pair_rust[tuple(row[0].split("/")[::2])].append(row)
            matched = set()
            valid_name = getattr(helper, "valid_name", None)
            for pair, blood_rows in by_pair_blood.items():
                rust_rows = by_pair_rust.get(pair, [])
                if len(rust_rows) != 1 or len(blood_rows) < 2 or not any(b[0] not in other for b in blood_rows):
                    continue
                survivor = rust_rows[0]
                survivor_ok = (survivor[0] in own and own[survivor[0]] == survivor) or (survivor[0] not in own and any(b[2:] == survivor[2:] for b in blood_rows))
                if not survivor_ok or not has_totals:
                    continue
                extra_rows = [b for b in blood_rows if b[0] not in other]
                parents_ok = True
                seen_parents = {survivor[i_parent]}
                for extra in extra_rows:
                    if len(extra) <= max(i_owner, i_part, i_parent, i_val):
                        parents_ok = False
                        break
                    owner, part, parent = extra[i_owner], extra[i_part], extra[i_parent]
                    if owner != pair[0] or part != pair[1] or part != survivor[i_part] or extra[0] != f"{owner}/{parent}/{part}" or parent in seen_parents:
                        parents_ok = False
                        break
                    seen_parents.add(parent)
                    tag = owner[:3] if isinstance(owner, str) and len(owner) >= 3 and owner[:3].isalnum() else ""
                    name_ok = extra[1] == survivor[1] or (
                        valid_name is not None and valid_name(tag, extra[1])
                        and (survivor[1] == NO_SURNAME or isinstance(survivor[1], str) and SCRIPT_WORD.match(survivor[1]))
                    )
                    parent_row = parent_rows.get((owner, parent))
                    if not name_ok or parent_row is None:
                        parents_ok = False
                        break
                    target = amount(parent_row[i_val])
                    children = [r for r in ours["rows"] if len(r) > max(i_owner, i_part, i_parent, i_val) and r[i_owner] == owner and r[i_parent] == parent]
                    child_vals = [amount(r[i_val]) for r in children]
                    if target is None or not child_vals or any(v is None for v in child_vals) or abs(sum(child_vals) - target) > 1e-3:
                        parents_ok = False
                        break
                    if has_last:
                        if len(extra) <= i_last or len(parent_row) <= i_last:
                            parents_ok = False
                            break
                        parent_last = parent_row[i_last]
                        extra_last = extra[i_last]
                        child_lasts = [r[i_last] for r in children if len(r) > i_last]
                        is_pos_hour = lambda h: isinstance(h, int) and not isinstance(h, bool) and h > 0
                        if (not is_pos_hour(parent_last) or not is_pos_hour(extra_last)
                                or extra_last > parent_last
                                or (isinstance(hour, int) and not isinstance(hour, bool) and extra_last > hour)
                                or len(child_lasts) != len(children)
                                or any(not is_pos_hour(cl) or cl > parent_last for cl in child_lasts)
                                or max(child_lasts) != parent_last):
                            parents_ok = False
                            break
                if parents_ok:
                    matched.add(pair)
            theirs["rows"] = [row for row in rows if row[0] in own or tuple(row[0].split("/")[::2]) not in matched]
            ours["rows"] = [row for row in ours["rows"] if row[0] in other or tuple(row[0].split("/")[::2]) not in matched]
        if name in ("politics.idea-names", "politics.active-ideas", "politics.power-spending"):
            # The app has no surnames for ideas that are named after somebody whom the game makes up.
            valid_name = getattr(helper, "valid_name", None)
            for row in theirs["rows"]:
                mine = own.get(row[0])
                tag = row[0][:3] if len(row[0]) >= 3 and row[0][:3].isalnum() else (row[1][:3] if isinstance(row[1], str) and SCRIPT_WORD.match(row[1]) else "")
                if (mine and valid_name and valid_name(tag, mine[1])
                        and (row[1] == NO_SURNAME or isinstance(row[1], str) and SCRIPT_WORD.match(row[1]))):
                    row[1] = mine[1]
        if name == "production.losses":
            ships = {key: row[2 + LOST_SHIPS] for key, row in helper("naval.losses", hour).items()}
            ships_counted_again(rows, own, keys, ships)
        if name == "production.produced-models":
            # A design that an earlier session had and never built is a part of nothing in the app's packed text.
            for side in (rows, ours["rows"]):
                for row in side:
                    if isinstance(row[-1], str) and ":" in row[-1]:
                        row[-1] = ";".join(part for part in row[-1].split(";") if not re.fullmatch(r"\d+(:0){4}", part)) or row[-1]
        if name in ("naval.losses", "naval.sunk-classes"):
            running_now = running_before = None
            running_param = {"period": "running"}
            instance = reference["result"].get("instance", "")
            if isinstance(instance, str) and "?" in instance:
                for param_key, vals in urllib.parse.parse_qs(instance.partition("?")[2]).items():
                    if param_key != "period" and vals:
                        running_param[param_key] = vals[0]
            for row in rows:
                for at, mine in enumerate(own.get(row[0], ())):
                    cell = row[at] if at < len(row) else None
                    # The app's "at least" leaves out what was sunk in the month before the load; hold it to the difference of its own running totals.
                    if isinstance(cell, dict) and isinstance(mine, int) and set(str(cell.get("reason")).split(MONTH_DOUBTED)) <= {"", " "}:
                        if running_now is None:
                            running_now = helper(name, hour, **running_param)
                            running_before = helper(name, prev_month_end(hour), **running_param)
                        end_row = running_now.get(row[0])
                        start_row = running_before.get(row[0])
                        end_val = end_row[at] if end_row and at < len(end_row) else None
                        start_val = start_row[at] if start_row and at < len(start_row) else 0
                        if isinstance(end_val, int) and isinstance(start_val, int) and end_val - start_val >= cell.get("atLeast", 0):
                            row[at] = end_val - start_val
    return reference, candidate


def sum_at_hour(row, keys, hour):
    """A sum that a rate raises is told as it stood in some hour `since`. The app takes one an hour later where a rate begins; both say the same at the asked hour."""
    cells = dict(zip(keys, row[2:]))   # behind the key and the name
    if "since" not in cells or type(cells["since"]) is not int:
        return
    for at, key in enumerate(keys, 2):
        rate = cells.get(key.removeprefix("banked:"))
        if key.startswith("banked:") and isinstance(rate, (int, float)) and isinstance(row[at], (int, float)):
            row[at] = round(row[at] + rate * 100_000 * (hour - cells["since"]), 3)
    row[2 + keys.index("since")] = "the asked hour"


# The hours of the loads on that line of long8, by which the later session dates every battle that it finds going on.
LOADS = (60788115, 60790276, 60794450, 60801317, 60806475, 60819936, 60820081)
GONE = {"notRecorded": "Battle ended without a recorded result"}
KEY, PLACE, NUMBER, PROVINCE, RESULT = 12, 1, 13, 14, 10


def numbered(reply):
    """The rows of a whole log, each with the place that it has in the app's list."""
    rows = in_words(reply)["result"]["occurrences"]
    for row in rows:
        row["was"] = row["position"]
    return rows


def fought_through(rows):
    """The app's battles, all of them up to an hour, with one row for each that was on at a load: it keeps the row, the key and the number that it began with and
    has everything else from the last session that saw it. With them each later key and the one that it stands for."""
    left, on, began = [], {}, {}
    for row in rows:
        cells, combat = row["cells"], row["cells"][KEY].split(":")[1]
        first = on.get(combat)
        if row["born"] in LOADS and first and int(cells[KEY].split(":")[2]) == row["born"] and first["cells"][RESULT] in (GONE, "Ongoing"):
            began[cells[KEY]] = first["cells"][KEY]
            merged = [first["cells"][0], *cells[1:KEY], first["cells"][KEY], *cells[KEY + 1:]]
            for at in (8, 9):
                if cells[RESULT] != "Ongoing" and type(first["cells"][at]) is type(cells[at]) is int:
                    merged[at] = max(first["cells"][at], cells[at])
            first["cells"] = merged
            first["amended"], first["through"] = row["amended"] or row["born"], True
            continue
        on[combat] = row
        left.append(row)
    count = collections.Counter()
    for place, row in enumerate(left):
        row["position"] = row["id"] = place
        if type(row["cells"][NUMBER]) is int:
            count[row["cells"][PLACE]] += 1
            if not row.get("through") and count[row["cells"][PLACE]] > row["cells"][NUMBER] + len(began):
                raise ValueError(f"not the app's way to count: {row}")
            row["cells"][NUMBER] = count[row["cells"][PLACE]]
    return left, began


def seen_more_before(whole, ours):
    """What the app's later session cannot say of a battle that went on over a load: that the load itself changed nothing."""
    own = {row["cells"][KEY]: row for row in ours}
    for row in whole:
        through, mine = row.pop("through", False), own.get(row["cells"][KEY])
        if not through or not mine:
            continue
        if row["amended"] in LOADS and (mine["amended"] is None or mine["amended"] < row["amended"]):
            row["amended"] = mine["amended"]


def told_once(rows, began):
    """The app's division histories with each battle under the key that it began with, and once for each division. The rows of an hour are counted anew."""
    left, told, counted = [], set(), collections.Counter()
    for row in rows:
        battle = next((at for at, cell in enumerate(row["cells"]) if isinstance(cell, str) and cell.startswith("land:")), None)
        if battle is not None:
            row["cells"][battle] = began.get(row["cells"][battle], row["cells"][battle])
            once = (row["cells"][0], row["cells"][battle])
            if once in told:
                continue
            told.add(once)
        row["id"] = counted[row["born"]]
        counted[row["born"]] += 1
        row["position"] = len(left)
        left.append(row)
    return left


LOST_SHIPS = 5


def ships_counted_again(rows, own, keys, ships):
    """After a load the app counts every ship that ever sank once more. Ours is allowed where it is what the app's naval.losses says, with the sums above it lower by just that."""
    def figure(cell):
        return next((cell[kind] for kind in ("atLeast", "partial") if kind in cell), None) if isinstance(cell, dict) else cell
    places = [2 + keys.index("value"), 2 + keys.index("ic")]
    theirs = {row[0]: row for row in rows}
    for owner, sunk in ships.items():
        mine, other = own.get(owner + "/sunk-ships"), theirs.get(owner + "/sunk-ships")
        if not mine or not other or figure(mine[places[0]]) != sunk or mine == other:
            continue
        more = [figure(other[at]) - figure(mine[at]) for at in places]
        for row in rows:
            named, held = row[0], own.get(row[0])
            if held is None or named != owner and not named.startswith(owner + "/sunk-ships"):
                continue
            for at, extra in zip(places, more):
                left, right = figure(row[at]), figure(held[at])
                is_part = named.count("/") > 1
                same_words = not isinstance(row[at], dict) or {k: v for k, v in row[at].items() if not isinstance(v, (int, float))} == {k: v for k, v in held[at].items() if not isinstance(v, (int, float))}
                if left is not None and right is not None and same_words and (left > right if is_part else abs(left - right - extra) < 0.001):
                    row[at] = held[at]


def is_free(key, held):
    slot = re.match(r"[A-Z0-9]{3}#(\d+)(/|$)", key) or re.match(r"\?>(\d+)>", key)
    return bool(slot) and int(slot[1]) not in held


def is_country_look(row, side, other, named):
    """A country's own row of an idea that one side has alone: it says what the row for all says, or what the app itself calls the country's idea."""
    tag, _, idea = row[0].partition("/")
    if not idea:
        return False
    plain = "#" + idea.partition("@")[0]
    as_all = side.get(plain)
    # Scripted text that names the country: the row for all says the same words but for the country's.
    if as_all and row[2:] == as_all[2:] and isinstance(row[1], str) and isinstance(as_all[1], str):
        words = [row[1].split(), as_all[1].split()]
        if len(words[0]) == len(words[1]) and sum(a != b for a, b in zip(*words)) == 1:
            return True
    return row[1:] == side.get(plain, [None])[1:] == other.get(plain, [None])[1:] or named.get((tag, "#" + idea)) == row[1] or named.get((tag, plain)) == row[1]


def result_rows(reply):
    result = reply.get("result", {})
    if "readings" in result:
        return sum(len(item.get("rows", ())) for item in result["readings"])
    return len(result.get("runs", result.get("occurrences", ())))


def _hour_of_path(path, reference, candidate):
    """Extract the game hour associated with a diff path inside readings, occurrences or runs, or None."""
    for kind in ("readings", "occurrences", "runs"):
        prefix = f"$.result.{kind}["
        if not path.startswith(prefix):
            continue
        end = path.find("]", len(prefix))
        if end < 0:
            return None
        try:
            idx = int(path[len(prefix):end])
        except ValueError:
            return None
        for reply in (reference, candidate):
            items = (reply.get("result") or {}).get(kind) if isinstance(reply, dict) else None
            if not isinstance(items, list) or idx >= len(items):
                continue
            item = items[idx]
            if kind == "readings" and isinstance(item, dict):
                hour = item.get("hour")
                if isinstance(hour, dict):
                    hour = hour.get("hour")
                if isinstance(hour, int):
                    return hour
            elif kind == "occurrences" and isinstance(item, dict) and isinstance(item.get("born"), int):
                return item["born"]
            elif kind == "runs" and isinstance(item, list) and len(item) > 3 and isinstance(item[3], int):
                return item[3]
    return None


def judge(reference, candidate):
    faults = 0
    examples = []
    first_changed_hour = None
    for path, left, right in differences(reference, candidate):
        faults += 1
        hour = _hour_of_path(path, reference, candidate)
        if hour is not None and (first_changed_hour is None or hour < first_changed_hour):
            first_changed_hour = hour
        if len(examples) < 5:
            examples.append([path, *("<absent>" if value is ABSENT else repr(value)[:240] for value in (left, right))])
    return {"differences": faults, "examples": examples, "first_changed_hour": first_changed_hour}


def proof(reply, country):
    rows = reply["result"]["readings"][0]["rows"]
    row = next(row for row in rows if row[0].startswith(country + "#"))
    if not isinstance(row[1], str) or row[1] == country:
        raise ValueError(f"{country} has no name from the game: {row}")
    # Change exactly one real name in an otherwise equal answer.
    original = row[1]
    expected = json.loads(json.dumps(reply))
    row[1] += " (wrong)"
    refused = judge(expected, reply)
    row[1] = original
    if refused["differences"] != 1 or judge(expected, reply)["differences"] != 0:
        raise ValueError("the judge failed the planted change or its control")
    return original


def compare(args):
    began = time.monotonic()
    case = args.case
    stack, country, branch, hours = CASES[case]
    root = args.game.rpartition("/")[0]
    recording = root + "/reference/inputs/" + case + ".battleplan"
    places = (args.game, root + "/stacks/" + stack, args.profile)
    with server(args.rust, args.work / "rust", *places) as rust, \
         server(args.blood, args.work / "blood", *places) as blood, \
         ThreadPoolExecutor(1) as peer, \
         args.output.open("x", encoding="utf-8") as output:

        @functools.cache
        def helper(name, hour, **param):
            """Another table of the app at an hour, by key."""
            extra = {"param": param} if param else {}
            reply, _ = rust("data_read", recording=recording, dataset=name, hour=hour, branch=branch, limit=0, **extra)
            if not reply.get("ok"):
                raise ValueError(f"helper data_read {name}@{hour} {param} failed: {reply.get('error')}")
            return {row[0]: row for row in reply["result"]["readings"][0]["rows"]}

        def log(name, to):
            """Every row of a log of the app up to an hour."""
            missed, _ = rust("data_read", recording=recording, dataset="world.countries", branch=branch, limit=1, hour=1)
            reply, _ = rust("data_read", recording=recording, dataset=name, branch=branch, limit=0, **{"from": missed["error"]["details"]["first"]["hour"], "to": to})
            return reply

        @functools.cache
        def recorded_names():
            info, _ = rust("recording_info", recording=recording, fields=["game"])
            if not info.get("ok"):
                raise ValueError(f"helper recording_info failed: {info.get('error')}")
            language = info["result"]["game"]["language"] or ""
            return make_name_checker([args.game, root + "/stacks/" + stack], language)

        helper.log = log
        helper.valid_name = lambda tag, name: recorded_names()(tag, name)

        def ask(tool, **query):
            pending = peer.submit(rust, tool, **query)
            answer, actual_time = blood(tool, **query)
            expected, ref_time = pending.result()
            record = dict(case=case, tool=tool, query=query, rows=[result_rows(r) for r in (expected, answer)],
                          seconds=[ref_time, actual_time], **judge(expected, answer))
            if record["differences"] and tool == "data_read" and expected["ok"] and answer["ok"]:
                left = judge(*approved(expected, answer, helper))
                record.update(left, approved=record["differences"] - left["differences"])
            if tool == "data_datasets":
                record["catalogue"] = expected["result"]["datasets"]
                # Preserve the chain even if this retry stops before the completion record.
                if prior_resumed:
                    record["resumed_from"] = prior_resumed
            if tool == "data_describe":
                record["descriptor"] = expected["result"]
            if tool == "data_read":
                if args.keep and record["differences"]:
                    args.keep.mkdir(exist_ok=True)
                    name = f"{case}-{query['dataset']}-{len(list(args.keep.iterdir()))}.json"
                    (args.keep / name).write_text(json.dumps([query, expected, answer]), encoding="utf-8")
                for side, reply in zip(("rust", "blood"), (expected, answer)):
                    if not reply["ok"]:
                        record[side] = reply["error"]
                    elif reply["result"]["truncated"]:
                        raise ValueError(f"{side} cut off {query}")
            print(json.dumps(record), file=output, flush=True)
            return expected, answer

        done = set()
        known = {}
        carried = []
        prior_resumed = []
        for previous in args.resume:
            prior_resumed.append(Path(previous).name)
            with previous.open(encoding="utf-8", errors="replace") as rows:
                for line in rows:
                    line = line.strip()
                    if not line:
                        continue
                    try:
                        row = json.loads(line)
                    except json.JSONDecodeError:
                        break
                    if row.get("case") != case:
                        raise ValueError(f"{previous} belongs to another recording")
                    for earlier in row.get("resumed_from") or ():
                        if earlier not in prior_resumed:
                            prior_resumed.append(earlier)
                    if "descriptor" in row:
                        descriptor = row["descriptor"]
                        if descriptor["name"] not in known:
                            known[descriptor["name"]] = descriptor
                            carried.append(row)
                    if row.get("tool") == "data_read":
                        query = dict(row["query"])
                        if query.pop("recording") != recording:
                            raise ValueError(f"different recording path in {previous}")
                        if "hour" not in query:
                            qkey = key(query)
                            if qkey not in done:
                                done.add(qkey)
                                carried.append(row)
        catalogue, _ = ask("data_datasets")
        items = catalogue["result"]["datasets"]
        if len(items) != COUNT or len({d["name"] for d in items}) != COUNT:
            raise ValueError("unexpected Rust dataset list")
        seen = ask("data_read", recording=recording, dataset="world.countries", hour=hours[0][0],
                   branch=branch, keys=[country], limit=0)
        names = [proof(side, country) for side in seen]
        print(case, "names", names, "planted change refused", flush=True)
        print(json.dumps(dict(case=case, proof=names)), file=output, flush=True)
        for row in carried:
            print(json.dumps(row), file=output, flush=True)
        queries = []
        for index, item in enumerate(items):
            name = item["name"]
            if index % args.parts != args.part or args.only and name not in args.only:
                continue
            if name in known:
                descriptor = known[name]
            else:
                described, _ = ask("data_describe", dataset=name)
                descriptor = described["result"]
            queries.extend(q for q in questions(case, descriptor) if key(q) not in done)
        if not queries and not args.resume:
            raise ValueError("no questions selected")
        def order(query):
            name = query["dataset"]
            common = name in WORDS or name in {"politics.focus", "land.templates", "research.technologies"}
            return query.get("showHidden", False), not common, name

        for query in sorted(queries, key=order):
            ask("data_read", recording=recording, **query)
        print(json.dumps(dict(case=case, part=args.part, parts=args.parts, complete=True, reads=len(queries), resumed_from=prior_resumed)), file=output, flush=True)
        print(case, len(queries), "reads in", round(time.monotonic() - began, 2), "s", flush=True)

def key(query):
    return json.dumps(query, sort_keys=True)


def summary(files):
    """Reconstruct the expected union independently of the files which finished."""
    data = collections.defaultdict(dict)
    descriptions = collections.defaultdict(dict)
    names = []
    planted = collections.Counter()
    skipped = collections.Counter()
    failed = False
    files = [file for path in files for file in (sorted(path.glob("*.jsonl")) if path.is_dir() else [path])]
    superseded = set()
    for file in files:
        complete, _ = _shard_status(file)
        if not complete:
            continue
        with file.open(encoding="utf-8", errors="replace") as rows:
            for line in rows:
                line = line.strip()
                if not line:
                    continue
                try:
                    row = json.loads(line)
                except json.JSONDecodeError:
                    break
                if row.get("complete") is True:
                    for prior in row.get("resumed_from") or ():
                        superseded.add((file.parent.resolve(), prior))
    files = [file for file in files if (file.parent.resolve(), file.name) not in superseded]
    for file in files:
        verified = False
        catalogue = False
        probe = None
        recording = None
        with file.open(encoding="utf-8") as rows:
            for row in map(json.loads, rows):
                case = row["case"]
                if "proof" in row:
                    if verified or not probe or len(row["proof"]) != 2 or not all(row["proof"]):
                        raise ValueError(f"{file}: invalid planted-fault proof")
                    verified = True
                    planted[case] += 1
                    continue
                if row.get("complete") is True:
                    continue
                query = row["query"]
                if case not in CASES or recording and case != recording:
                    raise ValueError(f"{file}: inconsistent recording")
                recording = case
                if row["differences"] and query.get("dataset") in SKIPS_HOURS:
                    skipped[case, query["dataset"]] += 1
                elif row["differences"] or (case != "open8" and ("rust" in row or "blood" in row)):
                    failed = True
                    print(case, row["tool"], query.get("dataset"), query.get("param", {}), row["differences"],
                          row["examples"][:1], row.get("rust", ""), row.get("blood", ""))
                if "catalogue" in row:
                    if names and names != row["catalogue"]:
                        raise ValueError("different Rust catalogues")
                    catalogue = True
                    names = row["catalogue"]
                elif "descriptor" in row:
                    name = query["dataset"]
                    if name != row["descriptor"]["name"] or name in descriptions[case]:
                        raise ValueError(f"invalid or duplicate {case} descriptor {name}")
                    descriptions[case][name] = row["descriptor"]
                else:
                    if not query.pop("recording").endswith(f"/{case}.battleplan"):
                        raise ValueError(f"{file}: wrong recording")
                    if "hour" in query:
                        _, country, branch, hours = CASES[case]
                        probe = (query == dict(dataset="world.countries", hour=hours[0][0],
                                              branch=branch, keys=[country], limit=0)
                                 and min(row["rows"]) > 0)
                        continue
                    question = key(query)
                    if question in data[case]:
                        raise ValueError(f"duplicate {case} {question}")
                    data[case][question] = row
        if not (catalogue and verified):
            raise ValueError(f"{file}: missing Rust catalogue or name probe")
    if len(names) != COUNT:
        raise ValueError("missing Rust catalogue")
    datasets = {entry["name"] for entry in names}
    nonempty = [set(), set()]
    witnesses = collections.defaultdict(set)
    refused = set()
    waived = collections.Counter()
    for case in CASES:
        if not planted[case] or descriptions[case].keys() != datasets:
            raise ValueError(f"{case}: missing name proof or descriptors {datasets - descriptions[case].keys()}")
        expected = {key(q) for descriptor in descriptions[case].values() for q in questions(case, descriptor)}
        asked = data[case]
        if expected != asked.keys():
            raise ValueError(f"{case}: unpaired questions {expected ^ asked.keys()}")
        for row in asked.values():
            waived[row["query"]["dataset"]] += row.get("approved", 0)
            if "rust" in row or "blood" in row:
                refused.add(row["query"]["dataset"])
            for side, count in enumerate(row["rows"]):
                if count:
                    nonempty[side].add(row["query"]["dataset"])
                    witnesses[row["query"]["dataset"]].add(case)
        print(case, len(descriptions[case]), "datasets,", len(asked), "reads,",
              sum(row["differences"] > 0 for row in asked.values()), "differ,",
              sum("rust" in row for row in asked.values()), "Rust refusals,",
              sum("blood" in row for row in asked.values()), "Blood refusals")
    no_rows = datasets - nonempty[0] - nonempty[1]
    print("empty on both sides across all recordings:", sorted(no_rows - refused))
    print("no rows on either side, refusals on some recordings:", sorted(no_rows & refused))
    print("single-witness datasets:", sorted(name for name, seen in witnesses.items() if len(seen) == 1))
    print("fields that differ only by an approved fault of the app:", {name: count for name, count in waived.items() if count})
    print("the app skips hours, not judged here:", dict(skipped))
    print("nonempty on one side only:", sorted(nonempty[0] ^ nonempty[1]))
    print(sum(planted.values()), "planted differences refused")
    return int(failed)


def _shard_status(path):
    """Return (completed, valid_rows) for a shard jsonl file; tolerates a truncated trailing line."""
    if not path.is_file():
        return False, 0
    rows, complete = 0, False
    with path.open(encoding="utf-8", errors="replace") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                break
            rows += 1
            if isinstance(entry, dict) and entry.get("complete") is True:
                complete = True
    return complete, rows


def on_boat(args):
    """One warm pair per shard. The cases share three sandboxes."""
    began = time.monotonic()
    args.work.mkdir(parents=True)
    app = args.work / "app"
    app.mkdir()
    shutil.copyfile(args.blood, app / "battleplan.exe")
    for dll in args.blood.parent.glob("*.dll"):
        shutil.copyfile(dll, app / dll.name)
    profile = args.work / "profile.json"
    shutil.copyfile(args.profile, profile)
    script = Path(__file__).resolve()
    reference = "reference/programs/19f46a0997"
    # UK has by far the longest histories. Spread its readers across machines.
    batches = [
        [("uk8", 0, 4), ("long8", 0, 3), ("fixture8", 0, 2)],
        [("uk8", 2, 4), ("long8", 1, 3), ("fixture8", 1, 2)],
        [("uk8", 1, 4), ("uk8", 3, 4), ("long8", 2, 3), ("open8", 0, 1)],
    ]

    def launch(index):
        commands = []
        data = {"game", "mods", "stacks", reference}
        for case, part, parts in batches[index]:
            name = f"{case}-{part}"
            data.add(f"reference/inputs/{case}.battleplan")
            commands.append(shlex.join([
                "python3", script.name, "run", f"{args.root}/{reference}/battleplan.exe",
                "app/battleplan.exe", args.root + "/game", profile.name, case, name, name + ".jsonl",
                "--part", str(part), "--parts", str(parts), "--keep", "kept-" + name,
            ]))
        cmd = [sys.executable, str(args.launcher), "--minutes", "10", "--send", str(script),
               str(app), str(profile), "--data", *sorted(data), "--fetch", "*.jsonl", "kept-*",
               "--to", str(args.work), "--", *commands]
        env = os.environ.copy()
        if args.machines:
            env["ONLY_VM"] = args.machines[index]
        return subprocess.run(cmd, env=env).returncode

    with ThreadPoolExecutor(len(batches)) as workers:
        results = list(workers.map(launch, range(len(batches))))
    print("Sandbox exit codes", results, "wall seconds", round(time.monotonic() - began, 2))
    interrupted = []
    for index, batch in enumerate(batches):
        for case, part, parts in batch:
            name = f"{case}-{part}"
            shard_file = args.work / f"{name}.jsonl"
            complete, rows = _shard_status(shard_file)
            if not complete:
                out_file = shard_file
                work_dir = args.work / name
                if out_file.exists():
                    attempt = 1
                    while (args.work / f"{name}-resume-{attempt}.jsonl").exists():
                        attempt += 1
                    out_file = args.work / f"{name}-resume-{attempt}.jsonl"
                    work_dir = args.work / f"{name}-resume-{attempt}"
                resume = [
                    "python3", str(script), "run", f"{args.root}/{reference}/battleplan.exe",
                    str(app / "battleplan.exe"), args.root + "/game", str(profile), case,
                    str(work_dir), str(out_file),
                    "--part", str(part), "--parts", str(parts), "--keep", str(args.work / f"kept-{name}"),
                ]
                if rows > 0:
                    resume += ["--resume", str(shard_file)]
                interrupted.append((name, results[index], rows, shlex.join(resume)))
    if interrupted:
        print(f"{len(interrupted)} interrupted shard(s); resume each with:")
        for name, rc, rows, command in interrupted:
            print(f"  {name} (sandbox exit {rc}, {rows} rows kept): {command}")
        return 1
    return summary([args.work]) or int(any(results))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    run = modes.add_parser("run")
    run.add_argument("rust", type=Path)
    run.add_argument("blood", type=Path)
    run.add_argument("game", help="Windows path to the game; reference and stacks lie beside it")
    run.add_argument("profile", type=Path, help="valid version 2 settings file, game path replaced")
    run.add_argument("case", choices=CASES)
    run.add_argument("work", type=Path)
    run.add_argument("output", type=Path)
    run.add_argument("--part", type=int, default=0)
    run.add_argument("--parts", type=int, default=1)
    run.add_argument("--only", nargs="+")
    run.add_argument("--keep", type=Path, help="folder for both whole replies of every question that differs")
    run.add_argument("--resume", type=Path, nargs="+", default=[],
                     help="previous partial outputs of this case, same two programs and inputs")
    boat = modes.add_parser("boat")
    boat.add_argument("launcher", type=Path, help="path to boat-run.py")
    boat.add_argument("blood", type=Path, help="battleplan.exe beside its DLLs")
    boat.add_argument("root", help="Windows path to the reference inputs, game and stacks on Boat")
    boat.add_argument("profile", type=Path)
    boat.add_argument("work", type=Path)
    boat.add_argument("--machines", nargs=3, help="three assigned sandbox IDs")
    report = modes.add_parser("report")
    report.add_argument("files", nargs="+", type=Path)
    args = parser.parse_args()
    if args.mode == "run":
        if not 0 <= args.part < args.parts:
            parser.error("part must be between zero and parts minus one")
        compare(args)
    elif args.mode == "boat":
        return on_boat(args)
    else:
        return summary(args.files)


if __name__ == "__main__":
    sys.exit(main())
