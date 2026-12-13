# 0801. Desktop map windows

The desktop map's pop-out window and its controller input.

## One state machine owns the pop-out window

The map is in one place at a time: the campaign page, a widget tile, the pop-out or the battle window. A tile that is not showing it names where it is and offers the one control that brings it there; the battle window gives the map back when it closes.

The pop-out is a state machine in `app-state`: closed, opening, open or failed. Opening mints a token and asks the runtime to make the window. Every reply (made, not made, lost, moved, not moved) carries that token, and a reply for any other token is ignored as stale, so a late report never touches a newer window. Closing while opening or open drops the window the token names. A lost window fails with its reason, and Try again makes a new one. Moving to the next monitor is asked only of an open window; a refusal (only one monitor, or a desktop that does not let BattlePlan place windows) stays shown until a move succeeds or the window closes.

The runtime makes the pop-out as an undecorated winit window, places it on the monitor after the main window's where the desktop allows, maximises it, and then shows and focuses it. Closing or destroying the window reports a close.

The pop-out and main window share pointer timing, resize edges and native window commands. Double-clicking free space in either title bar toggles maximisation, including the top edge when maximised. Window controls act on that frame even when playback is paused. Both windows follow changes to the theme, fonts and motion settings.

The map starts muted. Unmuting it saves one desktop preference shared by the page, tile, battle view, pop-out and full screen. A saved choice takes precedence over the default.

[Pop-out state](../../crates/app-state/src/map.rs) · [Window runtime](../../crates/app-runtime/src/window.rs) · [Map tiles](../../crates/app-base/src/popout.rs)

## Controllers reach a map only through its host

The map's camera controls take controller state as messages from their host: a take with the held state, state updates with the buttons pressed since the last one, and a release. The desktop app has no controller reader, so keyboard and mouse drive its maps.

[Camera controls](../../crates/viewer/src/controls.rs)
