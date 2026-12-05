# 0801. Desktop map windows

Desktop map work kept off the window event loop, pop-out window ownership, and controller routing to the foreground window's map.

## Keep desktop map work outside the window event loop

The dashboard reads the host's data service directly. Native maps run on their own threads and share that service. A map's failure leaves dashboard data available. A content refusal leaves recording-only queries available. Binding uses the recording's own executable tables. An unavailable installation can bind again when its folders return, and applying the same folders retries the binding. A transient service refusal starts with the service's recognized reason so the frontend can retry.

Host commands check framing and pass JSON through for one parse in the frontend. The native reader performs bounded fragment assembly and passes complete replies to their awaiting commands. If a source-open response is abandoned, a cancellation rolls back a lease the native side may already have created. A followed query goes to the native playhead. Revision checks, recording upgrades, and recorded file reads run outside the window pump, with the upgrade before the revision check so it identifies the recording being opened.

A native viewer owns a child window created and pumped by the desktop app. Its startup thread reads preferences outside the host lock because window getters can wait on the main thread and preference resolution can itself read host state. Saved changes received during launch supersede the launch-time preferences. Display choices are numbered and overlaid by kind only when sent after launch began. Short-lived requests to reread saved settings coalesce; a starting viewer still receives a pending request. Coalesced camera choices keep the action queue available for other controls. Bounds updates alone never start a viewer.

The main map and dashboard map surfaces use an explicitly selected geometry owner. Late cleanup from the other owner cannot hide the active surface. The renderer and its native window serve one dashboard geometry snapshot, including hidden views. Opening a recording in analytics keeps only its latest map request until a map surface becomes visible. A viewer end preserves unacknowledged recording requests or restores the last shown position. A lost GPU device allows one restart from the displayed state after readiness. An earlier failure reports why and awaits a new start. A replacement viewer begins without the previous viewer's camera or controller state.

Map events and exports are correlated with the running viewer generation. An export is registered and queued under one lock, then completes once on the actual save, refusal, or viewer end. A closing viewer may still finish its own export. Unsatisfied exports are refused when their viewer ends, and any unsent ones are withdrawn. A pop-out export identifies the window before entering the save dialog. Host state is published in mutation order, and the pop-out owner publishes status for its window.

On exit the main event loop keeps pumping while an external thread stops the viewers. Each surface is released before destroying its parent window. The data service stays available until map shutdown so loads can finish. A fallback ends the process while the window still exists if orderly shutdown cannot ensure that drawing has stopped.

Map host · Startup and shutdown · Dashboard service · [Desktop window commands](../../crates/desktop/src/main.rs)

## Serialize pop-out requests and surface ownership

One owner processes pop-out lifecycle inputs and performs their effects in order. Each window reserves a generation before creation. A late report or command for another generation leaves the current window alone. An open received while releasing a window waits for the next generation. Creation reports queue behind work already pending, so a close received during creation can cancel it. An outcome answers its own request before release can start the next window. App exit cancels a pending reopen and waits for release.

Only the owner publishes frontend state. It attaches a monotonic sequence to the complete state, and the frontend requests a fresh publication after subscribing. Each restart has a new viewer identity so the frontend resends state. Opening, closing and failure completion resolve the waiting requests for the corresponding generation. User unload closes a window showing that recording. Reconnecting retains the window and follows the reopened recording. Host-wide presentation settings reach the pop-out too, while perspective, camera choices and exports address the window they belong to.

The shell uses a borderless window filling one monitor's physical work area. Signed positions support monitors above or left of the primary display. Monitor removal selects a remaining monitor. Same-DPI monitor moves can lack a DPI message, so the position-change event also refits the window. Focus transfers to the map child window. Closing or destroying the parent would also destroy the child; the owner waits for the viewer to release its surface before retiring the parent. The Win32 state box transfers to the window on `WM_NCCREATE`, and `WM_NCDESTROY` releases it. If creation fails before transfer, the creating thread releases it.

`run` owns creation and the Win32 message loop. `window_proc` and `fill` access the live state pointer in `GWLP_USERDATA` only when it is set. The `monitors` callback receives the caller's live vector and only appends monitor handles during synchronous `EnumDisplayMonitors` enumeration. Other threads use a published opaque window handle. `client_size` returns no size when `GetClientRect` fails. `next_monitor`, `hide`, `raise`, and `Shell::drop` tolerate the window disappearing before their Win32 calls. `initial_monitor` and `current_monitor` use the nearest-monitor fallback of `MonitorFromWindow`. `work_area` passes a zero-initialized record to `GetMonitorInfoW` and does not dereference the monitor handle.

Pop-out lifecycle · Owner and commands · [Win32 shell](../../crates/app-shell/src/shell.rs)

## Route controllers through the foreground window owner

Windows.Gaming.Input reports controllers to the foreground window's owning process. The desktop's maps use child windows, so the desktop host reads controllers and addresses the currently ready map of the foreground window. The pop-out can own the controller only while its window is in front. The campaign map cannot own it while the dashboard obscures that map. The controller thread exits quietly when the interface is unavailable, leaving keyboard and mouse available.

The last controller touched wins. A resting threshold and quantized values suppress idle jitter before routing and leave game dead zones to the maps. Per-event sampling preserves presses that have already been released by the next poll. The host converts hat axes to directional-pad bits because gilrs filters are disabled. One router numbers each handoff, includes the receiving viewer generation in all messages, and releases the previous owner even when it is hidden. A new owner receives held values without synthesized presses. Focus loss, loss of readiness, failed delivery, and a restarted viewer end a handoff. The receiving viewer's own focus does not release the device, since focus ownership lives in the host. The host reads the foreground handle with the argument-free `GetForegroundWindow` call.

Gamepad router · [Pending map messages](../../crates/collector-observers/src/doctrine_changes/pending.rs)
