"""Timed desktop release performance gate with ratcheting baselines (Python 3.11+).

usage:
  python tools/check-desktop-perf.py [--against REF] [--allow-increase]
      [--exe PATH] [--recording NAME_OR_FILE] [--scratch DIR]
      [--game DIR] [--user DIR] [--baseline FILE] [--trials N]
      [--tighten] [--init] [--tree-only] [--json FILE]

Enforces ADR 1444 on every push:
1. Validates `perf/desktop-baseline.toml` and, with `--against REF`, verifies that no committed
   baseline or spread increased compared to REF (ratchet-down only, unless `--allow-increase` is
   given). A baseline measured on another recording or under another schema is not comparable and
   is reported as re-measured.
2. When a desktop GPU, a release `battleplan` binary, and a scratch recording are available, runs
   the headless release passes `--trials` times (3 unless told otherwise) and judges the median of:
   - loads, page switches, seeks, playback, scroll, zoom, pan, drag, hover, expand, drill-down,
   - a seeded storm of state changes on the dashboard and on the map, each timed from the input
     to its finished picture (the wall time of one change, and its p50 and p95 per kind),
   - leaving the map for the dashboard and coming back to it, and the map in a second process,
   - export preview scrubbing (jumps and drag),
   - memory in every scenario and at its peak.
   Every reading is compared with its committed baseline plus its noise: the larger of
   `noise_pct` of the baseline and `noise_spreads` times the spread measured between trials when
   the baseline was set. No allowance is a fixed number of milliseconds, so a 1 ms operation is
   judged as closely as a 100 ms one.
   When a reading is faster than its baseline by more than that same noise, `--tighten` locks in
   the lower baseline and the spread of this run (ratchet down only; never loosens).
3. Where no GPU, release binary, or scratch recording is available (such as hosted CI), prints a
   plain `not run here: timed release gate (...)` line and exits 0 after validating the baseline.

Exits 0 on pass (or skipped timed pass with valid baseline), 1 on regression/ratchet violation,
2 on invalid baseline or invocation error.
"""

import argparse
import importlib.util
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
_TOOLS = str(ROOT / "tools")
_LOCAL = str(ROOT / "tools" / "local")
for _dir in (_LOCAL, _TOOLS):
    if _dir not in sys.path:
        sys.path.insert(0, _dir)

import memory_bench
import recordings as scratch_recordings
import scratch as scratch_folder

SCHEMA = 2
BASELINE_REL = "perf/desktop-baseline.toml"
BASELINE = ROOT / BASELINE_REL
MIB = 1024 * 1024
TRIALS = 3
STORM_SEED = 1444
EXE_NAME = "battleplan.exe" if os.name == "nt" else "battleplan"
GPU_MISSING_MARKERS = (
    "no suitable graphics adapter",
    "no adapter",
    "failed to find an appropriate adapter",
    "could not find a graphics adapter",
    "vulkan",
)
POLICY = ("noise_pct", "noise_spreads", "mem_noise_pct")
HOST = ("host_busy", "host_margin")
RECORDING = ("size", "sha256", "pages_sha256")
PAGES_REL = "perf/desktop-pages.json"
PAGES = ROOT / PAGES_REL

TIMING_OPERATIONS = (
    ("recording_first_open", "Recording settled after its first open", 500.0),
    ("dashboard_load_cold", "Dashboard page, first visit (cold: page A)", 50.0),
    ("dashboard_page_switch_cold", "Dashboard page, first visit (cold: page B)", 50.0),
    ("dashboard_page_switch_warm", "Dashboard page, return (warm: page A)", 50.0),
    ("dashboard_seek_cold_p50", "Dashboard seek (cold p50)", 50.0),
    ("dashboard_seek_warm_p50", "Dashboard seek (warm p50)", 50.0),
    ("dashboard_play_start_cold", "Dashboard playback start (cold)", 50.0),
    ("dashboard_play_start_warm", "Dashboard playback start (warm)", 50.0),
    ("dashboard_play_frame_p50", "Dashboard playback frame (p50)", 16.67),
    ("dashboard_play_frame_p95", "Dashboard playback frame (p95)", 50.0),
    ("dashboard_scroll_cold_p50", "Dashboard scroll (cold p50)", 50.0),
    ("dashboard_scroll_warm_p50", "Dashboard scroll (warm p50)", 50.0),
    ("dashboard_zoom_cold_p50", "Dashboard chart zoom (cold p50)", 50.0),
    ("dashboard_zoom_warm_p50", "Dashboard chart zoom (warm p50)", 50.0),
    ("dashboard_pan_cold_p50", "Dashboard chart pan (cold p50)", 50.0),
    ("dashboard_pan_warm_p50", "Dashboard chart pan (warm p50)", 50.0),
    ("dashboard_drag_cold_p50", "Dashboard timeline drag (cold p50)", 50.0),
    ("dashboard_drag_warm_p50", "Dashboard timeline drag (warm p50)", 50.0),
    ("dashboard_drag_settle", "Dashboard timeline drag settles after release (slowest)", 50.0),
    ("dashboard_hover_cold_p50", "Dashboard hover (cold p50)", 50.0),
    ("dashboard_hover_warm_p50", "Dashboard hover (warm p50)", 50.0),
    ("dashboard_expand_cold", "Dashboard expand (cold)", 50.0),
    ("dashboard_expand_warm", "Dashboard expand (warm)", 50.0),
    ("dashboard_drill_cold", "Dashboard drill-down (cold)", 50.0),
    ("dashboard_drill_warm", "Dashboard drill-down (warm)", 50.0),
    ("dashboard_storm_change", "Dashboard storm (wall time per change)", 1.0),
    ("dashboard_storm_seek_near_p50", "Dashboard storm: seek within a day (p50)", 1.0),
    ("dashboard_storm_seek_near_p95", "Dashboard storm: seek within a day (p95)", 1.0),
    ("dashboard_storm_seek_far_p50", "Dashboard storm: seek anywhere (p50)", 1.0),
    ("dashboard_storm_seek_far_p95", "Dashboard storm: seek anywhere (p95)", 1.0),
    ("dashboard_storm_page_p50", "Dashboard storm: page switch (p50)", 1.0),
    ("dashboard_storm_page_p95", "Dashboard storm: page switch (p95)", 1.0),
    ("map_load_cold", "Map load (first ever, exempt from 50 ms)", 500.0),
    ("map_load_repeat", "Map load (second process)", 500.0),
    ("map_seek_cold_p50", "Map seek (cold p50)", 50.0),
    ("map_seek_warm_p50", "Map seek (warm p50)", 50.0),
    ("map_zoom_cold_p50", "Map zoom (cold p50)", 50.0),
    ("map_zoom_warm_p50", "Map zoom (warm p50)", 50.0),
    ("map_pan_cold_p50", "Map pan (cold p50)", 50.0),
    ("map_pan_warm_p50", "Map pan (warm p50)", 50.0),
    ("map_drag_cold_p50", "Map timeline drag (cold p50)", 50.0),
    ("map_drag_warm_p50", "Map timeline drag (warm p50)", 50.0),
    ("map_drag_settle", "Map timeline drag settles after release (slowest)", 50.0),
    ("map_hover_cold_p50", "Map hover (cold p50)", 50.0),
    ("map_hover_warm_p50", "Map hover (warm p50)", 50.0),
    ("map_click_cold", "Map click (cold)", 50.0),
    ("map_click_warm", "Map click (warm)", 50.0),
    ("map_storm_change", "Map storm (wall time per change)", 1.0),
    ("map_storm_seek_near_p50", "Map storm: seek within a day (p50)", 1.0),
    ("map_storm_seek_near_p95", "Map storm: seek within a day (p95)", 1.0),
    ("map_storm_seek_far_p50", "Map storm: seek anywhere (p50)", 1.0),
    ("map_storm_seek_far_p95", "Map storm: seek anywhere (p95)", 1.0),
    ("map_storm_used_change", "Map storm after zoom, pan, click and drag (wall time per change)", 1.0),
    ("map_storm_used_p95", "Map storm after zoom, pan, click and drag (p95)", 1.0),
    ("analytics_return", "Back to the dashboard from the map", 50.0),
    ("map_reopen", "Back to the map from the dashboard", 50.0),
    ("export_preview_scrub_cold_p50", "Export preview scrub (cold p50)", 50.0),
    ("export_preview_scrub_warm_p50", "Export preview scrub (warm p50)", 50.0),
    ("export_preview_drag_frame_p50", "Export preview drag frame (p50)", 50.0),
)

MEMORY_METRICS = (
    ("library_private_ws_mib", "Memory: library Private WS"),
    ("library_commit_mib", "Memory: library Commit"),
    ("analytics_idle_private_ws_mib", "Memory: analytics idle Private WS"),
    ("analytics_idle_commit_mib", "Memory: analytics idle Commit"),
    ("analytics_play_private_ws_mib", "Memory: analytics play Private WS"),
    ("analytics_play_commit_mib", "Memory: analytics play Commit"),
    ("map_open_private_ws_mib", "Memory: map open Private WS"),
    ("after_map_private_ws_mib", "Memory: after map Private WS"),
    ("peak_private_ws_mib", "Memory: peak Private WS"),
)


class Refused(Exception):
    """Invalid baseline file or invocation."""


class NoGpu(Exception):
    """The release binary found no desktop GPU adapter: the timed pass cannot run here."""


def load_baseline(path=BASELINE):
    path = Path(path)
    if not path.is_file():
        raise Refused(f"baseline file missing: {path}")
    return parse_baseline(path.read_text(encoding="utf-8"), str(path))


def _number(value, least=0.0, strictly=False):
    if not isinstance(value, (int, float)) or isinstance(value, bool) or not math.isfinite(value):
        return False
    return value > least if strictly else value >= least


def parse_baseline(text, origin=BASELINE_REL):
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise Refused(f"{origin}: invalid TOML: {error}") from None
    if data.get("schema") != SCHEMA:
        raise Refused(f"{origin}: schema {data.get('schema')!r} is not {SCHEMA}")
    for key in POLICY:
        if not _number(data.get(key)):
            raise Refused(f"{origin}: missing or invalid non-negative numeric key {key!r}")
    for key in HOST:
        if key in data and not _number(data[key]):
            raise Refused(f"{origin}: invalid {key}={data[key]!r}")
    rec = data.get("recording")
    if not isinstance(rec, dict) or not all(isinstance(rec.get(k), str) and rec[k] for k in RECORDING):
        raise Refused(f"{origin}: [recording] must declare {', '.join(RECORDING)}")
    for table, value, extra in (("operation", "baseline_ms", "target_ms"), ("memory", "baseline_mib", None)):
        entries = data.get(table)
        if not isinstance(entries, list) or not entries:
            raise Refused(f"{origin}: no [[{table}]] entries")
        seen = set()
        spread = "spread_ms" if table == "operation" else "spread_mib"
        for entry in entries:
            name = entry.get("name")
            if not isinstance(name, str) or not name or name in seen:
                raise Refused(f"{origin}: invalid or duplicate {table} name {name!r}")
            seen.add(name)
            if not isinstance(entry.get("label"), str) or not entry["label"]:
                raise Refused(f"{origin}: {table} {name}: missing label")
            for field in filter(None, (value, extra)):
                if not _number(entry.get(field), strictly=True):
                    raise Refused(f"{origin}: {table} {name}: invalid {field}={entry.get(field)!r}")
            if not _number(entry.get(spread)):
                raise Refused(f"{origin}: {table} {name}: invalid {spread}={entry.get(spread)!r}")
            if "raised" in entry and not (isinstance(entry["raised"], str) and entry["raised"].strip()):
                raise Refused(f"{origin}: {table} {name}: raised must say why the baseline rose")
    return data


def baseline_at(revision, rel_path=BASELINE_REL):
    """The baseline committed at a revision, or None when it has none or was measured under another schema."""
    shown = subprocess.run(
        ["git", "show", f"{revision}:{rel_path}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    if shown.returncode != 0:
        return None
    try:
        if tomllib.loads(shown.stdout).get("schema") != SCHEMA:
            return None
    except tomllib.TOMLDecodeError:
        return None
    return parse_baseline(shown.stdout, f"{revision}:{rel_path}")


def comparable(current, base):
    """Whether two baselines were measured on the same recording, pages and size, so their numbers can be compared."""
    return base is not None and all(current["recording"].get(key) == base["recording"].get(key) for key in RECORDING)


def check_ratchet_against_base(current, base):
    """Fail if any committed baseline or spread loosened, any metric was removed, or the noise policy widened."""
    if not comparable(current, base):
        return []
    failures = []
    for key in POLICY:
        cur_v, base_v = float(current[key]), float(base[key])
        if cur_v > base_v:
            failures.append(f"policy {key}: loosened from {base_v:g} to {cur_v:g}")
    for table, value, spread, unit in (("operation", "baseline_ms", "spread_ms", "ms"), ("memory", "baseline_mib", "spread_mib", "MiB")):
        cur = {entry["name"]: entry for entry in current[table]}
        for base_entry in base[table]:
            name = base_entry["name"]
            if name not in cur:
                failures.append(f"{table} {name}: removed from baseline")
                continue
            why = cur[name].get("raised")
            stated = bool(why) and why != base_entry.get("raised")
            for field in (value, spread):
                cur_v, base_v = float(cur[name][field]), float(base_entry[field])
                if cur_v > base_v and not stated:
                    failures.append(f"{table} {name}: {field} loosened {base_v:.2f} -> {cur_v:.2f} {unit} (+{cur_v - base_v:.2f} {unit})")
    return failures


def raises_against_base(current, base):
    """Every baseline that rose with a newly stated reason, for the reviewer to read: (name, old, new, unit, reason)."""
    if not comparable(current, base):
        return []
    found = []
    for table, value, unit in (("operation", "baseline_ms", "ms"), ("memory", "baseline_mib", "MiB")):
        before = {entry["name"]: entry for entry in base[table]}
        for entry in current[table]:
            old = before.get(entry["name"])
            if old and entry.get("raised") and entry["raised"] != old.get("raised") and float(entry[value]) > float(old[value]):
                found.append((entry["name"], float(old[value]), float(entry[value]), unit, entry["raised"]))
    return found


def noise(baseline, spread, pct, spreads):
    """How far a reading may sit from its baseline and still be the same speed."""
    return max(baseline * pct, spread * spreads)


def median(values):
    nums = sorted(float(v) for v in values if v is not None)
    if not nums or len(nums) != len(values):
        return None
    mid = len(nums) // 2
    return nums[mid] if len(nums) % 2 == 1 else (nums[mid - 1] + nums[mid]) / 2.0


def half_range(values):
    nums = [float(v) for v in values if v is not None]
    return (max(nums) - min(nums)) / 2.0 if len(nums) > 1 and len(nums) == len(values) else 0.0


def reading(trials):
    """One metric over its trials: (median, spread), or (None, 0.0) once any trial lacks it."""
    return median(trials), half_range(trials)


def peak_reading(trials):
    """True maximum over all trials for peak memory metrics, or (None, 0.0) once any trial lacks it."""
    nums = [float(v) for v in trials if v is not None]
    if not nums or len(nums) != len(trials):
        return None, 0.0
    return max(nums), half_range(nums)


def evaluate_measurements(baseline, measured_ops, measured_mem, export_drag=None, raising=None, drag_frames=None, map_click=None):
    """Compare measured release readings, each a (median, spread) over the trials, against baseline and noise.

    `raising` maps a metric's name to why its baseline may rise: such a metric, read above its allowance, is no
    regression, and the updated baseline holds its reading, its spread and the reason.

    Returns (regressions, tighten_candidates, rows, updated_baseline).
    """
    raising = raising or {}
    regressions = []
    tighten_candidates = []
    rows = []
    updated = {**baseline, "recording": dict(baseline["recording"]), "operation": [], "memory": []}
    plans = (
        ("operation", "baseline_ms", "spread_ms", "ms", 2, float(baseline["noise_pct"]), measured_ops),
        ("memory", "baseline_mib", "spread_mib", "MiB", 1, float(baseline["mem_noise_pct"]), measured_mem),
    )
    for table, value, spread_key, unit, places, pct, measured in plans:
        for entry in baseline[table]:
            name, label = entry["name"], entry["label"]
            base, spread = float(entry[value]), float(entry[spread_key])
            allowance = noise(base, spread, pct, float(baseline["noise_spreads"]))
            target = f"{float(entry['target_ms']):g} ms" if table == "operation" else "-"
            new_entry = dict(entry)
            updated[table].append(new_entry)
            val, seen_spread = measured.get(name) or (None, 0.0)
            show = lambda number: f"{number:.{places}f} {unit}"
            if val is None:
                regressions.append(f"{name}: missing or timed-out measurement")
                rows.append(("FAIL", label, "missing", show(base), show(round(base + allowance, places)), target, "MISSING"))
                continue
            val = round(float(val), places)
            limit, tight = round(base + allowance, places), round(base - allowance, places)
            if table == "operation":
                over = val - float(entry["target_ms"])
                versus = "ON TARGET" if over <= 0 else f"{val / float(entry['target_ms']):.1f}x target"
            else:
                versus = f"{val / base:.2f}x baseline"
            if val > limit and name in raising:
                status = "RAISE"
                new_entry[value] = val
                new_entry[spread_key] = round(float(seen_spread), places)
                new_entry["raised"] = raising[name]
            elif val > limit:
                status = "FAIL"
                regressions.append(f"{name}: {show(val)} > allowed {show(limit)} (baseline {show(base)} + noise {show(allowance)})")
            elif val < tight:
                status = "TIGHTEN"
                tighten_candidates.append(f"{name}: {show(val)} < {show(tight)} (baseline {show(base)} -> {show(val)})")
                new_entry[value] = val
                new_entry[spread_key] = min(spread, round(float(seen_spread), places))
                new_entry.pop("raised", None)
            else:
                status = "PASS"
            rows.append((status, label, show(val), show(base), show(limit), target, versus))

    if export_drag is not None:
        preview_hours = export_drag.get("preview_hours")
        shown_hours = export_drag.get("shown_hours")
        if shown_hours is None or preview_hours is None:
            regressions.append("export_preview_drag_shown_hours: missing drag progress measurement")
            rows.append(("FAIL", "Export preview drag updates", "missing", ">= 2 hrs", ">= 2 hrs", ">= 2 hrs", "MISSING"))
        elif preview_hours < 2:
            regressions.append(
                f"export_preview_drag_shown_hours: drag moved across only {preview_hours} preview hour(s) (expected >= 2)"
            )
            rows.append(("FAIL", "Export preview drag updates", f"{shown_hours}/{preview_hours} hrs", ">= 2 hrs", ">= 2 hrs", ">= 2 hrs", "NO DRAG"))
        elif shown_hours < 2:
            regressions.append(
                f"export_preview_drag_shown_hours: only {shown_hours} distinct hour shown during drag across {preview_hours} preview hours (expected >= 2; preview starved)"
            )
            rows.append(("FAIL", "Export preview drag updates", f"{shown_hours}/{preview_hours} hrs", ">= 2 hrs", ">= 2 hrs", ">= 2 hrs", "STARVED"))
        else:
            rows.append(("PASS", "Export preview drag updates", f"{shown_hours}/{preview_hours} hrs", ">= 2 hrs", ">= 2 hrs", ">= 2 hrs", "ON TARGET"))
        settle_ms = export_drag.get("settle_ms")
        if settle_ms is None:
            regressions.append("export_preview_drag_settle: the preview did not show the released hour after mouse-up in every trial")
            rows.append(("FAIL", "Export preview drag settles", "timeout", "settles", "settles", "settles", "TIMEOUT"))
        else:
            rows.append(("PASS", "Export preview drag settles", f"{settle_ms:.2f} ms", "settles", "settles", "settles", "ON TARGET"))

    if drag_frames is not None:
        checked = drag_frames if isinstance(drag_frames, dict) and "faults" in drag_frames else combine_drag_frames([drag_frames])
        faults = checked.get("faults") or []
        total = int(checked.get("checked_frames") or 0)
        if faults:
            for fault in faults:
                regressions.append(f"drag_exact_hour: {fault}")
            rows.append(("FAIL", "Drag exact hour per frame", f"{len(faults)} fault(s)", "exact", "exact", "exact", "WRONG HOUR"))
        elif total > 0:
            rows.append(("PASS", "Drag exact hour per frame", f"{total} frames", "exact", "exact", "exact", "ON TARGET"))
        else:
            regressions.append("drag_exact_hour: no drag frame evidence verified")
            rows.append(("FAIL", "Drag exact hour per frame", "0 frames", "exact", "exact", "exact", "MISSING"))

    if map_click is not None:
        if map_click.get("opened") is False or map_click.get("cold_opened") is False or map_click.get("warm_opened") is False:
            which = [name for name, key in (("cold", "cold_opened"), ("warm", "warm_opened")) if map_click.get(key) is False] or ["click"]
            regressions.append(f"map_click_window: map click ({', '.join(which)}) opened no window")
            rows.append(("FAIL", "Map click opens window", "withheld", "opens", "opens", "opens", "NO WINDOW"))
        elif map_click.get("opened") is True:
            rows.append(("PASS", "Map click opens window", "opened", "opens", "opens", "opens", "ON TARGET"))

    return regressions, tighten_candidates, rows, updated


def format_toml(data):
    def num(value):
        return f"{float(value):.2f}".rstrip("0").rstrip(".")

    def quote(text):
        return json.dumps(text, ensure_ascii=False)

    lines = [
        f"schema = {int(data['schema'])}",
        f"noise_pct = {float(data['noise_pct']):.2f}",
        f"noise_spreads = {float(data['noise_spreads']):.2f}",
        f"mem_noise_pct = {float(data['mem_noise_pct']):.2f}",
        *(f"{key} = {float(data[key]):.2f}" for key in HOST if key in data),
        "",
        "[recording]",
        *(f"{key} = {quote(data['recording'][key])}" for key in RECORDING),
    ]
    for entry in data["operation"]:
        lines += [
            "",
            "[[operation]]",
            f"name = {quote(entry['name'])}",
            f"label = {quote(entry['label'])}",
            f"baseline_ms = {float(entry['baseline_ms']):.2f}",
            f"spread_ms = {float(entry['spread_ms']):.2f}",
            f"target_ms = {num(entry['target_ms'])}",
            *([f"raised = {quote(entry['raised'])}"] if entry.get("raised") else []),
        ]
    for entry in data["memory"]:
        lines += [
            "",
            "[[memory]]",
            f"name = {quote(entry['name'])}",
            f"label = {quote(entry['label'])}",
            f"baseline_mib = {float(entry['baseline_mib']):.1f}",
            f"spread_mib = {float(entry['spread_mib']):.1f}",
            *([f"raised = {quote(entry['raised'])}"] if entry.get("raised") else []),
        ]
    return "\n".join(lines) + "\n"


def format_table(rows):
    headers = ("Status", "Operation", "Measured", "Baseline", "Allowed", "Target", "Standing")
    widths = [max(len(h), *(len(row[i]) for row in rows)) for i, h in enumerate(headers)]
    out = [
        "  ".join(h.ljust(w) for h, w in zip(headers, widths)),
        "  ".join("-" * w for w in widths),
    ]
    for row in rows:
        out.append("  ".join(cell.ljust(w) for cell, w in zip(row, widths)))
    return "\n".join(out)


def gate_pages(path=PAGES):
    """The ids of the gate's own three pages, in the order it visits them: the start page, page A and page B.

    The gate installs this file as its runs' pages, so what it measures does not move when the product's own pages do.
    """
    ids = [page["id"] for page in json.loads(Path(path).read_text(encoding="utf-8"))["document"]["pages"]]
    if len(ids) != 3 or len(set(ids)) != 3:
        raise Refused(f"{path}: the gate's pages are three pages (start, A, B), not {ids}")
    return tuple(ids)


def pages_digest(path=PAGES):
    """The SHA-256 of what the gate's pages file says, whatever line endings a checkout gave it."""
    import hashlib

    said = json.loads(Path(path).read_text(encoding="utf-8"))
    return hashlib.sha256(json.dumps(said, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")).hexdigest()


def check_pages(measure, pages):
    """Refuse a run whose timed pages were not the gate's own, fully built: the readings would be of another workload."""
    visits = (("dashboard_load_cold", pages[1]), ("dashboard_page_switch_cold", pages[2]), ("dashboard_page_switch_warm", pages[1]))
    for name, wanted in visits:
        step = (measure.get("steps") or {}).get(name) or {}
        if step.get("page") != wanted:
            raise RuntimeError(f"{name} pictured page {step.get('page')!r}, not the gate's {wanted!r}: {PAGES_REL} was not read as this build's pages")
        if (step.get("states") or {}).get("unavailable"):
            raise RuntimeError(f"{name}: {step['states']['unavailable']} widget(s) on {wanted} are not built in this build; update {PAGES_REL} and measure a new baseline with --init")


def build_timing_script(out_dir, recording, page_start, page_a, page_b):
    """Build the headless release script timing cold (uncached) and warm operations on dashboard and map.

    Its process starts with no recording and shows `page_start` before it loads one: with both game folders set the
    app starts on the map, where a recording given at launch would have a map made before any timer. Settings keeps
    the map behind it; a dashboard page with no map tile is the one place that makes none. Leaving the map parks
    its scene and coming back shows it again, so the script makes one map.
    """
    turn = {"frames": {"count": 1, "dt": 1.0 / 60.0}}
    return [
        {"scratch": str(out_dir)},
        {"app": {"Go": "Analytics"}},
        {"app": {"Pages": {"Show": page_start}}},
        turn,
        {"measure": {"name": "recording_first_open"}},
        {"app": {"Load": str(recording)}},
        "settle",
        turn,
        "settle",
        turn,
        "settle",
        {"lap": {"name": "recording_first_open"}},
        "release-caches",
        {"measure": {"name": "dashboard_load_cold"}},
        {"app": {"Pages": {"Show": page_a}}},
        {"until-pictured": {"name": "dashboard_load_cold", "seconds": 45.0}},
        "release-caches",
        {"measure": {"name": "dashboard_page_switch_cold"}},
        {"app": {"Pages": {"Show": page_b}}},
        {"until-pictured": {"name": "dashboard_page_switch_cold", "seconds": 45.0}},
        {"measure": {"name": "dashboard_page_switch_warm"}},
        {"app": {"Pages": {"Show": page_a}}},
        {"until-pictured": {"name": "dashboard_page_switch_warm", "seconds": 45.0}},
        {"seeks": {"name": "dashboard_seeks", "at": [0.15, 0.5, 0.85], "seconds": 30.0, "release_caches": True}},
        {"interactions": {"name": "dashboard_interactions", "seconds": 30.0}},
        "release-caches",
        {"drag": {"name": "dashboard_drag_cold", "sweeps": [6], "seconds": 20.0}},
        {"drag": {"name": "dashboard_drag_warm", "sweeps": [6], "seconds": 20.0}},
        "release-caches",
        {"play": {"name": "dashboard_play_cold", "speeds": [5], "from": 0.25, "seconds": 1.0}},
        {"play": {"name": "dashboard_play_warm", "speeds": [5], "from": 0.25, "seconds": 2.0}},
        {"storm": {"name": "dashboard_storm", "seed": STORM_SEED, "transitions": 300, "pages": [page_a, page_b], "mix": {"seek-near": 4, "seek-far": 3, "page": 3}, "seconds": 30.0}},
        "release-caches",
        {"measure": {"name": "map_load_cold"}},
        {"app": {"Go": "Map"}},
        {"until-pictured": {"name": "map_load_cold", "seconds": 60.0}},
        {"seeks": {"name": "map_seeks", "at": [0.15, 0.5, 0.85], "seconds": 30.0, "release_caches": True}},
        {"storm": {"name": "map_storm", "seed": STORM_SEED, "transitions": 200, "mix": {"seek-near": 1, "seek-far": 1}, "seconds": 30.0}},
        {"map-interactions": {"name": "map_interactions", "seconds": 30.0}},
        "release-caches",
        {"drag": {"name": "map_drag_cold", "sweeps": [6], "seconds": 20.0}},
        {"drag": {"name": "map_drag_warm", "sweeps": [6], "seconds": 20.0}},
        {"storm": {"name": "map_storm_used", "seed": STORM_SEED + 1, "transitions": 30, "mix": {"seek-near": 1, "seek-far": 1}, "seconds": 30.0}},
        {"measure": {"name": "analytics_return"}},
        {"app": {"Go": "Analytics"}},
        {"until-pictured": {"name": "analytics_return", "seconds": 45.0}},
        {"measure": {"name": "map_reopen"}},
        {"app": {"Go": "Map"}},
        {"until-pictured": {"name": "map_reopen", "seconds": 60.0}},
        {"app": {"ExportOf": "Map"}},
        {"frames": {"count": 10, "dt": 1.0 / 60.0}},
        {"export-scrub": {"name": "export_scrub", "at": [0.2, 0.5, 0.8], "drag_steps": 16, "seconds": 30.0, "release_caches": True}},
        {"app": {"Export": "Dismiss"}},
    ]


def build_repeat_script(out_dir):
    """The map opened by a second process over the first one's data folder: nothing in memory, every disk cache written.

    Given its recording at launch, the app makes this map in its first frame, after the timer has started."""
    return [
        {"scratch": str(out_dir)},
        {"measure": {"name": "map_load_repeat"}},
        {"app": {"Go": "Map"}},
        {"until-pictured": {"name": "map_load_repeat", "seconds": 60.0}},
    ]


def extract_timing_metrics(measure):
    """Extract all cold and warm dashboard + map operation timings from `measure.rs` JSON output."""
    steps = measure.get("steps") or {}

    def step_pictured(key):
        entry = steps.get(key) or {}
        return entry.get("picturedMs") if entry.get("done") else None

    def at(entry, *path):
        for key in path:
            entry = entry.get(key) if isinstance(entry, dict) else None
        return entry if isinstance(entry, (int, float)) and not isinstance(entry, bool) and math.isfinite(entry) else None

    def valid_percentiles(block):
        """Return False if a percentile summary has timeouts, negative/non-finite numbers, or non-monotonic percentiles (e.g. p50 > p95)."""
        if not isinstance(block, dict):
            return False
        to = block.get("timedOut")
        if isinstance(to, bool) or (isinstance(to, (int, float)) and to > 0):
            return False
        ordered = []
        for key in ("p50", "p95", "p99", "max"):
            if key in block and block[key] is not None:
                val = at(block, key)
                if val is None or val < 0:
                    return False
                if ordered and val < ordered[-1]:
                    return False
                ordered.append(val)
        return True

    def pct(entry, *path):
        """Read a percentile key after verifying its parent summary has no timeouts or inverted percentiles."""
        if not path:
            return None
        parent = entry
        for key in path[:-1]:
            parent = parent.get(key) if isinstance(parent, dict) else None
        if not valid_percentiles(parent):
            return None
        return at(parent, path[-1])

    def drag_p50(key):
        sweeps = (steps.get(key) or {}).get("sweeps") or []
        if not sweeps:
            return None
        return pct(sweeps[0] or {}, "presentMs", "p50")

    def drag_settle(*keys):
        """The slowest a drag's picture took to settle after release, over every sweep, or None once one never settled."""
        settles = [sweep.get("settledAfterMs") for key in keys for sweep in (steps.get(key) or {}).get("sweeps") or []]
        return max(settles) if settles and all(isinstance(found, (int, float)) and not isinstance(found, bool) and math.isfinite(found) for found in settles) else None

    def first_play(key):
        runs = (steps.get(key) or {}).get("runs") or []
        return runs[0] if runs else {}

    def storm(key):
        """A storm's readings, or nothing at all once any of its changes timed out: a slow change is never averaged away."""
        entry = steps.get(key) or {}
        if entry.get("timedOut") != 0:
            return lambda *path: None
        return lambda *path: pct(entry, *path) if path and path[-1] in ("p50", "p95", "p99", "max") else at(entry, *path)

    dash_seeks = steps.get("dashboard_seeks") or {}
    dash_inter = steps.get("dashboard_interactions") or {}
    dash_play_cold = first_play("dashboard_play_cold")
    dash_play_warm = first_play("dashboard_play_warm")
    map_seeks = steps.get("map_seeks") or {}
    map_inter = steps.get("map_interactions") or {}
    export = steps.get("export_scrub") or {}
    dash_storm, map_storm, map_used = storm("dashboard_storm"), storm("map_storm"), storm("map_storm_used")

    def per_change(found):
        per_second = found("perSecond")
        return round(1000.0 / per_second, 3) if per_second else None

    peak_bytes = 0
    for entry in steps.values():
        if isinstance(entry, dict):
            mem = entry.get("memory") or {}
            pws = mem.get("peakPrivateWorkingSetBytes") or mem.get("privateWorkingSetBytes") or 0
            peak_bytes = max(peak_bytes, int(pws))

    def first_open_ms():
        entry = steps.get("recording_first_open")
        if not isinstance(entry, dict):
            return None
        if entry.get("done") is False or (isinstance(entry.get("pending"), int) and not isinstance(entry.get("pending"), bool) and entry["pending"] > 0):
            return None
        if "picturedMs" in entry:
            return at(entry, "picturedMs") if entry.get("done") is True else None
        return at(entry, "ms")

    def map_click_ms(ms_key, opened_key):
        click = map_inter.get("click")
        if not isinstance(click, dict):
            return None
        if click.get("opened") is False or click.get(opened_key) is False:
            return None
        return at(click, ms_key)

    def drill_ms(ms_key):
        drill = dash_inter.get("drill")
        if not isinstance(drill, dict) or drill.get("drilled") is False:
            return None
        return at(drill, ms_key)

    ops = {
        "recording_first_open": first_open_ms(),
        "dashboard_load_cold": step_pictured("dashboard_load_cold"),
        "dashboard_page_switch_cold": step_pictured("dashboard_page_switch_cold"),
        "dashboard_page_switch_warm": step_pictured("dashboard_page_switch_warm"),
        "dashboard_seek_cold_p50": pct(dash_seeks, "cold", "p50"),
        "dashboard_seek_warm_p50": pct(dash_seeks, "warm", "p50"),
        "dashboard_play_start_cold": at(dash_play_cold, "startMs"),
        "dashboard_play_start_warm": at(dash_play_warm, "startMs"),
        "dashboard_play_frame_p50": pct(dash_play_warm, "frameMs", "p50"),
        "dashboard_play_frame_p95": pct(dash_play_warm, "frameMs", "p95"),
        "dashboard_scroll_cold_p50": pct(dash_inter, "scroll", "cold", "p50"),
        "dashboard_scroll_warm_p50": pct(dash_inter, "scroll", "warm", "p50"),
        "dashboard_zoom_cold_p50": pct(dash_inter, "zoom", "cold", "p50"),
        "dashboard_zoom_warm_p50": pct(dash_inter, "zoom", "warm", "p50"),
        "dashboard_pan_cold_p50": pct(dash_inter, "pan", "cold", "p50"),
        "dashboard_pan_warm_p50": pct(dash_inter, "pan", "warm", "p50"),
        "dashboard_drag_cold_p50": drag_p50("dashboard_drag_cold"),
        "dashboard_drag_warm_p50": drag_p50("dashboard_drag_warm"),
        "dashboard_drag_settle": drag_settle("dashboard_drag_cold", "dashboard_drag_warm"),
        "dashboard_hover_cold_p50": pct(dash_inter, "hover", "cold", "p50"),
        "dashboard_hover_warm_p50": pct(dash_inter, "hover", "warm", "p50"),
        "dashboard_expand_cold": at(dash_inter, "expand", "coldMs"),
        "dashboard_expand_warm": at(dash_inter, "expand", "warmMs"),
        "dashboard_drill_cold": drill_ms("coldMs"),
        "dashboard_drill_warm": drill_ms("warmMs"),
        "dashboard_storm_change": per_change(dash_storm),
        "dashboard_storm_seek_near_p50": dash_storm("changes", "seek-near", "wallMs", "p50"),
        "dashboard_storm_seek_near_p95": dash_storm("changes", "seek-near", "wallMs", "p95"),
        "dashboard_storm_seek_far_p50": dash_storm("changes", "seek-far", "wallMs", "p50"),
        "dashboard_storm_seek_far_p95": dash_storm("changes", "seek-far", "wallMs", "p95"),
        "dashboard_storm_page_p50": dash_storm("changes", "page", "wallMs", "p50"),
        "dashboard_storm_page_p95": dash_storm("changes", "page", "wallMs", "p95"),
        "map_load_cold": step_pictured("map_load_cold"),
        "map_seek_cold_p50": pct(map_seeks, "cold", "p50"),
        "map_seek_warm_p50": pct(map_seeks, "warm", "p50"),
        "map_zoom_cold_p50": pct(map_inter, "zoom", "cold", "p50"),
        "map_zoom_warm_p50": pct(map_inter, "zoom", "warm", "p50"),
        "map_pan_cold_p50": pct(map_inter, "pan", "cold", "p50"),
        "map_pan_warm_p50": pct(map_inter, "pan", "warm", "p50"),
        "map_drag_cold_p50": drag_p50("map_drag_cold"),
        "map_drag_warm_p50": drag_p50("map_drag_warm"),
        "map_drag_settle": drag_settle("map_drag_cold", "map_drag_warm"),
        "map_hover_cold_p50": pct(map_inter, "hover", "cold", "p50"),
        "map_hover_warm_p50": pct(map_inter, "hover", "warm", "p50"),
        "map_click_cold": map_click_ms("coldMs", "coldOpened"),
        "map_click_warm": map_click_ms("warmMs", "warmOpened"),
        "map_storm_change": per_change(map_storm),
        "map_storm_seek_near_p50": map_storm("changes", "seek-near", "wallMs", "p50"),
        "map_storm_seek_near_p95": map_storm("changes", "seek-near", "wallMs", "p95"),
        "map_storm_seek_far_p50": map_storm("changes", "seek-far", "wallMs", "p50"),
        "map_storm_seek_far_p95": map_storm("changes", "seek-far", "wallMs", "p95"),
        "map_storm_used_change": per_change(map_used),
        "map_storm_used_p95": map_used("wallMs", "p95"),
        "analytics_return": step_pictured("analytics_return"),
        "map_reopen": step_pictured("map_reopen"),
        "export_preview_scrub_cold_p50": pct(export, "jumpsSummary", "p50"),
        "export_preview_scrub_warm_p50": pct(export, "warmJumpsSummary", "p50"),
        "export_preview_drag_frame_p50": pct(export, "drag", "frameMs", "p50"),
    }
    if "map_load_repeat" in steps:
        ops["map_load_repeat"] = step_pictured("map_load_repeat")
    return ops, peak_bytes


def host_busy(measure):
    """The median share of the machine other processes were using across the timed steps, or None where it was not read."""
    shares = [(step.get("cpu") or {}).get("machineBusyOthers") for step in (measure.get("steps") or {}).values() if isinstance(step, dict)]
    return median([share for share in shares if share is not None] or [None])


def extract_map_click(measure):
    """Extract whether map_interactions clicks actually opened a window."""
    click = ((measure.get("steps") or {}).get("map_interactions") or {}).get("click")
    if not isinstance(click, dict):
        return None
    if not any(key in click for key in ("opened", "coldOpened", "warmOpened")):
        return None
    cold = click.get("coldOpened")
    warm = click.get("warmOpened")
    opened = click.get("opened")
    if opened is None and isinstance(cold, bool) and isinstance(warm, bool):
        opened = cold and warm
    return {"opened": opened, "cold_opened": cold, "warm_opened": warm}


def combine_map_clicks(clicks):
    present = [one for one in clicks if one is not None]
    if not present:
        return None
    def folded(key):
        vals = [one.get(key) for one in present if one.get(key) is not None]
        return False if False in vals else True if vals else None
    return {"opened": folded("opened"), "cold_opened": folded("cold_opened"), "warm_opened": folded("warm_opened")}


def extract_export_drag(measure):
    """Extract export preview drag progress counters from `measure.rs` JSON output."""
    steps = measure.get("steps") or {}
    export = steps.get("export_scrub") or {}
    drag = export.get("drag") if isinstance(export.get("drag"), dict) else None
    if drag is None:
        return {}
    preview = drag.get("distinctPreviewHoursDuringDrag")
    shown = drag.get("distinctShownHoursDuringDrag")
    settle = drag.get("settleAfterUpMs")
    settled = isinstance(settle, (int, float)) and not isinstance(settle, bool) and math.isfinite(settle)
    return {
        "steps": drag.get("steps"),
        "preview_hours": int(preview) if isinstance(preview, int) and not isinstance(preview, bool) else None,
        "shown_hours": int(shown) if isinstance(shown, int) and not isinstance(shown, bool) else None,
        "settle_ms": float(settle) if settled else None,
    }


DRAG_STEPS = ("dashboard_drag_cold", "dashboard_drag_warm", "map_drag_cold", "map_drag_warm")


def _int_value(value):
    return int(value) if isinstance(value, int) and not isinstance(value, bool) else None


def _drag_frame_faults(prefix, item):
    """Verify every frame and every reported layer in a continuous drag showed the asked hour."""
    if isinstance(item, dict) and "kind" in item:
        kind = item["kind"]
    else:
        kind, item = "frames", {"kind": "frames", "frames": item}

    if kind == "sweep":
        sweep = item.get("sweep") or {}
        frames_count = _int_value(sweep.get("frames"))
        widget_frames = _int_value(sweep.get("widgetFrames"))
        exact = _int_value(sweep.get("exact"))
        blank = _int_value(sweep.get("blank"))
        unknown = _int_value(sweep.get("lagFramesUnknown"))
        faults = []
        if frames_count is not None and frames_count <= 0:
            return [f"{prefix}: drag reported 0 frames"], 0
        missing = [
            name
            for name, val in (
                ("frames", frames_count),
                ("widgetFrames", widget_frames),
                ("exact", exact),
                ("blank", blank),
                ("lagFramesUnknown", unknown),
            )
            if val is None
        ]
        if missing:
            faults.append(f"{prefix}: missing exact-hour drag evidence ({', '.join(missing)})")
            return faults, 0
        # measure.rs counts exactly one widget in each map frame.
        if widget_frames < frames_count or item.get("map") and widget_frames != frames_count:
            return [f"{prefix}: {widget_frames} widget observations for {frames_count} frames"], 0
        lagging = [
            str(w.get("widget") or "?")
            for w in (sweep.get("widgets") or ())
            if isinstance(w, dict) and (float(w.get("exactShare", 1.0)) < 1.0 or int(w.get("maxLagFrames", 0)) > 0)
        ]
        if exact < 0 or exact > widget_frames:
            faults.append(f"{prefix}: invalid exact frame count ({exact} of {widget_frames})")
        elif exact < widget_frames:
            extra = f" (widgets: {', '.join(lagging)})" if lagging else ""
            faults.append(f"{prefix}: {widget_frames - exact} of {widget_frames} widget frames not at asked hour{extra}")
        elif lagging:
            faults.append(f"{prefix}: lagging widget(s) reported ({', '.join(lagging)})")
        if blank != 0:
            faults.append(f"{prefix}: {blank} blank drag frame(s)")
        if unknown != 0:
            faults.append(f"{prefix}: {unknown} drag frame(s) with unknown hour lag")
        return faults, frames_count

    if kind == "export_drag":
        drag = item.get("drag") or {}
        steps_count = _int_value(drag.get("steps"))
        final_target = _int_value(drag.get("finalTargetHour"))
        final_shown = _int_value(drag.get("finalShownHour"))
        faults = []
        if steps_count is None:
            faults.append(f"{prefix}: missing drag step count")
        elif steps_count <= 0:
            faults.append(f"{prefix}: drag reported 0 steps")
        if final_target is None or final_shown is None:
            faults.append(f"{prefix}: missing final drag hour evidence (target={final_target}, shown={final_shown})")
            return faults, 0
        if final_shown != final_target:
            faults.append(f"{prefix}: final target hour {final_target}, shown {final_shown}")
        return faults, steps_count if steps_count and steps_count > 0 else 0

    frames = item.get("frames")
    if frames is None:
        return [f"{prefix}: missing per-frame drag hours (cannot verify exact hour per frame)"], 0
    if not isinstance(frames, list) or not frames:
        return [f"{prefix}: drag reported 0 frames"], 0
    expected_layers = set()
    declared = item.get("expected_layers")
    if isinstance(declared, (list, tuple, set)):
        expected_layers.update(str(layer) for layer in declared if str(layer))
    for entry in frames:
        if isinstance(entry, dict) and isinstance(entry.get("layers"), dict):
            expected_layers.update(str(layer) for layer in entry["layers"])
    faults = []
    for pos, entry in enumerate(frames):
        if not isinstance(entry, dict):
            faults.append(f"{prefix} frame {pos}: malformed frame record")
            continue
        idx = _int_value(entry.get("frame"))
        if idx is None:
            idx = pos
        asked = _int_value(entry.get("asked") if "asked" in entry else entry.get("askedHour") if "askedHour" in entry else entry.get("requestedHour"))
        shown = _int_value(entry.get("shown") if "shown" in entry else entry.get("shownHour"))
        if asked is None:
            faults.append(f"{prefix} frame {idx}: missing asked hour")
            continue
        bad_layers = []
        layers = entry.get("layers") if isinstance(entry.get("layers"), dict) else {}
        for layer in sorted(expected_layers | set(layers)):
            if layer not in layers:
                bad_layers.append(f"{layer}=missing")
                continue
            val = layers[layer]
            if isinstance(val, dict):
                layer_hour = _int_value(val.get("hour") if "hour" in val else val.get("shown") if "shown" in val else val.get("shownHour"))
                is_missing = bool(val.get("missing")) or layer_hour is None
            else:
                layer_hour = _int_value(val)
                is_missing = val is None or layer_hour is None
            if is_missing or layer_hour != asked:
                bad_layers.append(f"{layer}={'missing' if is_missing else layer_hour}")
        raw_lacks = entry.get("missing") if "missing" in entry else entry.get("lacks")
        if isinstance(raw_lacks, str):
            tokens = [tok.strip() for tok in raw_lacks.split(",") if tok.strip() and tok.strip() != "-"]
        elif isinstance(raw_lacks, list):
            tokens = [str(tok).strip() for tok in raw_lacks if str(tok).strip() and str(tok).strip() != "-"]
        else:
            tokens = []
        for tok in tokens:
            if tok not in bad_layers:
                bad_layers.append(tok)
        if shown != asked or bad_layers:
            shown_txt = "missing" if shown is None else str(shown)
            layer_txt = f"layers: {', '.join(bad_layers)}" if bad_layers else "layer: unspecified"
            faults.append(f"{prefix} frame {idx}: asked hour {asked}, shown {shown_txt} ({layer_txt})")
    return faults, len(frames)


def extract_drag_frames(measure):
    """Extract per-frame or aggregate drag records from every drag sweep and export scrub drag in `measure`."""
    steps = measure.get("steps") or {}
    out = {}
    for step_name in DRAG_STEPS:
        if step_name not in steps:
            continue
        sweeps = (steps.get(step_name) or {}).get("sweeps") or []
        if not sweeps:
            out[step_name] = {"kind": "frames", "frames": []}
            continue
        for sweep_idx, sweep in enumerate(sweeps):
            label = f"{step_name} sweep {sweep_idx}"
            if not isinstance(sweep, dict):
                out[label] = {"kind": "frames", "frames": None}
            elif isinstance(sweep.get("frames"), list):
                out[label] = {"kind": "frames", "frames": sweep["frames"], "expected_layers": sweep.get("expectedLayers") or sweep.get("layers")}
            elif isinstance(sweep.get("frameLog"), list):
                out[label] = {"kind": "frames", "frames": sweep["frameLog"], "expected_layers": sweep.get("expectedLayers") or sweep.get("layers")}
            else:
                out[label] = {"kind": "sweep", "sweep": sweep, "map": step_name.startswith("map_")}
    export = steps.get("export_scrub")
    if isinstance(export, dict) and isinstance(export.get("drag"), dict):
        drag = export["drag"]
        if isinstance(drag.get("frames"), list):
            out["export_scrub.drag"] = {"kind": "frames", "frames": drag["frames"], "expected_layers": drag.get("expectedLayers") or drag.get("layers")}
        elif isinstance(drag.get("frameLog"), list):
            out["export_scrub.drag"] = {"kind": "frames", "frames": drag["frameLog"], "expected_layers": drag.get("expectedLayers") or drag.get("layers")}
        else:
            out["export_scrub.drag"] = {"kind": "export_drag", "drag": drag}
    return out


def combine_drag_frames(all_drags):
    """Check every drag frame across every trial: one wrong-hour frame or lagging layer in any trial fails."""
    faults = []
    total_frames = 0
    seen = set()
    multi = len(all_drags) > 1
    for trial_idx, drag_map in enumerate(all_drags):
        for name, frames in (drag_map or {}).items():
            seen.add(name)
            prefix = f"trial {trial_idx + 1} {name}" if multi else name
            step_faults, count = _drag_frame_faults(prefix, frames)
            faults.extend(step_faults)
            total_frames += count
    return {"faults": faults, "checked_frames": total_frames, "drags": len(seen)}


def combine_export_drags(drags):
    """Fold every trial's drag into the one the gate judges.

    The hours are the median trial's, as every other reading is. The settle is the slowest, or None once any trial
    lacks one: a preview that never shows the released hour is a hang, and no other trial excuses it.
    """

    def every(key, fold):
        values = [drag.get(key) for drag in drags]
        return fold(values) if values and all(value is not None for value in values) else None

    middle = lambda values: sorted(values)[(len(values) - 1) // 2]
    return {"preview_hours": every("preview_hours", middle), "shown_hours": every("shown_hours", middle), "settle_ms": every("settle_ms", max)}


def run_script(exe, size, run_dir, name, steps, maps, recording=None, game=None, user=None):
    """Run one headless release script over the data folder in `run_dir` and return its measure report.

    Its script, logs, end snapshot and report are written under its own `name`, a failed run's too. `maps` is how
    many maps the script makes: any other count means a map timer started after its map.
    """
    script_path = run_dir / f"{name}.json"
    script_path.write_text(json.dumps(steps, indent=2), encoding="utf-8")
    end_path = run_dir / f"{name}-end.json"
    cmd = [
        str(exe),
        "--headless",
        "--size",
        size,
        "--data",
        str(run_dir / "data"),
        "--script",
        str(script_path),
        "--snapshot",
        str(end_path),
    ]
    if recording:
        cmd += ["--recording", str(recording)]
    if game:
        cmd += ["--game", str(game)]
    if user:
        cmd += ["--user", str(user)]

    env = dict(os.environ)
    if sys.platform == "win32":
        env.setdefault("WGPU_BACKEND", "vulkan")

    completed = subprocess.run(cmd, cwd=run_dir, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=900)
    (run_dir / f"{name}-stdout.log").write_text(completed.stdout, encoding="utf-8")
    (run_dir / f"{name}-stderr.log").write_text(completed.stderr, encoding="utf-8")
    measure = None
    for line in reversed(completed.stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and '"measure"' in stripped:
            measure = json.loads(stripped)
            (run_dir / f"{name}-measure.json").write_text(json.dumps(measure, indent=2), encoding="utf-8")
            break
    if completed.returncode != 0:
        combined = (completed.stderr + "\n" + completed.stdout).lower()
        if any(marker in combined for marker in GPU_MISSING_MARKERS) and measure is None:
            raise NoGpu(f"no desktop GPU adapter available (exit {completed.returncode})")
        raise RuntimeError(f"battleplan exited {completed.returncode}: {(completed.stderr or completed.stdout)[-1000:]}")
    if measure is None:
        raise RuntimeError("battleplan produced no measure JSON on stdout")
    for step_name, step in (measure.get("steps") or {}).items():
        if isinstance(step, dict) and step.get("failed"):
            raise RuntimeError(f"{step_name}: {step['failed']}")
    opened = (json.loads(end_path.read_text(encoding="utf-8")).get("map") or {}).get("opened")
    if opened != maps:
        raise RuntimeError(f"the {name} script made {opened} map(s), not {maps}: a map timer did not start before its map")
    return measure


def run_timing_pass(exe, recording, pages, size, out_dir, game=None, user=None):
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    warmup_dir = out_dir / "warmup"
    if not (warmup_dir / "data").is_dir():
        warmup_steps = [{"scratch": str(warmup_dir)}, {"frames": {"count": 4, "dt": 1.0 / 60.0}}, "settle"]
        memory_bench._run_script(exe, warmup_dir, warmup_steps, size, game=game, user=user)

    run_dir = out_dir / "timing"
    if run_dir.exists():
        shutil.rmtree(run_dir)
    data_dir = run_dir / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    memory_bench._seed_startup_caches(warmup_dir / "data", data_dir)
    memory_bench._seed_pages(warmup_dir / "data", data_dir, PAGES)

    measure = run_script(exe, size, run_dir, "timing", build_timing_script(run_dir, recording, *pages), 1, game=game, user=user)
    check_pages(measure, pages)
    repeat = run_script(exe, size, run_dir, "repeat", build_repeat_script(run_dir), 1, recording=recording, game=game, user=user)
    measure.setdefault("steps", {}).update(repeat.get("steps") or {})
    return measure


def keep_trial(folder, trial, out_dir):
    """Copy what a trial's processes left (reports, logs, end snapshots, the memory summary) into `folder`, when one was given."""
    if not folder:
        return
    kept = Path(folder) / f"trial-{trial + 1}"
    kept.mkdir(parents=True, exist_ok=True)
    found = [path for pattern in ("*-measure.json", "*-stdout.log", "*-stderr.log", "*-end.json") for path in (out_dir / "timing").glob(pattern)]
    for path in found + [out_dir / "memory" / "summary.json"]:
        if path.is_file():
            shutil.copy2(path, kept / path.name)


def run_memory_pass(exe, recording, page, size, out_dir, game=None, user=None):
    mem_dir = Path(out_dir) / "memory"
    if mem_dir.exists():
        shutil.rmtree(mem_dir)
    memory_bench.run_bench(exe, recording, page, size, mem_dir, game=game, user=user, judged=False, pages=PAGES)
    summary = json.loads((mem_dir / "summary.json").read_text(encoding="utf-8"))
    scenarios = summary["scenarios"]
    peak_bytes = 0
    for entry in scenarios.values():
        peak_bytes = max(peak_bytes, int(entry.get("private_ws", 0)), int((entry.get("peaks") or {}).get("private_ws", 0)))
    measured_mem = {
        "library_private_ws_mib": scenarios["library"]["private_ws"] / MIB,
        "library_commit_mib": scenarios["library"]["commit"] / MIB,
        "analytics_idle_private_ws_mib": scenarios["analytics_idle"]["private_ws"] / MIB,
        "analytics_idle_commit_mib": scenarios["analytics_idle"]["commit"] / MIB,
        "analytics_play_private_ws_mib": scenarios["analytics_play"]["private_ws"] / MIB,
        "analytics_play_commit_mib": scenarios["analytics_play"]["commit"] / MIB,
        "map_open_private_ws_mib": scenarios["map_open"]["private_ws"] / MIB,
        "after_map_private_ws_mib": scenarios["after_map"]["private_ws"] / MIB,
    }
    return measured_mem, peak_bytes


def resolve_game_folders(game_arg, user_arg):
    game = game_arg or os.environ.get("BATTLEPLAN_GAME_DIR")
    user = user_arg or os.environ.get("BATTLEPLAN_USER_DIR")
    if game and user:
        return game, user
    spec = importlib.util.spec_from_file_location("check_game_content", ROOT / "tools" / "check-game-content.py")
    if spec is None or spec.loader is None:
        return game, user
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    if not game:
        class _Probe:
            pass
        probe = _Probe()
        probe.game = None
        probe.user_dir = user
        roots, _ = mod.locate(probe)
        if roots:
            game = str(roots[0][1])
    if not user:
        found = mod.user_directory()
        if found:
            user = str(found)
    return game, user


def resolve_environment(args):
    """Locate (exe, recording_path, scratch_dir, scratch_name) or return (None, reason) when unavailable."""
    if args.tree_only:
        return None, "--tree-only"
    if os.environ.get("GITHUB_ACTIONS"):
        return None, "hosted CI runner has no desktop GPU or scratch recording"
    exe = Path(args.exe or os.environ.get("BATTLEPLAN_RELEASE_EXE") or (ROOT / "build" / "release" / EXE_NAME))
    if not exe.is_file():
        return None, f"no release binary at {exe}; build with `python tools/blood.py build battleplan`"

    rec_arg = args.recording or os.environ.get("BATTLEPLAN_PERF_RECORDING")
    scratch_arg = args.scratch or os.environ.get(scratch_folder.SCRATCH_ENV)
    if not rec_arg:
        return None, "no scratch recording configured (pass --recording or set BATTLEPLAN_PERF_RECORDING)"

    direct = Path(rec_arg)
    if direct.is_file():
        work = scratch_folder.root(scratch_arg) if scratch_arg else None
        return (exe.resolve(), direct.resolve(), work, None), None

    if not scratch_arg:
        return None, f"recording {rec_arg!r} is not a file path and no --scratch or {scratch_folder.SCRATCH_ENV} is set"
    work = scratch_folder.root(scratch_arg)
    try:
        entry = scratch_recordings.get(work, rec_arg)
    except ValueError as error:
        return None, str(error)
    return (exe.resolve(), Path(entry["path"]).resolve(), work, rec_arg), None


def make_initial_baseline(measured_ops, measured_mem, size, recording_sha, pages_sha):
    ops = []
    for name, label, target_ms in TIMING_OPERATIONS:
        val, spread = measured_ops.get(name) or (None, 0.0)
        if val is None:
            raise Refused(f"cannot initialize baseline: operation {name} did not produce a reading")
        ops.append({"name": name, "label": label, "baseline_ms": round(float(val), 2), "spread_ms": round(float(spread), 2), "target_ms": target_ms})
    mems = []
    for name, label in MEMORY_METRICS:
        val, spread = measured_mem.get(name) or (None, 0.0)
        if val is None:
            raise Refused(f"cannot initialize baseline: memory metric {name} did not produce a reading")
        mems.append({"name": name, "label": label, "baseline_mib": round(float(val), 1), "spread_mib": round(float(spread), 1)})
    rec = {"size": size, "sha256": recording_sha, "pages_sha256": pages_sha}
    return {"schema": SCHEMA, "noise_pct": 0.10, "noise_spreads": 3.0, "mem_noise_pct": 0.05, "host_margin": 0.10, "recording": rec, "operation": ops, "memory": mems}


def busier_host(baseline, busy):
    """How much busier the host was than when the baseline was set, when that is past its margin; else None.

    A timing that fails on a busier host is no evidence of a regression, so it is reported and not judged. A timing
    that tightens there is evidence, and memory does not depend on the host's load: both are judged as ever.
    """
    known = [share for share in busy if share is not None]
    if not known or "host_busy" not in baseline:
        return None
    over = max(known) - float(baseline["host_busy"])
    return over if over > float(baseline.get("host_margin", 0.0)) else None


def host_line(busy):
    """What else the machine was doing, so a reading taken beside other work is never mistaken for the app's own speed."""
    known = [share for share in busy if share is not None]
    if not known:
        return "Other processes' share of the machine during the timed steps: not read here."
    return f"Other processes used {max(known):.0%} of the machine at most across the trials' timed steps (median per trial); a baseline is only as quiet as the host it was set on."


def sha256_of(path):
    import hashlib

    digest = hashlib.sha256()
    with open(path, "rb") as source:
        for block in iter(lambda: source.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def summarize_trials(all_ops, all_mem, all_drags, all_drag_frames, all_map_clicks):
    measured_ops = {name: reading([trial.get(name) for trial in all_ops]) for name, _, _ in TIMING_OPERATIONS}
    measured_mem = {name: (peak_reading if name.startswith("peak_") else reading)([trial.get(name) for trial in all_mem]) for name, _ in MEMORY_METRICS}
    measured_drag = combine_export_drags(all_drags)
    measured_drag_frames = combine_drag_frames(all_drag_frames)
    measured_map_click = combine_map_clicks(all_map_clicks)
    return measured_ops, measured_mem, measured_drag, measured_drag_frames, measured_map_click


def main(argv=None):
    parser = argparse.ArgumentParser(description="Timed desktop release performance gate (ADR 1444).")
    parser.add_argument("--against", metavar="REF", help="verify baseline did not loosen compared to REF")
    parser.add_argument("--allow-increase", action="store_true", help="accept a reviewed baseline increase against REF")
    parser.add_argument("--exe", help="path to release battleplan binary (default BATTLEPLAN_RELEASE_EXE or build/release/battleplan.exe)")
    parser.add_argument("--recording", help="scratch recording name or .battleplan path (default BATTLEPLAN_PERF_RECORDING)")
    parser.add_argument("--scratch", help="scratch directory (default BATTLEPLAN_DEV_SCRATCH)")
    parser.add_argument("--game", help="optional read-only game install directory")
    parser.add_argument("--user", help="optional read-only Paradox user directory")
    parser.add_argument("--baseline", default=str(BASELINE), help=f"baseline TOML file (default {BASELINE_REL})")
    parser.add_argument("--size", default="1920x1080", help="viewport size for --init (default 1920x1080)")
    parser.add_argument("--trials", type=int, default=TRIALS, help=f"trials whose median is judged and whose half-range is the spread (default {TRIALS})")
    parser.add_argument("--tighten", action="store_true", help="ratchet down any improved baselines in the baseline file")
    parser.add_argument("--raise", dest="raising", action="append", default=[], metavar="NAME=WHY", help="let this metric's baseline rise to what this run reads, recording why (repeatable; written with --tighten)")
    parser.add_argument("--init", action="store_true", help="initialize a new baseline file from a measured run")
    parser.add_argument("--tree-only", action="store_true", help="validate baseline and ratchet only; skip timed release run")
    parser.add_argument("--keep", metavar="DIR", help="copy every trial's measure.json and logs here")
    parser.add_argument("--json", metavar="FILE", help="optional JSON report output path")
    args = parser.parse_args(argv)
    if args.trials < 1 or (args.trials < 2 and (args.init or args.tighten)):
        print("FAIL a baseline is set from at least 2 trials: its spread is what later runs are judged against", file=sys.stderr)
        return 2

    raising = dict(pair.split("=", 1) for pair in args.raising if "=" in pair and pair.split("=", 1)[1].strip())
    if len(raising) != len(args.raising):
        print("FAIL --raise takes NAME=WHY, and the reason is what a reviewer reads", file=sys.stderr)
        return 2
    baseline_path = Path(args.baseline)
    baseline = None
    if not args.init:
        try:
            baseline = load_baseline(baseline_path)
        except Refused as error:
            print(f"FAIL {error}", file=sys.stderr)
            return 2
    if baseline is not None and args.against:
        base_data = baseline_at(args.against)
        if base_data is not None and not comparable(baseline, base_data):
            print(f"Desktop performance baseline was measured again on another recording, page pair or size than {args.against}: its numbers are not compared.")
        for name, old, new, unit, why in raises_against_base(baseline, base_data):
            print(f"Raised with a stated reason: {name} {old:g} -> {new:g} {unit}: {why}")
        ratchet_failures = check_ratchet_against_base(baseline, base_data)
        if ratchet_failures:
            print(f"Desktop performance baseline loosened compared to {args.against}:")
            for line in ratchet_failures:
                print(f"  {line}")
            if args.allow_increase:
                print("Accepted by --allow-increase.")
            else:
                print("Ratchet baselines down only, or pass --allow-increase after maintainer sign-off.")
                return 1

    resolved, skip_reason = resolve_environment(args)
    if resolved is None:
        if args.init:
            print(f"FAIL cannot initialize baseline: {skip_reason}", file=sys.stderr)
            return 2
        print(f"not run here: timed release gate ({skip_reason})")
        return 0

    exe, recording_path, scratch_dir, scratch_name = resolved
    game_dir, user_dir = resolve_game_folders(args.game, args.user)
    try:
        pages = gate_pages()
    except Refused as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 2
    pages_sha = pages_digest()
    size = args.size if args.init else baseline["recording"]["size"]
    sha = scratch_recordings.manifest(scratch_dir).get(scratch_name, {}).get("sha256", "") if (scratch_name and scratch_dir) else sha256_of(recording_path)
    if not args.init and baseline["recording"]["sha256"] != sha:
        print(f"not run here: timed release gate (the baseline was measured on recording {baseline['recording']['sha256'][:12]}, not {sha[:12]}; pass that recording, or measure a new baseline with --init)")
        return 0
    if not args.init and baseline["recording"]["pages_sha256"] != pages_sha:
        print(f"FAIL {PAGES_REL} changed since the baseline was measured: measure a new baseline with --init", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory(prefix="battleplan-perf-gate-", dir=scratch_dir) as tmp:
        out_dir = Path(tmp)
        work_recording = out_dir / recording_path.name
        shutil.copy2(recording_path, work_recording)
        all_ops, all_mem, all_drags, all_drag_frames, all_map_clicks, peaks, busy = [], [], [], [], [], [], []
        measure = None
        for trial in range(args.trials):
            shutil.rmtree(out_dir / "memory", ignore_errors=True)
            try:
                measure = run_timing_pass(exe, work_recording, pages, size, out_dir, game=game_dir, user=user_dir)
                ops_i, timing_peak = extract_timing_metrics(measure)
                mem_i, mem_peak = run_memory_pass(exe, work_recording, pages[1], size, out_dir, game=game_dir, user=user_dir)
            except NoGpu as why:
                if args.init:
                    print(f"FAIL cannot initialize baseline: {why}", file=sys.stderr)
                    return 2
                print(f"not run here: timed release gate ({why})")
                return 0
            except Exception as error:
                print(f"FAIL timed release pass: {error}", file=sys.stderr)
                return 1
            finally:
                keep_trial(args.keep, trial, out_dir)
            all_ops.append(ops_i)
            all_drags.append(extract_export_drag(measure))
            all_drag_frames.append(extract_drag_frames(measure))
            all_map_clicks.append(extract_map_click(measure))
            busy.append(host_busy(measure))
            mem_i["peak_private_ws_mib"] = max(timing_peak, mem_peak) / MIB
            all_mem.append(mem_i)
            peaks.append(max(timing_peak, mem_peak))

        measured_ops, measured_mem, measured_drag, measured_drag_frames, measured_map_click = summarize_trials(
            all_ops, all_mem, all_drags, all_drag_frames, all_map_clicks
        )

    if scratch_name and scratch_dir and not scratch_recordings.unchanged(scratch_dir, scratch_name):
        print(f"FAIL scratch recording {scratch_name} changed during the run", file=sys.stderr)
        return 1

    if args.init:
        try:
            baseline = make_initial_baseline(measured_ops, measured_mem, size, sha, pages_sha)
            if any(share is not None for share in busy):
                baseline["host_busy"] = round(max(share for share in busy if share is not None), 2)
        except Refused as error:
            print(f"FAIL {error}", file=sys.stderr)
            return 2
        regressions, _, rows, _ = evaluate_measurements(baseline, measured_ops, measured_mem, export_drag=measured_drag, drag_frames=measured_drag_frames, map_click=measured_map_click)
        print(format_table(rows))
        print(host_line(busy))
        if regressions:
            print(f"\nFAIL {baseline_path} was not written:")
            for line in regressions:
                print(f"  {line}")
            return 1
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(format_toml(baseline), encoding="utf-8", newline="\n")
        print(f"\nInitialized {baseline_path} from {args.trials} release trials.")
        return 0

    unknown = sorted(set(raising) - {entry["name"] for table in ("operation", "memory") for entry in baseline[table]})
    if unknown:
        print(f"FAIL --raise names no metric of the baseline: {', '.join(unknown)}", file=sys.stderr)
        return 2
    regressions, tighten_candidates, rows, updated = evaluate_measurements(baseline, measured_ops, measured_mem, export_drag=measured_drag, raising=raising, drag_frames=measured_drag_frames, map_click=measured_map_click)
    raised = [row[1] for row in rows if row[0] == "RAISE"]
    over = busier_host(baseline, busy)
    unjudged = []
    if over is not None:
        timed = {entry["name"] for entry in baseline["operation"]}
        unjudged = [line for line in regressions if line.split(":", 1)[0] in timed and "missing" not in line]
        regressions = [line for line in regressions if line not in unjudged]
        quiet = {entry["label"] for entry in baseline["operation"] if any(line.startswith(f"{entry['name']}:") for line in unjudged)}
        rows = [("NOT JUDGED", *row[1:]) if row[0] == "FAIL" and row[1] in quiet else row for row in rows]
    gpu = measure.get("gpu") or {}
    print(f"Desktop release performance gate | GPU={gpu.get('name', '?')} ({gpu.get('deviceType', '?')}/{gpu.get('backend', '?')}) | median of {args.trials} trials")
    print(format_table(rows))
    print(host_line(busy))

    if args.json:
        payload = {
            "gpu": gpu,
            "trials": args.trials,
            "operations": {name: {"median": found[0], "spread": found[1]} for name, found in measured_ops.items()},
            "memory": {name: {"median": found[0], "spread": found[1]} for name, found in measured_mem.items()},
            "exportDrag": measured_drag,
            "dragFrames": measured_drag_frames,
            "peakPrivateWsBytes": max(peaks),
            "regressions": regressions,
            "unjudged": unjudged,
            "tightenCandidates": tighten_candidates,
        }
        Path(args.json).write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")

    if unjudged:
        print(f"\nNOT JUDGED: the host was {over:.0%} busier than when the baseline was set, so these slower timings say nothing about the change. This computer is always shared, so never wait for it: time a build of main the same way with --exe, in turns with yours, and compare the two medians:")
        for line in unjudged:
            print(f"  {line}")

    if regressions:
        print("\nFAIL regressions detected:")
        for line in regressions:
            print(f"  {line}")
        return 1

    if tighten_candidates or raised:
        if args.tighten:
            baseline_path.write_text(format_toml(updated), encoding="utf-8", newline="\n")
            print(f"\nTightened {len(tighten_candidates)} baseline(s) in {baseline_path}:")
            for line in tighten_candidates:
                print(f"  {line}")
            for label in raised:
                print(f"  raised: {label}")
            return 0
        print("\nFAIL ratchet update required (operations are faster than baseline beyond their noise):")
        for line in tighten_candidates:
            print(f"  {line}")
        print("Run `python tools/check-desktop-perf.py --tighten` to lock in the lower baseline.")
        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())
