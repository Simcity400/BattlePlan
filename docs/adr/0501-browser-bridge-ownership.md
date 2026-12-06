# 0501. Browser bridge ownership and request capacity

Ownership of recording opens, imports and leases by browser page, and the request capacity the browser bridge reserves for them.

## Own browser recordings by page load

A browser page owns the recording sources it opens and the temporary imports it creates. Reserve an open before the first asynchronous validation so an in-flight open holds its import even if the page has gone. End the reservation exactly once. A late successful source open from a departed page goes straight to native release. Keep knowledge of departed pages for the server lifetime so this also applies to an open that returns after navigation. Wait for the page, its opens, and every source from its import to be gone before unlinking the import. [Browser recording bridge](../../ui/browserBridge.ts)

Release and page-departure notifications bypass the browser request budget so a full queue cannot strand a lease. Send an empty summaries request as a barrier after releases because the native bridge handles these commands in input order. Deletion may still meet an open Windows file handle while prior work settles, so the import cleanup retries. Shutdown waits for the bridge to close before deleting this server's import directory. A new server can clear dead servers' directories because each directory identifies its owning process. Child termination uses the owned child handle on Windows. [Browser recording bridge](../../ui/browserBridge.ts)

Resolve saved game and user folders before starting the child because those folders are launch arguments. Send applied changes to the running bridge and hold them for later launches. Read the replay-folder settings path at each use because the parity adapter sets its isolated `APPDATA` after imports. Match native service admission at 64 concurrent requests so a restored dashboard can load the same consumers in the browser and desktop. For map settings, reject a binary whose modification time precedes the checked map-settings source marker, so a known older binary is refused before sending the command. [Browser recording bridge](../../ui/browserBridge.ts) · [Replay library](../../ui/replayLibrary.ts)

## Reserve browser request capacity and release recording leases by owner

The browser bridge outlives a page. Tag opens and imports with the page's identity so closing or reloading it can release even leases whose responses did not arrive. A page retained in the back-forward cache retains its leases. Pages that never used the bridge do not report a teardown. An in-flight open reserves its import, and a source opened by another page keeps shared imported data even after the first page releases it.

Divide the browser's six connections into history, replay pages, interactive dated facts and control. Reserve capacity for control and facts even when history fills its lane, and allow a waiting refresh after the first-request burst to prevent starvation across the matching service queues. Cancellation retains a started slot until its fetch and body settle. If a cancelled open still answers, release the returned lease. Cancellation remains the caller's result if attempting that cleanup also fails. Cancel one source when its lease closes without touching requests for another recording.

The native reply echoes its source lease to protect against swapped recording results. Saved layouts refer to logical source roles; runtime requests use the current lease. A pagination request may carry a local hour for performance logging that the wire query does not accept. Requests affected by content follow the service's monotonically increasing presentation generation, which covers configured folders, readiness and source visual mods. The first generation establishes the entry's baseline. Only a newer generation advances it, so a delayed older reply cannot restore its stale state.

[Browser client](../../ui/src/dashboard/browserClient.ts) · [Browser request lanes](../../ui/src/dashboard/browserRequestQueue.ts) · [Dashboard client contract](../../ui/src/dashboard/client.ts) · [Content revisions](../../ui/src/dashboard/contentRevision.ts)
