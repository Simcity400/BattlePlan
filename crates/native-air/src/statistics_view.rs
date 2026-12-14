use dataset::State;
use dataset::rows::reason;
use game_model::air_statistics::PAIRS;
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, RatioTone, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

use crate::choices::{PICKED_REGIONS, STRATEGIC_REGIONS, picked};
use crate::superiority_region::region_label;
use crate::statistics::{CHANNEL_COLS, COL_NAME, COL_REGION, COL_VIEWER, STAT_MISSING, STATISTICS};
use crate::statistic_channels::{CHANNEL, CHANNELS};
use crate::theatres::{THEATRE_REGIONS, THEATRES, THEATRES_OPTION, regions_of_chosen};

pub const TOP_REGIONS: OptionSpec = OptionSpec {
    name: "top",
    label: "Number Of Regions",
    kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) },
};

pub const RATIO: OptionSpec = views::chart::RATIO;

pub const NO_AIR_ACTIVITY: &str = "No Air Activity";
pub const REGION_HEAD: &str = "Region";
pub const READS: &[Read] = &[
    Read { dataset: &STATISTICS, params: &[] },
    LABELS,
    Read { dataset: &STRATEGIC_REGIONS, params: &[] },
    Read { dataset: &THEATRES, params: &[] },
    Read { dataset: &THEATRE_REGIONS, params: &[] },
    Read { dataset: &CHANNELS, params: &[] },
];
pub const OPTIONS: &[OptionSpec] = &[COUNTRY, CHANNEL, PICKED_REGIONS, THEATRES_OPTION, TOP_REGIONS, RATIO];
const NO_ROW: &str = "air.statistics holds no reading for this country in this region at this hour";
pub const CHOOSE_PROMPT: &str = "Choose a country to see its air statistics";
pub const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so the chosen country cannot be resolved.";
const UNRANKED_WHY: &str = "A region's air statistics are not recorded at this hour.";
const NEGATIVE_STATISTIC: &str = "The recorded air statistics value is negative, so butterfly bars cannot draw it.";

struct Viewer {
    slot: u32,
    paint: Option<Paint>,
}

fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<Viewer, views::Blocked> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(views::common::choose_country());
    };
    match beside.of(&dataset::countries::COUNTRIES) {
        None => return Err(views::not_recorded(NO_COUNTRIES_READ)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(countries)) => {
            if let Some(why) = &countries.missing {
                return Err(views::not_recorded(why));
            }
        }
    }
    let labels = Labels::of(beside);
    let slot = match labels.slots(tag).as_slice() {
        [] => return Err(views::common::country_absent()),
        [one] => u32::try_from(*one).map_err(|_| format!("world.countries slot {one} does not fit a country slot")).map_err(views::not_recorded)?,
        [_, _, ..] => return Err(views::common::shared_tag()),
    };
    let (_, paint, _) = labels.who(u64::from(slot));
    let paint = match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    };
    Ok(Viewer { slot, paint })
}

fn u32_cell(cell: &Cell) -> Option<u32> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u32::try_from(f.trunc()).ok()).flatten())
}

fn non_negative(cell: &Cell) -> Value {
    match cell.value() {
        Some(value) if value.measured().is_some_and(Fixed::is_negative) => Value::NotRecorded(reason(NEGATIVE_STATISTIC)),
        Some(value) => value.clone(),
        None => Value::NotRecorded(reason(STAT_MISSING)),
    }
}

fn activity_of(left: &Value, right: &Value) -> Option<Fixed> {
    let l = left.measured()?;
    let r = right.measured()?;
    l.checked_add(r).ok()
}

struct Entry {
    region: u32,
    name: TextValue,
    activity: Option<Fixed>,
    ours: Value,
    enemy: Value,
    quiet: bool,
}

fn quiet(state: &State, row: usize, channels: &[usize]) -> bool {
    channels.iter().all(|&col| matches!(state.table.cell(row, col).value(), Some(value) if value.measured().is_some_and(Fixed::is_zero) && !matches!(value, Value::Partial { .. })))
}

pub fn project(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let viewer = resolve_viewer(options, beside)?;
    let picked_channel = views::choices::one(options, beside, &CHANNEL)?;
    let pair: usize = picked_channel.key.parse::<usize>().ok().filter(|&p| p < PAIRS).ok_or_else(|| format!("Unknown air statistics channel {:?}", picked_channel.key)).map_err(views::not_recorded)?;
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("air.statistics is missing column {name}"));
    let viewer_col = col(COL_VIEWER).map_err(views::not_recorded)?;
    let region_col = col(COL_REGION).map_err(views::not_recorded)?;
    let name_col = col(COL_NAME).map_err(views::not_recorded)?;
    let ours_col = col(CHANNEL_COLS[pair]).map_err(views::not_recorded)?;
    let enemy_col = col(CHANNEL_COLS[pair + PAIRS]).map_err(views::not_recorded)?;
    let every_channel: Vec<usize> = CHANNEL_COLS.iter().filter_map(|key| state.table.column(key)).collect();

    let mut entries = Vec::new();
    for row in 0..state.table.len() {
        if u32_cell(state.table.cell(row, viewer_col)) != Some(viewer.slot) {
            continue;
        }
        let Some(region) = u32_cell(state.table.cell(row, region_col)) else { continue };
        let name = match state.table.cell(row, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("This recording does not hold this region's name")),
        };
        let ours = non_negative(state.table.cell(row, ours_col));
        let enemy = non_negative(state.table.cell(row, enemy_col));
        let activity = activity_of(&ours, &enemy);
        entries.push(Entry { region, name, activity, ours, enemy, quiet: quiet(state, row, &every_channel) });
    }
    let chosen = picked(options);
    if let Some(within) = regions_of_chosen(options, beside).map_err(views::not_recorded)? {
        entries.retain(|entry| within.contains(&entry.region));
    }
    if !chosen.is_empty() {
        entries.retain(|entry| chosen.contains(&entry.region));
        for &region in &chosen {
            if !entries.iter().any(|entry| entry.region == region) {
                let missing = Value::NotRecorded(reason(NO_ROW));
                entries.push(Entry { region, name: region_label(beside, region), activity: None, ours: missing.clone(), enemy: missing, quiet: false });
            }
        }
    }
    entries.sort_by(|a, b| a.activity.is_none().cmp(&b.activity.is_none()).then_with(|| b.activity.cmp(&a.activity)).then_with(|| a.region.cmp(&b.region)));
    if let (true, Some(top)) = (chosen.is_empty(), options.count(TOP_REGIONS.name)) {
        entries.truncate(top as usize);
    }
    if chosen.is_empty() && entries.iter().all(|entry| entry.quiet) {
        entries.clear();
    }

    let left_header = state.table.columns()[ours_col].label.as_ref();
    let right_header = state.table.columns()[enemy_col].label.as_ref();
    let format = Format::Number(NumberFormat::new(2));
    let mut b = BarsBuilder::butterfly(hour, left_header, right_header, format);
    b.name_header(REGION_HEAD);
    let viewer_name = views::series::Labels::of(beside).who(u64::from(viewer.slot)).0.text().map(|name| name.as_str().to_owned());
    match viewer_name.filter(|_| chosen.is_empty() && population.refused.is_none()) {
        Some(name) => b.empty_because(NO_AIR_ACTIVITY, &name),
        None => b.empty(NO_AIR_ACTIVITY),
    };
    if options.toggle(RATIO.name) {
        b.ratio(RatioTone::Neutral, views::chart::RATIO_DECIMALS);
    }
    if let Some(why) = &population.refused {
        b.unranked(why.as_str());
    } else if entries.iter().any(|entry| entry.activity.is_none()) {
        b.unranked(UNRANKED_WHY);
    }
    for entry in entries {
        let who = match viewer.paint {
            Some(paint) => Who::new(entry.name, paint),
            None => Who::unpainted(entry.name),
        };
        b.sides_row(&entry.region.to_string(), who, entry.ours, entry.enemy);
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "air-statistics",
    view: "default",
    title: "Air Statistics",
    group: "Air",
    label: "Butterfly",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(project)),
};
