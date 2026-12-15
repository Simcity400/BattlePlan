# 1434. Native user documents read only their current version

The desktop app keeps three user documents in its config folder: settings (`settings.json`), pages and layouts (`pages.json`) and campaign notes (`campaign-notes.json`). Each is a JSON envelope, `{"version": N, "document": …}`, that `app-state` writes at its current version; every one started at version 1. A reader accepts its current version and the older versions its document lists as converting (`Document::CONVERTS`), and any other file is refused by name: the app starts on defaults, shows that the saved document couldn't be restored and why, and keeps the file on disk until the user changes something. There are no field aliases and no older-shape readers. A document that changes shape bumps its version, and files from before the bump are refused. A document may instead convert an older version on reading (`Document::converted`, on the file's JSON before it is read): a version 1 pages file is read with each column as a twelfth of the page, since a widget's place became a share of the page instead of one of 12 columns (ADR 1438), so a saved layout opens as it looked.

The pages document is version 3 because it saves a name only when it is the user's own words. A page, layout or widget with no saved name shows the built-in one: the default page's label (found by the page's id, which is its category's own id and never derived from the label), "New Page", "Default", or the title of the preset the widget was made from (kept as its `preset` id) or of its view, followed for a widget added from a drill-down by the names its root saves for each level of the drill (ADR 1443). A preset whose title is game text from the recording (an idea category) saves that title, as game text is never translated and the recording's presets arrive only after the first frame. Naming something back to its built-in name drops the saved name. A version 2 file is read as is, then every saved name equal to the built-in name it would get is dropped, and a widget titled like a preset it still matches remembers that preset, so it shows the same names and a translated interface can rename them later.

Campaign notes share presentation choices across recordings of one campaign. A chosen history parent belongs to one recording because run numbers start over in a new file. Its key pairs the child run with a digest of the first capture cursor’s session, source and capture number. The source includes the recorder’s nonce, so a fresh file in the same game process has its own key. Appending hours, renaming the file and refreshing analytics preserve that cursor. With no cursor, choices apply only to the same revision. The app restores only offered parents and reports choices it cannot match, including earlier keys with no recording identity.

A sidebar pin belongs to a single recording. Several files in the archive can share a campaign ID, so each campaign's notes keep the paths of its pinned files. A successful rename in the app moves the pin to the path the filesystem returned.

None of these documents shipped. The four public releases (`v0.1.1-nightly.20261123.4113` through `.20261128.5145`) predate `app-state` entirely, so every earlier settings, pages and campaign-notes version was written only by unreleased builds.

What those four releases did write stays where it is, and the desktop reads only what it can read in its released form:

- **Recorder settings** (`recorder/settings.json`). The first read of the shared `folders.json` imports its save folder, earlier save folders and Paradox user folder once (ADR 0802).
- **`updates.json`**, the shared update channel (ADR 0801).
- **`content.json`**, which seeds game and user folder detection.
- **`map-settings.json`**, which only the standalone viewer reads. The desktop app keeps map choices in its own settings.

The released dashboard was a WebView page. Its pages, saved layouts, appearance, campaign settings, sidebar state, per-recording choices and backdrop images live in that page's browser profile (localStorage and IndexedDB under `EBWebView`). The desktop app does not import them, for three reasons:

- Those releases were pre-production nightlies.
- Their recordings were made by development builds, and released builds refuse them by name (ADR 1418), so their pages would point at recordings that no longer open.
- Reading a browser profile's LevelDB and IndexedDB stores would bring back the WebView machinery the native app replaced.

On Windows, **Remove user settings** during uninstall also clears the old dashboard’s localStorage and IndexedDB stores and its export and video preferences (ADR 0006). Its saved time windows (offsets relative to a recording or track) have no importer, and an export range is only ever a source or axis window.

The first production release notes say: *Pages, layouts and appearance from the November nightlies aren't carried over; set them up again in the new app.*

[Documents](../../crates/app-state/src/document.rs) · [Restore and notice](../../crates/app-state/src/notice.rs) · [Shared folders](../../crates/replay-settings/src/shared_folders.rs) · [Migration check](../../packaging/windows/disposable-migration-check.ps1)
