"""Timed desktop release performance gate with ratcheting baselines (Python 3.11+).

usage:
  python tools/check-desktop-perf.py [--against REF] [--allow-increase]
      [--exe PATH] [--recording NAME_OR_FILE] [--scratch DIR]
      [--game DIR] [--user DIR] [--baseline FILE]
      [--tighten] [--init] [--tree-only] [--json FILE]

Enforces ADR 1444 on every push:
1. Validates `perf/desktop-baseline.toml` and, with `--against REF`, verifies that no committed
   baseline increased compared to REF (ratchet-down only, unless `--allow-increase` is given).
2. When a desktop GPU, a release `battleplan` binary, and a scratch recording are available, runs a
   headless release pass timing:
   - page switches (first visit and return),
   - seeks (cold and warm),
   - playback start and playback frames,
   - hover, expand, and drill-down interactions,
   - export preview scrubbing (jumps and drag),
   - memory against ADR 1431 budgets and the < 1,000,000,000 B peak Private WS ceiling.
   Reports every operation alongside its committed baseline, noise allowance, and 50 ms target.
   Fails on any regression (> baseline + noise) or ADR 1431 memory breach.
   When an operation is clearly faster than its baseline (beyond the tighten margin), requires
   `--tighten` to lock in the lower baseline (ratchet down only; never loosens).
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
import re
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

SCHEMA = 1
BASELINE_REL = "perf/desktop-baseline.toml"
BASELINE = ROOT / BASELINE_REL
MIB = 1024 * 1024
EXE_NAME = "battleplan.exe" if os.name == "nt" else "battleplan"
GPU_MISSING_MARKERS = (
    "no suitable graphics adapter",
    "no adapter",
    "failed to find an appropriate adapter",
    "could not find a graphics adapter",
    "vulkan",
)

TIMING_OPERATIONS = (
    ("dashboard_load_cold", "Dashboard load (cold: Economy)", 50.0),
    ("dashboard_page_switch_cold", "Dashboard page switch (cold: Army)", 50.0),
    ("dashboard_page_switch_warm", "Dashboard page switch (warm: Economy)", 50.0),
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
    ("dashboard_hover_cold_p50", "Dashboard hover (cold p50)", 50.0),
    ("dashboard_hover_warm_p50", "Dashboard hover (warm p50)", 50.0),
    ("dashboard_expand_cold", "Dashboard expand (cold)", 50.0),
    ("dashboard_expand_warm", "Dashboard expand (warm)", 50.0),
    ("dashboard_drill_cold", "Dashboard drill-down (cold)", 50.0),
    ("dashboard_drill_warm", "Dashboard drill-down (warm)", 50.0),
    ("map_load_cold", "Map load (cold, exempt from 50 ms)", 500.0),
    ("map_seek_cold_p50", "Map seek (cold p50)", 50.0),
    ("map_seek_warm_p50", "Map seek (warm p50)", 50.0),
    ("map_zoom_cold_p50", "Map zoom (cold p50)", 50.0),
    ("map_zoom_warm_p50", "Map zoom (warm p50)", 50.0),
    ("map_pan_cold_p50", "Map pan (cold p50)", 50.0),
    ("map_pan_warm_p50", "Map pan (warm p50)", 50.0),
    ("map_drag_cold_p50", "Map timeline drag (cold p50)", 50.0),
    ("map_drag_warm_p50", "Map timeline drag (warm p50)", 50.0),
    ("map_hover_cold_p50", "Map hover (cold p50)", 50.0),
    ("map_hover_warm_p50", "Map hover (warm p50)", 50.0),
    ("map_click_cold", "Map click (cold)", 50.0),
    ("map_click_warm", "Map click (warm)", 50.0),
    ("export_preview_scrub_cold_p50", "Export preview scrub (cold p50)", 50.0),
    ("export_preview_scrub_warm_p50", "Export preview scrub (warm p50)", 50.0),
    ("export_preview_drag_frame_p50", "Export preview drag frame (p50)", 50.0),
)

MEMORY_METRICS = (
    ("library_private_ws_mib", "Memory: library Private WS", "library_private_ws_mib"),
    ("library_commit_mib", "Memory: library Commit", "library_commit_mib"),
    ("analytics_idle_private_ws_mib", "Memory: analytics idle Private WS", "analytics_idle_private_ws_mib"),
    ("analytics_idle_commit_mib", "Memory: analytics idle Commit", "analytics_idle_commit_mib"),
    ("analytics_play_private_ws_mib", "Memory: analytics play Private WS", "analytics_play_private_ws_mib"),
    ("analytics_play_commit_mib", "Memory: analytics play Commit", "analytics_play_commit_mib"),
    ("map_open_private_ws_mib", "Memory: map open Private WS", None),
    ("after_map_private_ws_mib", "Memory: after map Private WS", "after_map_private_ws_mib"),
    ("peak_private_ws_mib", "Memory: peak Private WS (< 1 GB)", None),
)


class Refused(Exception):
    """Invalid baseline file or invocation."""


def load_baseline(path=BASELINE):
    path = Path(path)
    if not path.is_file():
        raise Refused(f"baseline file missing: {path}")
    return parse_baseline(path.read_text(encoding="utf-8"), str(path))


def parse_baseline(text, origin=BASELINE_REL):
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise Refused(f"{origin}: invalid TOML: {error}") from None
    if data.get("schema") != SCHEMA:
        raise Refused(f"{origin}: schema {data.get('schema')!r} is not {SCHEMA}")
    for key in ("target_ms", "noise_pct", "noise_ms", "tighten_pct", "tighten_ms", "mem_noise_pct", "mem_noise_mib", "mem_tighten_pct", "mem_tighten_mib", "peak_private_ws_bytes"):
        value = data.get(key)
        if not isinstance(value, (int, float)) or isinstance(value, bool) or value < 0:
            raise Refused(f"{origin}: missing or invalid non-negative numeric key {key!r}")
    rec = data.get("recording")
    if not isinstance(rec, dict) or not all(isinstance(rec.get(k), str) and rec[k] for k in ("page_a", "page_b", "size")):
        raise Refused(f"{origin}: [recording] must declare page_a, page_b, and size")
    ops = data.get("operation")
    if not isinstance(ops, list) or not ops:
        raise Refused(f"{origin}: no [[operation]] entries")
    seen_ops = set()
    for entry in ops:
        name = entry.get("name")
        if not isinstance(name, str) or not name or name in seen_ops:
            raise Refused(f"{origin}: invalid or duplicate operation name {name!r}")
        seen_ops.add(name)
        for field in ("baseline_ms", "target_ms"):
            val = entry.get(field)
            if not isinstance(val, (int, float)) or isinstance(val, bool) or val <= 0:
                raise Refused(f"{origin}: operation {name}: invalid {field}={val!r}")
        if not isinstance(entry.get("label"), str) or not entry["label"]:
            raise Refused(f"{origin}: operation {name}: missing label")
    mems = data.get("memory")
    if not isinstance(mems, list) or not mems:
        raise Refused(f"{origin}: no [[memory]] entries")
    seen_mems = set()
    for entry in mems:
        name = entry.get("name")
        if not isinstance(name, str) or not name or name in seen_mems:
            raise Refused(f"{origin}: invalid or duplicate memory metric {name!r}")
        seen_mems.add(name)
        for field in ("baseline_mib", "ceiling_mib"):
            val = entry.get(field)
            if not isinstance(val, (int, float)) or isinstance(val, bool) or val <= 0:
                raise Refused(f"{origin}: memory {name}: invalid {field}={val!r}")
    return data


def baseline_at(revision, rel_path=BASELINE_REL):
    shown = subprocess.run(
        ["git", "show", f"{revision}:{rel_path}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    if shown.returncode != 0:
        return None
    return parse_baseline(shown.stdout, f"{revision}:{rel_path}")


def check_ratchet_against_base(current, base):
    """Fail if any committed baseline loosened, any metric was removed, or noise widened."""
    if base is None:
        return []
    failures = []
    for key in ("noise_pct", "noise_ms", "mem_noise_pct", "mem_noise_mib", "peak_private_ws_bytes", "target_ms"):
        cur_v, base_v = float(current[key]), float(base[key])
        if cur_v > base_v:
            failures.append(f"policy {key}: loosened from {base_v:g} to {cur_v:g}")
    cur_ops = {entry["name"]: entry for entry in current["operation"]}
    for base_entry in base["operation"]:
        name = base_entry["name"]
        if name not in cur_ops:
            failures.append(f"operation {name}: removed from baseline")
            continue
        cur_v, base_v = float(cur_ops[name]["baseline_ms"]), float(base_entry["baseline_ms"])
        if cur_v > base_v:
            failures.append(f"operation {name}: baseline_ms loosened {base_v:.2f} -> {cur_v:.2f} ms (+{cur_v - base_v:.2f} ms)")
    cur_mems = {entry["name"]: entry for entry in current["memory"]}
    for base_entry in base["memory"]:
        name = base_entry["name"]
        if name not in cur_mems:
            failures.append(f"memory {name}: removed from baseline")
            continue
        cur_v, base_v = float(cur_mems[name]["baseline_mib"]), float(base_entry["baseline_mib"])
        if cur_v > base_v:
            failures.append(f"memory {name}: baseline_mib loosened {base_v:.1f} -> {cur_v:.1f} MiB (+{cur_v - base_v:.1f} MiB)")
    return failures


def allowed_timing(baseline_ms, noise_pct, noise_ms):
    return round(baseline_ms + max(baseline_ms * noise_pct, noise_ms), 2)


def tighten_threshold(baseline_ms, tighten_pct, tighten_ms):
    return round(baseline_ms - max(baseline_ms * tighten_pct, tighten_ms), 2)


def evaluate_measurements(baseline, measured_ops, measured_mem, peak_private_ws_bytes, export_drag=None):
    """Compare measured release numbers against baseline + noise, tighten thresholds, and 50 ms / ADR 1431 targets.

    Returns (regressions, tighten_candidates, rows, updated_baseline).
    """
    noise_pct = float(baseline["noise_pct"])
    noise_ms = float(baseline["noise_ms"])
    tighten_pct = float(baseline["tighten_pct"])
    tighten_ms = float(baseline["tighten_ms"])
    mem_noise_pct = float(baseline["mem_noise_pct"])
    mem_noise_mib = float(baseline["mem_noise_mib"])
    mem_tighten_pct = float(baseline["mem_tighten_pct"])
    mem_tighten_mib = float(baseline["mem_tighten_mib"])
    peak_cap_bytes = int(baseline["peak_private_ws_bytes"])

    regressions = []
    tighten_candidates = []
    rows = []

    updated = {
        **baseline,
        "recording": dict(baseline["recording"]),
        "operation": [],
        "memory": [],
    }

    for entry in baseline["operation"]:
        name = entry["name"]
        label = entry["label"]
        base_ms = float(entry["baseline_ms"])
        target_ms = float(entry["target_ms"])
        limit_ms = allowed_timing(base_ms, noise_pct, noise_ms)
        tight_ms = tighten_threshold(base_ms, tighten_pct, tighten_ms)
        val = measured_ops.get(name)
        new_entry = dict(entry)
        if val is None:
            regressions.append(f"{name}: missing or timed-out measurement")
            rows.append(("FAIL", label, "timeout", f"{base_ms:.2f} ms", f"{limit_ms:.2f} ms", f"{target_ms:g} ms", "MISSING"))
            updated["operation"].append(new_entry)
            continue
        val = round(float(val), 2)
        vs_target = "ON TARGET" if val <= target_ms else f"+{val - target_ms:.1f} ms over {target_ms:g} ms"
        if val > limit_ms:
            status = "FAIL"
            regressions.append(f"{name}: {val:.2f} ms > allowed {limit_ms:.2f} ms (baseline {base_ms:.2f} ms + noise)")
        elif val < tight_ms:
            status = "TIGHTEN"
            tighten_candidates.append(f"{name}: {val:.2f} ms < {tight_ms:.2f} ms (baseline {base_ms:.2f} -> {val:.2f} ms)")
            new_entry["baseline_ms"] = val
        else:
            status = "PASS"
        rows.append((status, label, f"{val:.2f} ms", f"{base_ms:.2f} ms", f"{limit_ms:.2f} ms", f"{target_ms:g} ms", vs_target))
        updated["operation"].append(new_entry)

    peak_entry = next((e for e in baseline["memory"] if e["name"] == "peak_private_ws_mib"), None)
    peak_under_cap = peak_entry is None or float(peak_entry["baseline_mib"]) <= float(peak_entry["ceiling_mib"])
    if peak_under_cap and peak_private_ws_bytes is not None and peak_private_ws_bytes >= peak_cap_bytes:
        regressions.append(
            f"peak_private_ws_bytes: {peak_private_ws_bytes:,} B >= ADR 1431 cap {peak_cap_bytes:,} B"
        )

    for entry in baseline["memory"]:
        name = entry["name"]
        label = entry["label"]
        base_mib = float(entry["baseline_mib"])
        ceiling_mib = float(entry["ceiling_mib"])
        noisy_mib = base_mib + max(base_mib * mem_noise_pct, mem_noise_mib)
        limit_mib = round(min(ceiling_mib, noisy_mib) if base_mib <= ceiling_mib else noisy_mib, 1)
        tight_mib = round(base_mib - max(base_mib * mem_tighten_pct, mem_tighten_mib), 1)
        val = measured_mem.get(name)
        new_entry = dict(entry)
        if val is None:
            regressions.append(f"{name}: missing memory measurement")
            rows.append(("FAIL", label, "missing", f"{base_mib:.1f} MiB", f"{limit_mib:.1f} MiB", f"{ceiling_mib:g} MiB", "MISSING"))
            updated["memory"].append(new_entry)
            continue
        val = round(float(val), 1)
        vs_cap = "ON TARGET" if val <= ceiling_mib else f"+{val - ceiling_mib:.1f} MiB over ADR 1431"
        if base_mib <= ceiling_mib and val > ceiling_mib:
            status = "FAIL"
            regressions.append(f"{name}: {val:.1f} MiB > ADR 1431 ceiling {ceiling_mib:.1f} MiB")
        elif val > limit_mib:
            status = "FAIL"
            regressions.append(f"{name}: {val:.1f} MiB > allowed {limit_mib:.1f} MiB (baseline {base_mib:.1f} MiB + noise)")
        elif val < tight_mib:
            status = "TIGHTEN"
            tighten_candidates.append(f"{name}: {val:.1f} MiB < {tight_mib:.1f} MiB (baseline {base_mib:.1f} -> {val:.1f} MiB)")
            new_entry["baseline_mib"] = val
        else:
            status = "PASS"
        rows.append((status, label, f"{val:.1f} MiB", f"{base_mib:.1f} MiB", f"{limit_mib:.1f} MiB", f"{ceiling_mib:g} MiB", vs_cap))
        updated["memory"].append(new_entry)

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

    return regressions, tighten_candidates, rows, updated


def format_toml(data):
    def num(value):
        if isinstance(value, int) and not isinstance(value, bool):
            return str(value)
        return f"{float(value):.2f}".rstrip("0").rstrip(".") if "." in f"{float(value):.2f}" else str(value)

    def quote(text):
        return json.dumps(text, ensure_ascii=False)

    lines = [
        f"schema = {int(data['schema'])}",
        f"target_ms = {float(data['target_ms']):.2f}",
        f"noise_pct = {float(data['noise_pct']):.2f}",
        f"noise_ms = {float(data['noise_ms']):.2f}",
        f"tighten_pct = {float(data['tighten_pct']):.2f}",
        f"tighten_ms = {float(data['tighten_ms']):.2f}",
        f"mem_noise_pct = {float(data['mem_noise_pct']):.2f}",
        f"mem_noise_mib = {float(data['mem_noise_mib']):.1f}",
        f"mem_tighten_pct = {float(data['mem_tighten_pct']):.2f}",
        f"mem_tighten_mib = {float(data['mem_tighten_mib']):.1f}",
        f"peak_private_ws_bytes = {int(data['peak_private_ws_bytes'])}",
        "",
        "[recording]",
        f"page_a = {quote(data['recording']['page_a'])}",
        f"page_b = {quote(data['recording']['page_b'])}",
        f"size = {quote(data['recording']['size'])}",
    ]
    if data["recording"].get("sha256"):
        lines.append(f"sha256 = {quote(data['recording']['sha256'])}")
    for entry in data["operation"]:
        lines += [
            "",
            "[[operation]]",
            f"name = {quote(entry['name'])}",
            f"label = {quote(entry['label'])}",
            f"baseline_ms = {float(entry['baseline_ms']):.2f}",
            f"target_ms = {num(entry['target_ms'])}",
        ]
    for entry in data["memory"]:
        lines += [
            "",
            "[[memory]]",
            f"name = {quote(entry['name'])}",
            f"label = {quote(entry['label'])}",
            f"baseline_mib = {float(entry['baseline_mib']):.1f}",
            f"ceiling_mib = {float(entry['ceiling_mib']):.1f}",
        ]
    return "\n".join(lines) + "\n"


def format_table(rows):
    headers = ("Status", "Operation", "Measured", "Baseline", "Allowed", "Target", "Vs Target")
    widths = [max(len(h), *(len(row[i]) for row in rows)) for i, h in enumerate(headers)]
    out = [
        "  ".join(h.ljust(w) for h, w in zip(headers, widths)),
        "  ".join("-" * w for w in widths),
    ]
    for row in rows:
        out.append("  ".join(cell.ljust(w) for cell, w in zip(row, widths)))
    return "\n".join(out)


def build_timing_script(out_dir, page_a, page_b):
    """Build the headless release script timing cold (uncached) and warm operations on dashboard and map."""
    return [
        {"scratch": str(out_dir)},
        {"frames": {"count": 3, "dt": 1.0 / 60.0}},
        "settle",
        "release-caches",
        {"measure": {"name": "dashboard_load_cold"}},
        {"app": {"Go": "Analytics"}},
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
        "release-caches",
        {"measure": {"name": "map_load_cold"}},
        {"app": {"Go": "Map"}},
        {"until-pictured": {"name": "map_load_cold", "seconds": 60.0}},
        {"seeks": {"name": "map_seeks", "at": [0.15, 0.5, 0.85], "seconds": 30.0, "release_caches": True}},
        {"map-interactions": {"name": "map_interactions", "seconds": 30.0}},
        "release-caches",
        {"drag": {"name": "map_drag_cold", "sweeps": [6], "seconds": 20.0}},
        {"drag": {"name": "map_drag_warm", "sweeps": [6], "seconds": 20.0}},
        {"app": {"ExportOf": "Map"}},
        {"frames": {"count": 10, "dt": 1.0 / 60.0}},
        {"export-scrub": {"name": "export_scrub", "at": [0.2, 0.5, 0.8], "drag_steps": 16, "seconds": 30.0, "release_caches": True}},
        {"app": {"Export": "Dismiss"}},
    ]


def extract_timing_metrics(measure):
    """Extract all cold and warm dashboard + map operation timings from `measure.rs` JSON output."""
    steps = measure.get("steps") or {}

    def step_pictured(key):
        entry = steps.get(key) or {}
        return entry.get("picturedMs") if entry.get("done") else None

    def drag_p50(key):
        sweeps = (steps.get(key) or {}).get("sweeps") or []
        if not sweeps:
            return None
        return ((sweeps[0] or {}).get("presentMs") or {}).get("p50")

    def first_play(key):
        runs = (steps.get(key) or {}).get("runs") or []
        return runs[0] if runs else {}

    dash_seeks = steps.get("dashboard_seeks") or {}
    dash_inter = steps.get("dashboard_interactions") or {}
    dash_play_cold = first_play("dashboard_play_cold")
    dash_play_warm = first_play("dashboard_play_warm")
    map_seeks = steps.get("map_seeks") or {}
    map_inter = steps.get("map_interactions") or {}
    export = steps.get("export_scrub") or {}

    peak_bytes = 0
    for entry in steps.values():
        if isinstance(entry, dict):
            mem = entry.get("memory") or {}
            pws = mem.get("peakPrivateWorkingSetBytes") or mem.get("privateWorkingSetBytes") or 0
            peak_bytes = max(peak_bytes, int(pws))

    ops = {
        "dashboard_load_cold": step_pictured("dashboard_load_cold"),
        "dashboard_page_switch_cold": step_pictured("dashboard_page_switch_cold"),
        "dashboard_page_switch_warm": step_pictured("dashboard_page_switch_warm"),
        "dashboard_seek_cold_p50": (dash_seeks.get("cold") or {}).get("p50"),
        "dashboard_seek_warm_p50": (dash_seeks.get("warm") or {}).get("p50"),
        "dashboard_play_start_cold": dash_play_cold.get("startMs"),
        "dashboard_play_start_warm": dash_play_warm.get("startMs"),
        "dashboard_play_frame_p50": (dash_play_warm.get("frameMs") or {}).get("p50"),
        "dashboard_play_frame_p95": (dash_play_warm.get("frameMs") or {}).get("p95"),
        "dashboard_scroll_cold_p50": ((dash_inter.get("scroll") or {}).get("cold") or {}).get("p50"),
        "dashboard_scroll_warm_p50": ((dash_inter.get("scroll") or {}).get("warm") or {}).get("p50"),
        "dashboard_zoom_cold_p50": ((dash_inter.get("zoom") or {}).get("cold") or {}).get("p50"),
        "dashboard_zoom_warm_p50": ((dash_inter.get("zoom") or {}).get("warm") or {}).get("p50"),
        "dashboard_pan_cold_p50": ((dash_inter.get("pan") or {}).get("cold") or {}).get("p50"),
        "dashboard_pan_warm_p50": ((dash_inter.get("pan") or {}).get("warm") or {}).get("p50"),
        "dashboard_drag_cold_p50": drag_p50("dashboard_drag_cold"),
        "dashboard_drag_warm_p50": drag_p50("dashboard_drag_warm"),
        "dashboard_hover_cold_p50": ((dash_inter.get("hover") or {}).get("cold") or {}).get("p50"),
        "dashboard_hover_warm_p50": ((dash_inter.get("hover") or {}).get("warm") or {}).get("p50"),
        "dashboard_expand_cold": (dash_inter.get("expand") or {}).get("coldMs") if isinstance(dash_inter.get("expand"), dict) else None,
        "dashboard_expand_warm": (dash_inter.get("expand") or {}).get("warmMs") if isinstance(dash_inter.get("expand"), dict) else None,
        "dashboard_drill_cold": (dash_inter.get("drill") or {}).get("coldMs") if isinstance(dash_inter.get("drill"), dict) else None,
        "dashboard_drill_warm": (dash_inter.get("drill") or {}).get("warmMs") if isinstance(dash_inter.get("drill"), dict) else None,
        "map_load_cold": step_pictured("map_load_cold"),
        "map_seek_cold_p50": (map_seeks.get("cold") or {}).get("p50"),
        "map_seek_warm_p50": (map_seeks.get("warm") or {}).get("p50"),
        "map_zoom_cold_p50": ((map_inter.get("zoom") or {}).get("cold") or {}).get("p50"),
        "map_zoom_warm_p50": ((map_inter.get("zoom") or {}).get("warm") or {}).get("p50"),
        "map_pan_cold_p50": ((map_inter.get("pan") or {}).get("cold") or {}).get("p50"),
        "map_pan_warm_p50": ((map_inter.get("pan") or {}).get("warm") or {}).get("p50"),
        "map_drag_cold_p50": drag_p50("map_drag_cold"),
        "map_drag_warm_p50": drag_p50("map_drag_warm"),
        "map_hover_cold_p50": ((map_inter.get("hover") or {}).get("cold") or {}).get("p50"),
        "map_hover_warm_p50": ((map_inter.get("hover") or {}).get("warm") or {}).get("p50"),
        "map_click_cold": (map_inter.get("click") or {}).get("coldMs") if isinstance(map_inter.get("click"), dict) else None,
        "map_click_warm": (map_inter.get("click") or {}).get("warmMs") if isinstance(map_inter.get("click"), dict) else None,
        "export_preview_scrub_cold_p50": (export.get("jumpsSummary") or {}).get("p50"),
        "export_preview_scrub_warm_p50": (export.get("warmJumpsSummary") or {}).get("p50") if isinstance(export.get("warmJumpsSummary"), dict) else None,
        "export_preview_drag_frame_p50": ((export.get("drag") or {}).get("frameMs") or {}).get("p50") if isinstance(export.get("drag"), dict) else None,
    }
    return ops, peak_bytes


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


def combine_export_drags(drags):
    """Fold every trial's drag into the one the gate judges: its fewest hours and its slowest settle, or None once any trial lacks one."""

    def every(key, fold):
        values = [drag.get(key) for drag in drags]
        return fold(values) if values and all(value is not None for value in values) else None

    return {"preview_hours": every("preview_hours", min), "shown_hours": every("shown_hours", min), "settle_ms": every("settle_ms", max)}


def run_timing_pass(exe, recording, page_a, page_b, size, out_dir, game=None, user=None):
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    warmup_dir = out_dir / "warmup"
    if not (warmup_dir / "data").is_dir():
        warmup_steps = [{"scratch": str(warmup_dir)}, {"frames": {"count": 4, "dt": 1.0 / 60.0}}, "settle"]
        memory_bench._run_script(exe, warmup_dir, warmup_steps, size, recording=recording, game=game, user=user)

    run_dir = out_dir / "timing"
    if run_dir.exists():
        shutil.rmtree(run_dir)
    data_dir = run_dir / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    memory_bench._seed_startup_caches(warmup_dir / "data", data_dir)

    script_path = run_dir / "script.json"
    steps = build_timing_script(run_dir, page_a, page_b)
    script_path.write_text(json.dumps(steps, indent=2), encoding="utf-8")

    cmd = [
        str(exe),
        "--headless",
        "--size",
        size,
        "--data",
        str(data_dir),
        "--recording",
        str(recording),
        "--script",
        str(script_path),
        "--snapshot",
        str(run_dir / "end.json"),
    ]
    if game:
        cmd += ["--game", str(game)]
    if user:
        cmd += ["--user", str(user)]

    env = dict(os.environ)
    if sys.platform == "win32":
        env.setdefault("WGPU_BACKEND", "vulkan")

    completed = subprocess.run(cmd, cwd=run_dir, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=300)
    (run_dir / "stdout.log").write_text(completed.stdout, encoding="utf-8")
    (run_dir / "stderr.log").write_text(completed.stderr, encoding="utf-8")
    if completed.returncode != 0:
        combined = (completed.stderr + "\n" + completed.stdout).lower()
        if any(marker in combined for marker in GPU_MISSING_MARKERS) and "measure" not in combined:
            raise LookupError(f"no desktop GPU adapter available (exit {completed.returncode})")
        raise RuntimeError(f"battleplan exited {completed.returncode}: {(completed.stderr or completed.stdout)[-1000:]}")

    measure = None
    for line in reversed(completed.stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and '"measure"' in stripped:
            measure = json.loads(stripped)
            break
    if measure is None:
        raise RuntimeError("battleplan produced no measure JSON on stdout")
    (run_dir / "measure.json").write_text(json.dumps(measure, indent=2), encoding="utf-8")
    return measure


def run_memory_pass(exe, recording, page, size, out_dir, game=None, user=None):
    mem_dir = Path(out_dir) / "memory"
    memory_bench.run_bench(exe, recording, page, size, mem_dir, game=game, user=user)
    summary = json.loads((mem_dir / "summary.json").read_text(encoding="utf-8"))
    scenarios = summary["scenarios"]
    peak_bytes = 0
    for entry in scenarios.values():
        peak_bytes = max(peak_bytes, int(entry.get("private_ws", 0)), int((entry.get("peaks") or {}).get("private_ws", 0)))
    measured_mem = {
        "library_private_ws_mib": round(scenarios["library"]["private_ws"] / MIB, 1),
        "library_commit_mib": round(scenarios["library"]["commit"] / MIB, 1),
        "analytics_idle_private_ws_mib": round(scenarios["analytics_idle"]["private_ws"] / MIB, 1),
        "analytics_idle_commit_mib": round(scenarios["analytics_idle"]["commit"] / MIB, 1),
        "analytics_play_private_ws_mib": round(scenarios["analytics_play"]["private_ws"] / MIB, 1),
        "analytics_play_commit_mib": round(scenarios["analytics_play"]["commit"] / MIB, 1),
        "map_open_private_ws_mib": round(scenarios["map_open"]["private_ws"] / MIB, 1),
        "after_map_private_ws_mib": round(scenarios["after_map"]["private_ws"] / MIB, 1),
        "peak_private_ws_mib": round(peak_bytes / MIB, 1),
    }
    return measured_mem, peak_bytes, summary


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
    exe = Path(args.exe or os.environ.get("BATTLEPLAN_RELEASE_EXE") or (ROOT / "target" / "release" / EXE_NAME))
    if not exe.is_file():
        return None, f"no release binary at {exe}; build with `python tools/cargo.py build --release -p app-shell --bin battleplan`"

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


def make_initial_baseline(measured_ops, measured_mem, page_a, page_b, size, recording_sha=""):
    adr_mem = memory_bench.load_budget()
    ops = []
    for name, label, target_ms in TIMING_OPERATIONS:
        val = measured_ops.get(name)
        if val is None:
            raise Refused(f"cannot initialize baseline: operation {name} did not produce a reading")
        ops.append({"name": name, "label": label, "baseline_ms": round(float(val), 2), "target_ms": target_ms})
    mems = []
    for name, label, adr_key in MEMORY_METRICS:
        val = measured_mem.get(name)
        if val is None:
            raise Refused(f"cannot initialize baseline: memory metric {name} did not produce a reading")
        ceiling = float(adr_mem[adr_key]) if adr_key else round(1_000_000_000 / MIB, 1)
        mems.append({"name": name, "label": label, "baseline_mib": round(float(val), 1), "ceiling_mib": ceiling})
    rec = {"page_a": page_a, "page_b": page_b, "size": size}
    if recording_sha:
        rec["sha256"] = recording_sha
    return {
        "schema": SCHEMA,
        "target_ms": 50.0,
        "noise_pct": 0.25,
        "noise_ms": 8.0,
        "tighten_pct": 0.20,
        "tighten_ms": 5.0,
        "mem_noise_pct": 0.12,
        "mem_noise_mib": 20.0,
        "mem_tighten_pct": 0.12,
        "mem_tighten_mib": 15.0,
        "peak_private_ws_bytes": 1_000_000_000,
        "recording": rec,
        "operation": ops,
        "memory": mems,
    }


def _median(values):
    nums = sorted(float(v) for v in values if v is not None)
    if not nums:
        return None
    mid = len(nums) // 2
    if len(nums) % 2 == 1:
        return nums[mid]
    return round((nums[mid - 1] + nums[mid]) / 2.0, 2)


def main(argv=None):
    parser = argparse.ArgumentParser(description="Timed desktop release performance gate (ADR 1444).")
    parser.add_argument("--against", metavar="REF", help="verify baseline did not loosen compared to REF")
    parser.add_argument("--allow-increase", action="store_true", help="accept a reviewed baseline increase against REF")
    parser.add_argument("--exe", help="path to release battleplan binary (default BATTLEPLAN_RELEASE_EXE or target/release/battleplan.exe)")
    parser.add_argument("--recording", help="scratch recording name or .battleplan path (default BATTLEPLAN_PERF_RECORDING)")
    parser.add_argument("--scratch", help="scratch directory (default BATTLEPLAN_DEV_SCRATCH)")
    parser.add_argument("--game", help="optional read-only game install directory")
    parser.add_argument("--user", help="optional read-only Paradox user directory")
    parser.add_argument("--baseline", default=str(BASELINE), help=f"baseline TOML file (default {BASELINE_REL})")
    parser.add_argument("--page-a", default="economy", help="primary analytics page for --init (default economy)")
    parser.add_argument("--page-b", default="army", help="secondary analytics page for --init (default army)")
    parser.add_argument("--size", default="1920x1080", help="viewport size for --init (default 1920x1080)")
    parser.add_argument("--trials", type=int, default=0, help="timing trials to take median over (default 2 for --init, 1 otherwise)")
    parser.add_argument("--tighten", action="store_true", help="ratchet down any improved baselines in the baseline file")
    parser.add_argument("--init", action="store_true", help="initialize a new baseline file from a measured run")
    parser.add_argument("--tree-only", action="store_true", help="validate baseline and ratchet only; skip timed release run")
    parser.add_argument("--json", metavar="FILE", help="optional JSON report output path")
    args = parser.parse_args(argv)

    baseline_path = Path(args.baseline)
    baseline = None
    if not args.init:
        try:
            baseline = load_baseline(baseline_path)
        except Refused as error:
            print(f"FAIL {error}", file=sys.stderr)
            return 2
        if args.against:
            base_data = baseline_at(args.against)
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
    page_a = args.page_a if args.init else baseline["recording"]["page_a"]
    page_b = args.page_b if args.init else baseline["recording"]["page_b"]
    size = args.size if args.init else baseline["recording"]["size"]

    trials = args.trials if args.trials > 0 else (2 if args.init else 1)

    with tempfile.TemporaryDirectory(prefix="battleplan-perf-gate-", dir=scratch_dir) as tmp:
        out_dir = Path(tmp)
        work_recording = out_dir / recording_path.name
        shutil.copy2(recording_path, work_recording)
        all_ops = []
        all_drags = []
        timing_peak_bytes = 0
        measure = None
        for _ in range(trials):
            try:
                measure = run_timing_pass(exe, work_recording, page_a, page_b, size, out_dir, game=game_dir, user=user_dir)
            except LookupError as why:
                if args.init:
                    print(f"FAIL cannot initialize baseline: {why}", file=sys.stderr)
                    return 2
                print(f"not run here: timed release gate ({why})")
                return 0
            except Exception as error:
                print(f"FAIL timed release pass: {error}", file=sys.stderr)
                return 1
            ops_i, peak_i = extract_timing_metrics(measure)
            all_ops.append(ops_i)
            all_drags.append(extract_export_drag(measure))
            timing_peak_bytes = max(timing_peak_bytes, peak_i)

        measured_ops = {
            name: _median([trial.get(name) for trial in all_ops])
            for name, _, _ in TIMING_OPERATIONS
        }
        measured_drag = combine_export_drags(all_drags)
        measured_mem, mem_peak_bytes, _ = run_memory_pass(exe, work_recording, page_a, size, out_dir, game=game_dir, user=user_dir)
        peak_bytes = max(timing_peak_bytes, mem_peak_bytes)
        measured_mem["peak_private_ws_mib"] = round(peak_bytes / MIB, 1)

    if scratch_name and scratch_dir and not scratch_recordings.unchanged(scratch_dir, scratch_name):
        print(f"FAIL scratch recording {scratch_name} changed during the run", file=sys.stderr)
        return 1

    if args.init:
        sha = scratch_recordings.manifest(scratch_dir).get(scratch_name, {}).get("sha256", "") if (scratch_name and scratch_dir) else ""
        baseline = make_initial_baseline(measured_ops, measured_mem, page_a, page_b, size, recording_sha=sha)
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(format_toml(baseline), encoding="utf-8", newline="\n")
        print(f"Initialized {baseline_path} from release measurements:")
        _, _, rows, _ = evaluate_measurements(baseline, measured_ops, measured_mem, peak_bytes, export_drag=measured_drag)
        print(format_table(rows))
        return 0

    regressions, tighten_candidates, rows, updated = evaluate_measurements(baseline, measured_ops, measured_mem, peak_bytes, export_drag=measured_drag)
    gpu = measure.get("gpu") or {}
    print(f"Desktop release performance gate | GPU={gpu.get('name', '?')} ({gpu.get('deviceType', '?')}/{gpu.get('backend', '?')}) | target={baseline['target_ms']:g} ms")
    print(format_table(rows))

    if args.json:
        payload = {
            "gpu": gpu,
            "operations": measured_ops,
            "memory": measured_mem,
            "exportDrag": measured_drag,
            "peakPrivateWsBytes": peak_bytes,
            "regressions": regressions,
            "tightenCandidates": tighten_candidates,
        }
        Path(args.json).write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")

    if regressions:
        print("\nFAIL regressions detected:")
        for line in regressions:
            print(f"  {line}")
        return 1

    if tighten_candidates:
        if args.tighten:
            baseline_path.write_text(format_toml(updated), encoding="utf-8", newline="\n")
            print(f"\nTightened {len(tighten_candidates)} baseline(s) in {baseline_path}:")
            for line in tighten_candidates:
                print(f"  {line}")
            return 0
        print("\nFAIL ratchet update required (operations are faster than baseline beyond tighten margin):")
        for line in tighten_candidates:
            print(f"  {line}")
        print("Run `python tools/check-desktop-perf.py --tighten` to lock in the lower baseline.")
        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())
