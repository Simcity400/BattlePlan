use std::sync::Arc;

use widget_models::bars::{Bind, Who};
use widget_data::model::{RowKey, Table};

use crate::labels::Labels;
use crate::{Beside, CountryScope, OptionKind, OptionSpec, Options, When};

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) } };
pub const TOP_CHOICES: &[u32] = &[5, 10, 15, 20];
pub const SHOWN: OptionSpec = OptionSpec { kind: OptionKind::Count { min: 1, max: 1_500, default: Some(9) }, ..TOP };
pub const SHOWN_CHOICES: &[u32] = &[5, 9, 15];

pub fn top_choices(spec: &OptionSpec) -> &'static [u32] {
    if *spec == SHOWN { SHOWN_CHOICES } else { TOP_CHOICES }
}
pub const FOLLOW: OptionSpec = OptionSpec { name: "follow", label: "Always Show", kind: OptionKind::Country };
pub const HIGHLIGHT: OptionSpec = OptionSpec { name: "highlight", label: "Highlight Selected Country", kind: OptionKind::Toggle { default: true } };
pub const RANK_CHANGES: OptionSpec = OptionSpec { name: "rankChanges", label: "Rank Changes", kind: OptionKind::Toggle { default: true } };
pub const COUNTRIES: OptionSpec = OptionSpec { name: "countries", label: "Countries", kind: OptionKind::Countries };
pub const COUNTRY: OptionSpec = OptionSpec { name: "country", label: "Country", kind: OptionKind::Country };

pub const SELECTED: &str = "selected";
pub const EVERY: &str = "every";
pub const CHOSEN: &str = "chosen";
pub const SCOPE: OptionSpec = OptionSpec {
    name: "scope",
    label: "Countries",
    kind: OptionKind::Choice { choices: &[(SELECTED, "Selected Country"), (EVERY, "Every Country"), (CHOSEN, "Chosen Countries")], default: SELECTED },
};
pub const SCOPED_COUNTRY: OptionSpec = OptionSpec { kind: COUNTRY.kind.shown_when(When::equal(SCOPE.name, SELECTED)), ..COUNTRY };
pub const SCOPED_COUNTRIES: OptionSpec = OptionSpec { label: "Chosen Countries", kind: COUNTRIES.kind.shown_when(When::equal(SCOPE.name, CHOSEN)), ..COUNTRIES };

pub fn scope<'o>(options: &'o Options, choose: &str) -> Result<CountryScope<'o>, String> {
    let chosen = options.countries(COUNTRIES.name);
    match options.choice(SCOPE.name) {
        EVERY => Ok(CountryScope::Every),
        CHOSEN if chosen.is_empty() => Err(format!("Choose countries, or {}", choose.to_lowercase())),
        CHOSEN => Ok(CountryScope::Among(chosen)),
        _ => options.country(COUNTRY.name).map(CountryScope::One).ok_or_else(|| format!("Choose a country, or {}", choose.to_lowercase())),
    }
}

pub struct Contenders {
    pub rows: Vec<usize>,
    pub missing: Vec<Arc<str>>,
}

pub fn contenders(options: &Options, table: &Table) -> Contenders {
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
        rows = (0..table.len()).collect();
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
    bind.emphasis = options.emphasis();
    bind.cues = options.cues();
    bind.legend = crate::chart::legend_at(options);
    bind.hidden = crate::chart::hidden(options);
    bind
}
