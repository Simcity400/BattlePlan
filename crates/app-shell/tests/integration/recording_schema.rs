use std::collections::BTreeMap;
use std::path::Path;

use recording_format::{ColumnKind, Shape};
use replay_data::rows::{Kind, TableId};
use serde_json::{Value, json};

const BASELINE_FORMAT: u32 = 1;

fn column(table: TableId, at: usize, kind: Kind) -> Value {
    let name = table.field_name(at).unwrap_or_else(|| panic!("{table:?} names no field {at}"));
    let stored = match ColumnKind::of(kind) {
        ColumnKind::Number => "number",
        ColumnKind::Bytes => "bytes",
    };
    json!({ "kind": format!("{kind:?}"), "name": name, "stored": stored })
}

fn table(table: TableId) -> Value {
    let columns: Vec<Value> = table.schema().iter().enumerate().map(|(at, &kind)| column(table, at, kind)).collect();
    let shape = match recording_format::tables::shape(table) {
        Shape::State => "state",
        Shape::Log => "log",
    };
    json!({ "columns": columns, "id": table as u16, "key_bits": table.key_bits(), "name": format!("{table:?}"), "shape": shape })
}

fn schema() -> Value {
    let mut tables = TableId::ALL;
    tables.sort_by_key(|table| *table as u16);
    json!({ "format": BASELINE_FORMAT, "tables": tables.into_iter().map(table).collect::<Vec<_>>() })
}

fn by_id(schema: &Value) -> BTreeMap<u64, &Value> {
    schema["tables"].as_array().into_iter().flatten().filter_map(|table| Some((table["id"].as_u64()?, table))).collect()
}

fn named(table: &Value) -> String {
    format!("{} (id {})", table["name"].as_str().unwrap_or("?"), table["id"])
}

fn column_named(column: &Value) -> String {
    format!("{}: {}", column["name"].as_str().unwrap_or("?"), column["kind"].as_str().unwrap_or("?"))
}

fn compared(released: &Value, now: &Value) -> (Vec<String>, Vec<String>) {
    let (was, is) = (by_id(released), by_id(now));
    let mut broken = Vec::new();
    let mut added = Vec::new();
    let none = Vec::new();
    for (id, old) in &was {
        let Some(new) = is.get(id) else {
            broken.push(format!("{} is gone", named(old)));
            continue;
        };
        for key in ["name", "key_bits", "shape"] {
            if old[key] != new[key] {
                broken.push(format!("{}: its {key} changed from {} to {}", named(old), old[key], new[key]));
            }
        }
        let (before, after) = (old["columns"].as_array().unwrap_or(&none), new["columns"].as_array().unwrap_or(&none));
        for (at, column) in before.iter().enumerate() {
            match after.get(at) {
                None => broken.push(format!("{}: column {at} ({}) is gone", named(old), column_named(column))),
                Some(now) if now != column => broken.push(format!("{}: column {at} changed from {} to {}", named(old), column_named(column), column_named(now))),
                Some(_) => {}
            }
        }
        added.extend(after.iter().enumerate().skip(before.len()).map(|(at, column)| format!("{}: new column {at} ({})", named(new), column_named(column))));
    }
    added.extend(is.iter().filter(|(id, _)| !was.contains_key(*id)).map(|(_, new)| format!("new table {}", named(new))));
    (broken, added)
}

#[test]
fn every_released_recorded_table_and_column_stays_as_it_was() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("recording-format").join("schema-v1.json");
    let now = schema();
    let released: Value = match std::fs::read_to_string(&golden) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is not JSON ({e}); restore it from git", golden.display())),
        Err(_) => json!({ "format": BASELINE_FORMAT, "tables": [] }),
    };
    let (broken, added) = compared(&released, &now);
    assert!(
        broken.is_empty(),
        "{} released recorded tables or columns changed:\n  {}\nA recording made by a released build holds these tables and columns as {} lists them, and every later build must open it. A released table or column may never change, move or disappear: put it back as it was. Record something new as a new table, with the next id after the last, or as a new column after a table's last.",
        broken.len(),
        broken.join("\n  "),
        golden.display()
    );
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        let text = format!("{}\n", serde_json::to_string_pretty(&now).expect("the schema prints as JSON"));
        std::fs::write(&golden, text).unwrap_or_else(|e| panic!("{} could not be written: {e}", golden.display()));
        return;
    }
    assert!(
        added.is_empty(),
        "The recorded tables grew, which is fine:\n  {}\nRun this test once with BATTLEPLAN_BLESS=1 to add them to {}, read the change, and commit it.",
        added.join("\n  "),
        golden.display()
    );
}
