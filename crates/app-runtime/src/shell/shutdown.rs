use super::*;

pub(super) fn finish(shell: &mut Shell) -> Result<(), String> {
    use app_state::snapshot::Request;
    shell.cancel_opening();
    shell.simulator.close();
    shell.cancel_all_analytics_refreshes();
    shell.previews.close();
    let unfinished = match shell.app.leaving() {
        app_state::leaving::Leaving::Going { unfinished, .. } => unfinished.unfinished(),
        _ => String::new(),
    };
    let budget = if unfinished.is_empty() { shell.finish_budget } else { Duration::ZERO };
    let deadline = std::time::Instant::now() + budget;
    let mut failures = Vec::new();
    if !unfinished.is_empty() {
        failures.push(format!("{UNFINISHED} {unfinished}"));
    }
    shell.lane.hold(false);
    loop {
        while let Some(done) = shell.saves.wait_until(deadline) {
            shell.held.push(done);
        }
        shell.replies();
        shell.pump();
        let saved = |request: &Request| match request {
            Request::Settings | Request::Layouts | Request::Notes | Request::Simulator | Request::Folders => true,
            Request::Files => shell.app.files().saving(),
            _ => false,
        };
        let left: Vec<_> = shell.app.snapshot().awaiting.into_iter().filter(|awaited| saved(&awaited.request)).collect();
        let saving = shell.saves.in_flight() > 0;
        if left.is_empty() && !saving {
            break;
        }
        if saving && std::time::Instant::now() >= deadline || !saving && shell.held.is_empty() {
            let doing = shell.saves.doing();
            failures.push(format!("{NOT_SETTLED}: waiting for {left:?}; still running: {}", if doing.is_empty() { "nothing".to_owned() } else { doing.join(", ") }));
            break;
        }
    }
    let writes = shell.app.snapshot().writes;
    let failed: Vec<String> = [("settings", writes.settings), ("pages and layouts", writes.layouts), ("campaign notes", writes.notes), ("simulator battles", writes.simulator)].into_iter().filter(|(_, write)| write.state == "failed").map(|(name, write)| format!("the {name}: {}", write.why.unwrap_or_default())).collect();
    if !failed.is_empty() {
        failures.push(format!("{NOT_SAVED}: {}", failed.join("; ")));
    }
    if budget > Duration::ZERO {
        shell.replies();
    }
    failures.extend(shell.unconfirmed.iter().map(|(doc, warning)| format!("{UNCONFIRMED}: the {}: {warning}", doc.name())));
    if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
}
