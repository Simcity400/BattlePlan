# 1416. Restyle the running desktop app from the design sources, and rebuild it in place

`design/tokens.json` and `design/family-styles.json` are compiled into `pkg/draw/style` by `python tools/design.py generate`, so trying a colour or a size meant a rebuild and a restart. A dev run reads them while the app runs instead, and one command runs that dev run and rebuilds it when code changes:

```
python tools/dev.py app [--recording FILE] [--data DIR] [--theme FILE] [-- battleplan arguments]
```

## Live styles

`battleplan --dev-styles <folder> [--dev-theme <file>]` names the folder holding the two design files and a theme file, the JSON the Themes page exports. A save restyles the running app, the chrome, widgets, menus and hover cards alike, as a theme switch does, about one frame after a 25 ms quiet period that lets an editor finish writing. The run prints how long after the save each restyle came. A file that does not read, or design files whose own dark or light theme fails the contrast gate, keeps the last good styles and says why in the notice strip. The gate judges only the built-in themes: a theme file, like every theme a user makes or imports, is drawn in the colours, glass and opacity it sets. Neither flag saves anything: the theme file is shown as the chosen theme for this run only.

What follows the files: every key of `family-styles.json`—including boolean visibility flags (`bool` schema kind) and layout keyword enums for widget frame chrome (`showIcon`, `showHeaderRule`, `showLivePulse`, `showRestingChipPlate`, `controlsOrder`), bars (`valuePlacement`, `showRankCues`, `showRowRules`, `showBaseline`), tables (`showBehindBars`, `showDividers`, `showHeadRule`, `showRankCues`), time charts (`showGrid`, `showEndDots`, `showEndLabels`), and shell chrome (`showSideBrandTile`, `showSideRule`, `showMenuSeparators`, `showTimelineStrip`, `tooltipAlign`)—and in `tokens.json` the theme inputs, colour roles, series and ramps, type scale and its minimum size, space, grid, control density, radius, stroke, focus ring, blur, lens, glass, elevation, motion, spring, followers, and the built-in themes' colours, styles, names, moods and fonts.

What stays as built, named in the notice as needing a rebuild when it changes:

- what the contrast gate measures, because the gate is compiled with its pairings, which `design.py` derives from the family-styles schema, and a live value it did not measure could pass here and be refused by the build: the gate itself, the focus ring's colour, the glass saturation, legible inks and backdrop, each glass surface's tint, flat tint and blur role, and each lens face's fill, edge fill, opacity and inks and the veil's fill and inks;
- `derivation`, which shapes every theme and the contrast setting's range;
- `appearance`, the ranges of settings a user saves, which a live range would let be saved outside what the next build accepts;
- anything that changes a type: a new role, theme, family, key, glass surface or lens face, a stroke's `device` flag, or a different count of series colours or shadow layers.

Code always needs a rebuild.

[design.py](../../tools/design.py) stays the one interpreter of the sources for builds, writing Blood modules into `pkg/draw/style/` via [design_blood.py](../../tools/design_blood.py). The generated code keeps each table's design values as data and reads from the live design when `--dev-styles` is active, with the same arithmetic. Unit tests in [style_tests.blood](../../pkg/draw/style/style_tests.blood) verify that reading the committed JSON sources matches the compiled design so the two paths cannot drift apart.

## Rebuild and relaunch

`tools/local/app_loop.py` watches `pkg/`, `apps/battleplan/`, `design/tokens.json`, `design/family-styles.json`, `workspace.blood`, and `package.lock`:

- Saving `design/tokens.json` or `design/family-styles.json` triggers a live restyle inside the running app without rebuilding.
- Saving Blood source files rebuilds via `python tools/blood.py build battleplan --dev` into `build/dev/`, stages the executable beside its required runtime libraries (`dxcompiler.dll`, `dxil.dll`, `SDL3.dll`, `wgpu_native.dll` on Windows), stops the previous instance, and launches the new copy.
- A build that fails prints the compiler's errors and leaves the running app alone. Closing the window ends the loop.

`--dev-session <file>` keeps where the run is: the recording, branch and playhead hour, whether it plays, the page, the dashboard scroll, an open widget menu and the map camera. The app writes the file when that changes, at most once a second while playing, and a run started without a recording reopens there. Without `--data` the app uses the user's own settings and pages, as an installed BattlePlan does.

## One headless shot

An agent cannot use the interactive loop: it opens a window, runs until stopped and returns no picture. `python tools/dev.py shot [--script FILE] [--out DIR] [--scheme dark|light|both] [--recording NAME]` builds `battleplan` with `--dev`, stages a copy, runs it once with `--headless --script`, and exits with the app's exit code. The script's `{"shot": NAME}` steps, the end picture and the end snapshot (the accessibility tree and each widget's state) land in one picture folder inside scratch. Each run uses its own staged folder, fresh settings and redirected profile, all deleted afterwards, so concurrent runs from several worktrees share nothing and never touch user data; the recording is a scratch copy checked unchanged afterwards. A headless run follows `{"system-dark": BOOL}`, and `--scheme both` runs the script once in each scheme.

## Style discipline

Visual constants come from `design/tokens.json` and `design/family-styles.json`, compiled into `pkg/draw/style`, rather than hard-coded literals scattered through painters. Non-visual domain constants (calendar formats, text formatting rules, job limits, game tooltip offsets) live with their domain packages.

[Live design](../../pkg/draw/style/live.blood) · [Edit loop](../../tools/local/app_loop.py) · [Generator](../../tools/design.py) · [Blood style generator](../../tools/design_blood.py)
