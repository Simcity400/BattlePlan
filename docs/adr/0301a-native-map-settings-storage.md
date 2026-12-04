# 0301-A. The desktop app keeps map choices in its own three stores and hands the map one resolved value

The desktop app keeps the choices of ADR 0301 in the stores it already writes: the global scope in the settings, a campaign's scope in its campaign notes beside its fog, and a tile's scope on its placement. Each write changes one choice, or resets one choice or a whole scope, on the newest value held, so writes made while another is saving keep each other and a failed write names the choices the disk does not hold. A reset keeps the scope's visual mods, as the old app's did. The map page and the pop-out take the campaign's scope; a tile takes its own.

The app reads the game's own settings off the frame whenever the user folder changes and resolves the game, global, campaign and tile choices into one `ResolvedMapSettings` for each map. The embedded map applies it at once, except texture quality and visual mods, which its content was loaded with: a change to either reopens the map at the same place and hour. Mute and the technical overlay are the app's, not a scope's, and reach the map beside the resolved value; the map's own Ctrl+F3 is not taken, so the app's shortcut is the only switch. Vertical sync chooses the window's present mode. A frame limit holds the map's own frames to the rate while the window keeps presenting the map's last picture. Match game takes the game's interface scale on this desktop, read with the game's settings.

The old app's `map-settings.json` is not read: the native app's choices start from the game's settings.

[Choices and scopes](../../crates/app-state/src/map_settings.rs) · [Resolution and the map's seam](../../crates/app-shell/src/map_settings.rs)
