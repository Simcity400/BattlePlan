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

## What the scripts of the sheets hold

`rust/src/marks.rs` writes the lines of `marks.in`, and both sides obey them.

| Sheets | What they do |
|---|---|
| 1 to 400 | builds as widgets make them, a third of them with mistakes, a third with numbers that fade; then time, moves and clips, and picks before and after something moved without a build |
| 501 to 560 | rows that lie on one another and leave slowly, and what can be hit among them |
| 601 to 640 | numbers that change again before and after they have come to rest |
| 9001 to 9003 | more slots and clips than there is room for |
| 9004 | the one pick that differs on purpose: lines `ridden` |

- Where numbers fade, the records that become free in one step do so in the order of a Rust hash map. So those sheets compare what is drawn, not where the records lie.
- A slot that another one rides on is moved only in sheet 9004, because the Rust scene misses that move until the next build.
- Marks and slots are compared as they lie in memory, not field by field.
- `areas.blood` has no counterpart in Rust, whose answer to a line `areas` is always the same: nothing that looks different lies outside the areas our sheet tells, and asking again right away finds none. The boxes it checks with come from the text of marks.wgsl.
- NaN is written as one number, and rounded boxes without the sign of 0: Rust leaves both open.
