use dataset::State;
use dataset::rows::{holders, reason};
use game_model::wargoals::{GoalState, goal_state};
use views::common::COUNTRY;
use views::series::{HOLDERS, LABELS, Labels, LogWindow};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{CardBuilder, CardModel, StateMark};
use widget_data::date::{format_day, format_game_day};
use widget_data::model::{Cell, Valid};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

use crate::war_goals::{AT_WAR, AVAILABLE, COMPLETION, COST, EXPIRES, HELD, NAME, PAUSED, PLACE, PROGRESS, REMOVED_COUNTRY, REMOVED_DATE, REMOVED_KIND, REMOVED_PLACE, REMOVED_TARGET, TARGET, TARGET_ART, WAR_GOAL_REMOVALS, WAR_GOALS};

pub const CHOOSE: &str = "Choose a country to see its war goals.";
pub const NONE: &str = "No War Goals";
pub const WAR_UNREAD: &str = "Whether the two countries are at war was not recorded";
pub const PAUSED_NO_DATE: &str = "A paused justification has no completion date";
pub const COST_NOT_RECORDED: &str = "The justification cost was not recorded";
pub const PROGRESS_UNREAD: &str = "Justification progress was not recorded";
pub const PAUSE_UNREAD: &str = "Whether the justification is paused was not recorded";
pub const NEVER_EXPIRES: &str = "Never expires";
pub const NO_COMPLETION_DATE: &str = "No completion date";

pub const HELD_SECTION: &str = "held";
pub const JUSTIFYING_SECTION: &str = "justifying";
pub const USED_SECTION: &str = "used";
pub const EXPIRED_SECTION: &str = "expired";
pub const REMOVED_SECTION: &str = "removed";
pub const REMOVALS_UNMATCHED: &str = "Who held each country is not known, so removed war goals cannot be matched to the chosen country";
pub const REMOVED_UNSEEN: &str = "Removed war goals leave out hours whose war goals were incomplete";

fn section_of(shown: GoalState) -> (u8, &'static str, &'static str) {
    match shown {
        GoalState::InUse => (1, USED_SECTION, "Used"),
        GoalState::Expired => (2, EXPIRED_SECTION, "Expired"),
        GoalState::AtWar | GoalState::Ready | GoalState::Unknown => (0, HELD_SECTION, "Held"),
    }
}

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &WAR_GOALS, params: &[] }, LABELS, HOLDERS, Read { dataset: &WAR_GOAL_REMOVALS, params: &[] }];

struct Columns {
    held: usize,
    name: usize,
    target: usize,
    art: usize,
    place: usize,
    expires: usize,
    available: usize,
    at_war: usize,
    progress: usize,
    cost: usize,
    completion: usize,
    paused: usize,
}

impl Columns {
    fn of(state: &State) -> Result<Self, String> {
        let at = |key: &str| state.table.column(key).ok_or_else(|| format!("diplomacy.war-goals holds no {key} column"));
        Ok(Self {
            held: at(HELD)?,
            name: at(NAME)?,
            target: at(TARGET)?,
            art: at(TARGET_ART)?,
            place: at(PLACE)?,
            expires: at(EXPIRES)?,
            available: at(AVAILABLE)?,
            at_war: at(AT_WAR)?,
            progress: at(PROGRESS)?,
            cost: at(COST)?,
            completion: at(COMPLETION)?,
            paused: at(PAUSED)?,
        })
    }
}

fn value(cell: &Cell) -> Value {
    match cell {
        Cell::Value(value) => value.clone(),
        _ => Value::NotRecorded(reason("Not recorded at this hour")),
    }
}

fn whole(value: &Value) -> Result<i64, Option<String>> {
    match value.exact() {
        Some(fixed) => i64::try_from(fixed.trunc()).map_err(|_| None),
        None => Err(value.reason().map(|why| why.as_str().to_owned())),
    }
}

fn text(cell: &Cell) -> Option<TextValue> {
    match cell {
        Cell::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn known(words: &str) -> TextValue {
    widget_models::card::named(words)
}

fn missing(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

fn state_of(row: &[Cell], c: &Columns, hour: i32) -> (GoalState, Option<String>) {
    let war = value(&row[c.at_war]);
    let at_war = match whole(&war) {
        Ok(flag) => Some(flag != 0),
        Err(why) => return (GoalState::Unknown, why),
    };
    let available = whole(&value(&row[c.available])).is_ok_and(|flag| flag != 0);
    let expires = whole(&value(&row[c.expires])).ok().and_then(|hour| i32::try_from(hour).ok());
    (goal_state(at_war, available, expires, hour), None)
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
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
    let rows: Vec<(&str, &[Cell])> = holders(table, tag).filter_map(|key| table.position(key)).map(|at| (table.rows()[at].key.as_str(), table.rows()[at].cells.as_slice())).collect();
    let mut goals: Vec<(GoalState, Option<String>, &str, &[Cell])> = Vec::new();
    let mut justifying: Vec<(&str, &[Cell])> = Vec::new();
    for &(key, row) in &rows {
        if whole(&value(&row[c.held])) == Ok(0) {
            justifying.push((key, row));
        } else {
            let (shown, why) = state_of(row, &c, hour);
            goals.push((shown, why, key, row));
        }
    }
    goals.sort_by_key(|(shown, ..)| (section_of(*shown).0, *shown));
    let mut builder = CardBuilder::new(hour, "Justified", Format::Integer);
    builder.strong_titles().meter_figure(widget_models::meter::Figure::OfMax);
    let counts: Vec<u8> = goals.iter().map(|(shown, ..)| section_of(*shown).0).collect();
    let mut opened = None;
    for (shown, why, key, row) in goals {
        let (rank, section, label) = section_of(shown);
        if opened != Some(rank) {
            opened = Some(rank);
            let count = counts.iter().filter(|&&other| other == rank).count();
            builder.section(section, known(label)).tally(known(&count.to_string()));
        }
        let item = decorate(builder.item(key, title(row, &c)), [&row[c.target], &row[c.art], &row[c.place]]);
        let expires = value(&row[c.expires]);
        let expiry = whole(&expires).ok().and_then(|hour| i32::try_from(hour).ok());
        let item = match (shown, expiry) {
            (GoalState::Unknown, _) => item.figure("State", missing(why.as_deref().unwrap_or(WAR_UNREAD))),
            (GoalState::Ready, Some(at)) => item.tip(known(&format!("Expires {}", format_day(at)))),
            (GoalState::Ready, None) if matches!(expires, Value::NotApplicable(_)) => item.tip(known(NEVER_EXPIRES)),
            (GoalState::Ready, None) => item.tip(missing(expires.reason().map_or(crate::war_goals::NO_EXPIRY, |why| why.as_str()))),
            (GoalState::Expired, Some(at)) => item.tip(known(&format!("Expired {}", format_day(at)))),
            (GoalState::Expired, None) | (GoalState::AtWar | GoalState::InUse, _) => item,
        };
        match shown {
            GoalState::AtWar => item.state(StateMark::Running, known("At War")),
            GoalState::Ready => item.state(StateMark::Waiting, known("Ready")),
            GoalState::InUse => item.state(StateMark::Ended, known("Used")),
            GoalState::Expired => item.state(StateMark::Ended, known("Expired")),
            GoalState::Unknown => item,
        };
    }
    if !justifying.is_empty() {
        builder.section(JUSTIFYING_SECTION, known("Justifying")).tally(known(&justifying.len().to_string()));
    }
    for (key, row) in justifying {
        let (paid, cost) = paid(&value(&row[c.progress]), &value(&row[c.cost]));
        let paused = whole(&value(&row[c.paused]));
        let completes = value(&row[c.completion]);
        let completion = whole(&completes).ok().and_then(|hour| i32::try_from(hour).ok());
        let item = decorate(builder.item(key, title(row, &c)), [&row[c.target], &row[c.art], &row[c.place]]).meter(paid, cost);
        let item = match (&paused, completion) {
            (Ok(0), Some(completion)) => item.figure_led("Due", known(&format_game_day(completion))),
            (Ok(0), None) if matches!(completes, Value::NotApplicable(_)) => item.figure("Due", known(NO_COMPLETION_DATE)),
            (Ok(0), None) => item.figure("Due", missing(COST_NOT_RECORDED)),
            (Ok(_), _) => item,
            (Err(why), _) => item.figure("Due", missing(why.as_deref().unwrap_or(PAUSE_UNREAD))),
        };
        match paused {
            Ok(0) => item.state(StateMark::Running, known("Justifying")),
            Ok(_) => item.state(StateMark::Waiting, known("Paused")),
            Err(_) => item,
        };
    }
    let removed = removed(beside, tag, hour);
    match &removed {
        Ok((listed, _)) if listed.is_empty() => {}
        Ok((listed, None)) => {
            builder.section(REMOVED_SECTION, known("Removed")).tally(known(&listed.len().to_string()));
        }
        Ok((listed, Some(dark))) => {
            let count = Text::new(listed.len().to_string()).expect("a count");
            builder.section(REMOVED_SECTION, known("Removed")).tally(TextValue::Partial { text: count, reason: reason(dark), bound: Bound::AtLeast });
        }
        Err(why) => {
            builder.section(REMOVED_SECTION, known("Removed")).tally(missing(why));
        }
    }
    let labels = Labels::of(beside);
    for (key, at, cells) in removed.as_ref().map(|(listed, _)| listed.as_slice()).unwrap_or_default() {
        let name = text(&cells[REMOVED_KIND]).unwrap_or_else(|| missing(crate::war_goals::KIND_NOT_RECORDED));
        let (target, art) = match views::series::int_cell(&cells[REMOVED_TARGET]).and_then(|slot| u64::try_from(slot).ok()) {
            Some(slot) => {
                let (name, _, art) = labels.who_at(slot, at.saturating_sub(1));
                (Cell::Text(name), art.map_or(Cell::Empty, Cell::Art))
            }
            None => (Cell::Text(missing(cells[REMOVED_TARGET].value().and_then(Value::reason).map_or(crate::war_goals::TARGET_UNHELD, |why| why.as_str()))), Cell::Empty),
        };
        let item = decorate(builder.item(key, name), [&target, &art, &cells[REMOVED_PLACE]]);
        item.figure("Removed", known(&format_day(*at))).state(StateMark::Ended, known("Removed"));
    }
    if rows.is_empty() && removed.as_ref().is_ok_and(|(listed, _)| listed.is_empty()) {
        builder.empty(NONE);
    }
    builder.build().map_err(views::not_built)
}

type Removed = (String, i32, Vec<Cell>);

fn removed(beside: &Beside<'_>, tag: &str, hour: i32) -> Result<(Vec<Removed>, Option<String>), String> {
    let page = match views::series::log_window(beside, &WAR_GOAL_REMOVALS, hour) {
        LogWindow::Page(page) => page,
        LogWindow::Without(why) => return Err(why.as_str().to_owned()),
        LogWindow::None => return Ok((Vec::new(), None)),
    };
    let labels = Labels::of(beside);
    let tenancy = labels.tenancy().ok_or(REMOVALS_UNMATCHED)?;
    let mut out = Vec::new();
    for row in page.rows.iter().rev() {
        let cells = &row.occurrence.cells;
        let (Some(at), Some(slot)) = (cells.get(REMOVED_DATE).and_then(views::series::int_cell), cells.get(REMOVED_COUNTRY).and_then(views::series::int_cell)) else { continue };
        let (Ok(at), Ok(slot)) = (i32::try_from(at), u64::try_from(slot)) else { continue };
        let before = at.saturating_sub(1);
        if !tenancy.countries(tag).iter().any(|&country| tenancy.stints(country, before, before).iter().any(|&(held, ..)| held == slot)) {
            continue;
        }
        out.push((format!("removed:{}-{}", row.occurrence.born, row.occurrence.id), at, cells.clone()));
    }
    let dark = page.gaps.first().map(|run| run.dark.reason().to_string()).or_else(|| page.light.as_ref().map(|dark| dark.reason().to_string()));
    Ok((out, dark.map(|why| format!("{REMOVED_UNSEEN}: {why}"))))
}

pub fn paid(progress: &Value, cost: &Value) -> (Value, Value) {
    let Some(cost) = cost.exact().filter(|cost| *cost > Fixed::integer(0)) else {
        let unread = Value::NotRecorded(reason(COST_NOT_RECORDED));
        return (unread.clone(), unread);
    };
    let Some(progress) = progress.exact() else { return (Value::NotRecorded(reason(progress.reason().map_or(PROGRESS_UNREAD, |why| why.as_str()))), Value::known(cost)) };
    (Value::known(progress.clamp(Fixed::integer(0), cost)), Value::known(cost))
}

fn title(row: &[Cell], c: &Columns) -> TextValue {
    text(&row[c.name]).unwrap_or_else(|| missing(crate::war_goals::KIND_NOT_RECORDED))
}

fn decorate<'a>(mut item: widget_models::card::ItemMut<'a>, [target, art, place]: [&Cell; 3]) -> widget_models::card::ItemMut<'a> {
    if let Some(target) = text(target) {
        item = item.sub(target);
    }
    if let Cell::Art(art) = art {
        item = item.flag(art.clone());
    }
    if let Some(place) = text(place) {
        item = item.place(place);
    }
    item
}

pub static DEFAULT: View = View {
    kind: "war-goals",
    view: "default",
    title: "War Goals",
    group: "Diplomacy",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: "country", prompt: CHOOSE }),
    program: Program::Card(card),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use views::{OptionValue, Side};
    use widget_models::card::col;
    use widget_data::model::RowKey;

    use super::*;
    use crate::war_goals::tests::{EXPIRY, campaign};

    struct Baked {
        goals: BTreeMap<i32, State>,
        labels: BTreeMap<i32, State>,
    }

    impl Baked {
        fn new() -> Self {
            let campaign = campaign();
            let goals = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&crate::war_goals::DATASET), &WAR_GOALS.instance(WAR_GOALS.defaults()));
            let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
            let labels = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::countries::DATASET), &countries);
            Self { goals, labels }
        }

        fn card(&self, tag: Option<&str>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
            let options = DEFAULT.options(tag.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))))).unwrap();
            let sides = [Side::Read(Arc::new(self.labels[&hour].clone()))];
            let beside = Beside::new(DEFAULT.beside(), &sides);
            card(&options, &self.goals[&hour], &Population::default(), &beside, hour)
        }
    }

    fn at<'a>(model: &'a CardModel, key: &str, column: &str) -> &'a Cell {
        let row = model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
        model.rows.cell(row, model.rows.column(column).unwrap_or_else(|| panic!("no column {column}")))
    }

    fn words(model: &CardModel, key: &str, column: &str) -> Option<String> {
        at(model, key, column).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
    }

    fn reason_of(model: &CardModel, key: &str, column: &str) -> Option<String> {
        match at(model, key, column) {
            Cell::Text(TextValue::NotRecorded(why)) => Some(why.as_str().to_owned()),
            _ => None,
        }
    }

    fn mark(model: &CardModel, key: &str) -> Option<StateMark> {
        match at(model, key, col::STATE_MARK) {
            Cell::Int(code) => StateMark::of(*code),
            _ => None,
        }
    }

    #[test]
    fn the_card_lists_the_chosen_countrys_removed_goals_dated_and_a_gap_makes_their_count_a_lower_bound() {
        let mut campaign = crate::war_goals::tests::removals_campaign();
        campaign.facts.tenures = Arc::new(dataset::tenures::Tenures::read(&campaign.recording, &campaign.stretches));
        let goals = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&crate::war_goals::DATASET), &WAR_GOALS.instance(WAR_GOALS.defaults()));
        let countries = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
        let holders = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
        let mut log = dataset_fixtures::log(&campaign, dataset::Registration::Stream(&crate::war_goals::REMOVALS_DATASET), &WAR_GOAL_REMOVALS.instance(WAR_GOAL_REMOVALS.defaults()));
        let card_at = |tag: &str, hour: i32, log: &mut dataset_fixtures::Log| {
            let page = log.page(hour, dataset::log_read::Ask { offset: 0, limit: u32::MAX, filter: None, sift: Default::default() });
            let sides = [Side::Read(Arc::new(countries[&hour].clone())), Side::Read(Arc::new(holders[&hour].clone()))];
            let windows = [views::WindowSide::Read(views::Slice { window: views::Window::new(views::Base::Log(Box::new(page)), 0, hour, Vec::new()), through: hour })];
            let beside = Beside::with_windows(&DEFAULT.beside()[..2], &sides, &DEFAULT.beside()[2..], &windows);
            let options = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
            card(&options, &goals[&hour], &Population::default(), &beside, hour).unwrap()
        };
        let owner = card_at("KQA", 2, &mut log);
        let keys: Vec<&str> = owner.rows.rows().iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, [HELD_SECTION, "KQA#0/goal/0", REMOVED_SECTION, "removed:2-0"], "a goal the country no longer holds is listed under Removed, after the goals it holds");
        assert_eq!((words(&owner, "removed:2-0", col::TITLE).as_deref(), words(&owner, "removed:2-0", col::SUB).as_deref()), (Some("Qarn Union binds Zedland"), Some("Zedland")), "named as it was the last hour it was held");
        assert_eq!((words(&owner, "removed:2-0", col::FIGURE_LABEL).as_deref(), words(&owner, "removed:2-0", col::FIGURE).as_deref()), (Some("Removed"), Some(format_day(2).as_str())), "dated the hour it went");
        assert_eq!(mark(&owner, "removed:2-0"), Some(StateMark::Ended));
        assert_eq!(words(&owner, REMOVED_SECTION, col::COUNT).as_deref(), Some("1"));
        let other = card_at("KQB", 2, &mut log);
        assert!(other.rows.position(&RowKey::from(REMOVED_SECTION)).is_none(), "another country's removed goals are not its own");
        let quiet = card_at("KQB", 5, &mut log);
        assert!(quiet.rows.position(&RowKey::from(REMOVED_SECTION)).is_none(), "a country with no removed goals has no Removed section, even after an unread hour");
        let later = card_at("KQA", 5, &mut log);
        assert!(matches!(at(&later, REMOVED_SECTION, col::COUNT), Cell::Text(TextValue::Partial { bound: Bound::AtLeast, reason, .. }) if reason.as_str().starts_with(REMOVED_UNSEEN)), "after an hour war goals were not read, the count is a lower bound and says why: {:?}", at(&later, REMOVED_SECTION, col::COUNT));
        assert!(later.rows.position(&RowKey::from("removed:2-0")).is_some(), "an earlier removal stays listed");
    }

    #[test]
    fn war_goals_card_orders_goals_by_state_shows_justification_progress_and_keeps_missing_named() {
        let baked = Baked::new();
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!(baked.card(None, 0).err(), Some(views::common::choose_country()));

        let owner = baked.card(Some("KQA"), 0).unwrap();
        let keys: Vec<&str> = owner.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, [HELD_SECTION, "KQA#0/goal/1", "KQA#0/goal/0", USED_SECTION, "KQA#0/goal/2"], "goals sit under their state's section, a goal at war before a ready one, a used goal under Used");
        assert_eq!((words(&owner, HELD_SECTION, col::COUNT).as_deref(), words(&owner, USED_SECTION, col::COUNT).as_deref()), (Some("2"), Some("1")), "each section counts its own goals, so a used goal is never counted as held");
        assert_eq!(mark(&owner, "KQA#0/goal/1"), Some(StateMark::Running));
        assert_eq!(words(&owner, "KQA#0/goal/1", col::STATE).as_deref(), Some("At War"));
        assert_eq!(words(&owner, "KQA#0/goal/1", col::TITLE).as_deref(), Some("Qarn Union binds Zedland"), "a kind whose name takes the actor and target is filled with both");
        assert_eq!(mark(&owner, "KQA#0/goal/0"), Some(StateMark::Waiting));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::STATE).as_deref(), Some("Ready"));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::TIP).as_deref(), Some(format!("Expires {}", format_day(EXPIRY)).as_str()), "a ready goal's expiry is in its hover card");
        assert_eq!(at(&owner, "KQA#0/goal/0", col::FIGURE), &Cell::Empty, "a held goal's reading is its state");
        assert_eq!(words(&owner, "KQA#0/goal/0", col::TITLE).as_deref(), Some("Claim Land"));
        let goals = &baked.goals[&0].table;
        let target = goals.cell(goals.position(&RowKey::from("KQA#0/goal/0")).unwrap(), goals.column(TARGET).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert!(target.is_some(), "the fixture's goal names its target");
        assert_eq!(words(&owner, "KQA#0/goal/0", col::SUB), target, "the target is always named beside its flag");
        assert!(DEFAULT.options([("targetNames".to_owned(), OptionValue::Toggle(true))]).is_err(), "Show Names is gone; saved pages drop it once");
        assert!(matches!(at(&owner, "KQA#0/goal/0", col::FLAG), Cell::Art(_)));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::PLACE).as_deref(), Some("Upper Varn · Lowfen · State 13"));

        let paused = baked.card(Some("KQB"), 0).unwrap();
        assert_eq!(paused.rows.rows().first().map(|r| r.key.as_str()), Some(JUSTIFYING_SECTION));
        assert_eq!(mark(&paused, "KQB#1/justify/0"), Some(StateMark::Waiting));
        assert_eq!(at(&paused, "KQB#1/justify/0", col::FIGURE), &Cell::Empty, "a paused justification has no due date, and says Paused rather than Not Recorded");
        assert!(matches!(at(&paused, "KQB#1/justify/0", col::METER), Cell::Key(_)), "a justification draws its progress as a meter");
        let ten = Value::known(Fixed::integer(10));
        let fifty = Value::known(Fixed::integer(50));
        assert_eq!(paid(&ten, &fifty), (ten.clone(), fifty.clone()), "the meter reads points paid of the cost");
        assert_eq!(paid(&Value::known(Fixed::integer(60)), &fifty), (fifty.clone(), fifty.clone()), "progress past the cost fills the meter");
        assert!(matches!(paid(&ten, &Value::Zero).1, Value::NotRecorded(why) if why.as_str() == COST_NOT_RECORDED));
        let paying = baked.card(Some("KQB"), 1).unwrap();
        assert_eq!(mark(&paying, "KQB#1/justify/0"), Some(StateMark::Running));
        let led = paying.rows.position(&widget_data::model::RowKey::from("KQB#1/justify/0")).zip(paying.rows.column(col::FIGURE_LED)).map(|(row, column)| paying.rows.cell(row, column).clone());
        assert!(words(&paying, "KQB#1/justify/0", col::FIGURE).is_some() && led == Some(widget_data::model::Cell::Int(1)), "a justification being paid is due on a date, its label leading it");
        for hour in [3, 4] {
            let with_end = baked.card(Some("KQB"), hour).unwrap();
            assert_eq!(words(&with_end, "KQB#1/justify/0", col::FIGURE), Some(format_day(40 * 24)), "a recorded deadline stays put as the clock advances");
        }

        let unread = baked.card(Some("KQA"), 4).unwrap();
        assert!(reason_of(&unread, "KQA#0/goal/1", col::FIGURE).is_some_and(|why| why.starts_with("Whether the two countries are at war is")), "war not read is said, not guessed");
        assert_eq!(at(&unread, "KQA#0/goal/1", col::STATE_MARK), &Cell::Empty);

        assert_eq!(words(&owner, "KQA#0/goal/2", col::STATE).as_deref(), Some("Used"), "a goal spent and not at war with its target reads Used, never In Use beside a war long over");
        let none = baked.card(Some("KQD"), 0).unwrap();
        assert_eq!(none.spec.0.empty.as_ref().map(|e| e.label().to_owned()).as_deref(), Some(NONE), "a country holding no war goals says so as the body's state");
        assert_eq!(baked.card(Some("KZZ"), 0).err(), Some(views::common::country_absent()));
        assert!(baked.card(Some("KQA"), 2).err().is_some_and(|why| why.to_string().starts_with("War goals are")));
    }
}
