"""Headless release memory benchmark against ADR 1431 budgets."""

import ctypes
import ctypes.wintypes as wt
import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ADR_PATH = ROOT / "docs/adr/1431-desktop-memory-architecture.md"
MIB = 1024 * 1024


class _ProcessMemoryCountersEx2(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("PageFaultCount", wt.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
        ("PrivateUsage", ctypes.c_size_t),
        ("PrivateWorkingSetSize", ctypes.c_size_t),
        ("SharedCommitUsage", ctypes.c_uint64),
    ]


class _ProcessMemoryCountersEx(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("PageFaultCount", wt.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
        ("PrivateUsage", ctypes.c_size_t),
    ]


def _sample_process_memory(pid):
    if os.name != "nt":
        return None
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    handle = kernel32.OpenProcess(0x0400 | 0x0010, False, pid)
    if not handle:
        return None
    try:
        ex2 = _ProcessMemoryCountersEx2()
        ex2.cb = ctypes.sizeof(ex2)
        if psapi.GetProcessMemoryInfo(handle, ctypes.byref(ex2), ex2.cb):
            return {
                "private_ws": int(ex2.PrivateWorkingSetSize),
                "working_set": int(ex2.WorkingSetSize),
                "commit": int(ex2.PrivateUsage),
            }
        ex = _ProcessMemoryCountersEx()
        ex.cb = ctypes.sizeof(ex)
        if psapi.GetProcessMemoryInfo(handle, ctypes.byref(ex), ex.cb):
            return {
                "private_ws": int(ex.WorkingSetSize),
                "working_set": int(ex.WorkingSetSize),
                "commit": int(ex.PrivateUsage),
            }
        return None
    finally:
        kernel32.CloseHandle(handle)


def _sample_gpu_dedicated(pid):
    if os.name != "nt":
        return 0
    cmd = (
        f"$s = (Get-Counter '\\GPU Process Memory(pid_{pid}_*)\\Dedicated Usage' "
        f"-ErrorAction SilentlyContinue).CounterSamples; "
        f"if ($s) {{ ($s | Measure-Object -Property CookedValue -Sum).Sum }} else {{ 0 }}"
    )
    try:
        out = subprocess.check_output(
            ["powershell", "-NoProfile", "-Command", cmd],
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=5,
        ).strip()
        return int(float(out)) if out else 0
    except Exception:
        return 0


def load_budget():
    adr = ADR_PATH.read_text(encoding="utf-8")
    table = re.search(r"^```toml\n(\[memory-benchmark\]\n.*?)^```", adr, re.M | re.S)
    if not table:
        raise ValueError("ADR 1431 is missing its memory-benchmark budget")
    return tomllib.loads(table[1])["memory-benchmark"]


def _run_script(exe, out_dir, steps, size, recording=None, game=None, user=None):
    out_dir.mkdir(parents=True, exist_ok=True)
    script_path = out_dir / "script.json"
    script_path.write_text(json.dumps(steps, indent=2), encoding="utf-8")
    data_dir = out_dir / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(exe),
        "--headless",
        "--size",
        size,
        "--data",
        str(data_dir),
        "--script",
        str(script_path),
        "--snapshot",
        str(out_dir / "end.json"),
        "--shot",
        str(out_dir / "end.png"),
    ]
    if recording:
        cmd += ["--recording", str(recording)]
    if game:
        cmd += ["--game", str(game)]
    if user:
        cmd += ["--user", str(user)]

    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
    )

    stop = threading.Event()
    phase = {"name": "startup"}
    peaks = {}

    def poll_peaks():
        while not stop.is_set():
            sample = _sample_process_memory(proc.pid)
            if sample is not None:
                entry = peaks.setdefault(phase["name"], {"private_ws": 0, "commit": 0})
                entry["private_ws"] = max(entry["private_ws"], sample["private_ws"])
                entry["commit"] = max(entry["commit"], sample["commit"])
            time.sleep(0.05)

    poller = threading.Thread(target=poll_peaks, daemon=True)
    poller.start()

    marks = {}
    measure = None
    assert proc.stdout is not None and proc.stdin is not None
    for raw in proc.stdout:
        line = raw.rstrip("\r\n")
        if line.startswith("PHASE:"):
            phase["name"] = line[6:].strip()
            proc.stdin.write("\n")
            proc.stdin.flush()
        elif line.startswith("MARK:"):
            name = line[5:].strip()
            mem = _sample_process_memory(proc.pid) or {}
            gpu = _sample_gpu_dedicated(proc.pid)
            marks[name] = {
                "private_ws": mem.get("private_ws", 0),
                "commit": mem.get("commit", 0),
                "working_set": mem.get("working_set", 0),
                "gpu_dedicated": gpu,
                "peaks": dict(peaks.get(name, {})),
            }
            proc.stdin.write("\n")
            proc.stdin.flush()
        elif line.startswith("{") and '"measure"' in line:
            try:
                measure = json.loads(line)
            except json.JSONDecodeError:
                pass

    stop.set()
    poller.join(timeout=2)
    stderr = proc.stderr.read() if proc.stderr else ""
    code = proc.wait()
    if code != 0:
        raise RuntimeError(f"battleplan exited with {code}: {stderr[:400]}")
    return {"marks": marks, "measure": measure}


def _mib(value):
    return round(value / MIB, 1)


def _seed_startup_caches(src_data, dst_data):
    for name in ("gpu-startup.json", "scene-pipeline-cache.bin"):
        for src in src_data.rglob(name):
            dst = dst_data / src.relative_to(src_data)
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)


def _seed_pages(src_data, dst_data, pages):
    """Install a pages file as the one the app reads from `dst_data`, in the app folder a run made under `src_data`."""
    (folder,) = [found for found in src_data.iterdir() if found.is_dir()]
    target = dst_data / folder.name
    target.mkdir(parents=True, exist_ok=True)
    shutil.copy2(pages, target / "pages.json")


def run_bench(exe, recording, page, size, out_dir, game=None, user=None, judged=True, pages=None):
    budget = load_budget() if judged else {}
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    warmup_steps = [
        {"scratch": str(out_dir / "warmup")},
        {"frames": {"count": 2, "dt": 1 / 60}},
    ]
    _run_script(exe, out_dir / "warmup", warmup_steps, size, game=game, user=user)
    _seed_startup_caches(out_dir / "warmup" / "data", out_dir / "library" / "data")
    _seed_startup_caches(out_dir / "warmup" / "data", out_dir / "campaign" / "data")
    for run in ("library", "campaign") if pages is not None else ():
        _seed_pages(out_dir / "warmup" / "data", out_dir / run / "data", pages)

    library_steps = [
        {"scratch": str(out_dir / "library")},
        {"say": "PHASE:library"},
        "wait-input",
        {"frames": {"count": 10, "dt": 1 / 60}},
        "settle",
        {"say": "MARK:library"},
        "wait-input",
    ]
    lib = _run_script(exe, out_dir / "library", library_steps, size, game=game, user=user)

    turn = {"frames": {"count": 1, "dt": 1 / 60}}
    campaign_steps = [
        {"scratch": str(out_dir / "campaign")},
        {"say": "PHASE:analytics_idle"},
        "wait-input",
        {"app": {"Go": "Analytics"}},
        {"app": {"Pages": {"Show": page}}},
        turn,
        {"app": {"Load": str(recording)}},
        "settle",
        turn,
        "settle",
        {"until-pictured": {"name": "analytics_idle", "seconds": 60.0}},
        {"frames": {"count": 10, "dt": 1 / 60}},
        "settle",
        {"say": "MARK:analytics_idle"},
        "wait-input",
        {"say": "PHASE:analytics_play"},
        "wait-input",
        {"seeks": {"name": "analytics_seeks", "at": [0.1, 0.5, 0.9], "seconds": 30.0}},
        {"play": {"name": "analytics_play", "speeds": [7], "from": 0.1, "seconds": 5.0}},
        {"frames": {"count": 5, "dt": 1 / 60}},
        {"say": "MARK:analytics_play"},
        "wait-input",
        {"say": "PHASE:map_open"},
        "wait-input",
        {"app": {"Go": "Map"}},
        {"until-pictured": {"name": "map_open", "seconds": 60.0}},
        {"frames": {"count": 10, "dt": 1 / 60}},
        "settle",
        {"say": "MARK:map_open"},
        "wait-input",
        {"say": "PHASE:after_map"},
        "wait-input",
        {"app": {"Go": "Analytics"}},
        {"until-pictured": {"name": "after_map", "seconds": 60.0}},
        {"frames": {"count": 30, "dt": 1 / 60}},
        "settle",
        {"until-pictured": {"name": "after_map_settled", "seconds": 60.0}},
        "settle",
        {"say": "MARK:after_map"},
        "wait-input",
    ]
    campaign = _run_script(exe, out_dir / "campaign", campaign_steps, size, game=game, user=user)

    scenarios = {
        "library": lib["marks"]["library"],
        "analytics_idle": campaign["marks"]["analytics_idle"],
        "analytics_play": campaign["marks"]["analytics_play"],
        "map_open": campaign["marks"]["map_open"],
        "after_map": campaign["marks"]["after_map"],
    }
    passed = True
    for name in ("library", "analytics_idle", "analytics_play", "after_map", "map_open") if judged else ():
        entry = scenarios[name]
        pws = _mib(entry["private_ws"])
        com = _mib(entry["commit"])
        gpu = _mib(entry["gpu_dedicated"])
        if name == "map_open":
            print(f"INFO {name:15s}: PrivWS={pws:6.1f} MiB  Commit={com:6.1f} MiB  GPU_Ded={gpu:6.1f} MiB (map open, separate)", flush=True)
            continue
        ws_limit = budget.get(f"{name}_private_ws_mib")
        com_limit = budget.get(f"{name}_commit_mib")
        ok_ws = ws_limit is None or pws <= ws_limit
        ok_com = com_limit is None or com <= com_limit
        ok = ok_ws and ok_com
        passed &= ok
        lim_text = f"budget WS<={ws_limit} MiB" + (f", Commit<={com_limit} MiB" if com_limit is not None else "")
        print(
            f"{'PASS' if ok else 'FAIL'} {name:15s}: PrivWS={pws:6.1f} MiB  Commit={com:6.1f} MiB  "
            f"GPU_Ded={gpu:6.1f} MiB  ({lim_text})",
            flush=True,
        )

    summary = {"budget": budget, "scenarios": scenarios, "passed": passed}
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    return 0 if passed else 1
