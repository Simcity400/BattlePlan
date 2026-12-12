use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use views::common::{COUNTRIES, FOLLOW};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Format, NumberFormat, TextValue, Value};
use widget_models::table::{BarsMode, Kind, TableBuilder, TableModel, Who};

use crate::territory_transfers::{GAINED, LOST, NET, PARTIAL, TERRITORY_TRANSFERS, VICTORY_POINTS};

pub const EMPTY: &str = "No Territory Transfers Yet";
pub const EMPTY_PARTIAL: &str = "No Transfers Observed";
const ABSENT: &str = "The recording holds no territory transfer figure for this country at this hour.";
const MISSING: &str = "Territory transfers were not recorded";
const NO_NAME: &str = "The recording holds no name for this country.";

pub const TOP: OptionSpec = OptionSpec {
    name: "top",
    label: "Countries Shown",
    kind: OptionKind::Count { min: 1, max: 1_500, default: None },
};

const READS: &[Read] = &[Read { dataset: &TERRITORY_TRANSFERS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES];

fn text_of(t: &Table, row: usize, column: usize) -> Option<TextValue> {
    match t.cell(row, column) {
        Cell::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn tag_of(t: &Table, row: usize, tag_col: usize) -> &str {
    match t.cell(row, tag_col) {
        Cell::Text(text) => text.text().map_or_else(
            || {
                let key = t.rows()[row].key.as_str();
                key.split_once('#').map_or(key, |(tag, _)| tag)
            },
            |t| t.as_str(),
        ),
        _ => {
            let key = t.rows()[row].key.as_str();
            key.split_once('#').map_or(key, |(tag, _)| tag)
        }
    }
}

fn who_of(t: &Table, row: usize, name: usize, paint: usize, art: usize) -> Who {
    let mut who = Who::new(text_of(t, row, name).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME))));
    if let Cell::Paint(p) = t.cell(row, paint) {
        who = who.paint(*p);
    }
    if let Cell::Art(a) = t.cell(row, art) {
        who = who.art(a.clone());
    }
    who
}

fn measured_int(t: &Table, row: usize, column: usize) -> Option<i128> {
    t.cell(row, column).value().and_then(Value::measured).map(|f| f.trunc())
}

pub fn transfers_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let name_col = col(NAME.key).map_err(views::not_recorded)?;
    let paint_col = col(PAINT.key).map_err(views::not_recorded)?;
    let art_col = col(ART.key).map_err(views::not_recorded)?;
    let tag_col = col(TAG.key).map_err(views::not_recorded)?;
    let gained_col = col(GAINED.key).map_err(views::not_recorded)?;
    let lost_col = col(LOST.key).map_err(views::not_recorded)?;
    let net_col = col(NET.key).map_err(views::not_recorded)?;
    let vp_col = col(VICTORY_POINTS.key).map_err(views::not_recorded)?;

    let partial = (0..t.len()).any(|row| matches!(t.cell(row, gained_col).value(), Some(Value::Partial { .. })))
        || population.refused.as_ref().is_some_and(|why| why.as_str() == PARTIAL);

    let transfers: u128 = (0..t.len()).filter_map(|row| measured_int(t, row, gained_col)).filter(|&v| v > 0).map(|v| v as u128).sum();

    let signed = Format::Number(NumberFormat::new(0).signed());
    let absent = reason(ABSENT);
    let mut b = TableBuilder::new(hour);
    let country_id = b.who("country", "Country").pinned().priority(0).id();
    let gained_id = b.figure(GAINED.key, GAINED.label, Format::Integer).priority(2).bars().absent(absent.clone()).id();
    let lost_id = b.figure(LOST.key, LOST.label, Format::Integer).priority(3).bars().absent(absent.clone()).id();
    let net_id = b.figure_as(NET.key, NET.label, signed.clone(), Kind::TwoWay).priority(1).widest(&["+9,999"]).absent(absent.clone()).id();
    let vp_id = b.figure(VICTORY_POINTS.key, VICTORY_POINTS.label, signed).priority(4).unit("VP").widest(&["+9,999"]).absent(absent.clone()).id();
    b.bars(BarsMode::All);

    if partial {
        b.product_order();
    } else {
        b.sort(net_id, Direction::Descending).product_ties();
    }

    if let Some(why) = &population.refused {
        b.warn(why.as_str());
    }

    let chosen = options.countries(COUNTRIES.name);
    let followed = options.country(FOLLOW.name);
    if chosen.is_empty()
        && let Some(top) = options.count(TOP.name)
    {
        b.top(top);
    }
    if let Some(follow) = followed {
        b.follow(follow);
    }
    b.emphasis(options.emphasis());

    let mut rows: Vec<usize> = (0..t.len())
        .filter(|&row| {
            if chosen.is_empty() {
                return true;
            }
            let tag = tag_of(t, row, tag_col);
            chosen.iter().any(|c| &**c == tag) || followed == Some(tag)
        })
        .collect();

    if partial {
        rows.sort_by(|&a, &b_row| t.rows()[a].key.as_str().cmp(t.rows()[b_row].key.as_str()));
    } else {
        rows.sort_by(|&a, &b_row| {
            let net_a = measured_int(t, a, net_col);
            let net_b = measured_int(t, b_row, net_col);
            let gained_a = measured_int(t, a, gained_col);
            let gained_b = measured_int(t, b_row, gained_col);
            net_b
                .cmp(&net_a)
                .then(gained_b.cmp(&gained_a))
                .then_with(|| tag_of(t, a, tag_col).cmp(tag_of(t, b_row, tag_col)))
                .then_with(|| t.rows()[a].key.as_str().cmp(t.rows()[b_row].key.as_str()))
        });
    }

    for &row in &rows {
        let key = t.rows()[row].key.as_str();
        let tag = tag_of(t, row, tag_col);
        let value = |col: usize| t.cell(row, col).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
        b.row(key)
            .who(country_id, who_of(t, row, name_col, paint_col, art_col))
            .value(gained_id, value(gained_col))
            .value(lost_id, value(lost_col))
            .value(net_id, value(net_col))
            .value(vp_id, value(vp_col))
            .country(tag);
    }

    if transfers > 0 {
        b.counted(u64::try_from(transfers).unwrap_or(u64::MAX), "Transfer", "Transfers");
    }

    if rows.is_empty() {
        if partial {
            b.empty(EMPTY_PARTIAL, Some(PARTIAL));
        } else {
            let why = match chosen {
                [] => Some("No state has changed hands".to_owned()),
                tags => views::series::Labels::of(beside).names_of(tags).map(|names| format!("No state has passed to or from {names}")),
            }
            .filter(|_| population.refused.is_none());
            b.empty(EMPTY, why.as_deref());
        }
    }

    b.build().map_err(views::not_built)
}

pub static TABLE: View = View {
    kind: "territory-transfers",
    view: "default",
    title: "Territory Transfers",
    group: "Diplomacy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(transfers_table)),
};
