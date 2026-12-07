# 1416. Restyle the running desktop app from the design sources

`design/tokens.json` and `design/family-styles.json` are compiled into `scene-style` by `python tools/design.py generate`, so trying a colour or a size meant a rebuild and a restart. A dev run reads them while the app runs instead:

```
cargo run --release -p app-shell --bin battleplan -- --dev-styles design [--dev-theme my-theme.json]
```

`--dev-styles` names the folder holding the two design files and `--dev-theme` a theme file, the JSON the Themes page exports. A save restyles the running app, the chrome, widgets, menus and hover cards alike, as a theme switch does, about one frame after a 25 ms quiet period that lets an editor finish writing. The run prints how long after the save each restyle came. A file that does not read, or a theme the contrast gate refuses, keeps the last good styles and says why in the notice strip. Neither flag saves anything: the theme file is shown as the chosen theme for this run only.

What follows the files: the theme inputs, colour roles, series and ramps, type scale, space, radius, stroke, blur, elevation, motion and the built-in themes' colours and styles in `tokens.json`, and every key of `family-styles.json`. The rest of `tokens.json` (glass, lens, gate, focus ring, grid, control density, followers, appearance settings) stays as built; a change there is named in the notice as needing a rebuild, as is a new role, theme, family or key, a theme's name, mood or fonts, a stroke's `device` flag, or a different count of series colours or shadow layers. Code always needs a rebuild.

`design.py` stays the one interpreter of the sources for builds. The generated code keeps each table's design values as data (`FamilyStyles::DESIGN`, `SPACE`, `TYPE_SPECS`, `ELEVATIONS`, …) and its `at(scale)` reads them from the installed live design when there is one, with the same arithmetic as before. The families' reader is generated from the same schema walk as their values. The token sections are read by `scene_style::live`, and a test requires that reading the committed sources gives exactly the compiled design, so the two readers cannot drift apart. Without the flag nothing is installed, and the only cost is one atomic load each time tokens or styles are built. Each reload leaks the design it replaces and its themes' colour lists, which a dev session can afford and which lets every caller keep `&'static` themes; a theme's text keeps its compiled strings, so a reload makes none.

[Live design](../../crates/scene-style/src/live.rs) · [Watcher](../../crates/app-shell/src/dev_styles.rs) · [Generator](../../tools/design.py)
