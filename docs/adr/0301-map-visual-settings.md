# 0301. Map visual settings

How each map choice resolves through the game, campaign and widget scopes, and where the desktop app stores those choices.

## Resolve each map choice at the narrowest applicable scope

Resolve each choice independently from the game through global, campaign and widget scope. Persist only overrides. Leaving a field unset takes its parent’s current value, and selecting an optional value is distinct from inheriting an unset parent. A widget’s filter, settings and mod selection can therefore change without rewriting other scopes. Keep inheritance markers and the user's selection order on disk. A flip uses the value resolved inside the save transaction so a queued edit or reset cannot supply an older value. Coordinate saves across windows with a file lock and advance a generation whenever a map may need to re-resolve its settings. Default to an empty visual selection at the root and canonicalize resolved mods by ID since mount order comes from the game. Resolve mod IDs against the installed catalogue, retaining the name of unavailable choices.

Display switches control drawing and shadows. The hidden content’s simulation, clocks, picking, selection and hover remain active. Weather is the exception: disabling it releases its particles and enabling it seeds a new stream. Advanced parts need both their own switch and their main switch. Battle-plan and trade-route ribbons share drawing machinery, and trade routes still follow their map mode. Record antialiasing choices once the renderer reports its device capabilities. Until then, represent availability as unknown.

The map reads the game’s own defaults overlaid with settings the game can load. Read the last valid value of each key regardless of case, leaving unchanged fields on missing or unparseable values. Map shadows and quality use their map options. The game’s day/night hide setting is inverted and changes lights without replacing the recorded clock. Some app settings have no game preference, including fog, player-only counters and radar. A missing game preference for NATO frames can remain unknown until the recording supplies a choice or a scope sets one. Preserve decimal sound values within the game's scale. Music is the exception to reading the game: it starts silent whatever the game's own music volume is, and plays only once a scope turns it up. The second master factor comes from game settings alone, and the focused map plays audio.

[Display and override types](../../crates/dashboard-core/src/map_display.rs) · [Preference persistence and game settings](../../crates/dashboard-core/src/map_settings.rs)

## The desktop app keeps map choices in its own three stores and hands the map one resolved value

The desktop app keeps the choices of ADR 0301 in the stores it already writes: the global scope in the settings, a campaign's scope in its campaign notes beside its fog, and a tile's scope on its placement. Each write changes one choice, or resets one choice or a whole scope, on the newest value held, so writes made while another is saving keep each other and a failed write names the choices the disk does not hold. A reset keeps the scope's visual mods, as the old app's did. The map page and the pop-out take the campaign's scope; a tile takes its own.

The app reads the game's own settings off the frame whenever the user folder changes and resolves the game, global, campaign and tile choices into one `ResolvedMapSettings` for each map. The embedded map applies it at once, except texture quality and visual mods, which its content was loaded with: a change to either reopens the map at the same place and hour. Mute and the technical overlay are the app's, not a scope's, and reach the map beside the resolved value; the map's own Ctrl+F3 is not taken, so the app's shortcut is the only switch. Vertical sync chooses the window's present mode. A frame limit holds the map's own frames to the rate while the window keeps presenting the map's last picture. Match game takes the game's interface scale on this desktop, read with the game's settings.

The old app's `map-settings.json` is not read: the native app's choices start from the game's settings.

[Choices and scopes](../../crates/app-state/src/map_settings.rs) · [Resolution and the map's seam](../../crates/app-shell/src/map_settings.rs)
