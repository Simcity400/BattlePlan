"""What the Rust app's source says about steps that its test program cannot take.

METHODS is winit's set_ime_allowed: no window has an input method until a text field asks for one, whatever the keyboard does.
Its caret is then where the app's set_ime_cursor_area puts it.
SCROLLED is winit's rule for what swipe.py does on Wayland: whole notches are lines, everything else is points, upwards and to the
left. However often the seat says what it has (DEVICES: 1 is a pointer, 4 a touch screen), each turn is told once, by the one pointer that winit keeps for a seat.
TOUCHED is egui-winit's on_touch for TOUCHES: every finger, and the first one as the pointer. Those that
the compositor takes away together come in no order from winit, and the newest first from SDL. SWIFT moves of BY pixels, each followed by the way back to the middle, are what a held pointer reports (`grab` and CursorMoved of
crates/app-runtime/src/window.rs)."""
SWIFT, BY = 50, (4, -2)

# The names winit asks a theme for, and the numbers of the same looks in Wayland's cursor-shape-v1.
CURSORS = [
    ("default", 1), ("pointer", 4), ("text", 9), ("grab", 16), ("grabbing", 17), ("move", 13), ("not-allowed", 15), ("crosshair", 8),
    ("wait", 6), ("progress", 5), ("ew-resize", 26), ("ns-resize", 27), ("nesw-resize", 28), ("nwse-resize", 29),
]
TURNED = ["wheel Line 0.0 1.0", "wheel Line 0.0 -1.0", "wheel Line 1.0 0.0", "wheel Line -1.0 0.0"]
SCROLLED = ["wheel Point 0.0 -12.5", "wheel Point -3.25 7.0", "wheel Point 0.0 0.0", "wheel Line 0.0 -1.0", "wheel Line 0.0 2.0", "wheel Line 1.0 0.0"]
DEVICES = [("a touch screen goes", 1), ("it comes again", 5), ("the pointer goes and nothing is left", 0), ("the pointer comes again", 1), ("the touch screen too", 5)]
CAME_AND_WENT = [line for what, there in DEVICES for line in (f"## {what}", *["wheel Line 0.0 -1.0"] * (there & 1))]
TOUCHES = [
    (0, "down", 100.5, 50.25), (0, "moved", 120, 60), (1, "down", 130, 60), (1, "moved", 200, 90), (0, "moved", 110, 70), (0, "up"), (1, "moved", 210, 95),
    (1, "up"), (0, "down", 7, 9), (0, "up"), (0, "down", 20, 30), (1, "down", 40, 50), (0, "lost"),
]
NO_KEYS = "ctrl=false shift=false alt=false"
TOUCHED = f"""finger 1 Start 100.50 50.25
moved 100.50 50.25
button Primary pressed=true 100.50 50.25 {NO_KEYS}
finger 1 Move 120.00 60.00
moved 120.00 60.00
finger 2 Start 130.00 60.00
finger 2 Move 200.00 90.00
finger 1 Move 110.00 70.00
moved 110.00 70.00
finger 1 End 110.00 70.00
button Primary pressed=false 110.00 70.00 {NO_KEYS}
left
finger 2 Move 210.00 95.00
moved 210.00 95.00
finger 2 End 210.00 95.00
button Primary pressed=false 210.00 95.00 {NO_KEYS}
left
finger 1 Start 7.00 9.00
moved 7.00 9.00
button Primary pressed=true 7.00 9.00 {NO_KEYS}
finger 1 End 7.00 9.00
button Primary pressed=false 7.00 9.00 {NO_KEYS}
left
finger 1 Start 20.00 30.00
moved 20.00 30.00
button Primary pressed=true 20.00 30.00 {NO_KEYS}
finger 2 Start 40.00 50.00
finger 2 Cancel 40.00 50.00
finger 1 Cancel 20.00 30.00
left""".splitlines()

METHODS = """a window opens: no -
it is shown: no -
a text field asks: at 10,12 2x20 -
its caret moves: at 50,30 3x21 -
what a method holds is thrown away: at 50,30 3x21 -
it lets go: no -
another window opens: no no
and is shown: no no
it wants to be looked at: no no
a text field in it asks: no at 10,12 2x20
the first one comes to the front: no at 10,12 2x20
a text field in it asks too: at 10,12 2x20 at 10,12 2x20
the other lets go: at 10,12 2x20 no
the other comes to the front: at 10,12 2x20 no
the first is put away: at 10,12 2x20 no
the other is closed: at 10,12 2x20 -
the first lets go: no -""".splitlines()
