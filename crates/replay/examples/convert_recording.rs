use std::collections::BTreeSet;
use std::env;
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use recorder_forms::cache::stale_forms;
use recorder_forms::rebuild::RebuildOptions;
use recording_format::{CUTOVER_FORMAT, ColumnKind, RecordingFile};
use replay::campaign::recorded::{Recorded, convert_v18_to_v19, rebuild_forms_file};
use replay_data::rows::{LOGS, TableId as RecordedTable};

fn dump_schema(path: &PathBuf) -> io::Result<()> {
    let mut tables = Vec::new();
    for table in RecordedTable::ALL {
        let shape = if LOGS.contains(&table) { "log" } else { "state" };
        let columns: Vec<serde_json::Value> = table
            .schema()
            .iter()
            .enumerate()
            .map(|(idx, &kind)| {
                let stored = match ColumnKind::of(kind) {
                    ColumnKind::Number => "number",
                    ColumnKind::Bytes => "bytes",
                };
                serde_json::json!({
                    "name": table.field_name(idx).unwrap_or(""),
                    "kind": format!("{kind:?}"),
                    "stored": stored,
                })
            })
            .collect();
        tables.push(serde_json::json!({
            "id": table as u16,
            "name": format!("{table:?}"),
            "shape": shape,
            "key_bits": table.key_bits(),
            "columns": columns,
        }));
    }
    let doc = serde_json::json!({
        "cutover_format": CUTOVER_FORMAT,
        "tables": tables,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(io::Error::other)?;
    std::fs::write(path, format!("{text}\n"))
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("dump-schema") => {
            let dst = PathBuf::from(args.get(2).expect("output json path"));
            dump_schema(&dst)?;
            println!("Wrote schema baseline to {}", dst.display());
        }
        Some("convert") => {
            let src = PathBuf::from(args.get(2).expect("src v18 path"));
            let dst = PathBuf::from(args.get(3).expect("dst v19 path"));
            let t0 = Instant::now();
            let report = convert_v18_to_v19(&src, &dst)?;
            let elapsed = t0.elapsed();
            let opened = RecordingFile::open(Arc::new(File::open(&dst)?)).map_err(io::Error::from)?;
            let stale = stale_forms(&opened);
            let recorded = Recorded::open_path(&dst)?;
            println!(
                "Converted {} -> {} in {:.2}s (format={}, runs={}, hours={}, rebuilt={}, fresh={}, orphans={}, stale_after={}, spans={})",
                src.display(),
                dst.display(),
                elapsed.as_secs_f64(),
                opened.format(),
                report.runs,
                report.total_hours,
                report.rebuilt_groups,
                report.fresh_groups,
                report.dropped_orphans,
                stale.groups.len(),
                recorded.index.len(),
            );
        }
        Some("rebuild") => {
            let src = PathBuf::from(args.get(2).expect("src v19 path"));
            let dst = PathBuf::from(args.get(3).expect("dst v19 path"));
            let mut force = BTreeSet::new();
            if args.get(4).map(String::as_str) == Some("--force")
                && let Some(list) = args.get(5)
            {
                for item in list.split(',').filter(|s| !s.is_empty()) {
                    force.insert(item.to_owned());
                }
            }
            let opts = RebuildOptions { force_stale: force, ..RebuildOptions::default() };
            let t0 = Instant::now();
            let report = rebuild_forms_file(&src, &dst, &opts)?;
            let elapsed = t0.elapsed();
            let opened = RecordingFile::open(Arc::new(File::open(&dst)?)).map_err(io::Error::from)?;
            let stale = stale_forms(&opened);
            println!(
                "Rebuilt {} -> {} in {:.2}s (runs={}, hours={}, rebuilt={}, fresh={}, orphans={}, stale_after={})",
                src.display(),
                dst.display(),
                elapsed.as_secs_f64(),
                report.runs,
                report.total_hours,
                report.rebuilt_groups,
                report.fresh_groups,
                report.dropped_orphans,
                stale.groups.len(),
            );
        }
        _ => {
            eprintln!("Usage:\n  convert <src_v18> <dst_v19>\n  rebuild <src_v19> <dst_v19> [--force g1,g2]\n  dump-schema <dst.json>");
            std::process::exit(2);
        }
    }
    Ok(())
}
