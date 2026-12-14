use dataset::State;
use widget_data::model::Cell;
use widget_data::body::{Action, Ask, Blocked, Why};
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
        Followed::Absent(why) => Err(not_here(option, &why)),
    }
}

pub fn choose(choices: &Choices) -> Blocked {
    Blocked::Choose(Ask::control(Action::Choose(choices.choose)))
}

pub fn not_here(option: &OptionSpec, why: impl Into<Why>) -> Blocked {
    let ask = Ask::titled(&format!("No {}", option.label)).because(why);
    Blocked::NotHere(match option.kind.choices() {
        Some(choices) => ask.offering(Action::Choose(choices.choose)),
        None => ask,
    })
}

pub fn chosen_gone(option: &OptionSpec, many: bool) -> Blocked {
    let what = option.label.to_lowercase();
    let why = if many { Why::sentence(&format!("None of the chosen {what} is in this recording at this hour")) } else { Why::sentence(&format!("The chosen {what} is not in this recording at this hour")) };
    let ask = Ask::titled(&format!("Chosen {} Not Found", option.label)).because(why);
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
        Followed::Absent(why) => Err(not_here(option, &why)),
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
            Followed::Absent(why) => return Err(not_here(option, &why)),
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
    let mut seen = std::collections::HashSet::new();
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
            None => (widget_data::missing::NOT_RECORDED.to_owned(), Some(unnamed(choices, t, row))),
        };
        out.push(Listed { key: key.to_owned(), label, missing, art, group: text(row, choices.group) });
    }
    out.sort_by(|a, b| (&a.group, a.missing.is_some(), &a.label, &a.key).cmp(&(&b.group, b.missing.is_some(), &b.label, &b.key)));
    out
}

fn unnamed(choices: &Choices, t: &widget_data::model::Table, row: usize) -> String {
    match t.column(choices.label).map(|c| t.cell(row, c)) {
        Some(Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why))) => why.as_str().to_owned(),
        _ => widget_data::missing::NAME_NOT_HELD.to_owned(),
    }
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
    if choices.dataset.shape != dataset::Shape::Table {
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, State};
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Reason, Text, TextValue};

    use super::*;
    use crate::{OptionValue, Read};

    static MIXED: Descriptor = Descriptor {
        name: "test.mixed-choices",
        version: 1,
        title: "Mixed",
        shape: Shape::Table,
        key: "row key",
        columns: &[ColumnSpec::new("id", CellKind::Text, "choice key"), ColumnSpec::new("label", CellKind::Text, "choice label")],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "",
    };

    static MIXED_CHOICES: Choices = Choices {
        dataset: &MIXED,
        key: "id",
        label: "label",
        art: None,
        group: None,
        choose: "Choose An Item",
        find: "Find an item",
        every: None,
    unset: Unset::Choose,
    };

    const ITEM: OptionSpec = OptionSpec { name: "item", label: "Item", kind: OptionKind::Row(&MIXED_CHOICES) };

    #[test]
    fn choices_skip_rows_with_an_empty_label_cell_and_list_an_unrecorded_label_as_not_recorded_never_by_its_raw_key() {
        let mut table = Table::new(vec![Column::new("id", "Id"), Column::new("label", "Label")]);
        let known = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        table.push(RowKey::from("c:10.0"), vec![known("10.0"), Cell::Empty]).unwrap();
        table.push(RowKey::from("w:10.0"), vec![known("10.0"), known("First conflict")]).unwrap();
        table.push(RowKey::from("w:20.0"), vec![known("20.0"), Cell::Text(TextValue::NotRecorded(Reason::new("unnamed").unwrap()))]).unwrap();
        let state = Arc::new(State::new(table));
        let rows = listed(&MIXED_CHOICES, &state);
        assert_eq!(rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect::<Vec<_>>(), [("10.0", "First conflict"), ("20.0", widget_data::missing::NOT_RECORDED)], "an unnamed row stays listed, and choosable, after the named ones, never shown by its raw key");
        assert_eq!(rows.iter().map(|r| r.missing.as_deref()).collect::<Vec<_>>(), [None, Some("unnamed")], "and it carries the recording's reason for the missing name");
        let reads = [Read { dataset: &MIXED, params: &[] }];
        let sides = [Side::Read(Arc::clone(&state))];
        let beside = Beside::new(&reads, &sides);
        let options = Options::of(&[ITEM], [("item".to_owned(), OptionValue::Row(Some(Arc::from("10.0"))))]).unwrap();
        let picked = one(&options, &beside, &ITEM).unwrap();
        assert_eq!(picked.row, 1);
        assert_eq!(picked.label(&MIXED_CHOICES).text().map(Text::as_str), Some("First conflict"));
        let unnamed = Options::of(&[ITEM], [("item".to_owned(), OptionValue::Row(Some(Arc::from("20.0"))))]).unwrap();
        let picked = one(&unnamed, &beside, &ITEM).unwrap();
        assert!(matches!(picked.label(&MIXED_CHOICES), TextValue::NotRecorded(_)));
    }

    static LEADERS: Descriptor = Descriptor {
        name: "test.scoped-leaders",
        version: 1,
        title: "Leaders",
        shape: Shape::Table,
        key: "row key",
        columns: &[ColumnSpec::new("name", CellKind::Text, "leader name"), ColumnSpec::new("country", CellKind::Text, "leader's country tag"), ColumnSpec::new("skill", CellKind::Value, "skill")],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "",
    };

    fn best_among(scope: &crate::CountryScope<'_>, state: &State) -> Result<Followed<String>, String> {
        let t = &state.table;
        let (country, skill) = (t.column("country").unwrap(), t.column("skill").unwrap());
        let tag = |row: usize| t.cell(row, country).text().and_then(TextValue::text).map(|text| text.as_str().to_owned()).unwrap_or_default();
        let best = (0..t.len()).filter(|&row| scope.holds(&tag(row))).max_by_key(|&row| t.cell(row, skill).value().and_then(widget_data::Value::measured));
        Ok(best.map_or_else(|| Followed::Absent(Why::phrase("no leader in the scope")), |row| Followed::Row(t.rows()[row].key.as_str().to_owned())))
    }

    static TOP_LEADER: Choices = Choices {
        dataset: &LEADERS,
        key: "",
        label: "name",
        art: None,
        group: Some("country"),
        choose: "Choose A Leader",
        find: "Find a leader",
        every: None,
    unset: Unset::Scoped(crate::Scoped { country: "country", follow: Some(best_among), automatic: "Top General" }),
    };

    static ANY_LEADER: Choices = Choices {
        dataset: &LEADERS,
        key: "",
        label: "name",
        art: None,
        group: Some("country"),
        choose: "Choose A Leader",
        find: "Find a leader",
        every: None,
    unset: Unset::Scoped(crate::Scoped { country: "country", follow: None, automatic: "" }),
    };

    static ELSEWHERE: Choices = Choices {
        dataset: &LEADERS,
        key: "",
        label: "name",
        art: None,
        group: None,
        choose: "Choose A Leader",
        find: "Find a leader",
        every: None,
    unset: Unset::Scoped(crate::Scoped { country: "owner", follow: None, automatic: "" }),
    };

    #[test]
    fn a_scoped_choice_follows_the_best_row_among_its_countries_and_offers_only_their_rows() {
        use crate::common::{COUNTRY, SCOPE, SCOPED_COUNTRIES, SCOPED_COUNTRY};
        const LEADER: OptionSpec = OptionSpec { name: "leader", label: "Leader", kind: OptionKind::Row(&TOP_LEADER) };
        static SCOPED: [OptionSpec; 4] = [SCOPE, SCOPED_COUNTRY, SCOPED_COUNTRIES, LEADER];
        static PLAIN: [OptionSpec; 2] = [COUNTRY, LEADER];
        let mut table = Table::new(vec![Column::new("name", "Name"), Column::new("country", "Country"), Column::new("skill", "Skill")]);
        let known = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        let skill = |n: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::integer(i128::from(n))));
        for (key, name, tag, level) in [("1", "Arno Vell", "ZZA", 3), ("2", "Brin Oster", "ZZA", 5), ("3", "Cato Rhee", "ZZB", 7), ("4", "Dace Lund", "ZZC#2", 9)] {
            table.push(RowKey::from(key), vec![known(name), known(tag), skill(level)]).unwrap();
        }
        let state = Arc::new(State::new(table));
        let reads = [Read { dataset: &LEADERS, params: &[] }];
        let sides = [Side::Read(Arc::clone(&state))];
        let beside = Beside::new(&reads, &sides);
        let given = |schema: &'static [OptionSpec], pairs: &[(&str, OptionValue)]| Options::of(schema, pairs.iter().map(|(name, value)| ((*name).to_owned(), value.clone()))).unwrap();
        let header = [("country", OptionValue::Country(Some(Arc::from("ZZA"))))];
        let top = |options: &Options| match one_followed(options, &beside, &LEADER) {
            Ok(Followed::Row(picked)) => Ok((picked.key, picked.followed)),
            Ok(Followed::Absent(why)) => Err(crate::not_recorded(why)),
            Err(why) => Err(why),
        };

        assert_eq!(top(&given(&PLAIN, &header)), Ok(("2".to_owned(), true)), "with no scope option the rule follows the one country, as today");
        assert_eq!(top(&given(&SCOPED, &header)), Ok(("2".to_owned(), true)), "the selected country by default");
        let every = given(&SCOPED, &[("scope", OptionValue::Choice(Arc::from("every"))), header[0].clone()]);
        assert_eq!(top(&every), Ok(("4".to_owned(), true)), "every country: the best of all, a tag held under a slot included");
        assert_eq!(every.country("country"), None, "the selected country is not applied while the scope is every country");
        let chosen = given(&SCOPED, &[("scope", OptionValue::Choice(Arc::from("chosen"))), header[0].clone(), ("countries", OptionValue::Countries(vec![Arc::from("ZZA"), Arc::from("ZZB")]))]);
        assert_eq!(top(&chosen), Ok(("3".to_owned(), true)), "chosen countries: the best among them");
        assert_eq!(top(&given(&SCOPED, &[("scope", OptionValue::Choice(Arc::from("chosen")))])), Err(choose(&TOP_LEADER)), "chosen with none chosen asks for them, with the chooser that holds both");
        let picked = given(&SCOPED, &[("scope", OptionValue::Choice(Arc::from("every"))), ("leader", OptionValue::Row(Some(Arc::from("1"))))]);
        assert_eq!(top(&picked), Ok(("1".to_owned(), false)), "a chosen row is drawn whatever the scope");

        let offered = |options: &Options, choices: &Choices| crate::common::scope(options, choices.choose).ok().and_then(|scope| within(choices, &state, &scope)).map(|keys| keys.into_iter().collect::<Vec<_>>());
        assert_eq!(offered(&given(&SCOPED, &header), &TOP_LEADER), Some(vec!["1".to_owned(), "2".to_owned()]), "the picker offers the selected country's rows");
        assert_eq!(offered(&chosen, &TOP_LEADER), Some(vec!["1".to_owned(), "2".to_owned(), "3".to_owned()]));
        assert_eq!(offered(&every, &TOP_LEADER), None, "every country filters nothing");
        assert_eq!(offered(&chosen, &ANY_LEADER), Some(vec!["1".to_owned(), "2".to_owned(), "3".to_owned()]), "a scoped choice with no follow rule is filtered the same");
        assert_eq!(offered(&given(&PLAIN, &header), &MIXED_CHOICES), None, "a choice without a scope is never filtered");
        let leaders = OptionSpec { name: "leaders", label: "Leaders", kind: OptionKind::Rows(&ANY_LEADER) };
        assert!(matches!(any(&given(&SCOPED, &header), &beside, &leaders), Err(why) if why == choose(&ANY_LEADER)), "a scoped choice with no follow rule must be chosen");

        static FIXED: &[Read] = &[Read { dataset: &dataset::catalogue::ARMY, params: &[] }, Read { dataset: &LEADERS, params: &[] }];
        static VIEW: crate::View = crate::View { kind: "test", view: "scoped", title: "Scoped", group: "Test", label: "Scoped", family: crate::Family::Card, reads: FIXED, options: &SCOPED, program: crate::Program::Card(|_, _, _, _, _| Err(crate::not_recorded(""))), choose: None };
        assert_eq!(VIEW.hosted(), Ok(()));
        static WITHOUT_LIST: [OptionSpec; 3] = [SCOPE, SCOPED_COUNTRY, LEADER];
        assert!(matches!(crate::View { options: &WITHOUT_LIST, ..VIEW }.hosted(), Err(crate::ViewError::Choices { option: "leader", .. })), "a scope option needs the countries its chosen scope reads");
        static ELSEWHERE_OPTIONS: [OptionSpec; 4] = [SCOPE, SCOPED_COUNTRY, SCOPED_COUNTRIES, OptionSpec { name: "leader", label: "Leader", kind: OptionKind::Row(&ELSEWHERE) }];
        assert!(matches!(crate::View { options: &ELSEWHERE_OPTIONS, ..VIEW }.hosted(), Err(crate::ViewError::Choices { option: "leader", .. })), "a scope read from a column the rows lack is refused");
    }
}
