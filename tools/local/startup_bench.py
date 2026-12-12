"""Release startup-timing benchmark for `battleplan.exe` (ADR 1430).

Runs a pre-built release binary headless against isolated scratch folders so no local
Cargo build runs and nothing touches %LOCALAPPDATA%\\BattlePlan or the user's recordings.
Measures both truly cold launches (with app startup caches cleared before each run) and
normal relaunches across an empty library and, when a scratch recording is given, a library
holding that recording and a normal relaunch back into its Analytics page.
"""

import json
import os
import re
import shutil
import statistics
import subprocess
import time
import tomllib
from pathlib import Path

CACHE_FILES = (
    "gpu-startup.json",
    "scene-pipeline-cache.bin",
    "library-index.json",
)


def load_budget(adr_path: Path) -> dict:
    text = adr_path.read_text(encoding="utf-8")
    match = re.search(r"^```toml\n(\[cold-start-benchmark\]\n.*?)^```", text, re.M | re.S)
    if not match:
        raise ValueError(f"{adr_path} is missing its [cold-start-benchmark] budget table")
    return tomllib.loads(match[1])["cold-start-benchmark"]


def clear_startup_caches(data_dir: Path) -> list[Path]:
    removed = []
    cache_names = set(CACHE_FILES)
    if not data_dir.exists():
        return removed
    for target in data_dir.rglob("*"):
        if target.is_file() and target.name in cache_names:
            target.unlink()
            removed.append(target)
    return removed


def parse_report(stdout: str) -> dict:
    parsed = None
    for line in stdout.splitlines():
        line = line.strip()
        if line.startswith("{") and line.endswith("}"):
            candidate = json.loads(line)
            if isinstance(candidate, dict) and "timeline" in candidate:
                parsed = candidate
    if parsed is None:
        raise RuntimeError("battleplan produced no startup-report JSON on stdout")
    return parsed


def run_once(exe: Path, data_dir: Path, lib_dir: Path, script: Path, cwd: Path,
             extra_args=(), shot: Path | None = None, env: dict | None = None) -> tuple[float, dict]:
    run_env = dict(os.environ if env is None else env)
    run_env.pop("WGPU_BACKEND", None)
    command = [
        str(exe),
        "--headless",
        "--data", str(data_dir),
        "--library", str(lib_dir),
        "--script", str(script),
        *extra_args,
    ]
    if shot is not None:
        command += ["--shot", str(shot)]
    started = time.perf_counter()
    completed = subprocess.run(command, cwd=cwd, capture_output=True, text=True, env=run_env)
    wall_ms = (time.perf_counter() - started) * 1000.0
    if completed.returncode != 0:
        detail = (completed.stderr or completed.stdout).strip()[-1000:]
        raise RuntimeError(f"battleplan exited {completed.returncode}: {detail}")
    return wall_ms, parse_report(completed.stdout)


def summarize_runs(runs: list[tuple[float, dict]]) -> dict:
    if not runs:
        raise ValueError("cannot summarize zero runs")
    walls = [wall for wall, _ in runs]
    adapter = None
    for step in runs[0][1].get("steps", {}).values():
        if isinstance(step, dict) and "adapter" in step:
            adapter = step["adapter"]
            break
    mains = [
        report["timeline"]["mainMsFromProcessStart"]
        for _, report in runs
        if report["timeline"].get("mainMsFromProcessStart") is not None
    ]
    order: list[str] = []
    for _, report in runs:
        for stamp in report["timeline"].get("stamps", ()):
            name = stamp["name"]
            if name not in order:
                order.append(name)
    phases = []
    if mains:
        phases.append({
            "name": "process + DLL load -> main",
            "atMedianMs": round(statistics.median(mains), 2),
            "atWorstMs": round(max(mains), 2),
            "tookMedianMs": None,
            "tookWorstMs": None,
        })
    for name in order:
        ats, tooks = [], []
        for _, report in runs:
            matches = [s for s in report["timeline"].get("stamps", ()) if s["name"] == name]
            if matches:
                first = matches[0]
                if first.get("msFromProcessStart") is not None:
                    ats.append(first["msFromProcessStart"])
                if first.get("tookMs") is not None:
                    tooks.append(first["tookMs"])
        phases.append({
            "name": name,
            "atMedianMs": round(statistics.median(ats), 2) if ats else None,
            "atWorstMs": round(max(ats), 2) if ats else None,
            "tookMedianMs": round(statistics.median(tooks), 2) if tooks else None,
            "tookWorstMs": round(max(tooks), 2) if tooks else None,
        })
    first_frame = next((p for p in phases if p["name"] == "first frame drawn"), None)
    widgets_ready = next((p for p in phases if p["name"] == "every visible widget at the hour"), None)
    pictured = [
        report.get("steps", {}).get("pictured")
        for _, report in runs
    ]
    startups = [
        report.get("steps", {}).get("startup")
        for _, report in runs
    ]
    all_first_frame_present = all(
        any(
            s.get("name") == "first frame drawn" and s.get("msFromProcessStart") is not None
            for s in report["timeline"].get("stamps", ())
        )
        for _, report in runs
    )
    all_widgets_ready_present = all(
        any(
            s.get("name") == "every visible widget at the hour" and s.get("msFromProcessStart") is not None
            for s in report["timeline"].get("stamps", ())
        )
        for _, report in runs
    )
    all_pictured_valid = bool(runs) and all(
        isinstance(p, dict)
        and p.get("done") is True
        and p.get("failed") is None
        and isinstance(p.get("visible"), int)
        and p["visible"] > 0
        and p.get("pending") == 0
        and p.get("frames") == 1
        and isinstance(p.get("page"), str)
        and bool(p["page"])
        and isinstance(s, dict)
        and s.get("frames") == 1
        for p, s in zip(pictured, startups)
    )
    pic_frames = [p["frames"] for p in pictured if isinstance(p, dict) and p.get("frames") is not None]
    pic_pending = [p["pending"] for p in pictured if isinstance(p, dict) and p.get("pending") is not None]
    pic_visible = [p["visible"] for p in pictured if isinstance(p, dict) and p.get("visible") is not None]
    pic_pages = sorted({p["page"] for p in pictured if isinstance(p, dict) and isinstance(p.get("page"), str)})
    startup_frames = [s["frames"] for s in startups if isinstance(s, dict) and s.get("frames") is not None]
    return {
        "count": len(runs),
        "adapter": adapter,
        "wallMedianMs": round(statistics.median(walls), 2),
        "wallWorstMs": round(max(walls), 2),
        "firstFrameMedianMs": first_frame["atMedianMs"] if first_frame else None,
        "firstFrameWorstMs": first_frame["atWorstMs"] if first_frame else None,
        "widgetsReadyMedianMs": widgets_ready["atMedianMs"] if widgets_ready else None,
        "widgetsReadyWorstMs": widgets_ready["atWorstMs"] if widgets_ready else None,
        "allFirstFramePresent": all_first_frame_present,
        "allWidgetsReadyPresent": all_widgets_ready_present,
        "allPicturedValid": all_pictured_valid,
        "picturedFramesWorst": max(pic_frames) if len(pic_frames) == len(runs) and pic_frames else None,
        "startupFramesWorst": max(startup_frames) if len(startup_frames) == len(runs) and startup_frames else None,
        "picturedPendingWorst": max(pic_pending) if len(pic_pending) == len(runs) and pic_pending else None,
        "picturedVisibleMedian": round(statistics.median(pic_visible), 1) if pic_visible else None,
        "picturedPages": pic_pages,
        "phases": phases,
    }


def format_table(title: str, summary: dict) -> str:
    lines = [
        f"\n=== {title} ({summary['count']} runs) ===",
        f"Wall: med {summary['wallMedianMs']:.1f} ms  worst {summary['wallWorstMs']:.1f} ms"
        + (f"  | First frame: med {summary['firstFrameMedianMs']:.1f} ms  worst {summary['firstFrameWorstMs']:.1f} ms"
           if summary["firstFrameMedianMs"] is not None else "")
        + (f"  | Widgets ready: med {summary['widgetsReadyMedianMs']:.1f} ms  worst {summary['widgetsReadyWorstMs']:.1f} ms"
           if summary["widgetsReadyMedianMs"] is not None else ""),
    ]
    if summary.get("adapter"):
        a = summary["adapter"]
        lines.append(f"Adapter: {a.get('name')} ({a.get('backend')}, {a.get('deviceType')}, {a.get('driver')} {a.get('driverInfo')})")
    lines.append(f"{'Phase':38s} | {'At med':>8s} | {'At max':>8s} | {'Took med':>8s} | {'Took max':>8s}")
    lines.append("-" * 82)
    for phase in summary["phases"]:
        at_m = f"{phase['atMedianMs']:8.2f}" if phase["atMedianMs"] is not None else "       -"
        at_w = f"{phase['atWorstMs']:8.2f}" if phase["atWorstMs"] is not None else "       -"
        tk_m = f"{phase['tookMedianMs']:8.2f}" if phase["tookMedianMs"] is not None else "       -"
        tk_w = f"{phase['tookWorstMs']:8.2f}" if phase["tookWorstMs"] is not None else "       -"
        lines.append(f"{phase['name']:38s} | {at_m} | {at_w} | {tk_m} | {tk_w}")
    return "\n".join(lines)


def link_or_copy(source: Path, destination: Path) -> None:
    try:
        os.link(source, destination)
    except OSError:
        shutil.copy2(source, destination)


def all_widgets_cell(index: int) -> dict:
    row, column = divmod(index, 4)
    left = ("0", "1/4", "1/2", "3/4")[column]
    return {"x": left, "y": row * 4, "w": "1/4", "h": 4}


def run_benchmark(exe: Path, work_dir: Path, recording_path: Path | None,
                  cold_runs: int, relaunch_runs: int, budget_ms: float,
                  shots_dir: Path | None = None) -> tuple[bool, dict]:
    if not exe.is_file():
        raise FileNotFoundError(f"battleplan binary not found: {exe}")
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True)
    if shots_dir is not None:
        shots_dir.mkdir(parents=True, exist_ok=True)

    empty_lib = work_dir / "empty_lib"
    empty_lib.mkdir()
    empty_data = work_dir / "empty_data"
    empty_data.mkdir()

    s_lib_time = work_dir / "script_lib_time.json"
    s_lib_time.write_text(json.dumps([
        {"frames": {"count": 1, "dt": 0.0}},
        "settle",
        {"startup-report": {"name": "library"}},
    ]), encoding="utf-8")

    scenarios: list[tuple[str, Path, Path, Path, bool, str | None]] = [
        ("empty_library", empty_data, empty_lib, s_lib_time, False, None),
    ]

    if recording_path is not None:
        rec_lib = work_dir / "recording_lib"
        rec_lib.mkdir()
        copied = rec_lib / recording_path.name
        link_or_copy(recording_path, copied)

        lib_data = work_dir / "recording_lib_data"
        lib_data.mkdir()
        scenarios.append(("library_with_recording", lib_data, rec_lib, s_lib_time, False, None))

        relaunch_data = work_dir / "relaunch_data"
        relaunch_data.mkdir()
        seed_script = work_dir / "seed.json"
        seed_script.write_text(json.dumps([
            {"app": {"Go": "Analytics"}},
            {"until-pictured": {"name": "seed", "seconds": 30}},
            {"app": {"Leave": "Close"}},
        ]), encoding="utf-8")
        run_once(exe, relaunch_data, rec_lib, seed_script, work_dir, extra_args=("--recording", str(copied)))

        s_relaunch_time = work_dir / "script_relaunch_time.json"
        s_relaunch_time.write_text(json.dumps([
            {"until-pictured": {"name": "pictured", "seconds": 30}},
            {"startup-report": {"name": "startup"}},
        ]), encoding="utf-8")
        scenarios.append(("relaunch_analytics", relaunch_data, rec_lib, s_relaunch_time, True, "overview"))

        all_widgets_data = work_dir / "all_widgets_data"
        shutil.copytree(relaunch_data, all_widgets_data)
        save_pages_script = work_dir / "save_pages.json"
        save_pages_script.write_text(json.dumps([
            {"app": {"Pages": {"Show": "politics"}}},
            {"frames": {"count": 1, "dt": 0.0}},
            {"app": {"Pages": {"Show": "overview"}}},
            {"frames": {"count": 1, "dt": 0.0}},
            "settle",
            {"startup-report": {"name": "save"}},
            {"app": {"Leave": "Close"}},
        ]), encoding="utf-8")
        run_once(exe, all_widgets_data, rec_lib, save_pages_script, work_dir)
        pages_path = all_widgets_data / "BattlePlan" / "pages.json"
        if not pages_path.is_file():
            raise RuntimeError(f"Expected {pages_path} after seeding pages for relaunch_all_widgets")
        doc = json.loads(pages_path.read_text(encoding="utf-8"))
        pages = doc.get("document", {}).get("pages", [])
        all_placements = []
        seen_views = set()
        for page in pages:
            for pl in page.get("layouts", [{}])[0].get("placements", []):
                vk = (pl["view"]["kind"], pl["view"]["view"])
                if vk in seen_views or vk[0] == "map":
                    continue
                seen_views.add(vk)
                cloned = dict(pl)
                cloned["id"] = len(all_placements) + 1
                cloned["cell"] = all_widgets_cell(len(all_placements))
                all_placements.append(cloned)
        if not pages or len(all_placements) < 150:
            raise RuntimeError(
                f"Expected full all-widgets page (>=150 distinct non-map widgets), got {len(all_placements)} from {len(pages)} pages"
            )
        template = dict(pages[0])
        layout = dict(template["layouts"][0])
        layout["placements"] = all_placements
        template["id"] = "all-widgets"
        template["label"] = "All Widgets"
        template["layouts"] = [layout]
        pages.append(template)
        doc["document"]["shown"] = "all-widgets"
        pages_path.write_text(json.dumps(doc), encoding="utf-8")
        scenarios.append(("relaunch_all_widgets", all_widgets_data, rec_lib, s_relaunch_time, True, "all-widgets"))

    def check_summary(summary: dict, is_analytics: bool, expected_page: str | None) -> bool:
        first_med = summary["firstFrameMedianMs"]
        ok = (
            summary["count"] > 0
            and summary["allFirstFramePresent"]
            and first_med is not None
            and first_med <= budget_ms
        )
        if is_analytics:
            widgets_med = summary["widgetsReadyMedianMs"]
            ok = (
                ok
                and summary["allWidgetsReadyPresent"]
                and summary["allPicturedValid"]
                and widgets_med is not None
                and widgets_med <= budget_ms
                and summary["picturedFramesWorst"] == 1
                and summary["startupFramesWorst"] == 1
                and summary["picturedPendingWorst"] == 0
                and (expected_page is None or summary["picturedPages"] == [expected_page])
            )
        return ok

    results = {}
    passed = True
    for name, data_dir, lib_dir, script, is_analytics, expected_page in scenarios:
        cold_samples = []
        for _ in range(cold_runs):
            clear_startup_caches(data_dir)
            cold_samples.append(run_once(exe, data_dir, lib_dir, script, work_dir))
        if cold_runs == 0:
            run_once(exe, data_dir, lib_dir, script, work_dir)
        relaunch_samples = [run_once(exe, data_dir, lib_dir, script, work_dir) for _ in range(relaunch_runs)]

        cold_summary = summarize_runs(cold_samples) if cold_samples else None
        relaunch_summary = summarize_runs(relaunch_samples)
        if cold_summary is not None:
            print(format_table(f"{name} [truly cold]", cold_summary), flush=True)
        print(format_table(f"{name} [normal relaunch]", relaunch_summary), flush=True)

        cold_ok = check_summary(cold_summary, is_analytics, expected_page) if cold_summary is not None else True
        relaunch_ok = check_summary(relaunch_summary, is_analytics, expected_page)
        ok = cold_ok and relaunch_ok
        for label, summary, sub_ok in (
            ([("truly cold", cold_summary, cold_ok)] if cold_summary is not None else [])
            + [("normal relaunch", relaunch_summary, relaunch_ok)]
        ):
            first_med = summary["firstFrameMedianMs"]
            widgets_med = summary["widgetsReadyMedianMs"]
            extra = ""
            if is_analytics and widgets_med is not None:
                extra = (
                    f", widgets ready med {widgets_med:.1f} ms "
                    f"(worst {summary['widgetsReadyWorstMs']:.1f} ms), "
                    f"frames={summary['picturedFramesWorst']}/{summary['startupFramesWorst']}, "
                    f"pending={summary['picturedPendingWorst']}, pages={summary['picturedPages']}"
                )
            first_str = f"{first_med:.1f} ms" if first_med is not None else "missing"
            worst_val = summary["firstFrameWorstMs"]
            worst_str = f"{worst_val:.1f} ms" if worst_val is not None else "missing"
            print(
                f"{'PASS' if sub_ok else 'FAIL'} {name} {label}: "
                f"first frame med {first_str} (worst {worst_str})"
                f"{extra}, budget <= {budget_ms:g} ms",
                flush=True,
            )
        passed &= ok
        results[name] = {
            "cold": cold_summary,
            "relaunch": relaunch_summary,
            "pass": ok,
        }

        if shots_dir is not None:
            shot_script = work_dir / f"shot_{name}.json"
            f1_path = shots_dir / f"{name}_f1.png"
            settled_path = shots_dir / f"{name}_settled.png"
            steps = [
                {"scratch": str(shots_dir)},
                {"frames": {"count": 1, "dt": 0.0}},
                {"shot": str(f1_path)},
            ]
            if is_analytics:
                steps.append({"until-pictured": {"name": f"{name}-shot", "seconds": 30}})
            else:
                steps.append("settle")
            steps.append({"startup-report": {"name": f"{name}-shot"}})
            shot_script.write_text(json.dumps(steps), encoding="utf-8")
            run_once(exe, data_dir, lib_dir, shot_script, shots_dir, shot=settled_path)

    return passed, {"budgetMs": budget_ms, "scenarios": results}
