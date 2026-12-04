use dataset::State;
use dataset::rows::reason;
use game_model::air_statistics::PAIRS;
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_bars::{BarsBuilder, BarsModel, Readout, Who};
use widget_core::model::{Cell, Paint, Valid};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::choices::{PICKED_REGIONS, STRATEGIC_REGIONS, picked};
use crate::superiority_region::region_label;
use crate::statistics::{CHANNEL_COLS, COL_NAME, COL_REGION, COL_VIEWER, STAT_MISSING, STATISTICS};
use crate::theatres::{THEATRE_REGIONS, THEATRES, THEATRES_OPTION, regions_of_chosen};

pub const CHANNEL_CHOICES: &[(&str, &str)] = &[
    ("0", "Buildings bombed"),
    ("1", "Troops bombed"),
    ("2", "Ships bombed"),
    ("3", "Fighters lost"),
    ("4", "Bombers lost"),
    ("5", "Close air support lost"),
    ("6", "Transports lost"),
    ("7", "Trains lost"),
    ("8", "Trucks lost"),
    ("9", "Railway guns lost"),
    ("10", "Bombers disrupted"),
    ("11", "Missiles lost"),
];

pub const CHANNEL: OptionSpec = OptionSpec {
    name: "channel",
    label: "Statistic",
    kind: OptionKind::Choice { choices: CHANNEL_CHOICES, default: "3" },
};

pub const TOP_REGIONS: OptionSpec = OptionSpec {
    name: "top",
    label: "Number of regions",
    kind: OptionKind::Count { min: 1, max: 1_500, default: Some(10) },
};

pub const RATIO: OptionSpec = OptionSpec {
    name: "ratio",
    label: "Ratio column",
    kind: OptionKind::Toggle { default: true },
};

pub const READS: &[Read] = &[Read { dataset: &STATISTICS, params: &[] }, LABELS, Read { dataset: &STRATEGIC_REGIONS, params: &[] }, Read { dataset: &THEATRES, params: &[] }, Read { dataset: &THEATRE_REGIONS, params: &[] }];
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

fn resolve_viewer(options: &Options, beside: &Beside<'_>) -> Result<Viewer, String> {
    let Some(tag) = options.country(COUNTRY.name) else {
        return Err(CHOOSE_PROMPT.to_owned());
    };
    match beside.of(&dataset::countries::COUNTRIES) {
        None => return Err(NO_COUNTRIES_READ.to_owned()),
        Some(Side::Without(why)) => return Err(why.to_string()),
        Some(Side::Read(countries)) => {
            if let Some(why) = &countries.missing {
                return Err(why.to_string());
            }
        }
    }
    let labels = Labels::of(beside);
    let slot = match labels.slots(tag).as_slice() {
        [] => return Err(format!("world.countries holds no country for {tag} at this hour.")),
        [one] => u32::try_from(*one).map_err(|_| format!("world.countries slot {one} does not fit a country slot"))?,
        [first, second, ..] => return Err(format!("More than one country holds {tag} at this hour (slots {first} and {second}).")),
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

fn ratio_readout(ours: &Value, enemy: &Value) -> Option<Readout> {
    let l = ours.measured()?;
    let r = enemy.measured()?;
    let scale = l.scale().max(r.scale());
    let mine = l.units().checked_mul(10_i128.pow(u32::from(scale - l.scale())))?;
    let theirs = r.units().checked_mul(10_i128.pow(u32::from(scale - r.scale())))?;
    if mine <= 0 || theirs < 0 {
        return None;
    }
    let hundredths = theirs.checked_mul(100)?.checked_add(mine / 2)? / mine;
    let text = Text::new(format!("{}.{:02}", hundredths / 100, hundredths % 100)).ok()?;
    Some(Readout::of(TextValue::Known(text)))
}

struct Entry {
    region: u32,
    name: TextValue,
    activity: Option<Fixed>,
    ours: Value,
    enemy: Value,
}

pub fn project(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let viewer = resolve_viewer(options, beside)?;
    let pair: usize = options
        .choice(CHANNEL.name)
        .parse::<usize>()
        .ok()
        .filter(|&p| p < PAIRS)
        .ok_or_else(|| format!("Unknown air statistics channel {:?}", options.choice(CHANNEL.name)))?;
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("air.statistics is missing column {name}"));
    let viewer_col = col(COL_VIEWER)?;
    let region_col = col(COL_REGION)?;
    let name_col = col(COL_NAME)?;
    let ours_col = col(CHANNEL_COLS[pair])?;
    let enemy_col = col(CHANNEL_COLS[pair + PAIRS])?;

    let mut entries = Vec::new();
    for row in 0..state.table.len() {
        if u32_cell(state.table.cell(row, viewer_col)) != Some(viewer.slot) {
            continue;
        }
        let Some(region) = u32_cell(state.table.cell(row, region_col)) else { continue };
        let name = match state.table.cell(row, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("The air.statistics table holds no region name for this row")),
        };
        let ours = non_negative(state.table.cell(row, ours_col));
        let enemy = non_negative(state.table.cell(row, enemy_col));
        let activity = activity_of(&ours, &enemy);
        entries.push(Entry { region, name, activity, ours, enemy });
    }
    let chosen = picked(options);
    if let Some(within) = regions_of_chosen(options, beside)? {
        entries.retain(|entry| within.contains(&entry.region));
    }
    if !chosen.is_empty() {
        entries.retain(|entry| chosen.contains(&entry.region));
        for &region in &chosen {
            if !entries.iter().any(|entry| entry.region == region) {
                let missing = Value::NotRecorded(reason(NO_ROW));
                entries.push(Entry { region, name: region_label(beside, region), activity: None, ours: missing.clone(), enemy: missing });
            }
        }
    }
    entries.sort_by(|a, b| a.activity.is_none().cmp(&b.activity.is_none()).then_with(|| b.activity.cmp(&a.activity)).then_with(|| a.region.cmp(&b.region)));
    if let (true, Some(top)) = (chosen.is_empty(), options.count(TOP_REGIONS.name)) {
        entries.truncate(top as usize);
    }

    let left_header = state.table.columns()[ours_col].label.as_ref();
    let right_header = state.table.columns()[enemy_col].label.as_ref();
    let format = Format::Number(NumberFormat::new(2));
    let mut b = BarsBuilder::butterfly(hour, left_header, right_header, format);
    let show_ratio = options.toggle(RATIO.name);
    if show_ratio {
        b.readout_header("Ratio");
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
        let readout = show_ratio.then(|| ratio_readout(&entry.ours, &entry.enemy)).flatten();
        let row = b.sides_row(&entry.region.to_string(), who, entry.ours, entry.enemy);
        if let Some(readout) = readout {
            row.readout(readout);
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "air-statistics",
    view: "default",
    title: "Air statistics",
    group: "Air",
    label: "Butterfly",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::Stamped(views::Stamped::Bars(project)),
};
