use std::collections::BTreeMap;
use std::path::PathBuf;

use replay_data::rows::{Kind, TableId};
use serde_json::{Value, json};

use crate::cell::ColumnKind;
use crate::directory::Shape;

const BASELINE_FORMAT: u32 = 1;
const FACTS: [&str; 4] = ["kind", "name", "step", "stored"];
const FIRST_FACTS: [&str; 3] = ["kind", "name", "stored"];
const ELEMENTS: usize = 64;

fn column(table: TableId, at: usize, kind: Kind) -> Value {
    let name = table.field_name(at).unwrap_or_else(|| panic!("{table:?} names no field {at}"));
    let stored = match ColumnKind::of(kind) {
        ColumnKind::Number => "number",
        ColumnKind::Bytes => "bytes",
    };
    let mut column = json!({ "kind": format!("{kind:?}"), "name": name, "stored": stored });
    if let Some(step) = table.display_step(at) {
        column["step"] = json!(step.raw());
        let elements: Vec<usize> = (0..ELEMENTS).filter(|&element| step.applies(element)).collect();
        if elements.len() < ELEMENTS {
            column["stepElements"] = json!(elements);
        }
    }
    column
}

fn table(table: TableId) -> Value {
    let columns: Vec<Value> = table.schema().iter().enumerate().map(|(at, &kind)| column(table, at, kind)).collect();
    let shape = match crate::tables::shape(table) {
        Shape::State => "state",
        Shape::Log => "log",
    };
    json!({ "columns": columns, "id": table as u16, "key_bits": table.key_bits(), "name": format!("{table:?}"), "shape": shape })
}

fn schema() -> Value {
    let mut tables = TableId::ALL;
    tables.sort_by_key(|table| *table as u16);
    json!({ "facts": FACTS, "format": BASELINE_FORMAT, "tables": tables.into_iter().map(table).collect::<Vec<_>>() })
}

fn facts(schema: &Value) -> Vec<&str> {
    schema["facts"].as_array().map_or_else(|| FIRST_FACTS.to_vec(), |facts| facts.iter().filter_map(Value::as_str).collect())
}

fn fact<'a>(column: &'a Value, fact: &str) -> [&'a Value; 2] {
    match fact {
        "step" => [&column["step"], &column["stepElements"]],
        _ => [&column[fact], &Value::Null],
    }
}

fn by_id(schema: &Value) -> BTreeMap<u64, &Value> {
    schema["tables"].as_array().into_iter().flatten().filter_map(|table| Some((table["id"].as_u64()?, table))).collect()
}

fn named(table: &Value) -> String {
    format!("{} (id {})", table["name"].as_str().unwrap_or("?"), table["id"])
}

fn column_named(column: &Value) -> String {
    let step = match (&column["step"], column["stepElements"].as_array()) {
        (Value::Null, _) => String::new(),
        (step, None) => format!(", stored in steps of {step}"),
        (step, Some(elements)) => format!(", elements {} stored in steps of {step}", elements.iter().map(Value::to_string).collect::<Vec<_>>().join(", ")),
    };
    format!("{}: {}{step}", column["name"].as_str().unwrap_or("?"), column["kind"].as_str().unwrap_or("?"))
}

fn compared(released: &Value, now: &Value) -> (Vec<String>, Vec<String>) {
    let (known, recorded) = (facts(released), facts(now));
    let fresh: Vec<&str> = recorded.iter().copied().filter(|name| !known.contains(name)).collect();
    let kept: Vec<&str> = known.iter().copied().filter(|name| recorded.contains(name)).collect();
    let mut broken: Vec<String> = known.iter().filter(|name| !recorded.contains(name)).map(|name| format!("the schema no longer records each column's {name}")).collect();
    let mut added: Vec<String> = fresh.iter().map(|name| format!("the schema records each column's {name} for the first time")).collect();
    let (was, is) = (by_id(released), by_id(now));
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
            let Some(current) = after.get(at) else {
                broken.push(format!("{}: column {at} ({}) is gone", named(old), column_named(column)));
                continue;
            };
            if kept.iter().any(|name| fact(column, name) != fact(current, name)) {
                broken.push(format!("{}: column {at} changed from {} to {}", named(old), column_named(column), column_named(current)));
            } else if fresh.iter().any(|name| fact(current, name) != [&Value::Null, &Value::Null]) {
                added.push(format!("{}: column {at} is now listed as {}", named(new), column_named(current)));
            }
        }
        added.extend(after.iter().enumerate().skip(before.len()).map(|(at, column)| format!("{}: new column {at} ({})", named(new), column_named(column))));
    }
    added.extend(is.iter().filter(|(id, _)| !was.contains_key(*id)).map(|(_, new)| format!("new table {}", named(new))));
    (broken, added)
}

#[test]
fn every_released_recorded_table_and_column_stays_as_it_was() {
    let golden = std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from).join("schema-v1.json");
    let lost = |why: String| -> ! {
        panic!(
            "{} {why}. It lists every table and column released recordings hold, so it is never written from scratch: restore it from git (`git checkout -- crates/recording-format/schema-v1.json`) and run this test again.",
            golden.display()
        )
    };
    let text = std::fs::read_to_string(&golden).unwrap_or_else(|e| lost(format!("could not be read ({e})")));
    let released: Value = serde_json::from_str(&text).unwrap_or_else(|e| lost(format!("is not JSON ({e})")));
    if released["tables"].as_array().is_none_or(Vec::is_empty) {
        lost("lists no tables".to_owned());
    }
    let now = schema();
    let (broken, added) = compared(&released, &now);
    assert!(
        broken.is_empty(),
        "{} released recorded tables or columns changed:\n  {}\nA recording made by a released build holds these tables and columns as {} lists them, and every later build must open it. A released table or column may never change, move or disappear, and neither may the step its numbers are stored in: put it back as it was. Record something new as a new table, with the next id after the last, or as a new column after a table's last.",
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
