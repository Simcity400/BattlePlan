use dataset::State;
use views::matrix::{MatrixLook, ORDER, Rank, Ranking, matrix};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::LABELS;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::{Fixed, Format, NumberFormat};
use widget_models::heat::{MatrixModel, Scale};

use crate::relations::{COL_OPINION, NOT_READ, RELATIONS};

pub const UNHELD: &str = "This country was not held at this hour.";
const NO_FACTORIES: &str = "This view reads no factory totals (world.factories) to rank top countries.";

pub static READS: &[Read] = &[
    Read { dataset: &RELATIONS, params: &[] },
    LABELS,
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
];

fn opinion() -> Scale {
    Scale::diverging(Format::Number(NumberFormat::new(0).signed())).around(Fixed::ZERO).unit("Opinion")
}

pub const LOOK: MatrixLook = MatrixLook {
    value: COL_OPINION,
    names: &dataset::countries::COUNTRIES,
    scale: opinion,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: Some(Rank { by: &dataset::factories::FACTORIES, column: "all.built", none: NO_FACTORIES }),
    facts: &[],
    figure: Some("{row}'s Opinion Of {column}"),
    reverse: Some("{column}'s Opinion Of {row}"),
    total: None,
    drill: None,
    status: None,
    round: None,
    axes: ("From", "Towards"),
};

const OPTIONS: &[views::OptionSpec] = &[TOP, FOLLOW, COUNTRIES, ORDER, views::chart::LEGEND, views::chart::HIDDEN];

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    matrix(&LOOK, Ranking::Look, options, state, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "diplomatic-relations",
    view: "default",
    title: "Diplomatic Relations",
    group: "Diplomacy",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::relations::table_columns;
    use dataset::rows::{count, reason};
    use views::{OptionValue, Side};
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Fixed, Format, Text, TextValue, Value};
    use widget_models::heat::{Entry, MatrixModel};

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
        assert_eq!(keys, ["KQA#0", "KQB#1"], "top 2 by factories, most first");
        let columns: Vec<&str> = model.columns.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(columns, keys, "the same countries in the same order on both axes");
        assert_eq!(entry_at(&model, "KQA#0", "KQB#1"), &Entry::Value(Value::known(Fixed::integer(65))));
        assert!(matches!(entry_at(&model, "KQB#1", "KQA#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str() == NOT_READ));
    }

    #[test]
    fn a_saved_order_holds_on_both_axes_and_a_removed_country_leaves_both() {
        let countries = countries_state(&[
            (0, "KQA", "Zedland", Paint::Series(0)),
            (1, "KQB", "Bexmark", Paint::Series(1)),
            (2, "KQC", "Qorval", Paint::Series(2)),
        ]);
        let factories = factories_state(&[(0, "KQA", 50), (1, "KQB", 30), (2, "KQC", 10)]);
        let state = relations_state(&[(0, Value::Zero), (1, Value::Zero), (2, Value::Zero)], &[(0, 1, Value::known(Fixed::integer(65))), (1, 0, Value::known(Fixed::integer(-12)))]);
        let sides = [Side::Read(countries), Side::Read(factories)];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let axes = |given: Vec<(String, OptionValue)>| {
            let model = project(&DEFAULT.options(given).unwrap(), &state, &Population::default(), &beside, 100).unwrap();
            let rows: Vec<String> = model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
            let columns: Vec<String> = model.columns.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
            assert_eq!(rows, columns, "Self stays on the diagonal");
            rows
        };
        let saved = OptionValue::Rows(vec![Arc::from("KQC#2"), Arc::from("KQA#0")]);
        assert_eq!(axes(vec![("countryOrder".to_owned(), saved.clone())]), ["KQC#2", "KQA#0", "KQB#1"], "the saved order leads and a country not in it follows");
        let removed = OptionValue::Countries(vec![Arc::from("KQA"), Arc::from("KQC")]);
        assert_eq!(axes(vec![("countries".to_owned(), removed), ("countryOrder".to_owned(), saved)]), ["KQC#2", "KQA#0"], "a removed country leaves both axes");
        let model = project(&DEFAULT.options([]).unwrap(), &state, &Population::default(), &beside, 100).unwrap();
        let i = model.rows.position(&RowKey::from("KQA#0")).unwrap();
        let tips = widget_models::heat::cell_tips(&model, i, "KQB#1");
        assert!(tips.iter().any(|t| t.label == "Bexmark's Opinion Of Zedland" && t.value == widget_data::tooltip::TipValue::Figure("\u{2212}12".into())), "the hover gives the other side's opinion: {tips:?}");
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
        assert!(matches!(entry_at(&model, "KQA#0", "unheld:KQX"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("not held")));
        assert!(matches!(entry_at(&model, "unheld:KQX", "KQA#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("not held")));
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
        assert!(why.to_string().contains("Top countries cannot be ranked"), "got {why}");

        let refused_state = State::with_missing(Table::default(), "Diplomatic opinions are not known at this hour");
        let why_rel = project(&options, &refused_state, &Population::default(), &beside, 100).unwrap_err();
        assert!(why_rel.to_string().contains("Diplomatic opinions are"), "got {why_rel}");
    }
}
