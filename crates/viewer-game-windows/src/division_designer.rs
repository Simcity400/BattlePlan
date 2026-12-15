mod cost;
mod edit;
mod picker;

use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, GameWindowRender, GameWindowTooltip, Made, Prepared, Service, Wanted,
    compose::{collect_template_assets, find_direct, hide_by_name, set_frame_by_name, set_sprite_by_name, set_text_by_name, spell},
    equipment_designer::{loc_or, witnessed_rows, witnessed_single_key},
    facts::{Art, Facts, Reads, View, Window, request_of},
    layout_window, missing_window_refusal,
};
use content_reader_gui::gui::native::{self, Element};
use content_reader_localisation::localisation::{Argument, Localisation};
use dashboard_text::{
    catalogue::CachedResult,
    subunit_requirements::{Content as SubUnitSheets, Sheet},
};
use dataset::definitions::Definitions;
use edit::{Edit, LINE, Limits, SUPPORT, State};
use game_base::designer_panels::{DIVISION, DivisionSource, DivisionStat, Panel};
use native_land::template_stats::{self, Figures, Framed, Rows};
use picker::{Entry, Know, Listed, Picker, Rules};
use replay_data::rows::{DesignCountryModifierRow, LexicalTokenRow, Recorded, SubunitDesignRow, TableId, TemplateCell, TemplateGrid, TemplateLayout, TemplateSettings, TemplateSubunit, tables};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::{Arc, atomic::AtomicBool},
};
use viewer_native_gui::native_gui::{self, Assets, Layout, Resources, lifecycle::Instance};

pub const WINDOW: &str = "countrydivisiondesignerview";
pub const SUBJECT: &str = "template:";
const REGIMENT_ENTRY: &str = "designer_division_regiment_slot_entry";
const SUPPORT_ENTRY: &str = "designer_division_support_slot_entry";
const STAT_ENTRY: &str = "designer_stat_entry";
const CATEGORY_ENTRY: &str = "designer_subunit_category_entry";
const SUBUNIT_ENTRY: &str = "designer_subunit_entry";
const PICKER: &str = "designerregimentswindow";
const PICKER_GRID: &str = "designerregimentswindow/designer_regiments_grid";
const PICKER_BACK: &str = "designerregimentswindow/cancel_button";
const TABLES: &[TableId] = &[
    TableId::DivisionTemplates,
    TableId::DivisionTemplateIcons,
    TableId::LexicalTokens,
    TableId::SubunitDesigns,
    TableId::VariantDefinitions,
    TableId::VariantStats,
    TableId::VariantUpgrades,
    TableId::VariantModules,
    TableId::AvailableEquipmentVariants,
    TableId::SimulationFeatures,
    TableId::CountryLinks,
    TableId::Countries,
    TableId::LogisticsEquipment,
    TableId::EquipmentAvailability,
    TableId::CountryExperience,
    TableId::LendLeaseAgreements,
    TableId::DesignCountryModifiers,
    TableId::ModifierDefinitions,
];
const NEW_SLOT: &str = "GFX_new_regiment_slot";
const LOCKED_SLOT: &str = "GFX_locked_icon";
const BLOCKED_SLOT: &str = "GFX_blocked_icon";
const REMOVE_ICON: &str = "GFX_remove_icon";
const CHANGE: &str = "DESIGNER_CHANGE";
const CHANGE_REMOVE: &str = "DESIGNER_CHANGE_REMOVE";
const HQ_REMOVE: &str = "DESIGNER_HQ_REMOVE";
const DEPLOY_DAYS: &str = "HQ_TEMPLATE_DEPLOY_DAYS_SHORT";
const EDITED_COMMAND_POWER: &str = "An edited army headquarters' command power cost is the game's cached template figure, which it recalculates from the edit; the recording holds only the recorded template's";
const NO_DEPLOY_DEFINES: &str = "The deployment time is set by NMilitary UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY, _MIN, _REFERENCE_MANPOWER and _MANPOWER_EXPONENT, which the recording's definitions do not give";
const NO_DEFINITIONS: &str = "The recording's definitions are not open, so the template cannot be edited";
const NO_RULES: &str = "Which sub-units a slot takes is read from the recorded mod stack's sub-unit definitions, which are not readable";
const NO_REGIMENTAL: &str = "How many regimental support rows a column opens is set by NMilitary REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS, which the recording's definitions do not give";
const ROW_LIMIT: &str = "Whether this country may field a fifth battalion row depends on the country's division brigade height modifier (modifier 0x264 of its modifier accumulator) and NMilitary MIN_ and MAX_DIVISION_BRIGADE_HEIGHT, which the recording does not hold for this country at this hour";
const NOT_GROUPED: &str = "The template's recorded sub-units do not follow from its recorded layout, so an edit of it is not calculated";
const EDIT_COST: &str = "The army experience an edit costs scales each sub-unit's change by the country's design cost modifier named by that sub-unit, which the recording does not hold for this country at this hour";
const NO_COST_KEY: &str = "The army experience an edit costs scales each sub-unit's change by the country modifier the sub-unit names, and the recording predates that name";
const NO_EXPERIENCE: &str = "Whether the country can afford a change is read against its army experience, which the recording does not hold for this country at this hour";
const DAILY_EXPERIENCE: &str = "Whether the country can afford a change is read against its army experience, which the recording reads once a day and not at this hour";
const NO_COST_DEFINES: &str = "The army experience an edit costs is set by NMilitary BASE_DIVISION_BRIGADE_CHANGE_COST, BASE_DIVISION_BRIGADE_GROUP_COST, BASE_DIVISION_SUPPORT_SLOT_COST and REGIMENTAL_SUPPORT_SLOT_COST_MULTIPLIER, which the recording's definitions do not give";
const CONTENT_MANPOWER: &str = "The recorded mod stack's sub-units do not add up to this template's recorded manpower, so an edited template's manpower is left blank";
const CONTENT_TRAINING: &str = "The recorded mod stack's sub-units do not give this template's recorded training time, so an edited template's training time is left blank";
const PRIORITY_ICON: &str = "GFX_division_priority_icon_strip";
const NO_STAT: &str = "DESIGNER_NO_STAT";
const UNIT_ICON_FRAME: i32 = 1;
const NOT_READ: &str = "The template's composition was not read at this hour";
const NO_SETTINGS: &str = "The template's settings were not read at this hour";
const NO_WIDTH: &str = "The template's base combat width was not recorded at this hour";
const HIDDEN: [&str; 24] = [
    "select_model",
    "toggle_model_selector_button",
    "experience",
    "duplicate_button",
    "reset_button",
    "save_button",
    "save_and_deploy_button",
    "niche_icon_selector",
    "colonial_force_flag",
    "colonial_force_flag_frame",
    "division_names",
    "division_equipment_view",
    "div_templ_custom_icon_view",
    "div_template_select_model",
    "production_resources",
    "info/adjuster_stats",
    "non_hq_view/division_equipment_btn",
    "non_hq_view/equipment_warning",
    "non_hq_view/niche_icon_bg",
    "non_hq_view/niche_button",
    "non_hq_view/niche_icon_disabled",
    "non_hq_view/can_paradrop_icon",
    "non_hq_view/special_forces_icon",
    "non_hq_view/divisions/expand_button",
];
const HQ_HIDDEN: [&str; 8] = ["division_title", "division_composition_label", "combat_width_view", "hq_view/division_equipment_btn", "hq_view/equipment_warning", "hq_view/can_paradrop_icon", "hq_view/special_forces_icon", "hq_view/divisions/expand_button"];
const DEPLOY_COST: &str = "hq_view/deploy_cost_container/hq_deploy_cost";
const DEPLOY_TIME: &str = "hq_view/deploy_time_container/hq_deploy_time";
const PRIORITY_BUTTONS: [&str; 4] = ["division_priority_bg", "priority_button_1", "priority_button_2", "priority_button_3"];
const HEADLINE: [(&str, &str); 4] = [("hardness_stat/stat_text", "hardness"), ("org_stat/stat_text", "organisation"), ("strength_stat/stat_text", "hp"), ("speed_stat/stat_text", "speed")];

const COST: &str = "production-cost";
const OTHER_HOUR: &str = "The table showed this template's designer stats at another date; open the template from the table again to read them at this date";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shown {
    pub template: u64,
    pub hour: i32,
    pub stats: Vec<(String, Result<String, String>)>,
}

pub struct Defs(pub Option<Arc<Definitions>>);

impl Hash for Defs {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.is_some().hash(state);
    }
}

#[derive(Hash)]
pub struct Read {
    pub frames: Reads,
    pub shown: Shown,
    pub definitions: Defs,
}

pub struct DivisionDesigner;

pub const DESIGNER: DivisionDesigner = DivisionDesigner;

impl Window for DivisionDesigner {
    fn compose(&self, service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
        made(service, art, facts, view, cancel, Wanted::Panel)?.panel()
    }
}

pub fn render(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<GameWindowRender, GameWindowError> {
    made(service, art, facts, view, cancel, Wanted::Bitmap)?.bitmap()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Grid {
    columns: i32,
    rows: i32,
    cells: Vec<Option<Result<String, String>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Template {
    name: Result<String, String>,
    hq: bool,
    priority: Option<i32>,
    custom_icon: i32,
    unit: String,
    grids: Result<[Grid; 3], String>,
    width: Result<String, String>,
    manpower: Result<String, String>,
    training: Result<String, String>,
    command_power: Result<i64, String>,
}

struct Raw {
    layout: Result<TemplateLayout, String>,
    subunits: Vec<TemplateSubunit>,
    scope: u32,
    owner: u32,
    excluded: Vec<u64>,
    locked: bool,
    manpower: Option<i32>,
    training: Option<i32>,
}

fn grid(grid: &TemplateGrid, lexical: &[LexicalTokenRow]) -> Grid {
    let columns = i32::try_from(grid.columns).unwrap_or(i32::MAX);
    let rows = i32::try_from(grid.rows).unwrap_or(i32::MAX);
    let cells = grid
        .cells
        .iter()
        .map(|cell| (cell.occupied && cell.token != 0).then(|| spell(lexical, cell.token).ok_or_else(|| format!("Lexical tokens do not spell sub-unit token {}", cell.token))))
        .collect();
    Grid { columns, rows, cells }
}

fn fixed5(raw: i64) -> String {
    let whole = raw / 100_000;
    let tenths = (raw % 100_000).abs() / 10_000;
    if tenths == 0 { whole.to_string() } else { format!("{whole}.{tenths}") }
}

fn drawn(frame: &DecodedFrame, layout: &TemplateLayout) -> Result<[Grid; 3], String> {
    let lexical = witnessed_rows::<tables::LexicalTokens>(frame).map(|(rows, _)| rows).map_err(|why| format!("Sub-unit names are not recorded at this hour: {why}"))?;
    let TemplateLayout { regiments, support, regimental_support } = layout;
    Ok([grid(regiments, lexical), grid(support, lexical), grid(regimental_support, lexical)])
}

fn read_template(frame: &DecodedFrame, id: u64) -> Result<(Template, Raw), GameWindowError> {
    let roster = witnessed_single_key::<tables::DivisionTemplates, _>(frame, id, |row| row.template)
        .map_err(|why| GameWindowError::refused(format!("Division templates are not recorded at this hour: {why}")))?
        .ok_or_else(|| GameWindowError::refused(format!("Division template {id} is not recorded at this hour.")))?;
    let name = match (std::str::from_utf8(&roster.name), &roster.name_key) {
        (Ok(name), _) if !name.is_empty() => Ok(name.to_owned()),
        (_, Recorded::Value(key)) if !key.is_empty() => Err(String::from_utf8_lossy(key).into_owned()),
        _ => Err(String::new()),
    };
    let icons = witnessed_single_key::<tables::DivisionTemplateIcons, _>(frame, id, |row| row.template).map_err(|why| format!("{NOT_READ}: {why}"));
    let row = match icons {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(NOT_READ.to_owned()),
        Err(why) => Err(why),
    };
    let recorded: Result<TemplateLayout, String> = row.clone().and_then(|row| match &row.layout {
        Recorded::Value(Some(layout)) => Ok(layout.as_ref().clone()),
        _ => Err(NOT_READ.to_owned()),
    });
    let grids = recorded.as_ref().map_err(Clone::clone).and_then(|layout| drawn(frame, layout));
    let settings: Result<&TemplateSettings, String> = row.clone().and_then(|row| match &row.settings {
        Recorded::Value(Some(settings)) => Ok(settings.as_ref()),
        _ => Err(NO_SETTINGS.to_owned()),
    });
    let width = row.clone().and_then(|row| match row.base_width {
        Recorded::Value(Some(raw)) => Ok(fixed5(raw)),
        _ => Err(NO_WIDTH.to_owned()),
    });
    let template = Template {
        name,
        hq: settings.as_ref().is_ok_and(|settings| settings.is_army_hq != 0),
        priority: settings.as_ref().ok().map(|settings| settings.priority),
        custom_icon: row.as_ref().map_or(-1, |row| row.custom_icon),
        unit: row.as_ref().map_or_else(|_| String::new(), |row| String::from_utf8_lossy(&row.priority_unit_name).into_owned()),
        grids,
        width,
        manpower: settings.as_ref().map(|settings| settings.total_manpower.to_string()).map_err(Clone::clone),
        training: settings.as_ref().map(|settings| settings.training_time.to_string()).map_err(Clone::clone),
        command_power: settings.as_ref().map(|settings| settings.command_power_cost).map_err(Clone::clone),
    };
    let raw = Raw {
        layout: recorded,
        subunits: row.as_ref().map(|row| row.subunits.clone()).unwrap_or_default(),
        scope: row.as_ref().map_or(0, |row| row.country as u32),
        owner: roster.owner,
        excluded: row.as_ref().map(|row| row.excluded_variants.clone()).unwrap_or_default(),
        locked: settings.as_ref().is_ok_and(|settings| settings.locked != 0),
        manpower: settings.as_ref().ok().map(|settings| settings.total_manpower),
        training: settings.as_ref().ok().map(|settings| settings.training_time),
    };
    Ok((template, raw))
}

fn template_sprite(template: &Template, declared: &dyn Fn(&str) -> bool) -> String {
    let custom = viewer_foundation::templates::custom_icon_index(template.custom_icon).map(|index| format!("GFX_div_templ_{index}_large"));
    custom.filter(|sprite| declared(sprite)).unwrap_or_else(|| format!("GFX_unit_{}_icon_medium", template.unit))
}

#[derive(Clone, Debug, Hash)]
struct Unit {
    name: Result<String, String>,
    sprite: Option<String>,
}

struct Drawn {
    units: BTreeMap<String, Unit>,
    template_sprite: String,
    declared: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Stats {
    values: Result<Vec<(String, Result<String, String>)>, String>,
    width: Result<String, String>,
    manpower: Result<String, String>,
    training: Result<String, String>,
    command_power: Result<String, String>,
    deploy_days: Result<i32, String>,
}

impl Stats {
    fn recorded(shown: &Shown, hour: i32, template: &Template) -> Self {
        Self {
            values: if shown.hour == hour { Ok(shown.stats.clone()) } else { Err(OTHER_HOUR.to_owned()) },
            width: template.width.clone(),
            manpower: template.manpower.clone(),
            training: template.training.clone(),
            command_power: template.command_power.clone().map(|raw| game_base::fixed5::format_fixed5(raw, true, 5)),
            deploy_days: Err(NO_DEPLOY_DEFINES.to_owned()),
        }
    }

    fn deploy(&mut self, definitions: Option<&Definitions>) {
        let manpower = self.manpower.clone().and_then(|text| text.parse::<i32>().map_err(|_| format!("The template's manpower {text} is not a whole number")));
        self.deploy_days = manpower.and_then(|manpower| deploy_days(definitions.ok_or_else(|| NO_DEPLOY_DEFINES.to_owned())?, manpower));
    }

    fn get(&self, key: &str) -> Result<String, String> {
        let values = self.values.as_ref().map_err(Clone::clone)?;
        match values.iter().find(|(name, _)| name == key) {
            Some((_, value)) => value.clone(),
            None => Err(format!("The table holds no {key} for this template")),
        }
    }
}

fn deploy_days(definitions: &Definitions, manpower: i32) -> Result<i32, String> {
    let whole = |name: &str| definitions.define_i32("NMilitary", name).map_err(|why| format!("{NO_DEPLOY_DEFINES}: {name}: {why}"));
    let fixed = |name: &str| definitions.define_fixed5("NMilitary", name).map_err(|why| format!("{NO_DEPLOY_DEFINES}: {name}: {why}"));
    let cooldown = whole("UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY")?;
    let least = whole("UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY_MIN")?;
    let reference = fixed("UNIT_LEADER_MODIFIER_COOLDOWN_REFERENCE_MANPOWER")?;
    let exponent = fixed("UNIT_LEADER_MODIFIER_COOLDOWN_MANPOWER_EXPONENT")?;
    native_deploy_days(cooldown, least, reference, exponent, manpower).map_err(|why| format!("The deployment time does not compute: {why}"))
}

fn native_deploy_days(cooldown: i32, least: i32, reference: i64, exponent: i64, manpower: i32) -> Result<i32, &'static str> {
    if cooldown < 1 {
        return Ok(0);
    }
    if manpower <= 0 || reference <= 0 {
        return Ok(cooldown);
    }
    let ratio = i64::from(manpower).wrapping_mul(10_000_000_000) / reference;
    let scaled = i64::from(cooldown).wrapping_mul(game_base::fixed5::power(ratio, exponent)?);
    let (whole, part) = (scaled / 100_000, scaled % 100_000);
    let rounded = match part {
        50_000.. => whole + 1,
        ..=-50_000 => whole - 1,
        _ => whole,
    };
    Ok((rounded as i32).max(least))
}

fn value(line: &DivisionStat, stats: &Stats) -> Result<String, String> {
    match line.source {
        DivisionSource::Listed | DivisionSource::Headline | DivisionSource::Production => stats.get(line.key),
        DivisionSource::Manpower => stats.manpower.clone(),
        DivisionSource::Training => stats.training.clone(),
        DivisionSource::Width => stats.width.clone(),
    }
}

fn label(localisation: &Localisation, key: &str) -> String {
    loc_or(localisation, key).trim().trim_end_matches(':').trim().to_owned()
}

fn word<'a>(sheets: &'a SubUnitSheets, key: &str, name: &str) -> Option<&'a str> {
    sheets.subunit(key)?.sheet.words.iter().rev().find(|(word, _)| word.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
}

fn rows(frame: &DecodedFrame) -> Result<Rows<'_>, String> {
    fn of<T: replay_data::rows::TableSchema>(frame: &DecodedFrame) -> Result<&[T::Row], String> {
        frame.complete::<T>().map_err(|why| format!("Designer stats need every sub-unit and equipment design table in full at this hour: {why}"))
    }
    Ok(Rows {
        designs: of::<tables::SubunitDesigns>(frame)?,
        variants: of::<tables::VariantDefinitions>(frame)?,
        lanes: of::<tables::VariantStats>(frame)?,
        upgrades: of::<tables::VariantUpgrades>(frame)?,
        modules: of::<tables::VariantModules>(frame)?,
        rosters: of::<tables::AvailableEquipmentVariants>(frame)?,
        features: of::<tables::SimulationFeatures>(frame)?,
        lexical: of::<tables::LexicalTokens>(frame)?,
        links: of::<tables::CountryLinks>(frame)?,
    })
}

fn country_tag(frame: &DecodedFrame, link: u32) -> String {
    let (Ok(links), Ok(countries)) = (frame.complete::<tables::CountryLinks>(), frame.complete::<tables::Countries>()) else { return String::new() };
    let Some(slot) = links.binary_search_by_key(&link, |row| row.id).ok().map(|at| links[at].canonical_slot) else { return String::new() };
    countries.iter().find(|row| row.canonical_slot == slot).and_then(|row| std::str::from_utf8(row.tag.split(|&b| b == 0).next().unwrap_or_default()).ok()).unwrap_or_default().to_owned()
}

struct Country<'f> {
    id: u32,
    modifiers: Result<&'f [DesignCountryModifierRow], String>,
}

impl Country<'_> {
    fn row(&self, key: u32) -> Result<Option<&DesignCountryModifierRow>, String> {
        let rows = self.modifiers.as_ref().map_err(Clone::clone)?;
        Ok(rows.binary_search_by_key(&(self.id, key), |row| (row.country, row.modifier)).ok().map(|at| &rows[at]))
    }

    fn modifier(&self, key: u32, implied: bool, missing: &str) -> Result<i64, String> {
        match self.row(key).map_err(|why| format!("{missing}: {why}"))? {
            Some(row) => row.value.ok_or_else(|| format!("{missing}: the country's modifier {key:#x} was not readable at this hour")),
            None if implied && self.row(DesignCountryModifierRow::BRIGADE_HEIGHT).ok().flatten().is_some() => Ok(0),
            None => Err(missing.to_owned()),
        }
    }
}

fn brigade_height(raw: i64, least: u32, most: u32) -> u32 {
    let height = i64::from(least).saturating_add(raw.div_euclid(100_000));
    if height < i64::from(least) { least } else { u32::try_from(height.min(i64::from(most))).unwrap_or(most) }
}

fn brigade_limits(recorded: &TemplateLayout, least: Option<u32>, most: Option<u32>, country: &Country<'_>, checked: Result<(), String>) -> [u32; 2] {
    let rows = recorded.regiments.rows;
    match (least, most, checked.and_then(|()| country.modifier(DesignCountryModifierRow::BRIGADE_HEIGHT, false, ROW_LIMIT))) {
        (Some(least), Some(most), Ok(raw)) => {
            let height = brigade_height(raw, least, most).min(rows);
            [height, height]
        }
        (least, most, _) => {
            let most = most.unwrap_or(rows).min(rows);
            edit::brigade_rows(recorded, least.unwrap_or(rows).min(most), most)
        }
    }
}

fn army_experience(frame: &DecodedFrame, country: u32) -> Result<i64, String> {
    let rows = frame.complete::<tables::CountryExperience>().map_err(|why| format!("{NO_EXPERIENCE}: {why}"))?;
    if frame.tables[TableId::CountryExperience.index()].sampled_at() != Some(frame.hour) {
        return Err(DAILY_EXPERIENCE.to_owned());
    }
    let row = rows.iter().find(|row| row.country == country).ok_or_else(|| NO_EXPERIENCE.to_owned())?;
    cost::points(row.army_raw).ok_or_else(|| NO_EXPERIENCE.to_owned())
}

fn edit_defines(definitions: &Definitions) -> Result<cost::Defines, String> {
    let fixed = |name: &str| definitions.define_fixed5("NMilitary", name).map_err(|why| format!("{NO_COST_DEFINES}: {name}: {why}"));
    Ok(cost::Defines {
        change: fixed("BASE_DIVISION_BRIGADE_CHANGE_COST")?,
        group: fixed("BASE_DIVISION_BRIGADE_GROUP_COST")?,
        support: fixed("BASE_DIVISION_SUPPORT_SLOT_COST")?,
        regimental: fixed("REGIMENTAL_SUPPORT_SLOT_COST_MULTIPLIER")?,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Totals {
    width: Option<i64>,
    manpower: Option<i64>,
    training: Option<i64>,
}

struct Editing<'f> {
    framed: Framed<'f>,
    raw: &'f Raw,
    recorded: &'f TemplateLayout,
    recorded_local: Vec<u32>,
    listed: Result<Vec<Listed>, String>,
    limits: Limits,
    tag: String,
    sheets: Option<&'f SubUnitSheets>,
    content: [Result<(), String>; 2],
    country: Country<'f>,
    prices: Result<cost::Defines, String>,
    funds: Result<i64, String>,
}

impl Editing<'_> {
    fn edit_cost(&self, kind: Option<u8>, current: &TemplateLayout, proposed: Option<&TemplateLayout>) -> Result<i64, String> {
        let defines = self.prices.as_ref().map_err(Clone::clone)?;
        match (kind, proposed) {
            (Some(kind), Some(proposed)) => cost::delta(kind, self.recorded, current, proposed, self, defines),
            _ => cost::total(self.recorded, current, self, defines),
        }
    }

    fn picked(&self, edit: &Edit, extra: Option<u32>) -> Vec<u32> {
        let mut own: Vec<u32> = edit.changes.iter().filter_map(|(_, unit)| unit.filter(|&(_, local)| local != 0).map(|(token, _)| token)).chain(extra).collect();
        own.retain(|token| !self.recorded_local.contains(token));
        own.sort_unstable();
        own.dedup();
        own
    }

    fn figures(&mut self, layout: &TemplateLayout, own: &[u32]) -> Result<Figures, String> {
        let subunits = template_stats::grouped(layout);
        let raw = self.raw;
        self.framed.figures(&template_stats::Template { subunits: &subunits, scope: raw.scope, owner: raw.owner, excluded: &raw.excluded, own })
    }

    fn content_totals(&self, layout: &TemplateLayout) -> Option<(i64, i64)> {
        let sheets = self.sheets?;
        let mut totals = (0_i64, 0_i64);
        for unit in template_stats::grouped(layout) {
            let key = self.framed.literal(unit.token).ok()?;
            let sheet = &sheets.subunit(&key)?.sheet;
            totals.0 = totals.0.wrapping_add(i64::from(sheet.manpower).wrapping_mul(i64::from(unit.count)));
            totals.1 = totals.1.max(i64::from(sheet.training_time));
        }
        Some(totals)
    }

    fn totals(&self, layout: &TemplateLayout, figures: Option<&Figures>) -> Totals {
        let content = self.content_totals(layout);
        Totals {
            width: figures.map(|figures| figures.width),
            manpower: content.filter(|_| self.content[0].is_ok()).map(|totals| totals.0),
            training: content.filter(|_| self.content[1].is_ok()).map(|totals| totals.1),
        }
    }

    fn group_of(&self, token: u32, local: u8) -> Option<u32> {
        let scope = if local != 0 { self.raw.scope } else { replay_data::rows::SubunitDesignRow::GLOBAL };
        self.framed.rows().design_row(scope, token).map(|row| row.design.group)
    }

    fn layout(&self, edit: &Edit) -> TemplateLayout {
        let hq = self.limits.hq;
        let mut layout = edit.layout_with(self.recorded, |grid| edit::normalize(grid, hq, |cell| self.group_of(cell.token, cell.local)));
        edit::settle(&mut layout, self.limits.regimental.as_deref(), |layout, cell: &TemplateCell, column| {
            self.framed.literal(cell.token).ok().and_then(|key| self.rules(&key)).is_none_or(|rules| picker::fits_column(&rules, layout, column, self))
        });
        layout
    }
}

impl cost::Price for Editing<'_> {
    fn factor(&self, token: u32, local: u8) -> Result<i64, String> {
        let scope = if local != 0 { self.raw.scope } else { SubunitDesignRow::GLOBAL };
        let row = self.framed.rows().design_row(scope, token).ok_or_else(|| format!("{EDIT_COST}: the recording holds no sub-unit design for token {token}"))?;
        match row.cost_modifier {
            Recorded::Value(key) => self.country.modifier(key, true, EDIT_COST),
            Recorded::NotRecorded => Err(NO_COST_KEY.to_owned()),
        }
    }

    fn group(&self, token: u32, local: u8) -> Result<u32, String> {
        self.group_of(token, local).ok_or_else(|| format!("{EDIT_COST}: the recording holds no group for sub-unit token {token}"))
    }
}

impl Know for Editing<'_> {
    fn group(&self, token: u32, local: u8) -> Option<u32> {
        self.group_of(token, local)
    }

    fn key(&self, token: u32) -> Option<String> {
        self.framed.literal(token).ok()
    }

    fn rules(&self, key: &str) -> Option<Rules> {
        self.sheets.and_then(|sheets| sheets.subunit(key)).map(|unit| rules_of(&unit.sheet))
    }
}

fn rules_of(sheet: &Sheet) -> Rules {
    let said = |name: &str| sheet.words.iter().rev().find(|(word, _)| word.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str());
    let yes = |name: &str, unsaid: bool| said(name).map_or(unsaid, |value| value.eq_ignore_ascii_case("yes"));
    Rules {
        army_hq: yes("allow_in_army_hq", false),
        non_army_hq: yes("allow_in_non_army_hq", true),
        divisional: yes("divisional", true),
        regimental: yes("regimental", true),
        battalion_groups: sheet.battalion_groups.clone(),
        support_types: sheet.words.iter().filter(|(word, _)| word.eq_ignore_ascii_case("same_support_type")).map(|(_, value)| value.clone()).collect(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Choice {
    entry: Entry,
    next: Option<String>,
    after: Result<Vec<(&'static str, String, String)>, String>,
    totals: [Option<(i64, i64)>; 3],
    clashes: Vec<String>,
    current: bool,
    unknown: Option<String>,
    cost: Option<Result<i64, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Opened {
    picker: Picker,
    choices: Vec<Choice>,
    listed: Vec<Listed>,
    refused: Option<String>,
    total: Result<i64, String>,
    funds: Result<i64, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Hint {
    Nothing,
    Change,
    HqRemove,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SlotPlan {
    state: State,
    view: Option<String>,
    shift: Option<String>,
    hint: Hint,
}

fn slot_plans(edit: &Edit, editing: Option<&Editing<'_>>, layout: &TemplateLayout) -> BTreeMap<(u8, u8, u8), SlotPlan> {
    let acts = editing.is_some_and(|editing| editing.limits.editable) && edit.open.is_none();
    let hq = editing.is_some_and(|editing| editing.limits.hq);
    let mut plans = BTreeMap::new();
    for kind in [LINE, SUPPORT, edit::REGIMENTAL] {
        let Some(grid) = edit::grid(layout, kind) else { continue };
        for column in 0..grid.columns {
            for row in 0..grid.rows {
                let at = (kind, column as u8, row as u8);
                let state = match editing {
                    Some(editing) => edit::state(layout, kind, column, row, &editing.limits),
                    None if edit::cell(grid, column, row).is_some() => State::Filled,
                    None => State::Empty,
                };
                let remove = || Some(edit.picked(at, None).view());
                let copy = || edit::copy_source(layout, at).map(|unit| edit.picked(at, Some(unit)).view());
                let open = || Some(edit.opened(at, None).view());
                let headquarters_row = hq && kind == LINE && row > 0;
                let (view, shift, hint) = match state {
                    _ if !acts => (None, None, Hint::Nothing),
                    State::Filled if headquarters_row => (remove(), None, Hint::HqRemove),
                    State::Addable if headquarters_row => (copy(), None, Hint::Nothing),
                    State::Filled => (open(), remove(), Hint::Change),
                    State::Addable => (open(), copy(), Hint::Nothing),
                    _ => (None, None, Hint::Nothing),
                };
                plans.insert(at, SlotPlan { state, view, shift, hint });
            }
        }
    }
    plans
}

fn opened(edit: &Edit, editing: &mut Editing<'_>, layout: &TemplateLayout, base: Option<&Figures>) -> Option<Opened> {
    let (slot, group) = edit.open?;
    let listed = match &editing.listed {
        Ok(listed) => listed.clone(),
        Err(why) => return Some(Opened { picker: Picker { slot, current: None, entries: Vec::new() }, choices: Vec::new(), listed: Vec::new(), refused: Some(why.clone()), total: Err(why.clone()), funds: editing.funds.clone() }),
    };
    let rules = picker::rules_for(&listed, &*editing);
    let picker = picker::picker(slot, group, layout, &listed, &rules, editing.limits.hq, &*editing);
    let base_totals = editing.totals(layout, base);
    let mut choices = Vec::with_capacity(picker.entries.len());
    for &entry in &picker.entries {
        let (next, extra, current) = match entry {
            Entry::Remove => (edit.picked(slot, None), None, false),
            Entry::Group(at) => (edit.opened(slot, Some(listed[at].group)), None, false),
            Entry::Unit(at) => {
                let unit = &listed[at];
                (edit.picked(slot, Some((unit.token, unit.local))), (unit.local != 0).then_some(unit.token), picker.current.is_some_and(|(token, _)| token == unit.token))
            }
        };
        let clashes = match entry {
            Entry::Unit(at) if slot.0 != LINE => picker::exclusive(&listed, &rules, at).into_iter().map(|other| listed[other].key.clone()).collect(),
            _ => Vec::new(),
        };
        let (after, totals, cost) = if matches!(entry, Entry::Group(_)) {
            (Ok(Vec::new()), [None; 3], None)
        } else {
            let changed = editing.layout(&next);
            let cost = (!current).then(|| editing.edit_cost(Some(slot.0), layout, Some(&changed)));
            let own = editing.picked(&next, extra);
            let figures = editing.figures(&changed, &own);
            let totals = editing.totals(&changed, figures.as_ref().ok());
            let pair = |before: Option<i64>, after: Option<i64>| before.zip(after);
            let after = match (&figures, base) {
                (Ok(figures), Some(base)) => Ok(figures.changed(base)),
                (Err(why), _) => Err(why.clone()),
                (Ok(_), None) => Err(NOT_GROUPED.to_owned()),
            };
            (after, [pair(base_totals.width, totals.width), pair(base_totals.manpower, totals.manpower), pair(base_totals.training, totals.training)], cost)
        };
        let next = (!current).then(|| next.view());
        let unknown = match entry {
            Entry::Unit(at) => match &listed[at].fielding {
                picker::Fielding::Unknown(why) => Some(why.clone()),
                _ => None,
            },
            _ => None,
        };
        choices.push(Choice { entry, next, after, totals, clashes, current, unknown, cost });
    }
    let total = editing.edit_cost(None, layout, None);
    Some(Opened { picker, choices, listed, refused: None, total, funds: editing.funds.clone() })
}

fn edited_stats(editing: &mut Editing<'_>, edit: &Edit, layout: &TemplateLayout, grouped: &Result<(), String>) -> (Stats, Option<Figures>) {
    let own = editing.picked(edit, None);
    let figures = grouped.clone().and_then(|()| editing.figures(layout, &own));
    let totals = editing.totals(layout, figures.as_ref().ok());
    let [manpower, training] = editing.content.clone();
    let stats = Stats {
        values: figures.as_ref().map(Figures::shown).map_err(Clone::clone),
        width: figures.as_ref().map(|figures| fixed5(figures.width)).map_err(Clone::clone),
        manpower: manpower.and_then(|()| totals.manpower.map(|value| value.to_string()).ok_or_else(|| CONTENT_MANPOWER.to_owned())),
        training: training.and_then(|()| totals.training.map(|value| value.to_string()).ok_or_else(|| CONTENT_TRAINING.to_owned())),
        command_power: Err(EDITED_COMMAND_POWER.to_owned()),
        deploy_days: Err(NO_DEPLOY_DEFINES.to_owned()),
    };
    (stats, figures.ok())
}

fn made(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool, wanted: Wanted) -> Result<Made, GameWindowError> {
    let read = facts.get::<Read>()?;
    let asked = facts.asked();
    let edit = Edit::of(view.sub_view.as_deref()).map_err(GameWindowError::refused)?;
    let request = request_of(facts, view, serde_json::json!({ "template": read.shown.template }));
    let frame = service.frame_through(&read.frames.0, &request, service.capture_generation(&asked.recording), asked.branch, TABLES)?;
    let (mut template, raw) = read_template(&frame, read.shown.template)?;
    let sheets = art.layers.derived::<CachedResult<SubUnitSheets>>().get_or_init(|| SubUnitSheets::load(&art.layers)).map_err(|why| GameWindowError::refused(format!("Sub-unit definitions are not readable from the recorded mod stack: {why}")));
    let shown = &read.shown;
    let hour = asked.hour;
    let recorded = raw.layout.as_ref().ok();
    let mut editing = match (&read.definitions.0, recorded, rows(&frame)) {
        (Some(definitions), Some(recorded), Ok(rows)) => {
            let framed = Framed::new(Arc::clone(definitions), rows);
            let support = framed.support_category();
            let mut listed = support.and_then(|support| picker::listing(framed.rows(), raw.scope, support, view.unlocked_only, |token| framed.literal(token)));
            if let Ok(listed) = listed.as_mut() {
                let every = frame.complete::<tables::EquipmentAvailability>().map_err(|why| why.to_string());
                let stock = frame.complete::<tables::LogisticsEquipment>().map_err(|why| why.to_string());
                let agreements = frame.complete::<tables::LendLeaseAgreements>().map_err(|why| why.to_string());
                let supply = view.unlocked_only.then(|| picker::Supply::of(framed.rows(), raw.owner, every, stock, agreements));
                picker::field(listed, supply.as_ref());
            }
            let define = |name: &str| definitions.define_i32("NMilitary", name).ok().and_then(|value| u32::try_from(value).ok());
            let country = Country { id: raw.scope, modifiers: frame.complete::<tables::DesignCountryModifiers>().map_err(|why| why.to_string()) };
            let decoded: &DecodedFrame = &frame;
            let checked = replay_derive::fixed_layout::validate_recording(decoded, replay_derive::fixed_layout::DIVISION_BRIGADE_HEIGHT);
            let brigade_rows = brigade_limits(recorded, define("MIN_DIVISION_BRIGADE_HEIGHT"), define("MAX_DIVISION_BRIGADE_HEIGHT"), &country, checked);
            let regimental = definitions
                .define_fixed5_array("NMilitary", "REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS")
                .ok()
                .and_then(|needs| needs.into_iter().map(|need| (need % 100_000 == 0).then_some(need / 100_000).and_then(|whole| u32::try_from(whole).ok())).collect::<Option<Vec<u32>>>());
            let limits = Limits { editable: !raw.locked, hq: template.hq, brigade_rows, regimental };
            let recorded_local = raw.subunits.iter().filter(|unit| unit.local != 0).map(|unit| unit.token).collect();
            let mut editing = Editing {
                framed,
                raw: &raw,
                recorded,
                recorded_local,
                listed,
                limits,
                tag: country_tag(&frame, raw.owner),
                sheets: sheets.as_ref().ok().map(|sheets| &**sheets),
                content: [Ok(()), Ok(())],
                country,
                prices: edit_defines(definitions),
                funds: army_experience(decoded, raw.owner),
            };
            let content = editing.content_totals(recorded);
            editing.content = [
                content.filter(|totals| Some(totals.0) == raw.manpower.map(i64::from)).map(|_| ()).ok_or_else(|| CONTENT_MANPOWER.to_owned()),
                content.filter(|totals| Some(totals.1) == raw.training.map(i64::from)).map(|_| ()).ok_or_else(|| CONTENT_TRAINING.to_owned()),
            ];
            Some(editing)
        }
        _ => None,
    };
    let layout = match (&editing, recorded) {
        (Some(editing), _) => Some(editing.layout(&edit)),
        (None, Some(recorded)) => Some(edit.layout(recorded)),
        (None, None) => None,
    };
    if let Some(layout) = &layout {
        template.grids = drawn(&frame, layout);
    }
    let refused = match (&read.definitions.0, &raw.layout, rows(&frame), &sheets) {
        (None, _, _, _) => Some(NO_DEFINITIONS.to_owned()),
        (_, Err(why), _, _) => Some(why.clone()),
        (_, _, Err(why), _) => Some(why),
        (_, _, _, Err(why)) => Some(format!("{NO_RULES}: {why}")),
        _ => None,
    };
    let grouped = if template_stats::grouped(recorded.unwrap_or(&TemplateLayout::default())) == raw.subunits { Ok(()) } else { Err(NOT_GROUPED.to_owned()) };
    let (stats, base) = match (editing.as_mut(), &layout) {
        (Some(editing), Some(layout)) if edit.edited() => edited_stats(editing, &edit, layout, &grouped),
        (Some(editing), Some(layout)) if edit.open.is_some() => {
            let own = editing.picked(&edit, None);
            let base = grouped.clone().and_then(|()| editing.figures(layout, &own)).ok();
            (Stats::recorded(shown, hour, &template), base)
        }
        _ => (Stats::recorded(shown, hour, &template), None),
    };
    let mut stats = stats;
    if edit.edited() {
        stats.command_power = Err(EDITED_COMMAND_POWER.to_owned());
    }
    stats.deploy(read.definitions.0.as_deref());
    let plans = layout.as_ref().map(|layout| slot_plans(&edit, editing.as_ref().filter(|_| refused.is_none()), layout)).unwrap_or_default();
    let opened = match (editing.as_mut(), &layout) {
        (Some(editing), Some(layout)) if refused.is_none() => opened(&edit, editing, layout, base.as_ref()),
        _ => None,
    };
    let tag = editing.as_ref().map(|editing| editing.tag.clone()).unwrap_or_default();
    let back = edit.closed().view();
    let overrides = BTreeMap::new();
    service.made_from_layers(
        wanted,
        art.window_key(WINDOW),
        &art.layers,
        art.params(WINDOW, facts, view, &["close_button"], &overrides),
        cancel,
        |shared| {
            let mut assets = Assets::default();
            collect_template_assets(shared.guis.as_ref(), shared.localisation.as_ref(), &[REGIMENT_ENTRY, SUPPORT_ENTRY, STAT_ENTRY, CATEGORY_ENTRY, SUBUNIT_ENTRY], &mut assets);
            let declared = |sprite: &str| shared.registry.sprite(sprite.as_bytes()).is_some();
            let mut units = BTreeMap::new();
            let listed = opened.iter().flat_map(|opened| opened.listed.iter().map(|unit| unit.key.clone()));
            for key in template.grids.iter().flatten().flat_map(|grid| &grid.cells).flatten().flatten().cloned().chain(listed) {
                if units.contains_key(&key) {
                    continue;
                }
                let name = Ok(loc_or(shared.localisation.as_ref(), &key));
                let sprite = match &sheets {
                    Ok(sheets) => sheets.subunit(&key).map(|unit| format!("GFX_unit_{}_icon_medium", unit.sprite)).filter(|sprite| declared(sprite)),
                    Err(_) => None,
                };
                if let Some(sprite) = &sprite {
                    assets.sprites.insert(sprite.as_bytes().to_vec());
                }
                units.insert(key, Unit { name, sprite });
            }
            let template_sprite = template_sprite(&template, &declared);
            let groups = opened.iter().flat_map(|opened| opened.listed.iter().map(|unit| format!("GFX_group_{}_icon", unit.group_key)));
            let mut kept = Vec::new();
            for sprite in [template_sprite.clone(), PRIORITY_ICON.to_owned(), NEW_SLOT.to_owned(), LOCKED_SLOT.to_owned(), BLOCKED_SLOT.to_owned(), REMOVE_ICON.to_owned()].into_iter().chain(groups) {
                if declared(&sprite) && !kept.contains(&sprite) {
                    assets.sprites.insert(sprite.as_bytes().to_vec());
                    kept.push(sprite);
                }
            }
            let mut digest = std::collections::hash_map::DefaultHasher::new();
            (&template, &stats, hour, &units.values().collect::<Vec<_>>(), &template_sprite, &edit, &plans, &opened, view.unlocked_only).hash(&mut digest);
            let mut fingerprint = facts.fingerprint();
            fingerprint[..8].copy_from_slice(&digest.finish().to_le_bytes());
            Ok(Prepared { assets, state: Drawn { units, template_sprite, declared: kept }, fingerprint: Some(fingerprint) })
        },
        |root, _, _, localisation, instance, tooltips, state| configure(root, localisation, instance, tooltips, &template, &stats, opened.is_some(), state),
        |plan, layout, root, guis, resources, localisation, state| {
            plan.title = Some(display_name(&template, localisation));
            if let Err(why) = &sheets {
                plan.warnings.push(why.to_string());
            }
            let ctx = Slots { plans: &plans, state, localisation };
            match &template.grids {
                Ok([regiments, support, regimental]) => {
                    let (lead, rest) = regiments_split(regiments, template.hq);
                    if template.hq {
                        slots(plan, layout, root, guis, resources, "subunits_hq/regiments_grid_lead", REGIMENT_ENTRY, &lead, &ctx)?;
                        slots(plan, layout, root, guis, resources, "subunits_hq/regiments_grid", REGIMENT_ENTRY, &rest, &ctx)?;
                        slots(plan, layout, root, guis, resources, "subunits_hq/support_grid", SUPPORT_ENTRY, &in_a_row(support, SUPPORT), &ctx)?;
                    } else {
                        slots(plan, layout, root, guis, resources, "subunits/regiments_grid", REGIMENT_ENTRY, &placed(regiments, LINE), &ctx)?;
                        slots(plan, layout, root, guis, resources, "subunits/support_grid", SUPPORT_ENTRY, &placed(support, SUPPORT), &ctx)?;
                        slots(plan, layout, root, guis, resources, "subunits/regiment_support_grid", REGIMENT_ENTRY, &placed(regimental, edit::REGIMENTAL), &ctx)?;
                    }
                }
                Err(why) => plan.text(if template.hq { "subunits_hq" } else { "subunits" }, "Composition", Err(why.clone())),
            }
            if let Some(why) = &refused
                && edit.open.is_none()
            {
                plan.text(if template.hq { "subunits_hq" } else { "subunits" }, "Editing", Err(why.clone()));
            }
            for (path, panel) in [("info/base_stats", Panel::Base), ("info/combat_stats", Panel::Combat), ("info/equipment_stats", Panel::Cost)] {
                let lines: Vec<DivisionStat> = DIVISION.into_iter().filter(|line| line.panel == panel && line.listed()).collect();
                stats_panel(plan, layout, root, guis, resources, localisation, path, &lines, &stats)?;
            }
            if let Some(opened) = &opened {
                if let Some(element) = find_direct(root, PICKER_BACK) {
                    plan.view_links.insert(element.path.clone(), back.clone());
                }
                let choose = Choose { opened, localisation, state, tag: &tag, sheets: sheets.as_ref().ok().map(|sheets| &**sheets) };
                choices(plan, layout, root, guis, resources, &choose)?;
            }
            Ok(())
        },
    )
}

type Slot = ([i32; 2], Option<Result<String, String>>, (u8, u8, u8));

fn placed(grid: &Grid, kind: u8) -> Vec<Slot> {
    let mut out = Vec::new();
    for column in 0..grid.columns {
        for row in 0..grid.rows {
            let index = usize::try_from(column.saturating_mul(grid.rows).saturating_add(row)).unwrap_or(usize::MAX);
            out.push(([column, row], grid.cells.get(index).cloned().flatten(), (kind, column as u8, row as u8)));
        }
    }
    out
}

fn in_a_row(grid: &Grid, kind: u8) -> Vec<Slot> {
    placed(grid, kind).into_iter().enumerate().map(|(at, (_, cell, slot))| ([i32::try_from(at).unwrap_or(i32::MAX), 0], cell, slot)).collect()
}

fn regiments_split(grid: &Grid, hq: bool) -> (Vec<Slot>, Vec<Slot>) {
    if !hq {
        return (Vec::new(), Vec::new());
    }
    let mut all = in_a_row(grid, LINE).into_iter();
    let lead = all.next().map(|(_, cell, slot)| vec![([0, 0], cell, slot)]).unwrap_or_default();
    let rest = all.enumerate().map(|(at, (_, cell, slot))| ([i32::try_from(at).unwrap_or(i32::MAX), 0], cell, slot)).collect();
    (lead, rest)
}

fn display_name(template: &Template, localisation: &Localisation) -> String {
    match &template.name {
        Ok(name) => name.clone(),
        Err(key) if !key.is_empty() => loc_or(localisation, key),
        Err(_) => super::BLANK_VALUE.to_owned(),
    }
}

fn missing(why: &str) -> GameWindowTooltip {
    GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![why.to_owned()] }
}

#[expect(clippy::too_many_arguments, reason = "the window's root, its instance and every fact it shows")]
fn configure(root: &Element, localisation: &Localisation, instance: &mut Instance, tooltips: &mut BTreeMap<String, GameWindowTooltip>, template: &Template, stats: &Stats, picking: bool, state: &Drawn) {
    let no_stat = loc_or(localisation, NO_STAT);
    for name in HIDDEN {
        hide_by_name(instance, root, name);
    }
    if !picking {
        hide_by_name(instance, root, PICKER);
    }
    let view = if template.hq { "hq_view" } else { "non_hq_view" };
    let other = if template.hq { ["non_hq_view", "subunits"] } else { ["hq_view", "subunits_hq"] };
    for name in other {
        hide_by_name(instance, root, name);
    }
    if template.hq {
        for name in HQ_HIDDEN {
            hide_by_name(instance, root, name);
        }
    } else {
        for name in ["hq_overlay_images", "hq_title", "template_emblem_slot/hq_badge"] {
            hide_by_name(instance, root, name);
        }
    }
    for name in PRIORITY_BUTTONS {
        hide_by_name(instance, root, &format!("{view}/{name}"));
    }
    set_text_by_name(instance, root, &format!("{view}/divisions/name"), display_name(template, localisation));
    set_sprite_by_name(instance, root, &format!("{view}/div_templ_symbol_button"), &state.template_sprite);
    match template.priority {
        Some(priority) => set_frame_by_name(instance, root, &format!("{view}/division_priority_icon"), priority.saturating_add(1)),
        None => {
            hide_by_name(instance, root, &format!("{view}/division_priority_icon"));
            if let Some(element) = find_direct(root, &format!("{view}/division_priority_icon")) {
                tooltips.insert(element.path.clone(), missing(NO_SETTINGS));
            }
        }
    }
    for (path, key) in HEADLINE {
        let shown_value = stats.get(key);
        set_text_by_name(instance, root, path, shown_value.clone().unwrap_or_else(|_| no_stat.clone()));
        if let (Err(why), Some(element)) = (shown_value, find_direct(root, path)) {
            tooltips.insert(element.path.clone(), missing(&why));
        }
    }
    if template.hq {
        let days = stats.deploy_days.as_ref().map(|&days| {
            let (text, _) = localisation.localise_with_fallbacks(DEPLOY_DAYS.as_bytes(), &[("DAYS", Argument::Int32(days))]);
            text.ok().map(|text| super::strip_markup(&text)).filter(|text| !text.is_empty()).unwrap_or_else(|| days.to_string())
        });
        for (path, shown_value) in [(DEPLOY_COST, stats.command_power.clone()), (DEPLOY_TIME, days.map_err(Clone::clone))] {
            set_text_by_name(instance, root, path, shown_value.clone().unwrap_or_else(|_| no_stat.clone()));
            if let (Err(why), Some(element)) = (shown_value, find_direct(root, path)) {
                tooltips.insert(element.path.clone(), missing(&why));
            }
        }
    }
    let width_path = if template.hq { "hq_overlay_images/combat_width_view_hq/combat_width_text" } else { "combat_width_view/combat_width_text" };
    set_text_by_name(instance, root, width_path, stats.width.clone().unwrap_or_else(|_| no_stat.clone()));
    let cost = stats.get(COST);
    set_text_by_name(instance, root, "production_value", cost.clone().unwrap_or_else(|_| no_stat.clone()));
    for (path, value) in [(width_path, stats.width.as_ref().map(|_| ())), ("production_value", cost.as_ref().map(|_| ()))] {
        if let (Err(why), Some(element)) = (value, find_direct(root, path)) {
            tooltips.insert(element.path.clone(), missing(why));
        }
    }
}

struct Slots<'a> {
    plans: &'a BTreeMap<(u8, u8, u8), SlotPlan>,
    state: &'a Drawn,
    localisation: &'a Localisation,
}

fn hint_text(localisation: &Localisation, hint: Hint) -> Option<String> {
    match hint {
        Hint::Nothing => None,
        Hint::Change => Some(format!("{}\n{}", loc_or(localisation, CHANGE), loc_or(localisation, CHANGE_REMOVE))),
        Hint::HqRemove => Some(loc_or(localisation, HQ_REMOVE)),
    }
}

fn icon_paths<'e>(entry: &'e Element, names: &[&str]) -> Vec<&'e str> {
    names.iter().filter_map(|name| entry.path_named(name)).map(|element| element.path.as_str()).collect()
}

#[expect(clippy::too_many_arguments, reason = "one grid of the window, its entry and the composed plan")]
fn slots(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, path: &str, entry_name: &str, cells: &[Slot], ctx: &Slots<'_>) -> Result<(), GameWindowError> {
    if cells.is_empty() {
        return Ok(());
    }
    let grid = find_direct(root, path).ok_or_else(|| GameWindowError::refused(format!("Window '{WINDOW}' has no '{path}'.")))?;
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the slots are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let entry = guis.template(entry_name.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(entry_name)))?;
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, cells.iter().map(|(slot, _, _)| (entry, *slot)), holder.position)
        .map(|laid| laid.places())
        .map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    let state = ctx.state;
    let has = |sprite: &str| state.declared.iter().any(|declared| declared == sprite);
    for (index, ((_, cell, at), place)) in cells.iter().zip(places).enumerate() {
        let unit = cell.as_ref().map(|cell| cell.as_ref().map(|key| state.units.get(key)));
        let slot = ctx.plans.get(at).cloned().unwrap_or(SlotPlan { state: if cell.is_some() { State::Filled } else { State::Empty }, view: None, shift: None, hint: Hint::Nothing });
        let item = format!("{path}:{index}");
        let layout = layout_window(entry, resources, viewport, |instance| {
            hide_by_name(instance, entry, "unit_icon_hq_remove");
            hide_by_name(instance, entry, "invisible_icon");
            match &unit {
                Some(Ok(Some(unit))) => match &unit.sprite {
                    Some(sprite) => {
                        hide_by_name(instance, entry, "name");
                        set_sprite_by_name(instance, entry, "unit_icon", sprite);
                        set_frame_by_name(instance, entry, "unit_icon", UNIT_ICON_FRAME);
                    }
                    None => {
                        set_text_by_name(instance, entry, "name", unit.name.clone().unwrap_or_default());
                        hide_by_name(instance, entry, "unit_icon");
                    }
                },
                Some(Err(key)) => {
                    set_text_by_name(instance, entry, "name", (*key).clone());
                    hide_by_name(instance, entry, "unit_icon");
                }
                _ => {
                    set_text_by_name(instance, entry, "name", String::new());
                    match slot.state {
                        State::Addable if has(NEW_SLOT) => {
                            hide_by_name(instance, entry, "unit_icon");
                            if let Some(icon) = find_direct(entry, "invisible_icon") {
                                let _ = instance.show(entry, icon);
                            }
                            set_sprite_by_name(instance, entry, "invisible_icon", NEW_SLOT);
                        }
                        State::Locked if has(LOCKED_SLOT) => set_sprite_by_name(instance, entry, "unit_icon", LOCKED_SLOT),
                        State::Blocked if has(BLOCKED_SLOT) => set_sprite_by_name(instance, entry, "unit_icon", if at.0 == edit::REGIMENTAL { LOCKED_SLOT } else { BLOCKED_SLOT }),
                        _ => hide_by_name(instance, entry, "unit_icon"),
                    }
                }
            }
        })?;
        let mut overrides = BTreeMap::new();
        let mut views = BTreeMap::new();
        let change = hint_text(ctx.localisation, slot.hint);
        if let (Some(Ok(Some(Unit { name: Ok(name), sprite: Some(_) }))), Some(icon)) = (&unit, find_direct(entry, "unit_icon")) {
            overrides.insert(icon.path.clone(), GameWindowTooltip { title: name.clone(), body: change, detail: None, missing: Vec::new() });
        }
        if slot.state == State::Unknown
            && let Some(background) = entry.path_named("Background")
        {
            overrides.insert(background.path.clone(), missing(if at.0 == edit::REGIMENTAL { NO_REGIMENTAL } else { ROW_LIMIT }));
        }
        if let Some(next) = &slot.view {
            for clicked in icon_paths(entry, &["unit_icon", "invisible_icon", "Background"]) {
                views.insert(clicked.to_owned(), next.clone());
                if let Some(shift) = &slot.shift {
                    plan.shift_views.insert(format!("{item}/{clicked}"), shift.clone());
                }
            }
        }
        match &unit {
            Some(Ok(Some(unit))) => {
                plan.text(&item, "Sub-unit", unit.name.clone());
                if unit.sprite.is_none() {
                    plan.warnings.push(format!("{item}: the sub-unit's icon is not in the installed interface or the recorded mods."));
                }
            }
            Some(Ok(None)) => plan.text(&item, "Sub-unit", Err("The sub-unit is not defined in the recorded mod stack".to_owned())),
            Some(Err(why)) => plan.text(&item, "Sub-unit", Err((*why).clone())),
            None => {}
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views,
            before_part: holder.before,
            parts: holder.place(place, &layout),
            regions: holder.place_regions(place, &layout.regions),
            diagnostics: layout.diagnostics,
            root_window: entry_name.to_owned(),
            path_prefix: format!("{item}/"),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

struct Choose<'a> {
    opened: &'a Opened,
    localisation: &'a Localisation,
    state: &'a Drawn,
    tag: &'a str,
    sheets: Option<&'a SubUnitSheets>,
}

fn short_name(localisation: &Localisation, tag: &str, key: &str) -> String {
    let own = (!tag.is_empty()).then(|| format!("{}_{key}_short", tag.to_ascii_uppercase()));
    own.into_iter().chain([format!("{key}_short")]).find(|candidate| localisation.get(candidate).is_some()).map_or_else(|| loc_or(localisation, key), |candidate| loc_or(localisation, &candidate))
}

fn signed(before: i64, after: i64, whole: bool) -> String {
    let show = |raw: i64| if whole { raw.to_string() } else { fixed5(raw) };
    let difference = after.wrapping_sub(before);
    let sign = if difference < 0 { "-" } else { "+" };
    format!("{} ({sign}{})", show(after), show(difference.wrapping_abs()))
}

fn choice_tooltip(choice: &Choice, title: String, choose: &Choose<'_>) -> GameWindowTooltip {
    let localisation = choose.localisation;
    let mut lines = Vec::new();
    if choice.current {
        lines.push(loc_or(localisation, "SELECTED_SUBUNIT"));
    }
    if !choice.clashes.is_empty() {
        lines.push(loc_or(localisation, "SUPPORT_COMPANY_FORBID_HEADER"));
        lines.extend(choice.clashes.iter().map(|key| short_name(localisation, choose.tag, key)));
    }
    for ((key, whole), pair) in [("DESIGNER_COMBATWIDTH", false), ("DESIGNER_MANPOWER", true), ("DESIGNER_TRAINING_TIME", true)].into_iter().zip(choice.totals) {
        if let Some((before, after)) = pair.filter(|(before, after)| before != after) {
            lines.push(format!("{}: {}", label(localisation, key), signed(before, after, whole)));
        }
    }
    let colour = cost_colour(choice, choose.opened).and_then(Result::err);
    let mut missing: Vec<String> = choice.unknown.iter().cloned().chain(choice.cost.clone().and_then(Result::err)).chain(colour).collect();
    match &choice.after {
        Ok(changed) => {
            for (key, shown, difference) in changed {
                let name = DIVISION.iter().find(|line| line.key == *key).map_or_else(|| (*key).to_owned(), |line| label(localisation, line.label_key));
                lines.push(format!("{name}: {shown} ({difference})"));
            }
        }
        Err(why) => missing.push(why.clone()),
    }
    GameWindowTooltip { title, body: (!lines.is_empty()).then(|| lines.join("\n")), detail: None, missing }
}

fn cost_colour(choice: &Choice, opened: &Opened) -> Option<Result<char, String>> {
    match (choice.entry, &choice.cost) {
        (Entry::Group(_), _) => None,
        _ if choice.current => None,
        (_, Some(Ok(cost))) => Some(cost::colour(*cost, &opened.total, &opened.funds)),
        _ => None,
    }
}

fn cost_text(localisation: &Localisation, choice: &Choice, filled: bool, colour: Option<char>) -> Option<String> {
    let (key, value) = match (choice.entry, &choice.cost) {
        (Entry::Group(_), _) => return Some(String::new()),
        (_, _) if choice.current => return Some(loc_or(localisation, "SELECTED_SUBUNIT")),
        (_, Some(Ok(cost))) => match choice.entry {
            Entry::Remove if *cost > 0 => ("DESIGNER_REMOVE_DESC", *cost),
            Entry::Remove => ("DESIGNER_REMOVE_NEGATIVE_DESC", cost.wrapping_neg()),
            _ if filled => ("DESIGNER_REPLACE_DESC", *cost),
            _ => ("DESIGNER_ADD_DESC", *cost),
        },
        _ => return None,
    };
    let (text, _) = localisation.localise_with_fallbacks(key.as_bytes(), &[("VALUE", Argument::Fixed5(value))]);
    let text = text.ok().map(|text| super::strip_markup(&text)).filter(|text| !text.is_empty()).unwrap_or_else(|| game_base::fixed5::format_fixed5(value, true, 5));
    Some(match colour {
        Some(colour) => format!("\u{a7}{colour}{text}\u{a7}!"),
        None => text,
    })
}

fn choices(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, choose: &Choose<'_>) -> Result<(), GameWindowError> {
    let opened = choose.opened;
    if let Some(picker) = find_direct(root, PICKER) {
        plan.cover(layout, &picker.path);
    }
    if let Some(why) = &opened.refused {
        plan.text(PICKER, "Sub-units", Err(why.clone()));
        return Ok(());
    }
    plan.text(PICKER, "Army experience", opened.total.as_ref().map(|&raw| game_base::fixed5::format_fixed5(raw, true, 5)).map_err(Clone::clone));
    let grid = find_direct(root, PICKER_GRID).ok_or_else(|| GameWindowError::refused(format!("Window '{WINDOW}' has no '{PICKER_GRID}'.")))?;
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the sub-units are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let (columns, page) = grid.grid().map_or((1, 1), |fields| {
        let columns = fields.max_slots[0].max(1) as usize;
        let page = (fields.size.size[1].value / fields.slot_size.size[1].value.max(1)).max(1) as usize;
        (columns, page)
    });
    let rows = opened.choices.len().div_ceil(columns);
    let area = find_direct(root, PICKER).and_then(|picker| layout.regions.iter().find(|region| region.path == picker.path)).map(|region| region.rect);
    let first = match area {
        Some(rect) => plan.scroll_steps(PICKER, rect, rows.saturating_sub(page), page),
        None => 0,
    };
    let shown: Vec<(usize, &Choice)> = opened.choices.iter().enumerate().skip(first * columns).take(page * columns).collect();
    let category = guis.template(CATEGORY_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(CATEGORY_ENTRY)))?;
    let subunit = guis.template(SUBUNIT_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(SUBUNIT_ENTRY)))?;
    let entry_of = |choice: &Choice| if matches!(choice.entry, Entry::Group(_)) { (category, CATEGORY_ENTRY) } else { (subunit, SUBUNIT_ENTRY) };
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let slots = shown.iter().map(|&(at, choice)| (entry_of(choice).0, [(at % columns) as i32, (at / columns - first) as i32]));
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, slots, holder.position).map(|laid| laid.places()).map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    let (localisation, state) = (choose.localisation, choose.state);
    let has = |sprite: &str| state.declared.iter().any(|declared| declared == sprite);
    let no_stat = loc_or(localisation, NO_STAT);
    for ((at, choice), place) in shown.into_iter().zip(places) {
        let (entry, entry_name) = entry_of(choice);
        let (name, sprite) = match choice.entry {
            Entry::Remove => (loc_or(localisation, "DESIGNER_REMOVE"), Some(REMOVE_ICON.to_owned()).filter(|sprite| has(sprite))),
            Entry::Group(unit) => {
                let group = &opened.listed[unit].group_key;
                (loc_or(localisation, &format!("group_{group}_title")), Some(format!("GFX_group_{group}_icon")).filter(|sprite| has(sprite)))
            }
            Entry::Unit(unit) => {
                let key = &opened.listed[unit].key;
                (short_name(localisation, choose.tag, key), state.units.get(key).and_then(|unit| unit.sprite.clone()))
            }
        };
        let flag = |word_name: &str| match choice.entry {
            Entry::Unit(unit) => choose.sheets.and_then(|sheets| word(sheets, &opened.listed[unit].key, word_name)).is_some_and(|value| value.eq_ignore_ascii_case("yes")),
            _ => false,
        };
        let paradrop = match choice.entry {
            Entry::Unit(unit) => choose.sheets.and_then(|sheets| sheets.subunit(&opened.listed[unit].key)).is_some_and(|unit| unit.can_be_parachuted == Ok(true)),
            _ => false,
        };
        let special = flag("special_forces");
        let colour = cost_colour(choice, opened).and_then(Result::ok);
        let cost = cost_text(localisation, choice, opened.picker.current.is_some(), colour).unwrap_or_else(|| no_stat.clone());
        let layout = layout_window(entry, resources, viewport, |instance| {
            set_text_by_name(instance, entry, "name", name.clone());
            set_text_by_name(instance, entry, "cost", cost.clone());
            match &sprite {
                Some(sprite) => set_sprite_by_name(instance, entry, "subunit_icon", sprite),
                None => hide_by_name(instance, entry, "subunit_icon"),
            }
            if !special {
                hide_by_name(instance, entry, "special_forces_icon");
            }
            if !paradrop {
                hide_by_name(instance, entry, "can_paradrop_icon");
            }
        })?;
        let item = format!("{PICKER}:{at}");
        plan.text(&item, "Option", Ok(name.clone()));
        let mut views = BTreeMap::new();
        let mut overrides = BTreeMap::new();
        let target = entry.path_named("Background").unwrap_or(entry);
        if let Some(next) = &choice.next {
            views.insert(target.path.clone(), next.clone());
        }
        if !matches!(choice.entry, Entry::Group(_)) {
            overrides.insert(target.path.clone(), choice_tooltip(choice, name, choose));
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views,
            before_part: holder.before,
            parts: holder.place(place, &layout),
            regions: holder.place_regions(place, &layout.regions),
            diagnostics: layout.diagnostics,
            root_window: entry_name.to_owned(),
            path_prefix: format!("{item}/"),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "one stats panel of the window and every fact it shows")]
fn stats_panel(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation, panel: &str, lines: &[DivisionStat], stats: &Stats) -> Result<(), GameWindowError> {
    let path = format!("{panel}/stats_grid");
    let grid = find_direct(root, &path).ok_or_else(|| GameWindowError::refused(format!("Window '{WINDOW}' has no '{path}'.")))?;
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the stats are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let entry = guis.template(STAT_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(STAT_ENTRY)))?;
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let rows = (0..lines.len()).map(|at| (entry, [0, i32::try_from(at).unwrap_or(i32::MAX)]));
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, rows, holder.position)
        .map(|laid| laid.places())
        .map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    let no_stat = loc_or(localisation, NO_STAT);
    for (index, (line, place)) in lines.iter().zip(places).enumerate() {
        let name = label(localisation, line.label_key);
        let shown_value = value(line, stats);
        let item = format!("{panel}:{index}");
        let layout = layout_window(entry, resources, viewport, |instance| {
            set_text_by_name(instance, entry, "label", name.clone());
            set_text_by_name(instance, entry, "count", shown_value.clone().unwrap_or_else(|_| no_stat.clone()));
        })?;
        plan.text(&item, &name, shown_value.clone());
        let mut overrides = BTreeMap::new();
        if let (Err(why), Some(count)) = (&shown_value, find_direct(entry, "count")) {
            overrides.insert(count.path.clone(), missing(why));
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views: Default::default(),
            before_part: holder.before,
            parts: holder.place(place, &layout),
            regions: holder.place_regions(place, &layout.regions),
            diagnostics: layout.diagnostics,
            root_window: STAT_ENTRY.to_owned(),
            path_prefix: format!("{item}/"),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(columns: i32, rows: i32, filled: &[usize]) -> Grid {
        let cells = (0..usize::try_from(columns * rows).unwrap()).map(|at| filled.contains(&at).then(|| Ok(format!("unit{at}")))).collect();
        Grid { columns, rows, cells }
    }

    #[test]
    fn a_grid_lays_out_every_recorded_slot_column_by_column_at_the_size_the_layout_records() {
        let wide = placed(&grid(5, 3, &[0, 4]), LINE);
        assert_eq!(wide.len(), 15, "a 5 \u{d7} 3 grid draws fifteen slots, never a fixed 5 \u{d7} 5");
        assert_eq!(wide[0], ([0, 0], Some(Ok("unit0".to_owned())), (LINE, 0, 0)));
        assert_eq!(wide[4], ([1, 1], Some(Ok("unit4".to_owned())), (LINE, 1, 1)), "cells are held column by column");
        assert_eq!(wide[1].1, None, "an empty slot stays empty");
        let column = placed(&grid(1, 4, &[0]), SUPPORT);
        assert_eq!(column.iter().map(|(slot, _, _)| *slot).collect::<Vec<_>>(), [[0, 0], [0, 1], [0, 2], [0, 3]], "a one-column support grid stays a column");
        let (lead, rest) = regiments_split(&grid(1, 4, &[0, 1, 2]), true);
        assert_eq!(lead, vec![([0, 0], Some(Ok("unit0".to_owned())), (LINE, 0, 0))], "an army headquarters leads with its first battalion");
        assert_eq!(rest.iter().map(|(slot, _, at)| (*slot, *at)).collect::<Vec<_>>(), [([0, 0], (LINE, 0, 1)), ([1, 0], (LINE, 0, 2)), ([2, 0], (LINE, 0, 3))], "and lays the others out in a row, each keeping its own slot");
    }

    struct Defs;

    impl dataset::definitions::DefinitionSource for Defs {
        fn equipment_stat(&self, index: u32) -> Result<Option<dataset::definitions::EquipmentStat>, String> {
            let label = template_stats::stat_labels().find_map(|(id, label)| (id == index as usize).then_some(label));
            Ok(label.map(|label| dataset::definitions::EquipmentStat { keyword: label.to_owned(), label_key: label.to_owned(), higher_is_better: false }))
        }

        fn define_fixed5(&self, _: &str, _: &str) -> Result<i64, String> {
            Ok(0)
        }

        fn unit_category_mask(&self, _: &str) -> Result<Option<u64>, String> {
            Ok(Some(4))
        }

        fn equipment_rank(&self, query: &dataset::definitions::EquipmentRankQuery<'_>) -> Result<Option<dataset::definitions::EquipmentRank>, String> {
            Ok((query.equipment == "zq_rifle").then(|| dataset::definitions::EquipmentRank { depth: 1, modular: false, failures: Vec::new() }))
        }

        fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> {
            Ok(None)
        }

        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> {
            Ok(None)
        }

        fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> {
            Ok(None)
        }

        fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
            Ok(None)
        }

        fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
            Ok(None)
        }

        fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
            Ok(None)
        }

        fn digest(&self, _: &mut dataset::definitions::Hasher) {}
    }

    fn composed_entries(open: &Opened) -> Vec<(BTreeMap<String, String>, BTreeMap<String, GameWindowTooltip>)> {
        content_reader_script::test_game::enter();
        let guis = crate::load_native_guis_from_bytes(
            "interface/synthetic_designer.gui",
            br#"guiTypes = {
                containerWindowType = {
                    name = "countrydivisiondesignerview"
                    size = { width = 600 height = 400 }
                    containerWindowType = {
                        name = "designerregimentswindow"
                        size = { width = 260 height = 300 }
                        gridBoxType = {
                            name = "designer_regiments_grid"
                            position = { x = 0 y = 0 }
                            size = { width = 250 height = 264 }
                            slotsize = { width = 250 height = 66 }
                            max_slots_horizontal = 1
                        }
                    }
                }
                containerWindowType = {
                    name = "designer_subunit_category_entry"
                    size = { width = 250 height = 66 }
                    background = { name = "Background" spriteType = "GFX_even" }
                    instantTextBoxType = { name = "name" font = "Main_14" maxWidth = 160 maxHeight = 20 }
                }
                containerWindowType = {
                    name = "designer_subunit_entry"
                    size = { width = 250 height = 66 }
                    background = { name = "Background" spriteType = "GFX_even" }
                    iconType = { name = "subunit_icon" spriteType = "GFX_even" alwaystransparent = yes }
                    instantTextBoxType = { name = "name" font = "Main_14" maxWidth = 160 maxHeight = 20 }
                    instantTextBoxType = { name = "cost" position = { x = 0 y = 40 } font = "Main_14" maxWidth = 160 maxHeight = 20 }
                }
            }"#,
        )
        .unwrap();
        let root = guis.template(WINDOW).unwrap();
        let resources = viewer_native_gui::test_support::gui::fixture();
        let laid = layout_window(root, &resources, DEFAULT_VIEWPORT.map(|value| value as i32), |_| {}).unwrap();
        let localisation: Localisation = [("DESIGNER_REMOVE".to_owned(), "Remove".to_owned())].into_iter().collect();
        let drawn = Drawn { units: BTreeMap::new(), template_sprite: String::new(), declared: Vec::new() };
        let choose = Choose { opened: open, localisation: &localisation, state: &drawn, tag: "", sheets: None };
        let mut plan = ComposedPlan::default();
        choices(&mut plan, &laid, root, &guis, &resources, &choose).unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        plan.sub_windows.into_iter().filter(|sub| sub.root_window == SUBUNIT_ENTRY).map(|sub| (sub.views, sub.tooltip_overrides)).collect()
    }

    #[test]
    fn a_slot_opens_the_country_s_own_battalions_of_its_column_and_a_pick_changes_the_composed_stats() {
        use replay_data::rows::{
            ArchetypeWeight, AvailableEquipmentVariantRow, CountryLinkRow, LocalSubunitRequirement, SimulationFeatureRow, SubunitDesign, SubunitDesignRow, SubunitListing, TemplateCell, VariantDefinitionRow, VariantDesignState, VariantStatEntry, VariantStatsRow,
        };
        const OWN: u32 = 100;
        const KIT: u32 = 30;
        let block = |own: &[(usize, i64)]| {
            let mut stats = vec![0; VariantStatsRow::BASE_STAT_COUNT];
            for &(index, value) in own {
                stats[index] = value;
            }
            stats
        };
        let design = |token: u32, amount, own: &[(usize, i64)], ordinal| SubunitDesignRow {
            scope: OWN,
            token,
            design: SubunitDesign {
                stats: block(own),
                combat_width: 200_000,
                group: 20,
                affects_speed: 1,
                requirements: vec![LocalSubunitRequirement { archetype_token: KIT, amount_raw: amount }],
                fill_weights: vec![ArchetypeWeight { archetype_token: KIT, weight_raw: 100_000 }],
                ..SubunitDesign::default()
            },
            listing: Recorded::Value(SubunitListing { ordinal, unlocked: true, module_needs: Vec::new() }),
            cost_modifier: Recorded::Value(0x300 + token - 7),
        };
        let designs = [design(7, 10_000_000, &[(0x3c, 6_000_000)], 0), design(8, 5_000_000, &[(0x04, 500_000)], 1)];
        let handle = (1_u64 << 32) | 7;
        let stat_cache = vec![VariantStatEntry { index: 0x04, value: 300_000 }];
        let variants = [VariantDefinitionRow { id: handle, equipment_token: 31, archetype_token: KIT, creator_link: OWN, design: Recorded::Value(VariantDesignState { stat_cache, ..VariantDesignState::default() }), ..Default::default() }];
        let lanes = [VariantStatsRow { variant: handle, values: [Some(0); 10], ..Default::default() }];
        let rosters = [AvailableEquipmentVariantRow { country: OWN, roster_kind: 0, ordinal: 0, variant: handle }, AvailableEquipmentVariantRow { country: OWN, roster_kind: 2, ordinal: 0, variant: handle }];
        let features = [SimulationFeatureRow::default()];
        let literal = |token, text: &str| LexicalTokenRow { token, literal: text.as_bytes().to_vec() };
        let lexical = [literal(7, "infantry"), literal(8, "artillery"), literal(20, "infantry_group"), literal(KIT, "zq_kit"), literal(31, "zq_rifle")];
        let links = [CountryLinkRow { id: OWN, canonical_slot: 0 }];
        let rows = Rows { designs: &designs, variants: &variants, lanes: &lanes, upgrades: &[], modules: &[], rosters: &rosters, features: &features, lexical: &lexical, links: &links };
        let mut cells = vec![TemplateCell::default(); 25];
        for cell in &mut cells[..3] {
            *cell = TemplateCell { token: 7, local: 1, occupied: true };
        }
        let recorded = TemplateLayout {
            regiments: TemplateGrid { columns: 5, rows: 5, cells },
            support: TemplateGrid { columns: 1, rows: 5, cells: vec![TemplateCell::default(); 5] },
            regimental_support: TemplateGrid { columns: 5, rows: 1, cells: vec![TemplateCell::default(); 5] },
        };
        let raw = Raw { layout: Ok(recorded.clone()), subunits: template_stats::grouped(&recorded), scope: OWN, owner: OWN, excluded: Vec::new(), locked: false, manpower: None, training: None };
        let framed = Framed::new(Arc::new(Definitions::with_source(Arc::new(Defs))), rows);
        let listed = picker::listing(framed.rows(), OWN, 4, true, |token| framed.literal(token));
        let modifiers = [
            DesignCountryModifierRow { country: OWN, modifier: DesignCountryModifierRow::BRIGADE_HEIGHT, value: Some(0), failure: 0 },
            DesignCountryModifierRow { country: OWN, modifier: 0x300, value: Some(-5_000), failure: 0 },
        ];
        let country = Country { id: OWN, modifiers: Ok(&modifiers[..]) };
        assert_eq!(brigade_limits(&recorded, Some(4), Some(5), &country, Ok(())), [4, 4], "a recorded brigade height of zero keeps the fifth row shut");
        let limits = Limits { editable: true, hq: false, brigade_rows: edit::brigade_rows(&recorded, 4, 5), regimental: Some(vec![3]) };
        let prices = Ok(cost::Defines { change: 500_000, group: 2_500_000, support: 1_000_000, regimental: 50_000 });
        let mut editing = Editing {
            framed,
            raw: &raw,
            recorded: &recorded,
            recorded_local: vec![7],
            listed,
            limits,
            tag: String::new(),
            sheets: None,
            content: [Err(CONTENT_MANPOWER.to_owned()), Err(CONTENT_TRAINING.to_owned())],
            country,
            prices,
            funds: Ok(480_000),
        };
        let base = editing.figures(&recorded, &[]).expect("the recorded template computes");
        let edit = Edit::default().opened((LINE, 0, 3), None);
        let open = opened(&edit, &mut editing, &edit.layout(&recorded), Some(&base)).expect("the slot's picker is open");
        let keys: Vec<&str> = open.choices.iter().map(|choice| match choice.entry {
            Entry::Unit(at) => open.listed[at].key.as_str(),
            Entry::Group(_) => "group",
            Entry::Remove => "remove",
        }).collect();
        assert_eq!(keys, ["infantry", "artillery"], "an empty slot under a column of infantry lists the column's group from the country's own list, with nothing to remove");
        let artillery = &open.choices[1];
        assert_eq!(artillery.totals[0], Some((600_000, 800_000)), "the tooltip names the combat width the pick makes");
        assert_eq!(
            (open.choices[0].cost.clone(), artillery.cost.clone(), open.total.clone()),
            (Some(Ok(475_000)), Some(Ok(500_000)), Ok(0)),
            "each pick shows the army experience it adds, scaled by the country's factor for that sub-unit, a zero factor implied by the recorded brigade height"
        );
        let localisation: Localisation = [("DESIGNER_ADD_DESC".to_owned(), "Add: $VALUE|0$".to_owned())].into_iter().collect();
        let added = cost_text(&localisation, artillery, false, None).unwrap();
        assert!(added.starts_with("Add: ") && added.contains('5'), "an empty slot's entry reads the game's add line: {added}");
        assert_eq!(
            (cost_colour(&open.choices[0], &open), cost_colour(artillery, &open)),
            (Some(Ok('G')), Some(Ok('R'))),
            "a pick the country's 4.8 army experience covers is green and one it does not is red"
        );
        assert_eq!(cost_text(&localisation, artillery, false, Some('R')), Some(format!("\u{a7}R{added}\u{a7}!")), "the cost is drawn in the game's colour");
        let unknown = Opened { funds: Err(DAILY_EXPERIENCE.to_owned()), ..open.clone() };
        assert_eq!(cost_colour(artillery, &unknown), Some(Err(DAILY_EXPERIENCE.to_owned())), "experience not read at this hour leaves the colour undecided, saying why");
        let changed = artillery.after.as_ref().expect("the pick computes");
        let attack = changed.iter().find(|(key, _, _)| *key == "soft-attack").expect("the pick changes soft attack");
        let next = Edit::of(artillery.next.as_deref()).unwrap();
        assert_eq!((next.changes.clone(), next.open), (vec![((LINE, 0, 3), Some((8, 1)))], None), "a pick changes the slot and closes the picker");
        let layout = next.layout(&recorded);
        let (stats, figures) = edited_stats(&mut editing, &next, &layout, &Ok(()));
        assert_eq!(stats.get("soft-attack"), Ok(attack.1.clone()), "the window shows the edited template's stats, the figure its tooltip promised");
        assert_ne!(stats.get("soft-attack"), base.shown().into_iter().find(|(key, _)| key == "soft-attack").unwrap().1);
        assert_eq!(stats.width, Ok("8".to_owned()));
        assert_eq!(stats.manpower, Err(CONTENT_MANPOWER.to_owned()), "a figure the recording cannot give an edited template stays not recorded, with the reason");
        assert!(figures.is_some());
        let shown = composed_entries(&open);
        assert_eq!(shown.len(), 2, "one entry per choice");
        for (views, tooltips) in shown {
            assert_eq!((views.len(), tooltips.len()), (1, 1), "each entry acts through one region, so keyboard focus stops on it once");
            assert_eq!(views.keys().next(), tooltips.keys().next(), "the region that acts carries the entry's hover");
        }
        let plans = slot_plans(&Edit::default(), Some(&editing), &recorded);
        assert!(plans[&(edit::REGIMENTAL, 0, 0)].view.is_some(), "a column of three battalions opens a regimental support slot");
        assert_eq!((plans[&(edit::REGIMENTAL, 1, 0)].state, plans[&(edit::REGIMENTAL, 1, 0)].view.as_deref()), (State::Blocked, None), "an empty column's regimental support slot is blocked");
        let changes = |view: Option<&str>| Edit::of(view).unwrap().changes;
        let first = &plans[&(LINE, 0, 0)];
        assert_eq!((changes(first.shift.as_deref()), first.hint), (vec![((LINE, 0, 0), None)], Hint::Change), "Shift+Click on a filled slot removes it, and its hover says so");
        assert_eq!(Edit::of(first.view.as_deref()).unwrap().open, Some(((LINE, 0, 0), None)), "a click opens its picker");
        assert_eq!(changes(plans[&(LINE, 0, 3)].shift.as_deref()), vec![((LINE, 0, 3), Some((7, 1)))], "Shift+Click on the slot below a column copies the battalion above it");
        assert_eq!(changes(plans[&(LINE, 1, 0)].shift.as_deref()), vec![((LINE, 1, 0), Some((7, 1)))], "and on a new column the first battalion of the column to its left");
        editing.limits.hq = true;
        let headquarters = slot_plans(&Edit::default(), Some(&editing), &recorded);
        assert!(headquarters[&(LINE, 0, 0)].view.is_some() && headquarters[&(LINE, 0, 3)].view.is_some(), "an army headquarters template is edited as the game edits it");
        let below_lead = &headquarters[&(LINE, 0, 1)];
        assert_eq!((changes(below_lead.view.as_deref()), below_lead.shift.clone(), below_lead.hint), (vec![((LINE, 0, 1), None)], None, Hint::HqRemove), "a click on an army headquarters' battalion after its first removes it");
        assert_eq!(changes(headquarters[&(LINE, 0, 3)].view.as_deref()), vec![((LINE, 0, 3), Some((7, 1)))], "and a click on its next empty slot copies the battalion before it");
        editing.limits.hq = false;
        editing.limits.editable = false;
        let locked = slot_plans(&Edit::default(), Some(&editing), &recorded);
        assert!(locked.values().all(|plan| plan.view.is_none() && plan.shift.is_none()), "a locked template's slots do nothing, as the game ignores a click on them");
        editing.limits.editable = true;
        let unrecorded = Edit::default().opened((LINE, 0, 3), None);
        editing.listed = Err(picker::NO_LIST.to_owned());
        let refused = opened(&unrecorded, &mut editing, &unrecorded.layout(&recorded), Some(&base)).unwrap();
        assert_eq!((refused.choices.len(), refused.refused.as_deref()), (0, Some(picker::NO_LIST)), "a country whose own list is not recorded opens an empty picker that says why");
    }

    #[test]
    fn the_fifth_battalion_row_and_edit_cost_factors_follow_the_country_s_recorded_modifiers() {
        const OWN: u32 = 100;
        let row = |country, modifier, value: Option<i64>| DesignCountryModifierRow { country, modifier, value, failure: if value.is_some() { 0 } else { 2 } };
        let rows = [row(OWN, 0x10, Some(30_000)), row(OWN, DesignCountryModifierRow::BRIGADE_HEIGHT, Some(150_000)), row(OWN, 0x300, None)];
        let country = Country { id: OWN, modifiers: Ok(&rows[..]) };
        assert_eq!(country.modifier(0x10, true, EDIT_COST), Ok(30_000));
        assert_eq!(country.modifier(0x301, true, EDIT_COST), Ok(0), "a sub-unit factor the collector left out beside a recorded brigade height is zero");
        assert_eq!(country.modifier(0x301, false, EDIT_COST), Err(EDIT_COST.to_owned()));
        assert!(country.modifier(0x300, true, EDIT_COST).unwrap_err().contains("not readable"), "a failed read is never zero");
        let other = Country { id: OWN + 1, modifiers: Ok(&rows[..]) };
        assert_eq!(other.modifier(0x301, true, EDIT_COST), Err(EDIT_COST.to_owned()), "without the country's brigade height row nothing is implied");
        let older = Country { id: OWN, modifiers: Err("table absent".to_owned()) };
        assert!(older.modifier(0x10, true, EDIT_COST).unwrap_err().starts_with(EDIT_COST), "an older recording names the fact it lacks");
        assert_eq!(brigade_height(150_000, 4, 5), 5, "MIN_DIVISION_BRIGADE_HEIGHT plus the whole part of the modifier");
        assert_eq!(brigade_height(-50_000, 4, 5), 4, "rounded down, never below the least");
        assert_eq!(brigade_height(900_000, 4, 5), 5, "never above MAX_DIVISION_BRIGADE_HEIGHT");
        let mut cells = vec![TemplateCell::default(); 25];
        for cell in &mut cells[..3] {
            *cell = TemplateCell { token: 7, local: 1, occupied: true };
        }
        let recorded = TemplateLayout {
            regiments: TemplateGrid { columns: 5, rows: 5, cells },
            support: TemplateGrid { columns: 1, rows: 5, cells: vec![TemplateCell::default(); 5] },
            regimental_support: TemplateGrid { columns: 5, rows: 1, cells: vec![TemplateCell::default(); 5] },
        };
        assert_eq!(brigade_limits(&recorded, Some(4), Some(5), &country, Ok(())), [5, 5], "a recorded modifier settles the fifth row");
        assert_eq!(brigade_limits(&recorded, Some(4), Some(5), &older, Ok(())), [4, 5], "an older recording leaves it unknown, as before");
        assert_eq!(brigade_limits(&recorded, None, Some(5), &country, Ok(())), [5, 5], "without the least define the grid's own rows stand in, as before");
        assert_eq!(
            brigade_limits(&recorded, Some(4), Some(5), &country, Err("division brigade height refused".to_owned())),
            [4, 5],
            "a recording whose modifier 0x264 names another modifier than this build's leaves the row unknown"
        );
        let limits = Limits { editable: true, hq: false, brigade_rows: brigade_limits(&recorded, Some(4), Some(5), &older, Ok(())), regimental: None };
        assert_eq!(edit::state(&recorded, LINE, 0, 4, &limits), State::Unknown, "and the slot says why");
        let limits = Limits { brigade_rows: brigade_limits(&recorded, Some(4), Some(5), &country, Ok(())), ..limits };
        assert_eq!(edit::state(&recorded, LINE, 0, 3, &limits), State::Addable);
        assert_eq!(edit::state(&recorded, LINE, 0, 4, &limits), State::Locked, "a fifth row the country may field is open once the fourth is filled");
    }

    #[test]
    fn an_army_headquarters_deploys_in_the_days_its_manpower_sets() {
        let days = |manpower| native_deploy_days(30, 5, 1_000_000_000, 100_000, manpower);
        assert_eq!(days(20_000), Ok(60), "UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY scaled by manpower over the reference manpower to the exponent, rounded");
        assert_eq!(days(1_000), Ok(5), "never below UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY_MIN");
        assert_eq!(days(0), Ok(30), "a template without manpower takes the plain cooldown");
        assert_eq!(native_deploy_days(0, 5, 1_000_000_000, 100_000, 20_000), Ok(0), "no cooldown, no deployment time");
    }

    #[test]
    fn stats_from_the_table_are_shown_only_at_the_hour_the_table_read_them() {
        let shown = Shown { template: 7, hour: 10, stats: vec![("soft-attack".to_owned(), Ok("13.8".to_owned())), ("hp".to_owned(), Err("not recorded".to_owned()))] };
        let template = Template { name: Ok(String::new()), hq: false, priority: None, custom_icon: -1, unit: String::new(), grids: Err(String::new()), width: Ok("18.5".to_owned()), manpower: Ok("10000".to_owned()), training: Err("not read".to_owned()), command_power: Ok(5_000_000) };
        let at = Stats::recorded(&shown, 10, &template);
        assert_eq!(at.get("soft-attack"), Ok("13.8".to_owned()));
        assert_eq!(at.get("hp"), Err("not recorded".to_owned()), "a stat the table could not read keeps its reason");
        assert!(Stats::recorded(&shown, 11, &template).get("soft-attack").is_err(), "a window following playback never shows another hour's stats as its own");
        assert!(at.get("armor").is_err(), "a stat the table did not send is not recorded, never zero");
        assert_eq!((at.width, at.manpower), (Ok("18.5".to_owned()), Ok("10000".to_owned())), "the template's own recorded figures");
        assert_eq!(at.command_power, Ok("50".to_owned()), "an army headquarters' recorded command power cost, trimmed as the game prints it");
    }
}
