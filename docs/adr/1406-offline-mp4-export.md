# 1406. Offline MP4 video export

Offline, deterministic MP4 export of map and dashboard videos through one shared video sink, and how dashboard widgets move between recorded hours during export.

## Offline deterministic MP4 video export

BattlePlan exports smooth, constant-frame-rate MP4 videos offline rather than screen-capturing live playback, so slow GPUs, high speeds, and background work never drop frames or show half-loaded assets.

### Encoding and safe file publication

1. **Shared `VideoSink` (`crates/video-export`).** Both map and dashboard exports feed opaque sRGB RGBA8 frames (and optional 44,100 Hz stereo PCM) into one `VideoSink` abstraction. Dimensions must be even (required by H.264 `yuv420p`) and are validated against GPU and encoder limits with named refusals rather than arbitrary caps.
2. **Windows Media Foundation + system FFmpeg.** On Windows, `MfSink` delay-loads `mfplat.dll` and `mfreadwrite.dll` via `LoadLibraryW` + `GetProcAddress` so Windows N editions launch cleanly and return a named refusal when the Media Feature Pack is absent. It converts RGBA8 to BT.709 limited-range NV12, negotiates `MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS` with automatic software MFT fallback, and sets `MF_MPEG4SINK_MOOV_BEFORE_MDAT` for fast-start playback. `FfmpegSink` locates `ffmpeg` from Settings or `PATH`, pipes raw video on stdin while writing optional stereo PCM to a sibling temporary file, remuxes audio with `-c:v copy -c:a aac -movflags +faststart` (avoiding dual-pipe deadlocks), drains stderr on a dedicated thread, and binds the child to a Windows Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. No runtime binary downloads are performed.
3. **Staged publication and close guard.** Long exports never hold a `replay_settings::exit::EXIT` receipt during rendering. Frames are encoded to a sibling staged path with an explicit MP4 container; closing BattlePlan while an export runs prompts via `Leaving` ("Keep exporting" vs. "Cancel export and close"). On completion, finalization acquires an `EXIT` receipt only for atomic staged replacement (`Receipt::replace_staged`), preserving any prior file on cancel or error. On render-side failure after frames have been written, the sink is finalized first; only when a valid playable MP4 prefix exists does the UI offer "Save partial through [date]" via `Receipt::publish_distinct` to a non-clobbering filename.

### Deterministic timeline, map rendering, and offline audio

4. **Shared frame schedule.** Every export builds a deterministic `FrameSchedule` from `dashboard_query::timeline::resolve` (actual recorded stretches, load joins, and unheld gaps). Linear mode draws an explicit dated gap card over unheld hours; opt-in gap skipping inserts a fixed-duration dated cut card (counted in output duration, visible even when the corner date stamp is off). High-speed linear frames scan the full traversed interval so short gaps and loads always reset visual continuity. Multi-track comparison pages advance on one clock and skip an interval only when every advancing visible track lacks coverage.
5. **Private isolation.** Offline map exports allocate a private playhead (`playhead_host::open_private`) and private source lease so they never move or disturb the live map playhead. Camera placement (`Camera::placement()`), map options, and proportional `ui_scale` are frozen at export start; static crops project through that placement without post-scaling blur. The desktop app's map export takes the live map's options (map mode, followed country, fog) with its camera when the export opens, so the exported map draws the same layers the map shows; the command line takes fog from settings and campaign notes. An exported frame is the map surface only: the game's map-mode picker is hidden, and the viewer's own chrome (the loading and diagnostics plate, the on-map HUD) is not drawn. Unverified-content banners are preserved even when interactive diagnostics and popups are hidden. Quiet unchanged hours resubmit the previous RGBA buffer at constant frame rate.
6. **Offline audio.** Map exports with audio enabled drive `viewer_audio::OfflineMixer` (a private `Engine` with synchronous WAV/OGG decoding and a 1,024-frame callback accumulator) to emit exact cumulative 44,100 Hz stereo PCM per video frame without opening an OS audio device. Audio defaults ON near real-time speeds and OFF on fast timelapses, and remains user-toggleable. This is the standalone viewer's export. The desktop app's map export does not mix map audio: its map's sound plays live, and no exported frame feeds the offline mixer. The dialog holds its Map Audio switch off with that reason on hover, and the command line refuses `--audio` by the same name.

[Video export crate](../../crates/video-export/src/lib.rs) · [Staged exit publication](../../crates/replay-settings/src/exit.rs) · [Offline audio mixer](../../crates/viewer-audio/src/offline.rs)

## Export for creators

1. **Shapes and sizes.** The Size group's four shapes (View, 16:9, 9:16, 1:1) list only their own sizes, 2160p in each. The size cap is 3840 × 2160; larger sizes are refused by name (`TOO_LARGE`). A job opens as a normal video: 16:9 1080p60 High for every target, pages at Viewport, From–To on the shell timeline's visible span, and a speed of ⌈span ÷ 60 s⌉ game hours a second (at least one), recomputed from From–To until the user types a speed.
2. **Interface Scale.** Auto is the output's short side ÷ 1080, so a 2160p frame has 1080p's proportions with finer terrain. Steps (75, 125, 150, 200 %) multiply Auto. The map interface draws at that scale through the viewer's own interface scale, clamped to the game's 50–300 %, and a step past 300 % is held for map exports. The export sets the scale explicitly, so an exported file never depends on the monitor.
3. **Scripted Move.** Framings ease by smoothstep in game time, the centre linear in the eased value and the height in log space, holding before the first framing and after the last. A Start Equals End loop eases the camera back to its first framing over its last second; the date jumps back at the seam and no data is blended.
4. **Follow (a map visual).** A front is the land-adjacent province pairs held by the country and any country it is at war with; outside a front Follow frames Territory, the largest set of the country's provinces joined by land links only (strait crossings and islands never join it). An hour the follow cannot see holds the last framing (the first, before the target is first seen) and names the reason over the held stretch; units follow the same rule. Follow's camera is smoothed for display; recorded figures are untouched. Province adjacency and bounds come from the recording's own content facts (`map/definition.csv`, `provinces.bmp`, `adjacencies.csv`), so no format change is needed. A country is its canonical slot at each hour (through `CountryLinks`), so a tag change or a civil-war split keeps following the same holder; a war counts at an hour when its `WarRelations` row is present and not cancelled. A unit is a division's province, or an army's divisions (an army group's through its armies); an army that is gone is held as Dissolved and one with no divisions as empty, each with its date. The camera fits the target's ground box plus 12 % on the tilted view, then the Follow zoom multiplies its height within the game's camera limits.
5. **Size Limit planner.** A pure function in `video-export` (`size_plan`): 1 MB = 10⁶ bytes, the budget is limit × 8 × 0.95 less the audio, capped at the Quality's own rate, and the ladder 2160p60 → 540p30 takes the highest step at Good. A video retry at R₂ = min(R × limit × 0.95 ÷ size₁, R_bound) is bounded so its worst case fits. The thresholds (`GOOD_AT` 1.0, `FAIR_AT` 0.5) and the GIF palette model (bytes in proportion to bits per palette index) are first guesses to be tuned from probes. Until the planner drives the encoder a limit is refused by name rather than ignored.
6. **Loops.** GIF frames take the Quality's palette (Standard 64, High 128, Maximum 256 colours, halving to 16), NeuQuant-quantised per frame and Floyd–Steinberg dithered except at 16 colours, with delays in hundredths (15 fps alternates 7, 7, 6) and infinite repeat. Ping-pong draws the range forward at twice the speed and plays it back without repeating the seam frame. WebP loops go through libwebp's animation encoder (`webp-animation` over `libwebp-sys2`), lossy at the Quality's level (60, 75 or 90) or at a per-frame byte budget (`target_size`) under a size limit. A loop's frames are held in memory, so the one retry after a missed limit re-encodes without drawing again: WebP at the budget scaled by the overshoot, GIF one loop size down (its frames area-averaged to it) or, at the last size, one palette down; a GIF that still misses stops and names its limit, format and size.
7. **libwebp under clang-cl.** libwebp compiles its SSE4.1 kernels in `*_sse41.c` and calls them only after a runtime CPU check. Under MSVC it enables those files from `_MSC_VER`, which clang-cl (the cross toolchain) also defines without enabling the instructions, so they fail to compile. The vendored `cc` adds `-msse4.1` for clang-cl to exactly those files of `libwebp-sys`/`libwebp-sys2`. A target-wide `CFLAGS` would let the compiler emit SSE4.1 anywhere in every C crate and break CPUs without it; this keeps the rest of libwebp, and every other crate, at the baseline instruction set.

## Widget Export Motion (Ease-After-Change)

### Status

Superseded by [1415](1415-ranked-motion-and-eased-bars.md), which moves rows and bars on one rule live and in export.

### Context

Offline video export steps dashboard widgets and whole pages at a constant frame rate (30 or 60 fps) across recorded campaign hours. Live dashboard widgets project strictly from a bounded view at the current hour `H` (`docs/adr/1402-dashboard-family-architecture.md`) and never read future hours (`H + 1`).

During live playback, only row rank positions glide (`bars` and `table`), and `glideDurationForSpeed` disables gliding above 168 hours/second. For video exports, viewers expect smooth bar and meter motion between recorded hours without inventing unrecorded values or breaking the bounded-view contract.

### Decision

1. **Ease-after-change (`prev -> H`) on a single opt-in `LaneBinding.motion` mechanism.**
   - Live playback leaves `binding.motion` unset, preserving live defaults and playback cost unchanged.
   - Offline export provides `binding.motion = { easeValues: true, glideDurationMs, nowMs, speed }` driven by the export frame's deterministic virtual clock (`frameIndex * 1000 / fps`).
   - `glideDurationForSpeed` honors `overrideMs` when supplied so export is not constrained by the live 168 h/s cutoff.

2. **Animated geometry vs. honest recorded figures.**
   - **Bars (`bars`)** ease drawn bar widths/lengths and row rank positions from the previously rendered hour (`before`) to the current hour `H` using cubic ease-out.
   - **Meters (`meters`)** ease drawn track and threshold fill fractions from `before` to `H`.
   - **Tables (`table`)** glide rank-reordered rows using the supplied `glideDurationMs`.
   - **Numeric labels and readouts always show the exact recorded value at `H`.** At high speeds, the drawn bar or meter trails its printed label by up to `glideDurationMs`.
   - **The remaining families (`time-chart`, `timeline`, `matrix`, `cards`, `flow`, `tree`, `deck`) step on recorded hours** without geometric interpolation.

3. **Strict snap boundaries.**
   - Any transition to or from a missing value (`notRecorded` or `notApplicable`), any newly appearing row, and any continuity discontinuity (seek, load boundary, unrecorded gap card, or skip-cut card) snaps immediately to `H` without easing.
   - Zero future reads are introduced; `BoundedReadView` and `check-future-reads.mjs` remain unchanged.

### Consequences

- Widget and page exports remain 100% faithful to recorded campaign hours and preserve the bounded-view invariant.
- Bars and meters move smoothly across sub-hour frames at 30 and 60 fps while keeping numeric figures exact.
- Live playback incurs zero extra work because `binding.motion` is absent outside export presentation mode.
