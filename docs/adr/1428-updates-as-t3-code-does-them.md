# 1428. Updates are offered, fetched and installed as T3 Code does them

Both apps update the way T3 Code's desktop app does. T3 Code checks 15 seconds after launch and every 4 minutes after that, skips a check while a download runs, never downloads or installs by itself, and keeps one round update button at the right end of its sidebar's bottom row. It asks before the restart, and it shows nothing after the restart. BattlePlan keeps those times and that order: the user clicks to download, then clicks to restart and install. Its channels and feeds are ADR 0001's, and its shared state is ADR 0801's.

The desktop app's button sits at the bottom right of the sidebar, beside Settings. It shows whenever updates are on and hides in builds where they are off. The controls kit (`chrome-controls::update`) names each stage and its icon. The sidebar and the tray panel's footer each paint its marks the same way, in their own crates, because ADR 1416 keeps new drawing out of the kit:
- **Up to date, idle or after a failed background check:** the refresh glyph, named Check For Updates; a click checks.
- **Checking:** a quarter arc turns around the glyph, and the button is held.
- **Available:** the download glyph with an accent dot, named Download Update X, or Download X for the other channel's older release; a click downloads.
- **Downloading:** a ring fills with the percentage, and the button is held.
- **Ready:** the restart glyph with a check badge, named Restart To Update To X, or Restart To Switch To X. A click asks Restart to update?, which notes that both apps close, update and reopen. A restart with unsaved changes or a running export asks that question instead.
- **Installing:** the ready glyph, held, until the app closes.

A failed download or install keeps its button, adds a warning badge and carries the reason in its hover; the next click tries again. Under Reduced Motion the arc stands still and the ring snaps to its value. Settings › About shows the running build's version beside the same next step as a button, as T3 Code's About row does, and keeps the channel picker.

A check runs again on schedule while an offer waits to be downloaded, so a newer nightly replaces an older offer, and a failed recheck leaves the offer shown. Once a package is downloaded it is not checked again: a check would drop the staged package, and a Debian install waits for the user's package manager. As in T3 Code, a background check fails quietly. A failed check the user asked for, a failed download and a finished download each raise a notice.

T3 Code confirms before its restart because the tasks a restart interrupts are invisible to it. A recording is the task an update must never interrupt. Neither app installs by itself, so an update can't start during a recording. The recorder refuses an install while it records, saves or is connected, and the restart then fails with that reason, leaving the desktop app open. The tray holds its restart button while blocked and names the reason in the hover. The desktop app learns the block when it asks to install, not when the download lands, because a recording that blocked the download may have ended since.

Switching channel in Settings saves the shared channel and checks it at once. The other channel's current release is offered even when it is older, under the Switch names, and it installs over the same installation, which removes the other channel's shortcuts. After that switch only newer releases are offered.

A development build, one with no compiled feed, reads a loopback test feed and its key from `BATTLEPLAN_TEST_UPDATE_FEED` and `BATTLEPLAN_TEST_UPDATE_KEY`, and only then are its updates on. That lets the whole flow run headless against a scratch feed. A release build compiles its feed in and ignores both variables.

[Desktop button](../../crates/app-ui/src/update_entry.rs) · [Update states](../../crates/app-state/src/update.rs) · [Stages](../../crates/chrome-controls/src/update.rs) · [Sidebar marks](../../crates/app-ui/src/update_marks.rs) · [Tray words](../../crates/recorder-app/src/words.rs) · [Updater](../../crates/app-update/src/lib.rs) · [Release channels](0001-release-channels.md) · [Shared update state](0801-shared-update-state.md)
