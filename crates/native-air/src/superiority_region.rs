use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_bars::{BarsBuilder, BarsModel, PartSpec, Who};
use widget_core::model::{Cell, Paint, Valid};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::superiority::{COL_ENEMY, COL_FRIENDLY, COL_NAME, COL_REGION, COL_VIEWER, SCORE_MISSING, SUPERIORITY};

pub const READS: &[Read] = &[Read { dataset: &SUPERIORITY, params: &[] }, LABELS];
pub const OPTIONS: &[OptionSpec] = &[COUNTRY];
pub const CHOOSE_PROMPT: &str = "Choose a country to see air superiority from its viewpoint";
pub const NO_COUNTRIES_READ: &str = "This view reads no country names (world.countries), so the chosen country cannot be resolved.";
const UNRANKED_WHY: &str = "A region's air superiority scores are not recorded at this hour.";
const PART_FRIENDLY: &str = "friendly";
const PART_ENEMY: &str = "enemy";
const ENEMIES: &str = "Enemies";

struct Viewer {
    slot: u32,
    label: String,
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

fn value_cell(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(SCORE_MISSING)))
}

struct Entry {
    region: u32,
    name: TextValue,
    total: Option<Fixed>,
    whole: Value,
    friendly: Value,
    enemy: Value,
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let viewer = resolve_viewer(options, beside)?;
    let col = |name: &str| state.table.column(name).ok_or_else(|| format!("air.superiority is missing column {name}"));
    let (viewer_col, region_col, name_col, friendly_col, enemy_col) = (col(COL_VIEWER)?, col(COL_REGION)?, col(COL_NAME)?, col(COL_FRIENDLY)?, col(COL_ENEMY)?);

    let mut entries = Vec::new();
    for row in 0..state.table.len() {
        if u32_cell(state.table.cell(row, viewer_col)) != Some(viewer.slot) {
            continue;
        }
        let Some(region) = u32_cell(state.table.cell(row, region_col)) else { continue };
        let name = match state.table.cell(row, name_col) {
            Cell::Text(text) => text.clone(),
            _ => TextValue::NotRecorded(reason("The air.superiority table holds no region name for this row")),
        };
        let friendly = value_cell(state.table.cell(row, friendly_col));
        let enemy = value_cell(state.table.cell(row, enemy_col));
        let total = friendly.measured().zip(enemy.measured()).and_then(|(f, e)| f.checked_add(e).ok());
        let whole = match total {
            Some(total) => Value::known(total),
            None => Value::NotRecorded(friendly.reason().or_else(|| enemy.reason()).cloned().unwrap_or_else(|| reason(SCORE_MISSING))),
        };
        let (friendly, enemy) = if total.is_some() { (friendly, enemy) } else { (whole.clone(), whole.clone()) };
        entries.push(Entry { region, name, total, whole, friendly, enemy });
    }
    entries.sort_by(|a, b| a.total.is_none().cmp(&b.total.is_none()).then_with(|| b.total.cmp(&a.total)).then_with(|| a.region.cmp(&b.region)));

    let friendly_paint = viewer.paint.unwrap_or(Paint::Series(0));
    let enemy_paint = if friendly_paint == Paint::Series(1) { Paint::Series(2) } else { Paint::Series(1) };
    let parts = [PartSpec::new(PART_FRIENDLY, viewer.label, friendly_paint), PartSpec::new(PART_ENEMY, ENEMIES, enemy_paint)];
    let mut b = BarsBuilder::shares(hour, "Air superiority score", Format::Number(NumberFormat::new(2)), &parts);
    b.unit("air score");
    if entries.iter().any(|entry| entry.total.is_none()) {
        b.unranked(UNRANKED_WHY);
    }
    for entry in entries {
        b.share_row(
            &entry.region.to_string(),
            Who::unpainted(entry.name),
            entry.whole,
            [(Arc::from(PART_FRIENDLY), entry.friendly), (Arc::from(PART_ENEMY), entry.enemy)],
        );
    }
    if let Ok(caption) = Text::new("The chosen country's own reading of friendly and enemy air superiority per region") {
        b.caption(TextValue::Known(caption), None);
    }
    b.build().map_err(|e| e.to_string())
}

pub static REGION: View = View {
    kind: "air-superiority",
    view: "region",
    title: "Air superiority",
    group: "Air",
    label: "By region",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE_PROMPT }),
    program: Program::BarsAt(project),
};
