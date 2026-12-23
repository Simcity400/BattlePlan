# Comparing `draw` with the Rust app

`rust/` is the Rust side: a program that asks `scene-style`, `scene-marks`, `scene-controls`, `scene-text`, `widget-core` and `widget-data` and writes inputs and answers. It is no member of the Cargo workspace. To build it, copy it to `crates/draw-reference` of a throwaway worktree at the reference commit and run `python tools/cargo.py --local build --release -p draw-reference`.

    draw-reference FOLDER                       writes *.txt, and marks.in, the scripts of the 400 sheets
    parity_d1 FOLDER --out OUT                      reads the inputs of FOLDER and writes our *.txt to OUT
    python same.py FOLDER OUT                   how many lines differ, by kind, with the first of each

`make_dump.py` writes `dump.blood`, which prints a value as Rust's `{:?}` does. Run it after a type of `draw.style` changed.
