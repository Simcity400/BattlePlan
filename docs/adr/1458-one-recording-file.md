# 1458. A replay travels in one file

A player can move a replay, open it from a read-only drive or send it to someone else. The answers must follow the recording. A second file keyed by name or date could belong to a different revision, and one keyed by content would still have to be found, rebuilt and cleaned up on each computer.

## Decision

Keep everything worked out from a recording in the `.battleplan` file or in memory. That includes small things like the list of campaigns in a folder. The Archive reads the heads of the recordings themselves. A reader never writes to a recording, beside it or to a separate store of answers.

The recorder has a spool and a journal so it can recover an interrupted session. They protect work that has yet to reach the recording. Playback needs neither.

A game texture, a compiled shader or a table read from an installed executable can be shared between campaigns. A piece built with even one different file from a recording belongs to that recording. See [content lookup](0601-content-mount-and-lookup.md).

[Archive](../../pkg/app/turn/library.blood) · [Findings](1459-recording-finding-tables.md) · [Cache cleanup](../../pkg/shipped/shipped.blood)
