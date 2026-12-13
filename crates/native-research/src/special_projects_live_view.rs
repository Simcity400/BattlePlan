use dataset::State;
use dataset::rows::{holders, reason};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{ArtShape, CardBuilder, CardModel, StateMark};
use widget_data::model::{Cell, Valid};
use widget_data::{Fixed, Format, TextValue, Value};

use crate::projects::{
    COL_ART, COL_COMPLETED_AT, COL_LOCAL, COL_NAME, COL_OWNER, COL_PROGRESS, COL_SCIENTIST, COL_SPECIALIZATION, COL_STATE, COMPLETION_DATE_MISSING,
    NO_SCIENTIST, PROJECTS, STATE_CANCELLED, STATE_COMPLETED, STATE_PAUSED, STATE_RUNNING, STATE_UNKNOWN,
};

pub const CHOOSE: &str = "Choose a country to see its special projects.";
pub const NONE: &str = "No Special Projects";

const READS: &[Read] = &[Read { dataset: &PROJECTS, params: &[] }, LABELS];
const OPTIONS: &[OptionSpec] = &[COUNTRY];

struct Columns {
    owner: usize,
    local: usize,
    state: usize,
    name: usize,
    art: usize,
    progress: usize,
    scientist: usize,
    completed_at: usize,
    specialization: Option<usize>,
}

impl Columns {
    fn of(state: &State) -> Result<Self, String> {
        let at = |key: &str| state.table.column(key).ok_or_else(|| format!("research.projects is missing column {key}"));
        Ok(Self {
            owner: at(COL_OWNER)?,
            local: at(COL_LOCAL)?,
            state: at(COL_STATE)?,
            name: at(COL_NAME)?,
            art: at(COL_ART)?,
            progress: at(COL_PROGRESS)?,
            scientist: at(COL_SCIENTIST)?,
            completed_at: at(COL_COMPLETED_AT)?,
            specialization: state.table.column(COL_SPECIALIZATION),
        })
    }
}

pub const DETAIL: &str = "research:special-project";

fn subtitle_of(cells: &[Cell], spec_col: Option<usize>, extra: Option<&str>) -> Option<TextValue> {
    let spec = spec_col.and_then(|col| cells[col].text()).and_then(TextValue::text).map(|t| t.as_str());
    match (spec, extra) {
        (Some(s), Some(e)) => Some(known(&format!("{s} \u{00b7} {e}"))),
        (Some(s), None) => Some(known(s)),
        (None, Some(e)) => Some(known(e)),
        (None, None) => None,
    }
}

fn known(words: &str) -> TextValue {
    widget_models::card::named(words)
}

fn whole(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn sort_name(cell: &Cell) -> &str {
    cell.text().and_then(TextValue::text).map_or("", |t| t.as_str())
}

fn scientist_text(cell: &Cell) -> TextValue {
    match cell.text() {
        Some(TextValue::NotApplicable(_)) => known(NO_SCIENTIST),
        Some(other) => other.clone(),
        None => TextValue::NotRecorded(reason("The scientist was not recorded")),
    }
}

fn assigned(cell: &Cell) -> Option<TextValue> {
    match cell.text() {
        Some(TextValue::NotApplicable(_)) => None,
        _ => Some(scientist_text(cell)),
    }
}

pub fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(views::common::country_absent());
    }
    let c = Columns::of(state).map_err(views::not_recorded)?;
    let table = &state.table;

    let mut running: Vec<(i64, String, String, &[Cell])> = Vec::new();
    let mut unknown: Vec<(String, String, &[Cell])> = Vec::new();
    let mut dated: Vec<(i32, String, String, &[Cell])> = Vec::new();
    let mut undated: Vec<(String, String, &[Cell])> = Vec::new();

    for key in holders(table, tag) {
        let Some(at) = table.position(key) else { continue };
        let cells = table.rows()[at].cells.as_slice();
        if whole(&cells[c.owner]).is_none() || whole(&cells[c.local]).is_none() {
            if let Some(TextValue::NotRecorded(why)) = cells[c.state].text() {
                return Err(views::not_recorded(why.as_str().to_owned()));
            }
            continue;
        }
        let name = sort_name(&cells[c.name]).to_owned();
        let row_key = key.as_str().to_owned();
        match cells[c.state].text().and_then(TextValue::text).map(|t| t.as_str()) {
            Some(STATE_RUNNING | STATE_PAUSED) => {
                let prog = whole(&cells[c.progress]).unwrap_or(0);
                running.push((prog, name, row_key, cells));
            }
            Some(STATE_UNKNOWN) => {
                unknown.push((name, row_key, cells));
            }
            Some(STATE_COMPLETED) => match whole(&cells[c.completed_at]).and_then(|v| i32::try_from(v).ok()) {
                Some(date) => dated.push((date, name, row_key, cells)),
                None => undated.push((name, row_key, cells)),
            },
            Some(STATE_CANCELLED) => {}
            _ => unknown.push((name, row_key, cells)),
        }
    }

    running.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    unknown.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    dated.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    undated.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut b = CardBuilder::new(hour, "Progress", Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS));
    b.art_shape(ArtShape::Square).strong_titles().plated_art();
    let hundred = Value::known(Fixed::integer(100));

    let mut total_items = 0usize;
    if !running.is_empty() {
        b.section("__running", known("In Progress")).tally(known(&(running.len() + unknown.len()).to_string()));
        for (_, _, key, cells) in running {
            total_items += 1;
            let title = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Project name was not recorded")));
            let paused = matches!(cells[c.state].text(), Some(TextValue::Known(t)) if t.as_str() == STATE_PAUSED);
            let prog = cells[c.progress].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Project progress was not recorded")));
            let mut item = b.item(&format!("running:{key}"), title).detail(DETAIL).meter(prog, hundred.clone()).tip_row(known("Scientist"), scientist_text(&cells[c.scientist]), widget_data::Tone::Default);
            if let Cell::Art(art) = &cells[c.art] {
                item = item.art(art.clone());
            }
            if let Some(sub) = subtitle_of(cells, c.specialization, paused.then_some("Paused")) {
                item = item.sub(sub);
            }
            if paused {
                let _ = item.state(StateMark::Waiting, known("Paused"));
            }
        }
    }

    if !unknown.is_empty() {
        if total_items == 0 {
            b.section("__running", known("In Progress")).tally(known(&unknown.len().to_string()));
        }
        for (_, key, cells) in unknown {
            total_items += 1;
            let title = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Project name was not recorded")));
            let prog = cells[c.progress].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason("Project progress was not recorded")));
            let mut item = b.item(&format!("unknown:{key}"), title).detail(DETAIL).meter(prog, hundred.clone()).tip_row(known("Scientist"), scientist_text(&cells[c.scientist]), widget_data::Tone::Default);
            if let Cell::Art(art) = &cells[c.art] {
                item = item.art(art.clone());
            }
            if let Some(sub) = subtitle_of(cells, c.specialization, None) {
                item = item.sub(sub);
            }
            let _ = item;
        }
    }

    let completed_total = dated.len() + undated.len();
    if completed_total > 0 {
        b.section("__completed", known("Completed")).tally(known(&completed_total.to_string()));
        for (date, _, key, cells) in dated {
            total_items += 1;
            let title = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Project name was not recorded")));
            let mut item = b.item(&format!("done:{key}"), title).detail(DETAIL).date(date);
            if let Some(scientist) = assigned(&cells[c.scientist]) {
                item = item.tip_row(known("Scientist"), scientist, widget_data::Tone::Default);
            }
            if let Cell::Art(art) = &cells[c.art] {
                item = item.art(art.clone());
            }
            if let Some(sub) = subtitle_of(cells, c.specialization, None) {
                item = item.sub(sub);
            }
            let _ = item;
        }
        if !undated.is_empty() {
            for (_, key, cells) in undated {
                total_items += 1;
                let title = cells[c.name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Project name was not recorded")));
                let why = cells[c.completed_at].value().and_then(Value::reason).cloned().unwrap_or_else(|| reason(COMPLETION_DATE_MISSING));
                let mut item = b.item(&format!("done:{key}"), title).detail(DETAIL).date_not_recorded(why);
                if let Some(scientist) = assigned(&cells[c.scientist]) {
                    item = item.tip_row(known("Scientist"), scientist, widget_data::Tone::Default);
                }
                if let Cell::Art(art) = &cells[c.art] {
                    item = item.art(art.clone());
                }
                if let Some(sub) = subtitle_of(cells, c.specialization, None) {
                    item = item.sub(sub);
                }
                let _ = item;
            }
        }
    }

    if total_items == 0 {
        b.list("none", None, Vec::new(), known(NONE));
    }

    b.build().map_err(views::not_built)
}

pub static LIVE: View = View {
    kind: "special-projects",
    view: "live",
    title: "Special Projects",
    group: "Research",
    label: "Current",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(project)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use views::{OptionValue, Side};
    use widget_models::card::col;
    use widget_data::model::RowKey;

    use super::*;
    use crate::projects::tests::projects_campaign;
    use crate::projects::{ALREADY_COMPLETE, DATASET, NOT_RECORDED_AT_DATE};

    #[test]
    fn special_projects_live_card_orders_active_and_completed_projects_with_scientists_and_dates() {
        assert_eq!(LIVE.hosted(), Ok(()));
        let campaign = projects_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &PROJECTS.instance(PROJECTS.defaults()));
        let countries = dataset_fixtures::states(
            &campaign,
            dataset::Registration::Chain(&dataset::countries::DATASET),
            &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()),
        );

        let project_at = |tag: Option<&str>, hour: i32| {
            let options = LIVE.options(tag.map(|t| ("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))))).unwrap();
            let sides = [Side::Read(Arc::new(countries[&hour].clone()))];
            let beside = Beside::new(LIVE.beside(), &sides);
            project(&options, &states[&hour], &Population::default(), &beside, hour)
        };

        assert_eq!(project_at(None, 10).unwrap_err(), views::common::choose_country());
        assert!(project_at(Some("KZZ"), 10).unwrap_err() == views::common::country_absent());
        assert_eq!(project_at(Some("KQB"), 10).unwrap_err(), views::not_recorded(NOT_RECORDED_AT_DATE));

        let m10 = project_at(Some("KQA"), 10).unwrap();
        let keys10: Vec<&str> = m10.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys10,
            ["__running", "running:KQA#0/p/100/1", "running:KQA#0/p/100/2", "__completed", "done:KQA#0/p/100/4"],
            "In Progress, then one Completed section; an undated project is listed there, naming why"
        );
        let title_col = m10.rows.column(col::TITLE).unwrap();
        let sub_col = m10.rows.column(col::SUB).unwrap();
        let date_col = m10.rows.column(col::DATE).unwrap();
        let detail_col = m10.rows.column(col::DETAIL).unwrap();
        for row in [1, 2, 4] {
            assert_eq!(m10.rows.cell(row, detail_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some(DETAIL), "every project row opens its special project window");
        }
        assert_eq!(m10.rows.cell(1, title_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Prism Beam"));
        let scientist = |key: &str| widget_models::card::tip_rows_of(&m10, key).into_iter().find(|(label, _)| label == "Scientist").map(|(_, value)| value);
        assert_eq!(scientist("running:KQA#0/p/100/1").as_deref(), Some("Dr. Maren Kolv"), "the scientist is in the hover card");
        assert_eq!(m10.rows.cell(1, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Optics Lab"));
        assert_eq!(scientist("running:KQA#0/p/100/2").as_deref(), Some("Prof. Taro Veln"));
        assert_eq!(m10.rows.cell(2, sub_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Propulsion Works \u{00b7} Paused"));
        assert!(matches!(m10.rows.cell(4, date_col), Cell::Text(TextValue::NotRecorded(r)) if r.as_str() == ALREADY_COMPLETE));

        let m24 = project_at(Some("KQA"), 24).unwrap();
        let done_row = m24.rows.position(&RowKey::from("done:KQA#0/p/100/1")).expect("completed prism beam");
        let date_col = m24.rows.column(col::DATE).unwrap();
        assert_eq!(m24.rows.cell(done_row, date_col), &Cell::Int(20));
        let done_scientist = widget_models::card::tip_rows_of(&m24, "done:KQA#0/p/100/1").into_iter().find(|(label, _)| label == "Scientist");
        assert_eq!(done_scientist, None, "a completed project with no scientist assigned gives no scientist row, never No Scientist beside a project someone finished");
    }
}
