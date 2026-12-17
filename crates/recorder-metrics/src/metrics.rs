
use replay::campaign::recorded::Recorded as Recording;
use replay_recording::control::ControlRecord;
use replay_data::{BranchId, Hour, cadence::refresh_text, codec::invalid, rows::TableId};
use replay_frame::frame::TableView;
use serde_json::{Value, json};
use std::{collections::BTreeMap, ffi::OsString, io, path::Path};

pub const USAGE: &str = "battleplan-cli dev metrics <campaign.battleplan> <branch> <first-hour> <last-hour>\nbattleplan-cli dev <campaign.battleplan> <branch> <first-hour> <last-hour>";

fn number<T: std::str::FromStr>(value: &OsString) -> Result<T, String> {
    value
        .to_str()
        .ok_or_else(|| USAGE.to_owned())?
        .parse()
        .map_err(|_| USAGE.to_owned())
}

pub fn command(args: Vec<OsString>) -> Result<(), String> {
    let [path, branch, first, last] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let branch = number::<BranchId>(branch)?;
    let first = number::<Hour>(first)?;
    let last = number::<Hour>(last)?;
    let replay = Recording::open_path_cli(Path::new(path)).map_err(|error| error.to_string())?;
    let report = report(&replay, branch, first, last).map_err(|error| error.to_string())?;
    println!("{report}");
    if report["failures"]
        .as_object()
        .is_some_and(|failures| !failures.is_empty())
    {
        Err(format!(
            "requested interval has recorded failures: {}",
            report["failures"]
        ))
    } else {
        Ok(())
    }
}

pub fn percentiles_ns(values: &mut [u64]) -> Option<[u64; 3]> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some([
        values[values.len().div_ceil(2) - 1],
        values[(values.len() * 95).div_ceil(100) - 1],
        *values.last()?,
    ])
}

const NOT_RECORDED: &str = "not recorded: the recording keeps no per-hour collector timings, pool sizes or dropped-frame counters";

fn capture_counted(table: TableId) -> bool {
    !table.is_derived()
        && replay_data::format::FormatVersion::CURRENT
            .table_refusal(table)
            .is_none()
}

fn report(replay: &Recording, branch: BranchId, first: Hour, last: Hour) -> io::Result<Value> {
    if first > last {
        return Err(invalid("metrics range must be nonempty and increasing"));
    }
    let selected = replay
        .branches
        .iter()
        .find(|entry| entry.id == branch)
        .ok_or_else(|| invalid(format!("metrics branch {branch} is absent")))?;
    if let Some(partial) = replay.partial() {
        return Err(invalid(format!(
            "metrics refuse a partial recording: {partial:?}"
        )));
    }
    if !replay.recovery_notes.is_empty() {
        return Err(invalid(
            "metrics refuse recovered or damaged recording bytes",
        ));
    }
    if let Some(gap) = replay
        .gaps
        .iter()
        .find(|gap| gap.branch == branch && gap.first_hour <= last && gap.last_hour >= first)
    {
        return Err(invalid(format!(
            "metrics interval intersects a recorded gap: {}",
            gap.reason
        )));
    }
    if let Some(reason) = replay.controls.iter().find_map(|control| match control {
        ControlRecord::GapSummary {
            session, reason, ..
        } if *session == selected.session => Some(reason),
        _ => None,
    }) {
        return Err(invalid(format!(
            "metrics refuse undated frame loss: {reason}"
        )));
    }

    let mut next = i64::from(first);
    let end = i64::from(last) + 1;
    let mut hours = 0_u64;
    let mut failures = BTreeMap::<String, u64>::new();
    let spans: Vec<_> = replay
        .index
        .iter()
        .filter(|index| index.branch == branch && index.first_hour <= last && index.last_hour >= first)
        .collect();
    replay.visit(
        &spans,
        &TableId::ALL,
        |_, frame| {
            if !(first..=last).contains(&frame.hour) {
                return Ok(true);
            }
            if i64::from(frame.hour) != next {
                return Err(invalid(format!(
                    "metrics expected hour {next}, found {}",
                    frame.hour
                )));
            }
            next += 1;
            hours += 1;
            for table in TableId::ALL {
                if !capture_counted(table) {
                    continue;
                }
                let reason = match &*frame.tables[table.index()] {
                    TableView::Complete(_) | TableView::NotRecorded { .. } => continue,
                    TableView::Truncated { missing, .. } => {
                        format!("truncated: {missing} rows missing")
                    }
                    TableView::Unavailable { reason } => format!("unavailable: {reason}"),
                };
                let key = format!("{table:?} ({}): {reason}", refresh_text(table));
                *failures.entry(key).or_default() += 1;
            }
            Ok(true)
        },
        || Ok(()),
    )?;
    if next != end {
        return Err(invalid(format!("metrics missing requested hour {next}")));
    }
    Ok(json!({
        "reader_format": replay_data::FORMAT_VERSION,
        "recorded_format": replay.format.version(),
        "branch": branch,
        "hours": hours,
        "observed_first": first,
        "observed_last": last,
        "callback": NOT_RECORDED,
        "pool_bytes_max": NOT_RECORDED,
        "dropped_frames": NOT_RECORDED,
        "failures": failures,
    }))
}
