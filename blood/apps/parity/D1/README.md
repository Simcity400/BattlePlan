# Comparing `draw` with the Rust app

`rust/` is the Rust side: a program that asks `scene-style`, `scene-marks`, `scene-controls`, `scene-text`, `chrome-controls`, `widget-core` and `widget-data` and writes inputs and answers. It is no member of the Cargo workspace, because it goes away with the Rust app.

From a fresh checkout, in its root, with OUTSIDE a folder of your own outside it:

    python tools/blood.py setup                                 the compiler, and the source of HarfBuzz that `glyph` builds
    git worktree add --detach ../blood-D1-reference 19f46a0997  the commit the port started from
    cp -r blood/apps/parity/D1/rust ../blood-D1-reference/crates/draw-reference
    cd ../blood-D1-reference
    python tools/cargo.py --local build --release -p draw-reference
    target/release/draw-reference OUTSIDE/rust                  *.txt, and marks.in, the scripts of the sheets
    cd -
    python tools/blood.py build parity_d1.main -o blood/build/parity_d1
    blood/build/parity_d1 OUTSIDE/rust --out OUTSIDE/blood      reads the inputs of the first folder, writes our *.txt
    python blood/apps/parity/D1/same.py OUTSIDE/rust OUTSIDE/blood
    git worktree remove --force ../blood-D1-reference

`same.py` prints how many lines differ, by kind, with the first of each, and leaves out what `blood/parity/D1.toml` allows. `python tools/blood.py compare D1` does all of this once Z7's exporter has the command `reference draw`: `rust/` lies in `crates/draw-reference` of its branch, `crates/reference` depends on it, and the command calls `draw_reference::write(folder)`.

`make_dump.py` writes `dump.blood`, which prints a value as Rust's `{:?}` does. Run it after a type of `draw.style` changed.

`areas.blood` has no counterpart in Rust: it checks that everything that looks different from one question to the next lies inside the areas a sheet tells, with boxes worked out from marks.wgsl.
