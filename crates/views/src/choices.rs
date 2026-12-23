use dataset::State;
use widget_data::model::Cell;
use widget_data::body::{Action, Ask, Blocked};
use widget_data::{Art, TextValue};

use crate::common::{COUNTRIES, COUNTRY, SCOPE, scope};
use crate::{Beside, Choices, CountryScope, Followed, OptionKind, OptionSpec, Options, Scoped, Side, Unset};

pub struct Picked<'s> {
    pub key: String,
    pub state: &'s State,
    pub row: usize,
    pub followed: bool,
}

impl Picked<'_> {
    pub fn label(&self, choices: &Choices) -> TextValue {
        label_of(choices, self.state, self.row)
    }
}

pub struct Picks<'s> {
    pub state: &'s State,
    pub every: bool,
    pub keys: Vec<String>,
    pub rows: Vec<usize>,
    pub gone: Option<String>,
}

impl Picks<'_> {
    pub fn holds(&self, key: &str) -> bool {
        self.every || self.keys.iter().any(|k| k == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub label: String,
    pub missing: Option<String>,
    pub art: Option<Art>,
    pub group: Option<String>,
}

pub fn absent(option: &OptionSpec, keys: &[&str]) -> String {
    match keys {
        [one] => format!("{} {one} is not in this recording at this hour", option.label),
        many => format!("{} {} are not in this recording at this hour", option.label, many.join(", ")),
    }
}

fn spec(option: &OptionSpec) -> Result<&'static Choices, String> {
    option.kind.choices().ok_or_else(|| format!("The option {} is not a choice of the recording's rows", option.name))
}

fn rows<'s>(option: &OptionSpec, choices: &Choices, beside: &Beside<'s>) -> Result<&'s State, widget_data::missing::Missing> {
    match beside.of(choices.dataset) {
        Some(Side::Read(state)) => match &state.missing {
            Some(why) => Err(why.clone()),
            None => Ok(state.as_ref()),
        },
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(format!("This view takes its {} choices from {}, and it was not read", option.label.to_lowercase(), choices.dataset.name).into()),
    }
}

fn has_label(choices: &Choices, state: &State, row: usize) -> bool {
    let t = &state.table;
    t.column(choices.label).is_none_or(|c| !matches!(t.cell(row, c), Cell::Empty))
}

fn key_at<'s>(choices: &Choices, state: &'s State, row: usize) -> Option<&'s str> {
    if !has_label(choices, state, row) {
        return None;
    }
    let t = &state.table;
    if choices.key.is_empty() {
        return t.rows().get(row).map(|r| r.key.as_str());
    }
    match t.column(choices.key).map(|c| t.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(key))) => Some(key.as_str()),
        _ => None,
    }
}

fn find(choices: &Choices, state: &State, key: &str) -> Option<usize> {
    (0..state.table.len()).find(|&row| key_at(choices, state, row) == Some(key))
}

fn label_of(choices: &Choices, state: &State, row: usize) -> TextValue {
    let t = &state.table;
    match t.column(choices.label).map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::from_option(key_at(choices, state, row), widget_data::Reason::new("The recording holds no name for this choice").expect("fixed reason")),
    }
}

fn followed(choices: &Choices, options: &Options, state: &State, beside: &Beside<'_>) -> Result<Followed<String>, Blocked> {
    match choices.unset {
        Unset::Follow(rule) => {
            let country = options.country(COUNTRY.name).ok_or_else(|| choose(choices))?;
            Ok(rule(country, state).map_err(crate::not_recorded)?)
        }
        Unset::Lead(rule) => {
            let country = options.country(COUNTRY.name).ok_or_else(|| choose(choices))?;
            match rule(country, state, beside).map_err(crate::not_recorded)? {
                Followed::Row(keys) => keys.into_iter().next().map(Followed::Row).ok_or_else(|| choose(choices)),
                Followed::Absent(why) => Ok(Followed::Absent(why)),
            }
        }
        Unset::Scoped(Scoped { follow: Some(rule), .. }) => Ok(rule(&scope(options, choices.choose)?, state).map_err(crate::not_recorded)?),
        Unset::Scoped(Scoped { follow: None, .. }) | Unset::Choose | Unset::Every => Err(choose(choices)),
    }
}

pub fn start(option: &OptionSpec, options: &Options, beside: &Beside<'_>) -> Option<String> {
    let choices = option.kind.choices().filter(|choices| choices.unset.follows())?;
    let state = rows(option, choices, beside).ok()?;
    match followed(choices, options, state, beside) {
        Ok(Followed::Row(key)) => Some(key),
        Ok(Followed::Absent(_)) | Err(_) => None,
    }
}

fn lead(rule: crate::Lead, choices: &Choices, options: &Options, state: &State, beside: &Beside<'_>, option: &OptionSpec) -> Result<Vec<String>, Blocked> {
    let country = options.country(COUNTRY.name).ok_or_else(|| choose(choices))?;
    match rule(country, state, beside).map_err(crate::not_recorded)? {
        Followed::Row(keys) if !keys.is_empty() => Ok(keys),
        Followed::Row(_) => Err(choose(choices)),
        Followed::Absent(_) => Err(not_here(option)),
    }
}

pub fn choose(choices: &Choices) -> Blocked {
    Blocked::Choose(Ask::control(Action::Choose(choices.choose)))
}

const NO_NAME: &str = "The recording holds no name for this row";

fn unnamed(choices: &Choices, t: &widget_data::model::Table, row: usize) -> String {
    match t.column(choices.label).map(|c| t.cell(row, c)) {
        Some(Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why))) => why.as_str().to_owned(),
        _ => NO_NAME.to_owned(),
    }
}

pub fn not_here(option: &OptionSpec) -> Blocked {
    let ask = Ask::titled(&format!("No {}", option.label));
    Blocked::NotHere(match option.kind.choices() {
        Some(choices) => ask.offering(Action::Choose(choices.choose)),
        None => ask,
    })
}

pub(crate) fn chosen_gone(option: &OptionSpec, many: bool) -> Blocked {
    let _ = many;
    let ask = Ask::titled(&format!("Chosen {} Not Found", option.label));
    Blocked::Gone(match option.kind.choices() {
        Some(choices) => ask.offering(Action::Choose(choices.choose)),
        None => ask,
    })
}

pub fn one_followed<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Followed<Picked<'s>>, Blocked> {
    let choices = spec(option).map_err(crate::not_recorded)?;
    let state = rows(option, choices, beside).map_err(crate::not_recorded)?;
    let (key, followed) = match options.row(option.name) {
        Some(key) => (key.to_owned(), false),
        None => match followed(choices, options, state, beside)? {
            Followed::Row(key) => (key, true),
            Followed::Absent(why) => return Ok(Followed::Absent(why)),
        },
    };
    let row = find(choices, state, &key).ok_or_else(|| chosen_gone(option, false))?;
    Ok(Followed::Row(Picked { key, state, row, followed }))
}

pub fn one<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Picked<'s>, Blocked> {
    match one_followed(options, beside, option)? {
        Followed::Row(picked) => Ok(picked),
        Followed::Absent(_) => Err(not_here(option)),
    }
}

pub fn any<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Picks<'s>, Blocked> {
    let choices = spec(option).map_err(crate::not_recorded)?;
    let state = rows(option, choices, beside).map_err(crate::not_recorded)?;
    let saved = options.rows(option.name);
    let wanted: Vec<String> = match (saved.is_empty(), choices.unset) {
        (false, _) => saved.iter().map(|key| key.to_string()).collect(),
        (true, Unset::Every) => return Ok(Picks { state, every: true, keys: Vec::new(), rows: (0..state.table.len()).collect(), gone: None }),
        (true, Unset::Lead(rule)) => lead(rule, choices, options, state, beside, option)?,
        (true, unset) if unset.follows() => match followed(choices, options, state, beside)? {
            Followed::Row(key) => vec![key],
            Followed::Absent(_) => return Err(not_here(option)),
        },
        (true, Unset::Follow(_) | Unset::Scoped(_) | Unset::Choose) => return Err(choose(choices)),
    };
    let held: Vec<usize> = (0..state.table.len()).filter(|&row| key_at(choices, state, row).is_some_and(|key| wanted.iter().any(|w| w == key))).collect();
    let (keys, missing): (Vec<String>, Vec<String>) = wanted.into_iter().partition(|key| held.iter().any(|&row| key_at(choices, state, row) == Some(key.as_str())));
    let missing: Vec<&str> = missing.iter().map(String::as_str).collect();
    if keys.is_empty() {
        return Err(chosen_gone(option, true));
    }
    let gone = (!missing.is_empty()).then(|| absent(option, &missing));
    Ok(Picks { state, every: false, keys, rows: held, gone })
}

pub fn listed(choices: &Choices, state: &State) -> Vec<Listed> {
    let t = &state.table;
    let text = |row: usize, column: Option<&str>| match column.and_then(|c| t.column(c)).map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.text().map(|text| text.as_str().to_owned()),
        _ => None,
    };
    let mut out: Vec<Listed> = Vec::new();
    let mut seen = widget_data::hash::HashSet::default();
    for row in 0..t.len() {
        let Some(key) = key_at(choices, state, row) else { continue };
        if !seen.insert(key) {
            continue;
        }
        let art = match choices.art.and_then(|c| t.column(c)).map(|c| t.cell(row, c)) {
            Some(Cell::Art(art)) => Some(art.clone()),
            _ => None,
        };
        let (label, missing) = match text(row, Some(choices.label)) {
            Some(label) => (label, None),
            None => (widget_data::missing::BLANK_VALUE.to_owned(), Some(unnamed(choices, t, row))),
        };
        let lumped = text(row, Some(dataset::categories::CATEGORY_KEY.key)).is_some_and(|token| dataset::categories::Category::of_token(&token).is_ok_and(dataset::categories::Category::lumps_types));
        out.push(Listed { key: key.to_owned(), label, missing, art, group: text(row, choices.group).filter(|_| !lumped) });
    }
    out.sort_by(|a, b| (&a.group, a.missing.is_some(), &a.label, &a.key).cmp(&(&b.group, b.missing.is_some(), &b.label, &b.key)));
    out
}

pub fn within(choices: &Choices, state: &State, scope: &CountryScope<'_>) -> Option<std::collections::BTreeSet<String>> {
    let Unset::Scoped(Scoped { country, .. }) = choices.unset else { return None };
    if *scope == CountryScope::Every {
        return None;
    }
    let t = &state.table;
    let column = t.column(country);
    let tag_at = |row: usize| match column.map(|c| t.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(tag))) => Some(tag.as_str()),
        _ => None,
    };
    Some((0..t.len()).filter(|&row| tag_at(row).is_some_and(|tag| scope.holds(tag))).filter_map(|row| key_at(choices, state, row)).map(str::to_owned).collect())
}

pub fn hosted(view: &crate::View, option: &OptionSpec) -> Result<(), &'static str> {
    let Some(choices) = option.kind.choices() else { return Ok(()) };
    if !view.beside().iter().any(|read| read.dataset.name == choices.dataset.name) {
        return Err("its choices dataset is not one of the view's reads beside its first");
    }
    if !matches!(choices.dataset.shape, dataset::Shape::Table | dataset::Shape::Countries(_)) {
        return Err("its choices dataset is not a table");
    }
    let declares = |spec: &OptionSpec| view.options.iter().any(|o| o.name == spec.name && o.kind.plain() == spec.kind.plain());
    if choices.unset.follows() && !declares(&COUNTRY) {
        return Err("it follows the header country, and the view has no country option to follow it with");
    }
    if let Unset::Scoped(Scoped { country, .. }) = choices.unset {
        if !choices.dataset.columns.iter().any(|column| column.key == country) {
            return Err("its scope reads each row's country from a column its choices dataset does not hold");
        }
        if declares(&SCOPE) && !(declares(&COUNTRY) && declares(&COUNTRIES)) {
            return Err("its scope can be one country or chosen countries, and the view lacks the country or countries option either needs");
        }
    }
    if matches!(option.kind.plain(), OptionKind::Row(_)) && matches!(choices.unset, Unset::Every) {
        return Err("a single choice cannot stand for every row when unset");
    }
    Ok(())
}
