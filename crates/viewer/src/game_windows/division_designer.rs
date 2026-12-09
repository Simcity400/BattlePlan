use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, GameWindowRender, GameWindowTooltip, Made, Prepared, Service, Wanted,
    compose::{collect_template_assets, find_direct, hide_by_name, set_frame_by_name, set_sprite_by_name, set_text_by_name, spell},
    equipment_designer::{loc_or, witnessed_rows, witnessed_single_key},
    facts::{Art, Facts, Reads, View, Window, request_of},
    layout_window, missing_window_refusal,
};
use content_reader_gui::gui::native::{self, Element};
use content_reader_localisation::localisation::Localisation;
use dashboard_text::{catalogue::CachedResult, subunit_requirements::Content as SubUnitSheets};
use replay_data::rows::{LexicalTokenRow, Recorded, TableId, TemplateGrid, TemplateLayout, TemplateSettings, tables};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::atomic::AtomicBool,
};
use viewer_native_gui::native_gui::{self, Assets, Layout, Resources, lifecycle::Instance};

pub const WINDOW: &str = "countrydivisiondesignerview";
pub const SUBJECT: &str = "template:";
const REGIMENT_ENTRY: &str = "designer_division_regiment_slot_entry";
const SUPPORT_ENTRY: &str = "designer_division_support_slot_entry";
const STAT_ENTRY: &str = "designer_stat_entry";
const TABLES: &[TableId] = &[TableId::DivisionTemplates, TableId::DivisionTemplateIcons, TableId::LexicalTokens];
const PRIORITY_ICON: &str = "GFX_division_priority_icon_strip";
const NO_STAT: &str = "DESIGNER_NO_STAT";
const UNIT_ICON_FRAME: i32 = 1;
const NOT_READ: &str = "The template's composition was not read at this hour";
const NO_SETTINGS: &str = "The template's settings were not read at this hour";
const NO_WIDTH: &str = "The template's base combat width was not recorded at this hour";
const HIDDEN: [&str; 25] = [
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
    "designerregimentswindow",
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
const HQ_HIDDEN: [&str; 10] = ["division_title", "division_composition_label", "combat_width_view", "hq_view/division_equipment_btn", "hq_view/equipment_warning", "hq_view/can_paradrop_icon", "hq_view/special_forces_icon", "hq_view/divisions/expand_button", "hq_view/deploy_cost_container", "hq_view/deploy_time_container"];
const PRIORITY_BUTTONS: [&str; 4] = ["division_priority_bg", "priority_button_1", "priority_button_2", "priority_button_3"];
const HEADLINE: [(&str, &str); 4] = [("hardness_stat/stat_text", "hardness"), ("org_stat/stat_text", "organisation"), ("strength_stat/stat_text", "hp"), ("speed_stat/stat_text", "speed")];

#[derive(Clone, Copy)]
enum Source {
    Shown(&'static str),
    Manpower,
    Training,
    Width,
}

const BASE_STATS: [(&str, Source); 12] = [
    ("STAT_COMMON_MAXIMUM_SPEED", Source::Shown("speed")),
    ("STAT_COMMON_MAX_STRENGTH", Source::Shown("hp")),
    ("STAT_COMMON_MAX_ORG", Source::Shown("organisation")),
    ("STAT_ARMY_DEFAULT_MORALE", Source::Shown("recovery-rate")),
    ("STAT_ARMY_RECON", Source::Shown("reconnaissance")),
    ("STAT_ARMY_SUPRESSION", Source::Shown("suppression")),
    ("STAT_COMMON_WEIGHT", Source::Shown("weight")),
    ("STAT_ARMY_SUPPLY_CONSUMPTION", Source::Shown("supply-use")),
    ("STAT_COMMON_RELIABILITY", Source::Shown("reliability")),
    ("STAT_COMMON_RELIABILITY_FACTOR", Source::Shown("reliability-factor")),
    ("STAT_ARMY_CASUALTY_TRICKLEBACK", Source::Shown("trickleback")),
    ("STAT_ARMY_EXPERIENCE_LOSS_FACTOR", Source::Shown("experience-loss")),
];
const COMBAT_STATS: [(&str, Source); 11] = [
    ("STAT_ARMY_SOFT_ATTACK", Source::Shown("soft-attack")),
    ("STAT_ARMY_HARD_ATTACK", Source::Shown("hard-attack")),
    ("STAT_AIR_ATTACK", Source::Shown("air-attack")),
    ("STAT_ARMY_DEFENSE", Source::Shown("defense")),
    ("STAT_ARMY_BREAKTHROUGH", Source::Shown("breakthrough")),
    ("STAT_COMMON_ARMOR", Source::Shown("armor")),
    ("STAT_COMMON_PIERCING", Source::Shown("piercing")),
    ("STAT_ARMY_INITIATIVE", Source::Shown("initiative")),
    ("STAT_ARMY_ENTRENCHMENT", Source::Shown("entrenchment")),
    ("STAT_ARMY_EQUIPMENT_CAPTURE_FACTOR", Source::Shown("equipment-capture")),
    ("DESIGNER_COMBATWIDTH", Source::Width),
];
const EQUIPMENT_STATS: [(&str, Source); 4] = [
    ("DESIGNER_MANPOWER", Source::Manpower),
    ("DESIGNER_TRAINING_TIME", Source::Training),
    ("STAT_ARMY_FUEL_CAPACITY", Source::Shown("fuel-capacity")),
    ("STAT_COMMON_FUEL_CONSUMPTION", Source::Shown("fuel-usage")),
];
const COST: &str = "production-cost";
const OTHER_HOUR: &str = "The table showed this template's designer stats at another date; open the template from the table again to read them at this date";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shown {
    pub template: u64,
    pub hour: i32,
    pub stats: Vec<(String, Result<String, String>)>,
}

#[derive(Hash)]
pub struct Read {
    pub frames: Reads,
    pub shown: Shown,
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

fn read_template(frame: &replay_frame::frame::DecodedFrame, id: u64) -> Result<Template, GameWindowError> {
    let roster = witnessed_single_key::<tables::DivisionTemplates, _>(frame, id, |row| row.template)
        .map_err(|why| GameWindowError::refused(format!("Division templates are not recorded at this hour: {why}")))?
        .ok_or_else(|| GameWindowError::refused(format!("Division template {id} is not recorded at this hour.")))?;
    let name = match (std::str::from_utf8(&roster.name), &roster.name_key) {
        (Ok(name), _) if !name.is_empty() => Ok(name.to_owned()),
        (_, Recorded::Value(key)) if !key.is_empty() => Err(String::from_utf8_lossy(key).into_owned()),
        _ => Err(String::new()),
    };
    let icons = witnessed_single_key::<tables::DivisionTemplateIcons, _>(frame, id, |row| row.template).map_err(|why| format!("{NOT_READ}: {why}"));
    let lexical = witnessed_rows::<tables::LexicalTokens>(frame).map(|(rows, _)| rows);
    let row = match icons {
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(NOT_READ.to_owned()),
        Err(why) => Err(why),
    };
    let grids = row.clone().and_then(|row| match (&row.layout, &lexical) {
        (_, Err(why)) => Err(format!("Sub-unit names are not recorded at this hour: {why}")),
        (Recorded::Value(Some(layout)), Ok(lexical)) => {
            let TemplateLayout { regiments, support, regimental_support } = layout.as_ref();
            Ok([grid(regiments, lexical), grid(support, lexical), grid(regimental_support, lexical)])
        }
        _ => Err(NOT_READ.to_owned()),
    });
    let settings: Result<&TemplateSettings, String> = row.clone().and_then(|row| match &row.settings {
        Recorded::Value(Some(settings)) => Ok(settings.as_ref()),
        _ => Err(NO_SETTINGS.to_owned()),
    });
    let width = row.clone().and_then(|row| match row.base_width {
        Recorded::Value(Some(raw)) => Ok(fixed5(raw)),
        _ => Err(NO_WIDTH.to_owned()),
    });
    Ok(Template {
        name,
        hq: settings.as_ref().is_ok_and(|settings| settings.is_army_hq != 0),
        priority: settings.as_ref().ok().map(|settings| settings.priority),
        custom_icon: row.as_ref().map_or(-1, |row| row.custom_icon),
        unit: row.as_ref().map_or_else(|_| String::new(), |row| String::from_utf8_lossy(&row.priority_unit_name).into_owned()),
        grids,
        width,
        manpower: settings.as_ref().map(|settings| settings.total_manpower.to_string()).map_err(Clone::clone),
        training: settings.as_ref().map(|settings| settings.training_time.to_string()).map_err(Clone::clone),
    })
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

struct State {
    units: BTreeMap<String, Unit>,
    template_sprite: String,
}

fn stat<'a>(shown: &'a Shown, hour: i32, key: &str) -> Result<&'a str, String> {
    if shown.hour != hour {
        return Err(OTHER_HOUR.to_owned());
    }
    match shown.stats.iter().find(|(name, _)| name == key) {
        Some((_, Ok(value))) => Ok(value),
        Some((_, Err(why))) => Err(why.clone()),
        None => Err(format!("The table holds no {key} for this template")),
    }
}

fn value(source: Source, template: &Template, shown: &Shown, hour: i32) -> Result<String, String> {
    match source {
        Source::Shown(key) => stat(shown, hour, key).map(str::to_owned),
        Source::Manpower => template.manpower.clone(),
        Source::Training => template.training.clone(),
        Source::Width => template.width.clone(),
    }
}

fn label(localisation: &Localisation, key: &str) -> String {
    loc_or(localisation, key).trim().trim_end_matches(':').trim().to_owned()
}

fn made(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool, wanted: Wanted) -> Result<Made, GameWindowError> {
    let read = facts.get::<Read>()?;
    let asked = facts.asked();
    let request = request_of(facts, view, serde_json::json!({ "template": read.shown.template }));
    let frame = service.frame_through(&read.frames.0, &request, service.capture_generation(&asked.recording), asked.branch, TABLES)?;
    let template = read_template(&frame, read.shown.template)?;
    let sheets = art.layers.derived::<CachedResult<SubUnitSheets>>().get_or_init(|| SubUnitSheets::load(&art.layers)).map_err(|why| GameWindowError::refused(format!("Sub-unit definitions are not readable from the recorded mod stack: {why}")));
    let shown = &read.shown;
    let hour = asked.hour;
    let overrides = BTreeMap::new();
    service.made_from_layers(
        wanted,
        art.window_key(WINDOW),
        &art.layers,
        art.params(WINDOW, facts, view, &["close_button"], &overrides),
        cancel,
        |shared| {
            let mut assets = Assets::default();
            collect_template_assets(shared.guis.as_ref(), shared.localisation.as_ref(), &[REGIMENT_ENTRY, SUPPORT_ENTRY, STAT_ENTRY], &mut assets);
            let declared = |sprite: &str| shared.registry.sprite(sprite.as_bytes()).is_some();
            let mut units = BTreeMap::new();
            for key in template.grids.iter().flatten().flat_map(|grid| &grid.cells).flatten().flatten() {
                if units.contains_key(key) {
                    continue;
                }
                let name = Ok(loc_or(shared.localisation.as_ref(), key));
                let sprite = match &sheets {
                    Ok(sheets) => sheets.subunit(key).map(|unit| format!("GFX_unit_{}_icon_medium", unit.sprite)).filter(|sprite| declared(sprite)),
                    Err(_) => None,
                };
                if let Some(sprite) = &sprite {
                    assets.sprites.insert(sprite.as_bytes().to_vec());
                }
                units.insert(key.clone(), Unit { name, sprite });
            }
            let template_sprite = template_sprite(&template, &declared);
            for sprite in [template_sprite.as_str(), PRIORITY_ICON] {
                assets.sprites.insert(sprite.as_bytes().to_vec());
            }
            let mut digest = std::collections::hash_map::DefaultHasher::new();
            (&template, shown, hour, &units.values().collect::<Vec<_>>(), &template_sprite).hash(&mut digest);
            let mut fingerprint = facts.fingerprint();
            fingerprint[..8].copy_from_slice(&digest.finish().to_le_bytes());
            Ok(Prepared { assets, state: State { units, template_sprite }, fingerprint: Some(fingerprint) })
        },
        |root, _, _, localisation, instance, tooltips, state| configure(root, localisation, instance, tooltips, &template, shown, hour, state),
        |plan, layout, root, guis, resources, localisation, state| {
            plan.title = Some(display_name(&template, localisation));
            if let Err(why) = &sheets {
                plan.warnings.push(why.to_string());
            }
            match &template.grids {
                Ok([regiments, support, regimental]) => {
                    let (lead, rest) = regiments_split(regiments, template.hq);
                    if template.hq {
                        slots(plan, layout, root, guis, resources, "subunits_hq/regiments_grid_lead", REGIMENT_ENTRY, &lead, state)?;
                        slots(plan, layout, root, guis, resources, "subunits_hq/regiments_grid", REGIMENT_ENTRY, &rest, state)?;
                        slots(plan, layout, root, guis, resources, "subunits_hq/support_grid", SUPPORT_ENTRY, &in_a_row(support), state)?;
                    } else {
                        slots(plan, layout, root, guis, resources, "subunits/regiments_grid", REGIMENT_ENTRY, &placed(regiments), state)?;
                        slots(plan, layout, root, guis, resources, "subunits/support_grid", SUPPORT_ENTRY, &placed(support), state)?;
                        slots(plan, layout, root, guis, resources, "subunits/regiment_support_grid", REGIMENT_ENTRY, &placed(regimental), state)?;
                    }
                }
                Err(why) => plan.text(if template.hq { "subunits_hq" } else { "subunits" }, "Composition", Err(why.clone())),
            }
            for (panel, lines) in [("info/base_stats", &BASE_STATS[..]), ("info/combat_stats", &COMBAT_STATS[..]), ("info/equipment_stats", &EQUIPMENT_STATS[..])] {
                stats(plan, layout, root, guis, resources, localisation, panel, lines, &template, shown, hour)?;
            }
            Ok(())
        },
    )
}

type Slot = ([i32; 2], Option<Result<String, String>>);

fn placed(grid: &Grid) -> Vec<Slot> {
    let mut out = Vec::new();
    for column in 0..grid.columns {
        for row in 0..grid.rows {
            let index = usize::try_from(column.saturating_mul(grid.rows).saturating_add(row)).unwrap_or(usize::MAX);
            out.push(([column, row], grid.cells.get(index).cloned().flatten()));
        }
    }
    out
}

fn in_a_row(grid: &Grid) -> Vec<Slot> {
    placed(grid).into_iter().enumerate().map(|(at, (_, cell))| ([i32::try_from(at).unwrap_or(i32::MAX), 0], cell)).collect()
}

fn regiments_split(grid: &Grid, hq: bool) -> (Vec<Slot>, Vec<Slot>) {
    if !hq {
        return (Vec::new(), Vec::new());
    }
    let mut all = in_a_row(grid).into_iter();
    let lead = all.next().map(|(_, cell)| vec![([0, 0], cell)]).unwrap_or_default();
    let rest = all.enumerate().map(|(at, (_, cell))| ([i32::try_from(at).unwrap_or(i32::MAX), 0], cell)).collect();
    (lead, rest)
}

fn display_name(template: &Template, localisation: &Localisation) -> String {
    match &template.name {
        Ok(name) => name.clone(),
        Err(key) if !key.is_empty() => loc_or(localisation, key),
        Err(_) => super::DASH.to_owned(),
    }
}

fn missing(why: &str) -> GameWindowTooltip {
    GameWindowTooltip { title: super::DASH.to_owned(), body: None, detail: None, missing: vec![why.to_owned()] }
}

#[expect(clippy::too_many_arguments, reason = "the window's root, its instance and every fact it shows")]
fn configure(root: &Element, localisation: &Localisation, instance: &mut Instance, tooltips: &mut BTreeMap<String, GameWindowTooltip>, template: &Template, shown: &Shown, hour: i32, state: &State) {
    let no_stat = loc_or(localisation, NO_STAT);
    for name in HIDDEN {
        hide_by_name(instance, root, name);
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
        let shown_value = stat(shown, hour, key);
        set_text_by_name(instance, root, path, shown_value.as_ref().map_or_else(|_| no_stat.clone(), |value| (*value).to_owned()));
        if let (Err(why), Some(element)) = (shown_value, find_direct(root, path)) {
            tooltips.insert(element.path.clone(), missing(&why));
        }
    }
    let width_path = if template.hq { "hq_overlay_images/combat_width_view_hq/combat_width_text" } else { "combat_width_view/combat_width_text" };
    set_text_by_name(instance, root, width_path, template.width.clone().unwrap_or_else(|_| no_stat.clone()));
    let cost = stat(shown, hour, COST);
    set_text_by_name(instance, root, "production_value", cost.as_ref().map_or_else(|_| no_stat.clone(), |value| (*value).to_owned()));
    for (path, value) in [(width_path, template.width.as_ref().map(|_| ())), ("production_value", cost.as_ref().map(|_| ()))] {
        if let (Err(why), Some(element)) = (value, find_direct(root, path)) {
            tooltips.insert(element.path.clone(), missing(why));
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "one grid of the window, its entry and the composed plan")]
fn slots(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, path: &str, entry_name: &str, cells: &[Slot], state: &State) -> Result<(), GameWindowError> {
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
    let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, cells.iter().map(|(slot, _)| (entry, *slot)), holder.position)
        .map(|laid| laid.places())
        .map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    for (index, ((_, cell), place)) in cells.iter().zip(places).enumerate() {
        let unit = cell.as_ref().map(|cell| cell.as_ref().map(|key| state.units.get(key)));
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
                    hide_by_name(instance, entry, "unit_icon");
                }
            }
        })?;
        let mut overrides = BTreeMap::new();
        if let (Some(Ok(Some(Unit { name: Ok(name), sprite: Some(_) }))), Some(icon)) = (&unit, find_direct(entry, "unit_icon")) {
            overrides.insert(icon.path.clone(), GameWindowTooltip { title: name.clone(), body: None, detail: None, missing: Vec::new() });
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
fn stats(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation, panel: &str, lines: &[(&str, Source)], template: &Template, shown: &Shown, hour: i32) -> Result<(), GameWindowError> {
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
    for (index, ((key, source), place)) in lines.iter().zip(places).enumerate() {
        let name = label(localisation, key);
        let shown_value = value(*source, template, shown, hour);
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
        let wide = placed(&grid(5, 3, &[0, 4]));
        assert_eq!(wide.len(), 15, "a 5 \u{d7} 3 grid draws fifteen slots, never a fixed 5 \u{d7} 5");
        assert_eq!(wide[0], ([0, 0], Some(Ok("unit0".to_owned()))));
        assert_eq!(wide[4], ([1, 1], Some(Ok("unit4".to_owned()))), "cells are held column by column");
        assert_eq!(wide[1].1, None, "an empty slot stays empty");
        let column = placed(&grid(1, 4, &[0]));
        assert_eq!(column.iter().map(|(slot, _)| *slot).collect::<Vec<_>>(), [[0, 0], [0, 1], [0, 2], [0, 3]], "a one-column support grid stays a column");
        let (lead, rest) = regiments_split(&grid(1, 4, &[0, 1, 2]), true);
        assert_eq!(lead, vec![([0, 0], Some(Ok("unit0".to_owned())))], "an army headquarters leads with its first battalion");
        assert_eq!(rest.iter().map(|(slot, _)| *slot).collect::<Vec<_>>(), [[0, 0], [1, 0], [2, 0]], "and lays the others out in a row");
    }

    #[test]
    fn stats_from_the_table_are_shown_only_at_the_hour_the_table_read_them() {
        let shown = Shown { template: 7, hour: 10, stats: vec![("soft-attack".to_owned(), Ok("13.8".to_owned())), ("hp".to_owned(), Err("not recorded".to_owned()))] };
        assert_eq!(stat(&shown, 10, "soft-attack"), Ok("13.8"));
        assert_eq!(stat(&shown, 10, "hp"), Err("not recorded".to_owned()), "a stat the table could not read keeps its reason");
        assert!(stat(&shown, 11, "soft-attack").is_err(), "a window following playback never shows another hour's stats as its own");
        assert!(stat(&shown, 10, "armor").is_err(), "a stat the table did not send is not recorded, never zero");
    }
}
