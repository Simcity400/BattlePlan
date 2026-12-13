use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::rows::reason;
use dataset::{ART, NAME};
use views::log::LogProgram;
use views::series::{HOLDERS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};
use widget_models::table::{Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who};

use crate::division_choices::{
    AWARDS, CASUALTIES, COUNTRY, DIVISION_CHOICES_DESC, DIVISION_OPTION, EXPERIENCE, FLAG, KILLED, LAST_SEEN, LEVEL_NAME, MEDALS, REMOVED, SERVING, TEMPLATE,
};
use crate::service_record::{self, KIND_REMOVED, SERVICE_RECORD};
use crate::template;

pub const CHOOSE: &str = "Choose Division";
const MISSING_CELL: &str = "Not recorded at this hour";
const MISSING_SUMMARY: &str = "land.division-choices is missing a required column";
const SUMMARY_PLACE: &str = "The division summary has no place";
const OWNER_UNNAMED: &str = "The recording names no country by this division's owner tag at this hour";

pub const SHOW_OPTION: OptionSpec = OptionSpec {
    name: "show",
    label: "Show",
    kind: OptionKind::Choice {
        choices: &[("both", "Career And Awards"), ("career", "Career"), ("awards", "Awards")],
        default: "both",
    },
};

const READS: &[Read] = &[
    Read { dataset: &SERVICE_RECORD, params: &[] },
    Read { dataset: &DIVISION_CHOICES_DESC, params: &[] },
    HOLDERS,
];

const OPTIONS: &[OptionSpec] = &[views::common::COUNTRY, DIVISION_OPTION, SHOW_OPTION];

fn filter(options: &Options) -> Option<Filter> {
    let column = match options.choice(SHOW_OPTION.name) {
        "career" => service_record::KIND as u8,
        "awards" => service_record::ART as u8,
        _ => service_record::DIVISION as u8,
    };
    let values: Vec<u64> = options.row(DIVISION_OPTION.name).and_then(|key| key.parse::<u64>().ok()).into_iter().collect();
    Some(Filter::new(column, values))
}

fn text_of(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Value(Value::NotApplicable(why)) => TextValue::NotApplicable(why.clone()),
        Cell::Value(Value::NotRecorded(why)) => TextValue::NotRecorded(why.clone()),
        _ => TextValue::NotRecorded(reason(MISSING_CELL)),
    }
}

fn value_of(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(MISSING_CELL)))
}

fn whole_i64(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|v| i64::try_from(v.trunc()).ok())
}

fn who_at(labels: &Labels, cell: &Cell, hour: i32) -> Option<Who> {
    match cell {
        Cell::Int(slot) => {
            let slot = u64::try_from(*slot).ok()?;
            let (name, paint, art) = labels.who_at(slot, hour);
            let who = Who::new(name);
            let who = match paint {
                Some(paint) => who.paint(paint),
                None => who,
            };
            Some(match art {
                Some(art) => who.art(art),
                None => who,
            })
        }
        Cell::Text(text) => Some(Who::new(text.clone())),
        _ => None,
    }
}

fn entry_status(cell: &Cell) -> Status {
    let word = text_of(cell);
    let (mark, tone) = match word.text().map(Text::as_str) {
        Some("Awarded" | "Cited") => (StatusMark::Fill, Tone::Positive),
        Some(game_model::division_career::STATUS_TOOK_PART) => (StatusMark::Outline, Tone::Plain),
        Some("Destroyed" | "Overrun" | "Lost") => (StatusMark::Cross, Tone::Negative),
        Some(_) => (StatusMark::Outline, Tone::Grey),
        None => (StatusMark::Outline, Tone::Grey),
    };
    Status { word, mark, tone }
}

fn summary_figures_text(medals: &Value, killed: &Value, casualties: &Value) -> TextValue {
    let mut parts: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut push_figure = |val: &Value, singular: &str, plural: &str, label: &str| match val.measured().and_then(|v| i64::try_from(v.trunc()).ok()) {
        Some(1) => parts.push(format!("1 {singular}")),
        Some(n) => parts.push(format!("{} {plural}", widget_data::format::format_shown(widget_data::Fixed::integer(i128::from(n)), &Format::Integer).unwrap_or_else(|_| n.to_string()))),
        None => {
            let why = val.reason().map_or("not recorded", |r| r.as_str());
            missing.push(format!("{label}: {why}"));
        }
    };
    push_figure(medals, "medal", "medals", "Medals");
    push_figure(killed, "kill", "kills", KILLED.label);
    push_figure(casualties, "casualty", "casualties", CASUALTIES.label);
    if parts.is_empty() {
        let joined = if missing.is_empty() { "Summary figures not recorded".to_owned() } else { missing.join("; ") };
        return TextValue::NotRecorded(reason(&joined));
    }
    let summary = parts.join(" \u{00b7} ");
    match Text::new(summary) {
        Ok(text) if missing.is_empty() => TextValue::Known(text),
        Ok(text) => TextValue::Partial { text, reason: reason(&missing.join("; ")), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason("Summary figures could not be formatted")),
    }
}

pub fn service_record_table(options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let picked = views::choices::one(options, beside, &DIVISION_OPTION)?;
    let st = &picked.state.table;
    let col = |k: &str| st.column(k).ok_or_else(|| MISSING_SUMMARY.to_owned());
    let (name_c, art_c, country_c, flag_c, template_c, serving_c, removed_c, last_seen_c, medals_c, xp_c, level_name_c, casualties_c, killed_c, awards_c) = (
        col(NAME.key).map_err(views::not_recorded)?,
        col(ART.key).map_err(views::not_recorded)?,
        col(COUNTRY.key).map_err(views::not_recorded)?,
        col(FLAG.key).map_err(views::not_recorded)?,
        col(TEMPLATE.key).map_err(views::not_recorded)?,
        col(SERVING.key).map_err(views::not_recorded)?,
        col(REMOVED.key).map_err(views::not_recorded)?,
        col(LAST_SEEN.key).map_err(views::not_recorded)?,
        col(MEDALS.key).map_err(views::not_recorded)?,
        col(EXPERIENCE.key).map_err(views::not_recorded)?,
        col(LEVEL_NAME.key).map_err(views::not_recorded)?,
        col(CASUALTIES.key).map_err(views::not_recorded)?,
        col(KILLED.key).map_err(views::not_recorded)?,
        col(AWARDS.key).map_err(views::not_recorded)?,
    );

    let r = picked.row;
    let div_name = text_of(st.cell(r, name_c));
    let tpl_name = text_of(st.cell(r, template_c));
    let lvl_name = text_of(st.cell(r, level_name_c));
    let medals_val = value_of(st.cell(r, medals_c));
    let xp_val = value_of(st.cell(r, xp_c));
    let casualties_val = value_of(st.cell(r, casualties_c));
    let killed_val = value_of(st.cell(r, killed_c));
    let awards_text = text_of(st.cell(r, awards_c));
    let serving = whole_i64(st.cell(r, serving_c)) == Some(1);
    let removed_text = text_of(st.cell(r, removed_c));
    let last_seen = whole_i64(st.cell(r, last_seen_c)).and_then(|h| i32::try_from(h).ok());

    let mut summary_who = Who::new(div_name).sub(summary_figures_text(&medals_val, &killed_val, &casualties_val));
    if let Cell::Art(art) = st.cell(r, art_c) {
        summary_who = summary_who.art(art.clone());
    }

    let labels = Labels::of(beside);
    let owner = text_of(st.cell(r, country_c)).text().map(|tag| tag.as_str().split_once('#').map_or(tag.as_str(), |(tag, _)| tag).to_owned());
    let owner_name = owner.as_deref().and_then(|tag| labels.tag_name(tag)).and_then(|name| Text::new(name.as_str()).ok());
    let mut country_who = Who::new(owner_name.map_or_else(|| TextValue::NotRecorded(reason(OWNER_UNNAMED)), TextValue::Known));
    if let Cell::Art(flag) = st.cell(r, flag_c) {
        country_who = country_who.art(flag.clone());
    }
    let summary_flags = vec![country_who];

    let summary_status = if serving {
        Status { word: template::known("Active"), mark: StatusMark::Half, tone: Tone::Positive }
    } else {
        entry_status(st.cell(r, removed_c))
    };

    let mut tips = vec![TipLine::text("Template", tpl_name), TipLine::text("Experience level", lvl_name), TipLine::value("Experience", xp_val, Format::Amount)];
    if medals_val.measured().is_some_and(|n| !n.is_zero()) {
        tips.push(TipLine::text("Honours", awards_text));
    }
    if !serving {
        tips.push(TipLine::text("Removal", removed_text));
        if let Some(seen_hour) = last_seen {
            tips.push(TipLine::text("Last Seen", template::known(&format_day(seen_hour))));
        }
    }

    let mut t = TableBuilder::log(hour, None);
    let date = t.date("date", "Date").id();
    let entry = t.who("entry", "Entry").id();
    let country = t.flags("country", "Country").id();
    let place = t.text("place", "Place").id();
    let status = t.status("status", "Status").keep().id();
    t.title(SERVICE_RECORD.title);

    t.row("__summary")
        .total()
        .date(date, Value::NotApplicable(reason("Division summary")))
        .who(entry, summary_who)
        .flags(country, summary_flags)
        .text(place, TextValue::NotApplicable(reason(SUMMARY_PLACE)))
        .status(status, summary_status)
        .tips(tips);

    views::log::gaps(&mut t, page);
    for row in page.rows.iter().rev() {
        let o = &row.occurrence;
        let key = format!("{}-{}", o.born, o.id);
        let cells = &o.cells;
        let when = match cells[service_record::DATE] {
            Cell::Int(at) => i32::try_from(at).unwrap_or(o.born),
            _ => o.born,
        };
        let mut who = Who::new(text_of(&cells[service_record::TITLE]));
        if let Cell::Art(art) = &cells[service_record::ART] {
            who = who.art(art.clone());
        }
        let is_removed = matches!(&cells[service_record::KIND], Cell::Text(TextValue::Known(k)) if k.as_str() == KIND_REMOVED);
        let owner_who = who_at(&labels, &cells[service_record::OWNER], o.born);
        let other_who = who_at(&labels, &cells[service_record::OTHER], o.born);
        let mut flags = Vec::new();
        if is_removed && let Some(killer) = other_who {
            flags.push(killer);
            if let Some(owner) = owner_who {
                flags.push(owner);
            }
        } else {
            let owner_name = owner_who.as_ref().and_then(|w| w.name.text().map(Text::as_str)).map(str::to_owned);
            if let Some(owner) = owner_who {
                flags.push(owner);
            }
            if let Some(other) = other_who
                && other.name.text().map(Text::as_str) != owner_name.as_deref()
            {
                flags.push(other);
            }
        }
        t.row(&key)
            .hour(when)
            .at(date, when)
            .who(entry, who)
            .flags(country, flags)
            .text(place, text_of(&cells[service_record::PLACE]))
            .status(status, entry_status(&cells[service_record::STATUS]));
    }
    t.counted(page.total, "Service Record Entry", "Service Record Entries");
    t.paged(page.ask.offset, page.total.saturating_sub(page.ask.offset.saturating_add(page.rows.len() as u64)));
    if page.total == 0 {
        t.empty("No Service Record Entries", None);
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "division-service-record",
    view: "default",
    title: "Division Service Record",
    group: "Army",
    label: "Log",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: DIVISION_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Log(LogProgram { project: service_record_table, filter })),
};

#[cfg(test)]
mod tests {
    use widget_data::Fixed;

    use super::*;

    #[test]
    fn the_summary_groups_thousands_as_every_other_count_does() {
        let whole = |n: i128| Value::known(Fixed::integer(n));
        let said = summary_figures_text(&whole(1), &whole(1_204), &whole(163_939));
        assert_eq!(said.text().map(Text::as_str), Some("1 medal \u{b7} 1,204 kills \u{b7} 163,939 casualties"));
    }
}
