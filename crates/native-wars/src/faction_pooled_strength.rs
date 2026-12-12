use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Followed, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{BarsBuilder, BarsModel, Readout, Who};
use widget_data::format::{FormatOptions, format_value};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Direction, Fixed, Format, NumberFormat, Reason, Text, TextValue, Value};

use crate::faction_goals_table::{FACTION_CHOICES, FACTION_OPTION};
use crate::faction_pools::{
    AMOUNT, FACTION_POOLS, MANPOWER, MANPOWER_POOL, MANPOWER_STATUS_KEY, POOL, RESOURCE_POOL, RESOURCES_STATUS_KEY, UNLOCKS_STATUS_KEY, total_key,
};
use crate::factions::{FACTION, FACTIONS};

pub const NO_COUNTRY: &str = "Choose a country to see its faction's pools";
const NO_NAME: &str = "The recording holds no name for this entry.";
pub const NO_MANPOWER: &str = "No Manpower Contributions";
pub const NO_RESOURCES: &str = "This faction pools no resources yet";
pub const NO_POOL: &str = "The faction's manpower pool was not recorded at this hour, nor whether it was unlocked";
const READS: &[Read] = &[Read { dataset: &FACTION_POOLS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FACTION_OPTION];

pub struct ChosenFaction {
    pub key: String,
    pub name: TextValue,
}

pub fn pick_faction(options: &Options, beside: &Beside<'_>) -> Result<Followed<ChosenFaction>, views::Blocked> {
    Ok(match views::choices::one_followed(options, beside, &FACTION_OPTION)? {
        Followed::Row(picked) => Followed::Row(ChosenFaction { name: picked.label(&FACTION_CHOICES), key: picked.key }),
        Followed::Absent(why) => Followed::Absent(why),
    })
}

pub(crate) fn no_pool(hour: i32, label: &str, said: &str, why: Option<&str>) -> Result<Valid<BarsModel>, views::Blocked> {
    let mut b = BarsBuilder::race(hour, label, Format::Integer);
    match why {
        Some(why) => b.empty_because(said, why),
        None => b.empty(said),
    };
    b.build().map_err(views::not_built)
}

pub(crate) fn status_refusal(state: &State, status_key: &str, col: Option<usize>) -> Option<String> {
    let pos = state.table.position(&RowKey::from(status_key))?;
    match col.map(|c| state.table.cell(pos, c)) {
        Some(Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why))) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

fn known_text(s: &str) -> TextValue {
    Text::new(s).map_or_else(|_| TextValue::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")), TextValue::Known)
}

fn known(state: &State, row: usize, column: Option<usize>) -> Option<&str> {
    match column.map(|c| state.table.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(text))) => Some(text.as_str()),
        _ => None,
    }
}

fn who(state: &State, row: usize) -> Who {
    let t = &state.table;
    let cell = |key: &str| t.column(key).map(|c| t.cell(row, c));
    let name = match cell(dataset::NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
    };
    let who = match cell(dataset::PAINT.key) {
        Some(Cell::Paint(paint)) => Who::new(name, *paint),
        _ => Who::new(name, Paint::Series(0)),
    };
    match cell(dataset::ART.key) {
        Some(Cell::Art(art)) => who.art(art.clone()),
        _ => who,
    }
}

fn value(state: &State, row: usize, column: Option<usize>) -> Value {
    match column.map(|c| state.table.cell(row, c)) {
        Some(Cell::Value(value)) => value.clone(),
        _ => Value::NotRecorded(Reason::new(NO_NAME).expect("fixed reason")),
    }
}

fn share_note(part: &Value, whole: Option<Fixed>) -> Option<Readout> {
    let whole = whole.filter(|w| !w.is_zero() && !w.is_negative())?;
    let part_num = part.measured()?;
    let pct = (part_num.approx_f64() / whole.approx_f64()) * 100.0;
    let primary = format_value(part, &Format::Integer, &FormatOptions::default()).ok()?.drawn;
    Some(Readout { primary: known_text(&primary), note: Some(known_text(&format!("{pct:.1}%"))), shortfall: None })
}

pub(crate) fn exact_resource_readout(val: &Value) -> Option<Readout> {
    let fixed = val.measured()?;
    let exact = format_value(val, &Format::Number(NumberFormat::new(5)), &FormatOptions::default()).ok()?.drawn;
    let short = format_value(val, &Format::Number(NumberFormat::new(2)), &FormatOptions::default()).ok()?.drawn;
    if exact == short || fixed.fract_is_zero_beyond(2) {
        return None;
    }
    Some(Readout { primary: known_text(&short), note: Some(known_text(&exact)), shortfall: None })
}

trait FixedPrecision {
    fn fract_is_zero_beyond(self, decimals: u8) -> bool;
}

impl FixedPrecision for Fixed {
    fn fract_is_zero_beyond(self, decimals: u8) -> bool {
        if self.scale() <= decimals {
            return true;
        }
        let step = 10i128.pow(u32::from(self.scale() - decimals));
        self.units() % step == 0
    }
}

struct PoolSpec {
    wanted: &'static str,
    status_key: &'static str,
    figure: &'static str,
    label: &'static str,
    format: Format,
    empty: &'static str,
}

fn pool(state: &State, faction: &ChosenFaction, spec: &PoolSpec, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(spec.figure));
    if let Some(why) = status_refusal(state, spec.status_key, at) {
        return Err(views::not_recorded(why));
    }
    let total = total_key(&faction.key);
    let mut b = BarsBuilder::race(hour, spec.label, spec.format.clone());
    let mut rows: Vec<(&str, Who, Value)> = Vec::new();
    let mut header = None;
    for row in 0..t.len() {
        if known(state, row, owner) != Some(faction.key.as_str()) || known(state, row, kind) != Some(spec.wanted) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        if key == total {
            header = Some(value(state, row, at));
            continue;
        }
        rows.push((key, who(state, row), value(state, row, at)));
    }
    match (spec.wanted, &header) {
        (MANPOWER_POOL, Some(Value::NotApplicable(why) | Value::NotRecorded(why))) => return Err(views::not_recorded(why.as_str().to_owned())),
        (MANPOWER_POOL, None) => {
            if let Some(why) = status_refusal(state, UNLOCKS_STATUS_KEY, at) {
                return Err(views::not_recorded(why));
            }
            return Err(views::not_recorded(NO_POOL));
        }
        _ => {}
    }
    if rows.is_empty() {
        let why = (spec.wanted == MANPOWER_POOL).then(|| faction.name.text().map(|name| format!("No member shares manpower with {}", name.as_str()))).flatten();
        return no_pool(hour, spec.label, spec.empty, why.as_deref());
    }
    let whole = header.as_ref().and_then(Value::measured);
    let summary = match spec.wanted {
        MANPOWER_POOL => header
            .as_ref()
            .and_then(|v| format_value(v, &Format::Integer, &FormatOptions::default()).ok())
            .map(|f| format!("{} manpower", f.drawn)),
        RESOURCE_POOL => Some(format!("{} {}", rows.len(), if rows.len() == 1 { "resource" } else { "resources" })),
        _ => None,
    };
    for (key, row_who, row_val) in rows {
        let mut r = b.row(key, row_who, row_val.clone());
        match spec.wanted {
            MANPOWER_POOL => {
                if let Some(ro) = share_note(&row_val, whole) {
                    r = r.readout(ro);
                }
            }
            RESOURCE_POOL => {
                if let Some(ro) = exact_resource_readout(&row_val) {
                    r = r.readout(ro);
                }
            }
            _ => {}
        }
        let _ = r;
    }
    b.caption(faction.name.clone(), summary.as_deref());
    b.sorted(Direction::Descending);
    b.build().map_err(views::not_built)
}

fn manpower(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(why) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION, &crate::faction_goals_table::named_absence(&why, options, beside))),
    };
    let spec = PoolSpec { wanted: MANPOWER_POOL, status_key: MANPOWER_STATUS_KEY, figure: MANPOWER.key, label: MANPOWER.label, format: Format::Integer, empty: NO_MANPOWER };
    pool(state, &faction, &spec, hour)
}

fn resources(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(why) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION, &crate::faction_goals_table::named_absence(&why, options, beside))),
    };
    let spec = PoolSpec {
        wanted: RESOURCE_POOL,
        status_key: RESOURCES_STATUS_KEY,
        figure: AMOUNT.key,
        label: AMOUNT.label,
        format: Format::Number(NumberFormat::new(2)),
        empty: NO_RESOURCES,
    };
    pool(state, &faction, &spec, hour)
}

pub static MANPOWER_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "manpower",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Manpower",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(manpower)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

pub static RESOURCES_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "resources",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Resources",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(resources)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};
