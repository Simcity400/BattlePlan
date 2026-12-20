pub(crate) mod cost;
mod edit;
mod equipment;
mod picker;
mod select;
use super::designer_preview as preview;

use viewer_foundation::tables::whole_rows;
use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, GameWindowRender, GameWindowTooltip, Made, Modifiers, Prepared, Service, Wanted,
    compose::{collect_template_assets, disable_by_name, find_direct, hide_by_name, set_frame_by_name, set_sprite_by_name, set_text_by_name, spell},
    equipment_designer::{self, cached_naming_groups, cached_resource_db, loc_or, localised_stat, witnessed_rows, witnessed_single_key},
    facts::{Art, Facts, Reads, View, Window, request_of},
    layout_window, missing_window_refusal,
};
use content_reader_gui::gui::native::{self, Element};
use content_reader_key_names::{equipment::Database as EquipmentDatabase, resources::Resources as ResourceDatabase, unit_leader::needs::counter_sprites};
use content_reader_localisation::localisation::{Argument, Localisation, plain_text};
use dashboard_text::{
    catalogue::CachedResult,
    subunit_requirements::{Content as SubUnitSheets, Definition, Sheet, Sources},
};
use dataset::definitions::Definitions;
use edit::{Edit, LINE, Limits, Menu, SUPPORT, State};
use game_base::designer_panels::{DIVISION, DivisionSource, DivisionStat, Panel};
use native_land::template_stats::{self, Figures, Framed, Ranged, Rows};
use picker::{Entry, Know, Listed, Picker, Rules};
use replay_data::rows::{DesignCountryModifierRow, LexicalTokenRow, Recorded, SubunitDesignRow, TableId, TemplateCell, TemplateGrid, TemplateLayout, TemplateSettings, TemplateSubunit, tables};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::{Arc, atomic::AtomicBool},
};
use viewer_native_gui::{
    native_gui::{self, Assets, Layout, Resources, lifecycle::Instance},
    native_text::{COLOR, ICON},
};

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
const ADJUSTER_ENTRY: &str = "designer_adjuster_entry";
const ADJUSTER_PANEL: &str = "info/adjuster_stats";
const ADJUSTER_GRID: &str = "info/adjuster_stats/stats_grid";
const FIXED_ADJUSTERS: [&str; 5] = ["night", "fort", "river", "amphibious", "snow"];
const ADJUSTED: [(&str, &str); 3] = [("MOVEMENT", "movement"), ("ATTACK", "attack"), ("DEFENCE", "defense")];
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
    TableId::CountryAppearance,
    TableId::ReservedCountryNaming,
    TableId::PoliticalParties,
    TableId::Politics,
    TableId::Factions,
    TableId::FactionMembers,
    TableId::States,
    TableId::CompletedFocuses,
    TableId::LogisticsEquipment,
    TableId::EquipmentAvailability,
    TableId::CountryExperience,
    TableId::LendLeaseAgreements,
    TableId::DesignCountryModifiers,
    TableId::ModifierDefinitions,
    TableId::Divisions,
    TableId::StockByVariant,
    TableId::CountryLocalSubunits,
    TableId::UnitLeaders,
    TableId::OrdersGroups,
    TableId::OrdersGroupCounterInputs,
];
const NEW_SLOT: &str = "GFX_new_regiment_slot";
const LOCKED_SLOT: &str = "GFX_locked_icon";
const BLOCKED_SLOT: &str = "GFX_blocked_icon";
const REMOVE_ICON: &str = "GFX_remove_icon";
const CHANGE: &str = "DESIGNER_CHANGE";
const CHANGE_REMOVE: &str = "DESIGNER_CHANGE_REMOVE";
const HQ_REMOVE: &str = "DESIGNER_HQ_REMOVE";
const REMOVE_REGIMENT: &str = "DESIGNER_REMOVE_REGIMENT";
const ADD: &str = "DESIGNER_ADD";
const ADD_COPY_ABOVE: &str = "DESIGNER_ADD_COPY_ABOVE";
const ADD_FILL_REGIMENT: &str = "DESIGNER_ADD_FILL_REGIMENT";
const ADD_FILL_FROM_PICK: &str = "DESIGNER_ADD_FILL_REGIMENT_FROM_PICK";
const ADD_COPY_LEFT: &str = "DESIGNER_ADD_COPY_LEFT_REGIMENT";
const ADD_FILL_FROM_LEFT: &str = "DESIGNER_ADD_FILL_REGIMENT_FROM_LEFT";
const HQ_ADD_COPY_ABOVE: &str = "DESIGNER_HQ_ADD_COPY_ABOVE";
const DUPLICATE_TO_MODIFY: &str = "DESIGNER_DUPLICATE_TO_MODIFY";
const BLOCKED: &str = "DESIGNER_BLOCKED";
const BLOCKED_REGIMENTAL: &str = "DESIGNER_BLOCKED_REGIMENTAL_SUPPORT";
const BLOCKED_BY_BATTALIONS: &str = "DESIGNER_BLOCKED_BY_REGIMENT_BATTALIONS";
const BLOCKED_BY_TECH: &str = "DESIGNER_BLOCKED_BY_TECH";
const BLOCKED_NOT_HANDLED: &str = "DESIGNER_BLOCKED_BY_NOT_HANDLED";
const NO_DOCTRINE_SOURCES: &str = "What would open this battalion row is listed from the recorded mod stack's doctrines that raise the country's division brigade height modifier";
const EQUIPMENT_CHANGE: &str = "DESIGNER_EQUIPMENT_CHANGE";
const DEPLOY_DAYS: &str = "HQ_TEMPLATE_DEPLOY_DAYS_SHORT";
const CONTENT_COMMAND_POWER: &str = "The recorded mod stack's sub-units' deployment costs do not add up to this army headquarters' recorded command power cost, so an edited one's is left blank";
const NO_EDIT_COMMAND_POWER: &str = "An edited army headquarters' command power cost is the sum of its sub-units' deployment costs, which is not calculated while the template cannot be edited";
const NO_TERRAIN: &str = "The recorded mod stack's terrain types are not readable, so only the night, fort, river, amphibious and snow adjusters are drawn";
const COUNTRY_BONUSES: &str = "The template's terrain adjusters are its sub-units' own from the recorded mod stack, without the bonuses a country's technologies add to its own sub-units' adjusters, so a country with such bonuses has other figures in the game";
const RESOURCE_LINE: &str = "production_resources";
const NO_RESOURCES: &str = "The strategic resources a template's equipment needs are read from the recorded mod stack's equipment and resource definitions";
const NO_RECORDED_ADJUSTERS: &str = "The recording does not hold the country's own sub-unit adjusters, which carry its technology bonuses";
const NO_PRIORITY_COUNT: &str = "How many priority buttons the window holds is set by NCountry REINFORCEMENT_DIVISION_PRIORITY_COUNT, which the recording's definitions do not give";
const NO_DIVISIONS: &str = "How many divisions use this template is read from the recorded divisions, which are not complete at this hour";
const NO_STOCKPILE: &str = "The country's stock of this equipment is read from the recorded stockpile by design, which is not complete at this hour";
const NO_DEPLOY_DEFINES: &str = "The deployment time is set by NMilitary UNIT_LEADER_MODIFIER_COOLDOWN_ON_DEPLOY, _MIN, _REFERENCE_MANPOWER and _MANPOWER_EXPONENT, which the recording's definitions do not give";
const NO_DEFINITIONS: &str = "The recording's definitions are not open, so the template cannot be edited";
const NO_RULES: &str = "Which sub-units a slot takes is read from the recorded mod stack's sub-unit definitions, which are not readable";
const NO_REGIMENTAL: &str = "How many regimental support rows a column opens is set by NMilitary REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS, which the recording's definitions do not give";
const ROW_LIMIT: &str = "Whether this country may field a fifth battalion row depends on the country's division brigade height modifier (modifier 0x264 of its modifier accumulator) and NMilitary MIN_ and MAX_DIVISION_BRIGADE_HEIGHT, which the recording does not hold for this country at this hour";
const NOT_GROUPED: &str = "The template's recorded sub-units do not follow from its recorded layout, so an edit of it is not calculated";
const EDIT_COST: &str = "The army experience an edit costs scales each sub-unit's change by the country's design cost modifier named by that sub-unit, which the recording does not hold for this country at this hour";
const NO_COST_KEY: &str = "The army experience an edit costs scales each sub-unit's change by the country modifier the sub-unit names, and the recording predates that name";
const NO_EXPERIENCE: &str = "Whether the country can afford a change is read against its army experience, which the recording does not hold for this country at this hour";
const NO_COST_DEFINES: &str = "The army experience an edit costs is set by NMilitary BASE_DIVISION_BRIGADE_CHANGE_COST, BASE_DIVISION_BRIGADE_GROUP_COST, BASE_DIVISION_SUPPORT_SLOT_COST and REGIMENTAL_SUPPORT_SLOT_COST_MULTIPLIER, which the recording's definitions do not give";
const CONTENT_MANPOWER: &str = "The recorded mod stack's sub-units do not add up to this template's recorded manpower, so an edited template's manpower is left blank";
const CONTENT_TRAINING: &str = "The recorded mod stack's sub-units do not give this template's recorded training time, so an edited template's training time is left blank";
const SAVE_BUTTON: &str = "save_button";
const NO_HQ_COMMAND_POWER: &str = "Saving an army headquarters costs or refunds, for each of the country's armies deploying it, the difference between its command power cost and what that army paid, so the game's label for it is not chosen";
const ARMY_LEADER: u8 = 1;
const PRIORITY_ICON: &str = "GFX_division_priority_icon_strip";
const NO_STAT: &str = "DESIGNER_NO_STAT";
const UNIT_ICON_FRAME: i32 = 1;
const NOT_READ: &str = "The template's composition was not read at this hour";
const NO_SETTINGS: &str = "The template's settings were not read at this hour";
const NO_WIDTH: &str = "The template's base combat width was not recorded at this hour";
const HIDDEN: [&str; 5] = [
    "select_model",
    "colonial_force_flag",
    "colonial_force_flag_frame",
    "division_names/expanded_window",
    "non_hq_view/equipment_warning",
];
const HQ_HIDDEN: [&str; 5] = ["division_title", "division_composition_label", "combat_width_view", "hq_view/equipment_warning", "division_names"];
const DEPLOY_COST: &str = "hq_view/deploy_cost_container/hq_deploy_cost";
const DEPLOY_TIME: &str = "hq_view/deploy_time_container/hq_deploy_time";
const HEADLINE: [(&str, &str); 4] = [("hardness_stat/stat_text", "hardness"), ("org_stat/stat_text", "organisation"), ("strength_stat/stat_text", "hp"), ("speed_stat/stat_text", "speed")];

const PRODUCTION_LINE: &str = "production_value";
const PRODUCTION_SINGLE: &str = "DIVISION_PRODUCTION_COST_SINGLE_VAL";
const PRODUCTION_RANGE: &str = "DIVISION_PRODUCTION_COST_VAL";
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
    model: Option<String>,
    model_category: Option<u64>,
    names_group: Option<String>,
    niche: Option<i32>,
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
    allowances: Option<[bool; 2]>,
    locked: bool,
    manpower: Option<i32>,
    training: Option<i32>,
    command_power: Option<i64>,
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
        model: row.as_ref().ok().filter(|row| row.model_unreadable == 0).and_then(|row| std::str::from_utf8(&row.model_entity).ok()).map(str::to_owned),
        model_category: row.as_ref().ok().and_then(|row| row.model_category),
        names_group: settings.as_ref().ok().and_then(|s| s.names_group.as_deref()).and_then(|name| std::str::from_utf8(name).ok()).filter(|name| !name.is_empty()).map(str::to_owned),
        niche: settings.as_ref().ok().map(|s| i32::from(s.equipment_niche as i8)),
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
        allowances: settings.as_ref().ok().map(|s| [s.allow_new_equipment != 0, s.allow_foreign_equipment != 0]),
        locked: settings.as_ref().is_ok_and(|settings| settings.locked != 0),
        manpower: settings.as_ref().ok().map(|settings| settings.total_manpower),
        training: settings.as_ref().ok().map(|settings| settings.training_time),
        command_power: settings.as_ref().ok().map(|settings| settings.command_power_cost),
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
    gear_icons: BTreeMap<u64, content_art::equipment_icon::Icon>,
    choices: select::Choices,
    units: BTreeMap<String, Unit>,
    template_sprite: String,
    names_group: Option<String>,
    roles: Option<Roles>,
    declared: Vec<String>,
}

struct Roles {
    paradrop: Option<bool>,
    special: bool,
    armor: Option<bool>,
}

fn roles(template: &Template, sheets: &SubUnitSheets, definitions: Option<&Definitions>) -> Option<Roles> {
    let mut paradrop = Some(true);
    let mut special = false;
    let mut categories = 0;
    let mut occupied = false;
    for cell in template.grids.as_ref().ok()?.iter().flat_map(|g| &g.cells).flatten() {
        let key = cell.as_ref().ok()?;
        let unit = sheets.subunit(key)?;
        occupied = true;
        categories |= unit.category;
        special |= word(sheets, key, "special_forces").is_some_and(|v| v.eq_ignore_ascii_case("yes"));
        paradrop = match (paradrop, &unit.can_be_parachuted) {
            (Some(false), _) | (_, Ok(false)) => Some(false),
            (Some(true), Ok(true)) => Some(true),
            _ => None,
        };
    }
    let armor = definitions.and_then(|defs| defs.unit_category_mask("armor").ok()?).map(|mask| categories & mask != 0);
    occupied.then_some(Roles { paradrop, special, armor })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Stats {
    values: Result<Vec<(String, Result<String, String>)>, String>,
    raw: BTreeMap<&'static str, i64>,
    arrows: BTreeMap<&'static str, &'static str>,
    width: Result<String, String>,
    manpower: Result<String, String>,
    training: Result<String, String>,
    command_power: Result<String, String>,
    deploy_days: Result<i32, String>,
    changes: [Option<(i64, i64)>; 2],
}

impl Stats {
    fn readings(figures: Option<&Figures>) -> BTreeMap<&'static str, i64> {
        let Some(figures) = figures else { return BTreeMap::new() };
        let mut raw = BTreeMap::from([("width", figures.width)]);
        for spec in template_stats::COLUMNS {
            if let Some(Ok(value)) = figures.raw(spec.key) {
                raw.insert(spec.key, value);
            }
        }
        raw
    }

    fn mark_changes(&mut self, before: &Figures) {
        let was = Self::readings(Some(before));
        let metadata = equipment_designer::stat_metadata();
        for line in DIVISION {
            let (Some(now), Some(then)) = (self.raw.get(line.key), was.get(line.key)) else { continue };
            let positive = match line.source {
                DivisionSource::Width => false,
                _ => {
                    let Some(&(_, _, positive)) = metadata.iter().find(|(_, label, _)| *label == line.label_key) else { continue };
                    positive
                }
            };
            if let Some(icon) = equipment_designer::change_icon(positive, now.wrapping_sub(*then)) {
                self.arrows.insert(line.key, icon);
            }
        }
    }

    fn recorded(shown: &Shown, hour: i32, template: &Template, figures: Option<&Figures>) -> Self {
        let mut values = if shown.hour == hour { shown.stats.clone() } else { Vec::new() };
        if let Some(figures) = figures {
            // A popup can outlive its source hour. Use only the validated layout
            // and country designs from the frame currently open in the designer.
            for (key, value) in figures.shown() {
                match values.iter_mut().find(|(name, _)| *name == key) {
                    Some((_, old)) if old.is_err() && value.is_ok() => *old = value,
                    None => values.push((key, value)),
                    _ => {}
                }
            }
        }
        Self {
            values: if shown.hour == hour || figures.is_some() { Ok(values) } else { Err(OTHER_HOUR.to_owned()) },
            raw: Self::readings(figures),
            arrows: BTreeMap::new(),
            width: template.width.clone(),
            manpower: template.manpower.clone(),
            training: template.training.clone(),
            command_power: template.command_power.clone().map(|raw| game_base::fixed5::format_fixed5(raw, true, 5)),
            deploy_days: Err(NO_DEPLOY_DEFINES.to_owned()),
            changes: [None; 2],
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

    fn formatted(&self, localisation: &Localisation, line: &DivisionStat, headline: bool) -> Result<String, String> {
        if let Some(&raw) = self.raw.get(line.key)
            && let Some(text) = localised_stat(localisation, &format!("{}_VALUE", line.label_key), Some(raw))
        {
            if headline {
                return Ok(text);
            }
            if let Ok(plain) = plain_text(&text) {
                return Ok(plain);
            }
        }
        self.get(line.key).map(|value| if headline { format!("{COLOR}H{value}{COLOR}!") } else { value })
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

fn value(localisation: &Localisation, line: &DivisionStat, stats: &Stats) -> Result<String, String> {
    let mut value = match line.source {
        DivisionSource::Listed | DivisionSource::Headline | DivisionSource::Production => stats.formatted(localisation, line, false),
        DivisionSource::Manpower => stats.manpower.clone(),
        DivisionSource::Training => stats.training.clone(),
        DivisionSource::Width => stats.width.clone(),
    }?;
    if let Some(icon) = stats.arrows.get(line.key) {
        value.push_str(&format!("{ICON}{icon} "));
    }
    Ok(value)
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
    command_power: Option<i64>,
}

struct Editing<'f> {
    framed: Framed<'f>,
    excluded: &'f [u64],
    raw: &'f Raw,
    recorded: &'f TemplateLayout,
    listed: Result<Vec<Listed>, String>,
    limits: Limits,
    sheets: Option<&'f SubUnitSheets>,
    content: [Result<(), String>; 3],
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

    fn figures(&mut self, layout: &TemplateLayout) -> Result<Figures, String> {
        let subunits = template_stats::grouped(layout);
        let raw = self.raw;
        self.framed.figures(&template_stats::Template { subunits: &subunits, scope: raw.scope, owner: raw.owner, excluded: self.excluded })
    }

    fn ranged(&mut self, layout: &TemplateLayout) -> Result<Ranged, String> {
        let subunits = template_stats::grouped(layout);
        let raw = self.raw;
        self.framed.ranged(&template_stats::Template { subunits: &subunits, scope: raw.scope, owner: raw.owner, excluded: self.excluded })
    }

    fn content_totals(&self, layout: &TemplateLayout) -> Option<[i64; 3]> {
        let sheets = self.sheets?;
        let mut totals = [0_i64; 3];
        for unit in template_stats::grouped(layout) {
            let key = self.framed.literal(unit.token).ok()?;
            let sheet = &sheets.subunit(&key)?.sheet;
            let count = i64::from(unit.count);
            totals[0] = totals[0].wrapping_add(i64::from(sheet.manpower).wrapping_mul(count));
            totals[1] = totals[1].max(i64::from(sheet.training_time));
            totals[2] = totals[2].wrapping_add(sheet.deployment_cost.wrapping_mul(count));
        }
        Some(totals)
    }

    fn totals(&self, layout: &TemplateLayout, figures: Option<&Figures>) -> Totals {
        let content = self.content_totals(layout);
        let kept = |at: usize| content.filter(|_| self.content[at].is_ok()).map(|totals| totals[at]);
        Totals { width: figures.map(|figures| figures.width), manpower: kept(0), training: kept(1), command_power: kept(2) }
    }

    fn group_of(&self, token: u32, local: u8) -> Option<u32> {
        let scope = if local != 0 { self.raw.scope } else { replay_data::rows::SubunitDesignRow::GLOBAL };
        self.framed.rows().design_row(scope, token).map(|row| row.design.group)
    }

    fn layout(&self, edit: &Edit) -> TemplateLayout {
        let hq = self.limits.hq;
        edit.layout_settled(
            self.recorded,
            |grid| edit::normalize(grid, hq, |cell| self.group_of(cell.token, cell.local)),
            |layout| {
                edit::settle(layout, self.limits.regimental.as_deref(), |layout, cell: &TemplateCell, column| {
                    self.framed.literal(cell.token).ok().and_then(|key| self.rules(&key)).is_none_or(|rules| picker::fits_column(&rules, layout, column, self))
                })
            },
        )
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Hint {
    Keys(Vec<&'static str>),
    HqAdd(Option<String>),
    Duplicate,
    Blocked(u8, Option<u32>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SlotPlan {
    state: State,
    view: Option<String>,
    modified: Vec<(Modifiers, String)>,
    hint: Hint,
}

fn slot_plans(edit: &Edit, editing: Option<&Editing<'_>>, layout: &TemplateLayout, current: &str) -> BTreeMap<(u8, u8, u8), SlotPlan> {
    let acting = editing.filter(|editing| editing.limits.editable && edit.open.is_none());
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
                let plan = match acting {
                    Some(editing) => slot_plan(edit, editing, layout, at, state, current),
                    None => SlotPlan { state, view: None, modified: Vec::new(), hint: Hint::Keys(Vec::new()) },
                };
                let hint = editing.and_then(|editing| shut_hint(&editing.limits, at, state));
                plans.insert(at, SlotPlan { hint: hint.unwrap_or(plan.hint), ..plan });
            }
        }
    }
    plans
}

fn shut_hint(limits: &Limits, (kind, _, row): edit::Slot, state: State) -> Option<Hint> {
    match state {
        State::Locked | State::Blocked if !limits.editable => Some(Hint::Duplicate),
        State::Blocked => Some(Hint::Blocked(kind, limits.regimental.as_ref().filter(|_| kind == edit::REGIMENTAL).and_then(|needed| needed.get(usize::from(row)).copied()))),
        _ => None,
    }
}

fn slot_plan(edit: &Edit, editing: &Editing<'_>, layout: &TemplateLayout, at: edit::Slot, state: State, current: &str) -> SlotPlan {
    let (kind, column, row) = at;
    let line = kind == LINE;
    let remove = || edit.picked(at, None).view();
    let open = || Some(edit.opened(at, None).view());
    let addable = |next: &Edit, down: u8| edit::state(&editing.layout(next), LINE, u32::from(column), u32::from(down), &editing.limits) == State::Addable;
    let mut modified = Vec::new();
    let (view, hint) = match state {
        State::Filled if editing.limits.hq && line && row > 0 => (Some(remove()), Hint::Keys(vec![HQ_REMOVE])),
        State::Addable if editing.limits.hq && line && row > 0 => {
            let above = edit::cell(&layout.regiments, u32::from(column), u32::from(row) - 1).and_then(|cell| editing.framed.literal(cell.token).ok());
            (edit::copy_source(layout, at).map(|unit| edit.picked(at, Some(unit)).view()), Hint::HqAdd(above))
        }
        State::Filled => {
            let mut keys = vec![CHANGE, CHANGE_REMOVE];
            modified.push((Modifiers::SHIFT, remove()));
            if line && row == 0 {
                let regiment = edit.regiment_removed(layout, column).view();
                modified.push((Modifiers::CTRL, regiment.clone()));
                modified.push((Modifiers::CTRL_SHIFT, regiment));
                keys.push(REMOVE_REGIMENT);
            } else {
                modified.push((Modifiers::CTRL_SHIFT, remove()));
            }
            (open(), Hint::Keys(keys))
        }
        State::Addable if line => {
            let source = edit::copy_source(layout, at);
            let mut keys = vec![ADD];
            match source {
                Some(unit) => {
                    modified.push((Modifiers::SHIFT, edit.picked(at, Some(unit)).view()));
                    let filled = edit.filled(at, unit, layout.regiments.rows, addable).view();
                    if row > 0 {
                        modified.push((Modifiers::CTRL, filled.clone()));
                    }
                    modified.push((Modifiers::CTRL_SHIFT, filled));
                }
                None => {
                    modified.push((Modifiers::SHIFT, current.to_owned()));
                    modified.push((Modifiers::CTRL_SHIFT, current.to_owned()));
                }
            }
            if row == 0 {
                modified.push((Modifiers::CTRL, edit.filling(at).view()));
                keys.push(ADD_FILL_FROM_PICK);
                if source.is_some() {
                    keys.extend([ADD_COPY_LEFT, ADD_FILL_FROM_LEFT]);
                }
            } else if source.is_some() {
                keys.extend([ADD_COPY_ABOVE, ADD_FILL_REGIMENT]);
            }
            (open(), Hint::Keys(keys))
        }
        State::Addable => {
            modified.push((Modifiers::SHIFT, current.to_owned()));
            modified.push((Modifiers::CTRL_SHIFT, current.to_owned()));
            (open(), Hint::Keys(vec![ADD]))
        }
        _ => (None, Hint::Keys(Vec::new())),
    };
    SlotPlan { state, view, modified, hint }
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
        let (next, current) = match entry {
            Entry::Remove => (edit.picked(slot, None), false),
            Entry::Group(at) => (edit.opened(slot, Some(listed[at].group)), false),
            Entry::Unit(at) => {
                let unit = &listed[at];
                let picked = edit.picked(slot, Some((unit.token, unit.local)));
                let next = if edit.fill && slot.0 == LINE && slot.2 == 0 {
                    let addable = |next: &Edit, down: u8| edit::state(&editing.layout(next), LINE, u32::from(slot.1), u32::from(down), &editing.limits) == State::Addable;
                    picked.filled((LINE, slot.1, 1), (unit.token, unit.local), layout.regiments.rows, addable)
                } else {
                    picked
                };
                (next, picker.current.is_some_and(|(token, _)| token == unit.token))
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
            let figures = editing.figures(&changed);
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

fn content_checks(content: Option<[i64; 3]>, raw: &Raw) -> [Result<(), String>; 3] {
    let recorded = [raw.manpower.map(i64::from), raw.training.map(i64::from), raw.command_power];
    let reasons = [CONTENT_MANPOWER, CONTENT_TRAINING, CONTENT_COMMAND_POWER];
    std::array::from_fn(|at| content.filter(|totals| Some(totals[at]) == recorded[at]).map(|_| ()).ok_or_else(|| reasons[at].to_owned()))
}

fn edited_stats(editing: &mut Editing<'_>, layout: &TemplateLayout, grouped: &Result<(), String>) -> (Stats, Result<Ranged, String>) {
    let ranged = grouped.clone().and_then(|()| editing.ranged(layout));
    let figures = ranged.as_ref().map(|ranged| &ranged.figures);
    let totals = editing.totals(layout, figures.ok());
    let [manpower, training, command_power] = editing.content.clone();
    let stats = Stats {
        values: figures.map(Figures::shown).map_err(Clone::clone),
        raw: Stats::readings(figures.ok()),
        arrows: BTreeMap::new(),
        width: figures.map(|figures| fixed5(figures.width)).map_err(Clone::clone),
        manpower: manpower.and_then(|()| totals.manpower.map(|value| value.to_string()).ok_or_else(|| CONTENT_MANPOWER.to_owned())),
        training: training.and_then(|()| totals.training.map(|value| value.to_string()).ok_or_else(|| CONTENT_TRAINING.to_owned())),
        command_power: command_power.and_then(|()| totals.command_power.map(|raw| game_base::fixed5::format_fixed5(raw, true, 5)).ok_or_else(|| CONTENT_COMMAND_POWER.to_owned())),
        deploy_days: Err(NO_DEPLOY_DEFINES.to_owned()),
        changes: [None; 2],
    };
    let before = [editing.raw.manpower.map(i64::from), editing.raw.training.map(i64::from)];
    let shown = [stats.manpower.is_ok(), stats.training.is_ok()];
    let now = [totals.manpower, totals.training];
    let mut stats = Stats { changes: std::array::from_fn(|at| now[at].zip(before[at]).filter(|_| shown[at])), ..stats };
    let raw = editing.raw;
    let original = template_stats::Template { subunits: &raw.subunits, scope: raw.scope, owner: raw.owner, excluded: &raw.excluded };
    if grouped.is_ok() && let Ok(before) = editing.framed.figures(&original) {
        stats.mark_changes(&before);
    }
    (stats, ranged)
}

fn made(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool, wanted: Wanted) -> Result<Made, GameWindowError> {
    let read = facts.get::<Read>()?;
    let asked = facts.asked();
    let edit = Edit::of(view.sub_view.as_deref()).map_err(GameWindowError::refused)?;
    let request = request_of(facts, view, serde_json::json!({ "template": read.shown.template }));
    let tables = crate::designer_menu::tables(TABLES, edit.menu == Some(Menu::Names));
    let frame = service.frame_through(&read.frames.0, &request, service.capture_generation(&asked.recording), asked.branch, &tables)?;
    let (mut template, raw) = read_template(&frame, read.shown.template)?;
    if let Some(name) = &view.design_name {
        template.name = Ok(name.clone());
    }
    template.priority = edit.priority.or(template.priority);
    template.niche = edit.niche.or(template.niche);
    template.custom_icon = edit.icon.unwrap_or(template.custom_icon);
    if let Some(names) = &edit.names {
        template.names_group = Some(names.clone());
    }
    if let Some(model) = &edit.model {
        template.model = Some(model.clone());
    }
    template.model_category = edit.model_category.or(template.model_category).filter(|&mask| mask != 0);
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
                let every = whole_rows::<tables::EquipmentAvailability>(&frame);
                let stock = whole_rows::<tables::LogisticsEquipment>(&frame);
                let agreements = whole_rows::<tables::LendLeaseAgreements>(&frame);
                let supply = view.unlocked_only.then(|| picker::Supply::of(framed.rows(), raw.owner, every, stock, agreements));
                picker::field(listed, supply.as_ref());
            }
            let define = |name: &str| definitions.define_i32("NMilitary", name).ok().and_then(|value| u32::try_from(value).ok());
            let country = Country { id: raw.scope, modifiers: whole_rows::<tables::DesignCountryModifiers>(&frame) };
            let decoded: &DecodedFrame = &frame;
            let checked = replay_derive::fixed_layout::validate_recording(decoded, replay_derive::fixed_layout::DIVISION_BRIGADE_HEIGHT);
            let brigade_rows = brigade_limits(recorded, define("MIN_DIVISION_BRIGADE_HEIGHT"), define("MAX_DIVISION_BRIGADE_HEIGHT"), &country, checked);
            let regimental = definitions
                .define_fixed5_array("NMilitary", "REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS")
                .ok()
                .and_then(|needs| needs.into_iter().map(|need| (need % 100_000 == 0).then_some(need / 100_000).and_then(|whole| u32::try_from(whole).ok())).collect::<Option<Vec<u32>>>());
            let limits = Limits { editable: view.draft || !raw.locked, hq: template.hq, brigade_rows, regimental };
            let mut editing = Editing {
                framed,
                excluded: edit.excluded.as_deref().unwrap_or(&raw.excluded),
                raw: &raw,
                recorded,
                listed,
                limits,
                sheets: sheets.as_ref().ok().map(|sheets| &**sheets),
                content: [Ok(()), Ok(()), Ok(())],
                country,
                prices: edit_defines(definitions),
                funds: army_experience(decoded, raw.owner),
            };
            let content = editing.content_totals(recorded);
            editing.content = content_checks(content, &raw);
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
    let save = match (&editing, &layout) {
        _ if edit.changes.is_empty() => Ok(0),
        (Some(editing), Some(layout)) => editing.edit_cost(None, layout, None),
        _ => Err(refused.clone().unwrap_or_else(|| NOT_READ.to_owned())),
    };
    let (stats, ranged) = match (editing.as_mut(), &layout) {
        (Some(editing), Some(layout)) if !edit.changes.is_empty() || edit.excluded.is_some() => edited_stats(editing, layout, &grouped),
        (Some(editing), Some(layout)) => {
            let ranged = grouped.clone().and_then(|()| editing.ranged(layout));
            let stats = Stats::recorded(shown, hour, &template, ranged.as_ref().ok().map(|r| &r.figures));
            (stats, ranged)
        }
        _ => (Stats::recorded(shown, hour, &template, None), Err(refused.clone().unwrap_or_else(|| NOT_READ.to_owned()))),
    };
    let base = ranged.as_ref().ok().map(|ranged| &ranged.figures);
    let mut stats = stats;
    if !edit.changes.is_empty() && editing.is_none() {
        stats.command_power = Err(NO_EDIT_COMMAND_POWER.to_owned());
    }
    stats.deploy(read.definitions.0.as_deref());
    let current = view.sub_view.clone().unwrap_or_else(|| edit.view());
    let plans = layout.as_ref().map(|layout| slot_plans(&edit, editing.as_ref().filter(|_| refused.is_none()), layout, &current)).unwrap_or_default();
    let opened = match (editing.as_mut(), &layout) {
        (Some(editing), Some(layout)) if refused.is_none() => opened(&edit, editing, layout, base),
        _ => None,
    };
    let tag = country_tag(&frame, raw.owner);
    let panels = Panels {
        experience: army_experience(&frame, raw.owner),
        buttons: super::compose::DesignButtons {
            draft: view.draft,
            edited: view.saved_edit.as_ref().map_or_else(|| edit.edited(), |saved| *saved != edit.closed().view()),
            choosing: opened.is_some() || edit.menu.is_some(),
        },
        equipment: equipment::Panel::new(&edit, &raw, editing.as_ref(), &art.layers),
        adjusters: adjusters_of(art, &template, layout.as_ref(), rows(&frame).map(|rows| (rows, raw.scope)), &sheets),
        resources: resources_of(&frame, layout.as_ref(), raw.scope, &sheets, cached_resource_db(&art.layers)),
        production: ranged.as_ref().map_err(Clone::clone).and_then(Ranged::production),
        needs: needs_of(&frame, &raw, layout.as_ref(), read.shown.template),
        priorities: read.definitions.0.as_deref().ok_or_else(|| NO_DEFINITIONS.to_owned()).and_then(|definitions| definitions.define_i32("NCountry", "REINFORCEMENT_DIVISION_PRIORITY_COUNT").map_err(|why| format!("{NO_PRIORITY_COUNT}: {why}"))),
        save,
        command_power: if template.hq {
            let cost = match (&editing, &layout) {
                _ if edit.changes.is_empty() => template.command_power.clone(),
                (Some(editing), Some(layout)) => editing.totals(layout, None).command_power.ok_or_else(|| CONTENT_COMMAND_POWER.to_owned()),
                _ => Err(NO_EDIT_COMMAND_POWER.to_owned()),
            };
            hq_command_power(&frame, raw.owner, read.shown.template, &cost)
        } else {
            Ok(0)
        },
    };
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
            collect_template_assets(shared.guis.as_ref(), shared.localisation.as_ref(), &[REGIMENT_ENTRY, SUPPORT_ENTRY, STAT_ENTRY, CATEGORY_ENTRY, SUBUNIT_ENTRY, ADJUSTER_ENTRY], &mut assets);
            if panels.equipment.open() {
                collect_template_assets(&shared.guis, &shared.localisation, &equipment::ENTRIES, &mut assets);
            }
            assets.add_text(&equipment_designer::CHANGE_ICONS.map(|icon| format!("{ICON}{icon} ")).concat());
            assets.add_text(&format!("{ICON}army_experience "));
            if let Ok(label) = save_label(shared.localisation.as_ref(), &panels.save, &panels.command_power) {
                assets.add_text(&label);
            }
            for need in panels.needs.iter().flatten() {
                assets.add_text(&need_value(need));
            }
            if let Ok(line) = &panels.resources {
                assets.add_text(line);
            }
            if let Ok(estimate) = &panels.production
                && let Some(text) = production_text(shared.localisation.as_ref(), *estimate)
            {
                assets.add_text(&text);
            }
            let declared = |sprite: &str| shared.registry.sprite(sprite.as_bytes()).is_some();
            let mut units = BTreeMap::new();
            let listed = opened.iter().flat_map(|opened| opened.listed.iter().map(|unit| unit.key.clone()));
            for key in template.grids.iter().flatten().flat_map(|grid| &grid.cells).flatten().flatten().cloned().chain(listed) {
                if units.contains_key(&key) {
                    continue;
                }
                let name = Ok(loc_or(shared.localisation.as_ref(), &key));
                let sprite = match &sheets {
                    Ok(sheets) => sheets.subunit(&key).and_then(|unit| counter_sprites(&unit.key, &unit.sprite).find(|sprite| declared(sprite))),
                    Err(_) => None,
                };
                if let Some(sprite) = &sprite {
                    assets.sprites.insert(sprite.as_bytes().to_vec());
                }
                units.insert(key, Unit { name, sprite });
            }
            let template_sprite = template_sprite(&template, &declared);
            let groups = opened.iter().flat_map(|opened| opened.listed.iter().map(|unit| format!("GFX_group_{}_icon", unit.group_key)));
            let backgrounds = panels.adjusters.0.iter().flatten().map(|adjusted| adjuster_sprite(&adjusted.name));
            let mut kept = Vec::new();
            for sprite in [template_sprite.clone(), PRIORITY_ICON.to_owned(), NEW_SLOT.to_owned(), LOCKED_SLOT.to_owned(), BLOCKED_SLOT.to_owned(), REMOVE_ICON.to_owned()].into_iter().chain(groups).chain(backgrounds) {
                if declared(&sprite) && !kept.contains(&sprite) {
                    assets.sprites.insert(sprite.as_bytes().to_vec());
                    kept.push(sprite);
                }
            }
            let mut digest = std::collections::hash_map::DefaultHasher::new();
            view.name_caret.hash(&mut digest);
            (&template, &stats, hour, &units.values().collect::<Vec<_>>(), &template_sprite, &edit, &plans, &opened, view.unlocked_only, &panels, &tag).hash(&mut digest);
            let mut fingerprint = facts.fingerprint();
            fingerprint[..8].copy_from_slice(&digest.finish().to_le_bytes());
            let names_group = template.names_group.as_ref().map(|key| {
                if key.is_empty() {
                    return shared.localisation.get("NONE").unwrap_or("None").to_owned();
                }
                let groups = cached_naming_groups::<true>(&art.layers);
                loc_or(&shared.localisation, groups.get(&key.to_ascii_lowercase()).unwrap_or(key))
            });
            let roles = sheets.as_ref().ok().and_then(|sheets| roles(&template, sheets, read.definitions.0.as_deref()));
            let source = select::Source { shared, art, frame: &frame, raw: &raw, template: &template, layout: layout.as_ref() };
            let choices = source.prepare(&edit, roles.as_ref().and_then(|roles| roles.armor) == Some(true), &mut assets);
            let gear_icons = panels.equipment.icons(&frame, art, shared, &mut assets);
            Ok(Prepared { assets, state: Drawn { gear_icons, choices, units, template_sprite, names_group, roles, declared: kept }, fingerprint: Some(fingerprint) })
        },
        |root, _, _, localisation, instance, tooltips, state| {
            configure(root, localisation, instance, tooltips, &template, &stats, opened.is_some(), &panels, state);
            let holder = if template.hq { "hq_view" } else { "non_hq_view" };
            if let Some(field) = find_direct(root, &format!("{holder}/divisions/name"))
                && let Ok(bound) = instance.control(root, field) {
                bound.caret = view.name_caret;
            }
        },
        |plan, layout, root, guis, resources, localisation, state| {
            plan.title = Some(display_name(&template, localisation));
            if let Some(slot) = find_direct(root, "toggle_model_selector_button").and_then(Element::button)
                && let Some(model) = &template.model
            {
                let selected = sheets.as_ref().ok().and_then(|sheets| {
                    let category = template.model_category?;
                    template.grids.as_ref().ok()?.iter().flat_map(|grid| &grid.cells).flatten().flatten()
                        .filter_map(|key| sheets.subunit(key))
                        .filter(|unit| unit.category & category != 0)
                        .max_by_key(|unit| unit.model_priority)
                });
                let unit = selected.map_or(template.unit.as_str(), |unit| unit.key.as_str());
                let sprite = sheets.as_ref().ok().and_then(|s| s.subunit(unit)).map(|unit| unit.sprite.as_str());
                let key = preview::Selection { model, unit, sprite, owner: raw.owner, tag: &tag };
                match preview::image(&art.layers, art.decode, &frame, key) {
                    Ok(image) => {
                        let [mut x, mut y] = slot.position.map(|v| v as f32);
                        let [mut w, mut h] = slot.size.map(|v| v as f32);
                        if matches!(edit.menu, Some(Menu::Models { .. }))
                            && let Some(panel) = find_direct(root, "div_template_select_model/border_container")
                            && let Some(region) = layout.regions.iter().find(|r| r.path == panel.path) {
                            [x, y, w, h] = region.rect;
                            if let Some(categories) = find_direct(root, "div_template_select_model/equipment_categories")
                                && let content_reader_gui::gui::native::Fields::DropDown(drop) = &categories.fields {
                                h = h.min(drop.position.y.value as f32);
                            }
                        }
                        let side = w.min(h);
                        plan.illustrations.push(([x + (w - side) / 2.0, y + (h - side) / 2.0, side, side], image));
                    }
                    Err(why) => plan.warnings.push(format!("Division model: {why}")),
                }
            }
            for why in [panels.save.as_ref().err(), panels.command_power.as_ref().err()].into_iter().flatten() {
                plan.warnings.push(format!("{SAVE_BUTTON}: {why}"));
            }
            if let Err(why) = &sheets {
                plan.warnings.push(why.to_string());
            }
            let sources = if plans.values().any(|plan| matches!(plan.hint, Hint::Blocked(LINE, _))) { brigade_sources(art, &frame, localisation, raw.scope) } else { Ok(Vec::new()) };
            let ctx = Slots { plans: &plans, state, localisation, tag: &tag, sources: &sources };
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
                let mut rows: Vec<StatRow> = DIVISION
                    .into_iter()
                    .filter(|line| line.panel == panel && line.listed())
                    .map(|line| stat_row(localisation, &line, &stats))
                    .collect();
                if panel == Panel::Cost {
                    match &panels.needs {
                        Ok(needs) => rows.extend(needs.iter().map(|need| need_row(localisation, &tag, need))),
                        Err(why) => {
                            plan.text(path, "Equipment", Err(why.clone()));
                            plan.warnings.push(format!("{path}: {why}"));
                        }
                    }
                }
                stats_panel(plan, layout, root, guis, resources, path, &rows, loc_or(localisation, NO_STAT))?;
            }
            adjuster_panel(plan, layout, root, guis, resources, localisation, &panels.adjusters, &tag, state)?;
            for (line, why) in [(RESOURCE_LINE, panels.resources.as_ref().err()), (PRODUCTION_LINE, panels.production.as_ref().err()), ("experience", panels.experience.as_ref().err())] {
                if let Some(why) = why {
                    plan.warnings.push(format!("{line} is not drawn: {why}"));
                }
            }
            panels.buttons.link(root, plan);
            plan.back_view = panels.buttons.choosing.then(|| back.clone());
            let holder = if template.hq { "hq_view" } else { "non_hq_view" };
            panels.buttons.name_field(root, layout, plan, &format!("{holder}/divisions/name"), display_name(&template, localisation));
            if !panels.buttons.choosing && let Ok(count) = panels.priorities {
                for priority in 0..count {
                    if let Some(button) = find_direct(root, &format!("{holder}/priority_button_{}", priority + 1)) {
                        plan.view_links.insert(button.path.clone(), Edit { priority: Some(priority), ..edit.clone() }.view());
                    }
                }
            }
            panels.equipment.compose(plan, layout, root, guis, resources, localisation, &edit, &tag, holder, &state.gear_icons)?;
            let mut menu = super::designer_menu::Menu { layers: &art.layers, decode: art.decode, plan, layout, root, guis, resources };
            state.choices.show(&mut menu, &edit, holder, view.draft)?;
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
fn configure(root: &Element, localisation: &Localisation, instance: &mut Instance, tooltips: &mut BTreeMap<String, GameWindowTooltip>, template: &Template, stats: &Stats, picking: bool, panels: &Panels, state: &Drawn) {
    let no_stat = loc_or(localisation, NO_STAT);
    for name in HIDDEN {
        hide_by_name(instance, root, name);
    }
    hide_by_name(instance, root, "save_and_deploy_button");
    panels.buttons.configure(root, instance, tooltips);
    if let Ok(text) = save_label(localisation, &panels.save, &panels.command_power) {
        set_text_by_name(instance, root, SAVE_BUTTON, text);
    }
    match &panels.experience {
        Ok(points) => set_text_by_name(instance, root, "experience", localised(localisation, "DESIGNER_ARMY_EXPERIENCE", &[("VALUE", Argument::Int32(i32::try_from(points / 100_000).unwrap_or(i32::MAX)))])),
        Err(_) => hide_by_name(instance, root, "experience"),
    }
    let view = if template.hq { "hq_view" } else { "non_hq_view" };
    if picking || panels.equipment.open() || state.choices.active == Some(Menu::Symbols) {
        // These controls are later siblings of the battalion picker in the GUI.
        // Hide their hit regions as well as their art while choosing a unit.
        hide_by_name(instance, root, view);
    }
    if !picking {
        hide_by_name(instance, root, PICKER);
    }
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
    hide_by_name(instance, root, &format!("{view}/divisions/expanded_window"));
    panels.equipment.configure(instance, root, view);
    state.choices.configure(instance, root, template, panels.buttons.draft);
    if !template.hq {
        set_text_by_name(instance, root, "division_names/name", state.names_group.clone().unwrap_or_else(|| super::BLANK_VALUE.to_owned()));
        if !state.choices.niches.available() {
            disable_by_name(instance, root, "non_hq_view/niche_button");
        }
        set_frame_by_name(instance, root, "non_hq_view/niche_button", template.niche.unwrap_or_default().max(1));
        if state.roles.as_ref().and_then(|roles| roles.armor) != Some(false) {
            hide_by_name(instance, root, "non_hq_view/niche_icon_disabled");
        }
    }
    let roles = state.roles.as_ref();
    for (name, active) in [("can_paradrop_icon", roles.and_then(|r| r.paradrop)), ("special_forces_icon", roles.map(|r| r.special))] {
        let path = format!("{view}/{name}");
        match active {
            Some(yes) => set_frame_by_name(instance, root, &path, if yes { 2 } else { 1 }),
            None => hide_by_name(instance, root, &path),
        }
    }
    priority_buttons(root, localisation, instance, tooltips, view, template.priority, &panels.priorities);
    match &panels.resources {
        Ok(line) if line.is_empty() => hide_by_name(instance, root, RESOURCE_LINE),
        Ok(line) => set_text_by_name(instance, root, RESOURCE_LINE, line.clone()),
        Err(_) => hide_by_name(instance, root, RESOURCE_LINE),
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
        let Some(line) = DIVISION.iter().find(|line| line.key == key) else { continue };
        let shown_value = stats.formatted(localisation, line, true);
        set_text_by_name(instance, root, path, shown_value.clone().unwrap_or_else(|_| no_stat.clone()));
        if let (Err(why), Some(element)) = (shown_value, find_direct(root, path)) {
            tooltips.insert(element.path.clone(), missing(&why));
        }
    }
    if template.hq {
        let days = stats.deploy_days.as_ref().map(|&days| {
            let (text, _) = localisation.localise_with_fallbacks(DEPLOY_DAYS.as_bytes(), &[("DAYS", Argument::Int32(days))]);
            text.ok().filter(|text| !text.is_empty()).unwrap_or_else(|| days.to_string())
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
    if let (Err(why), Some(element)) = (&stats.width, find_direct(root, width_path)) {
        tooltips.insert(element.path.clone(), missing(why));
    }
    match panels.production.as_ref().ok().and_then(|estimate| production_text(localisation, *estimate)) {
        Some(text) => set_text_by_name(instance, root, PRODUCTION_LINE, text),
        None => hide_by_name(instance, root, PRODUCTION_LINE),
    }
}

fn hq_command_power(frame: &DecodedFrame, owner: u32, template: u64, cost: &Result<i64, String>) -> Result<i64, String> {
    let named = |why: String| format!("{NO_HQ_COMMAND_POWER}: {why}");
    let predates = |field: &str| named(format!("the recording predates {field}"));
    let leaders = frame.complete::<tables::UnitLeaders>().map_err(|why| named(format!("the unit leaders are missing at this hour ({why})")))?;
    let mut groups = None;
    let mut total = 0_i64;
    for leader in leaders.iter().filter(|leader| leader.owner == owner && leader.kind == ARMY_LEADER && (leader.category as u32) < 2) {
        let army = match leader.formation_reference {
            Recorded::Value(Some(army)) => army,
            Recorded::Value(None) => return Err(named(format!("the army leader {} leads was not readable when recorded", leader.id))),
            Recorded::NotRecorded => return Err(predates("each leader's army")),
        };
        if army == 0 {
            continue;
        }
        let (orders, inputs) = match groups {
            Some(found) => found,
            None => {
                let found = (
                    frame.complete::<tables::OrdersGroups>().map_err(|why| named(format!("the armies are missing at this hour ({why})")))?,
                    frame.complete::<tables::OrdersGroupCounterInputs>().map_err(|why| named(format!("the armies' headquarters are missing at this hour ({why})")))?,
                );
                groups = Some(found);
                found
            }
        };
        let deployment = match inputs.iter().find(|row| row.group == army).map(|row| &row.template_context) {
            Some(Recorded::Value(Some(deployment))) => deployment,
            Some(Recorded::Value(None)) => return Err(named(format!("the headquarters of army {army} was not readable at this hour"))),
            Some(Recorded::NotRecorded) => return Err(predates("each army's headquarters template")),
            None => return Err(named(unknown_army(army))),
        };
        if deployment.target != template {
            continue;
        }
        let deploying = deployment.deployed != 0
            || deployment.queued != 0
            || orders.iter().find(|row| row.handle == army).map(|row| row.leader != 0 && row.hq_provider != 0).ok_or_else(|| named(unknown_army(army)))?;
        if !deploying {
            continue;
        }
        let paid = match leader.deployment_command_power {
            Recorded::Value(Some(paid)) => paid,
            Recorded::Value(None) => return Err(named(format!("what army {army} paid was not readable when recorded"))),
            Recorded::NotRecorded => return Err(predates("what each army paid for its headquarters")),
        };
        let cost = cost.as_ref().map_err(|why| named(why.clone()))?;
        total = total.wrapping_add(cost.wrapping_sub(paid));
    }
    Ok(total)
}

fn unknown_army(army: u64) -> String {
    format!("army {army} is missing from the armies at this hour")
}

fn save_label(localisation: &Localisation, experience: &Result<i64, String>, command_power: &Result<i64, String>) -> Result<String, String> {
    let command_power = *command_power.as_ref().map_err(Clone::clone)?;
    let experience = match experience {
        Ok(points) => Argument::Fixed5(*points),
        Err(_) => Argument::Text(super::BLANK_VALUE),
    };
    Ok(match command_power.signum() {
        0 => localised(localisation, "DESIGNER_ARMY_SAVE", &[("VALUE", experience)]),
        1 => localised(localisation, "DESIGNER_ARMY_SAVE_HQ", &[("XP", experience), ("CP", Argument::Fixed5(command_power))]),
        _ => localised(localisation, "DESIGNER_ARMY_SAVE_HQ_REFUND", &[("XP", experience), ("CP", Argument::Fixed5(command_power.saturating_neg()))]),
    })
}

fn production_text(localisation: &Localisation, [low, high]: [i64; 2]) -> Option<String> {
    if low <= 0 || high <= 0 {
        return None;
    }
    Some(if low == high {
        localised_raw(localisation, PRODUCTION_SINGLE, &[("VALUE", Argument::Fixed5(low))])
    } else {
        localised_raw(localisation, PRODUCTION_RANGE, &[("MINVALUE", Argument::Fixed5(low)), ("MAXVALUE", Argument::Fixed5(high))])
    })
}

fn priority_frame(at: i32, priority: i32, count: i32) -> i32 {
    at.saturating_add(1).saturating_add(if at == priority { count } else { 0 })
}

fn priority_buttons(root: &Element, localisation: &Localisation, instance: &mut Instance, tooltips: &mut BTreeMap<String, GameWindowTooltip>, view: &str, priority: Option<i32>, priorities: &Result<i32, String>) {
    let shown = match (priority, priorities) {
        (Some(priority), Ok(count)) => Ok((priority, *count)),
        (None, _) => Err(NO_SETTINGS.to_owned()),
        (_, Err(why)) => Err(why.clone()),
    };
    match shown {
        Ok((priority, count)) => {
            for at in 0..count {
                let path = format!("{view}/priority_button_{}", at.saturating_add(1));
                set_frame_by_name(instance, root, &path, priority_frame(at, priority, count));
                if let Some(element) = find_direct(root, &path) {
                    let key = format!("TEMPLATE_PRIO_{at}");
                    tooltips.insert(element.path.clone(), GameWindowTooltip { title: loc_or(localisation, &key), body: Some(loc_or(localisation, &format!("{key}_DESC"))), detail: None, missing: Vec::new() });
                }
            }
        }
        Err(why) => {
            let buttons: Vec<String> = find_direct(root, view).map(|holder| holder.children.iter().filter(|child| child.name().starts_with("priority_button_")).map(|child| child.name().into_owned()).collect()).unwrap_or_default();
            for name in buttons {
                hide_by_name(instance, root, &format!("{view}/{name}"));
            }
            if let Some(element) = find_direct(root, &format!("{view}/division_priority_bg")) {
                tooltips.insert(element.path.clone(), missing(&why));
            }
        }
    }
}

struct Slots<'a> {
    plans: &'a BTreeMap<(u8, u8, u8), SlotPlan>,
    state: &'a Drawn,
    localisation: &'a Localisation,
    tag: &'a str,
    sources: &'a Result<Vec<String>, String>,
}

fn shut_tooltip(localisation: &Localisation, hint: &Hint, sources: &Result<Vec<String>, String>) -> Option<GameWindowTooltip> {
    let tooltip = |title: String, body: Option<String>, missing: Vec<String>| GameWindowTooltip { title, body, detail: None, missing };
    Some(match hint {
        Hint::Duplicate => tooltip(loc_or(localisation, DUPLICATE_TO_MODIFY), None, Vec::new()),
        Hint::Blocked(LINE, _) => match sources {
            Ok(sources) if sources.is_empty() => tooltip(loc_or(localisation, BLOCKED), Some(loc_or(localisation, BLOCKED_NOT_HANDLED)), Vec::new()),
            Ok(sources) => {
                let listed: String = sources.iter().map(|source| format!("\n{source}")).collect();
                tooltip(loc_or(localisation, BLOCKED), Some(localised(localisation, BLOCKED_BY_TECH, &[("TECH", Argument::Text(&listed))])), Vec::new())
            }
            Err(why) => tooltip(loc_or(localisation, BLOCKED), None, vec![why.clone()]),
        },
        Hint::Blocked(edit::REGIMENTAL, Some(battalions)) => {
            let battalions = i32::try_from(*battalions).unwrap_or(i32::MAX);
            tooltip(loc_or(localisation, BLOCKED_REGIMENTAL), Some(localised(localisation, BLOCKED_BY_BATTALIONS, &[("NUM_BATTALIONS", Argument::Int32(battalions))])), Vec::new())
        }
        Hint::Blocked(edit::REGIMENTAL, None) => tooltip(loc_or(localisation, BLOCKED_REGIMENTAL), None, vec![NO_REGIMENTAL.to_owned()]),
        Hint::Blocked(..) => tooltip(loc_or(localisation, BLOCKED_NOT_HANDLED), None, Vec::new()),
        Hint::Keys(_) | Hint::HqAdd(_) => return None,
    })
}

fn brigade_sources(art: &Art, frame: &DecodedFrame, localisation: &Localisation, country: u32) -> Result<Vec<String>, String> {
    let name = modifier_name(frame, DesignCountryModifierRow::BRIGADE_HEIGHT).map_err(|why| format!("{NO_DOCTRINE_SOURCES}: {why}"))?;
    let scripted = super::industrial_organisation::cached_scripted_content(&art.layers, &art.content, &art.language).map_err(|why| format!("{NO_DOCTRINE_SOURCES}: {why}"))?;
    let doctrines = art
        .layers
        .derived::<CachedResult<content_reader_military::doctrines::Database>>()
        .get_or_init(|| content_reader_military::doctrines::read(&art.layers))
        .map_err(|why| format!("{NO_DOCTRINE_SOURCES}: {why}"))?;
    let text = dashboard_text::scripted_text::ScriptedText::new(frame, localisation, &scripted, 0);
    let content = dashboard_effects::effect_description::Content { doctrines: Some(doctrines.as_ref()), ..Default::default() };
    let context = dashboard_effects::effect_description::Context::new(&text, localisation, country, "division designer window", content);
    let mut refused = BTreeMap::new();
    let listed = dashboard_effects::effect_description::doctrine_modifier_sources(&context, country, &name, &mut refused)?;
    match refused.keys().next() {
        None => Ok(listed),
        Some(_) => Err(format!("{NO_DOCTRINE_SOURCES}: {}", refused.keys().cloned().collect::<Vec<_>>().join("; "))),
    }
}

fn modifier_name(frame: &DecodedFrame, index: u32) -> Result<String, String> {
    let definitions = whole_rows::<tables::ModifierDefinitions>(frame)?;
    let row = definitions.binary_search_by_key(&index, |row| row.index).ok().map(|at| &definitions[at]).ok_or_else(|| format!("the recording's modifier definitions hold no modifier {index:#x}"))?;
    let lexical = whole_rows::<tables::LexicalTokens>(frame)?;
    spell(lexical, row.token).ok_or_else(|| format!("lexical tokens do not spell modifier {index:#x}"))
}

fn hint_text(localisation: &Localisation, tag: &str, hint: &Hint) -> Option<String> {
    let text = match hint {
        Hint::Keys(keys) => keys.iter().map(|key| loc_or(localisation, key)).collect::<Vec<_>>().join("\n"),
        Hint::HqAdd(above) => {
            let unit = above.as_deref().map(|key| short_name(localisation, tag, key))?;
            localised(localisation, HQ_ADD_COPY_ABOVE, &[("UNIT", Argument::Text(&unit))])
        }
        Hint::Duplicate | Hint::Blocked(..) => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn localised(localisation: &Localisation, key: &str, arguments: &[(&str, Argument<'_>)]) -> String {
    match localisation.localise_with_fallbacks(key.as_bytes(), arguments).0 {
        Ok(text) => text,
        Err(_) => key.to_owned(),
    }
}

fn localised_raw(localisation: &Localisation, key: &str, arguments: &[(&str, Argument<'_>)]) -> String {
    localisation.localise_with_fallbacks(key.as_bytes(), arguments).0.unwrap_or_else(|_| key.to_owned())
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
        let slot = ctx.plans.get(at).cloned().unwrap_or(SlotPlan { state: if cell.is_some() { State::Filled } else { State::Empty }, view: None, modified: Vec::new(), hint: Hint::Keys(Vec::new()) });
        if cell.is_none() && slot.state == State::Empty {
            continue;
        }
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
        let change = hint_text(ctx.localisation, ctx.tag, &slot.hint);
        let shut = shut_tooltip(ctx.localisation, &slot.hint, ctx.sources);
        if let (None, Some(tooltip)) = (&unit, shut) {
            for hovered in icon_paths(entry, &["unit_icon", "invisible_icon", "Background"]) {
                overrides.insert(hovered.to_owned(), tooltip.clone());
            }
        } else if let (Some(Ok(Some(Unit { name: Ok(name), sprite: Some(_) }))), Some(icon)) = (&unit, find_direct(entry, "unit_icon")) {
            overrides.insert(icon.path.clone(), GameWindowTooltip { title: name.clone(), body: change, detail: None, missing: Vec::new() });
        } else if let (None, Some(text)) = (&unit, change) {
            for clicked in icon_paths(entry, &["unit_icon", "invisible_icon", "Background"]) {
                overrides.insert(clicked.to_owned(), GameWindowTooltip { title: text.clone(), body: None, detail: None, missing: Vec::new() });
            }
        }
        if slot.state == State::Unknown
            && let Some(background) = entry.path_named("Background")
        {
            overrides.insert(background.path.clone(), missing(if at.0 == edit::REGIMENTAL { NO_REGIMENTAL } else { ROW_LIMIT }));
        }
        if let Some(next) = &slot.view {
            for clicked in icon_paths(entry, &["unit_icon", "invisible_icon", "Background"]) {
                views.insert(clicked.to_owned(), next.clone());
                if !slot.modified.is_empty() {
                    plan.modified_views.insert(format!("{item}/{clicked}"), slot.modified.clone());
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
    own.filter(|own| localisation.defines(own))
        .or_else(|| Some(format!("{key}_short")).filter(|short| localisation.get(short).is_some()))
        .map_or_else(|| loc_or(localisation, key), |candidate| loc_or(localisation, &candidate))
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
    let text = text.ok().filter(|text| !text.is_empty()).unwrap_or_else(|| game_base::fixed5::format_fixed5(value, true, 5));
    Some(match colour {
        Some(colour) => format!("{COLOR}{colour}{text}{COLOR}!"),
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
            } else {
                set_frame_by_name(instance, entry, "special_forces_icon", 2);
            }
            if !paradrop {
                hide_by_name(instance, entry, "can_paradrop_icon");
            } else {
                set_frame_by_name(instance, entry, "can_paradrop_icon", 2);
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Panels {
    experience: Result<i64, String>,
    buttons: super::compose::DesignButtons,
    equipment: equipment::Panel,
    adjusters: Adjusters,
    resources: Result<String, String>,
    production: Result<[i64; 2], String>,
    needs: Result<Vec<Need>, String>,
    priorities: Result<i32, String>,
    save: Result<i64, String>,
    command_power: Result<i64, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Adjusters(Result<Vec<Adjusted>, String>, Option<String>, Option<String>);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Adjusted {
    name: String,
    total: [i64; 3],
    base: Option<[i64; 3]>,
    companies: Vec<(String, [i64; 3])>,
}

fn adjusters_of(art: &Art, template: &Template, layout: Option<&TemplateLayout>, recorded: Result<(Rows<'_>, u32), String>, sheets: &Result<Arc<SubUnitSheets>, GameWindowError>) -> Adjusters {
    let (terrains, unread) = match content_reader_map::terrain::read_definitions(&art.layers) {
        Ok(definitions) => (definitions.categories.iter().map(|category| String::from_utf8_lossy(&category.name).into_owned()).collect::<Vec<_>>(), None),
        Err(why) => (Vec::new(), Some(format!("{NO_TERRAIN}: {why}"))),
    };
    let terrain_count = unread.is_none().then_some(terrains.len());
    let names: Vec<String> = terrains.into_iter().chain(FIXED_ADJUSTERS.map(str::to_owned)).collect();
    let grids = match &template.grids {
        Ok(grids) => grids,
        Err(why) => return Adjusters(Err(why.clone()), unread, None),
    };
    let own = match (layout, recorded) {
        (Some(layout), Ok((rows, scope))) => recorded_adjusters(grids, layout, &rows, scope, terrain_count),
        (_, Err(why)) => Err(format!("{NO_RECORDED_ADJUSTERS}: {why}")),
        (None, Ok(_)) => Err(NOT_READ.to_owned()),
    };
    match (own, sheets) {
        (Ok(own), _) => Adjusters(adjusted(grids, &names, |key, at| own.get(key).and_then(|values| values.get(at).copied()).ok_or_else(|| format!("The recording holds no {} adjuster for sub-unit {key}", names[at]))), unread, None),
        (Err(why), Ok(sheets)) => {
            let adjusted = adjusted(grids, &names, |key, at| {
                let unit = sheets.subunit(key).ok_or_else(|| format!("Sub-unit {key} is not defined in the recorded mod stack, so the template's {} adjuster is not known", names[at]))?;
                let adjuster = unit.sheet.adjuster(&names[at]);
                Ok([adjuster.movement, adjuster.attack, adjuster.defence])
            });
            Adjusters(adjusted, unread, Some(format!("{COUNTRY_BONUSES}: {why}")))
        }
        (Err(why), Err(sheets)) => Adjusters(Err(format!("{why}; {NO_RULES}: {sheets}")), unread, None),
    }
}

fn recorded_adjusters(grids: &[Grid; 3], layout: &TemplateLayout, rows: &Rows<'_>, scope: u32, terrain_count: Option<usize>) -> Result<BTreeMap<String, Vec<[i64; 3]>>, String> {
    let mut own = BTreeMap::new();
    let TemplateLayout { regiments, support, regimental_support } = layout;
    for (grid, cells) in grids.iter().zip([regiments, support, regimental_support]) {
        for (key, cell) in grid.cells.iter().zip(&cells.cells) {
            let (Some(Ok(key)), true) = (key, cell.occupied && cell.token != 0) else { continue };
            let at = if cell.local != 0 { scope } else { SubunitDesignRow::GLOBAL };
            let row = rows.design_row(at, cell.token).ok_or_else(|| format!("{NO_RECORDED_ADJUSTERS}: the recording holds no stat block for sub-unit {key}"))?;
            let Recorded::Value(adjusters) = &row.adjusters else {
                return Err(format!("{NO_RECORDED_ADJUSTERS}: the recording holds none for sub-unit {key}"));
            };
            let terrain: &[_] = match terrain_count {
                Some(count) if count == adjusters.terrain.len() => &adjusters.terrain[..],
                Some(count) => return Err(format!("{NO_RECORDED_ADJUSTERS}: sub-unit {key} has {} terrain adjusters in the recording and the recorded mod stack defines {count} terrain types", adjusters.terrain.len())),
                None => &[],
            };
            let values = terrain.iter().chain(&adjusters.fixed).map(|adjuster| [adjuster.movement, adjuster.attack, adjuster.defence]).collect();
            own.insert(key.clone(), values);
        }
    }
    Ok(own)
}

fn adjusted(grids: &[Grid; 3], names: &[String], of: impl Fn(&str, usize) -> Result<[i64; 3], String>) -> Result<Vec<Adjusted>, String> {
    let keys = |grid: &Grid| grid.cells.iter().flatten().cloned().collect::<Result<Vec<String>, String>>();
    let line = keys(&grids[0])?;
    let companies: Vec<String> = keys(&grids[1])?.into_iter().chain(keys(&grids[2])?).collect();
    let count = i64::try_from(line.len()).unwrap_or(i64::MAX);
    names
        .iter()
        .enumerate()
        .map(|(at, name)| {
            let mut sum = [0_i64; 3];
            for key in &line {
                for (sum, own) in sum.iter_mut().zip(of(key, at)?) {
                    *sum = sum.wrapping_add(own);
                }
            }
            let base = (count > 0).then(|| sum.map(|sum| sum.wrapping_mul(100_000) / count.wrapping_mul(100_000)));
            let mut total = base.unwrap_or_default();
            let mut held = Vec::with_capacity(companies.len());
            for key in &companies {
                let own = of(key, at)?;
                for (total, own) in total.iter_mut().zip(own) {
                    *total = total.wrapping_add(own);
                }
                held.push((key.clone(), own));
            }
            Ok(Adjusted { name: name.clone(), total, base, companies: held })
        })
        .collect()
}

fn resources_of(frame: &DecodedFrame, layout: Option<&TemplateLayout>, scope: u32, sheets: &Result<Arc<SubUnitSheets>, GameWindowError>, strategic: Result<Arc<ResourceDatabase>, String>) -> Result<String, String> {
    let layout = layout.ok_or_else(|| NOT_READ.to_owned())?;
    let sheets = sheets.as_ref().map_err(|why| format!("{NO_RESOURCES}: {why}"))?;
    let strategic = strategic.map_err(|why| format!("{NO_RESOURCES}: {why}"))?;
    let lexical = frame.complete::<tables::LexicalTokens>().map_err(|why| format!("{NO_RESOURCES}: {why}"))?;
    let recorded = frame.complete::<tables::SubunitDesigns>().ok();
    let sources = std::cell::OnceCell::new();
    let authored = |unit: &TemplateSubunit| -> Result<Vec<String>, String> {
        let sources = sources.get_or_init(|| Sources::read(frame).map_err(|why| format!("{NO_RESOURCES}: {why}"))).as_ref().map_err(Clone::clone)?;
        let key = spell(lexical, unit.token).ok_or_else(|| format!("Lexical tokens do not spell sub-unit token {}", unit.token))?;
        let subunit = sheets.subunit(&key).ok_or_else(|| format!("{NO_RESOURCES}: sub-unit {key} is not defined in the recorded mod stack"))?;
        let identity = if unit.local == 0 {
            Definition::Global(unit.token)
        } else {
            let links = frame.complete::<tables::CountryLinks>().map_err(|why| format!("{NO_RESOURCES}: {why}"))?;
            let country = links.binary_search_by_key(&scope, |row| row.id).map(|at| links[at].canonical_slot).map_err(|_| format!("{NO_RESOURCES}: the template's country has no recorded country link"))?;
            Definition::Local { country, token: unit.token }
        };
        let needs = sheets.requirements(identity, subunit, sources).map_err(|why| format!("{NO_RESOURCES}: {why}"))?;
        Ok(needs.iter().map(|(archetype, _)| archetype.clone()).collect())
    };
    let archetypes = needed_archetypes(&template_stats::grouped(layout), scope, recorded, |token| spell(lexical, token), authored)?;
    resource_line(&archetypes, sheets.equipment_content(), &strategic)
}

fn needed_archetypes(units: &[TemplateSubunit], scope: u32, recorded: Option<&[SubunitDesignRow]>, spelled: impl Fn(u32) -> Option<String>, authored: impl Fn(&TemplateSubunit) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let mut archetypes: Vec<String> = Vec::new();
    for unit in units {
        let at = if unit.local != 0 { scope } else { SubunitDesignRow::GLOBAL };
        let row = recorded.and_then(|rows| rows.binary_search_by_key(&(at, unit.token), |row| (row.scope, row.token)).ok().map(|found| &rows[found]));
        let needs = match row {
            Some(row) => row.design.requirements.iter().map(|need| spelled(need.archetype_token).ok_or_else(|| format!("Lexical tokens do not spell equipment token {}", need.archetype_token))).collect::<Result<Vec<String>, String>>()?,
            None => authored(unit)?,
        };
        for need in needs {
            if !archetypes.iter().any(|held| held.eq_ignore_ascii_case(&need)) {
                archetypes.push(need);
            }
        }
    }
    Ok(archetypes)
}

fn resource_line(archetypes: &[String], equipment: &EquipmentDatabase, strategic: &ResourceDatabase) -> Result<String, String> {
    let mut seen: Vec<&[u8]> = Vec::new();
    let mut line = String::new();
    for name in archetypes {
        let held = equipment.get(name).map(|at| &equipment.equipment[at]).ok_or_else(|| format!("{NO_RESOURCES}: equipment {name} is not defined in the recorded mod stack"))?;
        for (resource, _) in &held.resources {
            if seen.contains(&resource.as_slice()) {
                continue;
            }
            seen.push(resource);
            let frame = strategic
                .numbered()
                .iter()
                .find(|declared| declared.token.as_bytes().eq_ignore_ascii_case(resource))
                .and_then(|declared| declared.icon_frame)
                .ok_or_else(|| format!("{NO_RESOURCES}: strategic resource {} has no icon frame in the recorded mod stack", String::from_utf8_lossy(resource)))?;
            line.push_str(&format!("{ICON}resources_strip|{frame} "));
        }
    }
    Ok(line)
}

fn adjuster_sprite(name: &str) -> String {
    format!("GFX_adjuster_{name}_bg")
}

pub(super) fn adjuster_frame(value: i64) -> i32 {
    match value.signum() {
        1 => 1,
        -1 => 2,
        _ => 3,
    }
}

fn country_name(localisation: &Localisation, tag: &str, key: &str) -> String {
    let own = (!tag.is_empty()).then(|| format!("{}_{key}", tag.to_ascii_uppercase()));
    own.filter(|own| localisation.defines(own))
        .or_else(|| localisation.get(key).is_some().then(|| key.to_owned()))
        .map_or_else(|| key.to_owned(), |candidate| loc_or(localisation, &candidate))
}

fn adjuster_tooltips(localisation: &Localisation, tag: &str, adjusted: &Adjusted) -> (GameWindowTooltip, [GameWindowTooltip; 3]) {
    let piece = |key: &str, value: i64| localised_raw(localisation, key, &[("VALUE", Argument::Fixed5(value))]);
    let mut lines = Vec::new();
    for (at, (stat, _)) in ADJUSTED.iter().enumerate() {
        let total = adjusted.total[at];
        if total == 0 {
            continue;
        }
        let key = format!("STAT_ADJUSTER_{stat}");
        let value_key = format!("{key}_VALUE");
        lines.push(format!("{}{}", localised_raw(localisation, &key, &[]), piece(&value_key, total.wrapping_add(100_000))));
        if let Some(base) = adjusted.base {
            let average = piece(&value_key, base[at].wrapping_add(100_000));
            lines.push(localised(localisation, "STAT_ADJUSTER_BASE", &[("VALUE", Argument::Text(&average))]));
            for (company, own) in adjusted.companies.iter().filter(|(_, own)| own[at] != 0) {
                let difference = piece(&format!("{key}_DIFF"), own[at]);
                let name = country_name(localisation, tag, company);
                lines.push(localised(localisation, "STAT_ADJUSTER_BATALION", &[("BATALION", Argument::Text(&name)), ("VALUE", Argument::Text(&difference))]));
            }
        }
    }
    let whole = GameWindowTooltip { title: loc_or(localisation, &adjusted.name), body: (!lines.is_empty()).then(|| lines.join("\n")), detail: None, missing: Vec::new() };
    let icons = std::array::from_fn(|at| {
        let key = format!("STAT_ADJUSTER_{}", ADJUSTED[at].0);
        let title = format!("{}{}", localised_raw(localisation, &key, &[]), piece(&format!("{key}_DIFF"), adjusted.total[at]));
        GameWindowTooltip { title, body: None, detail: None, missing: Vec::new() }
    });
    (whole, icons)
}

#[expect(clippy::too_many_arguments, reason = "the window's adjuster panel and every fact it shows")]
fn adjuster_panel(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation, adjusters: &Adjusters, tag: &str, state: &Drawn) -> Result<(), GameWindowError> {
    let Adjusters(adjusted, unread, inexact) = adjusters;
    if let Some(why) = unread {
        plan.text(ADJUSTER_PANEL, "Terrain", Err(why.clone()));
        plan.warnings.push(why.clone());
    }
    let adjusted = match adjusted {
        Ok(adjusted) => adjusted,
        Err(why) => {
            plan.text(ADJUSTER_PANEL, "Terrain adjusters", Err(why.clone()));
            return Ok(());
        }
    };
    let shown: Vec<&Adjusted> = adjusted.iter().filter(|adjusted| adjusted.total != [0; 3]).collect();
    if shown.is_empty() {
        return Ok(());
    }
    if let Some(why) = inexact {
        plan.warnings.push(why.clone());
    }
    let Some(grid) = find_direct(root, ADJUSTER_GRID) else {
        plan.warnings.push(format!("Window '{WINDOW}' has no '{ADJUSTER_GRID}', so the template's terrain adjusters are not drawn."));
        return Ok(());
    };
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the terrain adjusters are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let Some(entry) = guis.template(ADJUSTER_ENTRY.as_bytes()) else {
        plan.warnings.push(missing_window_refusal(ADJUSTER_ENTRY));
        return Ok(());
    };
    let (columns, slot_height) = grid.grid().map_or((1, 1), |fields| (fields.max_slots[0].max(1) as usize, fields.slot_size.size[1].value.max(1)));
    let area = find_direct(root, ADJUSTER_PANEL).and_then(|panel| layout.regions.iter().find(|region| region.path == panel.path)).map(|region| region.rect);
    let page = area.map_or(1, |rect| ((rect[3] / slot_height as f32) as usize).max(1));
    let rows = shown.len().div_ceil(columns);
    let first = match area {
        Some(rect) => plan.scroll_steps(ADJUSTER_PANEL, rect, rows.saturating_sub(page), page),
        None => 0,
    };
    let visible: Vec<(usize, &Adjusted)> = shown.into_iter().enumerate().skip(first * columns).take(page * columns).collect();
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let slots = visible.iter().map(|&(at, _)| (entry, [(at % columns) as i32, (at / columns - first) as i32]));
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, slots, holder.position).map(|laid| laid.places()).map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    let has = |sprite: &str| state.declared.iter().any(|declared| declared == sprite);
    for ((at, adjusted), place) in visible.into_iter().zip(places) {
        let sprite = adjuster_sprite(&adjusted.name);
        let drawn = has(&sprite);
        let item = format!("{ADJUSTER_PANEL}:{at}");
        let laid = layout_window(entry, resources, viewport, |instance| {
            if drawn {
                set_sprite_by_name(instance, entry, "background", &sprite);
            } else {
                hide_by_name(instance, entry, "background");
            }
            for ((_, icon), value) in ADJUSTED.iter().zip(adjusted.total) {
                set_frame_by_name(instance, entry, icon, adjuster_frame(value));
            }
        })?;
        if !drawn {
            plan.warnings.push(format!("{item}: {sprite} is not in the installed interface or the recorded mods."));
        }
        let (whole, icons) = adjuster_tooltips(localisation, tag, adjusted);
        plan.text(&item, &whole.title, Ok(whole.body.clone().unwrap_or_default()));
        let mut overrides = BTreeMap::new();
        for (name, tooltip) in ["background", "frame"].into_iter().map(|name| (name, whole.clone())).chain(ADJUSTED.iter().map(|(_, icon)| *icon).zip(icons)) {
            if let Some(element) = entry.path_named(name) {
                overrides.insert(element.path.clone(), tooltip);
            }
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views: Default::default(),
            before_part: holder.before,
            parts: holder.place(place, &laid),
            regions: holder.place_regions(place, &laid.regions),
            diagnostics: laid.diagnostics,
            root_window: ADJUSTER_ENTRY.to_owned(),
            path_prefix: format!("{item}/"),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Need {
    key: String,
    now: i32,
    then: i32,
    units: Result<i32, String>,
    stock: Result<i32, String>,
}

fn whole_up(raw: i64) -> i32 {
    i32::try_from((raw / 100_000).wrapping_add(i64::from(raw % 100_000 > 0))).unwrap_or(i32::MAX)
}

fn needs_of(frame: &DecodedFrame, raw: &Raw, layout: Option<&TemplateLayout>, template: u64) -> Result<Vec<Need>, String> {
    let rows = rows(frame)?;
    let layout = layout.ok_or_else(|| NOT_READ.to_owned())?;
    let now = template_stats::needs(&rows, raw.scope, &template_stats::grouped(layout))?;
    let then = template_stats::needs(&rows, raw.scope, &raw.subunits)?;
    let order: BTreeMap<u32, u32> = frame.complete::<tables::LogisticsEquipment>().map(|logistics| logistics.iter().map(|row| (row.token, row.archetype)).collect()).unwrap_or_default();
    let units = frame
        .complete::<tables::Divisions>()
        .map(|divisions| i32::try_from(divisions.iter().filter(|division| division.template == template && division.roster_owner == raw.owner).count()).unwrap_or(i32::MAX))
        .map_err(|why| format!("{NO_DIVISIONS}: {why}"));
    let slot = rows.links.binary_search_by_key(&raw.owner, |row| row.id).ok().map(|at| rows.links[at].canonical_slot);
    let archetypes: BTreeMap<u64, u32> = rows.variants.iter().map(|variant| (variant.id, variant.archetype_token)).collect();
    let stock_of = |archetype: u32| -> Result<i32, String> {
        let stock = frame.complete::<tables::StockByVariant>().map_err(|why| format!("{NO_STOCKPILE}: {why}"))?;
        let slot = slot.ok_or_else(|| NO_STOCKPILE.to_owned())?;
        let mut sum = 0_i64;
        for row in stock.iter().filter(|row| row.slot == slot && archetypes.get(&row.variant) == Some(&archetype)) {
            match &row.amount {
                Recorded::Value(amount) => sum = sum.wrapping_add(*amount),
                _ => return Err(NO_STOCKPILE.to_owned()),
            }
        }
        Ok(whole_up(sum))
    };
    let mut shown: Vec<(u32, usize, Need)> = Vec::new();
    for (position, &(archetype, amount)) in now.iter().enumerate() {
        let now = whole_up(amount);
        if now == 0 {
            continue;
        }
        let then = then.iter().find(|(held, _)| *held == archetype).map_or(0, |&(_, amount)| whole_up(amount));
        let key = spell(rows.lexical, archetype).ok_or_else(|| format!("Lexical tokens do not spell equipment type token {archetype}, which the template needs"))?;
        let need = Need { key, now, then, units: units.clone(), stock: stock_of(archetype) };
        shown.push((order.get(&archetype).copied().unwrap_or(u32::MAX), position, need));
    }
    shown.sort_by_key(|&(order, position, _)| (order, position));
    Ok(shown.into_iter().map(|(_, _, need)| need).collect())
}

fn with_icon(number: i32, change: i32) -> String {
    let icon = equipment_designer::change_icon(false, i64::from(change).wrapping_mul(100_000)).map(|icon| format!("{ICON}{icon} ")).unwrap_or_default();
    format!("{number}{icon}")
}

fn stat_row(localisation: &Localisation, line: &DivisionStat, stats: &Stats) -> StatRow {
    let change = match line.source {
        DivisionSource::Manpower => stats.changes[0],
        DivisionSource::Training => stats.changes[1],
        _ => None,
    };
    let label = label(localisation, line.label_key);
    let (value, body) = match change {
        Some((now, before)) => content_change(&loc_or(localisation, line.label_key), now, before),
        None => (value(localisation, line, stats), localised_stat(localisation, &format!("{}_DESC", line.label_key), None)),
    };
    let tooltip = Some(GameWindowTooltip { title: label.clone(), body, detail: None, missing: value.as_ref().err().cloned().into_iter().collect() });
    StatRow { label, value, tooltip }
}

fn content_change(label: &str, now: i64, before: i64) -> (Result<String, String>, Option<String>) {
    let change = now.wrapping_sub(before);
    let icon = |change: i64| equipment_designer::change_icon(false, change.wrapping_mul(100_000)).map(|icon| format!("{ICON}{icon} ")).unwrap_or_default();
    let colour = if change > 0 { 'R' } else { 'G' };
    let body = (change != 0).then(|| format!("{label}{COLOR}{colour}{change}{}{COLOR}!", icon(change)));
    (Ok(format!("{now}{}", icon(change))), body)
}

fn need_value(need: &Need) -> String {
    if need.now == need.then {
        return need.now.to_string();
    }
    let colour = if need.then < need.now { 'R' } else { 'G' };
    format!("{COLOR}{colour}{}{COLOR}!", with_icon(need.now, need.now.wrapping_sub(need.then)))
}

fn need_row(localisation: &Localisation, tag: &str, need: &Need) -> StatRow {
    let name = country_name(localisation, tag, &need.key);
    let change = need.now.wrapping_sub(need.then);
    let mut missing = Vec::new();
    let body = (change != 0).then(|| {
        let mut lines = vec![with_icon(change, change)];
        match (&need.units, &need.stock) {
            (Ok(units), Ok(stock)) => {
                let total = change.wrapping_mul(*units);
                let end = stock.wrapping_sub(total);
                let end = format!("{COLOR}{}{end}{COLOR}!", if end < 0 { 'R' } else { 'G' });
                lines.push(localised(localisation, EQUIPMENT_CHANGE, &[("UNITS", Argument::Int32(*units)), ("EQ", Argument::Text(&name)), ("TOT", Argument::Int32(total)), ("STOCK", Argument::Int32(*stock)), ("END", Argument::Text(&end))]));
            }
            (Err(why), _) | (_, Err(why)) => missing.push(why.clone()),
        }
        lines.join("\n")
    });
    StatRow { label: short_name(localisation, tag, &need.key), value: Ok(need_value(need)), tooltip: Some(GameWindowTooltip { title: name, body, detail: None, missing }) }
}

struct StatRow {
    label: String,
    value: Result<String, String>,
    tooltip: Option<GameWindowTooltip>,
}

fn scrolled(plan: &mut ComposedPlan, panel: &str, area: Option<[f32; 4]>, slot_height: i32, rows: usize) -> (usize, usize) {
    let Some(rect) = area else { return (0, rows) };
    let page = ((rect[3] / slot_height.max(1) as f32) as usize).max(1);
    (plan.scroll_steps(panel, rect, rows.saturating_sub(page), page), page)
}

#[expect(clippy::too_many_arguments, reason = "one stats panel of the window and every row it shows")]
fn stats_panel(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, panel: &str, lines: &[StatRow], no_stat: String) -> Result<(), GameWindowError> {
    let path = format!("{panel}/stats_grid");
    let grid = find_direct(root, &path).ok_or_else(|| GameWindowError::refused(format!("Window '{WINDOW}' has no '{path}'.")))?;
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the stats are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let entry = guis.template(STAT_ENTRY.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(STAT_ENTRY)))?;
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let slot_height = grid.grid().map_or(1, |fields| fields.slot_size.size[1].value.max(1));
    let area = find_direct(root, panel).and_then(|element| layout.regions.iter().find(|region| region.path == element.path)).map(|region| region.rect);
    let (first, page) = scrolled(plan, panel, area, slot_height, lines.len());
    let rows = (0..page.min(lines.len().saturating_sub(first))).map(|at| (entry, [0, i32::try_from(at).unwrap_or(i32::MAX)]));
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, rows, holder.position)
        .map(|laid| laid.places())
        .map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    for ((index, line), place) in lines.iter().enumerate().skip(first).zip(places) {
        let item = format!("{panel}:{index}");
        let layout = layout_window(entry, resources, viewport, |instance| {
            set_text_by_name(instance, entry, "label", line.label.clone());
            set_text_by_name(instance, entry, "count", line.value.clone().unwrap_or_else(|_| no_stat.clone()));
        })?;
        plan.text(&item, &line.label, line.value.clone());
        let mut overrides = BTreeMap::new();
        if let (Err(why), Some(count)) = (&line.value, find_direct(entry, "count")) {
            overrides.insert(count.path.clone(), missing(why));
        }
        if let Some(tooltip) = &line.tooltip {
            for name in ["label", "count"] {
                if let Some(element) = find_direct(entry, name) {
                    overrides.insert(element.path.clone(), tooltip.clone());
                }
            }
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
