use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{LABELS, Labels, OPTIONS};
use views::{Beside, Family, Options, Population, Program, Read, Side, View};
use widget_core::model::{Cell, Paint, RowKey, Valid};
use widget_core::{Fixed, Format, NumberFormat, TextValue, Value};
use widget_heat::{Entry, Head, MatrixBuilder, MatrixModel, Scale};

use crate::relations::{COL_FROM, COL_OPINION, COL_TO, NOT_READ, RELATIONS};

pub const UNHELD: &str = "No country holds this tag at this hour.";
const NO_FACTORIES: &str = "This view reads no factory totals (world.factories) to rank top countries.";

pub static READS: &[Read] = &[
    Read { dataset: &RELATIONS, params: &[] },
    LABELS,
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum AxisKind {
    Held(u32),
    Unheld(Arc<str>),
}

struct AxisEntry {
    key: String,
    kind: AxisKind,
    head: Head,
    sort_name: String,
}

fn slot_from_key(key: &RowKey) -> Option<u32> {
    key.as_str().rsplit_once('#').and_then(|(_, s)| s.parse().ok())
}

fn slot_from_cell(cell: &Cell) -> Option<u32> {
    let v = cell.value()?.measured()?;
    (v.scale() == 0).then(|| u32::try_from(v.trunc()).ok()).flatten()
}

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn country_meta(beside: &Beside<'_>) -> HashMap<u32, (String, Option<String>)> {
    let Some(Side::Read(state)) = beside.of(&dataset::countries::COUNTRIES) else {
        return HashMap::new();
    };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let tag_col = state.table.column(dataset::TAG.key);
    let mut out = HashMap::with_capacity(state.table.len());
    for (row_idx, row) in state.table.rows().iter().enumerate() {
        let Some(slot) = slot_from_key(&row.key) else { continue };
        let short = tag_col.and_then(|c| state.table.cell(row_idx, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        out.insert(slot, (row.key.as_str().to_owned(), short));
    }
    out
}

fn factory_totals(beside: &Beside<'_>) -> Result<HashMap<u32, i64>, String> {
    let state = match beside.of(&dataset::factories::FACTORIES) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(NO_FACTORIES.to_owned()),
    };
    if let Some(why) = &state.missing {
        return Err(format!("Top countries cannot be ranked at this hour: {why}"));
    }
    let Some(built_col) = state.table.column("all.built") else {
        return Ok(HashMap::new());
    };
    let mut out = HashMap::with_capacity(state.table.len());
    for (row_idx, row) in state.table.rows().iter().enumerate() {
        let Some(slot) = slot_from_key(&row.key) else { continue };
        if let Some(v) = state.table.cell(row_idx, built_col).value().and_then(Value::measured) {
            let total = i64::try_from(v.trunc()).unwrap_or(i64::MAX);
            let entry = out.entry(slot).or_insert(0);
            *entry = (*entry).max(total);
        }
    }
    Ok(out)
}

fn held_entry(slot: u32, labels: &Labels, meta: &HashMap<u32, (String, Option<String>)>) -> AxisEntry {
    let (name, paint, art) = labels.who(u64::from(slot));
    let (key, short) = meta.get(&slot).cloned().unwrap_or_else(|| (format!("#{slot}"), None));
    let sort_name = name.text().map(|t| t.as_str().to_owned()).or_else(|| short.clone()).unwrap_or_else(|| key.clone());
    let mut head = Head::new(name);
    if let Some(art) = art {
        head = head.art(art);
    }
    if let Some(paint) = data_paint(paint) {
        head = head.paint(paint);
    }
    if let Some(short) = short.as_deref() {
        head = head.short(short);
    }
    AxisEntry { key, kind: AxisKind::Held(slot), head, sort_name }
}

fn unheld_entry(tag: &str) -> AxisEntry {
    let name = TextValue::from_option(Some(tag), reason(UNHELD));
    let head = Head::new(name).short(tag);
    AxisEntry { key: format!("unheld:{tag}"), kind: AxisKind::Unheld(Arc::from(tag)), head, sort_name: tag.to_owned() }
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let from_col = state.table.column(COL_FROM).ok_or_else(|| format!("diplomacy.relations is missing column {COL_FROM}"))?;
    let to_col = state.table.column(COL_TO).ok_or_else(|| format!("diplomacy.relations is missing column {COL_TO}"))?;
    let opinion_col = state.table.column(COL_OPINION).ok_or_else(|| format!("diplomacy.relations is missing column {COL_OPINION}"))?;

    let mut owner_default: HashMap<u32, Value> = HashMap::new();
    let mut pairs: HashMap<(u32, u32), Value> = HashMap::new();
    for row_idx in 0..state.table.len() {
        let Some(from_slot) = slot_from_cell(state.table.cell(row_idx, from_col)) else { continue };
        let opinion = state.table.cell(row_idx, opinion_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ)));
        match state.table.cell(row_idx, to_col) {
            Cell::Empty => {
                owner_default.insert(from_slot, opinion);
            }
            other => {
                if let Some(to_slot) = slot_from_cell(other) {
                    pairs.insert((from_slot, to_slot), opinion);
                }
            }
        }
    }

    let labels = Labels::of(beside);
    let meta = country_meta(beside);
    let chosen = options.countries(COUNTRIES.name);
    let follow = options.country(FOLLOW.name);
    let top = options.count(TOP.name);

    let mut held_slots: BTreeSet<u32> = BTreeSet::new();
    let mut unheld_tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let add_tag = |tag: &str, held: &mut BTreeSet<u32>, unheld: &mut BTreeSet<Arc<str>>| {
        let slots = labels.slots(tag);
        if slots.is_empty() {
            unheld.insert(Arc::from(tag));
        } else {
            for slot in slots {
                if let Ok(slot) = u32::try_from(slot) {
                    held.insert(slot);
                }
            }
        }
    };

    if !chosen.is_empty() {
        for tag in chosen {
            add_tag(tag, &mut held_slots, &mut unheld_tags);
        }
        if let Some(tag) = follow {
            add_tag(tag, &mut held_slots, &mut unheld_tags);
        }
    } else {
        let mut candidates: Vec<u32> = owner_default.keys().copied().collect();
        if let Some(limit) = top {
            let totals = factory_totals(beside)?;
            candidates.sort_by(|a, b| {
                let fa = totals.get(a).copied().unwrap_or(0);
                let fb = totals.get(b).copied().unwrap_or(0);
                fb.cmp(&fa).then_with(|| a.cmp(b))
            });
            candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        }
        held_slots.extend(candidates);
        if let Some(tag) = follow {
            add_tag(tag, &mut held_slots, &mut unheld_tags);
        }
    }

    let mut entries: Vec<AxisEntry> = held_slots.into_iter().map(|slot| held_entry(slot, &labels, &meta)).chain(unheld_tags.iter().map(|tag| unheld_entry(tag))).collect();
    entries.sort_by(|a, b| a.sort_name.cmp(&b.sort_name).then_with(|| a.key.cmp(&b.key)));

    let scale = Scale::diverging(Format::Number(NumberFormat::new(0).signed())).around(Fixed::ZERO);
    let mut b = MatrixBuilder::new(hour, scale);
    b.corner("Opinion").own("Self");
    for entry in &entries {
        b.column(&entry.key, entry.head.clone());
    }
    for row_entry in &entries {
        let mut row = b.row(&row_entry.key, row_entry.head.clone());
        let absent = match &row_entry.kind {
            AxisKind::Held(slot) => owner_default.get(slot).cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ))),
            AxisKind::Unheld(_) => Value::NotRecorded(reason(UNHELD)),
        };
        row = row.absent(Entry::value(absent));
        for col_entry in &entries {
            if col_entry.key == row_entry.key {
                continue;
            }
            match (&row_entry.kind, &col_entry.kind) {
                (AxisKind::Held(_), AxisKind::Unheld(_)) => {
                    row = row.cell(&col_entry.key, Entry::value(Value::NotRecorded(reason(UNHELD))));
                }
                (AxisKind::Held(from), AxisKind::Held(to)) => {
                    if let Some(val) = pairs.get(&(*from, *to)) {
                        row = row.cell(&col_entry.key, Entry::value(val.clone()));
                    }
                }
                (AxisKind::Unheld(_), _) => {}
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "diplomatic-relations",
    view: "default",
    title: "Diplomatic relations",
    group: "Diplomacy",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::HeatMatrix(project),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::relations::table_columns;
    use dataset::rows::{count, reason};
    use views::{OptionValue, Side};
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Fixed, Format, Text, TextValue, Value};
    use widget_heat::{Entry, MatrixModel};

    fn missing_role_paint() -> Paint {
        use crate::make_campaign;
        use crate::test_support::capture_states;
        use dataset::Facts;
        use dataset::testing::{holder, snapshot};
        use replay_data::rows::{TableId, TagNameRow};
        let campaign = make_campaign!(Facts::default(), 1, vec![(0, 0, 0)], |s, _| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 100), holder("KQB", 2, 1, 100)]);
        });
        let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
        let states = capture_states(&campaign, &dataset::countries::DATASET, &instance);
        let col = states[0].table.column(dataset::PAINT.key).unwrap();
        states[0].table.cell(0, col).paint().expect("dual-tag slot carries Paint::Role")
    }

    fn known_text(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn countries_state(entries: &[(u32, &str, &str, Paint)]) -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        for &(slot, tag, name, paint) in entries {
            let art = Cell::Art(dataset::art::flag([tag], tag));
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known_text(name), Cell::Paint(paint), art, known_text(tag)]).unwrap();
        }
        Arc::new(State::new(table))
    }

    fn factories_state(entries: &[(u32, &str, i64)]) -> Arc<State> {
        let mut table = Table::new(vec![
            Column::new(dataset::NAME.key, dataset::NAME.label),
            Column::new("all.built", "Factories").format(Format::Integer),
        ]);
        for &(slot, tag, built) in entries {
            table.push(RowKey::new(format!("{tag}#{slot}")), vec![known_text(tag), count(Some(built), None, None)]).unwrap();
        }
        Arc::new(State::new(table))
    }

    fn relations_state(owners: &[(u32, Value)], pairs: &[(u32, u32, Value)]) -> State {
        let mut table = Table::new(table_columns());
        for (slot, default) in owners {
            table.push(RowKey::new(slot.to_string()), vec![count(Some(i64::from(*slot)), None, None), Cell::Empty, Cell::Value(default.clone())]).unwrap();
        }
        for (from, to, val) in pairs {
            table.push(
                RowKey::new(format!("{from}>{to}")),
                vec![count(Some(i64::from(*from)), None, None), count(Some(i64::from(*to)), None, None), Cell::Value(val.clone())],
            ).unwrap();
        }
        State::new(table)
    }

    fn entry_at<'a>(model: &'a MatrixModel, row: &str, col: &str) -> &'a Entry {
        let r = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("missing matrix row {row}"));
        let cells_col = model.rows.column("cells").unwrap();
        let absent_col = model.rows.column("absent").unwrap();
        let entries = model.rows.get(r, cells_col).unwrap().entries();
        if let Ok(i) = entries.binary_search_by(|(k, _)| (**k).cmp(col)) {
            return &entries[i].1;
        }
        model.rows.get(r, absent_col).unwrap().entry().unwrap()
    }

    #[test]
    fn matrix_projects_opinions_missing_coverage_role_paint_and_top_ranking() {
        let countries = countries_state(&[
            (0, "KQA", "Zedland", Paint::Series(0)),
            (1, "KQB", "Bexmark", missing_role_paint()),
            (2, "KQC", "Qorval", Paint::Series(2)),
        ]);
        let factories = factories_state(&[(0, "KQA", 50), (1, "KQB", 30), (2, "KQC", 10)]);
        let state = relations_state(
            &[(0, Value::Zero), (1, Value::NotRecorded(reason(NOT_READ))), (2, Value::Zero)],
            &[(0, 1, Value::known(Fixed::integer(65))), (0, 2, Value::known(Fixed::integer(-40)))],
        );
        let sides = [Side::Read(countries), Side::Read(factories)];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();

        let model = project(&options, &state, &Population::default(), &beside, 100).unwrap();
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["KQB#1", "KQA#0"], "top 2 by factories, ordered by display name");
        assert_eq!(entry_at(&model, "KQA#0", "KQB#1"), &Entry::Value(Value::known(Fixed::integer(65))));
        assert!(matches!(entry_at(&model, "KQB#1", "KQA#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str() == NOT_READ));
    }

    #[test]
    fn chosen_unheld_tag_marks_its_row_and_column_not_recorded_never_zero() {
        let countries = countries_state(&[(0, "KQA", "Zedland", Paint::Series(0))]);
        let factories = factories_state(&[(0, "KQA", 50)]);
        let state = relations_state(&[(0, Value::Zero)], &[]);
        let sides = [Side::Read(countries), Side::Read(factories)];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KQA"), Arc::from("KQX")]))]).unwrap();

        let model = project(&options, &state, &Population::default(), &beside, 100).unwrap();
        assert!(matches!(entry_at(&model, "KQA#0", "unheld:KQX"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("No country holds")));
        assert!(matches!(entry_at(&model, "unheld:KQX", "KQA#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("No country holds")));
    }

    #[test]
    fn refused_relations_or_missing_factories_for_top_returns_named_error() {
        let countries = countries_state(&[(0, "KQA", "Zedland", Paint::Series(0))]);
        let missing_factories = Arc::new(State::with_missing(Table::default(), "Country factories not recorded at this hour"));
        let state = relations_state(&[(0, Value::Zero)], &[]);
        let sides = [Side::Read(Arc::clone(&countries)), Side::Read(missing_factories)];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options([("top".to_owned(), OptionValue::Count(Some(5)))]).unwrap();
        let why = project(&options, &state, &Population::default(), &beside, 100).unwrap_err();
        assert!(why.contains("Country factories not recorded"), "got {why}");

        let refused_state = State::with_missing(Table::default(), "Diplomatic opinions are not known at this hour");
        let why_rel = project(&options, &refused_state, &Population::default(), &beside, 100).unwrap_err();
        assert!(why_rel.contains("Diplomatic opinions are not known"), "got {why_rel}");
    }
}
