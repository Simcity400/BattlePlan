# 1416. Restyle the running desktop app from the design sources, and rebuild it in place

`design/tokens.json` and `design/family-styles.json` are compiled into `scene-style` by `python tools/design.py generate`, so trying a colour or a size meant a rebuild and a restart. A dev run reads them while the app runs instead, and one command runs that dev run and rebuilds it when code changes:

```
python tools/dev.py app [--recording FILE] [--data DIR] [--theme FILE] [-- battleplan arguments]
```

## Live styles

`battleplan --dev-styles <folder> [--dev-theme <file>]` names the folder holding the two design files and a theme file, the JSON the Themes page exports. A save restyles the running app, the chrome, widgets, menus and hover cards alike, as a theme switch does, about one frame after a 25 ms quiet period that lets an editor finish writing. The run prints how long after the save each restyle came. A file that does not read, or a theme the contrast gate refuses, keeps the last good styles and says why in the notice strip. Neither flag saves anything: the theme file is shown as the chosen theme for this run only.

What follows the files: every key of `family-styles.json`, and in `tokens.json` the theme inputs, colour roles, series and ramps, type scale and its minimum size, space, grid, control density, radius, stroke, focus ring, blur, lens, glass, elevation, motion, spring, followers, and the built-in themes' colours, styles, names, moods and fonts.

What stays as built, named in the notice as needing a rebuild when it changes:

- what the contrast gate measures, because the gate is compiled with its pairings, which `design.py` derives from the family-styles schema, and a live value it did not measure could pass here and be refused by the build: the gate itself, the focus ring's colour, the glass saturation, legible inks and backdrop, each glass surface's tint, flat tint and blur role, and each lens face's fill, edge fill, opacity and inks and the veil's fill and inks;
- `derivation`, which shapes every theme and the contrast setting's range;
- `appearance`, the ranges of settings a user saves, which a live range would let be saved outside what the next build accepts;
- anything that changes a type: a new role, theme, family, key, glass surface or lens face, a stroke's `device` flag, or a different count of series colours or shadow layers.

Code always needs a rebuild.

`design.py` stays the one interpreter of the sources for builds. The generated code keeps each table's design values as data (`FamilyStyles::DESIGN`, `SPACE`, `GRID`, `FOCUS_RING`, `GLASS_SPECS`, `FOLLOWERS`, …) and its `at(scale)` reads them from the installed live design when there is one, with the same arithmetic as before. The families' and followers' readers are generated from the same schema walk as their values. The other token sections are read by `scene_style::live`, which takes what stays as built from the copy of `tokens.json` that `generate` writes into the generated code (`COMPILED_TOKENS`), so the running app and the gate agree. The crate reads that copy rather than the file, so saving `tokens.json` does not make the next code build recompile `scene-style` and everything above it; only `generate` does. A test requires that reading the committed sources gives exactly the compiled design, so the two readers cannot drift apart. Without the flag nothing is installed, and the only cost is one atomic load each time tokens or styles are built. Each reload leaks the design it replaces, its themes' colour lists and any theme text it changed, which a dev session can afford and which lets every caller keep `&'static` themes.

## Rebuild and relaunch

Code cannot be patched into the running app: patching was tried and dropped because it cannot relocate Windows thread-local storage and its builds took minutes. A restart after an incremental build is the fast path instead, about 15 s for `app-shell` (ADR 1001).

`tools/dev.py app` builds `battleplan` through `tools/cargo.py --local`, which holds one local Cargo slot only while it builds, and runs a copy of it with `--dev-styles design` and `--dev-session <scratch>/app/session.json`. It runs a copy because Windows locks a running executable, and two copies take turns so the next build is copied while the app still runs. It watches the repository with change notifications, not a daemon: a save to a design file is left to the app; a save under `crates/` or to the workspace's Cargo files rebuilds. A build that fails prints Cargo's errors and leaves the app running; one that succeeds stops the app and anything it started (a Job object) and starts the new copy. A build that leaves the executable unchanged leaves the app alone. Closing the window ends the command.

`--dev-session <file>` keeps where the run is: the recording, branch and playhead hour, whether it plays, the page, the dashboard scroll, an open widget menu and the map camera. The app writes the file when that changes, at most once a second while playing, and a run started without a recording opens there: the recording, branch, hour and camera through the same launch path as `--recording --branch --hour --camera`, then the page and playing once the recording is open. The widget menu opens once its widget has read its data, because the menu's rows come from that data and a widget scrolled out of view reads none; the scroll is set after the menu, or after 5 s without it. Whatever does not hold within 30 s is named as not restored. The dashboard page is the one the saved pages already hold. The command ends the old app rather than asking it to close, so a close dialog cannot hold up a relaunch; the campaign notes the app saves on a normal close are therefore not what it reopens from. A drilled widget reopens at its root. Without `--data` the app uses the user's own settings and pages, as an installed BattlePlan does.

[Live design](../../crates/scene-style/src/live.rs) · [Watcher](../../crates/app-shell/src/dev_styles.rs) · [Session](../../crates/app-shell/src/dev_session.rs) · [Edit loop](../../tools/local/app_loop.py) · [Generator](../../tools/design.py)
