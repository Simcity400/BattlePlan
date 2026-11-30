use std::sync::Arc;

use widget_bars::Bind;
use widget_core::model::{RowKey, Table};

use crate::{OptionKind, OptionSpec, Options};

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries shown", kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) } };
pub const FOLLOW: OptionSpec = OptionSpec { name: "follow", label: "Always show", kind: OptionKind::Country };
pub const COUNTRIES: OptionSpec = OptionSpec { name: "countries", label: "Countries", kind: OptionKind::Countries };
pub const COUNTRY: OptionSpec = OptionSpec { name: "country", label: "Country", kind: OptionKind::Country };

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

pub fn countries(mut bind: Bind, options: &Options) -> Bind {
    let chosen = options.countries(COUNTRIES.name);
    if chosen.is_empty() {
        bind.top = options.count(TOP.name);
    } else {
        bind.only = Some(chosen.iter().map(|tag| RowKey::new(tag.clone())).collect());
    }
    bind.followed = options.country(FOLLOW.name).map(RowKey::from);
    bind
}
