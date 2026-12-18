use recording_format::census::{Census, Part};
use recording_format::{ReadAt, RecordingFile, TableId};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::{ffi::OsString, path::Path, sync::Arc};

pub const USAGE: &str = "battleplan-cli dev sizes <campaign.battleplan> [--json] [--columns]";

pub const HIDDEN: &str = "recorder.";

pub fn command(args: Vec<OsString>) -> Result<(), String> {
    let mut path = None;
    let mut as_json = false;
    let mut with_columns = false;
    for arg in args {
        match arg.to_str() {
            Some("--json") => as_json = true,
            Some("--columns") => with_columns = true,
            _ if path.is_none() => path = Some(arg),
            _ => return Err(USAGE.into()),
        }
    }
    let path = path.ok_or_else(|| USAGE.to_owned())?;
    let file = std::fs::File::open(Path::new(&path)).map_err(|error| error.to_string())?;
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(file);
    let recording = RecordingFile::open(read).map_err(|error| error.to_string())?;
    let report = report_with(&recording, with_columns).map_err(|error| error.to_string())?;
    if as_json {
        println!("{report}");
    } else {
        print_text(&report);
    }
    Ok(())
}

pub(crate) fn hours(recording: &RecordingFile) -> u64 {
    recording.runs().iter().map(|run| u64::try_from(run.through - run.first + 1).unwrap_or(0)).sum()
}

pub(crate) fn table_name(recording: &RecordingFile, table: TableId) -> String {
    match table {
        TableId::Recorded(_) => table.recorded().map_or_else(|| format!("{table:?}"), |id| format!("{id:?}")),
        TableId::Form(form) => recording.root().forms.get(usize::from(form.0)).map_or_else(|| format!("{table:?}"), |decl| decl.name.clone()),
        TableId::Carry(form) => recording.root().forms.get(usize::from(form.0)).map_or_else(|| format!("{table:?}"), |decl| format!("Carry({})", decl.name)),
    }
}

fn per_hour(bytes: u64, hours: u64) -> f64 {
    if hours == 0 { 0.0 } else { bytes as f64 / hours as f64 }
}

pub(crate) fn summed(census: &Census, recording: &RecordingFile) -> (BTreeMap<Part, u64>, BTreeMap<String, BTreeMap<Part, u64>>, u64) {
    let mut tables: BTreeMap<String, BTreeMap<Part, u64>> = BTreeMap::new();
    let mut hidden = 0;
    for counted in &census.parts {
        let name = match (counted.place.table, &counted.place.name) {
            (Some(table), _) => Some(table_name(recording, table)),
            (None, Some(name)) => Some(name.clone()),
            (None, None) => None,
        };
        if let Some(name) = name {
            if name.starts_with(HIDDEN) {
                hidden += counted.bytes;
            }
            if counted.place.table.is_some() {
                *tables.entry(name).or_default().entry(counted.part).or_default() += counted.bytes;
            }
        }
    }
    (census.by_part(), tables, hidden)
}

pub(crate) fn report(recording: &RecordingFile) -> Result<Value, recording_format::Refused> {
    report_with(recording, false)
}

pub(crate) fn report_with(recording: &RecordingFile, with_columns: bool) -> Result<Value, recording_format::Refused> {
    let census = recording.census()?;
    let hours = hours(recording);
    let (parts, tables, hidden) = summed(&census, recording);
    let mut col_names: BTreeMap<(String, u32), String> = BTreeMap::new();
    let mut col_bytes: BTreeMap<String, BTreeMap<u32, u64>> = BTreeMap::new();
    if with_columns {
        for held in recording.runs() {
            let dir = recording.run_dir(held.run)?;
            for table in &dir.tables {
                let tname = table_name(recording, table.spec.table);
                for (at, col) in table.spec.columns.iter().enumerate() {
                    col_names.entry((tname.clone(), at as u32)).or_insert_with(|| format!("{:?}:{:?}", col.field, col.kind));
                }
            }
        }
        for counted in &census.parts {
            if let (Some(table), Some(col)) = (counted.place.table, counted.place.column) {
                let tname = table_name(recording, table);
                *col_bytes.entry(tname).or_default().entry(col).or_default() += counted.bytes;
            }
        }
    }
    let kinds: Map<String, Value> = parts.iter().map(|(part, bytes)| (part.name().to_owned(), json!(bytes))).collect();
    let mut by_table: Vec<Value> = tables
        .iter()
        .map(|(name, parts)| {
            let total: u64 = parts.values().sum();
            let kinds: Map<String, Value> = parts.iter().map(|(part, bytes)| (part.name().to_owned(), json!(bytes))).collect();
            let mut obj = json!({ "table": name, "bytes": total, "bytes_per_hour": per_hour(total, hours), "parts": kinds });
            if with_columns {
                let mut cols: Vec<(String, u64)> = col_bytes
                    .get(name)
                    .into_iter()
                    .flatten()
                    .map(|(&idx, &bytes)| {
                        let cname = col_names.get(&(name.clone(), idx)).cloned().unwrap_or_else(|| format!("col{idx}"));
                        (cname, bytes)
                    })
                    .collect();
                cols.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
                let cmap: Map<String, Value> = cols.into_iter().map(|(k, v)| (k, json!(v))).collect();
                obj["columns"] = Value::Object(cmap);
            }
            obj
        })
        .collect();
    by_table.sort_by_key(|table| std::cmp::Reverse(table["bytes"].as_u64().unwrap_or(0)));
    Ok(json!({
        "hours": hours,
        "runs": recording.runs().len(),
        "file_bytes": census.length,
        "file_bytes_per_hour": per_hour(census.length, hours),
        "counted_bytes": census.total(),
        "recorder_hidden_bytes": hidden,
        "parts": kinds,
        "tables": by_table,
    }))
}

fn print_text(report: &Value) {
    println!(
        "hours={} runs={} file_bytes={} bytes_per_hour={:.1} recorder_hidden_bytes={}",
        report["hours"],
        report["runs"],
        report["file_bytes"],
        report["file_bytes_per_hour"].as_f64().unwrap_or(0.0),
        report["recorder_hidden_bytes"]
    );
    for (part, bytes) in report["parts"].as_object().into_iter().flatten() {
        println!("{part}: {bytes}");
    }
    println!("table bytes bytes_per_hour");
    for table in report["tables"].as_array().into_iter().flatten() {
        println!("{} {} {:.1}", table["table"].as_str().unwrap_or_default(), table["bytes"], table["bytes_per_hour"].as_f64().unwrap_or(0.0));
    }
}
