use app_state::document::Document;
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
    let report = shell.map.report();
    let waits = report.as_ref().map(|report| json!({ "picture": report.waiting, "side": report.side }));
    let drawn = report.as_ref().map(|report| json!({ "layers": report.layers.iter().filter(|layer| layer.ready).map(|layer| &layer.name).collect::<Vec<_>>(), "orders": report.orders_drawn, "landCounters": report.counters.land }));
    let land_battles = shell.map.land_battles().map(|(count, indexed)| json!({ "count": count, "indexed": indexed }));
    let widgets: Vec<Value> = shell
        .dashboard
        .widgets()
        .iter()
        .enumerate()
        .map(|(at, widget)| {
            let body = shell.dashboard.body(at);
            let shown = shell.dashboard.shown_rect(widget);
            let showing = shell.dashboard.showing(at);
            let presentation = showing.map(|showing| showing.presentation).or_else(|| shell.dashboard.shown().and_then(|content| content.presentations.get(&widget.placement)));
            let (title, name) = shell.dashboard.titles(at);
            json!({
                "placement": widget.placement.0,
                "resolved": shell.dashboard.shown().filter(|_| showing.is_none_or(|showing| showing.answered)).and_then(|content| content.effective_options.get(&widget.placement)).map(|options| json!({ "highlight": options.get(views::common::HIGHLIGHT.name), "top": options.get(views::common::TOP.name), "country": options.get("country") })),
                "country": presentation.and_then(|p| p.country.as_ref()).map(|chip| &chip.label),
                "counted": presentation.and_then(|p| p.counted.as_ref()).map(widget_core::frame::Scope::text),
                "title": title,
                "name": name,
                "answered": showing.is_none_or(|showing| showing.answered),
                "rect": [widget.rect.x0, widget.rect.y0, widget.rect.x1, widget.rect.y1],
                "shown": [shown.x0, shown.y0, shown.x1, shown.y1],
                "body": body.map(|body| body.kind().name()),
                "lookahead": shell.dashboard.lookahead(at),
                "reason": body.and_then(widget_core::Body::reason),
                "drawn": shell.dashboard.drawn(at).iter().map(|drawn| json!({ "subject": &*drawn.subject, "fact": drawn.fact, "shown": format!("{:?}", drawn.shown).to_lowercase() })).collect::<Vec<_>>(),
                "faults": widget.faults,
                "hidden": widget.hidden,
                "excluded": widget.excluded,
                "patches": widget.patches,
                "source": shell.dashboard.source_of(at),
                "requests": shell.dashboard.requests(at),
                "campaign": shell.dashboard.campaign_of(at).map(|role| role.0),
                "semantics": shell.dashboard.semantics(at).iter().map(|node| json!({ "role": format!("{:?}", node.role), "name": node.name, "hour": node.hour, "value": node.value.as_ref().map(|value| value.spoken.clone()), "shown": [shown.x0 + node.bounds.x0, shown.y0 + node.bounds.y0, shown.x0 + node.bounds.x1, shown.y0 + node.bounds.y1] })).collect::<Vec<_>>(),
            })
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
        .map(|(role, reader)| {
            let native = reader.native();
            let (memory, followers_kept) = native.memory();
            let live = native.live_memory();
            json!({
                "role": role.0,
                "directory": memory.directory,
                "cache": memory.cache,
                "cacheCap": memory.cache_cap,
                "materialised": memory.materialised,
                "materialisedCap": memory.materialised_cap,
                "kept": memory.kept,
                "keptEpochs": memory.kept_epochs,
                "followedOwn": memory.followed_own,
                "followersKept": followers_kept,
                "lexicons": memory.lexicons,
                "facts": memory.facts,
                "marks": memory.marks,
                "hasMapReader": native.has_map_reader(),
                "live": {
                    "followedBytes": live.followed_bytes,
                    "formedCount": live.formed_count,
                    "formedBytes": live.formed_bytes,
                    "scriptedBytes": live.scripted_bytes,
                    "standingsBytes": live.standings_bytes,
                    "walksKept": live.walks_kept,
                    "windowsStocks": live.windows_stocks,
                    "windowsShutBuckets": live.windows_shut_buckets,
                    "windowsShutEntries": live.windows_shut_entries,
                    "windowsShutBytes": live.windows_shut_bytes,
                    "windowsOpenEntries": live.windows_open_entries,
                    "windowsOpenBytes": live.windows_open_bytes,
                    "windowsKeptHeld": live.windows_kept_held,
                    "windowsKeptBytes": live.windows_kept_bytes,
                    "windowsCursorBytes": live.windows_cursor_bytes,
                    "spansCount": live.spans_count,
                    "logsCount": live.logs_count,
                    "rawLogsCount": live.raw_logs_count,
                }
            })
        })
        .collect();
    let dashboard_parts: Vec<Value> = shell.dashboard.part_sources().iter().map(|(role, sources)| json!({ "role": role.0, "sources": sources })).collect();
    let area = shell.dashboard_area();
    let sources: Vec<Value> = shell.dashboard.sources().iter().map(|(_, instance)| json!({ "instance": instance.to_string(), "rows": instance.rows() })).collect();
    let mut out = json!({
        "app": app.snapshot().json().unwrap_or(Value::Null),
        "documents": { "settings": app.settings().value().json().unwrap_or(Value::Null), "layouts": app.layouts().value().json().unwrap_or(Value::Null), "notes": app.notes().value().json().unwrap_or(Value::Null) },
        "map": { "showing": showing, "given": given, "landBattles": land_battles, "waits": waits, "drawn": drawn, "refused": shell.map.refused, "layersRefused": shell.map.layers_refused, "opened": shell.map.opened, "revived": shell.map.revived, "destroyed": shell.map.destroyed, "ending": shell.maps_ending(), "place": app.map_place().map(|place| format!("{place:?}")), "popoutDrawn": shell.popout_drawn, "fullScreen": shell.full_screen().map(|full| format!("{full:?}")) },
        "dashboard": { "sources": sources, "area": [area.x0, area.y0, area.x1, area.y1], "arranged": shell.dashboard.arranged, "placed": shell.dashboard.placed, "generation": shell.dashboard.generation(), "turning": shell.dashboard.turn_counts(), "dropped": shell.dashboard.dropped, "delivered": shell.dashboard.delivered, "visible": shell.visible_widgets(), "widgets": widgets, "stats": { "requests": shell.dashboard.stats.requests, "models": shell.dashboard.stats.models, "rebuilt": shell.dashboard.stats.rebuilt, "patchBytes": shell.dashboard.stats.patch_bytes } },
        "failedSeen": shell.dashboard.failed,
        "flags": { "loaded": shell.art.loaded, "held": shell.art.held(), "released": shell.art.released, "placeholders": shell.art.placeholders, "cpuNs": shell.art.cpu_ns, "reasons": shell.art.reasons, "fallbacks": shell.art.fallbacks, "headerShield": shell.header_shield.snapshot() },
        "tooltips": shell.dashboard.tooltips().iter().filter(|(_, tip)| tip.adds()).map(|(at, tip)| json!({ "widget": at, "title": tip.title, "rows": tip.rows.iter().map(|row| json!({ "label": row.label, "value": format!("{:?}", row.value) })).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "intents": shell.intents,
        "keysGiven": shell.keys_given(),
        "focus": format!("{:?}", app.input().focus()),
        "popover": app.frames().about().map(|placement| placement.0),
        "releases": shell.releases,
        "copied": shell.copied,
        "countriesAsked": shell.countries_requests,
        "countries": shell.countries_shown().map(|((scope, list), shown)| json!({ "hour": scope.hour, "shownHour": shown, "list": list.iter().map(|c| json!({ "tag": c.tag, "slot": c.slot, "name": c.name, "art": c.art.as_deref() })).collect::<Vec<_>>() })),
        "fileFailure": match app.files().state() { app_state::files::Files::Failed { why, .. } => Some(why.clone()), _ => None },
        "appearanceInUse": { "glass": shell.tokens.appearance.glass, "chromeGlass": shell.tokens.appearance.chrome_glass, "opacity": shell.look.theme.style.opacity, "cornerScale": shell.tokens.appearance.corners.scale, "glassDrawn": shell.glass_drawn() },
        "themeInUse": { "id": shell.look.theme.id, "name": shell.look.theme.name, "mode": format!("{:?}", shell.look.mode) },
        "colourUsage": { "asked": shell.usage.asked.as_ref().map(Vec::len), "uses": shell.usage.uses.len(), "spotlight": shell.spotlight_shown(), "inspectBox": shell.inspect_shown(), "inspected": shell.usage.inspected.map(|inspected| inspected.found.is_some()) },
        "pagesSent": shell.paged,
        "repaintCauses": shell.chrome.causes(),
        "dueFor": shell.due_why,
        "heldWhilePlaying": shell.held_frames,
        "library": { "watching": shell.watched_folder().map(|folder| folder.display().to_string()), "lists": shell.lists, "opened": crate::library::opened(), "refreshesFromWatcher": shell.watched },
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
            "privateWorkingSetBytes": platform::meter::memory().private_working_set,
            "rendererGpuBytes": shell.renderer_memory().gpu.tracked_total(),
            "rendererCpuBytes": shell.renderer_memory().cpu.tracked_total(),
        },
        "accessibility": accessibility,
    });
    out["map"]["unfinished"] = json!(shell.map_waits());
    out["map"]["camera"] = json!(shell.map.drawn_from().map(|place| [place.x, place.z, place.height]));
    out["exportPreview"] = match app.export().state() {
        app_state::export::Exporting::Configuring { job, preview, .. } => {
            let state = match preview {
                app_state::export::Preview::Stale => "stale",
                app_state::export::Preview::Rendering(_) => "rendering",
                app_state::export::Preview::Shown => "shown",
                app_state::export::Preview::Failed(_) => "failed",
            };
            let (shown_hour, generation) = shell.export_preview_shown().map_or((None, None), |(hour, generation)| (Some(hour), Some(generation)));
            json!({
                "previewHour": job.preview_hour(),
                "shownHour": shown_hour,
                "generation": generation,
                "state": state,
                "renderMs": shell.export_preview_render_ms(),
                "size": job.size(),
                "widgets": job.placements().iter().map(|placement| json!({ "id": placement.id.0, "kind": placement.view.kind, "title": placement.title, "zoom": placement.zoom })).collect::<Vec<_>>(),
                "selected": app.export().selected().map(|id| id.0),
                "from": job.config.from,
                "to": job.config.to,
            })
        }
        _ => Value::Null,
    };
    out["nextDue"] = json!(shell.next_due());
    out["presses"] = json!(shell.presses);
    out
}
