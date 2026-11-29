"""Content counts from the desktop app's own perf log (BATTLEPLAN_PERF_LOG, ui/src/shell/perf.ts) inside a measured
window: playing frames, game hours the clock advanced, new pictures installed, widget paints, requests and long
animation frames. Counts are load-independent; the frame intervals are wall clock and come last."""

import json
import math
from pathlib import Path


def read(path):
    """The log's records, and whether its last line was cut short."""
    records, cut = [], False
    lines = Path(path).read_text(encoding="utf-8", errors="replace").splitlines() if Path(path).is_file() else []
    for index, line in enumerate(lines):
        if not line.strip():
            continue
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            if index == len(lines) - 1:
                cut = True
            else:
                raise ValueError(f"{path}:{index + 1} is not a JSON record")
    return records, cut


def rank(values, share):
    """The nearest-rank percentile the desktop app's own perf summary uses: the ceil(share * n)-th smallest."""
    ordered = sorted(values)
    if not ordered:
        return None
    return ordered[min(len(ordered), max(1, math.ceil(share * len(ordered)))) - 1]


def hours_advanced(ticks):
    """Game hours moved forward between consecutive ticks of the same seek, playing; a seek is a jump, not playback."""
    total = 0.0
    for before, after in zip(ticks, ticks[1:]):
        if before.get("seek") == after.get("seek") and after.get("playing") and after["hour"] > before["hour"]:
            total += after["hour"] - before["hour"]
    return total


def window(records, start, end, cut=False):
    """Counts inside [start, end] (epoch ms), the wall-clock frame intervals, and why the counts are incomplete if they are."""
    inside = lambda record: start <= record.get("at", start - 1) <= end
    frames = [record for record in records if record.get("t") == "frame" and inside(record)]
    playing = [frame for frame in frames if frame.get("playing")]
    ticks = sorted((record for record in records if record.get("t") == "tick" and inside(record)), key=lambda record: record["at"])
    lost = sum(record.get("count", 0) for record in records if record.get("t") == "lost"
               and (record.get("from", record.get("at", 0)) <= end and record.get("to", record.get("at", 0)) >= start))
    reasons = []
    if cut:
        reasons.append("the perf log ends in a cut line")
    if lost:
        reasons.append(f"the perf log lost {lost} records in the window")
    if not playing:
        reasons.append("no playing frames in the window")
    if len(ticks) < 2:
        reasons.append("fewer than two clock ticks in the window: game hours are not recorded")
    unpictured = sum(1 for frame in playing if not isinstance(frame.get("pictures"), int))
    if unpictured:
        reasons.append(f"{unpictured} playing frames carry no picture count: new pictures are not recorded")
    painted = [frame for frame in playing if frame.get("paint")]
    pictured = [frame for frame in playing if frame.get("pictures")]
    counts = {
        "frames": len(frames), "playingFrames": len(playing), "gameHours": round(hours_advanced(ticks), 3) if len(ticks) > 1 else None,
        "pictures": None if unpictured else sum(frame["pictures"] for frame in playing),
        "framesWithPicture": len(pictured), "framesWithPaint": len(painted),
        "framesPaintedWithoutPicture": sum(1 for frame in painted if not frame.get("pictures")),
        "widgetPaints": sum(len(frame["paint"]) for frame in painted),
        "requests": sum(1 for record in records if record.get("t") == "q" and not record.get("cache") and inside(record)),
        "longAnimationFrames": sum(1 for record in records if record.get("t") == "loaf" and inside(record)),
        "seeks": len({tick.get("seek") for tick in ticks}) - 1 if ticks else 0,
    }
    intervals = [frame["dt"] for frame in playing if frame.get("dt") is not None]
    wall = {"frameMsP50": rank(intervals, 0.5), "frameMsP95": rank(intervals, 0.95), "frameMsP99": rank(intervals, 0.99),
            "frameMsMax": max(intervals) if intervals else None,
            "paintMs": round(sum(frame.get("paint_ms") or 0 for frame in painted), 3)}
    return counts, wall, reasons
