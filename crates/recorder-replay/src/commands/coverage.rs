use replay::campaign::recorded::Recorded;
use replay_capture_spool::commands;
use replay_data::event_feed_rows::EventFeedCoverage;
use replay_data::rows::{EquipmentDestructionCoverage, MapEventFamily, Recorded as Field, RowCodec, TableId, TableRows};
use replay_frame::frame::{SharedView, TableView};
use replay_recording::control::ControlRecord;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::Path,
};

fn problems(replay: &Recorded) -> Vec<String> {
    let mut problems = Vec::new();
    if replay.unsaved() {
        problems.push("The newest revision has not been saved".into());
    }
    if !replay.content_verified() {
        problems.push("The loaded content was not verified".into());
    }
    if replay.facts().is_none_or(<[u8]>::is_empty) {
        problems.push("The recording has no game facts".into());
    }
    if replay.damaged_parts != 0 {
        problems.push(format!("{} damaged parts", replay.damaged_parts));
    }
    for note in &replay.recovery_notes {
        if !crate::replay_io::is_restart(note) {
            problems.push(format!("segment {}: {}", note.segment, note.reason));
        }
    }
    for gap in &replay.gaps {
        problems.push(format!("branch {} hours {}..={}: {}", gap.branch, gap.first_hour, gap.last_hour, gap.reason));
    }
    for stop in &replay.stops {
        problems.push(format!("branch {} stopped after {:?}: {}", stop.branch, stop.last_hour, stop.reason));
    }
    for control in replay.controls.iter() {
        match control {
            ControlRecord::GapSummary { session, dropped_frames, reason } =>
                problems.push(format!("session {session} dropped {dropped_frames} frames: {reason}")),
            ControlRecord::Partial { session, reason, failed_hour } =>
                problems.push(format!("session {session} partial at {failed_hour:?}: {reason}")),
            ControlRecord::EventLoss { branch, after_hour, hour, .. } =>
                problems.push(format!("branch {branch} events lost between {after_hour} and {hour}")),
            ControlRecord::ClockWitness { .. } | ControlRecord::Detach { .. } | ControlRecord::PlayerCommands { .. } => {}
        }
    }
    problems
}

fn command_coverage(analysis: &commands::Analysis) -> Value {
    let players = &analysis.players;
    let observed = analysis.recorded && !players.is_empty();
    let complete = players.iter().filter(|player| player.coverage_complete).count();
    let orders = (observed && complete == players.len())
        .then(|| players.iter().map(|player| player.confirmed_orders).sum::<u64>());
    let paused = if observed {
        players.iter().map(|player| player.paused_orders).sum::<Option<u64>>()
    } else {
        None
    };
    json!({
        "recorded": analysis.recorded,
        "lost": analysis.lost_observations,
        "unattributed": analysis.unattributed_commands,
        "players": players.len(),
        "complete": complete,
        "apm": players.iter().filter(|player| player.apm.is_some()).count(),
        "confirmed_orders": orders,
        "paused_orders": paused,
        "paused_orders_unavailable": players.iter().filter(|player| player.paused_orders.is_none()).count(),
        "paused_unresolved_commands": players.iter().map(|player| player.paused_unresolved_commands).sum::<u64>(),
        "unresolved_commands": players.iter().map(|player| player.unresolved_commands).sum::<u64>(),
        "unclassified_commands": players.iter().map(|player| player.unclassified_commands).sum::<u64>(),
        "incomplete_clock": analysis.clock.iter().filter(|change| !change.complete).count(),
    })
}

fn header(replay: &Recorded) -> io::Result<Value> {
    let mut branches = Vec::new();
    for branch in &replay.branches {
        let analysis = commands::analyze(&replay.sessions, &replay.controls, branch.id)?;
        branches.push(json!({
            "id": branch.id, "first": branch.first_hour,
            "commands": command_coverage(&analysis),
        }));
    }
    let identity = &replay.identity;
    let tables: BTreeMap<_, _> = TableId::ALL.into_iter().map(|table| (format!("{table:?}"), table as u16)).collect();
    let retired: Vec<_> = TableId::ALL.into_iter().filter(|table| table.retired()).map(|table| format!("{table:?}")).collect();
    let omitted: Vec<_> = replay_data::scope::omitted(replay.capture_mode).map(|table| format!("{table:?}")).collect();
    Ok(json!({
        "campaign": String::from_utf8_lossy(&replay.campaign_id),
        "format": replay.declared_format(),
        "mode": replay.capture_mode.name(),
        "game": identity.game_version,
        "language": identity.language,
        "vanilla": identity.vanilla_hash,
        "dlc": identity.dlc.iter().map(|layer| (&layer.id, layer.hash)).collect::<Vec<_>>(),
        "mods": identity.mods.iter().map(|layer| (&layer.id, layer.hash)).collect::<Vec<_>>(),
        "branches": branches, "hours": replay.hours(),
        "tables": tables, "retired": retired, "omitted": omitted, "problems": problems(replay),
    }))
}

fn key_digest(keys: impl Iterator<Item = u128>) -> Value {
    let mut digest = blake3::Hasher::new();
    for key in keys {
        digest.update(&key.to_le_bytes());
    }
    json!(digest.finalize().to_hex().to_string())
}

fn table_coverage(view: &SharedView) -> Value {
    let (rows, missing) = match &**view {
        TableView::Complete(rows) => (rows, 0),
        TableView::Truncated { rows, missing } => (rows, *missing),
        TableView::Unavailable { reason } => return json!({"unavailable": reason}),
        TableView::NotRecorded { mode } => return json!({"omitted": mode.name()}),
    };
    let mut table = json!({"rows": rows.len(), "missing": missing, "sampled": view.sampled_at()});
    if !rows.is_empty() && rows.table().key_bits() != 0 {
        table["keys"] = key_digest(rows.iter().map(|row| row.key()));
    }
    let (fields, nested) = rows.field_gaps_by_level();
    for (name, count) in fields {
        table["fields"][name] = json!(count);
    }
    for (name, count) in nested {
        table["nested"][name] = json!(count);
    }
    if let TableRows::EventFeedHistory(history) = rows {
        for row in history {
            if row.coverage != EventFeedCoverage::Complete || row.script_refusals != 0 {
                table["events"]["history"] = json!({
                    "coverage": format!("{:?}", row.coverage),
                    "reason": row.failure.as_deref().map(String::from_utf8_lossy),
                    "counted": row.counts.is_some(),
                    "outstanding": row.outstanding,
                    "refused": row.refused_script_families().collect::<Vec<_>>(),
                });
            }
        }
    }
    if let TableRows::EquipmentDestruction(losses) = rows
        && let Some((marker, amounts)) = losses.split_first()
        && let Field::Value(coverage) = marker.coverage
        && coverage != EquipmentDestructionCoverage::Complete
    {
        table["data"]["rows"] = json!(amounts.len());
        if !amounts.is_empty() {
            table["data"]["keys"] = key_digest(amounts.iter().map(RowCodec::key));
        }
        table["events"]["losses"] = json!({
            "coverage": format!("{coverage:?}"),
            "reason": marker.unavailable_reason.require("unavailable_reason").ok(),
        });
    }
    if let TableRows::MapEvents(events) = rows {
        for row in events {
            for family in MapEventFamily::ALL {
                let health = row.health(family);
                if !health.complete || health.missed != 0 {
                    table["events"][family.name()] = json!({
                        "installed": health.installed, "enabled": health.enabled, "missed": health.missed,
                        "faults": health.faults.iter().map(|fault| fault.name()).collect::<Vec<_>>(),
                    });
                }
            }
        }
    }
    table
}

pub(super) fn write(path: &Path, output: &mut impl Write) -> io::Result<()> {
    let replay = Recorded::open_newest(path)?;
    writeln!(output, "{}", header(&replay)?)?;
    let spans = replay.index.iter().collect::<Vec<_>>();
    replay.visit(
        &spans,
        &TableId::ALL,
        |_, frame| {
            let mut reading = json!({"branch": frame.branch, "hour": frame.hour, "tables": {}});
            for table in TableId::ALL {
                reading["tables"][format!("{table:?}")] = table_coverage(&frame.tables[table.index()]);
            }
            writeln!(output, "{reading}")?;
            Ok(true)
        },
        || Ok(()),
    )
}
