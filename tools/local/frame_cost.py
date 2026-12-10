"""Headless weak-hardware frame-cost benchmark against ADR 1432.

Runs a pre-built release `battleplan` binary (built on Boat or locally by the developer)
against a recording and an all-widgets page template under integrated-GPU (`WGPU_POWER_PREF=low`),
4x extrapolated CPU, and optional constrained-core affinity conditions. Never builds via Cargo
and never writes to the game install, Paradox user folder, or user app data.
"""

from collections import Counter
import ctypes
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import threading
import time
import tomllib

HOVER_POINTS_1080 = [
    [400, 220], [760, 220], [1120, 220], [1500, 220],
    [400, 440], [760, 440], [1120, 440], [1500, 440],
    [400, 680], [760, 680], [1120, 680], [1500, 680],
    [400, 900], [760, 900], [1120, 900], [1500, 900],
]

TH32CS_SNAPTHREAD = 0x00000004
THREAD_QUERY_LIMITED_INFORMATION = 0x0800
PROCESS_SET_INFORMATION = 0x0200
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
BELOW_NORMAL_PRIORITY_CLASS = 0x00004000


def load_budget(root: Path) -> dict:
    adr = (root / "docs/adr/1432-weak-hardware-frame-cost.md").read_text(encoding="utf-8")
    table = re.search(r"^```toml\n(\[frame-cost-benchmark\]\n.*?)^```", adr, re.M | re.S)
    if not table:
        raise ValueError("ADR 1432 is missing its [frame-cost-benchmark] TOML table")
    return tomllib.loads(table[1])["frame-cost-benchmark"]


def _win_kernel():
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.GetThreadDescription.argtypes = [wt.HANDLE, ctypes.POINTER(wt.LPWSTR)]
    k.GetThreadDescription.restype = wt.LONG
    k.LocalFree.argtypes = [wt.HLOCAL]
    return k


class _ThreadEntry32(ctypes.Structure):
    _fields_ = [
        ("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ThreadID", wt.DWORD),
        ("th32OwnerProcessID", wt.DWORD), ("tpBasePri", wt.LONG),
        ("tpDeltaPri", wt.LONG), ("dwFlags", wt.DWORD),
    ]


class _FileTime(ctypes.Structure):
    _fields_ = [("dwLowDateTime", wt.DWORD), ("dwHighDateTime", wt.DWORD)]


def _thread_times_windows(k, pid: int) -> dict[int, tuple[str, float]]:
    snap = k.CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
    if snap == wt.HANDLE(-1).value:
        return {}
    out: dict[int, tuple[str, float]] = {}
    te = _ThreadEntry32()
    te.dwSize = ctypes.sizeof(_ThreadEntry32)
    try:
        if k.Thread32First(snap, ctypes.byref(te)):
            while True:
                if te.th32OwnerProcessID == pid:
                    ht = k.OpenThread(THREAD_QUERY_LIMITED_INFORMATION, False, te.th32ThreadID)
                    if ht:
                        c, e, kt, ut = _FileTime(), _FileTime(), _FileTime(), _FileTime()
                        if k.GetThreadTimes(ht, ctypes.byref(c), ctypes.byref(e), ctypes.byref(kt), ctypes.byref(ut)):
                            desc = wt.LPWSTR()
                            name = ""
                            if k.GetThreadDescription(ht, ctypes.byref(desc)) >= 0 and desc.value:
                                name = desc.value
                                k.LocalFree(desc)
                            sec = (((kt.dwHighDateTime << 32) | kt.dwLowDateTime)
                                   + ((ut.dwHighDateTime << 32) | ut.dwLowDateTime)) * 1e-7
                            out[te.th32ThreadID] = (name, sec)
                        k.CloseHandle(ht)
                if not k.Thread32Next(snap, ctypes.byref(te)):
                    break
    finally:
        k.CloseHandle(snap)
    return out


def _thread_family(name: str) -> str:
    if not name:
        return "(unnamed/main/driver)"
    lower = name.lower()
    for prefix in ("page-update", "shell-pool", "recording", "rayon", "viewer", "map", "playback", "wgpu", "egui"):
        if prefix in lower:
            return prefix
    return name


def _scale_hover(size: str) -> list[list[int]]:
    w, h = (int(part) for part in size.lower().split("x", 1))
    sx, sy = w / 1920.0, h / 1080.0
    return [[int(x * sx), int(y * sy)] for x, y in HOVER_POINTS_1080]


def compact_pages_file(pages_path: Path, *, include_map: bool) -> int:
    """Pack every placement on the shown page four across, each a quarter of the page by 6 rows (map 8), on the 60-column grid."""
    data = json.loads(pages_path.read_text(encoding="utf-8"))
    doc = data["document"]
    shown_id = doc.get("shown")
    page = next((p for p in doc["pages"] if p["id"] == shown_id), doc["pages"][0])
    current_id = page.get("current")
    layout = next((l for l in page["layouts"] if l["id"] == current_id), page["layouts"][0])
    placements = list(layout["placements"])
    if not include_map:
        placements = [pl for pl in placements if pl.get("view", {}).get("kind") != "map"]
    else:
        maps = [pl for pl in placements if pl.get("view", {}).get("kind") == "map"]
        rest = [pl for pl in placements if pl.get("view", {}).get("kind") != "map"]
        placements = maps + rest

    col_y = [0, 0, 0, 0]
    for pl in placements:
        is_map = pl.get("view", {}).get("kind") == "map"
        w, h = (15, 8) if is_map else (15, 6)
        col = min(range(4), key=lambda c: (col_y[c], c))
        pl["cell"] = {"x": col * 15, "y": col_y[col], "w": w, "h": h}
        col_y[col] += h
    layout["placements"] = placements
    data["version"] = 2
    pages_path.write_text(json.dumps(data), encoding="utf-8")
    return len(placements)


def run_case(
    *,
    exe: Path,
    recording: Path,
    data_template: Path | None,
    out_dir: Path,
    game: str | None,
    user: str | None,
    size: str,
    scheme: str,
    power: str,
    speeds: list[int],
    seconds: float,
    seek_hour: int | None,
    from_fraction: float,
    gpu_timestamps: bool,
    hover: bool,
    affinity: int | None,
    low_priority: bool,
    timeout: int,
    dense_map: bool | None = None,
) -> dict:
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True)
    data_dir = out_dir / "data"
    if data_template is not None:
        shutil.copytree(data_template, data_dir)
    else:
        data_dir.mkdir(parents=True)
    if dense_map is not None:
        pages_file = data_dir / "BattlePlan" / "pages.json"
        if not pages_file.is_file():
            raise FileNotFoundError(f"--dense requires {pages_file}")
        compact_pages_file(pages_file, include_map=dense_map)

    play_step: dict = {"name": "playback", "speeds": list(speeds), "from": from_fraction, "seconds": seconds}
    if hover:
        play_step["hover"] = _scale_hover(size)

    steps: list = [
        {"scratch": str(out_dir)},
        {"scheme": scheme},
        {"frames": {"count": 3, "dt": 1.0 / 60.0}},
        "settle",
        {"app": {"Go": "Analytics"}},
    ]
    if seek_hour is not None:
        steps.append({"app": {"Playback": {"Seek": seek_hour}}})
    steps.extend([
        {"until-pictured": {"name": "ready", "seconds": 45}},
        {"shot": "frame.png"},
        {"play": play_step},
    ])
    script_path = out_dir / "script.json"
    script_path.write_text(json.dumps(steps, indent=1), encoding="utf-8")

    env = {k: v for k, v in os.environ.items() if not k.startswith("WGPU_")}
    env["WGPU_BACKEND"] = "vulkan"
    env["WGPU_POWER_PREF"] = power
    if gpu_timestamps:
        env["BATTLEPLAN_GPU_TIMESTAMPS"] = "1"
    else:
        env.pop("BATTLEPLAN_GPU_TIMESTAMPS", None)

    cmd = [
        str(exe), "--headless",
        "--script", str(script_path),
        "--data", str(data_dir),
        "--recording", str(recording),
        "--size", size,
        "--snapshot", str(out_dir / "end.json"),
    ]
    if game:
        cmd.extend(["--game", game])
    if user:
        cmd.extend(["--user", user])

    creationflags = BELOW_NORMAL_PRIORITY_CLASS if (low_priority and os.name == "nt") else 0
    proc = subprocess.Popen(
        cmd, cwd=out_dir, env=env,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        text=True, encoding="utf-8", errors="replace",
        creationflags=creationflags,
    )

    thread_samples: list[dict[int, tuple[str, float]]] = []
    if os.name == "nt":
        k = _win_kernel()
        if affinity is not None:
            h = k.OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, False, proc.pid)
            if h:
                k.SetProcessAffinityMask(wt.HANDLE(h), ctypes.c_size_t(affinity))
                k.CloseHandle(wt.HANDLE(h))

        def _sample():
            while proc.poll() is None:
                thread_samples.append(_thread_times_windows(k, proc.pid))
                time.sleep(0.25)

        sampler = threading.Thread(target=_sample, daemon=True)
        sampler.start()
    else:
        sampler = None

    try:
        stdout, stderr = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait()
        raise RuntimeError(f"benchmark case timed out after {timeout}s")
    finally:
        if sampler is not None:
            sampler.join(timeout=2)

    (out_dir / "stdout.log").write_text(stdout, encoding="utf-8")
    (out_dir / "stderr.log").write_text(stderr, encoding="utf-8")

    final_threads: dict[int, tuple[str, float]] = {}
    for sample in thread_samples:
        final_threads.update(sample)
    by_family: Counter = Counter()
    for _, (tname, cpu_s) in final_threads.items():
        by_family[_thread_family(tname)] += cpu_s
    (out_dir / "threads.json").write_text(json.dumps({"by_family": by_family.most_common()}, indent=1), encoding="utf-8")

    measure = None
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and '"measure"' in stripped:
            measure = json.loads(stripped)
            break
    if measure is None:
        raise RuntimeError(f"battleplan exited {proc.returncode} with no measure JSON; stderr tail:\n{stderr[-600:]}")
    end_path = out_dir / "end.json"
    if end_path.is_file():
        end_snap = json.loads(end_path.read_text(encoding="utf-8"))
        dash = end_snap.get("dashboard") or {}
        if "visible" in dash:
            measure["_visible_widgets"] = int(dash["visible"])
        if isinstance(dash.get("widgets"), list):
            measure["_total_widgets"] = len(dash["widgets"])
    (out_dir / "measure.json").write_text(json.dumps(measure, indent=1), encoding="utf-8")
    return measure


def evaluate(measure: dict, budget: dict, *, expect_igpu: bool, check_extrapolated_cpu: bool) -> tuple[bool, list[str]]:
    lines: list[str] = []
    ok = True
    gpu = measure.get("gpu", {})
    if expect_igpu and gpu.get("deviceType") != "IntegratedGpu":
        ok = False
        lines.append(f"FAIL adapter: expected IntegratedGpu, got {gpu.get('name')} ({gpu.get('deviceType')})")
    factor = float(budget["cpu_extrapolation_factor"])
    min_fps = float(budget["min_fps"])
    max_p50_4x = float(budget["max_extrapolated_cpu_p50_ms"])
    max_p99_4x = float(budget["max_extrapolated_cpu_p99_ms"])
    max_stall = float(budget["max_stall_ms"])
    playback = measure["steps"]["playback"]
    page_name = playback.get("page", "?")
    vis = measure.get("_visible_widgets")
    tot = measure.get("_total_widgets")
    vis_str = f" visible={vis}/{tot}" if vis is not None and tot is not None else (f" visible={vis}" if vis is not None else "")
    lines.append(f"  page={page_name}{vis_str} gpu={gpu.get('name', '?')} ({gpu.get('deviceType', '?')})")

    for run in playback["runs"]:
        frames = max(run["frames"], 1)
        fps = frames / max(run["seconds"], 1e-6)
        fm = run["frameMs"]
        fc = run["frameThreadCpuMsPerFrame"]
        gm = run.get("gpuMs") or {}
        cpu_p50_4x = fc["p50"] * factor
        cpu_p99_4x = fc["p99"] * factor
        gstr = f"gpu={gm.get('p50', 0):.2f}/{gm.get('p99', 0):.2f}ms" if gm else "gpu=n/a"
        reasons = []
        if fps < min_fps:
            reasons.append(f"fps {fps:.1f} < {min_fps:g}")
        if fm["max"] > max_stall:
            reasons.append(f"stall {fm['max']:.1f}ms > {max_stall:g}ms")
        if check_extrapolated_cpu:
            if cpu_p50_4x > max_p50_4x:
                reasons.append(f"4x-cpu-p50 {cpu_p50_4x:.1f}ms > {max_p50_4x:g}ms")
            if cpu_p99_4x > max_p99_4x:
                reasons.append(f"4x-cpu-p99 {cpu_p99_4x:.1f}ms > {max_p99_4x:g}ms")
        status = "PASS" if not reasons else "FAIL"
        if reasons:
            ok = False
        suffix = f" ({'; '.join(reasons)})" if reasons else ""
        lines.append(
            f"  {status} s{run['speed']} ({run['hoursPerSecond']:4.0f} h/s): "
            f"fps={fps:5.1f} wall={fm['p50']:5.1f}/{fm['p95']:5.1f}/{fm['p99']:5.1f}/{fm['max']:5.1f}ms "
            f"cpu={fc['p50']:4.2f}/{fc['p99']:4.2f}ms (4x={cpu_p50_4x:4.1f}/{cpu_p99_4x:4.1f}ms) "
            f"{gstr} beh={run['framesWithWidgetsBehind']}/{frames}{suffix}"
        )
    return ok, lines


def add_parser(tasks) -> None:
    one = tasks.add_parser(
        "frame-cost",
        help="measure headless playback frame cost on iGPU and 4x-extrapolated CPU against ADR 1432",
    )
    one.add_argument("--exe", required=True, help="path to a pre-built release battleplan executable (never invokes Cargo)")
    one.add_argument("--recording", required=True, help="recording file path, or a scratch recording name from `dev.py recordings --add`")
    one.add_argument("--data", help="page/settings template directory copied into scratch for each run")
    one.add_argument("--out", help="output directory inside scratch (default <scratch>/frame-cost/<timestamp>)")
    one.add_argument("--size", action="append", help="viewport WxH (repeatable; default 1920x1080, or 2560x1440 + 3840x2160 with --dense)")
    one.add_argument("--scheme", choices=("dark", "light", "both"), default="dark", help="colour scheme (default dark)")
    one.add_argument("--speeds", default=None, help="comma-separated speed indices (default 3,4,5,6,7, or 3,7 with --dense)")
    one.add_argument("--seconds", type=float, default=3.0, help="seconds per speed (default 3.0)")
    one.add_argument("--seek-hour", type=int, default=None, help="optional hour to seek before settling")
    one.add_argument("--from", dest="from_fraction", type=float, default=0.55, help="recording fraction to start playback (default 0.55)")
    one.add_argument("--dense", action="store_true", help="worst-case drawing run: pack all widgets to minimum grid size (3x6, map 3x8) at 2560x1440 and 3840x2160")
    one.add_argument("--dense-map", choices=("both", "with", "without"), default="both", help="for --dense: run with map tile, without map tile, or both (default both)")
    one.add_argument("--igpu", action="store_true", help="run integrated-GPU condition (WGPU_POWER_PREF=low + GPU timestamps)")
    one.add_argument("--cpu", action="store_true", help="run 4x-extrapolated CPU condition (WGPU_POWER_PREF=high)")
    one.add_argument("--hover", action="store_true", help="also run active pointer-hover sweep on CPU condition")
    one.add_argument("--one-core", action="store_true", help="also run 1-core affinity + below-normal priority confirmation")
    one.add_argument("--affinity", action="append", default=[], help="also run the CPU condition pinned to this processor mask at normal priority, held to fps and stalls (repeatable; e.g. 0x1, 0x5, 0x55 for 1, 2, 4 physical cores on an SMT host)")
    one.add_argument("--game", help="read-only game install folder passed via --game")
    one.add_argument("--user", help="read-only Paradox user folder passed via --user")
    one.add_argument("--timeout", type=int, default=180, help="per-case timeout in seconds (default 180)")
    one.add_argument("--scratch", help="scratch folder (default BATTLEPLAN_DEV_SCRATCH)")


def _resolve_recording(recording_arg: str, scratch_arg: str | None) -> Path:
    direct = Path(recording_arg)
    if direct.is_file():
        return direct.resolve()
    import recordings
    import scratch
    work = scratch.root(scratch_arg)
    return recordings.path_of(work, recording_arg)


def run(args) -> int:
    root = Path(__file__).resolve().parents[2]
    budget = load_budget(root)
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        raise FileNotFoundError(f"battleplan executable not found: {exe}")
    recording = _resolve_recording(args.recording, args.scratch)
    data_template = Path(args.data).resolve() if args.data else None
    if data_template is not None and not data_template.is_dir():
        raise FileNotFoundError(f"data template folder not found: {data_template}")

    if args.out:
        out_root = Path(args.out).resolve()
    else:
        import scratch
        stamp = time.strftime("%Y%m%d-%H%M%S")
        out_root = scratch.root(args.scratch) / "frame-cost" / stamp
    out_root.mkdir(parents=True, exist_ok=True)

    sizes = args.size or (["2560x1440", "3840x2160"] if args.dense else ["1920x1080"])
    schemes = ["Dark", "Light"] if args.scheme == "both" else [args.scheme.capitalize()]
    speeds_raw = args.speeds if args.speeds is not None else ("3,7" if args.dense else "3,4,5,6,7")
    speeds = [int(part.strip()) for part in speeds_raw.split(",") if part.strip()]

    extra = args.hover or args.one_core or args.affinity
    want_igpu = args.igpu or not (args.igpu or args.cpu or extra)
    want_cpu = args.cpu or not (args.igpu or args.cpu or extra)

    if args.dense:
        variants: list[tuple[str, bool | None]] = []
        if args.dense_map in ("both", "with"):
            variants.append(("DenseMap-", True))
        if args.dense_map in ("both", "without"):
            variants.append(("DenseNoMap-", False))
    else:
        variants = [("", None)]

    cases: list[tuple[str, dict, bool, bool]] = []
    for prefix, dense_map in variants:
        for size in sizes:
            tag = size.split("x", 1)[1] + "p" if "x" in size else size
            for scheme in schemes:
                if want_igpu:
                    cases.append((
                        f"{prefix}iGPU-{tag}-{scheme}",
                        dict(size=size, scheme=scheme, power="low", gpu_timestamps=True, hover=False, affinity=None, low_priority=False, dense_map=dense_map),
                        True,
                        False,
                    ))
                if want_cpu:
                    cases.append((
                        f"{prefix}CPU-{tag}-{scheme}",
                        dict(size=size, scheme=scheme, power="high", gpu_timestamps=False, hover=False, affinity=None, low_priority=False, dense_map=dense_map),
                        False,
                        True,
                    ))
    if args.hover:
        cases.append((
            "CPU-Hover",
            dict(size=sizes[0], scheme=schemes[0], power="high", gpu_timestamps=False, hover=True, affinity=None, low_priority=False, dense_map=variants[0][1]),
            False,
            True,
        ))
    if args.one_core:
        cases.append((
            "CPU-1CoreLow",
            dict(size=sizes[0], scheme=schemes[0], power="high", gpu_timestamps=False, hover=False, affinity=1, low_priority=True, dense_map=variants[0][1]),
            False,
            False,
        ))
    for mask in args.affinity:
        value = int(mask, 0)
        cases.append((
            f"CPU-Affinity-{value:#x}",
            dict(size=sizes[0], scheme=schemes[0], power="high", gpu_timestamps=False, hover=False, affinity=value, low_priority=False, dense_map=variants[0][1]),
            False,
            False,
        ))

    all_ok = True
    for label, opts, expect_igpu, check_cpu in cases:
        measure = run_case(
            exe=exe,
            recording=recording,
            data_template=data_template,
            out_dir=out_root / label,
            game=args.game,
            user=args.user,
            speeds=speeds,
            seconds=args.seconds,
            seek_hour=args.seek_hour,
            from_fraction=args.from_fraction,
            timeout=args.timeout,
            **opts,
        )
        gpu = measure.get("gpu", {})
        print(f"\n=== {label} | GPU={gpu.get('name')} ({gpu.get('deviceType')}/{gpu.get('backend')}) ===", flush=True)
        ok, lines = evaluate(measure, budget, expect_igpu=expect_igpu, check_extrapolated_cpu=check_cpu)
        for line in lines:
            print(line, flush=True)
        if check_cpu or expect_igpu or not opts["low_priority"]:
            all_ok &= ok
    return 0 if all_ok else 1
