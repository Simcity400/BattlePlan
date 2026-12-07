use dataset::State;
use dataset::rows::{holders, reason};
use game_model::wargoals::{GoalState, goal_state};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_card::{CardBuilder, CardModel, StateMark};
use widget_core::date::format_day;
use widget_core::model::{Cell, Valid};
use widget_core::{Fixed, Format, NumberFormat, Percent, TextValue, Value};

use crate::war_goals::{AT_WAR, AVAILABLE, COMPLETION, COST, EXPIRES, HELD, NAME, PAUSED, PLACE, PROGRESS, TARGET, TARGET_ART, WAR_GOALS};

pub const CHOOSE: &str = "Choose a country to see its war goals.";
pub const NONE: &str = "No war goals at this date.";
pub const WAR_UNREAD: &str = "Whether the two countries are at war was not recorded";
pub const PAUSED_NO_DATE: &str = "A paused justification has no completion date";
pub const COST_NOT_RECORDED: &str = "The justification cost was not recorded";
pub const PROGRESS_UNREAD: &str = "Justification progress was not recorded";
pub const PAUSE_UNREAD: &str = "Whether the justification is paused was not recorded";
pub const NEVER_EXPIRES: &str = "Never expires";
pub const NO_COMPLETION_DATE: &str = "No completion date";

pub const NAMES: OptionSpec = OptionSpec { name: "targetNames", label: "Show Names", kind: OptionKind::Toggle { default: false } };

const OPTIONS: &[OptionSpec] = &[COUNTRY, NAMES];
const READS: &[Read] = &[Read { dataset: &WAR_GOALS, params: &[] }, LABELS];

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
        _ => Value::NotRecorded(reason("The dataset holds no reading here")),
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
    widget_card::named(words)
}

fn missing(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

pub fn days_left(completion: i32, hour: i32) -> i64 {
    (i64::from(completion) - i64::from(hour)).max(0).saturating_add(23) / 24
}

fn days(count: i64) -> String {
    if count == 1 { "1 day left".to_owned() } else { format!("{count} days left") }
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

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let names = options.toggle(NAMES.name);
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    if let Some(Side::Read(labels)) = beside.of(LABELS.dataset)
        && labels.missing.is_none()
        && holders(&labels.table, tag).next().is_none()
    {
        return Err(format!("No country holds {tag} at this hour."));
    }
    let c = Columns::of(state)?;
    let table = &state.table;
    let rows: Vec<(&str, &[Cell])> = holders(table, tag).filter_map(|key| table.position(key)).map(|at| (table.rows()[at].key.as_str(), table.rows()[at].cells.as_slice())).collect();
    let mut goals: Vec<(GoalState, Option<String>, &str, &[Cell])> = Vec::new();
    let mut builder = CardBuilder::new(hour, "Justified", Format::Number(NumberFormat::new(0).percent(Percent::Fraction)));
    builder.strong_titles();
    for &(key, row) in &rows {
        if whole(&value(&row[c.held])) != Ok(0) {
            let (shown, why) = state_of(row, &c, hour);
            goals.push((shown, why, key, row));
            continue;
        }
        let justified = justified(&value(&row[c.progress]), &value(&row[c.cost]));
        let paused = whole(&value(&row[c.paused]));
        let completes = value(&row[c.completion]);
        let completion = whole(&completes).ok().and_then(|hour| i32::try_from(hour).ok());
        let figure = match (&paused, completion) {
            (Ok(0), Some(completion)) => known(&days(days_left(completion, hour))),
            (Ok(0), None) if matches!(completes, Value::NotApplicable(_)) => known(NO_COMPLETION_DATE),
            (Ok(0), None) => missing(COST_NOT_RECORDED),
            (Ok(_), _) => missing(PAUSED_NO_DATE),
            (Err(why), _) => missing(why.as_deref().unwrap_or(PAUSE_UNREAD)),
        };
        let item = decorate(builder.item(key, title(row, &c)), row, &c, names).meter(justified, Value::known(Fixed::integer(1))).figure("Days left", figure);
        match paused {
            Ok(0) => item.state(StateMark::Running, known("Justifying")),
            Ok(_) => item.state(StateMark::Waiting, known("Paused")),
            Err(_) => item,
        };
    }
    goals.sort_by_key(|(shown, ..)| *shown);
    for (shown, why, key, row) in goals {
        let item = decorate(builder.item(key, title(row, &c)), row, &c, names);
        let expires = value(&row[c.expires]);
        let item = match shown {
            GoalState::Unknown => item.figure("State", missing(why.as_deref().unwrap_or(WAR_UNREAD))),
            GoalState::Ready => match whole(&expires).ok().and_then(|hour| i32::try_from(hour).ok()) {
                Some(at) => item.figure("Expiry", known(&format!("Expires {}", format_day(at)))),
                None if matches!(expires, Value::NotApplicable(_)) => item.figure("Expiry", known(NEVER_EXPIRES)),
                None => item.figure("Expiry", missing(expires.reason().map_or(crate::war_goals::NO_EXPIRY, |why| why.as_str()))),
            },
            GoalState::Expired => match whole(&expires).ok().and_then(|hour| i32::try_from(hour).ok()) {
                Some(at) => item.figure("Expired", known(&format_day(at))),
                None => item,
            },
            GoalState::AtWar | GoalState::InUse => item,
        };
        match shown {
            GoalState::AtWar => item.state(StateMark::Running, known("At war")),
            GoalState::Ready => item.state(StateMark::Waiting, known("Ready")),
            GoalState::InUse => item.state(StateMark::Running, known("In use")),
            GoalState::Expired => item.state(StateMark::Ended, known("Expired")),
            GoalState::Unknown => item,
        };
    }
    if rows.is_empty() {
        builder.list("none", None, Vec::new(), known(NONE));
    }
    builder.build().map_err(|refusal| refusal.to_string())
}

pub fn justified(progress: &Value, cost: &Value) -> Value {
    let Some(cost) = cost.exact().filter(|cost| *cost > Fixed::integer(0)) else { return Value::NotRecorded(reason(COST_NOT_RECORDED)) };
    let Some(progress) = progress.exact() else { return Value::NotRecorded(reason(progress.reason().map_or(PROGRESS_UNREAD, |why| why.as_str()))) };
    let aligned = |fixed: Fixed, scale: u8| fixed.units().checked_mul(10i128.checked_pow(u32::from(scale))?);
    match aligned(progress, cost.scale()).zip(aligned(cost, progress.scale())).and_then(|(part, whole)| Fixed::from_ratio(part.clamp(0, whole), whole)) {
        Some(fraction) => Value::known(fraction),
        None => Value::NotRecorded(reason(PROGRESS_UNREAD)),
    }
}

fn title(row: &[Cell], c: &Columns) -> TextValue {
    text(&row[c.name]).unwrap_or_else(|| missing(crate::war_goals::KIND_NOT_RECORDED))
}

fn decorate<'a>(mut item: widget_card::ItemMut<'a>, row: &[Cell], c: &Columns, names: bool) -> widget_card::ItemMut<'a> {
    match text(&row[c.target]) {
        Some(unheld @ TextValue::NotRecorded(_)) => item = item.sub(unheld),
        Some(target) if names => item = item.sub(target),
        _ => {}
    }
    if let Cell::Art(art) = &row[c.art] {
        item = item.flag(art.clone());
    }
    if let Some(place) = text(&row[c.place]) {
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
    use widget_card::col;
    use widget_core::model::RowKey;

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

        fn card(&self, tag: Option<&str>, hour: i32) -> Result<Valid<CardModel>, String> {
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
    fn war_goals_card_orders_goals_by_state_shows_justification_progress_and_keeps_missing_named() {
        let baked = Baked::new();
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!(baked.card(None, 0).err().as_deref(), Some(CHOOSE));

        let owner = baked.card(Some("KQA"), 0).unwrap();
        let keys: Vec<&str> = owner.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["KQA#0/goal/1", "KQA#0/goal/0", "KQA#0/goal/2"], "a goal at war comes before a ready one");
        assert_eq!(mark(&owner, "KQA#0/goal/1"), Some(StateMark::Running));
        assert_eq!(words(&owner, "KQA#0/goal/1", col::STATE).as_deref(), Some("At war"));
        assert_eq!(words(&owner, "KQA#0/goal/1", col::TITLE).as_deref(), Some("Qarn Union binds Zedland"), "a kind whose name takes the actor and target is filled with both");
        assert_eq!(mark(&owner, "KQA#0/goal/0"), Some(StateMark::Waiting));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::STATE).as_deref(), Some("Ready"));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::FIGURE).as_deref(), Some(format!("Expires {}", format_day(EXPIRY)).as_str()));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::TITLE).as_deref(), Some("Claim Land"));
        assert_eq!(at(&owner, "KQA#0/goal/0", col::SUB), &Cell::Empty, "a held target is shown by its flag");
        let named = {
            let options = DEFAULT.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("targetNames".to_owned(), OptionValue::Toggle(true))]).unwrap();
            let sides = [Side::Read(Arc::new(baked.labels[&0].clone()))];
            card(&options, &baked.goals[&0], &Population::default(), &Beside::new(DEFAULT.beside(), &sides), 0).unwrap()
        };
        let goals = &baked.goals[&0].table;
        let target = goals.cell(goals.position(&RowKey::from("KQA#0/goal/0")).unwrap(), goals.column(TARGET).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert!(target.is_some(), "the fixture's goal names its target");
        assert_eq!(words(&named, "KQA#0/goal/0", col::SUB), target, "with names shown, a held target's name is written beside its flag");
        assert!(matches!(at(&owner, "KQA#0/goal/0", col::FLAG), Cell::Art(_)));
        assert_eq!(words(&owner, "KQA#0/goal/0", col::PLACE).as_deref(), Some("Upper Varn · Lowfen · State 13"));

        let paused = baked.card(Some("KQB"), 0).unwrap();
        assert_eq!(mark(&paused, "KQB#1/justify/0"), Some(StateMark::Waiting));
        assert_eq!(reason_of(&paused, "KQB#1/justify/0", col::FIGURE).as_deref(), Some(PAUSED_NO_DATE));
        assert!(matches!(at(&paused, "KQB#1/justify/0", col::METER), Cell::Key(_)), "a justification draws its progress as a meter");
        assert_eq!(justified(&Value::known(Fixed::integer(10)), &Value::known(Fixed::integer(50))), Value::known(Fixed::from_ratio(1, 5).unwrap()));
        assert_eq!(justified(&Value::known(Fixed::integer(60)), &Value::known(Fixed::integer(50))), Value::known(Fixed::integer(1)), "progress past the cost fills the meter");
        assert!(matches!(justified(&Value::known(Fixed::integer(10)), &Value::Zero), Value::NotRecorded(why) if why.as_str() == COST_NOT_RECORDED));
        let paying = baked.card(Some("KQB"), 1).unwrap();
        assert_eq!(mark(&paying, "KQB#1/justify/0"), Some(StateMark::Running));
        assert_eq!(words(&paying, "KQB#1/justify/0", col::FIGURE).as_deref(), Some("40 days left"));

        let unread = baked.card(Some("KQA"), 4).unwrap();
        assert!(reason_of(&unread, "KQA#0/goal/1", col::FIGURE).is_some_and(|why| why.starts_with("Whether the two countries are at war is not known")), "war not read is said, not guessed");
        assert_eq!(at(&unread, "KQA#0/goal/1", col::STATE_MARK), &Cell::Empty);

        let none = baked.card(Some("KQD"), 0).unwrap();
        assert_eq!(words(&none, "none", col::NONE).as_deref(), Some(NONE));
        assert_eq!(baked.card(Some("KZZ"), 0).err().as_deref(), Some("No country holds KZZ at this hour."));
        assert!(baked.card(Some("KQA"), 2).err().is_some_and(|why| why.starts_with("War goals are not known at this hour")));
    }
}
