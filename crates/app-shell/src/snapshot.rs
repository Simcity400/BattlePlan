use app_state::Machine;
use app_state::app::Location;
use app_state::document::Save;
use app_state::library::Listing;
use app_state::map::{MapSurface, MapView};
use app_state::session::Campaign;
use serde_json::{Value, json};

use crate::shell::Shell;

fn save<T>(state: &Save<T>) -> Value {
    match state {
        Save::Saved { .. } => json!({ "state": "saved" }),
        Save::Saving { .. } => json!({ "state": "saving" }),
        Save::Failed { why, .. } => json!({ "state": "failed", "why": why }),
    }
}

fn location(location: Location) -> String {
    match location {
        Location::Map => "map".into(),
        Location::Analytics => "analytics".into(),
        Location::Settings(section) => format!("settings/{section:?}").to_lowercase(),
    }
}

pub fn snapshot(shell: &Shell) -> Value {
    let app = &shell.app;
    let campaigns: Vec<Value> = app
        .campaigns()
        .roles()
        .map(|(role, slot)| {
            let mut out = json!({ "role": role.0, "state": slot.kind(), "path": slot.path().map(|p| p.display().to_string()) });
            match slot.state() {
                Campaign::Open { recording, branch, .. } => {
                    out["name"] = json!(recording.name);
                    out["id"] = json!(recording.id.0);
                    out["branch"] = json!(branch);
                    out["branches"] = json!(recording.branches.iter().map(|b| json!({ "id": b.id, "first": b.extent.first, "last": b.extent.last })).collect::<Vec<_>>());
                }
                Campaign::Failed { why, .. } => out["why"] = json!(why),
                Campaign::Opening { .. } | Campaign::Empty => {}
            }
            out
        })
        .collect();
    let library = match app.library().state() {
        Listing::NoFolder => json!({ "state": "no-folder" }),
        Listing::Reading { folder, entries, .. } => json!({ "state": "reading", "folder": folder.display().to_string(), "entries": entries.len() }),
        Listing::Listed { folder, entries } => json!({ "state": "listed", "folder": folder.display().to_string(), "entries": entries.iter().map(|e| json!({ "name": e.name, "path": e.path.display().to_string() })).collect::<Vec<_>>() }),
        Listing::Failed { why, .. } => json!({ "state": "failed", "why": why }),
    };
    let sample = app.sample().map(|s| json!({ "branch": s.branch, "position": s.position, "hour": s.hour(), "playing": s.playing, "hoursPerSecond": s.hours_per_second, "generation": s.generation }));
    let extent = app.playback().extent().map(|e| json!({ "first": e.first, "last": e.last }));
    let pages = app.pages();
    let arrangement = app.arrangement();
    let map = match app.map(MapSurface::Page).map(|map| map.state()) {
        None | Some(MapView::Closed { .. }) => json!({ "state": "closed" }),
        Some(MapView::Creating { .. }) => json!({ "state": "creating" }),
        Some(MapView::Ready { .. }) => json!({ "state": "ready" }),
        Some(MapView::Failed { why, .. }) => json!({ "state": "failed", "why": why }),
    };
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
                "rect": [widget.rect.x0, widget.rect.y0, widget.rect.x1, widget.rect.y1],
                "shown": [shown.x0, shown.y0, shown.x1, shown.y1],
                "body": body.map(|body| body.kind().name()),
                "lookahead": shell.dashboard.lookahead(at),
                "reason": body.and_then(|body| match body {
                    widget_core::Body::NotApplicable { reason } => Some(reason.clone()),
                    widget_core::Body::NotRecorded { reason, .. } => reason.clone(),
                    _ => None,
                }),
                "drawn": shell.dashboard.drawn(at).iter().map(|drawn| json!({ "subject": &*drawn.subject, "fact": drawn.fact, "shown": format!("{:?}", drawn.shown).to_lowercase() })).collect::<Vec<_>>(),
                "faults": widget.faults,
                "semantics": shell.dashboard.semantics(at).iter().map(|node| json!({ "role": format!("{:?}", node.role), "name": node.name, "hour": node.hour })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let bakes: Vec<Value> = shell
        .bakes
        .all()
        .map(|(recording, branch, state)| {
            let state = match state {
                crate::bake::State::Starting => json!({ "state": "starting" }),
                crate::bake::State::Running { pid } => json!({ "state": "running", "pid": pid }),
                crate::bake::State::Ended { pid, code } => json!({ "state": "ended", "pid": pid, "code": code }),
                crate::bake::State::Stopped { pid } => json!({ "state": "stopped", "pid": pid }),
                crate::bake::State::Refused { why } => json!({ "state": "refused", "why": why }),
            };
            json!({ "recording": recording.0, "branch": branch, "bake": state })
        })
        .collect();
    let counts = shell.counts;
    json!({
        "location": location(app.location()),
        "shownRole": app.campaigns().shown_role().map(|role| role.0),
        "campaigns": campaigns,
        "library": library,
        "playback": { "state": app.playback().kind(), "sample": sample, "extent": extent, "speed": app.playback().speed().label() },
        "pages": {
            "shown": pages.shown().0,
            "state": pages.kind(),
            "pages": pages.document().pages.iter().map(|page| json!({ "id": page.id.0, "label": page.label })).collect::<Vec<_>>(),
            "columns": arrangement.columns,
            "placements": pages.placements().iter().map(|p| json!({ "id": p.id.0, "kind": p.view.kind, "view": p.view.view, "cell": [p.cell.x, p.cell.y, p.cell.w, p.cell.h] })).collect::<Vec<_>>(),
        },
        "writes": { "settings": save(app.settings().state()), "layouts": save(app.layouts().state()), "notes": save(app.notes().state()) },
        "input": { "focus": format!("{:?}", app.input().focus()), "state": app.input().kind(), "hovered": shell.routed_hover().map(|s| format!("{s:?}")) },
        "startNotices": app.notices().shown().iter().map(|notice| notice.text()).collect::<Vec<_>>(),
        "notices": shell.notices,
        "map": { "page": map, "showing": showing, "refused": shell.map.refused, "opened": shell.map.opened, "destroyed": shell.map.destroyed },
        "dashboard": { "generation": shell.dashboard.generation(), "dropped": shell.dashboard.dropped, "delivered": shell.dashboard.delivered, "widgets": widgets, "stats": { "requests": shell.dashboard.stats.requests, "models": shell.dashboard.stats.models, "rebuilt": shell.dashboard.stats.rebuilt, "patchBytes": shell.dashboard.stats.patch_bytes } },
        "progress": shell.progress.as_ref().map(|(recording, branch, p)| json!({ "recording": recording.0, "branch": branch, "hoursBaked": p.hours_baked, "hours": p.hours, "daysBaked": p.days_baked, "days": p.days })),
        "bakes": bakes,
        "resources": {
            "readers": shell.readers.len(),
            "readersOpened": counts.readers_opened,
            "readersReleased": counts.readers_released,
            "readersDroppedStale": counts.readers_stale,
            "inFlight": shell.in_flight(),
        },
        "frames": { "drawn": counts.frames, "hidden": counts.hidden_turns, "idle": counts.idle_turns, "lastDrawnBecause": shell.because, "deviceLosses": counts.device_losses, "lastLoss": shell.last_lost, "lastFrameCpuNs": shell.frame_cpu_ns() },
        "exit": shell.exiting(),
        "settings": serde_json::to_value(app.settings().value()).unwrap_or(Value::Null),
        "leaving": app.leaving().kind(),
        "prompt": app.prompt().map(|prompt| json!({ "title": prompt.title, "detail": prompt.detail, "discard": prompt.discard, "keep": prompt.keep, "save": prompt.save })),
        "watching": shell.watched_folder().map(|folder| folder.display().to_string()),
        "libraryLists": shell.lists,
        "libraryRefreshesFromWatcher": shell.watched,
        "visibleWidgets": shell.visible_widgets(),
        "meter": shell.meter.iter().map(|(mode, (frames, cpu, worst))| (mode.clone(), json!({ "frames": frames, "cpuNsPerFrame": cpu.checked_div(*frames).unwrap_or(0), "worstCpuNs": worst }))).collect::<serde_json::Map<String, Value>>(),
        "memory": {
            "privateBytes": platform::meter::memory().private,
            "workingSetBytes": platform::meter::memory().working_set,
            "rendererGpuBytes": shell.renderer_memory().gpu.tracked_total(),
            "rendererCpuBytes": shell.renderer_memory().cpu.tracked_total(),
        },
        "export": { "state": app.export().kind(), "detail": format!("{:?}", app.export().state()) },
        "update": { "state": app.update().kind(), "detail": format!("{:?}", app.update().state()) },
        "files": format!("{:?}", app.files().state()),
        "accessibility": shell.chrome.tree().iter().map(|node| json!({ "depth": node.depth, "role": node.role, "label": node.label, "value": node.value })).collect::<Vec<_>>(),
    })
}
