# Keep independent map bodies on the host's shared device

The host owns the window, the device and the frame. Each map view is built on that device and draws into its own rectangle of the host's target, with its own camera, settings, hour state and render targets. Viewers live off the tree's stack copies, which would otherwise risk exhausting the UI stack. Closing or cancelling a scene load drops its work away from the UI thread.

A scene inherits the source's content identity and may install only while that identity remains current. Stale results from an earlier probe do not refuse the new scene. A visual-specific scene failure can trigger a recorded-content probe, followed by a named error if the scene still fails. Folder checks carry the revision they checked, so newly built content survives an outdated check result.

A fixed-hour dump anchors its own reader and uses the tables and formed layer products at that head. The political layer supplies default-mode fill and border keys at the recorded perspective. The dump separately composes products whose layers do not expose the dump format, including other political views. Combat controls draw from loaded sheets as well as resources declared by the interface. A dump settles queued art and refreshes its combat resources so the first snapshot can include decoded portraits. Window quads draw above map icons and retain their push order. The engagement index retains an unseen icon's last seen frame across a seek. A new instance with no seen hour uses its authored starting frame. An emptied and refilled side is a new instance. If playback lacks the index, it names the missing history.

[Embedding](../../crates/viewer/src/embed.rs) · [Dump reader](../../crates/viewer/src/dump_head.rs)
