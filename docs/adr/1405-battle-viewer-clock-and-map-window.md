# 1405. The battle viewer: the game's battle window on the battle's own clock, and a map inside a window

## Context

The dashboard and its maps share one playback clock. The battle viewer plays one battle from its first hour to its last with its own play button and scrubber, in a window over the dashboard, with the app's native map of the battle's place in the window's pane.

The app has one map, which is in one place at a time: the campaign page, a widget tile, the pop-out or the battle window (ADR 0801, desktop map windows).

## Decision

- **The battle window first.** The viewer opens on the game's own battle window, the one the game shows when a battle on its map is clicked, replayed at the clock's hour. The native map host draws it as a battle surface, a view with no scene: the viewer's combat window bound from the recorded rows of that hour, with the interface and art of the current installation through the recorded mod stack, presented on the GPU the way a map view is. It uses the recording's map content that the dashboard's maps hold and the icon art already uploaded for their scenes; it uploads its own copy of that art only when no scene on the device holds it. Its hourly reads run on a worker with a cursor that steps forward hour by hour and decodes only the tables the window has asked for. Everything it holds goes when it closes. The game shows a battle window only to a country engaged in it, so the window opens as the battle's first recorded attacker, the same country for every hour, with fog of war on; at an hour that country is not engaged, the view says so. After the battle's last hour the game has no window, so the view stays on its last live hour and the header's result chip says how it ended. The window's pane shows our figures or the map of the battle's place beside it (ADR 1425).
- **Pause, then resume.** While a battle viewer is open the dashboard's clock is paused; closing the viewer resumes it if the viewer paused it. The rest of the dashboard holds the hour it was at. This is the owner's signed-off exception to the one shared clock.
- **The battle's clock.** The viewer's clock runs from the battle's first hour to its last, or to the dashboard's hour for a battle still going on. It plays a whole battle in about twelve seconds, at least one game hour and at most one game day a second, so a long battle plays slower and every hour is drawn. The battle surface is re-targeted at every hour the clock passes. The window hands the map its own clock sample (hour, play state and speed), so the map interpolates between hours on its own path.
- **The map is lent.** While a battle window is open, the app's one map is in it: the battle window borrows the map rather than making another, a map tile or the map page shows a plate naming the battle window, and the map goes back to where it was when the window lets it go. Settings opening over the page leaves the map with the battle window. A battle surface reads on its own cursor, not the playhead.
- **Focus province.** A map view may name a province. The viewer moves its camera to that province's centre from the recording's own map layout, with the same move the map's search box makes, once for each new province; the user is then free to pan and zoom.

## Consequences

- The Map side makes no second map or scene; it shows the one map at the battle window's hour.
- While the battle plays, the battle surface reads every hour in turn on its cursor, a step forward from the hour before; a forward jump of up to 32 hours steps through the hours between, which costs less than seeking, and a longer or backward jump seeks. The surface holds the window's game layout at 1920×1080 while it is open, sharing a layout for an equivalent size that the maps already hold, and lets it go on close; the picture is scaled to the space the viewer gives it.
