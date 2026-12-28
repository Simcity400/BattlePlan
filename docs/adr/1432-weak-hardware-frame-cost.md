# 1432. Keep the hour exact on a slower computer

Moving a time label ahead of the picture makes a fast drag look smooth. It also puts armies on the wrong side of a battle and lets a player pick a unit that has moved.

## Decision

Read the input when there is room for the next picture. Use its hour for the picture, the marks the pointer can hit and the values behind them. An export preview has the same rule. Show a missing reading or a wait as such. Never give an old picture a new date.

Reuse work whose inputs still match. A camera move changes the place of the labels even at the same hour. A country change can alter visibility with the same camera. Check both when deciding what to draw again.

Choose work by the processors the process can use. Check a release build on integrated graphics and with four threads. Also report what four times the measured CPU time would cost. That estimate leaves out changes in contention and memory traffic.

## Frame benchmark

The [frame-cost runner](../../tools/local/frame_cost.py) reads these limits. A pass measures sustained playback and stalls. Check the requested and pictured hours separately on the [journey](1444-desktop-performance-gate.md).

```toml
[frame-cost-benchmark]
min_fps = 58.0
cpu_extrapolation_factor = 4.0
max_extrapolated_cpu_p50_ms = 16.67
max_extrapolated_cpu_p99_ms = 25.0
max_stall_ms = 100.0
```

[Turn](../../pkg/app/turn/turn.blood) · [Map hour](../../pkg/map/hour/turn.blood) · [Page](../../pkg/dash/page/page.blood)
