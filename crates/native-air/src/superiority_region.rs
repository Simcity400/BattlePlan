use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::State;
use dataset::rows::{label, reason};
use game_model::air_superiority::{SuperiorityState, sides_lead_and_total, superiority_state, view_lead_and_total};
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::bars::{BarsBuilder, BarsModel, PartSpec, Readout, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::choices::{PICKED_REGIONS, STRATEGIC_REGIONS, picked};
use crate::region_wings::REGION_WINGS;
use crate::superiority::{COL_ENEMY, COL_FRIENDLY, COL_NAME, COL_REGION, COL_VIEWER, SCORE_MISSING, SUPERIORITY};
use crate::superiority_sides::{self, COL_EXCLUDED, COL_FACTION, COL_SCORE, COL_SIDE, COL_SIDE_NAME, COL_SIDE_PAINT, SIDE_SCORE_UNKNOWN, SIDES_OPTION, SUPERIORITY_SIDES};
use crate::theatres::{THEATRE_REGIONS, THEATRES, THEATRES_OPTION, regions_of_chosen};

pub const MODE: OptionSpec = OptionSpec {
    name: "mode",
    label: "Comparison",
    kind: OptionKind::Choice { choices: &[("sides", "Per Side"), ("viewpoint", "Country Viewpoint")], default: "sides" },
};

pub const ORDER: OptionSpec = OptionSpec {
    name: "order",
    label: "Sort Regions By",
    kind: OptionKind::Choice { choices: &[("contested", "Most Contested First"), ("active", "Most Active"), ("name", "Name")], default: "contested" },
};

pub const READS: &[Read] = &[
    Read { dataset: &SUPERIORITY, params: &[] },
    LABELS,
    Read { dataset: &SUPERIORITY_SIDES, params: &[] },
    Read { dataset: &STRATEGIC_REGIONS, params: &[] },
    Read { dataset: &REGION_WINGS, params: &[] },
    Read { dataset: &THEATRES, params: &[] },
    Read { dataset: &THEATRE_REGIONS, params: &[] },
];
const VIEWPOINT_COUNTRY: OptionSpec = OptionSpec { kind: COUNTRY.kind.shown_when(views::When::equal(MODE.name, "viewpoint")), ..COUNTRY };
pub const OPTIONS: &[OptionSpec] = &[MODE, SIDES_OPTION, THEATRES_OPTION, PICKED_REGIONS, ORDER, VIEWPOINT_COUNTRY];

pub(crate) fn strategic_name(beside: &Beside<'_>, region: u32) -> Option<TextValue> {
    match beside.of(&STRATEGIC_REGIONS) {
        Some(Side::Read(state)) => state.table.position(&widget_data::model::RowKey::from(region.to_string().as_str())).and_then(|row| match state.table.cell(row, 0) {
            Cell::Text(text) => Some(text.clone()),
            _ => None,
        }),
        _ => None,
    }
}

pub(crate) fn region_label(beside: &Beside<'_>, region: u32) -> TextValue {
    strategic_name(beside, region).unwrap_or_else(|| match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason("The recording's strategic regions do not name this region at this hour"), bound: widget_data::Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason("The recording's strategic regions do not name this region at this hour")),
    })
}

pub(crate) fn pin_first<T>(entries: &mut Vec<T>, picked: &[u32], region_of: impl Fn(&T) -> u32, quiet: impl Fn(u32) -> T) {
    if picked.is_empty() {
        return;
    }
    let mut pinned: Vec<T> = Vec::with_capacity(picked.len());
    for &region in picked {
        match entries.iter().position(|entry| region_of(entry) == region) {
            Some(at) => pinned.push(entries.remove(at)),
            None => pinned.push(quiet(region)),
        }
    }
    pinned.append(entries);
    *entries = pinned;
}

const NO_AIR_REGIONS: &str = "No Active Air Regions";
const NO_WINGS_READ: &str = "This view reads no air wings by region (air.region-wings).";

pub(crate) fn wings_text(beside: &Beside<'_>, region: u32) -> TextValue {
    let state = match beside.of(&REGION_WINGS) {
        None => return TextValue::NotRecorded(reason(NO_WINGS_READ)),
        Some(Side::Without(why)) => return TextValue::NotRecorded(reason(why)),
        Some(Side::Read(state)) => state,
    };
    if let Some(why) = &state.missing {
        return TextValue::NotRecorded(reason(why));
    }
    let count = match state.table.position(&widget_data::model::RowKey::from(region.to_string().as_str())) {
        None => Value::Zero,
        Some(row) => value_cell(state.table.cell(row, 0)),
    };
    match count.measured() {
        Some(wings) => {
            let printed = widget_data::fact::printed(&Value::known(wings), &Format::Integer).drawn;
            known_text(&format!("{printed} air {}", if wings == Fixed::from(1) { "wing" } else { "wings" }))
        }
        None => TextValue::NotRecorded(count.reason().cloned().unwrap_or_else(|| reason(SCORE_MISSING))),
    }
}

fn readout(state: TextValue, beside: &Beside<'_>, region: u32) -> Readout {
    Readout { note: Some(wings_text(beside, region)), ..Readout::of(state) }
}

fn no_activity() -> TextValue {
    TextValue::NotApplicable(label("No air activity"))
}

pub const OUTSIDE_THEATRES: &str = "Outside selected air theatres";
const NO_SELECTED_SIDE: &str = "No selected side has a score";
pub const NOT_ACTIVE_HERE: &str = "This side is not active in this region";

fn quiet_state(theatres: Option<&BTreeSet<u32>>, region: u32) -> TextValue {
    match theatres {
        Some(regions) if !regions.contains(&region) => TextValue::NotApplicable(reason(OUTSIDE_THEATRES)),
        _ => no_activity(),
    }
}
pub const CHOOSE_PROMPT: &str = "Choose a country to see air superiority from its viewpoint";
pub const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so the chosen country cannot be resolved.";
pub const NO_SIDES_READ: &str = "This view reads no per-side air superiority dataset (air.superiority-sides).";
const UNRANKED_WHY: &str = "A region's air superiority scores are not recorded at this hour.";
const PART_FRIENDLY: &str = "friendly";
const PART_ENEMY: &str = "enemy";
const ENEMIES: &str = "Enemies";
pub const SUPERIORITY_HEAD: &str = "Superiority";
pub const EVERY_THEATRE: &str = "Every Theatre";

fn scope(options: &Options, beside: &Beside<'_>, regions: usize) -> [widget_data::frame::Phrase; 2] {
    let counted = widget_data::format::counted(regions, "Region", "Regions");
    let within = match views::choices::any(options, beside, &THEATRES_OPTION) {
        Ok(picks) if !picks.every => {
            let name = picks.state.table.column("name");
            let names: Vec<&str> = picks.rows.iter().filter_map(|&row| name.and_then(|c| picks.state.table.cell(row, c).text()).and_then(TextValue::text).map(Text::as_str)).collect();
            match names.as_slice() {
                [one] => (*one).to_owned(),
                many => format!("{} Theatres", many.len().max(picks.keys.len())),
            }
        }
        _ => EVERY_THEATRE.to_owned(),
    };
    [widget_data::frame::Phrase::said(counted), widget_data::frame::Phrase::said(within)]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RegionOrder {
    Contested,
    Active,
    Name,
}

impl RegionOrder {
    fn of(options: &Options) -> Self {
        match options.choice(ORDER.name) {
            "active" => Self::Active,
            "name" => Self::Name,
            _ => Self::Contested,
        }
    }
}

struct Viewer {
    slot: u32,
    label: String,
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
    let (name, paint, _) = labels.who(u64::from(slot));
    let label = name.text().map_or_else(|| tag.to_owned(), |t| t.as_str().to_owned());
    let paint = match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    };
    Ok(Viewer { slot, label, paint })
}

fn u32_cell(cell: &Cell) -> Option<u32> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u32::try_from(f.trunc()).ok()).flatten())
}

fn u64_cell(cell: &Cell) -> Option<u64> {
    cell.value()?.measured().and_then(|f| (f.scale() == 0).then(|| u64::try_from(f.trunc()).ok()).flatten())
}

fn value_cell(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(SCORE_MISSING)))
}

fn raw_fixed5(value: &Value) -> Option<i64> {
    let fixed = value.measured()?;
    let scale = fixed.scale();
    let scaled = if scale <= 5 {
        fixed.units().checked_mul(10_i128.pow(u32::from(5 - scale)))?
    } else {
        fixed.units() / 10_i128.pow(u32::from(scale - 5))
    };
    i64::try_from(scaled).ok()
}

fn sort_name(name: &TextValue, region: u32) -> String {
    name.text().map_or_else(|| format!("Region {region}"), |t| t.as_str().to_owned())
}

fn known_text(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason("State label is empty")), TextValue::Known)
}

struct ViewpointEntry {
    region: u32,
    name: TextValue,
    known: bool,
    lead: f64,
    total_raw: i64,
    whole: Value,
    friendly: Value,
    enemy: Value,
    state: TextValue,
}

fn project_viewpoint(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32, theatres: Option<&BTreeSet<u32>>) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let viewer = resolve_viewer(options, beside)?;
    let order = RegionOrder::of(options);
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("air.superiority is missing column {name}"));
    let (viewer_col, region_col, name_col, friendly_col, enemy_col) = (col(COL_VIEWER).map_err(views::not_recorded)?, col(COL_REGION).map_err(views::not_recorded)?, col(COL_NAME).map_err(views::not_recorded)?, col(COL_FRIENDLY).map_err(views::not_recorded)?, col(COL_ENEMY).map_err(views::not_recorded)?);

    let mut entries = Vec::new();
    for row in 0..state.table.len() {
        if u32_cell(state.table.cell(row, viewer_col)) != Some(viewer.slot) {
            continue;
        }
        let Some(region) = u32_cell(state.table.cell(row, region_col)) else { continue };
        if theatres.is_some_and(|regions| !regions.contains(&region)) {
            continue;
        }
        let name = match state.table.cell(row, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("This recording does not hold this region's name")),
        };
        let friendly = value_cell(state.table.cell(row, friendly_col));
        let enemy = value_cell(state.table.cell(row, enemy_col));
        let total = friendly.measured().zip(enemy.measured()).and_then(|(f, e)| f.checked_add(e).ok());
        let (known, lead, total_raw, whole, friendly, enemy, state_label) = match (total, raw_fixed5(&friendly), raw_fixed5(&enemy)) {
            (Some(total_fixed), Some(f_raw), Some(e_raw)) => {
                let (lead, total_raw) = view_lead_and_total(f_raw, e_raw);
                let label = match superiority_state(f_raw, e_raw) {
                    Some(SuperiorityState::Friendly) => known_text(&viewer.label),
                    Some(SuperiorityState::Enemy) => known_text(ENEMIES),
                    Some(st) => known_text(st.label()),
                    None => TextValue::NotApplicable(label("No air activity")),
                };
                (true, lead, total_raw, Value::known(total_fixed), friendly, enemy, label)
            }
            _ => {
                let why = friendly.reason().or_else(|| enemy.reason()).cloned().unwrap_or_else(|| reason(SCORE_MISSING));
                let missing = Value::NotRecorded(why.clone());
                (false, f64::INFINITY, 0, missing.clone(), missing.clone(), missing, TextValue::NotRecorded(why))
            }
        };
        entries.push(ViewpointEntry { region, name, known, lead, total_raw, whole, friendly, enemy, state: state_label });
    }
    entries.sort_by(|a, b| match order {
        RegionOrder::Contested => (!a.known)
            .cmp(&(!b.known))
            .then_with(|| a.lead.total_cmp(&b.lead))
            .then_with(|| b.total_raw.cmp(&a.total_raw))
            .then_with(|| a.region.cmp(&b.region)),
        RegionOrder::Active => (!a.known)
            .cmp(&(!b.known))
            .then_with(|| b.total_raw.cmp(&a.total_raw))
            .then_with(|| a.region.cmp(&b.region)),
        RegionOrder::Name => {
            let an = sort_name(&a.name, a.region);
            let bn = sort_name(&b.name, b.region);
            an.to_lowercase().cmp(&bn.to_lowercase()).then_with(|| an.cmp(&bn)).then_with(|| a.region.cmp(&b.region))
        }
    });
    pin_first(&mut entries, &picked(options), |entry| entry.region, |region| ViewpointEntry {
        region,
        name: region_label(beside, region),
        known: true,
        lead: f64::INFINITY,
        total_raw: 0,
        whole: Value::Zero,
        friendly: Value::Zero,
        enemy: Value::Zero,
        state: quiet_state(theatres, region),
    });

    let friendly_paint = viewer.paint.unwrap_or(Paint::Series(0));
    let enemy_paint = if friendly_paint == Paint::Series(1) { Paint::Series(2) } else { Paint::Series(1) };
    let none = format!("No region has seen air combat involving {} at this date", viewer.label);
    let parts = [PartSpec::new(PART_FRIENDLY, viewer.label, friendly_paint), PartSpec::new(PART_ENEMY, ENEMIES, enemy_paint)];
    let mut b = BarsBuilder::shares(hour, "Air superiority score", Format::Number(NumberFormat::new(2)), &parts);
    b.unit("Air Score").empty_because(NO_AIR_REGIONS, &none);
    b.readout_header(SUPERIORITY_HEAD).noted().foot(scope(options, beside, entries.len()));
    if let Some(why) = &population.refused {
        b.unranked(why.as_str());
    } else if entries.iter().any(|entry| !entry.known) {
        b.unranked(UNRANKED_WHY);
    }
    for entry in entries {
        b.share_row(
            &entry.region.to_string(),
            Who::unpainted(entry.name),
            entry.whole,
            [(Arc::from(PART_FRIENDLY), entry.friendly), (Arc::from(PART_ENEMY), entry.enemy)],
        )
        .readout(readout(entry.state, beside, entry.region));
    }
    b.build().map_err(views::not_built)
}

fn inactive_sides<'a>(parts: &mut Vec<(Arc<str>, Value)>, sides: impl Iterator<Item = &'a str>) {
    for side in sides {
        if !parts.iter().any(|(key, _)| &**key == side) {
            parts.push((Arc::from(side), Value::NotApplicable(reason(NOT_ACTIVE_HERE))));
        }
    }
}

struct SideMeta {
    key: String,
    label: String,
    paint: Option<Paint>,
    faction: Option<u64>,
}

struct SideRegion {
    region: u32,
    name: TextValue,
    known: bool,
    lead: f64,
    total_raw: i64,
    whole: Value,
    parts: Vec<(String, Value)>,
    state: TextValue,
}

fn project_sides(options: &Options, beside: &Beside<'_>, hour: i32, theatres: Option<&BTreeSet<u32>>) -> Result<Valid<BarsModel>, views::Blocked> {
    let kept = views::choices::any(options, beside, &SIDES_OPTION)?;
    let sides_state = match beside.of(&SUPERIORITY_SIDES) {
        None => return Err(views::not_recorded(NO_SIDES_READ)),
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        Some(Side::Read(state)) => {
            if let Some(why) = &state.missing {
                return Err(views::not_recorded(why));
            }
            state
        }
    };
    let order = RegionOrder::of(options);
    let col = |name: &str| sides_state.table.column(name).ok_or_else(|| format!("air.superiority-sides is missing column {name}"));
    let region_col = col(superiority_sides::COL_REGION).map_err(views::not_recorded)?;
    let name_col = col(superiority_sides::COL_NAME).map_err(views::not_recorded)?;
    let side_col = col(COL_SIDE).map_err(views::not_recorded)?;
    let side_name_col = col(COL_SIDE_NAME).map_err(views::not_recorded)?;
    let side_paint_col = col(COL_SIDE_PAINT).map_err(views::not_recorded)?;
    let score_col = col(COL_SCORE).map_err(views::not_recorded)?;
    let faction_col = col(COL_FACTION).map_err(views::not_recorded)?;
    let excluded = sides_state.table.column(COL_EXCLUDED).and_then(|c| (0..sides_state.table.len()).find_map(|row| u32_cell(sides_state.table.cell(row, c))));

    let mut side_info: HashMap<String, SideMeta> = HashMap::new();
    let mut by_region: BTreeMap<u32, (TextValue, Vec<(String, String, Value)>)> = BTreeMap::new();

    for row in 0..sides_state.table.len() {
        let Some(region) = u32_cell(sides_state.table.cell(row, region_col)) else { continue };
        if theatres.is_some_and(|regions| !regions.contains(&region)) {
            continue;
        }
        let region_name = match sides_state.table.cell(row, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("This recording does not hold this region's name")),
        };
        let side_key = sides_state
            .table
            .cell(row, side_col)
            .text()
            .and_then(TextValue::text)
            .map(|t| t.as_str().to_owned())
            .unwrap_or_else(|| "*".to_owned());
        let side_label = sides_state
            .table
            .cell(row, side_name_col)
            .text()
            .and_then(TextValue::text)
            .map_or_else(|| side_key.clone(), |t| t.as_str().to_owned());
        let side_paint = match sides_state.table.cell(row, side_paint_col).paint() {
            Some(Paint::Role(_)) | None => None,
            Some(paint) => Some(paint),
        };
        let faction = u64_cell(sides_state.table.cell(row, faction_col));
        let score = sides_state
            .table
            .cell(row, score_col)
            .value()
            .cloned()
            .unwrap_or_else(|| Value::NotRecorded(reason(SIDE_SCORE_UNKNOWN)));

        let entry = by_region.entry(region).or_insert_with(|| (region_name, Vec::new()));
        if side_key != "*" && !kept.holds(&side_key) {
            continue;
        }
        if side_key != "*" {
            side_info.entry(side_key.clone()).or_insert_with(|| SideMeta {
                key: side_key.clone(),
                label: side_label.clone(),
                paint: side_paint,
                faction,
            });
        }
        entry.1.push((side_key, side_label, score));
    }

    let mut ordered_sides: Vec<SideMeta> = side_info.into_values().collect();
    ordered_sides.sort_by(|a, b| match (a.faction, b.faction) {
        (Some(fa), Some(fb)) => fa.cmp(&fb).then_with(|| a.key.cmp(&b.key)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.key.cmp(&b.key),
    });
    let side_rank: HashMap<&str, usize> = ordered_sides.iter().enumerate().map(|(i, s)| (s.key.as_str(), i)).collect();
    let part_specs: Vec<PartSpec> = ordered_sides
        .iter()
        .enumerate()
        .map(|(i, s)| PartSpec::new(s.key.as_str(), s.label.as_str(), s.paint.unwrap_or(Paint::Series((i % 256) as u8))))
        .collect();

    let mut entries = Vec::with_capacity(by_region.len());
    for (region, (name, mut rows)) in by_region {
        if rows.is_empty() {
            entries.push(SideRegion {
                region,
                name,
                known: true,
                lead: f64::INFINITY,
                total_raw: 0,
                whole: Value::Zero,
                parts: Vec::new(),
                state: TextValue::NotApplicable(reason(NO_SELECTED_SIDE)),
            });
            continue;
        }
        let missing_why = rows.iter().find_map(|(_, _, value)| value.reason().cloned());
        if let Some(why) = missing_why {
            entries.push(SideRegion {
                region,
                name,
                known: false,
                lead: f64::INFINITY,
                total_raw: 0,
                whole: Value::NotRecorded(why.clone()),
                parts: Vec::new(),
                state: TextValue::NotRecorded(why),
            });
            continue;
        }
        rows.sort_by_key(|(key, _, _)| side_rank.get(key.as_str()).copied().unwrap_or(usize::MAX));
        let mut raw_scores: Vec<i64> = Vec::with_capacity(rows.len());
        let mut total_fixed = Fixed::ZERO;
        let mut best: Option<(&str, i64)> = None;
        let mut parts = Vec::with_capacity(rows.len());
        let mut overflow = false;
        for (key, label, value) in &rows {
            if key == "*" {
                continue;
            }
            let (Some(fixed), Some(raw)) = (value.measured(), raw_fixed5(value)) else {
                overflow = true;
                break;
            };
            let Ok(next_total) = total_fixed.checked_add(fixed) else {
                overflow = true;
                break;
            };
            total_fixed = next_total;
            raw_scores.push(raw);
            if best.is_none_or(|(_, top)| raw > top) {
                best = Some((label.as_str(), raw));
            }
            parts.push((key.clone(), value.clone()));
        }
        if overflow || raw_scores.is_empty() {
            let why = reason(SIDE_SCORE_UNKNOWN);
            entries.push(SideRegion {
                region,
                name,
                known: false,
                lead: f64::INFINITY,
                total_raw: 0,
                whole: Value::NotRecorded(why.clone()),
                parts: Vec::new(),
                state: TextValue::NotRecorded(why),
            });
            continue;
        }
        let (lead, total_raw) = sides_lead_and_total(raw_scores.iter().copied());
        let state_label = match best {
            Some((leader_name, score)) if total_raw > 0 => {
                if superiority_state(score, total_raw.saturating_sub(score)) == Some(SuperiorityState::Friendly) {
                    known_text(leader_name)
                } else {
                    known_text(SuperiorityState::Contested.label())
                }
            }
            _ => TextValue::NotApplicable(label("No air activity")),
        };
        entries.push(SideRegion {
            region,
            name,
            known: true,
            lead,
            total_raw,
            whole: Value::known(total_fixed),
            parts,
            state: state_label,
        });
    }

    entries.sort_by(|a, b| match order {
        RegionOrder::Contested => (!a.known)
            .cmp(&(!b.known))
            .then_with(|| a.lead.total_cmp(&b.lead))
            .then_with(|| b.total_raw.cmp(&a.total_raw))
            .then_with(|| a.region.cmp(&b.region)),
        RegionOrder::Active => (!a.known)
            .cmp(&(!b.known))
            .then_with(|| b.total_raw.cmp(&a.total_raw))
            .then_with(|| a.region.cmp(&b.region)),
        RegionOrder::Name => {
            let an = sort_name(&a.name, a.region);
            let bn = sort_name(&b.name, b.region);
            an.to_lowercase().cmp(&bn.to_lowercase()).then_with(|| an.cmp(&bn)).then_with(|| a.region.cmp(&b.region))
        }
    });
    pin_first(&mut entries, &picked(options), |entry| entry.region, |region| SideRegion {
        region,
        name: region_label(beside, region),
        known: true,
        lead: f64::INFINITY,
        total_raw: 0,
        whole: Value::Zero,
        parts: Vec::new(),
        state: quiet_state(theatres, region),
    });

    let mut b = BarsBuilder::shares(hour, "Air superiority score", Format::Number(NumberFormat::new(2)), &part_specs);
    b.unit("Air Score").empty_because(NO_AIR_REGIONS, "No region has seen air combat between these sides at this date");
    b.readout_header(SUPERIORITY_HEAD).noted().foot(scope(options, beside, entries.len()));
    if let Some(gone) = &kept.gone {
        b.warn(gone);
    }
    if entries.iter().any(|entry| !entry.known) {
        b.unranked(UNRANKED_WHY);
    }
    for entry in entries {
        let mut parts: Vec<(Arc<str>, Value)> = entry.parts.into_iter().map(|(k, v)| (Arc::from(k.as_str()), v)).collect();
        if entry.known && !parts.is_empty() {
            inactive_sides(&mut parts, ordered_sides.iter().map(|side| side.key.as_str()));
        }
        b.share_row(&entry.region.to_string(), Who::unpainted(entry.name), entry.whole, parts)
            .readout(readout(entry.state, beside, entry.region));
    }
    if let Some(Ok(note)) = excluded.filter(|n| *n > 0).map(|n| Text::new(format!("Excluded sides: {n}"))) {
        b.caption(TextValue::Known(note), None);
    }
    b.build().map_err(views::not_built)
}

pub fn project(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let theatres = regions_of_chosen(options, beside).map_err(views::not_recorded)?;
    match options.choice(MODE.name) {
        "viewpoint" => project_viewpoint(options, state, population, beside, hour, theatres.as_ref()),
        _ => project_sides(options, beside, hour, theatres.as_ref()),
    }
}

pub static REGION: View = View {
    kind: "air-superiority",
    view: "region",
    title: "Air Superiority",
    group: "Air",
    label: "By Region",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(project)),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_with_no_presence_in_a_region_is_not_active_there_rather_than_not_recorded() {
        let mut parts = vec![(Arc::from("f:7"), Value::known(Fixed::integer(98)))];
        inactive_sides(&mut parts, ["f:7", "c:SIA"].into_iter());
        assert_eq!(parts.len(), 2);
        assert!(matches!(&parts[1], (key, Value::NotApplicable(why)) if &**key == "c:SIA" && why.as_str() == NOT_ACTIVE_HERE), "{parts:?}");
    }

    #[test]
    fn the_country_chip_shows_only_where_a_country_changes_the_ranking() {
        let country = OPTIONS.iter().find(|spec| spec.name == COUNTRY.name).expect("a country option");
        let when = country.kind.when().expect("the country shows by a rule");
        assert_eq!(when.option, MODE.name);
        assert!(!when.holds(&MODE.default_value()), "per side, the default, the regions rank the same whichever country the header names, so it shows no country");
        assert!(when.holds(&views::OptionValue::Choice(Arc::from("viewpoint"))), "a country's viewpoint is chosen by country");
    }
}
