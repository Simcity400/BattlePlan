use widget_bars::Bind;
use widget_core::model::RowKey;

use crate::{OptionKind, OptionSpec, Options};

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries shown", kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) } };
pub const FOLLOW: OptionSpec = OptionSpec { name: "follow", label: "Always show", kind: OptionKind::Country };
pub const COUNTRIES: OptionSpec = OptionSpec { name: "countries", label: "Countries", kind: OptionKind::Countries };
pub const COUNTRY: OptionSpec = OptionSpec { name: "country", label: "Country", kind: OptionKind::Country };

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
