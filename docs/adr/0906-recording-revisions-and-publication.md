# 0906. Recording revisions and publication

How a recording's revisions are committed, read and published, and how a recording is identified across its folder and file names, including resume from the newest saved revision.

## Commit the recording and its source cursor together

The recorder commits the written hours, derived forms and source cursor together before it releases a journal segment.

The writer asks the host about a branch before writing its first hour. While the host defers, its records are held aside and the source retains its first hour. The capture end forces a decision about branches still waiting. Writing starts with a restore of the accepted run's first hour, and subsequent changes start with the second hour. The writer creates the recording on its first accepted hour or when the capture ends with only records to keep. Re-delivered session and control records are deduplicated. An interrupted capture records the branch and its last held hour. Damage can lack a trustworthy hour, so recovery notes carry source segment and byte position.

A journal's initial capture record identifies exactly one session. A live writer reads controls against their branch context and checks that a complete Campaign table identifies the recording's campaign before it writes that hour. When a live source has produced no more records yet, the writer yields `Waiting` without finishing the capture. Saving creates a revision over material already written. Earlier committed roots remain readable while new blocks append.

The append-only journal is the cross-process source for the live writer. Each `columnar.<capture>.<segment>.h4j` file carries at most one block of one run, with `Next` on rotation or `Finish` at capture end. A segment starts with versioned magic. Records carry an eight-bit kind, a little-endian 32-bit payload length, the payload, and a CRC-32 over the preceding record bytes. A torn or damaged tail stops the readable prefix at the last complete record. The initial record holds file identity and the capture record. An hour puts its optional performance counter and load marker ahead of the manifest and orders its sections as the manifest does. The reader checks long records incrementally and reads these sections separately, avoiding a second whole-world allocation at a restore.

Rotation gives the caller the ended file to sync and opens the next segment without waiting for that sync. A liveness probe releases its own reader handle first. It holds a segment it found free while listing again so a concurrent rotation can show its new segment and a concurrent retirement can be retried. Read-only fixture readers never retire or move a segment. A live-smoke build can archive retired segments for comparison with the final recording.

[Live writer](../../crates/replay/src/campaign/live.rs)

## Identify recordings independently of their file names and acknowledge durable saves

A folder and the campaign ID in a recording's header identify the recording. Published listings can read size and modification time without opening each file. Operations that find or continue a campaign inspect recording headers and report an unreadable file rather than treating it as absent. Older layouts do not provide continuation identity. Several matching recordings are ambiguous and require the owner to choose. The naming lock covers lookup through publication so another save or user rename cannot take the selected name.

Unsaved work lives in the folder's hidden `.unsaved` subdirectory and is named by campaign. A file that has yet to commit any revision claims only the campaign named by its file name, including when the process died before it wrote a header. A matching current header with no verified root is also uncommitted. Other files claim by verified header and name. Disagreement and multiple claims are refused. Arbitrary unreadable bytes are errors even if the expected name is missing.

Names follow Windows component rules. Stem length is limited in UTF-16 units to leave room for the extension and the largest numeric suffix, preserving Unicode character boundaries. Reserved Windows device names also apply before a dot. The first collision is numbered `(2)`, a file can retain its own case-insensitive name, and renames and new publications never overwrite an occupied name. If a file appears between selection and publication, the publisher retries with the next available name. The temporary sibling's short digest uses the target's lowercased name plus a purpose suffix so long names and case changes do not change the staging contract.

### Save and preference barriers

The recorder and desktop app apply preferences as read, modify and write under a short OS lock since both processes can change independent fields. A campaign can opt in or out of the global auto-record default. It can continue its recording or start a new one while preserving the previous file. Choosing a different capture mode also requires a new recording. `liveCompression` is the active setting, and old `blockCompression` and `compression` keys are ignored. Background Auto Compress brings a saved recording to High and does nothing when live Compression is already High. When Auto Save is off, unsaved hours wait for Save or Discard.

The recorded country tag supplies an optional campaign flag. A campaign's selected folder is relative to the save folder. Previously selected roots remain in the session list until their pending hours are handled, and a session that records in another root can register it again. The apps compare Windows paths across separator, case and verbatim-prefix spelling when recognizing a selected root or user-selected name. An update uses a newly created staging file. If an existing file prevents creation, cleanup may not remove it as though this write owned it.

### Windows publication

POSIX replacement permits delete-sharing readers to continue reading the displaced file while new opens see the replacement. A publisher opens flush-capable handles before changing the name and starts with a closed, synced sibling. Since `FileRenameInfoEx` supplies no write-through flag, success requires syncing both the renamed file and the parent directory. A failure after rename reports that the visible file changed before durability was assured. A retry can complete that barrier on the visible file without rewriting an already matching revision.

Classic write-through replacement is available only when POSIX rename reports an unsupported operation on the volume. Sharing and access failures retain their real error. POSIX deletion hides the name immediately while already-open delete-sharing readers retain their bytes. It syncs the parent and reports unsupported POSIX deletion instead of scheduling deferred deletion. New-name moves use write-through without replacement.

The Win32 paths passed to these functions are absolute UTF-16, reject interior NUL, and have one terminator. The `FILE_RENAME_INFO` byte length excludes that terminator. Its variable-length buffer has the alignment and tail space of the struct and stays live with the file handle through the call. For disposition the live structure's actual size is passed. Classic replacement takes a closed, fully synced sibling on the same volume.

[Recording names](../../crates/replay-files/src/recording_files.rs) · [Recorder preferences](../../crates/replay-settings/src/recorder_settings.rs) · [Publication helpers](../../crates/replay-settings/src/publication.rs)
