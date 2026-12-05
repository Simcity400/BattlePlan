# 0505. Shell appearance and native windows

The desktop shell around the dashboard: saved appearance, icons, sidebar and settings, and the map pop-out windows driven by native host events.

## Saved appearance applies before the first frame
The shell applies saved appearance before React renders, so no first frame shows the default theme. Component styles follow the shared design styles. Changes apply at once, and canvas charts are told to read their computed theme tokens again. Tables use the interface size so they match adjacent charts; diagnostics keep a separate default.

Appearance reads only the current storage key and leaves older keys untouched; unreadable data falls back to defaults without overwriting storage. The split opacity settings keep the prior sidebar and top bar look. A theme variant can select the mode it supports, with missing roles derived from the chosen canvas and accent. Import accepts VS Code theme files with comments and trailing commas, keeping commas inside strings. A generated name keeps its copy suffix and stays within the saved length limit.

Theme ramps use perceptual colour math. An out-of-gamut colour is brought into sRGB by reducing chroma, keeping lightness and hue. The colour picker keeps the previous hue when a grey is written from outside it. Missing glyphs fall through to the default font stack, and font discovery shares one session request, including a denial of Local Font Access.

[Appearance](../../ui/src/shell/appearance/useAppearance.ts), [Saved settings](../../ui/src/shell/appearance/settings.ts), [Theme import](../../ui/src/shell/appearance/themeFile.ts)

## Backdrops and icons
Backdrop image bytes are shared through IndexedDB and preferences keep image IDs. An imported image selects itself only if no later backdrop choice took place, including reselecting the original image. Larger backdrops are downscaled and re-encoded at import, and an IndexedDB write is acknowledged only when its transaction commits. Artwork uses data URLs where the desktop content policy allows them.

Icon overrides are stored by sidebar item or widget kind. A missing part uses the default, and a kind is kept even when its widget is absent. Uploaded artwork is rasterized to a small square PNG; MIME is supplied for an SVG that lacks it. Only the newest choice for an icon can land. A closed picker returns focus to the opening control, or to the widget settings button when its icon cannot take focus, unless the user moved focus elsewhere.

[Icon choices](../../ui/src/shell/appearance/IconStyleMenu.tsx)

## Sidebar, navigation and settings
The sidebar keeps the chosen width apart from the width that currently fits. Session-only state is kept apart from appearance preferences, and shell-only state keeps the dashboard and header out of those renders. Native pointer listeners account for portalled content during sidebar peek. Opening Settings first can load the dashboard's widget definitions for the default-layout check without putting that work on startup's critical path.

The Analytics navigation opens its page actions from the keyboard as well as a pointer. Reordering targets the slot before a page, with a final slot after all pages. Sidebar shortcuts leave editing controls to the user. Settings search opens a folded area before scrolling to the target.

The development browser also supports an HTTP LAN preview. UUID creation falls back to `getRandomValues` where the context lacks `randomUUID`, still producing random RFC 4122 version 4 identifiers.

[Desktop shell](../../ui/src/shell/App.tsx)

## Native window events apply only to the window they describe
A map pop-out has a window generation and, within it, a viewer generation. Events carry the host sequence, so an event for an older state or a previous window cannot affect the current view. A whole state includes any unrecovered window error. Clock and settings subscriptions are keyed to the viewer as well as the window, so a restarted viewer receives the current playback hour and map options again. Both event listeners are installed before the initial host state is requested. A recording the user explicitly unloaded can close a pop-out that shows it; reconnection does not unload it.

Map switches show the greatest received sequence across host events, snapshots and setter replies. The host persists them and sends them to its windows. Ctrl+F3 toggles diagnostics, keeping the game's standalone F3 map mode. Returning a map operation to the previous view restores that view's native ownership. A checksum failure on a recording does not identify missing blocks; those are checked only as playback reads them.

A map's canonical country slot follows the country through tag changes. A pinned choice is protected from a map click. The acknowledged click sequence records which native choice the dashboard applied, so an old native state cannot override a newer selection.

[Pop-out](../../ui/src/shell/popout.ts), [Native viewer](../../ui/src/shell/useNativeViewer.ts), [Map switches](../../ui/src/shell/mapSwitch.ts), [Map holes](../../ui/src/shell/mapOverlays.ts), [Recording notices](../../ui/src/shell/recordingNotice.tsx)
