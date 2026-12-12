"""Analyze and compare BattlePlan recorder benchmark runs (Python 3.11+).

usage:
  python tools/bench_analyze.py <run_dir_or_bench_result.json> [...]
  python tools/bench_analyze.py --compare <baseline_dir> <record_dir>
  python tools/bench_analyze.py --read-save-mods <save.hoi4>
"""
import argparse
import json
import re
import sys
from pathlib import Path

FINALIZE_RE = re.compile(
    r"finalize_s=(?P<finalize_s>[0-9.]+)\s+replay_bytes=(?P<replay_bytes>\d+)\s+hours_saved=(?P<hours_saved>\d+)"
)
GAPS_RE = re.compile(r"gaps=(?P<gaps>\d+)\s+damaged_segments=(?P<damaged>\d+)")
STOP_READY_PREFIX = "Stop to save-ready: "
MODS_BLOCK_RE = re.compile(r"(?:^|\n)\s*mods\s*=\s*\{(?P<body>[^}]*)\}", re.MULTILINE)
QUOTED_RE = re.compile(r'"([^"]+)"')


def ms(ns):
    return (ns or 0) / 1e6


def sec(ns):
    return (ns or 0) / 1e9


def get_path(data, *keys, default=0):
    cur = data
    for key in keys:
        if not isinstance(cur, dict):
            return default
        cur = cur.get(key)
    return default if cur is None else cur


def parse_recorder_stdout(path: Path):
    out = {}
    if not path.is_file():
        return out
    text = path.read_text(encoding="utf-8", errors="replace")
    for line in text.splitlines():
        match = FINALIZE_RE.search(line)
        if match:
            out["finalize_internal_s"] = float(match.group("finalize_s"))
            out["replay_bytes"] = int(match.group("replay_bytes"))
            out["hours_saved_at_end"] = int(match.group("hours_saved"))
        gaps = GAPS_RE.search(line)
        if gaps:
            out["gaps"] = int(gaps.group("gaps"))
            out["damaged_segments"] = int(gaps.group("damaged"))
        if line.startswith(STOP_READY_PREFIX):
            try:
                payload = json.loads(line[len(STOP_READY_PREFIX):])
                out["stop_to_save_ready_s"] = payload.get("stop_to_save_ready_s")
                out["detach_s"] = payload.get("detach_s")
                out["publication_s"] = payload.get("publication_s")
            except json.JSONDecodeError:
                pass
    return out


def read_save_mods(save_path: Path):
    """Extract mod names listed in a plain-text HOI4txt save header."""
    with save_path.open("rb") as handle:
        head = handle.read(64 * 1024)
    if head.startswith(b"HOI4bin"):
        return {"format": "binary", "mods": None}
    if not head.startswith(b"HOI4txt"):
        return {"format": "unknown", "mods": None}
    text = head.decode("utf-8", errors="replace")
    match = MODS_BLOCK_RE.search(text)
    if not match:
        return {"format": "text", "mods": []}
    return {"format": "text", "mods": QUOTED_RE.findall(match.group("body"))}


def load_run_metrics(run_dir: Path):
    bench_path = run_dir / "bench_result.json"
    if not bench_path.is_file():
        raise FileNotFoundError(f"Missing benchmark result: {bench_path}")
    bench = json.loads(bench_path.read_text(encoding="utf-8"))
    hours_advanced = bench.get("hours_advanced") or 0
    wall_sec = bench.get("wall_sec") or 0.0
    if hours_advanced <= 0 or wall_sec <= 0.0:
        raise ValueError(
            f"Incomplete benchmark result in {bench_path}: hours_advanced={hours_advanced}, wall_sec={wall_sec}"
        )
    start_path = run_dir / "status_start.json"
    end_path = run_dir / "status_end.json"
    stdout_info = parse_recorder_stdout(run_dir / "recorder_stdout.log")
    raw_mode = bench.get("mode")
    mode = raw_mode.strip().lower() if isinstance(raw_mode, str) else None
    metrics = {
        "tag": bench.get("tag", run_dir.name),
        "mode": mode,
        "scenario": bench.get("scenario"),
        "save": bench.get("save"),
        "hours_advanced": hours_advanced,
        "wall_sec": wall_sec,
        "hours_per_sec": bench.get("hours_per_sec") or (hours_advanced / wall_sec),
        "ms_per_hour_wall": bench.get("ms_per_hour_wall") or (wall_sec * 1000.0 / hours_advanced),
        "game_cpu_sec": bench.get("game_cpu_sec") or 0.0,
        "game_cores": bench.get("game_cores") or 0.0,
        "game_ms_per_hour": bench.get("game_ms_per_hour")
        or ((bench.get("game_cpu_sec") or 0.0) * 1000.0 / hours_advanced),
        "rec_cpu_sec": bench.get("rec_cpu_sec") or 0.0,
        "rec_cores": bench.get("rec_cores") or 0.0,
        "rec_ms_per_hour": bench.get("rec_ms_per_hour")
        or ((bench.get("rec_cpu_sec") or 0.0) * 1000.0 / hours_advanced),
        "sys_busy_cores": bench.get("sys_busy_cores") or 0.0,
        "other_sys_cores": bench.get("other_sys_cores") or 0.0,
        "finalize_sec": bench.get("finalize_sec"),
        "battleplan_mb": bench.get("battleplan_mb"),
        "has_status": start_path.is_file() and end_path.is_file(),
        "stdout": stdout_info,
    }
    if metrics["mode"] == "record":
        if not start_path.is_file():
            raise FileNotFoundError(f"Missing start status snapshot for recording run: {start_path}")
        if not end_path.is_file():
            raise FileNotFoundError(f"Missing end status snapshot for recording run: {end_path}")
    elif not end_path.is_file():
        metrics["game_non_collector_ms_per_hour"] = metrics["game_ms_per_hour"]
        return metrics
    elif not start_path.is_file():
        raise FileNotFoundError(f"Missing start status snapshot beside {end_path}: {start_path}")

    end = json.loads(end_path.read_text(encoding="utf-8"))
    start = json.loads(start_path.read_text(encoding="utf-8"))
    hours_start = start.get("hours")
    hours_total = end.get("hours")
    if (
        not isinstance(hours_start, int)
        or isinstance(hours_start, bool)
        or hours_start < 0
        or not isinstance(hours_total, int)
        or isinstance(hours_total, bool)
        or hours_total < 0
    ):
        raise ValueError(
            f"Missing or invalid non-negative integer hours in {start_path} ({hours_start!r}) or {end_path} ({hours_total!r})"
        )
    hours_delta = hours_total - hours_start
    if hours_delta <= 0:
        raise ValueError(
            f"Status hours did not advance between {start_path} ({hours_start}) and {end_path} ({hours_total})"
        )
    wall_s = metrics["wall_sec"]

    def map_threads(status):
        out = {}
        for thread in get_path(status, "collector_thread_cpu", "threads", default=[]):
            key = (thread.get("role", "?"), thread.get("index"))
            out[key] = (
                thread.get("cycle_ns") or 0,
                thread.get("user_ns") or 0,
                thread.get("kernel_ns") or 0,
            )
        return out

    te = map_threads(end)
    ts = map_threads(start)
    by_role = {}
    for (role, _idx), (ec, eu, ek) in te.items():
        sc, su, sk = ts.get((role, _idx), (0, 0, 0))
        bucket = by_role.setdefault(
            role, {"count": 0, "cycle_ns": 0, "user_ns": 0, "kernel_ns": 0}
        )
        bucket["count"] += 1
        bucket["cycle_ns"] += max(0, ec - sc)
        bucket["user_ns"] += max(0, eu - su)
        bucket["kernel_ns"] += max(0, ek - sk)

    col_cycle_ns = sum(b["cycle_ns"] for b in by_role.values())
    col_uk_ns = sum(b["user_ns"] + b["kernel_ns"] for b in by_role.values())
    game_only_cpu_s = max(0.0, metrics["game_cpu_sec"] - sec(col_uk_ns))

    cap_e = end.get("capture") or {}
    cap_s = start.get("capture") or {}
    d_beside = (cap_e.get("beside", 0) or 0) - (cap_s.get("beside", 0) or 0)
    d_held = (cap_e.get("held", 0) or 0) - (cap_s.get("held", 0) or 0)
    d_beside_ns = (cap_e.get("beside_ns", 0) or 0) - (cap_s.get("beside_ns", 0) or 0)
    d_wait_ns = (cap_e.get("writer_wait_ns", 0) or 0) - (cap_s.get("writer_wait_ns", 0) or 0)

    metrics.update(
        {
            "hours_total": hours_total,
            "hours_delta": hours_delta,
            "dropped_delta": (end.get("dropped_frames", 0) or 0) - (start.get("dropped_frames", 0) or 0),
            "callback_work": end.get("callback_work") or {},
            "placement": cap_e.get("placement"),
            "beside_delta": d_beside,
            "held_delta": d_held,
            "beside_avg_ms": ms(d_beside_ns) / max(1, d_beside),
            "writer_wait_sec": sec(d_wait_ns),
            "writer_wait_ms_per_hour": ms(d_wait_ns) / hours_delta,
            "writer_wait_wall_pct": 100.0 * sec(d_wait_ns) / wall_s,
            "collector_uk_sec": sec(col_uk_ns),
            "collector_cycle_sec": sec(col_cycle_ns),
            "collector_ms_cyc_per_hour": ms(col_cycle_ns) / hours_delta,
            "collector_cores": sec(col_uk_ns) / wall_s,
            "game_non_collector_cpu_sec": game_only_cpu_s,
            "game_non_collector_ms_per_hour": game_only_cpu_s * 1000.0 / hours_advanced,
            "by_role": by_role,
            "end": end,
            "start": start,
        }
    )
    return metrics


def summarize_dir(run_dir: Path):
    m = load_run_metrics(run_dir)
    if not m["has_status"]:
        print(
            f"\n================ BASELINE SUMMARY ({m['tag']}) ================\n"
            f"Hours: clock={m['hours_advanced']} h/s={m['hours_per_sec']} wall={m['ms_per_hour_wall']}ms/h\n"
            f"CPU: game={m['game_cpu_sec']:.2f}s ({m['game_cores']:.2f}c, {m['game_ms_per_hour']:.1f}ms/h) | "
            f"sys_busy={m['sys_busy_cores']:.2f}c | other_sys={m['other_sys_cores']:.2f}c"
        )
        return

    hours_delta = m["hours_delta"]
    wall_s = m["wall_sec"] or 40.0
    end = m["end"]
    start = m["start"]
    out = m["stdout"]

    print(f"\n================ WINDOW DELTA BREAKDOWN ({m['tag']}) ================")
    extra_fin = ""
    if "finalize_internal_s" in out:
        extra_fin = f" (internal={out['finalize_internal_s']:.3f}s, saved_at_end={out.get('hours_saved_at_end')}h, gaps={out.get('gaps')})"
    print(
        f"Hours: window={hours_delta} (clock={m['hours_advanced']}, h/s={m['hours_per_sec']}, "
        f"dropped_delta={m['dropped_delta']}, total_hours={m['hours_total']}, "
        f"finalize={m['finalize_sec']}s{extra_fin}, bp_mb={m['battleplan_mb']})"
    )

    cb = m["callback_work"]
    print(
        f"Callback work (cum): calls={cb.get('calls')} mean={ms(cb.get('mean_ns')):.2f}ms "
        f"p50={ms(cb.get('p50_ns')):.2f}ms p95={ms(cb.get('p95_ns')):.2f}ms "
        f"p99={ms(cb.get('p99_ns')):.2f}ms max={ms(cb.get('max_ns')):.2f}ms"
    )
    print(
        f"Capture: placement={m['placement']} beside={m['beside_delta']} held={m['held_delta']} "
        f"beside_avg={m['beside_avg_ms']:.3f}ms/h "
        f"writer_wait={m['writer_wait_sec']:.3f}s ({m['writer_wait_ms_per_hour']:.3f}ms/h, "
        f"{m['writer_wait_wall_pct']:.1f}% of wall)"
    )

    ntw_e = end.get("native_tick_work") or {}
    ntw_s = start.get("native_tick_work") or {}
    d_ntw_calls = (ntw_e.get("calls", 0) or 0) - (ntw_s.get("calls", 0) or 0)
    d_ntw_ns = (ntw_e.get("elapsed_ns", 0) or 0) - (ntw_s.get("elapsed_ns", 0) or 0)
    if d_ntw_calls > 0:
        print(
            f"Native tick: calls={d_ntw_calls} total={sec(d_ntw_ns):.3f}s "
            f"avg={ms(d_ntw_ns)/d_ntw_calls:.3f}ms/h ({100.0*sec(d_ntw_ns)/wall_s:.1f}% of wall)"
        )

    print(
        f"CPU summary (window): hoi4_total={m['game_cpu_sec']:.2f}s ({m['game_cpu_sec']/wall_s:.2f}c, {m['game_ms_per_hour']:.1f}ms/h) | "
        f"collector_threads={m['collector_uk_sec']:.2f}s uk / {m['collector_cycle_sec']:.2f}s cyc "
        f"({m['collector_ms_cyc_per_hour']:.2f} ms_cyc/h, {m['collector_cores']:.2f}c) | "
        f"game_non_collector={m['game_non_collector_cpu_sec']:.2f}s ({m['game_non_collector_ms_per_hour']:.1f}ms/h) | "
        f"battleplan-cli.exe={m['rec_cpu_sec']:.2f}s ({m['rec_cpu_sec']/wall_s:.2f}c, {m['rec_ms_per_hour']:.1f}ms/h) | "
        f"other_sys={m['other_sys_cores']:.2f}c"
    )

    print("--- Collector threads by role (window delta) ---")
    for role, bucket in sorted(m["by_role"].items(), key=lambda kv: kv[1]["cycle_ns"], reverse=True):
        if bucket["cycle_ns"] > 0 or bucket["user_ns"] + bucket["kernel_ns"] > 0:
            print(
                f"  {role:18s} (x{bucket['count']:2d}): cyc={sec(bucket['cycle_ns']):6.3f}s "
                f"({ms(bucket['cycle_ns'])/hours_delta:6.2f} ms/h)  "
                f"uk={sec(bucket['user_ns']+bucket['kernel_ns']):6.3f}s"
            )

    fe = get_path(end, "hook_timing", "families", default={})
    fs = get_path(start, "hook_timing", "families", default={})
    rows = []
    tot_detour_ns = 0
    tot_calls = 0
    tot_waits = 0
    for name, ie in fe.items():
        if not isinstance(ie, dict):
            continue
        is_ = fs.get(name, {}) if isinstance(fs.get(name), dict) else {}
        calls = max(0, (ie.get("calls", 0) or 0) - (is_.get("calls", 0) or 0))
        detour = max(
            0,
            (ie.get("estimated_detour_ns") or ie.get("detour_ns") or 0)
            - (is_.get("estimated_detour_ns") or is_.get("detour_ns") or 0),
        )
        waits = max(0, (ie.get("capture_waits", 0) or 0) - (is_.get("capture_waits", 0) or 0))
        if name not in ("hourly", "command_batch"):
            tot_detour_ns += detour
            tot_calls += calls
        tot_waits += waits
        if calls or detour or waits:
            rows.append((detour, calls, waits, name))

    print(
        f"--- Hook timing (excl hourly/cmd_batch): calls={tot_calls} ({tot_calls/hours_delta:.0f}/h) "
        f"detour={sec(tot_detour_ns):.3f}s ({ms(tot_detour_ns)/hours_delta:.3f}ms/h) waits_all={tot_waits} ---"
    )
    for detour, calls, waits, name in sorted(rows, reverse=True)[:12]:
        print(
            f"  {name:30s}: calls={calls:9d} ({calls/hours_delta:8.1f}/h)  "
            f"detour={ms(detour)/hours_delta:6.3f}ms/h  waits={waits}"
        )

    hs_e = get_path(end, "hour_stages", "totals", default=[])
    hs_s = get_path(start, "hour_stages", "totals", default=[])
    s_map = {str(x.get("stage")): x for x in hs_s} if isinstance(hs_s, list) else (hs_s or {})
    items = [(str(x.get("stage")), x) for x in hs_e] if isinstance(hs_e, list) else list((hs_e or {}).items())
    srows = []
    for k, ve in items:
        vs = s_map.get(k, {})
        dns = max(0, (ve.get("wall_ns", 0) or 0) - (vs.get("wall_ns", 0) or 0))
        dc = max(0, (ve.get("calls", 0) or 0) - (vs.get("calls", 0) or 0))
        if dns > 0:
            srows.append((dns, dc, k))
    print("--- Top 15 acquisition hour_stages (window delta, ms/h across workers) ---")
    for dns, dc, k in sorted(srows, reverse=True)[:15]:
        print(f"  {k:34s}: calls={dc:6d}  {ms(dns)/hours_delta:7.3f} ms/h  (total {sec(dns):.3f}s)")

    sl = get_path(end, "hour_stages", "slowest", default={})
    if sl:
        sl_hour = sl.get("hour")
        sl_slot = f" slot={sl_hour % 24}" if isinstance(sl_hour, int) else ""
        sl_stages = sl.get("stages") or []
        top_sl = ""
        if isinstance(sl_stages, list) and sl_stages:
            top_pairs = sorted(
                ((x.get("wall_ns") or 0, str(x.get("stage"))) for x in sl_stages if isinstance(x, dict)),
                reverse=True,
            )[:6]
            top_sl = " top=" + ", ".join(f"{name}:{ms(ns):.2f}ms" for ns, name in top_pairs if ns > 0)
        print(f"Slowest non-forced hour: hour={sl_hour}{sl_slot} held={ms(sl.get('held_ns')):.2f}ms{top_sl}")

    ct_e = end.get("callback_tail") or {}
    ct_s = start.get("callback_tail") or {}
    hist_e = ct_e.get("histogram") or []
    hist_s = ct_s.get("histogram") or []
    labels = ["0-2", "2-4", "4-8", "8-16", "16-32", "32-50", "50-64", "64-100", "100-128", "128-256", "256-1k", "1k+"]
    if len(hist_e) == len(labels):
        deltas = [
            max(0, (hist_e[i] or 0) - (hist_s[i] if i < len(hist_s) and hist_s[i] else 0))
            for i in range(len(labels))
        ]
        parts = [f"{labels[i]}ms:{deltas[i]}" for i in range(len(labels)) if deltas[i] > 0]
        if parts:
            print("Callback histogram (window): " + "  ".join(parts))
    slots_e = ct_e.get("by_slot") or []
    slots_s = ct_s.get("by_slot") or []
    if isinstance(slots_e, list) and len(slots_e) == 24:
        s_rows = []
        for i in range(24):
            se = slots_e[i] or {}
            ss = slots_s[i] if i < len(slots_s) and isinstance(slots_s[i], dict) else {}
            cnt = max(0, (se.get("count") or 0) - (ss.get("count") or 0))
            sum_ns = max(0, (se.get("sum_ns") or 0) - (ss.get("sum_ns") or 0))
            o8 = max(0, (se.get("over_8ms") or 0) - (ss.get("over_8ms") or 0))
            o16 = max(0, (se.get("over_16ms") or 0) - (ss.get("over_16ms") or 0))
            mx = se.get("max_ns") or 0
            if cnt > 0:
                s_rows.append((sum_ns / cnt, o16, o8, mx, cnt, i))
        if s_rows:
            print("--- Callback by hour-of-day slot (top 10 slowest mean in window) ---")
            for mean_ns, o16, o8, mx, cnt, sl_i in sorted(s_rows, reverse=True)[:10]:
                print(
                    f"  H%24={sl_i:02d}: mean={ms(mean_ns):5.2f}ms  >=8ms:{o8:3d}/{cnt:<3d}  "
                    f">=16ms:{o16:3d}/{cnt:<3d}  cum_max={ms(mx):5.1f}ms"
                )
    over = ct_e.get("over_budget") or []
    total = ct_e.get("over_budget_total", len(over))
    if total:
        print(f"--- Callback over-budget hours ({total} total, top 10 slowest) ---")
        for item in sorted(over, key=lambda x: x.get("held_ns") or 0, reverse=True)[:10]:
            hr = item.get("hour")
            slot = f"H%24={hr % 24:02d}" if isinstance(hr, int) else "H%24=?"
            sj = item.get("slowest_join") or {}
            sj_s = f"{sj.get('role')}:{ms(sj.get('wait_ns')):.1f}ms" if sj else "-"
            sr = item.get("slowest_ready") or {}
            sr_s = f"{sr.get('step')}:{ms(sr.get('wait_ns')):.1f}ms" if sr else "-"
            reasons = ",".join(item.get("full_reasons") or []) or ("forced" if item.get("force_full") else "steady")
            tabs = ", ".join(
                f"{t.get('table')}:{ms(t.get('ns')):.1f}ms" for t in (item.get("top_tables") or [])[:3]
            )
            print(
                f"  h={hr} ({slot}, {reasons}): held={ms(item.get('held_ns')):.1f}ms "
                f"[entry={ms(item.get('entry_ns')):.1f} grow={ms(item.get('frame_grow_ns')):.1f} "
                f"setup={ms(item.get('setup_ns')):.1f} par={ms(item.get('parallel_ns')):.1f} "
                f"res={ms(item.get('residual_ns')):.1f}] join={sj_s} ready={sr_s} "
                f"heap={ms(item.get('heap_ns')):.1f}ms page={ms(item.get('page_ns')):.1f}ms | {tabs}"
            )

    cols = get_path(end, "spool_work", "columnar", default=[])
    if cols and isinstance(cols, list):
        ct = cols[0].get("costliest_tables") or []
        if ct:
            top_s = ", ".join(f"{t['table']}:{ms(t['ns'])/max(1,m['hours_total']):.2f}ms/h" for t in ct[:10])
            print(f"Costliest spool tables (cum): {top_s}")


def compare_runs(baseline_dir: Path, record_dir: Path):
    base = load_run_metrics(baseline_dir)
    rec = load_run_metrics(record_dir)
    base_hps = base["hours_per_sec"]
    rec_hps = rec["hours_per_sec"]
    wall_slowdown_pct = ((base_hps - rec_hps) / base_hps * 100.0) if base_hps > 0 else 0.0
    base_game_ms = base["game_non_collector_ms_per_hour"]
    rec_game_ms = rec["game_non_collector_ms_per_hour"]
    game_cpu_delta_pct = ((rec_game_ms - base_game_ms) / base_game_ms * 100.0) if base_game_ms > 0 else 0.0
    writer_wait_ms = rec.get("writer_wait_ms_per_hour", 0.0)
    writer_wait_of_base_pct = (
        (writer_wait_ms / base["ms_per_hour_wall"] * 100.0)
        if base["ms_per_hour_wall"] > 0
        else 0.0
    )
    load_skew = abs(rec["other_sys_cores"] - base["other_sys_cores"])
    return {
        "baseline_tag": base["tag"],
        "record_tag": rec["tag"],
        "baseline_hours_per_sec": base_hps,
        "record_hours_per_sec": rec_hps,
        "wall_slowdown_pct": round(wall_slowdown_pct, 2),
        "baseline_game_ms_per_hour": round(base_game_ms, 2),
        "record_game_non_collector_ms_per_hour": round(rec_game_ms, 2),
        "game_cpu_delta_pct": round(game_cpu_delta_pct, 2),
        "writer_wait_ms_per_hour": round(writer_wait_ms, 3),
        "writer_wait_pct_of_baseline_wall": round(writer_wait_of_base_pct, 2),
        "collector_cores": round(rec.get("collector_cores", 0.0), 3),
        "recorder_cores": round(rec["rec_cores"], 3),
        "finalize_sec": rec["finalize_sec"],
        "finalize_internal_s": rec["stdout"].get("finalize_internal_s"),
        "baseline_other_sys_cores": base["other_sys_cores"],
        "record_other_sys_cores": rec["other_sys_cores"],
        "host_load_skew_warning": load_skew > 1.5,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description="Analyze BattlePlan recorder benchmark runs.")
    parser.add_argument("runs", nargs="*", help="Run directories or bench_result.json files")
    parser.add_argument("--compare", nargs=2, metavar=("BASELINE", "RECORD"), help="Compare baseline and record runs")
    parser.add_argument("--read-save-mods", metavar="SAVE", help="Read mod names from a plain-text HOI4 save header")
    args = parser.parse_args(argv)

    try:
        if args.read_save_mods:
            info = read_save_mods(Path(args.read_save_mods))
            print(json.dumps(info))
            return 0

        if args.compare:
            b_path = Path(args.compare[0])
            r_path = Path(args.compare[1])
            report = compare_runs(
                b_path.parent if b_path.is_file() else b_path,
                r_path.parent if r_path.is_file() else r_path,
            )
            print(json.dumps(report, indent=2))
            if report["host_load_skew_warning"]:
                print(
                    f"WARNING: host background load differed by {abs(report['record_other_sys_cores'] - report['baseline_other_sys_cores']):.2f} cores "
                    f"(baseline={report['baseline_other_sys_cores']:.2f}c, record={report['record_other_sys_cores']:.2f}c); "
                    "use game_cpu_delta_pct and writer_wait_pct_of_baseline_wall alongside wall_slowdown_pct.",
                    file=sys.stderr,
                )
            return 0

        if not args.runs:
            parser.print_help()
            return 1

        for raw in args.runs:
            path = Path(raw)
            summarize_dir(path.parent if path.is_file() else path)
        return 0
    except (FileNotFoundError, ValueError, json.JSONDecodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
