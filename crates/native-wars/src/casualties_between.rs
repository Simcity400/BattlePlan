use std::collections::BTreeSet;

use dataset::State;
use views::common::COUNTRY;
use views::matrix::{MatrixLook, Rank, matrix};
use views::series::{LABELS, Labels, OPTIONS};
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::model::{Paint, Valid};
use widget_core::{Format, Value};
use widget_heat::{MatrixModel, Scale};

use crate::casualty_pairs::{CASUALTY_PAIRS, DEALT, NOT_AT_WAR};
use crate::casualty_totals::{CASUALTY_TOTALS, TOTAL};

pub const NOT_READ: &str = "This country's casualties were not read at this hour";
pub const UNHELD: &str = "No country holds this tag at this hour.";
const NO_TOTALS: &str = "This view reads the casualty totals (wars.casualty-totals) to rank the top countries, and they were not read";
pub const NO_COUNTRY: &str = "Choose a country to see its casualties with each opponent";
pub const NO_OPPONENT: &str = "No casualties with any opponent yet.";
pub const TAKEN_SIDE: &str = "Taken from them";
pub const DEALT_SIDE: &str = "Dealt to them";

const MATRIX_READS: &[Read] = &[Read { dataset: &CASUALTY_PAIRS, params: &[] }, LABELS, Read { dataset: &CASUALTY_TOTALS, params: &[] }];
const OPPONENT_READS: &[Read] = &[Read { dataset: &CASUALTY_PAIRS, params: &[] }, LABELS];

fn scale() -> Scale {
    Scale::sequential(Format::Integer)
}

pub const LOOK: MatrixLook = MatrixLook {
    value: DEALT.key,
    names: &dataset::countries::COUNTRIES,
    corner: "Dealt by ↓ · to →",
    own: "—",
    scale,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: Some(Rank { by: &CASUALTY_TOTALS, column: TOTAL.key, none: NO_TOTALS }),
};

fn project_matrix(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    matrix(&LOOK, options, state, beside, hour)
}

fn who(labels: &Labels, slot: u64) -> Who {
    let (name, paint, art) = labels.who(slot);
    let who = match paint {
        Some(Paint::Role(_)) | None => Who::unpainted(name),
        Some(paint) => Who::new(name, paint),
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

fn size(value: &Value) -> i128 {
    value.measured().map_or(0, |v| v.trunc())
}

pub fn opponents(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or(NO_COUNTRY)?;
    let read = views::pairs::read(state, DEALT.key, NOT_READ)?;
    let at = views::pairs::column(state, DEALT.key)?;
    let labels = Labels::from(beside, &dataset::countries::COUNTRIES);
    let subject = match labels.slots(tag).as_slice() {
        [one] => *one,
        [] => return Err(format!("No country holds {tag} at this hour")),
        _ => return Err(format!("{tag} names more than one country at this hour, so its opponents cannot be told apart")),
    };
    let opponents: BTreeSet<u64> = read.pairs.keys().filter_map(|&(from, to)| (from == subject).then_some(to).or_else(|| (to == subject).then_some(from))).collect();
    if opponents.is_empty() {
        return Err(NO_OPPONENT.to_owned());
    }
    let side = |from: u64, to: u64| read.pairs.get(&(from, to)).map_or_else(|| Value::NotApplicable(dataset::rows::reason(NOT_AT_WAR)), |&row| views::pairs::value(state, row, at, NOT_READ));
    let mut rows: Vec<(u64, Value, Value)> = opponents.into_iter().map(|opponent| (opponent, side(opponent, subject), side(subject, opponent))).collect();
    rows.sort_by(|a, b| (size(&b.1) + size(&b.2)).cmp(&(size(&a.1) + size(&a.2))).then_with(|| a.0.cmp(&b.0)));
    let mut b = BarsBuilder::butterfly(hour, TAKEN_SIDE, DEALT_SIDE, Format::Integer);
    for (opponent, taken, dealt) in rows {
        let key = labels.row_key(opponent).unwrap_or_else(|| format!("#{opponent}"));
        b.sides_row(&key, who(&labels, opponent), taken, dealt);
    }
    b.build().map_err(|e| e.to_string())
}

pub static MATRIX: View = View {
    kind: "casualties-between",
    view: "matrix",
    title: "Casualties between countries",
    group: "Army",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: MATRIX_READS,
    options: OPTIONS,
    choose: None,
    program: Program::HeatMatrix(project_matrix),
};

pub static OPPONENTS: View = View {
    kind: "casualties-between",
    view: "opponents",
    title: "Casualties between countries",
    group: "Army",
    label: "By opponent",
    family: Family::Bars,
    reads: OPPONENT_READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::BarsAt(opponents),
};
