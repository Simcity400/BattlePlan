# 1408. Paused dashboard maps

How a paused dashboard map widget stops drawing ambient animation, and how its asynchronous answers wake it and publish its overlay state.

## Freeze ambient animation on paused dashboard map widgets

Status: Accepted · Date: 2026-11-27

### Context

When playback is paused in the game, ambient motion continues: water and rivers ripple, supply trains, convoys and aircraft move along their routes, unit and building models play idle/combat animations, and time-driven map shaders tick. Pull request #1177 let a paused, untouched map stop requesting frames when nothing visible moves, while keeping that ambient animation alive whenever animated surfaces, actors or arrivals are visible.

Dashboard pages embed map widgets beside tables, charts and timelines. Most widgets show a coast, river, border or rail corridor, so keeping ambient animation alive while paused keeps the desktop app drawing frames continuously on a paused dashboard page—around 25 frames per second on a weak machine—even when the user is simply reading numbers on the page.

### Decision

When playback is paused and a surface is a **dashboard map widget** (`Viewer.dashboard_map`), treat ambient animation as still:

1. **One scheduling decision, keyed on surface kind.**
   - `Viewer::paused_motion` classifies a paused non-export surface as live on full-map surfaces (`PausedMotion::Live`) and held on dashboard map widgets (`PausedMotion::Held`).
   - While `PausedMotion::Held`:
     - The surface holds its ambient presentation clock at the phase of the moment it paused, so water, rivers, supply trains, convoys, aircraft, animated models, particles, strike effects, animated cursors and clock-driven shaders stay at that exact frame across any redraws triggered by hover, selection, seeking, or an untimed picture export of that paused widget.
     - `Scene::track_paused_motion` disables paused ambient-motion tracking (`surface_motion` queries, time-reading shader motion checks, and animated-actor checks), `schedule_after_render` schedules no delayed arrival wakeup for trains or convoys, and the audio owner suppresses ambient repaint wakes.
   - When playback resumes (`playing == true`), the ambient clock resumes continuously from its held phase without skipping across the paused duration.

2. **Finite transitions and interactivity still wake immediately.**
   - A paused dashboard map widget still wakes at once on play, seek, camera input, hover/selection, visible data or settings changes, and every finite transition that must finish (loading, pipeline builds, snow/mud transitions, railway and country-name fades, day/night light blends, selected movement arrows, floating map text, and counter/placement settling).
   - Finite transitions inside `Scene` advance on the live presentation clock (`Request.transition_time`) rather than the held ambient clock, so they converge and return the widget to zero frames per second.

3. **Non-widget surfaces and live export paths stay unchanged.**
   - The full map page, pop-out map window, standalone viewer, timed and video exports (`capture.time == Some(_)`), full-map exports, and untimed exports of playing widgets are unaffected and keep advancing live exactly as in #1177.
   - An untimed picture export (`capture.time == None`) of a paused dashboard map widget exports the widget's held frame so the saved image matches what is on screen and exporting never jumps the paused widget or resets its settled scene history.
   - Recorded facts and numbers are unaffected.

4. **Debug visibility.**
   - When diagnostics are enabled on a paused dashboard map widget, `Viewer::diagnostics_ui` notes `Ambient animation: held while paused`.

### Alternatives rejected

- **Keep ambient animation running on paused dashboard widgets.** Costs continuous GPU and CPU work on an idle dashboard page.
- **Throttle paused dashboard widgets to a lower frame rate (e.g. 5 fps).** Still wakes the GPU and CPU indefinitely on an untouched page and adds a second scheduling path with timer state.
- **Freeze ambient animation on the full map too.** The full map page is meant to feel alive like the paused game when inspecting a campaign.

### Consequences

- A paused, untouched dashboard page draws zero map frames once loading and finite transitions settle.
- On a paused dashboard map widget, water, rivers, trains, convoys and animated models stand still as a deliberate visual departure from the game until the user plays again; the full map page keeps them moving.

### Picture comparisons

Two exports of the same settled, paused map frame on one device differed by one red level at one pixel. The submitted buffer hashes and ordered draw lists matched, including pipelines, bound resources and instance ranges. The [acceptance picture comparator](../../ui/e2e/compare.mjs) therefore accepts a difference of at most one level per RGBA channel in a native map export when every neighbouring pixel, including diagonals, matches. It reports how many pixels it tolerated. Larger changes and connected regions fail the comparison.

## Typed async publication for paused map wake and atomic overlay state

Status: Accepted · Date: 2026-11-28

### Context

After ADR 1408 froze ambient animation on paused dashboard map widgets, a paused widget stops requesting frames once settled. Two defects surfaced when a paused map sought to a new hour or switched map modes:

1. **Silent background completion.** Map layers, the overlay worker, row views, engagement history folding, combat windows and worker-pool jobs finish asynchronously off the UI thread. Without a wake when an answer lands, a paused map could draw the old picture, fail to advance `rendered_sequence` (leaving the dashboard widget stuck in `loading = true` after drawing the new hour), or stall on a mode switch whose overlay was still building or refused.
2. **Split overlay bookkeeping and idle churn.** The overlay worker wrote layout, answered stamp, failure flag, loading notes and missed tables across separate fields of `Held`. A consumer could observe mixed state across a refusal or mode change, and a refused overlay (such as a mode lacking recorded tables) either kept requesting frames or failed to settle.

Manually calling a global counter at every worker exit site is fragile: any new producer or new error branch that forgets to signal silently recreates the paused-map stall.

### Decision

1. **Enforce async landing by construction in `viewer_runtime::landed`.**
   - `Landed<T>` has a private inner field and no public constructor. It is created only by receiving from a `landed::channel` or reading from `Published<T>` / `PublishedKeyed<K, V>`, whose writes atomically advance a single process-wide `LANDED` counter. `PublishedHour` advances `LANDED` only when the stored hour changes.
   - `Fed<P>`, `Reads<K, T>`, `Rebuilt`, `Whole`, `ShownVision`, `Combat`, `Overlay`, `History`, and the async fields of `side::Products` and `side::LayIns` carry `Landed<T>` or publish through `Published` / `PublishedKeyed`. `WorkerPool::try_submit` requires an explicit wake closure.
   - `PublishedKeyed<K, V>::take` preserves the last published key, so idle workers re-answering unchanged data or repeating an identical refusal produce zero `LANDED` increments.
   - `SideThread` rests at a 16 ms interval (`REST`) when paused, settled, and nothing changed (`rests`), waking the UI via its injected wake closure only when a new ask, unsettled layer state, or a `LANDED` / view-demand change requires a turn. Identical live asks do not bump `ask.serial` or wake `SideThread`.
   - `Viewer::picture_whole` checks both `side.mode_on_screen() == Some(&self.map_mode)` and `overlay_view.matches_mode(&self.map_mode)` (unless the overlay is not coming because vision, side, or overlay refused). Live asks are issued once at the end of `map_with_state` (`ask_live`) so the side thread receives the current frame's camera, mode and overlay view.

2. **Collapse overlay state into one atomic published `Answer` and watch pending engagement hours.**
   - `overlay::Held` replaces its split layout, failure, loading and missed fields with one `PublishedKeyed<(u64, OutcomeKey), Answer>` and one `Published<Option<Built>>` (written only when `(generation, tabled_count, stands, perspective)` changes).
   - `Overlay` maintains a single `OverlayState` (`Ready` or `Refused`) updated atomically by `apply_answer`. Only `Outcome::Laid { made: Some(_), .. }` exits `Refused` (or a changed input clears `Refused` and resets `held.answer` so a repeated refusal on the new input still advances `LANDED`), and `Overlay::hour()` returns `None` while `Refused`, preventing split ready/refused views.
   - `History` (`viewer-engagements`) encapsulates `Branches`, records any pending `(branch, hour)` lookup, and advances `LANDED` through `Published<u64>::inc` only when folding crosses a pending hour.

3. **Honest limit.**
   - A future `Layer` that spawns a raw `std::thread::spawn` and writes its output solely to `gpu.scene` inside `Layer::upload` without passing a value through `Fed`, `Rebuilt`, `Whole`, `views`, `side::Products`, or `side::LayIns` is outside what `Landed<T>` catches at compile time. Closing that last surface would require wrapping `viewer_world::scene::Scene` setter inputs, which is intentionally left out to avoid coupling `viewer-world` to runtime wake tokens.

### Alternatives rejected

- **Manual `landed::bump()` calls plus a text-search CI check.** Easy to miss on error/refusal branches and enforces convention by regex rather than Rust's type system.
- **Keep polling `request_repaint_after(16 ms)` whenever anything might be pending.** Keeps the UI awake indefinitely on refused overlays or idle paused dashboards.

### Consequences

- Any async product routed into `side::Products`, `side::LayIns`, `Fed`, `Reads`, `Rebuilt`, `Whole`, `ShownVision`, `Combat`, `Overlay`, `History`, or `WorkerPool` cannot reach the paused map without advancing `LANDED` or invoking its wake callback.
- Paused dashboard maps settle to zero drawn frames and low idle CPU cycles on both drawn and refused modes, while waking promptly on seeks, mode switches, and late background answers.
