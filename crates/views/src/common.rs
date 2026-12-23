use std::sync::Arc;

use widget_models::bars::{Bind, Who};
use widget_data::format::format_shown;
use widget_data::model::{RowKey, Table};
use widget_data::{Format, Text, TextValue, Value};

use crate::labels::Labels;
use crate::{Beside, CountryScope, OptionKind, OptionSpec, Options};

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) } };
pub const TOP_CHOICES: &[u32] = &[5, 10, 15, 20];
pub const SHOWN: OptionSpec = OptionSpec { kind: OptionKind::Count { min: 1, max: 1_500, default: Some(9) }, ..TOP };
pub(crate) const SHOWN_CHOICES: &[u32] = &[5, 9, 15];

pub fn top_choices(spec: &OptionSpec) -> &'static [u32] {
    if *spec == SHOWN { SHOWN_CHOICES } else { TOP_CHOICES }
}
pub const DRILL_PATH: &str = "@path";
pub const FOLLOW: OptionSpec = OptionSpec { name: "follow", label: "Always Show", kind: OptionKind::Country };
pub const HIGHLIGHT: OptionSpec = OptionSpec { name: "highlight", label: "Highlight Selected Country", kind: OptionKind::Toggle { default: true } };
pub const RANK_CHANGES: OptionSpec = OptionSpec { name: "rankChanges", label: "Rank Changes", kind: OptionKind::Toggle { default: true } };
pub const NAMES: OptionSpec = OptionSpec { name: "countryNames", label: "Country Names", kind: OptionKind::Toggle { default: true } };
pub const COUNTRIES: OptionSpec = OptionSpec { name: "countries", label: "Countries", kind: OptionKind::Countries };
pub const COUNTRY: OptionSpec = OptionSpec { name: "country", label: "Country", kind: OptionKind::Country };
pub const ONE_COUNTRY: OptionSpec = OptionSpec { name: "oneCountry", label: "Single Country", kind: OptionKind::Toggle { default: false } };
pub const SINGLE: OptionSpec = OptionSpec { kind: COUNTRY.kind.shown_when(crate::When::on(ONE_COUNTRY.name)), ..COUNTRY };
pub const MULTIPLE: OptionSpec = OptionSpec { kind: COUNTRIES.kind.shown_when(crate::When::off(ONE_COUNTRY.name)), ..COUNTRIES };

pub const SELECTED: &str = "selected";
pub const EVERY: &str = "every";
pub const CHOSEN: &str = "chosen";
pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: "Countries",
    kind: OptionKind::Choice { choices: &[(SELECTED, "Selected Country"), (EVERY, "Every Country"), (CHOSEN, "Chosen Countries")], default: SELECTED },
};

pub(crate) const COUNTRY_ABSENT: &str = "Country Not Present";

pub const BANKED_DAYS_NOT_RECORDED: &str = "Banked days were not recorded";

pub fn banked_days(value: Option<&Value>) -> TextValue {
    let days = value.and_then(Value::exact).and_then(|n| format_shown(n, &Format::Amount).ok());
    let Some(days) = days else {
        let why = value.and_then(Value::reason).cloned().unwrap_or_else(|| dataset::rows::reason(BANKED_DAYS_NOT_RECORDED));
        return TextValue::NotRecorded(why);
    };
    let unit = if days == "1" { "Day" } else { "Days" };
    TextValue::Known(Text::new(format!("{days} {unit} Banked")).expect("a formatted day count"))
}

pub fn choose_country() -> crate::Blocked {
    use widget_data::body::{Action, Ask, Blocked};
    Blocked::Choose(Ask::control(Action::ChooseCountry))
}

pub fn shared_tag() -> crate::Blocked {
    use widget_data::body::{Action, Ask, Blocked};
    Blocked::Choose(Ask::control(Action::ChooseCountry))
}

pub(crate) const LEVEL_GONE: &str = "Level Not Found";

pub fn leave(label: &str) -> widget_data::body::Action {
    widget_data::body::Action::Back(std::sync::Arc::from(if label.is_empty() { "Back".to_owned() } else { format!("Leave {label}") }))
}

pub fn drill_gone(label: &str) -> crate::Blocked {
    use widget_data::body::{Ask, Blocked};
    Blocked::Gone(Ask::titled(LEVEL_GONE).offering(leave(label)))
}

pub fn chosen_slot(options: &Options, beside: &Beside<'_>) -> Result<(u64, widget_data::TextValue), crate::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(choose_country)?;
    let countries = match beside.of(&dataset::countries::COUNTRIES) {
        Some(crate::Side::Read(state)) => state,
        Some(crate::Side::Without(why)) => return Err(crate::not_recorded(why)),
        None => return Err(crate::not_recorded("This view reads no country names (world.countries) at this hour".to_owned())),
    };
    if let Some(why) = &countries.missing {
        return Err(crate::not_recorded(why));
    }
    let labels = Labels::of(beside);
    match labels.slots(tag).as_slice() {
        [slot] => Ok((*slot, labels.who(*slot).0)),
        [] => Err(country_absent()),
        _ => Err(shared_tag()),
    }
}

pub fn country_absent() -> crate::Blocked {
    use widget_data::body::{Action, Ask, Blocked};
    Blocked::NotHere(Ask::titled(COUNTRY_ABSENT).offering(Action::ChooseCountry))
}

pub fn scope<'o>(options: &'o Options, choose: &'static str) -> Result<CountryScope<'o>, crate::Blocked> {
    use widget_data::body::{Action, Ask, Blocked};
    let chosen = options.countries(COUNTRIES.name);
    match options.choice(SCOPE.name) {
        EVERY => Ok(CountryScope::Every),
        CHOSEN if chosen.is_empty() => Err(Blocked::Choose(Ask::control(Action::Choose(choose)))),
        CHOSEN => Ok(CountryScope::Among(chosen)),
        _ => options.country(COUNTRY.name).map(CountryScope::One).ok_or_else(|| Blocked::Choose(Ask::control(Action::Choose(choose)))),
    }
}

pub struct Contenders {
    pub rows: Vec<usize>,
    pub missing: Vec<Arc<str>>,
}

fn holds_nothing(table: &Table, row: usize, figures: &[usize]) -> bool {
    !figures.is_empty() && figures.iter().all(|&column| table.cell(row, column).value().is_some_and(Value::is_zero))
}

pub fn contenders(options: &Options, table: &Table, figures: &[usize]) -> Contenders {
    let only = options.countries(COUNTRIES.name);
    let mut requested: Vec<Arc<str>> = only.to_vec();
    requested.extend(options.country(FOLLOW.name).map(Arc::from).filter(|tag| !only.contains(tag)));
    let (mut rows, mut missing) = (Vec::new(), Vec::new());
    for tag in requested {
        let held: Vec<usize> = dataset::rows::holders(table, &tag).filter_map(|key| table.position(key)).collect();
        match held.as_slice() {
            [one] => rows.push(*one),
            _ => missing.push(tag),
        }
    }
    if only.is_empty() {
        let asked = std::mem::take(&mut rows);
        rows = (0..table.len()).filter(|at| asked.contains(at) || !holds_nothing(table, *at, figures)).collect();
    } else {
        rows.sort_unstable();
        rows.dedup();
    }
    Contenders { rows, missing }
}

pub fn mixed(bind: Bind, options: &Options) -> Bind {
    let counts = options.choice(crate::chart::SHOW_AS) == crate::chart::COUNT;
    let segment_labels = options.toggle(crate::chart::BAR_LABELS.name);
    Bind { counts, segment_labels, ..countries(bind, options) }
}

pub fn followed_who(options: &Options, beside: &Beside<'_>) -> Option<Who> {
    let tag = options.country(FOLLOW.name)?;
    let labels = Labels::of(beside);
    let [slot] = labels.slots(tag)[..] else { return None };
    let (name, paint, art) = labels.who(slot);
    if !matches!(name, widget_data::TextValue::Known(_)) {
        return None;
    }
    let who = match paint {
        Some(paint) => Who::new(name, paint),
        None => Who::unpainted(name),
    };
    Some(match art {
        Some(art) => who.art(art),
        None => who,
    })
}

pub fn unheld_who(beside: &Beside<'_>, tag: &str, why: &widget_data::Reason) -> widget_models::table::Who {
    let labels = Labels::of(beside);
    let named = match labels.slots(tag)[..] {
        [slot] => Some(labels.who(slot)),
        _ => None,
    };
    let Some((name, paint, art)) = named.filter(|(name, ..)| name.text().is_some()) else {
        return widget_models::table::Who::new(widget_data::TextValue::NotRecorded(why.clone()));
    };
    let who = widget_models::table::Who::new(name);
    let who = match paint {
        Some(paint) => who.paint(paint),
        None => who,
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

pub fn followed(bind: Bind, options: &Options, beside: &Beside<'_>) -> Bind {
    if bind.followed.is_none() {
        return bind;
    }
    Bind { followed_who: followed_who(options, beside), ..bind }
}

pub fn countries(mut bind: Bind, options: &Options) -> Bind {
    let chosen = options.countries(COUNTRIES.name);
    if chosen.is_empty() {
        bind.top = options.count(TOP.name);
    } else {
        bind.only = Some(chosen.iter().map(|tag| RowKey::new(tag.clone())).collect());
    }
    bind.followed = options.country(FOLLOW.name).map(RowKey::from);
    bind.country_colours = options.country_colours().cloned();
    bind.emphasis = options.emphasis();
    bind.cues = options.cues();
    bind.legend = crate::chart::legend_at(options);
    bind.hidden = crate::chart::hidden(options);
    bind
}
