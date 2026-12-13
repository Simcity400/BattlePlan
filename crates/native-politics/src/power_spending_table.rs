use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::reason;
use dataset::{COMPOSITION, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Bound, Direction, Fixed, Format, NumberFormat, Percent, TextValue, Value};
use widget_models::table::{Kind, TableBuilder, TableModel, Who};

use crate::power_spending::{GAINED, LAST, LOST_AT_CAP, POWER_SPENDING};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const POLITICAL_READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Fixed("political"))] }, views::series::HOLDERS];
const COMMAND_READS: &[Read] = &[Read { dataset: &POWER_SPENDING, params: &[("currency", Param::Fixed("command"))] }, views::series::HOLDERS];
const NOT_PARTS: &str = "The dataset is not a power spending table";
const NO_SHARE_WHOLE: &str = "No share where the whole is not known";
const NOTHING_SPENT: &str = "Nothing was spent, so there is no share to take";
const SHARE_OF_COUNTED: &str = "A share of the spending counted, not of all spending";
const DATE_NOT_RECORDED: &str = "Date not recorded";

#[derive(Clone, Copy)]
struct TableSpec {
    unit: &'static str,
    show_lost_at_cap: bool,
    choose: &'static str,
    none: &'static str,
    spent: &'static str,
    decimals: u8,
}

const POLITICAL_SPEC: TableSpec = TableSpec {
    unit: "PP",
    show_lost_at_cap: false,
    choose: "Choose a country to see its political power spending.",
    none: "The recording holds no political power spending for",
    spent: "political power",
    decimals: 0,
};

const COMMAND_SPEC: TableSpec = TableSpec {
    unit: "CP",
    show_lost_at_cap: true,
    choose: "Choose a country to see its command power spending.",
    none: "The recording holds no command power spending for",
    spent: "command power",
    decimals: 1,
};

fn text<'t>(t: &'t Table, row: usize, column: usize) -> Option<&'t str> {
    match t.cell(row, column) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn tag_of(owner: &str) -> &str {
    owner.split_once('#').map_or(owner, |(tag, _)| tag)
}

fn whole_points(fixed: Fixed) -> i128 {
    let scale = fixed.scale();
    if scale == 0 {
        return fixed.units();
    }
    let denom = 10_i128.pow(u32::from(scale));
    let half = denom / 2;
    if fixed.units() >= 0 {
        (fixed.units().saturating_add(half)) / denom
    } else {
        (fixed.units().saturating_sub(half)) / denom
    }
}

fn format_points(value: &Value, unit: &str) -> Option<String> {
    value.measured().map(|fixed| format!("{} {unit}", whole_points(fixed)))
}

fn summary(whole: &Value, gained: Option<&Value>, lost_at_cap: Option<&Value>, spec: TableSpec) -> String {
    let mut parts = Vec::new();
    match format_points(whole, spec.unit) {
        Some(text) => parts.push(format!("{text} spent")),
        None => parts.push("Not recorded spent".to_owned()),
    }
    if let Some(g) = gained
        && let Some(text) = format_points(g, spec.unit)
    {
        parts.push(format!("{text} gained"));
    }
    if spec.show_lost_at_cap
        && let Some(lost) = lost_at_cap
        && let Some(fixed) = lost.measured()
        && fixed.units() > 0
        && let Some(text) = format_points(lost, spec.unit)
    {
        parts.push(format!("{text} lost at the cap"));
    }
    parts.join(" · ")
}

fn rescale(f: Fixed, scale: u8) -> Option<i128> {
    let diff = scale.checked_sub(f.scale())?;
    let factor = 10_i128.checked_pow(u32::from(diff))?;
    f.units().checked_mul(factor)
}

fn share_of(part: &Value, whole: &Value) -> Value {
    match whole {
        Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => return Value::NotRecorded(why.clone()),
        Value::Zero => return Value::NotApplicable(reason(NOTHING_SPENT)),
        Value::Known(_) | Value::Partial { .. } => {}
    }
    let Some(w) = whole.measured().filter(|f| f.units() > 0) else {
        return Value::NotRecorded(reason(NO_SHARE_WHOLE));
    };
    let Some(p) = part.measured() else {
        return match part {
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => Value::NotRecorded(why.clone()),
            _ => Value::NotRecorded(reason(NO_SHARE_WHOLE)),
        };
    };
    if p.is_zero() {
        return Value::Zero;
    }
    if p.is_negative() {
        return Value::NotRecorded(reason("No share for a negative amount"));
    }
    let scale = p.scale().max(w.scale());
    let (Some(pu), Some(wu)) = (rescale(p, scale), rescale(w, scale)) else {
        return Value::NotRecorded(reason(NO_SHARE_WHOLE));
    };
    let tenths = (pu.saturating_mul(1_000).saturating_add(wu / 2)) / wu;
    let Ok(share) = Fixed::new(tenths, 1) else { return Value::NotRecorded(reason(NO_SHARE_WHOLE)) };
    if whole.reason().or_else(|| part.reason()).is_some() {
        Value::partial(share, reason(SHARE_OF_COUNTED), Bound::Partial)
    } else {
        Value::known(share)
    }
}

fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("1 country's power spending is not placed.".to_owned()),
        (None, n) => Some(format!("{n} countries' power spending is not placed.")),
    }
}

fn project(spec: TableSpec, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| NOT_PARTS.to_owned());
    let (owner_col, part_col, parent_col, name_col, value_col, comp_col, last_col) = (
        column(OWNER.key).map_err(views::not_recorded)?,
        column(PART.key).map_err(views::not_recorded)?,
        column(PARENT.key).map_err(views::not_recorded)?,
        column(NAME.key).map_err(views::not_recorded)?,
        column(VALUE).map_err(views::not_recorded)?,
        column(COMPOSITION.key).map_err(views::not_recorded)?,
        column(LAST.key).map_err(views::not_recorded)?,
    );
    let paint_col = t.column(PAINT.key);
    let art_source = t.column(ART.key);
    let gained_col = t.column(GAINED.key);
    let lost_col = t.column(LOST_AT_CAP.key);

    let rows: Vec<usize> = (0..t.len()).filter(|&i| text(t, i, owner_col).is_some_and(|o| tag_of(o) == tag)).collect();
    let mut owners: Vec<&str> = rows.iter().filter_map(|&i| text(t, i, owner_col)).collect();
    owners.sort_unstable();
    owners.dedup();
    match owners.as_slice() {
        [] => return Err(views::not_recorded(format!("{} {tag} at this hour", spec.none))),
        [_] => {}
        _ => return Err(views::common::shared_tag()),
    }

    let whole_idx = rows.iter().copied().find(|&i| text(t, i, part_col).is_none());
    let whole_val = whole_idx
        .and_then(|i| t.cell(i, value_col).value().cloned())
        .unwrap_or_else(|| Value::NotRecorded(reason("The recording holds no whole for this country at this hour.")));
    let gained_val = whole_idx.and_then(|i| gained_col.and_then(|c| t.cell(i, c).value()));
    let lost_val = whole_idx.and_then(|i| lost_col.and_then(|c| t.cell(i, c).value()));

    let mut b = TableBuilder::new(hour);
    let item_col = b.who("item", "Spent On").pinned().id();
    let spent_col = b.figure("spent", "Spent", Format::Number(NumberFormat::new(spec.decimals))).bars().id();
    let share_col = b.figure_as("share", "Share", Format::Number(NumberFormat::new(1).percent(Percent::Points)), Kind::Share).id();
    let date_col = b.date("last", "Last").id();
    b.sort(spent_col, Direction::Descending);
    b.title(&summary(&whole_val, gained_val, lost_val, spec));

    if let Some(why) = withheld(population) {
        b.warn(&why);
    }

    let who_of = |i: usize| {
        let named = match t.cell(i, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("The recording holds no name for this item.")),
        };
        let mut who = Who::new(named);
        if let Some(Cell::Paint(paint)) = paint_col.map(|c| t.cell(i, c)) {
            who = who.paint(*paint);
        }
        if let Some(Cell::Art(art)) = art_source.map(|c| t.cell(i, c)) {
            who = who.art(art.clone());
        }
        who
    };
    let val_of = |i: usize| t.cell(i, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Spending was not recorded")));
    let last_of = |i: usize| t.cell(i, last_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(DATE_NOT_RECORDED)));
    let note_of = |i: usize| text(t, i, comp_col).filter(|s| !s.is_empty());

    let tops: Vec<(usize, &str)> = rows
        .iter()
        .filter_map(|&i| match (text(t, i, part_col), text(t, i, parent_col)) {
            (Some(key), None) => Some((i, key)),
            _ => None,
        })
        .collect();

    if tops.is_empty() {
        match &whole_val {
            Value::NotRecorded(why) => {
                return Err(views::not_recorded(why.as_str().to_owned()));
            }
            Value::NotApplicable(why) | Value::Pending(why) => {
                b.unavailable(why.as_str());
            }
            Value::Partial { reason: why, .. } => {
                b.empty("No Spending Recorded", Some(why.as_str()));
            }
            Value::Zero | Value::Known(_) => {
                let why = views::series::Labels::of(beside).tag_name(tag).map(|name| format!("{name} has spent no {} yet", spec.spent));
                b.empty("Nothing Spent Yet", why.as_deref());
            }
        }
        return b.build().map_err(views::not_built);
    }

    if let Some(why) = whole_val.reason() {
        b.warn(why.as_str());
    }
    if let Some(why) = gained_val.and_then(Value::reason) {
        b.warn(why.as_str());
    }
    if spec.show_lost_at_cap
        && let Some(why) = lost_val.and_then(Value::reason)
    {
        b.warn(why.as_str());
    }

    for &(i, key) in &tops {
        let spent = val_of(i);
        let share = share_of(&spent, &whole_val);
        let row = b.row(key).who(item_col, who_of(i)).value(spent_col, spent).value(share_col, share).date(date_col, last_of(i));
        if let Some(note) = note_of(i) {
            row.tip_note(note);
        }
        let mut splits = vec![(key, key.to_owned())];
        while let Some((part, row_key)) = splits.pop() {
            for &c in rows.iter().filter(|&&c| text(t, c, parent_col) == Some(part)) {
                let Some(child_part) = text(t, c, part_col).filter(|&child| child != part) else { continue };
                let child_key = format!("{row_key}/{child_part}");
                let spent = val_of(c);
                let share = share_of(&spent, &whole_val);
                let child = b.row(&child_key).parent(&row_key).who(item_col, who_of(c)).value(spent_col, spent).value(share_col, share).date(date_col, last_of(c));
                if let Some(note) = note_of(c) {
                    child.tip_note(note);
                }
                splits.push((child_part, child_key));
            }
        }
    }

    let mut model = b.build().map_err(views::not_built)?.into_model();
    model.spec.0.total = Some(widget_data::frame::Total { value: whole_val, format: Format::Number(NumberFormat::new(spec.decimals)), unit: Some(std::sync::Arc::from(spec.unit)), out: None });
    Valid::new(model).map_err(views::not_built)
}

fn political_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    project(POLITICAL_SPEC, options, state, population, beside, hour)
}

fn command_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    project(COMMAND_SPEC, options, state, population, beside, hour)
}

pub static POLITICAL: View = View {
    kind: "political-power-spending",
    view: "default",
    title: "Political Power Spending",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: POLITICAL_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: POLITICAL_SPEC.choose }),
    program: Program::Stamped(views::Stamped::Table(political_table)),
};

pub static COMMAND: View = View {
    kind: "command-power-spending",
    view: "default",
    title: "Command Power Spending",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: COMMAND_READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: COMMAND_SPEC.choose }),
    program: Program::Stamped(views::Stamped::Table(command_table)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use widget_data::model::{Column, RowKey};
    use widget_data::{Art, Text};

    use super::*;

    #[test]
    fn a_category_draws_its_art_in_its_name_and_a_split_takes_its_share_of_the_whole() {
        let columns = crate::power_spending::POWER_SPENDING.columns;
        let mut table = Table::new(columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let points = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
        for (key, part, parent, name, value, art) in [("KQA#1", None, None, "Qarn", 200, false), ("KQA#1/laws", Some("laws"), None, "Laws", 80, true), ("KQA#1/laws/army", Some("army"), Some("laws"), "Army Law", 80, false)] {
            let cells: Vec<Cell> = columns
                .iter()
                .map(|c| match c.key {
                    "owner" => text("KQA#1"),
                    "part" => part.map_or(Cell::Empty, text),
                    "parent" => parent.map_or(Cell::Empty, text),
                    "name" => text(name),
                    "value" => points(value),
                    "art" if art => Cell::Art(Art::new("GFX_laws", "Laws")),
                    _ => Cell::Empty,
                })
                .collect();
            table.push(RowKey::from(key), cells).unwrap();
        }
        let options = POLITICAL.options([("country".to_owned(), views::OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
        let model = political_table(&options, &State::new(table), &Population::default(), &Beside::NONE, 9).unwrap();
        assert!(model.column("art").is_none(), "no Artwork column: the art sits in the name cell");
        let laws = model.rows().position(&RowKey::from("laws")).unwrap();
        let who = model.rows().cell(laws, model.column("item").unwrap());
        assert!(matches!(who, widget_models::table::TableCell::Who(w) if w.art.as_ref().is_some_and(|a| &*a.handle == "GFX_laws")), "the category's art beside its name: {who:?}");
        let share = model.column("share").unwrap();
        let army = model.rows().position(&RowKey::from("laws/army")).unwrap();
        assert_eq!(model.rows().cell(army, share).value().and_then(Value::exact), Some(Fixed::new(400, 1).unwrap()), "a split's share is its share of the whole, as its category's is");
    }

    #[test]
    fn a_share_of_a_whole_known_to_be_nothing_does_not_apply() {
        assert!(matches!(share_of(&Value::Zero, &Value::Zero), Value::NotApplicable(why) if why.as_str() == NOTHING_SPENT), "no spending at all leaves no share to take, which is not a reading missed");
        assert!(matches!(share_of(&Value::Zero, &Value::NotRecorded(reason("Spending was not recorded at this hour"))), Value::NotRecorded(_)), "a whole not recorded leaves the share not recorded");
    }
}
