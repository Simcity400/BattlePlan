use super::*;

pub(super) fn finish(shell: &mut Shell) -> Result<(), String> {
    use app_state::snapshot::Request;
    shell.cancel_opening();
    shell.simulator.close();
    shell.join_analytics_refreshes();
    shell.previews.close();
    if let Some(mut worker) = shell.export_preview_worker.take() {
        worker.shutdown();
        for done in worker.finished() {
            shell.held.push(Done::ExportPreviewed { token: done.token, result: done.result, render_ms: done.render_ms });
        }
    }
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
        while shell.pool.in_flight() > 0 {
            match shell.pool.wait_until(deadline) {
                Some(done) => shell.held.push(done),
                None => break,
            }
        }
        shell.replies();
        shell.pump();
        let left: Vec<_> = shell.app.snapshot().awaiting.into_iter().filter(|awaited| matches!(awaited.request, Request::Settings | Request::Layouts | Request::Notes | Request::Simulator | Request::Files)).collect();
        if left.is_empty() && shell.pool.in_flight() == 0 && shell.held.is_empty() {
            break;
        }
        if shell.pool.in_flight() > 0 && std::time::Instant::now() >= deadline || shell.pool.in_flight() == 0 && shell.held.is_empty() {
            let doing = shell.pool.doing();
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
