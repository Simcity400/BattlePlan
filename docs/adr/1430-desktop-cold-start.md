# 1430. Open the recording while the graphics driver starts

Opening the graphics device takes much of a cold start. Waiting for it before finding the recording makes the player pay for both in turn. Showing a bare window earlier saves the player no time.

## Decision

Set up the driver's environment before starting other threads. A driver can read it as soon as the graphics library loads. Prepare the campaign and the window while the device opens. Take the first useful picture when both sides are ready.

Three things can shorten the driver's work on the next start. `gpu-startup.json` identifies the driver, `pipelines.bin` holds compiled pipelines and `driver-shaders` belongs to the driver. A different display or driver can make a saved choice wrong. Discard a choice that no longer fits and let the system find the card again.

Read the Archive from the recordings. A file can be replaced while BattlePlan is closed, even by one of the same size. A separate list of campaigns goes stale and breaks [ADR 1458](1458-one-recording-file.md).

## Checks

Time a start through the last widget the player asked for. The [journey](1444-desktop-performance-gate.md) measures that wait with an empty data folder. The [startup benchmark](../../tools/local/startup_bench.py) checks the median time to the first frame and the widgets in a headless run. It reads this limit.

```toml
[cold-start-benchmark]
relaunch_ms = 400
```

[Graphics startup](../../pkg/app/start/graphics.blood) · [Archive](../../pkg/app/turn/library.blood)
