use serde_json::{Value, json};

use crate::shell::Shell;

pub fn snapshot(shell: &Shell) -> Value {
    let app = &shell.app;
    let told = app.map().showing().map(|showing| showing.branch);
    let given = shell.map.given.as_ref().map(|given| {
        let branch = told.unwrap_or(given.showing.branch);
        json!({ "recording": given.showing.recording.0, "revision": given.showing.revision, "joins": given.showing.joins, "branch": branch, "pieces": given.pieces(branch) })
    });
    let showing = shell.map.showing().map(|showing| json!({ "recording": showing.recording.0, "shown": showing.shown.map(|(branch, hour, stale)| json!({ "branch": branch, "hour": hour, "stale": stale })) }));
    let widgets: Vec<Value> = shell
        .dashboard
        .widgets()
        .iter()
        .enumerate()
        .map(|(at, widget)| {
            let body = shell.dashboard.body(at);
            let shown = shell.dashboard.shown_rect(widget);
            json!({
                "placement": widget.placement.0,
                "title": widget.title,
                "name": widget.name,
                "rect": [widget.rect.x0, widget.rect.y0, widget.rect.x1, widget.rect.y1],
                "shown": [shown.x0, shown.y0, shown.x1, shown.y1],
                "body": body.map(|body| body.kind().name()),
                "lookahead": shell.dashboard.lookahead(at),
                "reason": body.and_then(|body| match body {
                    widget_core::Body::NotApplicable { reason } => Some(reason.clone()),
                    widget_core::Body::Unavailable { message } => Some(message.clone()),
                    widget_core::Body::NotOverTime { detail } | widget_core::Body::NotShown { detail } => Some(detail.clone()),
                    widget_core::Body::NotRecorded { reason, .. } => reason.clone(),
                    _ => None,
                }),
                "drawn": shell.dashboard.drawn(at).iter().map(|drawn| json!({ "subject": &*drawn.subject, "fact": drawn.fact, "shown": format!("{:?}", drawn.shown).to_lowercase() })).collect::<Vec<_>>(),
                "faults": widget.faults,
                "hidden": widget.hidden,
                "patches": widget.patches,
                "source": shell.dashboard.source_of(at),
                "requests": shell.dashboard.requests(at),
                "campaign": shell.dashboard.campaign_of(at).map(|role| role.0),
                "semantics": shell.dashboard.semantics(at).iter().map(|node| json!({ "role": format!("{:?}", node.role), "name": node.name, "hour": node.hour, "value": node.value.as_ref().map(|value| value.spoken.clone()), "shown": [shown.x0 + node.bounds.x0, shown.y0 + node.bounds.y0, shown.x0 + node.bounds.x1, shown.y0 + node.bounds.y1] })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let bakes: Vec<Value> = app
        .bakes()
        .launches()
        .map(|(_, launch)| {
            use app_state::Machine;
            let state = match &launch.child {
                app_state::bake::Child::Refused { why } => json!({ "state": "refused", "why": why }),
                app_state::bake::Child::Ended { pid, exit } => json!({ "state": "ended", "pid": pid, "code": exit.code }),
                child => json!({ "state": child.kind(), "pid": child.pid() }),
            };
            json!({ "recording": launch.order.recording.0, "branch": launch.order.chain.branch, "bake": state })
        })
        .collect();
    let counts = shell.counts;
    let lane = shell.lane();
    let accessibility: Vec<Value> = shell
        .chrome
        .tree()
        .iter()
        .map(|node| {
            json!({
                "depth": node.depth,
                "role": node.role,
                "label": node.label,
                "value": node.value,
                "focused": node.focused,
                "bounds": node.bounds.map(|b| [b.min.x, b.min.y, b.max.x, b.max.y]),
                "actions": node.actions,
            })
        })
        .collect();
    let recording_memory: Vec<Value> = shell
        .readers
        .iter()
        .filter_map(|(role, reader)| reader.native().map(|native| (role, native.memory())))
        .map(|(role, (memory, followers_kept))| json!({ "role": role.0, "directory": memory.directory, "cache": memory.cache, "cacheCap": memory.cache_cap, "materialised": memory.materialised, "materialisedCap": memory.materialised_cap, "followedOwn": memory.followed_own, "followersKept": followers_kept, "lexicons": memory.lexicons, "facts": memory.facts, "marks": memory.marks }))
        .collect();
    let dashboard_parts: Vec<Value> = shell.dashboard.part_sources().iter().map(|(role, sources)| json!({ "role": role.0, "sources": sources })).collect();
    let mut out = json!({
        "app": serde_json::to_value(app.snapshot()).unwrap_or(Value::Null),
        "documents": { "settings": serde_json::to_value(app.settings().value()).unwrap_or(Value::Null), "layouts": serde_json::to_value(app.layouts().value()).unwrap_or(Value::Null), "notes": serde_json::to_value(app.notes().value()).unwrap_or(Value::Null) },
        "map": { "showing": showing, "given": given, "refused": shell.map.refused, "layersRefused": shell.map.layers_refused, "opened": shell.map.opened, "destroyed": shell.map.destroyed, "place": app.map_place().map(|place| format!("{place:?}")), "popoutDrawn": shell.popout_drawn },
        "dashboard": { "arranged": shell.dashboard.arranged, "placed": shell.dashboard.placed, "generation": shell.dashboard.generation(), "dropped": shell.dashboard.dropped, "delivered": shell.dashboard.delivered, "visible": shell.visible_widgets(), "widgets": widgets, "stats": { "requests": shell.dashboard.stats.requests, "models": shell.dashboard.stats.models, "rebuilt": shell.dashboard.stats.rebuilt, "patchBytes": shell.dashboard.stats.patch_bytes } },
        "progress": shell.progress.as_ref().map(|(recording, branch, p)| json!({ "recording": recording.0, "branch": branch, "hoursBaked": p.hours_baked, "hours": p.hours, "daysBaked": p.days_baked, "days": p.days })),
        "bakes": bakes,
        "rebakes": { "asked": shell.rebakes.0, "done": shell.rebakes.1, "waiting": app.bakes().waiting(), "owed": app.bakes().rebuilds().len(), "children": shell.children.held(), "bakesEnded": shell.bakes_ended },
        "failedSeen": shell.dashboard.failed,
        "flags": { "loaded": shell.art.loaded, "held": shell.art.held(), "released": shell.art.released, "placeholders": shell.art.placeholders, "cpuNs": shell.art.cpu_ns, "reasons": shell.art.reasons, "fallbacks": shell.art.fallbacks, "headerShield": shell.header_shield.snapshot() },
        "tooltips": shell.dashboard.tooltips().iter().map(|(at, tip)| json!({ "widget": at, "title": tip.title, "rows": tip.rows.iter().map(|row| json!({ "label": row.label, "value": format!("{:?}", row.value) })).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "intents": shell.intents,
        "keysGiven": shell.keys_given(),
        "focus": format!("{:?}", app.input().focus()),
        "popover": app.frames().about().map(|placement| placement.0),
        "releases": shell.releases,
        "copied": shell.copied,
        "countriesAsked": shell.countries_requests,
        "countries": shell.countries_shown().map(|((scope, list), shown)| json!({ "hour": scope.hour, "shownHour": shown, "list": list.iter().map(|c| json!({ "tag": c.tag, "slot": c.slot, "name": c.name, "art": c.art.as_deref() })).collect::<Vec<_>>() })),
        "fileFailure": match app.files().state() { app_state::files::Files::Failed { why, .. } => Some(why.clone()), _ => None },
        "appearanceInUse": { "glass": shell.tokens.appearance.glass, "chromeGlass": shell.tokens.appearance.chrome_glass, "cornerScale": shell.tokens.appearance.corners.scale },
        "themeInUse": { "id": shell.look.theme.id, "name": shell.look.theme.name, "mode": format!("{:?}", shell.look.mode) },
        "pagesSent": shell.paged,
        "repaintCauses": shell.chrome.causes,
        "dueFor": shell.due_why,
        "heldWhilePlaying": shell.held_frames,
        "library": { "watching": shell.watched_folder().map(|folder| folder.display().to_string()), "lists": shell.lists, "refreshesFromWatcher": shell.watched },
        "files": { "held": lane.held, "queued": lane.queued, "started": lane.started, "skipped": lane.skipped },
        "resources": {
            "readers": shell.readers.len(),
            "readersOpened": counts.readers_opened,
            "readersReleased": counts.readers_released,
            "readersDroppedStale": counts.readers_stale,
            "recordingReaders": crate::native::readers_open(),
            "recordingMemory": recording_memory,
            "dashboardParts": dashboard_parts,
            "inFlight": shell.in_flight(),
        },
        "frames": { "drawn": counts.frames, "hidden": counts.hidden_turns, "idle": counts.idle_turns, "lastDrawnBecause": shell.because, "deviceLosses": counts.device_losses, "lastLoss": shell.last_lost, "lastFrameCpuNs": shell.frame_cpu_ns(), "threadCpuNs": platform::meter::precise_thread_ns(), "seconds": shell.seconds() },
        "hovered": shell.routed_hover().map(|surface| format!("{surface:?}")),
        "exit": shell.exiting(),
        "filesTouchedOnFrame": crate::pool::touched_on_frame(),
        "meter": shell.meter.iter().map(|(mode, (frames, cpu, worst))| (mode.clone(), json!({ "frames": frames, "cpuNsPerFrame": cpu.checked_div(*frames).unwrap_or(0), "worstCpuNs": worst }))).collect::<serde_json::Map<String, Value>>(),
        "memory": {
            "privateBytes": platform::meter::memory().private,
            "workingSetBytes": platform::meter::memory().working_set,
            "rendererGpuBytes": shell.renderer_memory().gpu.tracked_total(),
            "rendererCpuBytes": shell.renderer_memory().cpu.tracked_total(),
        },
        "accessibility": accessibility,
    });
    out["nextDue"] = json!(shell.next_due());
    out["presses"] = json!(shell.presses);
    out
}
