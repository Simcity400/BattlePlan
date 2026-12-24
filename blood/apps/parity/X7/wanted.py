"""What the Rust app's source says about steps that its test program cannot take.

METHODS is winit's set_ime_allowed: no window has an input method until a text field asks for one, whatever the keyboard does.
SCROLLED is winit's rule for what swipe.py does on Wayland: whole notches are lines, everything else is points, upwards and to the
left. SWIFT moves of BY pixels, each followed by the way back to the middle, are what a held pointer reports (`grab` and CursorMoved of
crates/app-runtime/src/window.rs)."""
SWIFT, BY = 50, (4, -2)

# The names winit asks a theme for, and the numbers of the same looks in Wayland's cursor-shape-v1.
CURSORS = [
    ("default", 1), ("pointer", 4), ("text", 9), ("grab", 16), ("grabbing", 17), ("move", 13), ("not-allowed", 15), ("crosshair", 8),
    ("wait", 6), ("progress", 5), ("ew-resize", 26), ("ns-resize", 27), ("nesw-resize", 28), ("nwse-resize", 29),
]
TURNED = ["wheel Line 0.0 1.0", "wheel Line 0.0 -1.0", "wheel Line 1.0 0.0", "wheel Line -1.0 0.0"]
SCROLLED = ["wheel Point 0.0 -12.5", "wheel Point -3.25 7.0", "wheel Point 0.0 0.0", "wheel Line 0.0 -1.0", "wheel Line 0.0 2.0", "wheel Line 1.0 0.0"]

METHODS = """a window opens: no -
it is shown: no -
a text field asks: yes -
its caret moves: yes -
it lets go: no -
another window opens: no no
and is shown: no no
a text field in it asks: no yes
the first one comes to the front: no yes
a text field in it asks too: yes yes
the other lets go: yes no
the other is closed: yes -
the first lets go: no -""".splitlines()
