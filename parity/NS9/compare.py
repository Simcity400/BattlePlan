"""Parity checks for NS9 (`pkg/settings/simulator`) and NS3 (`pkg/naval/setup`) share codes against PR #2060 (5cab099c3a).

    python parity/NS9/compare.py OURS WORK [--cli CLI] [--app APP] [--navy NAVY_DIR] [--skip-app]

OURS is the built `parity_ns9.exe`. WORK is a fresh throwaway directory (never inside user data).
CLI and APP default to $BATTLEPLAN_PARITY_DATA/reference/programs/5cab099c3a/battleplan-cli.exe and battleplan.exe.
When run under Linux (Boat), Wine is invoked automatically for .exe binaries."""
import argparse
import concurrent.futures
import json
import os
import pathlib
import shutil
import subprocess
import sys

IS_WIN = os.name == "nt"
DATA = os.environ.get("BATTLEPLAN_PARITY_DATA", ".")
DEFAULT_REF = f"{DATA}/reference/programs/5cab099c3a"
DEFAULT_NAVY = f"{DATA}/captures/navy"


def run_exe(exe, args, env=None, timeout=120):
    cmd = [str(exe), *args] if IS_WIN else ["wine", str(exe), *args]
    merged = {**os.environ, **(env or {})}
    return subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", env=merged, timeout=timeout)


def clean_env(base):
    e = str(base)
    return {
        "LOCALAPPDATA": e,
        "APPDATA": e,
        "USERPROFILE": e,
        "BATTLEPLAN_CACHE": e,
        "BATTLEPLAN_BUNDLED_FONTS": "1",
        "BATTLEPLAN_HEADLESS_NO_DRAW": "1",
        "HERE": "short",
    }


def sample_design(name="Bismarck \u201cII\u201d", hull="ship_hull_heavy_3"):
    return {
        "name": name,
        "hull": hull,
        "modules": {
            "fixed_ship_battery_slot": "ship_heavy_battery_3",
            "front_1_custom_slot": "ship_heavy_battery_3",
            "rear_1_custom_slot": "ship_heavy_battery_3",
        },
        "upgrades": {"ship_gun_upgrade": 2},
        "maker": {"organisation": "blohm", "traits": ["fast"]},
    }


def sample_side(tag="GER", hull="ship_hull_heavy_3", ships=4, design_name="Bismarck"):
    return {
        "nations": [{
            "tag": tag,
            "technologies": ["early_ship_hull_heavy"],
            "doctrine": {"grand": "fleet_in_being", "tracks": {"capital": {"subdoctrine": "grand_battlefleet", "rewards": 2}}},
            "ideas": ["naval_academy"],
            "bonuses": {"own_bonuses": {"navy_capital_ship_attack_factor": 10000}},
            "designs": [sample_design(design_name, hull)],
            "forces": [{
                "name": "Home Fleet",
                "mission": "Patrol",
                "risk": "Medium",
                "stance": 2,
                "fuel": 100000,
                "supply": 100000,
                "arrives": 0,
                "repair": "Low",
                "efficiency": 100000,
                "ships": [{
                    "design": 0,
                    "count": ships,
                    "strength": 100000,
                    "organisation": 100000,
                    "experience": 20000,
                    "names": ["Tirpitz"],
                    "damage": {},
                    "pride": True,
                }],
            }],
            "planes": [],
        }],
        "commander": {
            "token": None,
            "name": "L\u00fctjens",
            "portrait": None,
            "level": 4,
            "experience": 50000,
            "attack": 3,
            "defence": 4,
            "maneuvering": 2,
            "coordination": 3,
            "traits": ["bold"],
        },
        "radar": 0,
        "mines": 0,
        "air_superiority": 0,
        "admirals": [],
    }


def sample_setup(name="Denmark Strait", own_ships=4, enemy_ships=5, own_hull="ship_hull_heavy_3"):
    return {
        "name": name,
        "sides": [sample_side("GER", own_hull, own_ships, "Bismarck"), sample_side("ENG", "ship_hull_heavy_3", enemy_ships, "Hood")],
        "conditions": {
            "terrain": "ocean",
            "region": None,
            "weather": "Clear",
            "arctic_water": False,
            "year": 1939,
            "month": 5,
            "day": 24,
            "start_hour": 5,
            "sunrise": 5,
            "sunset": 21,
            "decryption": 0,
            "dominance": 50000,
            "search_days": 30,
            "opening": "InBattle",
            "attacker": "Either",
        },
        "edits": [{"Setting": {"section": "NNavy", "key": "BASE_SPOTTING", "values": [150000]}}],
    }


def check_codes(ours, cli, work):
    print("=== NS3 Share Codes ===")
    env = clean_env(work / "env-codes")
    (work / "env-codes").mkdir(parents=True, exist_ok=True)

    rich = sample_setup()
    hostile = sample_setup("Hostile", own_ships=4294967295, enemy_ships=1, own_hull="ship_hull_carrier_3")
    hostile["sides"][0]["nations"][0]["forces"][0]["ships"].append({
        "design": 99,
        "count": 4294967295,
        "strength": 100000,
        "organisation": 100000,
        "experience": 20000,
        "names": [],
        "damage": {},
        "pride": False,
    })

    # Encode setups via Rust CLI first to get ground-truth BPN1 codes.
    rust_codes = {}
    for label, setup in [("rich", rich), ("hostile", hostile)]:
        p = work / f"setup-{label}.json"
        p.write_text(json.dumps(setup), encoding="utf-8")
        r = run_exe(cli, ["simulator", "setup", str(p)], env=env)
        if r.returncode != 0:
            raise RuntimeError(f"Rust CLI failed encoding {label}: {r.stdout} {r.stderr}")
        reply = json.loads(r.stdout)
        rust_codes[label] = (reply["result"]["code"], reply["result"]["held"])

    code_rich = rust_codes["rich"][0]
    code_hostile = rust_codes["hostile"][0]
    flipped = code_rich[:-2] + ("A" if code_rich[-2] != "A" else "B") + code_rich[-1]
    wrapped = f"  {code_rich[:9]}\\r\\n\\t{code_rich[9:30]} \u00a0{code_rich[30:]}\\n"

    # Build batch for parity_ns9 codes.
    lines = [
        f"ENCODE\t{json.dumps({'Battle': rich}, separators=(',', ':'))}",
        f"ENCODE\t{json.dumps({'Battle': hostile}, separators=(',', ':'))}",
        f"ENCODE\t{json.dumps({'Fleet': sample_side()}, separators=(',', ':'))}",
        f"ENCODE\t{json.dumps({'Design': sample_design()}, separators=(',', ':'))}",
        f"DECODE\t{code_rich}",
        f"DECODE\t{wrapped}",
        f"DECODE\t{code_hostile}",
        f"CARRIERS\t{code_hostile}",
    ]
    bad_codes = [
        ("newer_2", "BPN2.AAAA"),
        ("newer_empty", "BPN.AAAA"),
        ("newer_10", "BPN10.AAAA"),
        ("cut_empty", "BPN1."),
        ("cut_short", "BPN1.AAAA"),
        ("cut_mod1", "BPN1.AAAAA"),
        ("bad_chars", "BPN1.!!!!"),
        ("bad_sum", flipped),
        ("cut_tail", code_rich[:-1]),
        ("cut_head", code_rich[:20]),
        ("extra_dot", code_rich + "."),
        ("extra_tail", code_rich + "AAAA"),
    ]
    non_codes = ["", "BPN1", "hello", "XPN1.AAAA", "bpn1.AAAA", ".BPN1"]
    for _, text in bad_codes:
        lines.append(f"DECODE\t{text}")
    for text in non_codes:
        lines.append(f"DECODE\t{text}")

    batch = work / "codes.txt"
    batch.write_text("\n".join(lines) + "\n", encoding="utf-8")
    r = run_exe(ours, ["codes", str(batch)], env=env)
    if r.returncode != 0:
        raise RuntimeError(f"parity_ns9 codes failed: {r.stderr}")
    out_lines = r.stdout.splitlines()
    assert len(out_lines) == len(lines), f"line count mismatch: {len(out_lines)} vs {len(lines)}"

    diffs = 0
    # 1. Compare our encoded Battle codes byte-for-byte with Rust CLI.
    our_rich_code = out_lines[0].split("\t", 1)[1]
    our_hostile_code = out_lines[1].split("\t", 1)[1]
    if our_rich_code != code_rich:
        print(f"DIFF rich code: ours={our_rich_code[:40]}... rust={code_rich[:40]}...")
        diffs += 1
    if our_hostile_code != code_hostile:
        print(f"DIFF hostile code: ours={our_hostile_code[:40]}... rust={code_hostile[:40]}...")
        diffs += 1
    # 2. Check our Fleet & Design codes decode identically in BOTH Rust CLI (`battleplan-cli simulator setup`) and ours.
    fleet_expected = {"Fleet": sample_side()}
    design_expected = {"Design": sample_design()}
    for idx, expected_shared, label in [(2, fleet_expected, "fleet"), (3, design_expected, "design")]:
        if not out_lines[idx].startswith("CODE\tBPN1."):
            print(f"DIFF {label} encode failed: {out_lines[idx]!r}")
            diffs += 1
            continue
        our_code = out_lines[idx].split("\t", 1)[1]
        rr = run_exe(cli, ["simulator", "setup", our_code], env=env)
        if rr.returncode != 0:
            print(f"DIFF Rust CLI rejected our {label} code: {rr.stdout} {rr.stderr}")
            diffs += 1
            continue
        reply = json.loads(rr.stdout)
        if not reply.get("ok") or reply["result"]["held"] != expected_shared or reply["result"]["code"] != our_code:
            print(f"DIFF {label} code vs Rust CLI: ok={reply.get('ok')} code_eq={reply.get('result', {}).get('code') == our_code}")
            diffs += 1
        # Also verify our own decoder round-trips our Fleet/Design code cleanly.
        dec_batch = work / f"decode-{label}.txt"
        dec_batch.write_text(f"DECODE\t{our_code}\n", encoding="utf-8")
        dr = run_exe(ours, ["codes", str(dec_batch)], env=env)
        dparts = dr.stdout.strip().split("\t", 2)
        if dr.returncode != 0 or dparts[0] != "OK" or dparts[1] != our_code or json.loads(dparts[2]) != expected_shared:
            print(f"DIFF our decoder failed on {label} code: {dr.stdout!r}")
            diffs += 1
    # 3. Check decoded Battle JSON matches Rust CLI's decoded Shared JSON (`held`).
    for idx, expected_shared, label in [(4, rust_codes["rich"][1], "rich"), (5, rust_codes["rich"][1], "wrapped"), (6, rust_codes["hostile"][1], "hostile")]:
        parts = out_lines[idx].split("\t", 2)
        assert parts[0] == "OK", f"decode {label} failed: {parts}"
        decoded = json.loads(parts[2])
        if decoded != expected_shared:
            print(f"DIFF decoded {label}")
            diffs += 1
    # 4. Check hostile billion-carrier lazy enumeration.
    cparts = out_lines[7].split("\t")
    assert cparts[0] == "CARRIERS" and cparts[1] == "4294967295" and cparts[2] == "Tirpitz" and cparts[3] == "Bismarck 4294967295", f"bad carriers: {cparts}"
    assert int(cparts[4]) < 200, f"too many carrier allocs: {cparts[4]}"
    print(f"  hostile billion-carrier code: count={cparts[1]}, first={cparts[2]!r}, last={cparts[3]!r}, allocs={cparts[4]}")

    # 5. Compare every damaged/cut/newer code's error message against Rust CLI.
    offset = 8
    for i, (label, text) in enumerate(bad_codes):
        our_err = out_lines[offset + i].split("\t", 1)[1]
        rr = run_exe(cli, ["simulator", "setup", text], env=env)
        rust_reply = json.loads(rr.stdout)
        rust_err = rust_reply["error"]["message"]
        if our_err != rust_err:
            print(f"DIFF bad code {label} ({text!r}): ours={our_err!r} vs rust={rust_err!r}")
            diffs += 1
    # 6. Check non-codes error text in ours.
    offset += len(bad_codes)
    for i, text in enumerate(non_codes):
        our_err = out_lines[offset + i].split("\t", 1)[1]
        if our_err != "this is not a BattlePlan naval code":
            print(f"DIFF non-code {text!r}: ours={our_err!r}")
            diffs += 1

    print(f"  codes checked: {len(lines)} cases (2 byte-exact Battle codes, 2 byte-exact Fleet/Design codes vs Rust CLI + self-decode, 3 decoded battles, 1 hostile 4.29B carrier code, {len(bad_codes)} damaged/cut/newer vs Rust CLI, {len(non_codes)} non-codes), {diffs} differ")
    return diffs


def run_rust_app(app, data_dir, script, work_dir, navy_dir=None):
    elsewhere = work_dir / "elsewhere"
    elsewhere.mkdir(parents=True, exist_ok=True)
    script_path = work_dir / "script.json"
    snap_path = work_dir / "last.json"
    script_path.write_text(json.dumps(script), encoding="utf-8")
    args = [
        "--headless",
        "--data", str(data_dir),
        "--script", str(script_path),
        "--snapshot", str(snap_path),
        "--size", "1400x900",
        "--scale", "1",
    ]
    if navy_dir:
        args += [
            "--recording", f"{navy_dir}/recordings/plain.battleplan",
            "--game", f"{navy_dir}/game",
            "--user", f"{navy_dir}/users/plain",
        ]
    env = clean_env(elsewhere)
    env["BATTLEPLAN_TEST_SHADER_CACHE"] = str(work_dir / "shaders")
    r = run_exe(app, args, env=env, timeout=120)
    if r.returncode != 0 or not snap_path.exists():
        raise RuntimeError(f"Rust app failed (exit {r.returncode}): {r.stderr[-800:]}")
    return json.loads(snap_path.read_text(encoding="utf-8"))


def check_documents(ours, app, navy_dir, work, skip_app):
    print("=== NS9 Saved Battles (naval-simulator.json) ===")
    docs_dir = work / "docs"
    out_dir = work / "docs-out"
    docs_dir.mkdir(parents=True, exist_ok=True)

    saved_20 = [{"name": f"Saved {i}", "held": {"Battle": sample_setup(f"Saved {i}", i + 1, 2)}} for i in range(20)]
    valid_cases = {
        "01-empty.json": {"version": 1, "document": {"current": None, "saved": []}},
        "02-minimal.json": {"version": 1, "document": {}},
        "03-current-and-saved.json": {
            "version": 1,
            "document": {
                "current": sample_setup("Current"),
                "saved": [
                    {"name": "My Battle", "held": {"Battle": sample_setup("My Battle")}},
                    {"name": "My Fleet", "held": {"Fleet": sample_side()}},
                    {"name": "My Design", "held": {"Design": sample_design()}},
                ],
            },
        },
        "04-twenty-saved.json": {"version": 1, "document": {"current": sample_setup("Now"), "saved": saved_20}},
        "05-hostile-billions.json": {"version": 1, "document": {"current": sample_setup("Huge", 4294967295, 1, "ship_hull_carrier_3"), "saved": []}},
    }
    bad_cases = {
        "10-newer-v2.json": '{"version":2,"document":{}}',
        "11-older-v0.json": '{"version":0,"document":{}}',
        "12-bad-json.json": "{not json",
        "13-wrong-root.json": "[]",
        "14-wrong-order.json": '{"document":{},"version":1}',
        "15-extra-field.json": '{"version":1,"document":{},"extra":1}',
        "16-bad-current.json": '{"version":1,"document":{"current":3}}',
    }
    for name, obj in valid_cases.items():
        (docs_dir / name).write_text(json.dumps(obj, indent=2), encoding="utf-8")
    for name, raw in bad_cases.items():
        (docs_dir / name).write_text(raw, encoding="utf-8")

    r = run_exe(ours, ["documents", str(docs_dir), "--write", str(out_dir)], env=clean_env(work / "env-docs"))
    if r.returncode != 0:
        raise RuntimeError(f"parity_ns9 documents failed: {r.stderr}")
    our_map = {}
    for line in r.stdout.splitlines():
        parts = line.split("\t", 2)
        our_map[parts[1]] = (parts[0], parts[2])

    diffs = 0
    for name, obj in valid_cases.items():
        if our_map.get(name, ("", ""))[0] != "OK":
            print(f"DIFF valid doc {name} failed in ours: {our_map.get(name)}")
            diffs += 1
            continue
        doc = obj["document"]
        expected = {"version": obj["version"], "document": {"current": doc.get("current", None), "saved": doc.get("saved", [])}}
        actual = json.loads((out_dir / name).read_text(encoding="utf-8"))
        if actual != expected:
            print(f"DIFF valid doc {name} content mismatch (saved={len(actual.get('document', {}).get('saved', []))} vs expected={len(expected['document']['saved'])})")
            diffs += 1
    for name in bad_cases:
        if our_map.get(name, ("", ""))[0] != "NOTICE":
            print(f"DIFF bad doc {name} was not refused in ours: {our_map.get(name)}")
            diffs += 1

    if skip_app:
        print(f"  documents checked in ours: {len(valid_cases)} valid, {len(bad_cases)} damaged/newer, {diffs} differ (Rust app skipped)")
        return diffs

    # Feed OUR re-saved documents (Battle/Fleet/Design, 20 saved, hostile billions) into Rust and verify 0 simulator notices.
    open_names = ["01-empty.json", "03-current-and-saved.json", "04-twenty-saved.json", "05-hostile-billions.json"]
    bad_names = ["10-newer-v2.json", "11-older-v0.json", "12-bad-json.json", "13-wrong-root.json", "14-wrong-order.json", "15-extra-field.json", "16-bad-current.json"]

    def check_one_open(idx, name):
        case_dir = work / f"ro{idx}"
        data_dir = case_dir / "d"
        (data_dir / "BattlePlan").mkdir(parents=True, exist_ok=True)
        shutil.copyfile(out_dir / name, data_dir / "BattlePlan" / "naval-simulator.json")
        snap = run_rust_app(app, data_dir, [{"frames": {"count": 2, "dt": 1.0 / 60.0}}], case_dir)
        rust_notices = [n["text"] for n in snap["app"]["notices"] if "naval simulator battles" in n["text"]]
        if rust_notices:
            return f"DIFF {name}: Rust refused our re-saved file: {rust_notices}"
        return None

    def check_one_bad(idx, name):
        case_dir = work / f"rb{idx}"
        data_dir = case_dir / "d"
        (data_dir / "BattlePlan").mkdir(parents=True, exist_ok=True)
        shutil.copyfile(docs_dir / name, data_dir / "BattlePlan" / "naval-simulator.json")
        snap = run_rust_app(app, data_dir, [{"frames": {"count": 2, "dt": 1.0 / 60.0}}], case_dir)
        rust_notices = [n["text"] for n in snap["app"]["notices"] if "naval simulator battles" in n["text"]]
        our_notice = our_map[name][1]
        if not rust_notices:
            return f"DIFF {name}: Rust produced no simulator notice; ours={our_notice!r}"
        if rust_notices[0] != our_notice:
            return f"DIFF {name} notice:\n  ours: {our_notice!r}\n  rust: {rust_notices[0]!r}"
        return None

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futs = [pool.submit(check_one_open, i, n) for i, n in enumerate(open_names)] + [pool.submit(check_one_bad, i, n) for i, n in enumerate(bad_names)]
        for fut in futs:
            err = fut.result()
            if err:
                print(err)
                diffs += 1

    # Rust -> Ours -> Rust real saved-battle round-trip via AppEvent!
    rt_dir = work / "rt1"
    rt_data = rt_dir / "d"
    rt_data.mkdir(parents=True, exist_ok=True)
    save_script = [
        {"app": {"Go": "Simulator"}},
        {"app": {"Simulator": {"Change": {"setup": sample_setup("Rust Battle", 7, 9), "step": None}}}},
        {"app": {"Simulator": {"Save": "Zed Clash"}}},
        {"app": {"Simulator": {"Change": {"setup": sample_setup("After Save", 1, 2), "step": None}}}},
        {"frames": {"count": 5, "dt": 1.0 / 60.0}},
        "settle",
        {"frames": {"count": 2, "dt": 1.0 / 60.0}},
    ]
    snap1 = run_rust_app(app, rt_data, save_script, rt_dir)
    rust_file = rt_data / "BattlePlan" / "naval-simulator.json"
    if not rust_file.exists():
        print("DIFF Rust did not write BattlePlan/naval-simulator.json")
        diffs += 1
    else:
        rt_in = work / "rt-in"
        rt_out = work / "rt-out"
        rt_in.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(rust_file, rt_in / "naval-simulator.json")
        rr = run_exe(ours, ["documents", str(rt_in), "--write", str(rt_out)], env=clean_env(work / "env-rt"))
        if rr.returncode != 0 or not rr.stdout.startswith("OK\tnaval-simulator.json\t"):
            print(f"DIFF ours could not open Rust's naval-simulator.json: {rr.stdout} {rr.stderr}")
            diffs += 1
        else:
            # Feed OUR written naval-simulator.json back into Rust, load saved slot 0 ("Zed Clash" over "After Save"), and settle.
            back_dir = work / "rt2"
            back_data = back_dir / "d"
            (back_data / "BattlePlan").mkdir(parents=True, exist_ok=True)
            shutil.copyfile(rt_out / "naval-simulator.json", back_data / "BattlePlan" / "naval-simulator.json")
            open_script = [
                {"app": {"Go": "Simulator"}},
                {"app": {"Simulator": {"Load": 0}}},
                {"frames": {"count": 5, "dt": 1.0 / 60.0}},
                "settle",
                {"frames": {"count": 2, "dt": 1.0 / 60.0}},
            ]
            snap2 = run_rust_app(app, back_data, open_script, back_dir)
            notices2 = [n["text"] for n in snap2["app"]["notices"] if "naval simulator battles" in n["text"] or "refused" in n["text"].lower()]
            rust_bytes = rust_file.read_bytes()
            our_bytes = (rt_out / "naval-simulator.json").read_bytes()
            back_bytes = (back_data / "BattlePlan" / "naval-simulator.json").read_bytes()
            rust_doc = json.loads(rust_bytes)
            our_doc = json.loads(our_bytes)
            back_doc = json.loads(back_bytes)
            saved_battle = rust_doc["document"]["saved"][0]["held"]["Battle"]
            if (
                notices2
                or our_doc != rust_doc
                or back_doc["document"]["saved"] != rust_doc["document"]["saved"]
                or back_doc["document"]["current"] != saved_battle
                or back_doc["document"]["current"] == rust_doc["document"]["current"]
            ):
                print(
                    f"DIFF Rust->Ours->Rust round-trip: notices={notices2} "
                    f"our_eq_rust={our_doc == rust_doc} "
                    f"back_current={back_doc['document']['current']['name']!r} expected={saved_battle['name']!r}"
                )
                diffs += 1
            else:
                print(f"  Rust -> Ours -> Rust round-trip OK! (Rust wrote {len(rust_bytes)} B, ours wrote {len(our_bytes)} B, exact bytes={rust_bytes == our_bytes}, equal JSON=True, Load(0) replaced 'After Save' with 'Zed Clash' with 0 notices)")

    print(f"  documents checked: {len(valid_cases)} valid, {len(bad_cases)} damaged/newer vs Rust app + full Rust->Ours->Rust round-trip, {diffs} differ")
    return diffs


EXPECTED_EVENTS = {
    1: "EVENTS\tseed=1\tsteps=500\tapplied=286\trefused=214\tdigest=bf4b7642a57aecff",
    2: "EVENTS\tseed=2\tsteps=500\tapplied=298\trefused=202\tdigest=a1c063dbc8b8cbb1",
    3: "EVENTS\tseed=3\tsteps=500\tapplied=289\trefused=211\tdigest=2e0e4f8ebb4d17e3",
    4: "EVENTS\tseed=4\tsteps=500\tapplied=295\trefused=205\tdigest=917f33fd52e485e6",
    5: "EVENTS\tseed=5\tsteps=500\tapplied=306\trefused=194\tdigest=ea76aac91018dcaf",
}


def event_summary(seed, rows):
    """Recount the steps and hash their UTF-8 bytes independently of the Blood summary."""
    digest = 0xcbf29ce484222325
    applied = refused = writes = pending = 0
    for row in rows:
        token = json.loads(row)
        if pending:
            pending -= 1
            if token.startswith("W"):
                document = json.loads(token[1:])
                if not isinstance(document, dict) or not isinstance(document.get("saved"), list):
                    raise ValueError(f"invalid shelf at step {applied + refused}")
                writes += 1
            elif token not in {"R", "S", "L", "TF", "TB", "F", "Q", "X", "U", "P"}:
                raise ValueError(f"unknown effect {token!r}")
        elif token.startswith("ok:") and token.endswith(":"):
            pending = int(token[3:-1])
            applied += 1
        elif token in {"stale", "notnow", "same"} or token.startswith("err:"):
            refused += 1
        else:
            raise ValueError(f"unknown outcome {token!r}")
        for byte in token.encode("utf-8"):
            digest = ((digest ^ byte) * 0x100000001b3) & 0xffffffffffffffff
    if pending or not writes:
        raise ValueError(f"unfinished effects={pending}, documents={writes}")
    return f"EVENTS\tseed={seed}\tsteps={applied + refused}\tapplied={applied}\trefused={refused}\tdigest={digest:016x}"


def check_events(ours, work):
    print("=== NS9 Seeded Random Events ===")
    env = clean_env(work / "env-events")
    (work / "env-events").mkdir(parents=True, exist_ok=True)
    diffs = 0
    for seed in range(1, 6):
        r = run_exe(ours, ["events", str(seed), "500", "--trace"], env=env)
        if r.returncode != 0:
            raise RuntimeError(f"events seed {seed} failed: {r.stderr}")
        *rows, line = r.stdout.rstrip("\n").split("\n")
        traced = event_summary(seed, rows)
        expected = EXPECTED_EVENTS.get(seed, "")
        if line != expected or traced != expected:
            print(f"DIFF events seed {seed}:\n  ours: {line!r}\n  trace: {traced!r}\n  want: {expected!r}")
            diffs += 1
        else:
            print(" ", line)
    return diffs


def check_cost(ours, work):
    print("=== NS9 Slider Drag Cost ===")
    env = clean_env(work / "env-cost")
    (work / "env-cost").mkdir(parents=True, exist_ok=True)
    r = run_exe(ours, ["cost"], env=env)
    if r.returncode != 0:
        raise RuntimeError(f"cost failed: {r.stderr}")
    for line in r.stdout.splitlines():
        print(" ", line)
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("ours")
    p.add_argument("work")
    p.add_argument("--cli", default=f"{DEFAULT_REF}/battleplan-cli.exe")
    p.add_argument("--app", default=f"{DEFAULT_REF}/battleplan.exe")
    p.add_argument("--navy", default=DEFAULT_NAVY)
    p.add_argument("--skip-app", action="store_true")
    p.add_argument("--only", choices=("codes", "documents", "events", "cost"))
    args = p.parse_args()
    work = pathlib.Path(args.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    diffs = 0
    if args.only in (None, "codes"):
        diffs += check_codes(args.ours, args.cli, work)
    if args.only in (None, "documents"):
        diffs += check_documents(args.ours, args.app, args.navy, work, args.skip_app)
    if args.only in (None, "events"):
        diffs += check_events(args.ours, work)
    if args.only in (None, "cost"):
        diffs += check_cost(args.ours, work)
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
