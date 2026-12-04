# 1108. Map icon window pools

Pools of native windows for map icons: slot ownership, admission and growth, and reuse of their layouts across frames.

## Retain map icon windows across owners and frames

The map constructs and registers each pool's windows up front. Its initial capacity is selected by icon type. An owner retains its slot across frames, and a new owner takes the next free slot in round-robin order. The manager erases empty icons before their transform and erases icons outside the viewport. It compacts the live prefix while visiting the original traversal extent. Admitted windows keep their top-left position and are shown when needed. The drawing list follows visible live windows, so an erased window and its items leave the drawing list even if its fade continues.

Pool exhaustion starts growth and leaves the ungranted owner to retry. The recording cannot establish the game worker's completion frame. The viewer uses the first possible completion frame and counts it in `PoolGrowth` diagnostics. It grows by at least the native step and batches all the outstanding requests so a newly presented view with many eligible icons need not repaint once per growth step. New slots go through the same construction and initialization as existing slots. Free slots can still run transitions and finish hiding held items. When other instances are affected by those hides, callers coordinate the same clock, transition and draw phases across them.

A refused update leaves part of the window unknown. The window keeps its pool slot, position and membership, but draws nothing until its unknown state is repaired. A complete update recovers the fields it writes every time. Parts written only under a specific condition recover when that write or its observed transition happens. A structurally invalid call withholds the window until it is rebuilt. Refusals stay with the slot across owners because the next owner inherits the same window state.

[Map icon pool](../../crates/viewer-native-gui/src/native_gui/lifecycle.rs) · [Icon window manager](../../crates/viewer-native-gui/src/icon_windows.rs)

## Reuse admitted map windows without losing their native state

An icon's owner keeps its pool slot until the update pass erases it. Requests use a round-robin cursor. Exhaustion answers without a slot and schedules growth on a later tick. The pool can exhaust on off-screen requests before the admission pass removes them. Released slots retain their window control state for reuse.

The pass updates the windows live at its start. Outside or empty icons are erased, hide their child lists through the native lifecycle, and release ownership. A swap removal does not independently cause the replacement item to run twice. A released window keeps ticking a pending fade so its eventual child hide still reaches the list. Its slot is outside the visible list while that happens. A live admitted icon can remain visible through its own fade and leaves the visible list at the end.

Refusals belong to the window instance while its inputs are unknown. A write clears only the named part it establishes. An update that establishes all unknown calls can clear their refusal. An inapplicable call that requires rebuilding the instance retains its latest reason. An occupied admitted window retains its list position and named refusal, and a released slot carries the same unknown state to its next owner until the required update occurs.

[Window pool fixtures](../../crates/viewer-native-gui/src/native_gui/tests.rs)

## Reuse map icon window layouts across frames

Run the native pool manager for admission, writes and erasure even when an icon family can reuse what it drew. An owner admitted within the viewport pad can move into view between layout passes. Off-screen dirty provinces can retain a window until the rotating cleanup phase visits them. A manager-only pass advances changed windows without laying them out. A subsequent drawn frame lays out any changed window, and visible changes or pending requests can request that frame.

A kept frame reuses settled layouts at new integer origins when only the camera or owner moved. Rebuild a layout when ownership changes, its inputs change, it animates on its own, or a failed frame, changed viewport or grown pool invalidates its history. Compare recorded owner inputs only when they are the update's sole dependency. Keep the last layout time for settled content. Lay out a frame without a clock only when suitable history exists. Reject a frozen dump's new allocation demand.

Skip the manager pass when its owners, viewport and inputs are unchanged, no dirty-window cleanup is due, all visible layouts are complete, and no request or animation needs work. The free slot a future owner receives does not affect its draw. Preserve generation numbers across pool rebuilds. Reuse the same compiled quad allocations for a retained layout and anchor, update their layer rank and shift them to the new origin. Drop paint records for undrawn owners, and batch diagnostics per presentation. Continuity tests subtract movement of the owner's projection before measuring unexpected layout movement.

Use one content-derived GUI viewport for parentless layout, projection and reading. Unsupported or undisclosed hit shapes block input within their reported bounds and never dispatch callbacks. For a supported observer, use the native geometry when available. A zero stretch alone cannot show that a native rectangular hit is empty.

[Icon windows](../../crates/viewer-native-gui/src/icon_windows.rs) · [Viewport and hit geometry](../../crates/viewer-native-gui/src/gui_resources.rs)
