use viewer_foundation::tables::whole_rows;
use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, GameWindowRegion,
    GameWindowRender, GameWindowRequest, GameWindowTooltip, Made, Prepared, RenderParams, Service,
    Wanted, WindowCacheKey, container_holder, layout_window,
    facts::{Art, Facts, View, Window, context_of, request_of, subject_of},
};
use super::compose::{disable_by_name, find_direct, hide_by_name, hide_every, set_text_by_name, spell};
use content_reader_defines::defines;
use replay_country_names::equipment_countries as graphics_countries;
use content_reader_gui::gui::native::{self, Element, Fields, Kind};
use content_reader_image::native::Decode;
use content_reader_key_names::{
    equipment::{Database, Equipment, ModularDesigner, category_families},
    resources::Resources as ResourceDatabase,
};
use content_reader_layers::{ResolveOptions, ResolvedLayers, content::ResolvedContent};
use content_reader_localisation::localisation::{Argument, Localisation};
use content_reader_parser::parser::c_string;
use content_art::{
    equipment_icon::{Icon, IconHour, variant_icon},
    resolver::{ArtProvenance, NativeIconResolution, resolve_native_equipment_icon},
};
use dashboard_text::metadata::link_slot;
use designer_rules::{Candidate, Design};
use replay_data::rows::{
    CountryEquipmentModuleRow, IndustrialOrganisationRow, LexicalTokenRow, Recorded, SubunitDesignRow, TableId, TableSchema,
    VariantDefinitionRow, VariantDesignState, VariantModuleRow, VariantStatsRow, VariantUpgradeRow,
    tables,
};
use replay_frame::frame::{DecodedFrame, TableView};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, atomic::AtomicBool},
};
use viewer_native_gui::native_gui::{
    self, Assets, Layout, Resources, lifecycle::Instance,
};
use viewer_native_gui::native_text::{COLOR, ICON};

mod adjusters;
mod company;
mod conversion;
mod designer_rules;
pub mod edit;
mod gallery;
mod naval;
mod picker;
mod roles;
mod teams;

const FIXED5_SCALE: f64 = 100_000.0;
const NOT_RECORDED_VALUE: &str = super::BLANK_VALUE;
const NOT_RECORDED_TOOLTIP: &str =
    "Not recorded: this stat is not recorded in the current recording format and is never guessed.";

pub(super) const REQUIRED_TABLES: &[TableId] = &[
    TableId::VariantDefinitions,
    TableId::AvailableEquipmentVariants,
    TableId::VariantModules,
    TableId::VariantUpgrades,
    TableId::VariantStats,
    TableId::SimulationFeatures,
    TableId::LexicalTokens,
    TableId::Countries,
    TableId::CountryLinks,
    TableId::CountryAppearance,
    TableId::ReservedCountryNaming,
    TableId::PoliticalParties,
    TableId::Politics,
    TableId::Factions,
    TableId::FactionMembers,
    TableId::States,
    TableId::IndustrialOrganisations,
    TableId::IndustrialOrganisationDetails,
    TableId::DesignOrganisationLiveness,
    TableId::SubunitDesigns,
    TableId::VariantBonusSnapshots,
    TableId::ResearchTechnologies,
    TableId::CompletedFocuses,
    TableId::TechnologyDefinitions,
    TableId::CountryEquipmentModules,
    TableId::CountryUnitBonuses,
    TableId::ModifierDefinitions,
    TableId::DesignCountryModifiers,
    TableId::DesignCountryTemplates,
    TableId::CountryExperience,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum UpgradeDomain {
    Land,
    Air,
    Naval,
}

impl UpgradeDomain {
    pub(crate) fn sub_window(self) -> &'static str {
        match self {
            Self::Land => "land_equipment_designer_view",
            Self::Air => "air_equipment_designer_view",
            Self::Naval => "naval_equipment_designer_view",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DesignerKind {
    Ship,
    Tank,
    Plane,
    Upgrade(UpgradeDomain),
}

impl DesignerKind {
    pub fn window_name(self) -> &'static str {
        match self {
            Self::Ship => "countryequipmentdesignerview",
            Self::Tank => "tank_designer_view",
            Self::Plane => "plane_designer_view",
            Self::Upgrade(_) => "equipment_upgrade_designer_window",
        }
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::Ship => "SHIP_DESIGNER_TITLE",
            Self::Tank => "TANK_DESIGNER_TITLE",
            Self::Plane => "PLANE_DESIGNER_TITLE",
            Self::Upgrade(_) => "DESIGNER_CREATE_VARIANT",
        }
    }

    pub(crate) fn is_modular(self) -> bool {
        !matches!(self, Self::Upgrade(_))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    variant: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    design_name: Option<String>,
    #[serde(default)]
    name_caret: Option<usize>,
    #[serde(default)]
    saved_edit: Option<String>,
    #[serde(default)]
    unlocked_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SlotIcon {
    Fitted {
        slot: String,
        module: String,
        sprite: String,
    },
    Empty {
        slot: String,
        sprite: String,
    },
    Unknown {
        slot: String,
        sprite: String,
        reason: String,
    },
    Locked {
        sprite: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RecordedStats {
    Available {
        values: [Option<i64>; 10],
        residuals: BTreeMap<usize, i64>,
    },
    MissingRow {
        residuals: BTreeMap<usize, i64>,
    },
    Unavailable {
        reason: String,
        residuals: BTreeMap<usize, i64>,
    },
}

impl RecordedStats {
    fn lane(&self, index: usize) -> Option<i64> {
        match self {
            Self::Available { values, .. } => values[index],
            Self::MissingRow { .. } | Self::Unavailable { .. } => None,
        }
    }

    fn residual(&self, keyword: &str) -> Option<i64> {
        let idx = stat_index(keyword.as_bytes())?;
        let map = match self {
            Self::Available { residuals, .. }
            | Self::MissingRow { residuals }
            | Self::Unavailable { residuals, .. } => residuals,
        };
        map.get(&idx).copied()
    }

    fn missing_reason(&self) -> String {
        match self {
            Self::Available { .. } => {
                "Not recorded: this stat was withheld or not recorded for this design at this hour."
                    .to_owned()
            }
            Self::MissingRow { .. } => {
                "Not recorded: this design has no variant stats row at this hour.".to_owned()
            }
            Self::Unavailable { reason, .. } => {
                format!("Not recorded: variant stats are unavailable at this hour ({reason}).")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FittedSlot {
    Resolved(FittedModule),
    Unresolved { token: u32, reason: String },
}

#[derive(Clone, Debug, Hash)]
enum RecordedModules {
    Available {
        slots: BTreeMap<String, FittedSlot>,
        unattributed_unresolved: Option<String>,
    },
    Unavailable(String),
}

#[derive(Clone, Debug, Hash)]
enum RecordedUpgrades {
    Available {
        entries: Vec<(String, Option<u8>)>,
        unresolved_reason: Option<String>,
    },
    Unavailable {
        keys: Vec<String>,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RecordedResource {
    pub key: Option<String>,
    pub token: u32,
    pub amount: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RecordedMio {
    None,
    Resolved(ResolvedMio),
    Unresolved {
        id: u64,
        trait_count: Option<i32>,
        reason: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct SubunitFigures {
    pub max_strength: Option<i64>,
    pub supply_consumption: Option<i64>,
    pub composed: BTreeMap<usize, i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatLine {
    pub label_key: &'static str,
    pub stat: Option<usize>,
    pub raw: Option<i64>,
    pub value: Option<String>,
    pub detail: Option<String>,
    pub change: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatColumns {
    pub base: Vec<StatLine>,
    pub combat: Vec<StatLine>,
    pub misc: Vec<StatLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ResolvedMio {
    name: String,
    sprite: Option<String>,
    trait_count: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FittedModule {
    module: String,
    category: String,
    gui_category: String,
}

#[derive(Clone, Debug, Hash)]
enum ResolvedEquipmentIcon {
    Ready {
        icon: Icon,
        provenance: ArtProvenance,
    },
    Missing {
        reason: String,
    },
    Refused {
        reason: String,
        construct: String,
    },
    Failed {
        reason: String,
    },
    NoneExpected,
}

#[derive(Clone, Debug, Hash)]
struct EquipmentDesignData {
    kind: DesignerKind,
    tag: String,
    equipment_key: String,
    archetype_key: String,
    air_map_icon_frame: i32,
    category_mask: u64,
    base_name: String,
    version_suffix: String,
    append_version: bool,
    auto_upgraded: Option<bool>,
    design_state_reason: Option<String>,
    naming_group: Option<String>,
    niche_frame: Option<i32>,
    mio: RecordedMio,
    teams: Option<Vec<teams::Team>>,
    team_upgrade: Result<Option<u64>, String>,
    module_slots: Vec<(String, String)>,
    fitted_modules: RecordedModules,
    mission_deltas: BTreeMap<u32, BTreeMap<usize, i64>>,
    upgrades: RecordedUpgrades,
    stats: RecordedStats,
    figures: Option<SubunitFigures>,
    manpower: Option<i32>,
    build_cost: Option<i64>,
    conversion: Option<conversion::Cost>,
    build_resources: Option<Vec<RecordedResource>>,
    extra_warnings: Vec<String>,
    licensed: bool,
    editing: Editing,
    compared: Option<Compared>,
    sources: Result<StatSources, String>,
    ship_scale: Option<Result<ShipScale, String>>,
    naval: Option<naval::Readings>,
    factory_speed: Result<i64, String>,
    subunit: Option<Result<SubunitPart, String>>,
    restricted: Option<Result<ProductionCostCap, String>>,
    experience: Option<Result<i64, String>>,
    save: Option<Result<i64, String>>,
    upgrade_save: Option<Result<edit::UpgradeSave, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SubunitPart {
    key: String,
    stats: Vec<i64>,
    support: bool,
    fuel_factor: i64,
    equipment: BTreeMap<usize, i64>,
    limits: Result<designer_rules::Limits, String>,
    bonuses: Result<Vec<SubunitBonus>, String>,
    technologies: Result<Vec<Result<SubunitBonus, String>>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SubunitBonus {
    name: BonusName,
    scale: i64,
    steps: Vec<BTreeMap<usize, i64>>,
}

impl SubunitPart {
    fn stat(&self, index: usize, bonus: Option<&SubunitBonus>) -> Result<Option<i64>, String> {
        let Some(&equipment) = self.equipment.get(&index) else { return Ok(None) };
        let limits = if index == designer_rules::CASUALTY_TRICKLEBACK {
            self.limits.clone()?
        } else {
            designer_rules::Limits { max_casualty_trickleback: i64::MAX }
        };
        let mut stats = self.stats.clone();
        if let Some(bonus) = bonus {
            for step in &bonus.steps {
                designer_rules::add_scaled(&mut stats, step, bonus.scale, limits);
            }
        }
        let shown = designer_rules::designer_stat(designer_rules::Subunit { stats: &stats, support: self.support, fuel_factor: self.fuel_factor }, index, equipment);
        Ok(Some(designer_rules::limited_stat(index, shown, limits)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum BonusName {
    Key(String),
    Country(String),
    Doctrine(String),
    Empty,
    Unknown(String),
}

fn bonus_name(row: &replay_data::rows::CountryUnitBonusRow, lexical: &[LexicalTokenRow], doctrines: &dyn Fn() -> Result<Arc<content_reader_military::doctrines::Database>, String>) -> BonusName {
    if !row.label.is_empty() {
        return BonusName::Key(String::from_utf8_lossy(c_string(&row.label)).into_owned());
    }
    if row.source_id == engine_executable::fixed_tokens::FixedToken::NullDefinition.id() {
        return BonusName::Empty;
    }
    let (kind, registry) = match row.source_kind {
        1 => return spell(lexical, row.source_id).map_or_else(|| BonusName::Unknown(format!("a sub-unit bonus named by token {}, which has no recorded spelling", row.source_id)), BonusName::Key),
        3 | 6 => (0, "grand doctrine"),
        4 | 5 => (1, "sub-doctrine"),
        _ => return BonusName::Empty,
    };
    let Some(token) = spell(lexical, row.source_id) else {
        return BonusName::Unknown(format!("a sub-unit bonus from the {registry} of token {}, which has no recorded spelling", row.source_id));
    };
    let database = match doctrines() {
        Ok(database) => database,
        Err(why) => return BonusName::Unknown(format!("a sub-unit bonus from the {registry} {token}, whose doctrines the mod stack does not give ({why})")),
    };
    match database.name(kind, token.as_bytes()) {
        Ok(Some(name)) => BonusName::Doctrine(String::from_utf8_lossy(&name.value).into_owned()),
        Ok(None) => BonusName::Empty,
        Err(why) => BonusName::Unknown(format!("a sub-unit bonus from the {registry} {token}, whose name cannot be read ({why})")),
    }
}

fn unit_bonus_steps(row: &replay_data::rows::CountryUnitBonusRow, token: u32, categories: &[u32]) -> Vec<BTreeMap<usize, i64>> {
    let exact = row.targets.iter().find(|target| !target.category && target.token == token);
    let by_category = categories.iter().filter_map(|&category| row.targets.iter().find(|target| target.category && target.token == category));
    exact
        .into_iter()
        .chain(by_category)
        .map(|target| {
            let mut added = BTreeMap::new();
            for stat in &target.stats {
                let held: &mut i64 = added.entry(stat.selector as usize).or_default();
                *held = held.wrapping_add(stat.value_raw);
            }
            added
        })
        .collect()
}

fn technology_bonus_stats(blocks: &[&content_reader_parser::parser::Item]) -> BTreeMap<usize, i64> {
    use engine_executable::native_values::equipment_variant::{MAX_STAT_COUNT, MAX_STRENGTH_FACTOR_NATIVE, STAT_COUNT};
    let rotated = stat_metadata().len() == MAX_STAT_COUNT;
    let mut added = BTreeMap::new();
    for item in blocks.iter().flat_map(|block| block.value.items().unwrap_or_default()) {
        let Some(native) = item.keyword().and_then(|key| unit_bonus_stat_index(&key.folded())) else { continue };
        let Some(value) = content_reader_script::modifiers::read_fixed5(item) else { continue };
        let index = match native {
            MAX_STRENGTH_FACTOR_NATIVE if rotated => STAT_COUNT,
            native if rotated && native > MAX_STRENGTH_FACTOR_NATIVE => native - 1,
            native => native,
        };
        added.insert(index, value);
    }
    added
}

fn technology_steps(definition: &content_reader_military::technology::Definition, subunit: &str, categories: &[String]) -> Vec<BTreeMap<usize, i64>> {
    let blocks = |name: &str| -> Vec<&content_reader_parser::parser::Item> {
        definition.unit_bonus.iter().filter(|block| block.keyword().is_some_and(|key| key.folded().eq_ignore_ascii_case(name.as_bytes()))).collect()
    };
    let exact = blocks(subunit);
    let mut steps = Vec::new();
    if !exact.is_empty() {
        steps.push(technology_bonus_stats(&exact));
    }
    for category in categories {
        let held = blocks(category);
        if !held.is_empty() {
            steps.push(technology_bonus_stats(&held));
        }
    }
    steps
}

fn technology_name(definition: &content_reader_military::technology::Definition, catalog: &content_reader_military::technology::Catalog, dlc_mask: Option<u32>, withheld: Option<&content_reader_layers::content::reach::Catalogue>) -> BonusName {
    let id = String::from_utf8_lossy(c_string(&definition.id)).into_owned();
    let mut equipment = Vec::new();
    if !definition.small_layout {
        for entry in &definition.equipment {
            if entry.keyword_is("limit") {
                return BonusName::Unknown(format!("the technology {id}'s line, whose name a limit on the equipment it enables decides"));
            }
            let Some(name) = entry.value.scalar() else {
                return BonusName::Unknown(format!("the technology {id}'s line, whose enabled equipment cannot be read"));
            };
            if let Some(why) = withheld.and_then(|withheld| withheld.key(&String::from_utf8_lossy(c_string(name))).err()) {
                return BonusName::Unknown(format!("the technology {id}'s line: {why}"));
            }
            let Some(index) = catalog.equipment.get(name) else {
                if let Some(why) = withheld.and_then(|withheld| withheld.miss().err()) {
                    return BonusName::Unknown(format!("the technology {id}'s line: {why}"));
                }
                continue;
            };
            if catalog.equipment.category(&catalog.equipment.equipment[index]) & 0x200 != 0 {
                match dlc_mask {
                    Some(mask) if mask & 0x80 == 0 => continue,
                    Some(_) => {}
                    None => return BonusName::Unknown(format!("the technology {id}'s line, whose name the active DLC decides and the recording does not give at this hour")),
                }
            }
            if !equipment.contains(&index) {
                equipment.push(index);
            }
        }
    }
    let key = match equipment.as_slice() {
        [only] => String::from_utf8_lossy(c_string(&catalog.equipment.equipment[*only].name)).into_owned(),
        _ if !definition.parent.is_empty() => String::from_utf8_lossy(c_string(&definition.parent)).into_owned(),
        _ => id,
    };
    BonusName::Country(key)
}

fn named_categories(mask: u64) -> String {
    match category_names(mask) {
        Ok(names) if names.is_empty() => "none".to_owned(),
        Ok(names) => names.join(", "),
        Err(unknown) => {
            let known = category_names(mask & !unknown).unwrap_or_default();
            let mut names: Vec<String> = known.into_iter().map(str::to_owned).collect();
            names.push(format!("unnamed category bits {unknown:#x}"));
            names.join(", ")
        }
    }
}

pub(crate) fn classify_designer(
    equipment: &Equipment,
    recorded_category: u64,
    dlc_mask: Result<u32, &str>,
) -> Result<DesignerKind, String> {
    let name = String::from_utf8_lossy(&equipment.name);
    let families = category_families().map_err(|reason| {
        format!(
            "Cannot determine which designer '{name}' uses because the recording does not hold the game's equipment categories ({reason})."
        )
    })?;
    if recorded_category == 0 {
        return Err(format!(
            "Cannot determine which designer '{name}' uses: the design has no recorded equipment category."
        ));
    }
    if !equipment.module_slots.is_empty() {
        if !families.has_modular_designer(recorded_category) {
            return Err(format!(
                "Cannot determine which designer '{name}' uses: it has module slots, but its recorded categories ({}) belong to no modular designer.",
                named_categories(recorded_category)
            ));
        }
        let mask = dlc_mask.map_err(|reason| {
            format!(
                "Cannot determine whether '{name}' uses the modular or classic designer because active DLC flags are unavailable ({reason})."
            )
        })?;
        match families.modular_designer(recorded_category, mask) {
            Some(ModularDesigner::Ship) => return Ok(DesignerKind::Ship),
            Some(ModularDesigner::Tank) => return Ok(DesignerKind::Tank),
            Some(ModularDesigner::Plane) => return Ok(DesignerKind::Plane),
            None => {}
        }
    }
    if recorded_category & families.naval != 0 {
        Ok(DesignerKind::Upgrade(UpgradeDomain::Naval))
    } else if recorded_category & families.air != 0 {
        Ok(DesignerKind::Upgrade(UpgradeDomain::Air))
    } else if recorded_category & families.land != 0 {
        Ok(DesignerKind::Upgrade(UpgradeDomain::Land))
    } else {
        Err(format!(
            "Cannot determine which designer '{name}' uses: its recorded categories ({}) belong to no designer family.",
            named_categories(recorded_category)
        ))
    }
}

pub(crate) fn resolve_fitted_module_sprite(
    module_key: &str,
    module_gfx: &str,
    has_sprite: impl Fn(&str) -> bool,
) -> String {
    for prefix in ["GFX_EMI_", "GFX_SMI_"] {
        let direct = format!("{prefix}{module_key}");
        if has_sprite(&direct) {
            return direct;
        }
    }
    if !module_gfx.is_empty() {
        if module_gfx.starts_with("GFX_") && has_sprite(module_gfx) {
            return module_gfx.to_owned();
        }
        for prefix in ["GFX_EMI_", "GFX_SMI_"] {
            let custom = format!("{prefix}{module_gfx}");
            if has_sprite(&custom) {
                return custom;
            }
        }
    }
    "GFX_EMI_unknown".to_owned()
}

pub(crate) fn resolve_empty_slot_sprite(
    slot_key: &str,
    slot_gfx: &str,
    has_sprite: impl Fn(&str) -> bool,
) -> String {
    let direct = format!("GFX_EMSI_{slot_key}");
    if has_sprite(&direct) {
        return direct;
    }
    if !slot_gfx.is_empty() {
        let custom = if slot_gfx.starts_with("GFX_") {
            slot_gfx.to_owned()
        } else {
            format!("GFX_EMSI_{slot_gfx}")
        };
        if has_sprite(&custom) {
            return custom;
        }
    }
    "GFX_EMSI_empty".to_owned()
}

pub(crate) fn locked_slot_sprite() -> &'static str {
    "GFX_EMSI_locked"
}

pub fn format_fixed5(raw: i64, decimals: usize) -> String {
    game_base::fixed5::fixed5_to_string(raw, i32::try_from(decimals).unwrap_or(i32::MAX))
}

pub(crate) fn format_percent_fixed5(raw: i64, decimals: usize) -> String {
    game_base::fixed5::fixed5_percent(raw, i32::try_from(decimals).unwrap_or(i32::MAX), true)
}

fn lane_line(label_key: &'static str, stats: &RecordedStats, composed: Option<&BTreeMap<usize, i64>>, lane: usize, format_value: impl FnOnce(i64) -> String) -> StatLine {
    let stat = VariantStatsRow::LANE_STATS.get(lane).map(|&index| index as usize);
    let raw = stat.and_then(|index| composed?.get(&index).copied()).or_else(|| stats.lane(lane));
    StatLine { label_key, stat, raw, value: raw.map(format_value), detail: raw.is_none().then(|| stats.missing_reason()), change: None }
}

fn residual_stat(stats: &RecordedStats, composed: Option<&BTreeMap<usize, i64>>, label_key: &'static str, keyword: Option<&'static str>, format_value: impl FnOnce(i64) -> String) -> StatLine {
    let stat = keyword.and_then(|keyword| stat_index(keyword.as_bytes()));
    let raw = keyword.and_then(|keyword| stat.and_then(|index| composed?.get(&index).copied()).or_else(|| stats.residual(keyword)));
    StatLine { label_key, stat, raw, value: raw.map(format_value), detail: None, change: None }
}

fn figure(label_key: &'static str, keyword: &str, figure: Option<i64>, format_value: impl FnOnce(i64) -> String) -> StatLine {
    StatLine { label_key, stat: stat_index(keyword.as_bytes()), raw: figure, value: figure.map(format_value), detail: None, change: None }
}

pub(super) const CHANGE_ICONS: [&str; 4] = ["increase_texticon", "decrease_texticon", "increase_reversed_texticon", "decrease_reversed_texticon"];

pub(super) fn change_icon(positive: bool, change: i64) -> Option<&'static str> {
    const STILL: u64 = 100;
    if change.unsigned_abs() <= STILL {
        return None;
    }
    Some(match (positive, change > 0) {
        (true, true) => CHANGE_ICONS[0],
        (true, false) => CHANGE_ICONS[1],
        (false, false) => CHANGE_ICONS[2],
        (false, true) => CHANGE_ICONS[3],
    })
}

fn mark_changes(lines: &mut [StatLine], before: &[StatLine]) {
    let metadata = stat_metadata();
    for (line, was) in lines.iter_mut().zip(before) {
        let (Some(stat), Some(now), Some(then)) = (line.stat, line.raw, was.raw) else { continue };
        let positive = metadata.get(stat).is_none_or(|&(_, _, positive)| positive);
        if let (Some(icon), Some(value)) = (change_icon(positive, now.wrapping_sub(then)), line.value.as_mut()) {
            value.push_str(&format!("{ICON}{icon} "));
        }
    }
}

pub(crate) fn build_stat_columns(
    kind: DesignerKind,
    stats: &RecordedStats,
    figures: Option<SubunitFigures>,
    manpower: Option<i32>,
    design_state_reason: Option<&str>,
) -> StatColumns {
    let max_strength = figures.as_ref().and_then(|figures| figures.max_strength);
    let supply_consumption = figures.as_ref().and_then(|figures| figures.supply_consumption);
    let composed = figures.as_ref().map(|figures| &figures.composed);
    let fixed1 = |raw: i64| format_fixed5(raw, 1);
    let fixed2 = |raw: i64| format_fixed5(raw, 2);
    let pct1 = |raw: i64| format_percent_fixed5(raw, 1);
    let km = |raw: i64| format!("{} km", format_fixed5(raw, 0));
    let kmh = |raw: i64| format!("{} km/h", format_fixed5(raw, 1));
    let kn = |raw: i64| format!("{} kn", format_fixed5(raw, 1));
    let lane = |label_key: &'static str, at: usize, format_value: &dyn Fn(i64) -> String| lane_line(label_key, stats, composed, at, format_value);
    let recorded = |label_key: &'static str, at: usize, format_value: &dyn Fn(i64) -> String| lane_line(label_key, stats, None, at, format_value);
    match kind {
        DesignerKind::Ship => StatColumns {
            base: vec![
                residual_stat(stats, composed, "STAT_NAVY_MAXIMUM_SPEED", Some("naval_speed"), kn),
                residual_stat(stats, composed, "STAT_NAVY_RANGE", Some("naval_range"), km),
                residual_stat(stats, composed, "STAT_COMMON_MAX_ORG", Some("max_organisation"), fixed1),
                residual_stat(stats, composed, "STAT_COMMON_MAX_STRENGTH", Some("max_strength"), fixed1),
                recorded("STAT_COMMON_RELIABILITY", VariantStatsRow::RELIABILITY, &pct1),
                residual_stat(stats, composed, "STAT_ARMY_SUPPLY_CONSUMPTION", Some("supply_consumption"), fixed2),
                StatLine {
                    label_key: "MANPOWER",
                    stat: None,
                    raw: manpower.map(i64::from),
                    value: manpower.map(|value| value.to_string()),
                    detail: manpower.is_none().then(|| design_state_reason.map(str::to_owned).unwrap_or_else(|| NOT_RECORDED_TOOLTIP.to_owned())),
                    change: None,
                },
            ],
            combat: vec![
                residual_stat(stats, composed, "STAT_NAVY_LG_ATTACK", Some("lg_attack"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_LG_ARMOR_PIERCING", Some("lg_armor_piercing"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_HG_ATTACK", Some("hg_attack"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_HG_ARMOR_PIERCING", Some("hg_armor_piercing"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_TORPEDO_ATTACK", Some("torpedo_attack"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_SUB_ATTACK", Some("sub_attack"), fixed1),
                residual_stat(stats, composed, "STAT_COMMON_ARMOR", Some("armor_value"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_ANTI_AIR_ATTACK", Some("anti_air_attack"), fixed1),
            ],
            misc: vec![
                recorded("STAT_COMMON_FUEL_CONSUMPTION", VariantStatsRow::FUEL_CONSUMPTION, &fixed2),
                residual_stat(stats, composed, "STAT_NAVY_SURFACE_VISIBILITY", Some("surface_visibility"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_SURFACE_DETECTION", Some("surface_detection"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_SUB_VISIBILITY", Some("sub_visibility"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_SUB_DETECTION", Some("sub_detection"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_MINES_PLANTING", Some("mines_planting"), fixed2),
                residual_stat(stats, composed, "STAT_NAVY_MINES_SWEEPING", Some("mines_sweeping"), fixed2),
                residual_stat(stats, composed, "STAT_NAVY_WEATHER_PENALTY", Some("naval_weather_penalty_factor"), |value| format_percent_fixed5(value, 0)),
                residual_stat(stats, composed, "STAT_NAVY_HIT_PROFILE", None, fixed1),
            ],
        },
        DesignerKind::Tank => StatColumns {
            base: vec![
                lane("STAT_COMMON_MAXIMUM_SPEED", VariantStatsRow::MAXIMUM_SPEED, &kmh),
                lane("STAT_COMMON_RELIABILITY", VariantStatsRow::RELIABILITY, &pct1),
                figure("STAT_COMMON_MAX_STRENGTH", "max_strength", max_strength, fixed1),
                figure("STAT_ARMY_SUPPLY_CONSUMPTION", "supply_consumption", supply_consumption, fixed2),
            ],
            combat: vec![
                residual_stat(stats, composed, "STAT_ARMY_SOFT_ATTACK", Some("soft_attack"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_HARD_ATTACK", Some("hard_attack"), fixed1),
                residual_stat(stats, composed, "STAT_COMMON_PIERCING", Some("ap_attack"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_HARDNESS", Some("hardness"), pct1),
                residual_stat(stats, composed, "STAT_COMMON_ARMOR", Some("armor_value"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_BREAKTHROUGH", Some("breakthrough"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_DEFENSE", Some("defense"), fixed1),
                lane("STAT_AIR_ATTACK", VariantStatsRow::AIR_ATTACK, &fixed1),
            ],
            misc: vec![
                residual_stat(stats, composed, "STAT_ARMY_FUEL_CAPACITY", Some("fuel_capacity"), fixed1),
                lane("STAT_COMMON_FUEL_CONSUMPTION", VariantStatsRow::FUEL_CONSUMPTION, &fixed2),
                residual_stat(stats, composed, "STAT_ARMY_SUPRESSION", Some("suppression"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_RECON", Some("recon"), fixed1),
                residual_stat(stats, composed, "STAT_ARMY_ENTRENCHMENT", Some("entrenchment"), fixed1),
            ],
        },
        DesignerKind::Plane => StatColumns {
            base: vec![
                lane("STAT_COMMON_MAXIMUM_SPEED", VariantStatsRow::MAXIMUM_SPEED, &kmh),
                lane("STAT_AIR_RANGE", VariantStatsRow::AIR_RANGE, &km),
                figure("STAT_ARMY_SUPPLY_CONSUMPTION", "supply_consumption", supply_consumption, fixed2),
                lane("STAT_COMMON_WEIGHT", VariantStatsRow::WEIGHT, &fixed1),
                lane("STAT_COMMON_THRUST", VariantStatsRow::THRUST, &fixed1),
            ],
            combat: vec![
                lane("STAT_AIR_DEFENCE", VariantStatsRow::AIR_DEFENCE, &fixed1),
                lane("STAT_AIR_ATTACK", VariantStatsRow::AIR_ATTACK, &fixed1),
                lane("STAT_AIR_AGILITY", VariantStatsRow::AIR_AGILITY, &fixed1),
                residual_stat(stats, composed, "STAT_AIR_SUPERIORITY", Some("air_superiority"), fixed2),
                residual_stat(stats, composed, "STAT_AIR_NAVAL_STRIKE_ATTACK", Some("naval_strike_attack"), fixed2),
                residual_stat(stats, composed, "STAT_AIR_NAVAL_STRIKE_TARGETTING", Some("naval_strike_targetting"), fixed2),
                residual_stat(stats, composed, "STAT_AIR_GROUND_ATTACK", Some("air_ground_attack"), fixed1),
                residual_stat(stats, composed, "STAT_AIR_BOMBING", Some("air_bombing"), fixed1),
            ],
            misc: vec![
                lane("STAT_COMMON_RELIABILITY", VariantStatsRow::RELIABILITY, &pct1),
                lane("STAT_COMMON_FUEL_CONSUMPTION", VariantStatsRow::FUEL_CONSUMPTION, &fixed2),
                residual_stat(stats, composed, "STAT_NAVY_SURFACE_DETECTION", Some("surface_detection"), fixed1),
                residual_stat(stats, composed, "STAT_NAVY_SUB_DETECTION", Some("sub_detection"), fixed1),
                residual_stat(stats, composed, "STAT_COMMON_NIGHT_PENALTY", Some("night_penalty"), pct1),
                residual_stat(stats, composed, "STAT_NAVY_MINES_PLANTING", Some("mines_planting"), fixed2),
                residual_stat(stats, composed, "STAT_NAVY_MINES_SWEEPING", Some("mines_sweeping"), fixed2),
            ],
        },
        DesignerKind::Upgrade(_) => StatColumns::default(),
    }
}

pub(crate) struct ChangedStats {
    pub lines: Vec<StatLine>,
    pub undecided: Vec<&'static str>,
    pub missing_keys: Vec<String>,
}

fn game_stat_order(count: usize) -> impl Iterator<Item = usize> {
    use engine_executable::native_values::equipment_variant::{MAX_STAT_COUNT, MAX_STRENGTH_FACTOR_NATIVE, STAT_COUNT};
    (0..count).map(move |native| match native {
        _ if count != MAX_STAT_COUNT || native < MAX_STRENGTH_FACTOR_NATIVE => native,
        MAX_STRENGTH_FACTOR_NATIVE => STAT_COUNT,
        _ => native - 1,
    })
}

pub(super) fn localised_stat(localisation: &Localisation, key: &str, value: Option<i64>) -> Option<String> {
    localisation.get(key)?;
    let arguments: Vec<(&str, Argument<'_>)> = value.map(|value| ("VALUE", Argument::Fixed5(value))).into_iter().collect();
    localisation.localise_with_fallbacks(key.as_bytes(), &arguments).0.ok()
}

pub(crate) fn changed_stat_lines(original: &BTreeMap<usize, i64>, edited: &BTreeMap<usize, i64>, localisation: &Localisation) -> ChangedStats {
    let metadata = stat_metadata();
    let mut missing_keys = Vec::new();
    let mut said = |key: String, value: Option<i64>, fallback: &dyn Fn() -> String| {
        localised_stat(localisation, &key, value).unwrap_or_else(|| {
            missing_keys.push(key);
            fallback()
        })
    };
    let mut unsaved = None;
    let mut lines = Vec::new();
    let mut undecided = Vec::new();
    for index in game_stat_order(metadata.len()) {
        let Some(&(keyword, label, positive)) = metadata.get(index) else { continue };
        let (now, then) = match (edited.get(&index), original.get(&index)) {
            (Some(&now), Some(&then)) => (now, then),
            (None, None) => continue,
            _ => {
                undecided.push(keyword);
                continue;
            }
        };
        let change = now.wrapping_sub(then);
        if change == 0 {
            continue;
        }
        let icon = change_icon(positive, change).map(|icon| format!("{ICON}{icon} ")).unwrap_or_default();
        let value = said(format!("{label}_VALUE"), Some(now), &|| format_fixed5(now, 2));
        let diff = said(format!("{label}_DIFF"), Some(change), &|| format_fixed5(change, 2));
        let unsaved = unsaved.get_or_insert_with(|| said("DESIGNER_UNSAVED_CHANGES".to_owned(), None, &|| "DESIGNER_UNSAVED_CHANGES".to_owned()));
        lines.push(StatLine {
            label_key: label,
            stat: Some(index),
            raw: Some(now),
            value: Some(format!("{value}{icon}")),
            detail: None,
            change: Some(format!("{unsaved}{diff}{icon}")),
        });
    }
    ChangedStats { lines, undecided, missing_keys }
}

fn upgrade_stat_lines(data: &EquipmentDesignData, localisation: &Localisation, warnings: &mut Vec<String>) -> Vec<StatLine> {
    if !data.editing.edit.edited() {
        return Vec::new();
    }
    let edited = match (&data.editing.refused, &data.stats) {
        (None, RecordedStats::Available { residuals, .. }) => residuals,
        (Some(why), _) => {
            warnings.push(format!("The upgrade designer lists no changed stats because the changed design cannot be worked out: {why}"));
            return Vec::new();
        }
        (None, stats) => {
            warnings.push(format!("The upgrade designer lists no changed stats. {}", stats.missing_reason()));
            return Vec::new();
        }
    };
    let changed = changed_stat_lines(&data.editing.original, edited, localisation);
    if !changed.undecided.is_empty() {
        warnings.push(format!(
            "The upgrade designer cannot tell whether {} changed: the recording holds no value of the design's own for them at this hour.",
            changed.undecided.join(", ")
        ));
    }
    for key in changed.missing_keys {
        warnings.push(format!("Localisation key '{key}' is missing from the recorded localisation."));
    }
    changed.lines
}

pub struct RenderContext<'a> {
    pub frames: &'a playback_frames::Frames,
    pub definitions: Option<&'a dataset::definitions::Definitions>,
    pub content: &'a Arc<ResolvedContent>,
    pub layers: &'a ResolvedLayers,
    pub resolve: &'a ResolveOptions,
    pub visual_revision: &'a str,
    pub language: &'a str,
    pub decode: Decode,
    pub admitted_gen: (u64, u64),
    pub extra_warnings: Vec<String>,
}

pub(super) use content_reader_script::equipment_stats::verified as script_tables;

fn category_mask(name: impl AsRef<[u8]>) -> Option<u64> {
    content_reader_script::equipment_stats::category_mask(name).ok().flatten()
}

fn category_names(mask: u64) -> Result<Vec<&'static str>, u64> {
    content_reader_script::equipment_stats::category_names(mask).map_err(|unnamed| match unnamed {
        content_reader_script::equipment_stats::Unnamed::Bits(bits) => bits,
        content_reader_script::equipment_stats::Unnamed::Withheld(_) => mask,
    })
}

fn stat_index(keyword: &[u8]) -> Option<usize> {
    content_reader_script::equipment_stats::stat_index(keyword).ok().flatten()
}

fn unit_bonus_stat_index(keyword: &[u8]) -> Option<usize> {
    content_reader_script::equipment_stats::unit_bonus_stat_index(keyword).ok().flatten()
}

pub(super) fn stat_metadata() -> &'static [(&'static str, &'static str, bool)] {
    content_reader_script::equipment_stats::stat_metadata().unwrap_or_default()
}

pub(super) fn designer_database(
    layers: &ResolvedLayers,
    equipment_key: &str,
) -> Result<Arc<Database>, GameWindowError> {
    script_tables().map_err(|withheld| {
        GameWindowError::refused(format!(
            "The designer for '{equipment_key}' cannot be shown: equipment scripts are read through the recording's executable tables, and {withheld}."
        ))
    })?;
    Database::shared(layers, content_reader_defines::defines::read).map_err(|error| {
        GameWindowError::failed(format!(
            "Could not load recorded equipment definitions: {error}"
        ))
    })
}

pub(crate) fn cached_resource_db(layers: &ResolvedLayers) -> Result<Arc<ResourceDatabase>, String> {
    #[derive(Default)]
    struct Cached(
        content_reader_layers::content::diagnostics::Once<Result<Arc<ResourceDatabase>, String>>,
    );
    layers
        .derived::<Cached>()
        .0
        .get_or_init(|| {
            content_reader_key_names::resources::read(layers)
                .map(|(db, _)| Arc::new(db))
                .map_err(|error| error.to_string())
        })
        .clone()
}

pub(super) fn cached_naming_groups<const DIVISIONS: bool>(layers: &ResolvedLayers) -> Arc<HashMap<String, String>> {
    #[derive(Default)]
    struct Cached<const DIVISIONS: bool>(
        content_reader_layers::content::diagnostics::Once<Arc<HashMap<String, String>>>,
    );
    Arc::clone(layers.derived::<Cached<DIVISIONS>>().0.get_or_init(|| {
        let mut map = HashMap::new();
        let directory = if DIVISIONS { "common/units/names_divisions" } else { "common/units/names_ships" };
        if let Ok(files) = layers.directory_files(directory, ".txt") {
            for path in files {
                let Ok(bytes) = path.read(layers) else {
                    continue;
                };
                let Ok(doc) = content_reader_parser::parser::parse(&bytes) else {
                    continue;
                };
                for item in &doc.items {
                    let Ok(key) = item.key_str() else {
                        continue;
                    };
                    if let Some(fields) = item.value.items() {
                        for field in fields {
                            if field.keyword_is("name")
                                && let Some(raw) = field.value.read_string()
                                && let Ok(text) = std::str::from_utf8(raw)
                                && !text.is_empty()
                            {
                                map.entry(key.to_ascii_lowercase())
                                    .or_insert_with(|| text.to_owned());
                                break;
                            }
                        }
                    }
                }
            }
        }
        Arc::new(map)
    }))
}

pub(super) fn witnessed_single_key<'a, T, K>(
    frame: &'a DecodedFrame,
    target_key: K,
    key_of: impl Fn(&T::Row) -> K,
) -> Result<Option<&'a T::Row>, String>
where
    T: TableSchema,
    K: Ord,
{
    let (rows, missing) = witnessed_rows::<T>(frame)?;
    match (rows.binary_search_by_key(&target_key, key_of), missing) {
        (Ok(index), _) => Ok(Some(&rows[index])),
        (Err(_), None) => Ok(None),
        (Err(_), Some(count)) => Err(format!(
            "{:?} is truncated ({count} rows omitted) and does not witness this key",
            T::ID
        )),
    }
}

pub(super) fn witnessed_rows<T: TableSchema>(frame: &DecodedFrame) -> Result<(&[T::Row], Option<u32>), String> {
    let (rows, missing) = match frame.tables[T::ID.index()].held() {
        TableView::Complete(rows) => (rows, None),
        TableView::Truncated { rows, missing } => (rows, Some(*missing)),
        TableView::Unavailable { reason } => return Err(reason.clone()),
        TableView::NotRecorded { .. } => return Err(format!("{:?} is not recorded at this hour", T::ID)),
    };
    let slice = rows.rows::<T>().ok_or_else(|| format!("{:?} rows do not match table schema", T::ID))?;
    Ok((slice, missing))
}

fn extract_unresolved_residuals(
    design_state: Option<&VariantDesignState>,
    kind: DesignerKind,
    warnings: &mut Vec<String>,
) -> BTreeMap<usize, i64> {
    let mut map = BTreeMap::new();
    let Some(state) = design_state else {
        return map;
    };
    let naval = matches!(kind, DesignerKind::Ship | DesignerKind::Upgrade(UpgradeDomain::Naval));
    if !naval && state.named_bonuses.is_empty() {
        return map;
    }
    let count = stat_metadata().len();
    for entry in &state.stat_cache {
        let index = entry.index as usize;
        if index < count {
            map.insert(index, entry.value);
        } else {
            warnings.push(format!(
                "Design residual stat index {index} exceeds recorded stat metadata ({count}); ignored."
            ));
        }
    }
    map
}

struct DigestHasher(sha2::Sha256);

impl std::hash::Hasher for DigestHasher {
    fn finish(&self) -> u64 {
        0
    }

    fn write(&mut self, bytes: &[u8]) {
        sha2::Digest::update(&mut self.0, bytes);
    }
}

fn fingerprint_frame(data: &EquipmentDesignData, visuals: &impl std::hash::Hash) -> [u8; 32] {
    use std::hash::Hash;
    let mut hasher = DigestHasher(sha2::Digest::new());
    data.hash(&mut hasher);
    visuals.hash(&mut hasher);
    sha2::Digest::finalize(hasher.0).into()
}

pub const SUBJECT: &str = "design:";

const EDITING_CONTROLS: [&str; 10] = [
    "save_to_file_button",
    "historical_design_button",
    "toggle_comparison_button",
    "select_model_button",
    "import_preset_button",
    "export_to_clipboard_button",
    "export_preset_folder_button",
    "designer_note_button",
    "bin_button",
    "show_all_button",
];

const STEPPERS: [(&str, &str); 2] = [("btn_dec", "btn_inc"), ("decrease_level", "increase_level")];

fn stepper_links(
    root: &Element,
    container: &str,
    steps: Option<&(Option<String>, Result<String, String>)>,
    instance: Option<&mut Instance>,
    tooltips: &mut BTreeMap<String, GameWindowTooltip>,
    views: Option<&mut BTreeMap<String, String>>,
) {
    let mut instance = instance;
    let mut views = views;
    for (down_name, up_name) in STEPPERS {
        for (name, target) in [(down_name, steps.and_then(|(down, _)| down.clone()).ok_or(None)), (up_name, steps.map_or(Err(None), |(_, up)| up.clone().map_err(Some)))] {
            let Some(element) = find_direct(root, &format!("{container}/{name}")) else { continue };
            match target {
                Ok(view) => {
                    if let Some(views) = views.as_deref_mut() {
                        views.insert(element.path.clone(), view);
                    }
                }
                Err(why) => {
                    if let Some(instance) = instance.as_deref_mut()
                        && let Ok(bound) = instance.control(root, element)
                    {
                        bound.enabled = Some(false);
                    }
                    if let Some(why) = why {
                        tooltips.insert(element.path.clone(), GameWindowTooltip { title: why, body: None, detail: None, missing: Vec::new() });
                    }
                }
            }
        }
    }
}

pub struct Designer;

pub const DESIGNER: Designer = Designer;

impl Window for Designer {
    fn compose(&self, service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
        let variant = subject_of(facts, SUBJECT, "equipment design")?;
        let target = serde_json::json!({
            "variant": variant, "unlockedOnly": view.unlocked_only, "draft": view.draft,
            "designName": view.design_name, "nameCaret": view.name_caret, "savedEdit": view.saved_edit,
        });
        compose(service, context_of(service, art, facts)?, request_of(facts, view, target), cancel)
    }
}

pub fn render(service: &Service, ctx: RenderContext<'_>, request: GameWindowRequest, cancel: &AtomicBool) -> Result<GameWindowRender, GameWindowError> {
    made(service, ctx, request, cancel, Wanted::Bitmap)?.bitmap()
}

pub fn compose(service: &Service, ctx: RenderContext<'_>, request: GameWindowRequest, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
    made(service, ctx, request, cancel, Wanted::Panel)?.panel()
}

fn made(
    service: &Service,
    ctx: RenderContext<'_>,
    request: GameWindowRequest,
    cancel: &AtomicBool,
    wanted: Wanted,
) -> Result<Made, GameWindowError> {
    let RenderContext {
        frames,
        definitions,
        content,
        layers,
        resolve,
        visual_revision,
        language,
        decode,
        admitted_gen,
        mut extra_warnings,
    } = ctx;
    let target: Target = serde_json::from_value(request.target.clone())
        .map_err(|error| GameWindowError::refused(format!("Invalid equipment designer target: {error}")))?;
    let variant_id: u64 = target
        .variant
        .parse()
        .map_err(|_| GameWindowError::refused(format!("Invalid equipment design id '{}'.", target.variant)))?;
    let branch_id: u64 = request
        .branch_id
        .parse()
        .map_err(|_| GameWindowError::refused(format!("Invalid branch id '{}'.", request.branch_id)))?;

    let (edit, hover) = edit::Edit::read(request.sub_view.as_deref()).map_err(GameWindowError::refused)?.without_hover();
    let saved = target.saved_edit.as_deref().map(|view| edit::Edit::read(Some(view))).transpose().map_err(GameWindowError::refused)?;
    let needs_teams = matches!(edit.menu, Some(edit::Menu::Teams { .. })) || edit.team.is_some() || saved.as_ref().is_some_and(|edit| edit.team.is_some());
    let tables = crate::designer_menu::tables(REQUIRED_TABLES, needs_teams || edit.role.is_some() || !edit.fit.is_empty() || hover.is_some());
    let frame = service.frame_through(frames, &request, admitted_gen, branch_id, &tables)?;

    let definition = witnessed_single_key::<tables::VariantDefinitions, _>(&frame, variant_id, |row| row.id)
        .map_err(|error| {
            GameWindowError::refused(format!(
                "Equipment definitions are not recorded at this hour: {error}"
            ))
        })?
        .ok_or_else(|| {
            GameWindowError::refused(format!(
                "Equipment design {} is not recorded at hour {}.",
                target.variant, request.hour
            ))
        })?;
    let (lexical, _) = witnessed_rows::<tables::LexicalTokens>(&frame).map_err(|error| {
        GameWindowError::refused(format!(
            "Lexical tokens are not recorded at this hour: {error}"
        ))
    })?;
    let dlc_mask = match frame.complete::<tables::SimulationFeatures>() {
        Ok(rows) => rows
            .first()
            .map(|row| row.dlc_mask)
            .ok_or_else(|| "SimulationFeatures has no row at this hour".to_owned()),
        Err(error) => Err(error.to_string()),
    };

    let equipment_key = spell(lexical, definition.equipment_token).ok_or_else(|| {
        GameWindowError::refused(format!(
            "Equipment design {} has an unknown equipment token {}.",
            target.variant, definition.equipment_token
        ))
    })?;
    let equipment_db = designer_database(layers, &equipment_key)?;
    let resource_db = cached_resource_db(layers).map_err(|error| {
        GameWindowError::failed(format!(
            "Could not load recorded resource definitions: {error}"
        ))
    })?;
    let equipment = equipment_db.named(&equipment_key).ok_or_else(|| {
        GameWindowError::refused(format!(
            "Equipment '{equipment_key}' is not defined in the recorded mod stack."
        ))
    })?;
    let archetype_key = equipment
        .archetype
        .and_then(|index| equipment_db.equipment[index].name_str().ok())
        .map(str::to_owned)
        .or_else(|| spell(lexical, definition.archetype_token))
        .unwrap_or_else(|| equipment_key.clone());

    let kind = classify_designer(
        equipment,
        definition.classifier_flags,
        dlc_mask.as_ref().copied().map_err(String::as_str),
    )
        .map_err(GameWindowError::refused)?;
    let tag = resolve_variant_tag(&frame, definition);
    let (design_state, design_state_reason) = match &definition.design {
        Recorded::Value(state) => (Some(state.as_ref()), None),
        Recorded::NotRecorded => (
            None,
            Some("Not recorded: variant design state is not recorded in this recording.".to_owned()),
        ),
    };
    let residuals = extract_unresolved_residuals(design_state, kind, &mut extra_warnings);
    let (stats_row, recorded_stats) =
        match witnessed_single_key::<tables::VariantStats, _>(&frame, variant_id, |row| row.variant) {
            Ok(Some(row)) => (
                Some(row),
                RecordedStats::Available {
                    values: row.values,
                    residuals,
                },
            ),
            Ok(None) => (None, RecordedStats::MissingRow { residuals }),
            Err(reason) => (None, RecordedStats::Unavailable { reason, residuals }),
        };
    let modules_table = frame.complete::<tables::VariantModules>();
    let module_rows = match &modules_table {
        Ok(rows) => Ok(slice_by_variant(rows, variant_id, |row| row.variant)),
        Err(error) => Err(error.to_string()),
    };
    let subunit_inputs = match (&module_rows, frame.complete::<tables::SubunitDesigns>()) {
        (Ok(modules), Ok(designs)) => Ok(SubunitInputs {
            definition,
            design_state,
            designs,
            modules,
            lexical,
            equipment_db: &equipment_db,
            lanes: stats_row.map(|row| row.values),
        }),
        (Err(why), _) => Err(format!("the sub-unit the design fits, whose modules are missing at this hour ({why})")),
        (_, Err(why)) => Err(format!("the sub-unit the design fits, from sub-units missing at this hour ({why})")),
    };
    let figures = match (kind, &subunit_inputs) {
        (DesignerKind::Tank | DesignerKind::Plane | DesignerKind::Ship, Ok(inputs)) => subunit_figures(kind, *inputs, layers),
        _ => None,
    };
    let subunit = match (kind, &subunit_inputs) {
        (DesignerKind::Upgrade(_), _) => None,
        (_, Ok(inputs)) => subunit_part(inputs, &SubunitSources { frame: &frame, layers, dlc_mask: dlc_mask.as_ref().ok().copied() }),
        (_, Err(why)) => Some(Err(why.clone())),
    };
    let upgrades_table = frame.complete::<tables::VariantUpgrades>();
    let upgrade_rows = match &upgrades_table {
        Ok(rows) => Ok(slice_by_variant(rows, variant_id, |row| row.variant)),
        Err(error) => Err(error.to_string()),
    };

    let mio_id = design_state
        .map(|state| state.design_team)
        .filter(|&id| id != 0)
        .or_else(|| stats_row.map(|row| row.organisation).filter(|&id| id != 0));
    let mio_lookup = mio_id.map(|id| {
        witnessed_single_key::<tables::IndustrialOrganisations, _>(&frame, id, |row| row.organisation)
    });

    let original: BTreeMap<usize, i64> = if matches!(kind, DesignerKind::Upgrade(_)) {
        stats_row
            .into_iter()
            .flat_map(|row| VariantStatsRow::LANE_STATS.into_iter().zip(row.values).filter_map(|(index, value)| Some((index as usize, value?))))
            .chain(design_state.into_iter().flat_map(|state| state.stat_cache.iter().map(|entry| (entry.index as usize, entry.value))))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut data = extract_design_data(ExtractInputs {
        kind,
        tag: &tag,
        equipment_key: &equipment_key,
        archetype_key: &archetype_key,
        equipment,
        equipment_db: &equipment_db,
        definition,
        design_state,
        design_state_reason,
        stats_row,
        stats: recorded_stats,
        figures,
        module_rows,
        upgrade_rows,
        lexical,
        mio_lookup,
    });
    data.subunit = subunit;
    if !matches!(kind, DesignerKind::Upgrade(_)) {
        data.restricted = production_cost_cap(&frame, lexical, definition);
    }
    data.experience = Some(country_experience(&frame, definition.creator_link, edit::Experience::of(definition.classifier_flags)));
    let researched = target.unlocked_only.then(|| researched_technologies(&frame, definition));
    let upgradeable = if matches!(kind, DesignerKind::Upgrade(_)) {
        raisable(&data, &equipment_db, &researched_technologies(&frame, definition))
    } else {
        Ok(false)
    };
    let edited = |mut data: EquipmentDesignData, edit: edit::Edit| -> EquipmentDesignData {
        let recorded_levels: BTreeMap<String, u8> = match &data.upgrades {
            RecordedUpgrades::Available { entries, .. } => entries.iter().filter_map(|(key, level)| level.map(|level| (key.to_ascii_lowercase(), level))).collect(),
            RecordedUpgrades::Unavailable { .. } => BTreeMap::new(),
        };
        if let RecordedUpgrades::Available { entries, .. } = &mut data.upgrades {
            for (key, level) in entries.iter_mut() {
                if let Some(edited) = edit.levels.get(&key.to_ascii_lowercase()) {
                    *level = Some(*edited);
                }
            }
        }
        data.editing = Editing { recorded: recorded_fit(&data.fitted_modules), recorded_levels, recorded_flags: data.category_mask, original: original.clone(), edit, unlocked_only: target.unlocked_only, ..Editing::default() };
        data.niche_frame = data.editing.edit.niche.or(data.niche_frame);
        data.append_version = data.editing.edit.version.unwrap_or(data.append_version);
        data.auto_upgraded = data.editing.edit.automatic.or(data.auto_upgraded);
        if let Some(role) = data.editing.edit.role.filter(|_| kind == DesignerKind::Tank && !data.licensed) {
            data.category_mask = role;
        }
        let archetype = equipment.archetype.and_then(|at| equipment_db.equipment.get(at));
        let override_slot = [Some(equipment), archetype].into_iter().flatten().map(|equipment| equipment.type_override.as_slice()).find(|slot| !slot.is_empty());
        if kind == DesignerKind::Plane
            && let Some(slot) = override_slot.and_then(|slot| std::str::from_utf8(slot).ok())
            && let Some(module) = data.editing.edit.fit.get(slot)
        {
            let allowed = archetype.map_or(0, |archetype| archetype.allowed_types);
            let added = |name: Option<&String>| {
                let mask = name.and_then(|name| equipment_db.module_category(name)).unwrap_or(0);
                if allowed == 0 { mask } else { mask & allowed }
            };
            data.category_mask = data.category_mask & !added(data.editing.recorded.get(slot)) | added(module.as_ref());
        }
        let role_equipment = if data.category_mask == data.editing.recorded_flags {
            Ok(equipment)
        } else {
            edit::role_equipment(&equipment_db, equipment, data.category_mask, data.category_mask & !data.editing.recorded_flags).ok_or_else(|| "The game has no equipment of this chassis for that role".to_owned())
        };
        let role_definition = VariantDefinitionRow {
            archetype_token: role_equipment
                .as_ref()
                .ok()
                .and_then(|found| found.archetype)
                .and_then(|at| equipment_db.equipment.get(at))
                .and_then(|archetype| lexical.iter().find(|row| c_string(&row.literal).eq_ignore_ascii_case(c_string(&archetype.name))))
                .map_or(definition.archetype_token, |row| row.token),
            ..definition.clone()
        };
        let inputs = EditInputs {
            frame: &frame,
            definitions,
            definition: &role_definition,
            design_state,
            lexical,
            equipment: role_equipment.as_ref().map_or(equipment, |found| *found),
            equipment_db: &equipment_db,
            layers,
            dlc_mask: dlc_mask.as_ref().ok().copied(),
        };
        if let Ok(found) = role_equipment
            && !std::ptr::eq(found, equipment)
            && let Ok(name) = found.name_str()
        {
            data.equipment_key = name.to_owned();
            data.air_map_icon_frame = collect_air_map_icon_frame(name, found, &equipment_db);
        }
        let facts = CompanyFacts { frame: &frame, lexical, layers, database: &equipment_db, equipment_key: &data.equipment_key };
        if let Some(state) = design_state
            && dlc_mask.as_ref().is_ok_and(|mask| mask & engine_executable::native_values::dlc_feature::ARMS_AGAINST_TYRANNY != 0) {
            let changed_role = data.category_mask != data.editing.recorded_flags;
            data.teams = Some(if needs_teams || (changed_role && state.design_team != 0) {
                teams::choices(&facts, definition.creator_link, &tag, content, language, &mut data.extra_warnings)
            } else {
                Vec::new()
            });
            if state.design_team == 0 || (!changed_role && teams::selected(&data, state.design_team).is_ok_and(|team| team.matches_recorded(state, lexical))) {
                data.editing.unchanged_team = Some(state.design_team);
                if data.editing.edit.team == data.editing.unchanged_team {
                    data.editing.edit.team = None;
                }
            }
            if let Some(id) = data.editing.edit.team.or_else(|| changed_role.then_some(state.design_team)) {
                data.mio = match id {
                    0 => RecordedMio::None,
                    _ => match teams::selected(&data, id) {
                        Ok(team) => RecordedMio::Resolved(team.display.clone()),
                        Err(why) => {
                            data.extra_warnings.push(why);
                            RecordedMio::None
                        }
                    },
                };
            }
        }
        let company = if data.editing.edit.team.is_some() {
            Ok(true)
        } else if data.teams.is_some() || (!kind.is_modular() && !matches!(upgradeable, Ok(true))) {
            company_would_change(&facts, design_state, |reference, visible, available| {
                let scripted = super::industrial_organisation::cached_scripted_content(layers, content, language)?;
                let localisation = Localisation::default();
                let text = dashboard_text::scripted_text::ScriptedText::new(&*frame, &localisation, &scripted, 0);
                let world = text.trigger_world()?;
                dashboard_text::triggers::Evaluator::new(world, None)
                    .organisation_conditions(reference, &[(dashboard_text::triggers::OrganisationCondition::Visible, visible), (dashboard_text::triggers::OrganisationCondition::Available, available)])
                    .map_err(|why| format!("whether the design's company is visible and available ({})", String::from(why)))
            })
        } else {
            Ok(false)
        };
        if data.teams.is_some() && data.editing.edit.team.is_none() {
            data.team_upgrade = company.clone().map(|changes| mio_id.filter(|_| changes));
        }
        if kind == DesignerKind::Tank
            && let Some(base) = equipment_db.equipment.get(equipment.family).and_then(|base| base.archetype).and_then(|at| equipment_db.equipment.get(at)).and_then(|archetype| archetype.name_str().ok())
        {
            data.archetype_key = base.to_owned();
        }
        let design = role_equipment.as_ref().map(|_| ()).map_err(Clone::clone).and_then(|()| design_inputs(&data, &data.editing, &inputs));
        if kind.is_modular() && let Ok(target) = &design {
            match conversion::cost(&data, target, &inputs) {
                Ok(cost) => data.conversion = cost,
                Err(why) => data.extra_warnings.push(format!("Conversion cost: {why}")),
            }
        }
        data.sources = design.as_ref().map_err(Clone::clone).and_then(|design| stat_sources(design, &inputs));
        data.save = Some(role_equipment.as_ref().map_err(Clone::clone).and_then(|_| save_cost(&data, &inputs)));
        if let (DesignerKind::Upgrade(_), Some(cost)) = (kind, &data.save) {
            let arms_against_tyranny = dlc_mask.as_ref().map(|mask| mask & engine_executable::native_values::dlc_feature::ARMS_AGAINST_TYRANNY != 0).map_err(|why| format!("the recording's DLC, which the upgrade designer's Save label turns on ({why})"));
            data.upgrade_save = Some(edit::upgrade_save(&upgradeable, &company, &arms_against_tyranny, cost));
        }
        if data.editing.edit.edited() {
            if matches!(kind, DesignerKind::Upgrade(_)) {
                let mut base = data.clone();
                if let RecordedUpgrades::Available { entries, .. } = &mut base.upgrades {
                    for (key, level) in entries.iter_mut() {
                        if let Some(recorded) = base.editing.recorded_levels.get(&key.to_ascii_lowercase()) {
                            *level = Some(*recorded);
                        }
                    }
                }
                let plain = Editing { edit: edit::Edit::default(), ..base.editing.clone() };
                if design_inputs(&base, &plain, &inputs).and_then(|design| apply_edit(&mut base, &design, &inputs)).is_ok()
                    && let RecordedStats::Available { residuals, .. } = base.stats
                {
                    data.editing.original = residuals;
                }
            }
            apply_modules(&mut data, &equipment_db);
            if let Err(why) = design.as_ref().map_err(Clone::clone).and_then(|design| apply_edit(&mut data, design, &inputs)) {
                data.stats = RecordedStats::Unavailable { reason: why.clone(), residuals: BTreeMap::new() };
                data.figures = None;
                data.build_cost = None;
                data.build_resources = None;
                data.sources = Err(why.clone());
                data.editing.refused = Some(why);
            }
        }
        if data.editing.edit.pick.is_some() && data.editing.unlocked_only {
            data.editing.unlocked = Some(unlocked_modules(&inputs));
        }
        if kind.is_modular() && !data.licensed && data.editing.edit.pick.is_none() && data.editing.edit.menu.is_none() && !data.editing.edit.roles_open {
            data.editing.upgrade_modules = Some(edit::upgrade_modules(&data, &inputs));
        }
        if let RecordedUpgrades::Available { entries, .. } = &data.upgrades
            && !entries.is_empty()
        {
            let researched = researched.as_ref();
            for (key, level) in entries {
                let Some(level) = *level else { continue };
                let lower = key.to_ascii_lowercase();
                let recorded = data.editing.recorded_levels.get(&lower).copied();
                let floor = if matches!(kind, DesignerKind::Upgrade(_)) { recorded.unwrap_or(0) } else { 0 };
                let down = (level > floor).then(|| data.editing.edit.leveled(&lower, level - 1, recorded).view());
                let up = match level.checked_add(1).ok_or_else(|| "The upgrade is at its highest level".to_owned()).and_then(|next| edit::reachable(equipment_db.upgrade_design(key), next, researched).map(|()| next)) {
                    Ok(next) => Ok(data.editing.edit.leveled(&lower, next, recorded).view()),
                    Err(why) => Err(why),
                };
                data.editing.steps.insert(lower, (down, up));
            }
        }
        if kind == DesignerKind::Ship {
            data.naval = Some(naval::readings(&data, &inputs));
        }
        data
    };
    let mut data = match hover {
        None => edited(data, edit),
        Some(hover) => {
            let recorded = recorded_fit(&data.fitted_modules);
            let previewing = edit.previewed(&hover, recorded.get(&hover.slot).map(String::as_str));
            let shown = edited(data.clone(), edit);
            let mut previewed = edited(data, previewing);
            previewed.compared = Some(Compared { stats: shown.stats, figures: shown.figures, manpower: shown.manpower });
            previewed.editing.edit = shown.editing.edit;
            previewed.editing.unchanged_team = shown.editing.unchanged_team;
            previewed.editing.steps = shown.editing.steps;
            previewed.editing.unlocked = shown.editing.unlocked;
            previewed.editing.hover = Some(hover);
            previewed.save = shown.save;
            previewed.upgrade_save = shown.upgrade_save;
            previewed
        }
    };
    if data.category_mask & engine_executable::native_values::equipment_type::SHIP_MASK != 0 {
        data.ship_scale = Some(ShipScale::read(layers));
    }
    data.factory_speed = factory_speed(layers, data.category_mask);
    if let Some(group_key) = data.naming_group.as_deref() {
        let groups = cached_naming_groups::<false>(layers);
        if let Some(loc_key) = groups.get(&group_key.to_ascii_lowercase()) {
            data.naming_group = Some(loc_key.clone());
        }
    }

    extra_warnings.extend(data.extra_warnings.iter().cloned());
    if let Some(reason) = &data.design_state_reason {
        extra_warnings.push(reason.clone());
    }
    if let RecordedModules::Unavailable(reason) = &data.fitted_modules
        && kind.is_modular()
    {
        extra_warnings.push(format!(
            "Module slots are unknown because VariantModules is unavailable at this hour ({reason})."
        ));
    }

    let xp_rules = defines::for_layers(layers).and_then(|defines| content_reader_key_names::equipment::ModuleXpRules::load(&defines)).map_err(|error| format!("the mod stack's module experience defines ({error})"));
    let role_icons = data.editing.edit.pick.is_some().then(|| {
        let defines = defines::for_layers(layers).map_err(|error| error.to_string());
        let mut shown = |name: &str| match defines.as_ref().map_err(Clone::clone).and_then(|defines| defines.int32("NInterface", name).map_err(|error| error.to_string())) {
            Ok(value) => value != 0,
            Err(why) => {
                extra_warnings.push(format!("The module entries draw no role icons for NInterface {name}, which the mod stack's defines do not give: {why}"));
                false
            }
        };
        edit::RoleIcons {
            weapons: roles::special_mask(),
            base: edit::family_archetype(&equipment_db, equipment).map(str::to_owned),
            show_base_forbids: shown("EQUIPMENT_DESIGNER_SHOW_MODULE_FORBIDS_BASE_ROLE_ICON"),
            show_specialised_forbids: shown("EQUIPMENT_DESIGNER_SHOW_MODULE_FORBIDS_SPECIALIZED_ROLE_ICON"),
        }
    });
    let admission = data.editing.edit.pick.is_some().then(|| picker::Admission {
        frame: &frame,
        layers,
        content,
        language,
        country: whole_rows::<tables::CountryLinks>(&frame)
            .and_then(|links| link_slot(links, definition.creator_link).ok_or_else(|| format!("The design's country (link {}) is not in CountryLinks at this hour", definition.creator_link))),
    });
    let factors = ModuleFactors { frame: &frame, lexical, country: definition.creator_link };
    let picking = picker::Picking { data: &data, equipment: Some(equipment), database: &equipment_db, xp: Some(xp_rules.as_ref().map_err(Clone::clone)), factors: Some(factors), role_icons, admission };
    let fitted_names: Vec<(String, String)> = recorded_fit(&data.fitted_modules).into_iter().collect();
    let base_chassis = equipment_db.equipment.get(equipment.family).and_then(|base| base.archetype).and_then(|at| equipment_db.equipment.get(at)).and_then(|archetype| archetype.name_str().ok()).unwrap_or(&archetype_key);
    let dropdown = roles::Dropdown {
        data: &data,
        roles: if kind == DesignerKind::Tank { roles::roles(data.editing.recorded_flags, base_chassis, equipment, &equipment_db, &fitted_names) } else { Vec::new() },
    };
    let edit = &data.editing.edit;
    let buttons = super::compose::DesignButtons {
        draft: target.draft,
        edited: saved.map_or_else(|| edit.changed(), |mut saved| {
            if saved.team == data.editing.unchanged_team {
                saved.team = None;
            }
            saved.design_view() != edit.design_view()
        }),
        choosing: edit.pick.is_some() || edit.roles_open || edit.menu.is_some() || data.editing.hover.is_some(),
    };
    let window_name = kind.window_name();
    let name_field = if kind.is_modular() { "equipments/name" } else { "variant_name" };
    let cache_key = WindowCacheKey {
        source_id: request.source_id.clone(),
        revision: request.revision.clone(),
        game_dir: resolve.game_dir.clone(),
        user_dir: resolve.user_dir.clone(),
        visual_revision: visual_revision.to_owned(),
        language: language.to_owned(),
        force_pow2_textures: decode.force_pow2_textures,
        art_stack: layers.art_stack_key(),
        window: window_name.to_owned(),
    };
    #[derive(Hash)]
    struct ResolvedVisuals {
        equipment_icon: ResolvedEquipmentIcon,
        gallery: gallery::Gallery,
        adjusters: Vec<adjusters::Entry>,
        blueprint_name: Option<String>,
        mio_sprite: Option<String>,
        prep_warnings: Vec<String>,
    }

    let empty_tooltips = BTreeMap::new();
    let recorded_language = language.to_owned();
    service.made_from_layers(
        wanted,
        cache_key,
        layers,
        RenderParams {
            window_name,
            scale: request.scale,
            read_hour: None,
            art_from_current_install: true,
            close_paths: &["close_button"],
            tooltip_overrides: &empty_tooltips,
            extra_warnings,
            admitted_gen: Some(admitted_gen),
            scroll: &request.scroll,
        },
        cancel,
        |shared| {
            let guis = shared.guis.as_ref();
            let registry = shared.registry.as_ref();
            let localisation = shared.localisation.as_ref();
            let mut extra = Assets::default();
            for role in &dropdown.roles {
                let sprite = role.sprite();
                if registry.sprite(sprite.as_bytes()).is_some() {
                    add_sprite(&mut extra, &sprite);
                }
            }
            let mut visuals = ResolvedVisuals {
                equipment_icon: ResolvedEquipmentIcon::NoneExpected,
                gallery: gallery::Gallery::default(),
                adjusters: Vec::new(),
                blueprint_name: None,
                mio_sprite: None,
                prep_warnings: Vec::new(),
            };
            add_sprite(&mut extra, "GFX_resources_strip");
            add_sprite(&mut extra, "GFX_production_cost");
            add_sprite(&mut extra, "GFX_navprod_cost");
            add_sprite(&mut extra, "GFX_EMSI_locked");
            add_sprite(&mut extra, "GFX_EMSI_empty");
            add_sprite(&mut extra, "GFX_EMI_unknown");
            add_sprite(&mut extra, "GFX_idea_unknown");
            if matches!(edit.menu, Some(edit::Menu::Teams { .. })) {
                teams::assets(guis, localisation, &data, &mut extra);
            }
            let entries = match kind {
                DesignerKind::Ship => adjusters::sea(&data, &frame, layers, localisation, &mut visuals.prep_warnings),
                DesignerKind::Plane => adjusters::air(&data, definition, &equipment_db, localisation),
                _ => Ok(Vec::new()),
            };
            match entries {
                Ok(entries) => {
                    adjusters::assets(kind, &entries, guis, localisation, &mut extra);
                    visuals.adjusters = entries;
                }
                Err(why) => visuals.prep_warnings.push(format!("Designer adjusters: {why}")),
            }
            extra.add_text(&CHANGE_ICONS.map(|icon| format!("{ICON}{icon} ")).concat());
            extra.add_text(&format!("{ICON}{} ", edit::Experience::of(data.category_mask).icon()));
            if let Some(Err(why)) = &data.experience {
                visuals.prep_warnings.push(format!("experience is not drawn: {why}"));
            }
            if let Some((label, missing)) = shown_save_label(localisation, &data) {
                if let Ok(label) = label {
                    extra.add_text(&label);
                }
                if let Some(why) = missing {
                    visuals.prep_warnings.push(format!("{SAVE_BUTTON}: {why}"));
                }
            }

            if reads_upgrades(kind, guis.template(window_name.as_bytes())) {
                if let RecordedUpgrades::Unavailable { reason, .. } = &data.upgrades {
                    visuals.prep_warnings.push(format!(
                        "Upgrade levels are unknown because VariantUpgrades is unavailable at this hour ({reason})."
                    ));
                }
            }

            let icon_content_res = shared.icon_content(layers, &equipment_db, || {
                dashboard_effects::read_scripted_content(
                    Arc::clone(content),
                    recorded_language.clone(),
                )
            });
            match icon_content_res {
                Ok(icon_content) => {
                    match IconHour::read(&frame, &icon_content) {
                        Ok(icon_hour) => {
                            if kind.is_modular() {
                                visuals.gallery = gallery::Gallery::read(shared, layers, &icon_content, &icon_hour, definition, &data, &mut extra, &mut visuals.prep_warnings);
                            }
                            let picture = match &edit.picture {
                                Some(edit::Picture::Artwork(icon)) => Ok(Some(icon.clone())),
                                Some(edit::Picture::Automatic) => gallery::automatic(&icon_content, &icon_hour, definition, &data.equipment_key),
                                None => variant_icon(&icon_content, &icon_hour, definition, &data.equipment_key),
                            };
                            match picture
                            {
                                Ok(Some(selected)) => {
                                    match resolve_native_equipment_icon(
                                        layers,
                                        registry,
                                        shared.recorded_registry.as_deref(),
                                        &recorded_language,
                                        &selected,
                                        decode,
                                    ) {
                                        NativeIconResolution::Ready {
                                            icon,
                                            provenance,
                                            ..
                                        } => {
                                            match &icon {
                                                Icon::Sprite(sprite) => {
                                                    add_sprite(&mut extra, sprite);
                                                }
                                                Icon::Path(path) => {
                                                    if !path.is_empty() {
                                                        extra
                                                            .textures
                                                            .insert(path.as_bytes().to_vec());
                                                    }
                                                }
                                            }
                                            visuals.equipment_icon =
                                                ResolvedEquipmentIcon::Ready { icon, provenance };
                                        }
                                        NativeIconResolution::ConfirmedMissing {
                                            reason, ..
                                        } => {
                                            visuals.prep_warnings.push(format!(
                                                "Equipment icon for '{equipment_key}' is missing: {reason}"
                                            ));
                                            visuals.equipment_icon =
                                                ResolvedEquipmentIcon::Missing { reason };
                                        }
                                        NativeIconResolution::Refused {
                                            reason,
                                            construct,
                                            ..
                                        } => {
                                            visuals.prep_warnings.push(format!(
                                                "Equipment icon for '{equipment_key}' was refused ({construct}): {reason}"
                                            ));
                                            visuals.equipment_icon =
                                                ResolvedEquipmentIcon::Refused {
                                                    reason,
                                                    construct,
                                                };
                                        }
                                        NativeIconResolution::Failed { reason, .. } => {
                                            visuals.prep_warnings.push(format!(
                                                "Equipment icon for '{equipment_key}' failed to load: {reason}"
                                            ));
                                            visuals.equipment_icon =
                                                ResolvedEquipmentIcon::Failed { reason };
                                        }
                                    }
                                }
                                Ok(None) => {
                                    visuals.equipment_icon = ResolvedEquipmentIcon::NoneExpected;
                                }
                                Err(why) => {
                                    visuals.prep_warnings.push(format!(
                                        "Equipment icon could not be resolved for '{equipment_key}': {why}"
                                    ));
                                    visuals.equipment_icon =
                                        ResolvedEquipmentIcon::Missing { reason: why };
                                }
                            }
                        }
                        Err(error) => {
                            let reason = format!(
                                "Equipment icon hour context is unavailable: {error}"
                            );
                            visuals.prep_warnings.push(reason.clone());
                            visuals.equipment_icon = ResolvedEquipmentIcon::Missing { reason };
                        }
                    }
                }
                Err(why) => {
                    let reason = format!("Equipment icon rules are unavailable: {why}");
                    visuals.prep_warnings.push(reason.clone());
                    visuals.equipment_icon = ResolvedEquipmentIcon::Missing { reason };
                }
            }

            if let RecordedMio::Resolved(mio) = &data.mio
                && let Some(sprite) = &mio.sprite
            {
                if registry.sprite(sprite.as_bytes()).is_some() {
                    add_sprite(&mut extra, sprite);
                    visuals.mio_sprite = Some(sprite.clone());
                } else {
                    visuals.prep_warnings.push(format!(
                        "Manufacturer '{}' emblem sprite '{}' is missing from the loaded interface registry.",
                        loc_or(localisation, &mio.name),
                        sprite
                    ));
                }
            }

            if kind.is_modular() {
                let entry = guis
                    .template(b"equipment_designer_module_slot_entry")
                    .ok_or_else(|| {
                        GameWindowError::refused(
                            "Required template 'equipment_designer_module_slot_entry' is missing from the loaded interface files.",
                        )
                    })?;
                merge_assets(
                    &mut extra,
                    native_gui::assets_in(entry, &|name| guis.template(name), localisation),
                );
                let stat_entry = guis.template(b"stat_entry").ok_or_else(|| {
                    GameWindowError::refused(
                        "Required template 'stat_entry' is missing from the loaded interface files.",
                    )
                })?;
                merge_assets(
                    &mut extra,
                    native_gui::assets_in(stat_entry, &|name| guis.template(name), localisation),
                );
                if let Some(bp_name) = resolve_blueprint_window(&data, guis) {
                    if let Some(bp_root) = guis.template(bp_name.as_bytes()) {
                        merge_assets(
                            &mut extra,
                            native_gui::assets_in(
                                bp_root,
                                &|name| guis.template(name),
                                localisation,
                            ),
                        );
                    }
                    visuals.blueprint_name = Some(bp_name);
                }
                if let RecordedModules::Available { slots, .. } = &data.fitted_modules {
                    for (slot_key, slot_gfx) in &data.module_slots {
                        match slots.get(slot_key) {
                            Some(FittedSlot::Resolved(fitted)) => {
                                let module_gfx = equipment_db
                                    .module_design(&fitted.module)
                                    .and_then(|design| std::str::from_utf8(&design.gfx).ok())
                                    .unwrap_or("");
                                let sprite = resolve_fitted_module_sprite(
                                    &fitted.module,
                                    module_gfx,
                                    |s| registry.sprite(s.as_bytes()).is_some(),
                                );
                                add_sprite(&mut extra, &sprite);
                            }
                            Some(FittedSlot::Unresolved { .. }) => {
                                add_sprite(&mut extra, "GFX_EMI_unknown");
                            }
                            None => {
                                let sprite = resolve_empty_slot_sprite(slot_key, slot_gfx, |s| {
                                    registry.sprite(s.as_bytes()).is_some()
                                });
                                add_sprite(&mut extra, &sprite);
                            }
                        }
                    }
                }
                picking.assets(guis, localisation, &|name| registry.sprite(name.as_bytes()).is_some(), &mut extra);
                if kind == DesignerKind::Tank
                    && let Some(entry) = guis.template(b"tank_designer_role_entry")
                {
                    merge_assets(&mut extra, native_gui::assets_in(entry, &|name| guis.template(name), localisation));
                }
            } else if let DesignerKind::Upgrade(domain) = kind {
                let sub_name = domain.sub_window();
                let sub = guis.template(sub_name.as_bytes()).ok_or_else(|| {
                    GameWindowError::refused(format!(
                        "Required upgrade designer sub-window '{sub_name}' is missing from the loaded interface files."
                    ))
                })?;
                merge_assets(
                    &mut extra,
                    native_gui::assets_in(sub, &|name| guis.template(name), localisation),
                );
                let stat_entry = guis
                    .template(b"equipment_designer_stat_entry")
                    .ok_or_else(|| {
                        GameWindowError::refused(
                            "Required template 'equipment_designer_stat_entry' is missing from the loaded interface files.",
                        )
                    })?;
                merge_assets(
                    &mut extra,
                    native_gui::assets_in(stat_entry, &|name| guis.template(name), localisation),
                );
            }

            let fingerprint = fingerprint_frame(&data, &(&visuals, buttons, &target.design_name, target.name_caret));
            Ok(Prepared {
                assets: extra,
                state: visuals,
                fingerprint: Some(fingerprint),
            })
        },
        |root, _guis, resources, localisation, instance, tooltips, visuals| {
            configure_main_window(
                root,
                resources,
                localisation,
                instance,
                MainWindowContext {
                    dropdown: &dropdown,
                    picking: &picking,
                    data: &data,
                    resource_db: &resource_db,
                    equipment_icon: &visuals.equipment_icon,
                    mio_sprite: visuals.mio_sprite.as_deref(),
                },
                tooltips,
            );
            buttons.configure(root, instance, tooltips);
            if let Some(name) = &target.design_name
                && let Some(field) = find_direct(root, name_field)
                && let Ok(bound) = instance.control(root, field) {
                bound.text = Some(name.clone());
                bound.caret = target.name_caret;
            }
            visuals.gallery.configure(root, instance, &data);
        },
        |plan, main_layout, root, guis, resources, localisation, visuals| {
            buttons.link(root, plan);
            if let Some(Ok(Some(view))) = &data.editing.upgrade_modules
                && let Some(button) = find_direct(root, "auto_upgrade_button")
            {
                plan.view_links.insert(button.path.clone(), view.clone());
            }
            if buttons.choosing {
                plan.back_view = Some(edit.design_view());
            }
            compose_sub_windows(
                plan,
                main_layout,
                root,
                guis,
                resources,
                localisation,
                SubWindowContext {
                    dropdown: &dropdown,
                    picking: &picking,
                    data: &data,
                    equipment_db: &equipment_db,
                    resource_db: &resource_db,
                    blueprint_name: visuals.blueprint_name.as_deref(),
                    equipment_icon: &visuals.equipment_icon,
                },
            )?;
            plan.title = Some(target.design_name.clone().unwrap_or_else(|| resolve_full_title(&data, localisation)));
            buttons.name_field(root, main_layout, plan, name_field, resolve_display_name(&data, localisation));
            let mut menu = super::designer_menu::Menu { layers, decode, plan, layout: main_layout, root, guis, resources };
            adjusters::show(&mut menu, kind, &visuals.adjusters)?;
            if teams::show(&mut menu, &data, localisation)? {
                return Ok(());
            }
            visuals.gallery.compose(&mut menu, &data, localisation)?;
            let model_rect = match edit.menu {
                Some(edit::Menu::Models) => menu.rect("equipment_select_model/border_container").map(square),
                Some(edit::Menu::Pictures) => None,
                _ => model_area(root, main_layout),
            };
            if kind.is_modular() && let Some(rect) = model_rect {
                let key = super::designer_preview::Selection {
                    model: visuals.gallery.current(&data),
                    unit: &data.equipment_key,
                    sprite: std::str::from_utf8(&equipment.sprite).ok().filter(|s| !s.is_empty()),
                    owner: definition.creator_link,
                    tag: &data.tag,
                };
                match super::designer_preview::image(layers, decode, &frame, key) {
                    Ok(image) => plan.illustrations.push((rect, image)),
                    Err(why) => plan.warnings.push(format!("Equipment model: {why}")),
                }
            }
            if let ResolvedEquipmentIcon::Ready { provenance, .. } = &visuals.equipment_icon {
                plan.art_label = Some(provenance.label.clone());
            }
            plan.warnings.extend(visuals.prep_warnings.iter().cloned());
            Ok(())
        },
    )
}

fn model_area(root: &Element, layout: &native_gui::Layout) -> Option<[f32; 4]> {
    let [x, y, w, h] = if let Some(panel) = find_direct(root, "border_container") {
        layout.regions.iter().find(|r| r.path == panel.path)?.rect
    } else {
        let button = find_direct(root, "toggle_model_selector_button")?.button()?;
        let [x, y] = button.position.map(|n| n as f32);
        let [w, h] = button.size.map(|n| n as f32);
        [x, y, w, h]
    };
    Some(square([x, y, w, h]))
}

fn square([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let side = w.min(h);
    [x + (w - side) / 2.0, y + (h - side) / 2.0, side, side]
}

#[derive(Clone, Copy)]
struct SubunitInputs<'a> {
    definition: &'a VariantDefinitionRow,
    design_state: Option<&'a VariantDesignState>,
    designs: &'a [SubunitDesignRow],
    modules: &'a [VariantModuleRow],
    lexical: &'a [LexicalTokenRow],
    equipment_db: &'a Database,
    lanes: Option<[Option<i64>; 10]>,
}

fn subunit_figures(kind: DesignerKind, inputs: SubunitInputs<'_>, layers: &ResolvedLayers) -> Option<SubunitFigures> {
    let chosen = designer_subunit(&inputs)?;
    let SubunitInputs { design_state, lexical, equipment_db, lanes, .. } = inputs;
    let support = category_mask("support").unwrap_or(0);
    let subunit = chosen.map_or(designer_rules::Subunit { stats: &[], support: false, fuel_factor: designer_rules::SCALE }, |row| designer_rules::Subunit {
        stats: &row.design.stats,
        support: row.design.types & support != 0,
        fuel_factor: row.design.fuel_factor,
    });
    let state = design_state.filter(|state| !state.stat_cache.is_empty());
    let mut composed: BTreeMap<usize, i64> = equipment_values(state, lanes).into_iter().map(|(index, value)| (index, designer_rules::designer_stat(subunit, index, value))).collect();
    if kind == DesignerKind::Ship {
        if let Ok(scale) = ShipScale::read(layers) {
            for (&index, value) in &mut composed {
                *value = scale.shown(index, *value);
            }
        }
        return Some(SubunitFigures { max_strength: None, supply_consumption: None, composed });
    }
    if kind == DesignerKind::Plane {
        let supply = || {
            let need_factor = defines::for_layers(layers).ok()?.fixed5("NAir", "SUPPLY_NEED_FACTOR").ok()?;
            let wing_size = match chosen {
                None => 0,
                Some(row) => {
                    let name = spell(lexical, row.token)?;
                    use content_reader_key_names::unit_leader::AirWings as _;
                    let units = content_reader_key_names::unit_leader::sub_units(layers).ok()?;
                    let carrier = units.air_carrier_capable(name.as_bytes(), equipment_db).ok()?;
                    units.air_wing_sizes(name.as_bytes(), equipment_db).ok()?[usize::from(carrier)]
                }
            };
            Some(designer_rules::plane_supply_use(wing_size, need_factor))
        };
        return Some(SubunitFigures { max_strength: None, supply_consumption: supply(), composed });
    }
    let state = state?;
    Some(SubunitFigures {
        max_strength: Some(designer_rules::designer_stat(subunit, designer_rules::MAX_STRENGTH, equipment_of(state, designer_rules::MAX_STRENGTH))),
        supply_consumption: Some(designer_rules::designer_stat(subunit, designer_rules::SUPPLY_CONSUMPTION, equipment_of(state, designer_rules::SUPPLY_CONSUMPTION))),
        composed,
    })
}

fn equipment_of(state: &VariantDesignState, index: usize) -> i64 {
    state
        .mission_stats
        .iter()
        .find(|mission| mission.mask == 0)
        .and_then(|mission| mission.stats.iter().find(|entry| entry.index as usize == index))
        .or_else(|| state.stat_cache.iter().find(|entry| entry.index as usize == index))
        .map_or(0, |entry| entry.value)
}

fn equipment_values(state: Option<&VariantDesignState>, lanes: Option<[Option<i64>; 10]>) -> BTreeMap<usize, i64> {
    let mut values: BTreeMap<usize, i64> = state.map_or_else(BTreeMap::new, |state| (0..stat_metadata().len()).map(|index| (index, equipment_of(state, index))).collect());
    for (lane, &index) in VariantStatsRow::LANE_STATS.iter().enumerate() {
        let overridden = state.and_then(|state| state.mission_stats.iter().find(|mission| mission.mask == 0)).and_then(|mission| mission.stats.iter().find(|entry| entry.index == index)).map(|entry| entry.value);
        match lanes.and_then(|lanes| lanes[lane]).map(|value| overridden.unwrap_or(value)) {
            Some(value) => values.insert(index as usize, value),
            None => values.remove(&(index as usize)),
        };
    }
    values
}

struct SubunitSources<'a> {
    frame: &'a DecodedFrame,
    layers: &'a ResolvedLayers,
    dlc_mask: Option<u32>,
}

fn subunit_part(inputs: &SubunitInputs<'_>, sources: &SubunitSources<'_>) -> Option<Result<SubunitPart, String>> {
    let Some(chosen) = designer_subunit(inputs) else {
        return Some(Err("the sub-unit the design fits, which the recorded sub-units cannot decide at this hour".to_owned()));
    };
    let chosen = chosen?;
    let state = inputs.design_state.filter(|state| !state.stat_cache.is_empty());
    let Some(key) = spell(inputs.lexical, chosen.token) else {
        return Some(Err(format!("the sub-unit the design fits, whose token {} has no recorded spelling", chosen.token)));
    };
    let global = inputs.designs.partition_point(|row| (row.scope, row.token) < (SubunitDesignRow::GLOBAL, chosen.token));
    let Some(row) = inputs.designs.get(global).filter(|row| row.scope == SubunitDesignRow::GLOBAL && row.token == chosen.token) else {
        return Some(Err(format!("the sub-unit {key}'s own definition, missing at this hour")));
    };
    let creator = inputs.definition.creator_link;
    let doctrines = || cached_doctrines(sources.layers);
    let bonuses = sources
        .frame
        .complete::<tables::CountryUnitBonuses>()
        .map_err(|why| format!("the country's sub-unit bonuses, missing at this hour ({why})"))
        .map(|rows| {
            rows.iter()
                .filter(|bonus| bonus.country == creator)
                .map(|bonus| SubunitBonus {
                    name: bonus_name(bonus, inputs.lexical, &doctrines),
                    scale: designer_rules::SCALE,
                    steps: unit_bonus_steps(bonus, row.token, &row.design.categories),
                })
                .collect()
        });
    let categories: Result<Vec<String>, String> = row
        .design
        .categories
        .iter()
        .map(|&token| spell(inputs.lexical, token).ok_or_else(|| format!("the sub-unit {key}'s category token {token}, which has no recorded spelling")))
        .collect();
    let technologies = categories.and_then(|categories| technology_bonuses(sources, inputs.definition, &key, &categories));
    let limits = defines::for_layers(sources.layers)
        .map_err(|error| error.to_string())
        .and_then(|defines| defines.fixed5("NMilitary", "MAX_CASUALTY_TRICKLEBACK").map_err(|error| error.to_string()))
        .map(|max_casualty_trickleback| designer_rules::Limits { max_casualty_trickleback })
        .map_err(|why| format!("the sub-unit's casualty trickleback, held at NMilitary MAX_CASUALTY_TRICKLEBACK, which the mod stack does not give ({why})"));
    let support = category_mask("support").unwrap_or(0);
    Some(Ok(SubunitPart {
        key,
        stats: row.design.stats.clone(),
        support: row.design.types & support != 0,
        fuel_factor: row.design.fuel_factor,
        equipment: equipment_values(state, inputs.lanes),
        limits,
        bonuses,
        technologies,
    }))
}

fn technology_bonuses(sources: &SubunitSources<'_>, definition: &VariantDefinitionRow, subunit: &str, categories: &[String]) -> Result<Vec<Result<SubunitBonus, String>>, String> {
    let links = country_links(sources.frame, definition.creator_link)?;
    let research = sources.frame.complete::<tables::ResearchTechnologies>().map_err(|error| format!("the country's researched technologies, missing at this hour ({error})"))?;
    let mut levels: HashMap<i32, i32> = HashMap::new();
    for &link in links.iter().rev() {
        let start = research.partition_point(|row| row.country < link);
        let end = research.partition_point(|row| row.country <= link);
        levels.extend(research[start..end].iter().map(|row| (row.database_index, row.level)));
    }
    let mut templates: Vec<&replay_data::rows::TechnologyDefinitionRow> = sources
        .frame
        .complete::<tables::TechnologyDefinitions>()
        .map_err(|error| format!("the technologies, missing at this hour ({error})"))?
        .iter()
        .collect();
    templates.sort_by_key(|row| row.database_index);
    let catalog = cached_technologies(sources.layers).map_err(|why| format!("the technologies' sub-unit bonuses, which the mod stack does not give ({why})"))?;
    let reach = sources.layers.unproven_reach();
    let equipment_withheld = (!reach.is_empty()).then(|| reach.catalogue(&["common/units/equipment"]));
    let mut bonuses = Vec::new();
    for template in templates {
        let level = levels.get(&template.database_index).copied().unwrap_or(0);
        if level <= 0 {
            continue;
        }
        let id = String::from_utf8_lossy(c_string(&template.id)).into_owned();
        match catalog.template(template.database_index, &template.id) {
            Ok(Some(technology)) => {
                let steps = technology_steps(technology, subunit, categories);
                if !steps.is_empty() {
                    bonuses.push(Ok(SubunitBonus { name: technology_name(technology, &catalog, sources.dlc_mask, equipment_withheld.as_ref()), scale: i64::from(level).wrapping_mul(designer_rules::SCALE), steps }));
                }
            }
            Ok(None) => bonuses.push(Err(format!("the technology {id}, which the mod stack does not define"))),
            Err(why) => bonuses.push(Err(format!("the technology {id}, whose sub-unit bonuses cannot be read ({why})"))),
        }
    }
    Ok(bonuses)
}

fn cached_doctrines(layers: &ResolvedLayers) -> Result<Arc<content_reader_military::doctrines::Database>, String> {
    #[derive(Default)]
    struct Cached(content_reader_layers::content::diagnostics::Once<Result<Arc<content_reader_military::doctrines::Database>, String>>);
    layers
        .derived::<Cached>()
        .0
        .get_or_init(|| content_reader_military::doctrines::read(layers).map(Arc::new).map_err(|error| error.to_string()))
        .clone()
}

fn designer_subunit<'a>(inputs: &SubunitInputs<'a>) -> Option<Option<&'a SubunitDesignRow>> {
    let SubunitInputs { definition, designs, modules, lexical, equipment_db, .. } = *inputs;
    let scope = definition.creator_link;
    let start = designs.partition_point(|row| row.scope < scope);
    let end = designs.partition_point(|row| row.scope <= scope);
    let listed = &designs[start..end];
    let mut owned = Vec::with_capacity(listed.len());
    for row in listed {
        let Recorded::Value(listing) = &row.listing else {
            return None;
        };
        let requirements: Vec<(u32, i64)> = row.design.requirements.iter().map(|need| (need.archetype_token, need.amount_raw)).collect();
        let module_needs: Vec<designer_rules::ModuleNeed> = listing
            .module_needs
            .iter()
            .map(|need| designer_rules::ModuleNeed { group: need.group, token: need.token, amount: need.amount })
            .collect();
        owned.push((row, listing, requirements, module_needs));
    }
    let candidates: Vec<Candidate<'_>> = owned
        .iter()
        .map(|(row, listing, requirements, module_needs)| Candidate {
            ordinal: listing.ordinal,
            unlocked: listing.unlocked,
            needs: requirements,
            types: row.design.types,
            module_needs,
        })
        .collect();
    let category = |token: u32| spell(lexical, token).and_then(|name| equipment_db.module_design(name.as_bytes()).map(|module| module.category.clone()));
    let fitted_categories: Vec<(u32, Option<Vec<u8>>)> = modules
        .iter()
        .filter(|module| module.definition_token != 0)
        .map(|module| (module.definition_token, category(module.definition_token)))
        .collect();
    let fitted = |token: u32| {
        let spelled = spell(lexical, token);
        fitted_categories
            .iter()
            .filter(|(module, category)| *module == token || spelled.as_deref().zip(category.as_deref()).is_some_and(|(name, category)| name.as_bytes() == category))
            .count() as i32
    };
    let design = Design { archetype: definition.archetype_token, categories: definition.classifier_flags, fitted: &fitted };
    Some(designer_rules::designer_subunit(&candidates, &design).map(|at| owned[at].0))
}

fn slice_by_variant<T>(rows: &[T], variant_id: u64, key: impl Fn(&T) -> u64) -> &[T] {
    let start = rows.partition_point(|row| key(row) < variant_id);
    let end = rows.partition_point(|row| key(row) <= variant_id);
    &rows[start..end]
}

fn resolve_variant_tag(frame: &DecodedFrame, definition: &VariantDefinitionRow) -> String {
    let link_id = if definition.origin_link != 0 { definition.origin_link } else { definition.creator_link };
    if link_id == 0 {
        return String::new();
    }
    let Ok(links) = frame.complete::<tables::CountryLinks>() else {
        return String::new();
    };
    let Some(slot) = link_slot(links, link_id) else {
        return String::new();
    };
    if let Ok(model_countries) = graphics_countries::read(frame)
        && let Some(country) = model_countries.get(&slot)
    {
        if let Some(orig) = country.original_tag.as_deref()
            && !orig.is_empty()
        {
            return orig.to_owned();
        }
        if !country.tag.is_empty() {
            return country.tag.clone();
        }
    }
    if let Ok(countries) = frame.complete::<tables::Countries>()
        && let Some(country) = countries.iter().find(|row| row.canonical_slot == slot)
        && let Ok(tag) = std::str::from_utf8(c_string(&country.tag))
        && !tag.is_empty()
    {
        return tag.to_owned();
    }
    String::new()
}

struct ExtractInputs<'a> {
    kind: DesignerKind,
    tag: &'a str,
    equipment_key: &'a str,
    archetype_key: &'a str,
    equipment: &'a Equipment,
    equipment_db: &'a Database,
    definition: &'a VariantDefinitionRow,
    design_state: Option<&'a VariantDesignState>,
    design_state_reason: Option<String>,
    stats_row: Option<&'a VariantStatsRow>,
    stats: RecordedStats,
    figures: Option<SubunitFigures>,
    module_rows: Result<&'a [VariantModuleRow], String>,
    upgrade_rows: Result<&'a [VariantUpgradeRow], String>,
    lexical: &'a [LexicalTokenRow],
    mio_lookup: Option<Result<Option<&'a IndustrialOrganisationRow>, String>>,
}

fn mio_display(row: &IndustrialOrganisationRow, lexical: &[LexicalTokenRow], trait_count: Option<i32>) -> ResolvedMio {
    let token = spell(lexical, row.token).unwrap_or_default();
    let text = |bytes: &[u8]| std::str::from_utf8(c_string(bytes)).ok().filter(|value| !value.is_empty()).map(str::to_owned);
    let sprite = text(&row.icon).or_else(|| (!token.is_empty()).then(|| format!("GFX_idea_{token}")));
    ResolvedMio { name: text(&row.name).unwrap_or(token), sprite, trait_count }
}

fn extract_design_data(inputs: ExtractInputs<'_>) -> EquipmentDesignData {
    let ExtractInputs {
        kind,
        tag,
        equipment_key,
        archetype_key,
        equipment,
        equipment_db,
        definition,
        design_state,
        design_state_reason,
        stats_row,
        stats,
        figures,
        module_rows,
        upgrade_rows,
        lexical,
        mio_lookup,
    } = inputs;
    let mut extra_warnings = Vec::new();
    let base_name = std::str::from_utf8(c_string(&definition.display_name))
        .ok()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .unwrap_or_default();
    let version_suffix = std::str::from_utf8(c_string(&definition.variant_name))
        .ok()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .unwrap_or_default();

    let naming_group = design_state
        .and_then(|state| state.division_names_group.as_deref())
        .and_then(|bytes| std::str::from_utf8(c_string(bytes)).ok())
        .filter(|text| !text.is_empty())
        .map(str::to_owned);

    let mio_id = design_state
        .map(|state| state.design_team)
        .filter(|&id| id != 0)
        .or_else(|| stats_row.map(|row| row.organisation).filter(|&id| id != 0));
    let mio_trait_count = stats_row
        .filter(|row| row.organisation != 0)
        .map(|row| row.organisation_trait_count)
        .filter(|&count| count >= 0)
        .or_else(|| {
            design_state
                .filter(|state| state.design_team != 0)
                .map(|state| state.design_team_traits)
                .filter(|&count| count >= 0)
        });
    let mio = match (mio_id, mio_lookup) {
        (None, _) => RecordedMio::None,
        (Some(_), Some(Ok(Some(row)))) => RecordedMio::Resolved(mio_display(row, lexical, mio_trait_count)),
        (Some(id), Some(Ok(None))) => RecordedMio::Unresolved {
            id,
            trait_count: mio_trait_count,
            reason: format!(
                "Not recorded: manufacturer #{id} is absent from IndustrialOrganisations at this hour."
            ),
        },
        (Some(id), Some(Err(reason))) => RecordedMio::Unresolved {
            id,
            trait_count: mio_trait_count,
            reason: format!(
                "Not recorded: IndustrialOrganisations is unavailable at this hour ({reason})."
            ),
        },
        (Some(id), None) => RecordedMio::Unresolved {
            id,
            trait_count: mio_trait_count,
            reason: "Not recorded: IndustrialOrganisations was not read for this design.".to_owned(),
        },
    };

    let module_slots: Vec<(String, String)> = equipment
        .module_slots
        .iter()
        .enumerate()
        .map(|(index, raw_name)| {
            let slot_name = String::from_utf8_lossy(raw_name).into_owned();
            let slot_gfx = equipment
                .module_slot_rules
                .get(index)
                .and_then(|rule| std::str::from_utf8(&rule.gfx).ok())
                .unwrap_or("")
                .to_owned();
            (slot_name, slot_gfx)
        })
        .collect();

    let fitted_modules = match module_rows {
        Ok(rows) => {
            let mut slots = BTreeMap::new();
            let mut unattributed_unresolved = None;
            for row in rows {
                if row.definition_active == 0 {
                    continue;
                }
                let Some(slot) = spell(lexical, row.slot) else {
                    let msg = format!(
                        "Not recorded: active module row slot token {} is not spelled in LexicalTokens.",
                        row.slot
                    );
                    extra_warnings.push(msg.clone());
                    unattributed_unresolved.get_or_insert(msg);
                    continue;
                };
                let Some(module) = spell(lexical, row.definition_token) else {
                    let msg = format!(
                        "Not recorded: fitted module token {} in slot '{slot}' is not spelled in LexicalTokens.",
                        row.definition_token
                    );
                    extra_warnings.push(msg.clone());
                    slots.insert(
                        slot,
                        FittedSlot::Unresolved {
                            token: row.definition_token,
                            reason: msg,
                        },
                    );
                    continue;
                };
                let design = equipment_db.module_design(&module);
                let category = design
                    .and_then(|d| std::str::from_utf8(&d.category).ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let gui_category = design
                    .and_then(|d| std::str::from_utf8(&d.gui_category).ok())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                slots.insert(
                    slot,
                    FittedSlot::Resolved(FittedModule {
                        module,
                        category,
                        gui_category,
                    }),
                );
            }
            RecordedModules::Available {
                slots,
                unattributed_unresolved,
            }
        }
        Err(reason) => RecordedModules::Unavailable(reason),
    };

    let inherited_upgrades = collect_equipment_upgrades(equipment, equipment_db);
    let upgrades = match upgrade_rows {
        Ok(rows) => {
            let mut upgrade_levels: HashMap<String, u8> = HashMap::new();
            let mut unresolved_reason: Option<String> = None;
            for row in rows {
                match u32::try_from(row.definition_token)
                    .ok()
                    .and_then(|token| spell(lexical, token))
                {
                    Some(key) => {
                        upgrade_levels.insert(key.to_ascii_lowercase(), row.level);
                    }
                    None => {
                        let msg = format!(
                            "Not recorded: upgrade token {} is not spelled in LexicalTokens.",
                            row.definition_token
                        );
                        extra_warnings.push(msg.clone());
                        unresolved_reason.get_or_insert(msg);
                    }
                }
            }
            let entries = inherited_upgrades
                .into_iter()
                .map(|key| {
                    let level = match upgrade_levels.get(&key.to_ascii_lowercase()).copied() {
                        Some(lvl) => Some(lvl),
                        None if unresolved_reason.is_some() => None,
                        None => Some(0),
                    };
                    (key, level)
                })
                .collect();
            RecordedUpgrades::Available {
                entries,
                unresolved_reason,
            }
        }
        Err(reason) => RecordedUpgrades::Unavailable {
            keys: inherited_upgrades,
            reason,
        },
    };

    let build_cost = stats.lane(VariantStatsRow::BUILD_COST_IC);
    let build_resources = design_state.map(|state| {
        state
            .build_resources
            .iter()
            .filter(|entry| entry.value > 0)
            .map(|entry| {
                let key = spell(lexical, entry.index);
                if key.is_none() {
                    extra_warnings.push(format!(
                        "Not recorded: resource token {} is not spelled in LexicalTokens.",
                        entry.index
                    ));
                }
                RecordedResource {
                    key,
                    token: entry.index,
                    amount: entry.value,
                }
            })
            .collect()
    });

    let niche_frame = design_state.map(|state| state.role_icon_index.max(1));

    EquipmentDesignData {
        kind,
        tag: tag.to_owned(),
        equipment_key: equipment_key.to_owned(),
        archetype_key: archetype_key.to_owned(),
        air_map_icon_frame: collect_air_map_icon_frame(equipment_key, equipment, equipment_db),
        category_mask: definition.classifier_flags,
        base_name,
        version_suffix,
        append_version: definition.append_variant_name != 0,
        auto_upgraded: design_state.map(|state| state.auto_upgraded != 0),
        design_state_reason,
        naming_group,
        niche_frame,
        mio,
        teams: None,
        team_upgrade: Ok(None),
        module_slots,
        fitted_modules,
        mission_deltas: design_state.map(adjusters::mission_deltas).unwrap_or_default(),
        upgrades,
        stats,
        figures,
        manpower: design_state.map(|state| state.manpower),
        build_cost,
        conversion: None,
        build_resources,
        extra_warnings,
        licensed: definition.origin_link != 0,
        editing: Editing::default(),
        compared: None,
        sources: Err("The design's stat sources have not been worked out".to_owned()),
        ship_scale: None,
        naval: None,
        factory_speed: Err("The factory speed defines have not been read".to_owned()),
        subunit: None,
        restricted: None,
        experience: None,
        save: None,
        upgrade_save: None,
    }
}

fn add_sprite(assets: &mut Assets, name: &str) {
    if !name.is_empty() {
        assets.sprites.insert(name.as_bytes().to_vec());
    }
}

fn merge_assets(target: &mut Assets, added: Assets) {
    target.sprites.extend(added.sprites);
    target.fonts.extend(added.fonts);
    target.textures.extend(added.textures);
}

fn collect_air_map_icon_frame(
    equipment_key: &str,
    equipment: &Equipment,
    database: &Database,
) -> i32 {
    if equipment.air_map_icon_frame > 0 {
        return equipment.air_map_icon_frame;
    }
    let stem = equipment_key
        .trim_end_matches(|ch: char| ch.is_ascii_digit())
        .trim_end_matches('_');
    if !stem.is_empty()
        && stem != equipment_key
        && let Some(base) = database.named(stem)
        && base.air_map_icon_frame > 0
    {
        return base.air_map_icon_frame;
    }
    let mut current = equipment;
    let mut visited = Vec::new();
    loop {
        if current.air_map_icon_frame > 0 {
            return current.air_map_icon_frame;
        }
        let parent = &database.equipment[current.parent];
        if !std::ptr::eq(parent, current) && !visited.contains(&current.parent) {
            visited.push(current.parent);
            current = parent;
            continue;
        }
        if let Some(arch_idx) = current.archetype {
            let arch = &database.equipment[arch_idx];
            if !std::ptr::eq(arch, current) && !visited.contains(&arch_idx) {
                visited.push(arch_idx);
                current = arch;
                continue;
            }
        }
        break;
    }
    0
}

fn collect_equipment_upgrades(equipment: &Equipment, database: &Database) -> Vec<String> {
    if !equipment.upgrades.is_empty() {
        return equipment
            .upgrades
            .iter()
            .map(|raw| String::from_utf8_lossy(raw).into_owned())
            .collect();
    }
    let mut current = equipment;
    let mut visited = Vec::new();
    loop {
        if !current.upgrades.is_empty() {
            return current
                .upgrades
                .iter()
                .map(|raw| String::from_utf8_lossy(raw).into_owned())
                .collect();
        }
        let parent = &database.equipment[current.parent];
        if !std::ptr::eq(parent, current) && !visited.contains(&current.parent) {
            visited.push(current.parent);
            current = parent;
            continue;
        }
        if let Some(arch_idx) = current.archetype {
            let arch = &database.equipment[arch_idx];
            if !std::ptr::eq(arch, current) && !visited.contains(&arch_idx) {
                visited.push(arch_idx);
                current = arch;
                continue;
            }
        }
        break;
    }
    Vec::new()
}

fn discover_upgrade_slots(root: &Element, kind: DesignerKind) -> Vec<usize> {
    let mut upgrade_slots: Vec<usize> = find_direct(root, "equipment_modules")
        .map(|modules| {
            modules
                .children
                .iter()
                .filter_map(|child| {
                    element_name(child)
                        .strip_prefix("equipment_upgrade_")
                        .and_then(|suffix| suffix.parse::<usize>().ok())
                })
                .collect()
        })
        .unwrap_or_default();
    upgrade_slots.sort_unstable();
    upgrade_slots.dedup();
    if upgrade_slots.is_empty() && matches!(kind, DesignerKind::Tank) {
        upgrade_slots.extend([0, 1]);
    }
    upgrade_slots
}

fn reads_upgrades(kind: DesignerKind, root: Option<&Element>) -> bool {
    match kind {
        DesignerKind::Upgrade(_) => true,
        DesignerKind::Ship | DesignerKind::Tank | DesignerKind::Plane => {
            root.is_some_and(|root| !discover_upgrade_slots(root, kind).is_empty())
        }
    }
}

fn resolve_blueprint_window(data: &EquipmentDesignData, guis: &native::Guis) -> Option<String> {
    let tag_lower = data.tag.to_ascii_lowercase();
    let candidates = [
        format!("equipment_designer_{}_{tag_lower}", data.equipment_key),
        format!("equipment_designer_{}", data.equipment_key),
        format!("equipment_designer_{}_{tag_lower}", data.archetype_key),
        format!("equipment_designer_{}", data.archetype_key),
    ];
    candidates
        .into_iter()
        .find(|name| guis.template(name.as_bytes()).is_some())
}

fn expand_held_refs(localisation: &Localisation, text: &str, depth: usize) -> Option<String> {
    if depth == 0 || !text.contains('$') {
        return Some(text.to_owned());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('$') {
            let token = &after[..end];
            let key = token.split('|').next().unwrap_or(token);
            if !key.is_empty()
                && let Some(resolved) = localisation.get(key)
            {
                if localisation.withheld(key).is_some() {
                    return None;
                }
                out.push_str(&expand_held_refs(localisation, resolved, depth - 1)?);
            } else {
                out.push('$');
                out.push_str(token);
                out.push('$');
            }
            rest = &after[end + 1..];
        } else {
            out.push('$');
            rest = after;
            break;
        }
    }
    out.push_str(rest);
    Some(out)
}

fn designer_text(localisation: &Localisation, key: &str) -> Option<String> {
    let raw = localisation.get(key)?;
    if raw.contains('$') && localisation.reaches_withheld(key) {
        return Some(content_reader_localisation::localisation::WITHHELD_TEXT.to_owned());
    }
    Some(expand_held_refs(localisation, raw, 4).unwrap_or_else(|| content_reader_localisation::localisation::WITHHELD_TEXT.to_owned()))
        .filter(|text| !text.is_empty())
}

pub(super) fn loc_or<'a>(localisation: &'a Localisation, key: &'a str) -> String {
    designer_text(localisation, key).unwrap_or_else(|| key.to_owned())
}

fn loc_for_tag(localisation: &Localisation, tag: &str, key: &str) -> String {
    if !tag.is_empty()
        && let Some(text) = edit::variant(localisation, &format!("{}_{key}", tag.to_ascii_uppercase()))
    {
        return text;
    }
    loc_or(localisation, key)
}

fn resolve_display_name(data: &EquipmentDesignData, localisation: &Localisation) -> String {
    if !data.base_name.is_empty() {
        localisation
            .get(&data.base_name)
            .map(str::to_owned)
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| data.base_name.clone())
    } else {
        loc_for_tag(localisation, &data.tag, &data.equipment_key)
    }
}

fn resolve_full_title(data: &EquipmentDesignData, localisation: &Localisation) -> String {
    let display = resolve_display_name(data, localisation);
    let suffix = if data.version_suffix.is_empty() {
        String::new()
    } else {
        localisation
            .get(&data.version_suffix)
            .map(str::to_owned)
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| data.version_suffix.clone())
    };
    if data.append_version && !suffix.is_empty() {
        format!("{display} {suffix}")
    } else {
        display
    }
}

fn loc_opt(localisation: &Localisation, key: &str) -> Option<String> {
    designer_text(localisation, key)
}

pub(crate) fn resolve_plane_role(category: u64, localisation: &Localisation) -> Option<String> {
    if category == 0 {
        return None;
    }
    let names = category_names(category).ok()?;
    let mut fallback_cat: Option<String> = None;
    for name in &names {
        let designer_key = format!("plane_designer_{name}");
        if let Some(label) = loc_opt(localisation, &designer_key) {
            return Some(label);
        }
        if let Some(label) = loc_opt(localisation, name) {
            fallback_cat.get_or_insert(label);
        }
    }
    fallback_cat
}

pub(crate) fn format_resources_text(
    build_resources: Option<&[RecordedResource]>,
    resource_db: &ResourceDatabase,
    localisation: &Localisation,
    warnings: &mut Vec<String>,
) -> String {
    let Some(resources) = build_resources else {
        return NOT_RECORDED_VALUE.to_owned();
    };
    let mut out = String::new();
    let numbered = resource_db.numbered();
    for entry in resources {
        let amount = (entry.amount as f64 / FIXED5_SCALE).round() as i64;
        if amount <= 0 {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        let Some(token) = entry.key.as_deref() else {
            out.push_str(&amount.to_string());
            warnings.push(format!(
                "Resource token {} is not spelled in LexicalTokens; showing the amount alone.",
                entry.token
            ));
            continue;
        };
        if let Some(resource) = numbered
            .iter()
            .find(|row| row.token.eq_ignore_ascii_case(token))
            && let Some(frame) = resource.icon_frame
        {
            out.push_str(&format!("{amount}{ICON}resources_strip|{frame}"));
        } else {
            let label = loc_or(localisation, token);
            out.push_str(&format!("{amount} {label}"));
            warnings.push(format!(
                "Resource '{token}' has no icon frame in resources_strip; showing text amount."
            ));
        }
    }
    out
}

fn format_production_cost(kind: DesignerKind, build_cost: Option<i64>, cap: Option<i64>, localisation: &Localisation) -> String {
    let naval = kind == DesignerKind::Ship;
    let Some(cost) = build_cost else {
        return loc_or(localisation, "STAT_COMMON_BUILD_COST_IC");
    };
    let branch = if naval { "NAVAL" } else { "LAND" };
    let (key, args) = match cap.filter(|cap| *cap > 0) {
        None => (format!("DIVISION_PRODUCTION_COST_{branch}"), vec![("VALUE", Argument::Fixed5(cost))]),
        Some(cap) => {
            let form = if cap < cost { "_MAX_EXCEEDED" } else { "_MAX" };
            (format!("DIVISION_PRODUCTION_COST_{branch}{form}"), vec![("VALUE", Argument::Fixed5(cost)), ("MAX", Argument::Fixed5(cap))])
        }
    };
    let shown = localisation.get(&key).and_then(|_| localisation.localise_with_fallbacks(key.as_bytes(), &args).0.ok()).filter(|text| !text.is_empty());
    shown.unwrap_or_else(|| format!("{key} {}", format_fixed5(cost, if naval { 0 } else { 2 })))
}

fn apply_equipment_icon(instance: &mut Instance, root: &Element, control_name: &str, icon: &ResolvedEquipmentIcon, resources: &dyn Resources) {
    let selected = match icon {
        ResolvedEquipmentIcon::Ready { icon, .. } => Some(icon),
        _ => None,
    };
    crate::designer_menu::set_icon(instance, root, control_name, selected, resources);
}

fn element_name(element: &Element) -> &str {
    std::str::from_utf8(element.name_bytes()).unwrap_or("")
}

struct MainWindowContext<'a> {
    dropdown: &'a roles::Dropdown<'a>,
    picking: &'a picker::Picking<'a>,
    data: &'a EquipmentDesignData,
    resource_db: &'a ResourceDatabase,
    equipment_icon: &'a ResolvedEquipmentIcon,
    mio_sprite: Option<&'a str>,
}

fn configure_main_window(
    root: &Element,
    resources: &dyn Resources,
    localisation: &Localisation,
    instance: &mut Instance,
    ctx: MainWindowContext<'_>,
    tooltips: &mut BTreeMap<String, GameWindowTooltip>,
) {
    let MainWindowContext {
        dropdown,
        picking,
        data,
        resource_db,
        equipment_icon,
        mio_sprite,
    } = ctx;
    hide_every(instance, root, &EDITING_CONTROLS);
    teams::configure_upgrade(root, instance, data, localisation, tooltips);
    disable_by_name(instance, root, "auto_button");
    if let Some(button) = find_direct(root, "auto_button") {
        tooltips.insert(button.path.clone(), GameWindowTooltip {
            title: loc_or(localisation, "EQUIPMENT_DESIGNER_AUTO_BUTTON"),
            body: None,
            detail: None,
            missing: vec!["Auto Design requires the AI equipment rules omitted from the recording.".to_owned()],
        });
    }
    if let Some(button) = find_direct(root, "auto_upgrade_button") {
        if !matches!(data.editing.upgrade_modules, Some(Ok(Some(_)))) {
            disable_by_name(instance, root, "auto_upgrade_button");
        }
        let missing = data.editing.upgrade_modules.as_ref().and_then(|result| result.as_ref().err()).cloned();
        tooltips.insert(button.path.clone(), GameWindowTooltip {
            title: loc_or(localisation, "EQUIPMENT_DESIGNER_AUTO_UPGRADE_BUTTON_DESC"),
            body: None,
            detail: None,
            missing: missing.into_iter().collect(),
        });
    }
    if let Some((label, _)) = shown_save_label(localisation, data) {
        if let Ok(label) = label {
            set_text_by_name(instance, root, SAVE_BUTTON, label);
        }
    }
    if !matches!(data.experience, Some(Ok(_))) {
        hide_by_name(instance, root, "experience");
    }
    if let Some(Ok(points)) = &data.experience {
        let key = match edit::Experience::of(data.category_mask) {
            edit::Experience::Army => "DESIGNER_ARMY_EXPERIENCE",
            edit::Experience::Navy => "DESIGNER_NAVY_EXPERIENCE",
            edit::Experience::Air => "DESIGNER_AIR_EXPERIENCE",
        };
        let whole = i32::try_from(points / 100_000).unwrap_or(i32::MAX);
        if let Ok(text) = localisation.localise_with_fallbacks(key.as_bytes(), &[("VALUE", Argument::Int32(whole))]).0 {
            set_text_by_name(instance, root, "experience", text);
        }
    }
    let display_name = resolve_display_name(data, localisation);
    let version_suffix = if data.version_suffix.is_empty() {
        String::new()
    } else {
        localisation
            .get(&data.version_suffix)
            .map(str::to_owned)
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| data.version_suffix.clone())
    };
    let mio_role_body = loc_or(localisation, "INDUSTRIAL_ORG_LIST_WINDOW_TITLE");

    if data.kind.is_modular() {
        picking.header(root, resources, localisation, instance);
        for modal in [
            "historical_select_design",
            "designer_intel_container",
            "referenced_info",
            "select_model",
            "ship_category_icon",
        ] {
            hide_by_name(instance, root, modal);
        }

        set_text_by_name(
            instance,
            root,
            "designer_title",
            loc_or(localisation, data.kind.title_key()),
        );
        let mut resource_warnings = Vec::new();
        set_text_by_name(
            instance,
            root,
            "production_resources",
            format_resources_text(
                data.build_resources.as_deref(),
                resource_db,
                localisation,
                &mut resource_warnings,
            ),
        );
        if let Some(res_el) = find_direct(root, "production_resources") {
            if data.build_resources.is_none() {
                tooltips.insert(
                    res_el.path.clone(),
                    GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![data.design_state_reason
                                .clone()
                                .unwrap_or_else(|| NOT_RECORDED_TOOLTIP.to_owned()),] },
                );
            } else if let Some(list) = data.build_resources.as_deref()
                && list.iter().any(|entry| entry.key.is_none())
            {
                let missing_tokens: Vec<String> = list
                    .iter()
                    .filter(|entry| entry.key.is_none())
                    .map(|entry| entry.token.to_string())
                    .collect();
                tooltips.insert(
                    res_el.path.clone(),
                    GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![format!(
                            "Not recorded: resource token(s) {} have no spelling in LexicalTokens.",
                            missing_tokens.join(", ")
                        )] },
                );
            }
        }
        set_text_by_name(
            instance,
            root,
            "production_value",
            format_production_cost(data.kind, data.build_cost, data.restricted.as_ref().and_then(|cap| cap.as_ref().ok()).map(|cap| cap.value), localisation),
        );
        if let Some(cost) = &data.conversion {
            let key = if data.kind == DesignerKind::Ship { "DIVISION_REFIT_COST_NAVAL" } else { "DIVISION_REFIT_COST_LAND" };
            let label = localisation.localise_with_fallbacks(key.as_bytes(), &[("VALUE", Argument::Fixed5(cost.value))]).0
                .unwrap_or_else(|_| format_fixed5(cost.value, if data.kind == DesignerKind::Ship { 0 } else { 2 }));
            set_text_by_name(instance, root, "refit_cost", label.clone());
            if let Some(field) = find_direct(root, "refit_cost") {
                tooltips.insert(field.path.clone(), GameWindowTooltip {
                    title: label, body: Some(format!("From {}", loc_or(localisation, &cost.source))), detail: None, missing: Vec::new(),
                });
            }
        } else {
            hide_by_name(instance, root, "refit_cost");
        }
        if let Some(cost_el) = find_direct(root, "production_value") {
            let tooltip = if data.build_cost.is_none() {
                GameWindowTooltip { title: loc_or(localisation, "STAT_COMMON_BUILD_COST_IC")
                        .trim_end_matches(':')
                        .trim()
                        .to_owned(), body: None, detail: None, missing: vec![data.stats.missing_reason()] }
            } else {
                production_cost_tooltip(data, localisation)
            };
            tooltips.insert(cost_el.path.clone(), tooltip);
        }

        set_text_by_name(instance, root, "equipments/name", display_name);
        hide_by_name(instance, root, "equipments/name_reset");
        set_text_by_name(instance, root, "position_version", version_suffix);

        if let Some(check) = find_direct(root, "dynamic_version_checkbox_button")
            && let Ok(bound) = instance.control(root, check)
        {
            bound.frame = Some(if data.append_version { 2 } else { 1 });
            bound.enabled = Some(!data.version_suffix.is_empty());
        }
        if let Some(check) = find_direct(root, "auto_upgraded_checkbox_button") {
            match data.auto_upgraded {
                Some(checked) => {
                    if let Ok(bound) = instance.control(root, check) {
                        bound.frame = Some(if checked { 2 } else { 1 });
                        bound.enabled = Some(true);
                    }
                }
                None => {
                    let _ = instance.hide(root, check);
                }
            }
        }

        apply_equipment_icon(
            instance,
            root,
            "icon_selection_container/btn_equipment_icon",
            equipment_icon,
            resources,
        );

        if let Some(niche) = find_direct(root, "niche_button") {
            match data.niche_frame {
                Some(frame) => {
                    if let Ok(bound) = instance.control(root, niche) {
                        bound.frame = Some(frame);
                    }
                }
                None => {
                    let _ = instance.hide(root, niche);
                }
            }
        }

        let has_mio = match &data.mio {
            RecordedMio::Resolved(mio) => {
                let body = mio_role_body;
                let detail = mio
                    .trait_count
                    .map(|count| format!("{count} applied MIO traits"));
                if let Some(team_button) = find_direct(root, "design_team_button") {
                    if let Some(sprite) = mio_sprite
                        && let Ok(bound) = instance.control(root, team_button)
                    {
                        bound.sprite = Some(sprite.as_bytes().to_vec());
                    }
                    tooltips.insert(
                        team_button.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, &mio.name), body: Some(body), detail: detail, missing: Vec::new() },
                    );
                    hide_by_name(instance, root, "design_company_icon");
                } else if let Some(company) = find_direct(root, "design_company_icon") {
                    if let Some(sprite) = mio_sprite
                        && let Ok(bound) = instance.control(root, company)
                    {
                        bound.sprite = Some(sprite.as_bytes().to_vec());
                    }
                    tooltips.insert(
                        company.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, &mio.name), body: Some(body), detail: detail, missing: Vec::new() },
                    );
                }
                true
            }
            RecordedMio::Unresolved {
                id,
                trait_count,
                reason,
            } => {
                let detail = trait_count.map(|count| format!("{count} applied MIO traits"));
                let tip = GameWindowTooltip { title: format!("{NOT_RECORDED_VALUE} (MIO #{id})"), body: None, detail: detail, missing: vec![reason.clone()] };
                if let Some(team_button) = find_direct(root, "design_team_button") {
                    if let Ok(bound) = instance.control(root, team_button) {
                        bound.sprite = Some(b"GFX_idea_unknown".to_vec());
                        bound.enabled = Some(false);
                    }
                    tooltips.insert(team_button.path.clone(), tip);
                    hide_by_name(instance, root, "design_company_icon");
                } else if let Some(company) = find_direct(root, "design_company_icon") {
                    if let Ok(bound) = instance.control(root, company) {
                        bound.sprite = Some(b"GFX_idea_unknown".to_vec());
                    }
                    tooltips.insert(company.path.clone(), tip);
                }
                true
            }
            RecordedMio::None => {
                hide_by_name(instance, root, "design_company_icon");
                false
            }
        };

        match data.kind {
            DesignerKind::Ship => {
                hide_by_name(instance, root, "nubbin");
                let group_label = data
                    .naming_group
                    .as_deref()
                    .map(|key| loc_or(localisation, key))
                    .unwrap_or_default();
                set_text_by_name(instance, root, "equipment_names/name", group_label);
                disable_by_name(instance, root, "equipment_names/expand_button");
                if let Some(naval) = &data.naval {
                    let field = "info/ship_designer_naval_dominance_value";
                    let value = naval.dominance.as_ref().map(|&value| {
                        localisation.localise_with_fallbacks(b"SHIP_DESIGNER_NAVAL_DOMINANCE_VALUE", &[("VALUE", Argument::Fixed5(value))])
                            .0.unwrap_or_else(|_| format_fixed5(value, 0))
                    });
                    if let Err(why) = value && let Some(dom) = find_direct(root, field) {
                        tooltips.insert(dom.path.clone(), GameWindowTooltip {
                            title: loc_or(localisation, "SHIP_DESIGNER_NAVAL_DOMINANCE_NAME"), body: None, detail: None, missing: vec![why.clone()],
                        });
                    }
                    set_text_by_name(instance, root, field, value.unwrap_or_else(|_| NOT_RECORDED_VALUE.to_owned()));
                }
                if let Some(preview_btn) = find_direct(root, "toggle_model_selector_button") {
                    tooltips.insert(
                        preview_btn.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, "SELECT_3D_MODEL"), body: None, detail: None, missing: Vec::new() },
                    );
                }
            }
            DesignerKind::Tank => {
                set_text_by_name(
                    instance,
                    root,
                    "blueprint_type_name",
                    format!(
                        "{COLOR}W{}{COLOR}!",
                        loc_for_tag(localisation, &data.tag, &data.equipment_key)
                    ),
                );
                match dropdown.roles.iter().find(|role| role.mask == data.category_mask) {
                    Some(role) => {
                        let role_text = loc_or(localisation, &role.key);
                        set_text_by_name(instance, root, "dropdown_tank_roles/role_text", role_text);
                        role.set_icon(instance, root, "dropdown_tank_roles/tank_role_icon", resources);
                    }
                    None => {
                        set_text_by_name(
                            instance,
                            root,
                            "dropdown_tank_roles/role_text",
                            NOT_RECORDED_VALUE.to_owned(),
                        );
                        hide_by_name(instance, root, "dropdown_tank_roles/tank_role_icon");
                        if let Some(role_el) = find_direct(root, "dropdown_tank_roles/role_text") {
                            tooltips.insert(
                                role_el.path.clone(),
                                GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![format!(
                                        "Tank role could not be determined from witnessed classification for '{}'.",
                                        data.equipment_key
                                    )] },
                            );
                        }
                    }
                }
                disable_by_name(instance, root, "dropdown_tank_roles/expand_button");
                dropdown.configure(root, instance);

                if let Some(preview_box) = find_direct(root, "border_container") {
                    tooltips.insert(
                        preview_box.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, "SELECT_3D_MODEL"), body: None, detail: None, missing: Vec::new() },
                    );
                }
                if let Some(select_btn) = find_direct(root, "select3d_button") {
                    tooltips.insert(
                        select_btn.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, "SELECT_3D_MODEL"), body: None, detail: None, missing: Vec::new() },
                    );
                }
            }
            DesignerKind::Plane => {
                set_text_by_name(
                    instance,
                    root,
                    "blueprint_type_name",
                    format!(
                        "{COLOR}W{}{COLOR}!",
                        loc_for_tag(localisation, &data.tag, &data.equipment_key)
                    ),
                );
                match resolve_plane_role(data.category_mask, localisation) {
                    Some(role_text) => {
                        set_text_by_name(instance, root, "plane_role/role_text", role_text);
                    }
                    None => {
                        set_text_by_name(
                            instance,
                            root,
                            "plane_role/role_text",
                            NOT_RECORDED_VALUE.to_owned(),
                        );
                        if let Some(role_el) = find_direct(root, "plane_role/role_text") {
                            tooltips.insert(
                                role_el.path.clone(),
                                GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![format!(
                                        "Plane role could not be determined from witnessed classification for '{}'.",
                                        data.equipment_key
                                    )] },
                            );
                        }
                    }
                }
                if let Some(role_icon) = find_direct(root, "plane_role/role_icon") {
                    if data.air_map_icon_frame > 0 {
                        if let Ok(bound) = instance.control(root, role_icon) {
                            bound.frame = Some(data.air_map_icon_frame * 2 - 1);
                        }
                    } else {
                        let _ = instance.hide(root, role_icon);
                    }
                }
                if let Some(preview_btn) = find_direct(root, "toggle_model_selector_button") {
                    tooltips.insert(
                        preview_btn.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, "SELECT_3D_MODEL"), body: None, detail: None, missing: Vec::new() },
                    );
                }
            }
            DesignerKind::Upgrade(_) => {}
        }

        let upgrade_slots = discover_upgrade_slots(root, data.kind);
        for slot_idx in upgrade_slots {
            let container_name = format!("equipment_modules/equipment_upgrade_{slot_idx}");
            match &data.upgrades {
                RecordedUpgrades::Available {
                    entries,
                    unresolved_reason,
                } => {
                    if let Some((upgrade_key, maybe_level)) = entries.get(slot_idx) {
                        let label = loc_or(localisation, upgrade_key);
                        stepper_links(root, &container_name, data.editing.steps.get(&upgrade_key.to_ascii_lowercase()), Some(&mut *instance), tooltips, None);
                        set_text_by_name(
                            instance,
                            root,
                            &format!("{container_name}/name"),
                            label.clone(),
                        );
                        match maybe_level {
                            Some(level) => {
                                set_text_by_name(
                                    instance,
                                    root,
                                    &format!("{container_name}/level"),
                                    level.to_string(),
                                );
                            }
                            None => {
                                set_text_by_name(
                                    instance,
                                    root,
                                    &format!("{container_name}/level"),
                                    NOT_RECORDED_VALUE.to_owned(),
                                );
                                if let Some(level_el) =
                                    find_direct(root, &format!("{container_name}/level"))
                                {
                                    tooltips.insert(
                                        level_el.path.clone(),
                                        GameWindowTooltip { title: label, body: None, detail: None, missing: vec![unresolved_reason
                                                    .clone()
                                                    .unwrap_or_else(|| NOT_RECORDED_TOOLTIP.to_owned()),] },
                                    );
                                }
                            }
                        }
                    } else {
                        hide_by_name(instance, root, &container_name);
                    }
                }
                RecordedUpgrades::Unavailable { keys, reason } => {
                    if let Some(upgrade_key) = keys.get(slot_idx) {
                        let label = loc_or(localisation, upgrade_key);
                        set_text_by_name(
                            instance,
                            root,
                            &format!("{container_name}/name"),
                            label.clone(),
                        );
                        set_text_by_name(
                            instance,
                            root,
                            &format!("{container_name}/level"),
                            NOT_RECORDED_VALUE.to_owned(),
                        );
                        if let Some(level_el) =
                            find_direct(root, &format!("{container_name}/level"))
                        {
                            tooltips.insert(
                                level_el.path.clone(),
                                GameWindowTooltip { title: label, body: None, detail: None, missing: vec![format!(
                                        "Not recorded: upgrade levels are unavailable at this hour ({reason})."
                                    )] },
                            );
                        }
                    } else {
                        hide_by_name(instance, root, &container_name);
                    }
                }
            }
        }

        if !has_mio && data.teams.is_none() {
            hide_by_name(instance, root, "design_team_button");
        }
    } else {
        hide_by_name(instance, root, "equipment_select_model");
        hide_by_name(instance, root, "select_model_button");

        let full_name = if data.append_version && !version_suffix.is_empty() {
            format!("{display_name} {version_suffix}")
        } else {
            display_name
        };
        set_text_by_name(instance, root, "variant_name", full_name);

        match &data.mio {
            RecordedMio::Resolved(mio) => {
                if let Some(roster) = find_direct(root, "change_design_team/open_roster") {
                    if let Some(sprite) = mio_sprite
                        && let Ok(bound) = instance.control(root, roster)
                    {
                        bound.sprite = Some(sprite.as_bytes().to_vec());
                    }
                    let body = if mio_sprite.is_some() {
                        mio_role_body
                    } else {
                        format!("{mio_role_body} (emblem art missing in loaded interface registry)")
                    };
                    let detail = mio
                        .trait_count
                        .map(|count| format!("{count} applied MIO traits"));
                    tooltips.insert(
                        roster.path.clone(),
                        GameWindowTooltip { title: loc_or(localisation, &mio.name), body: Some(body), detail: detail, missing: Vec::new() },
                    );
                }
            }
            RecordedMio::Unresolved {
                id,
                trait_count,
                reason,
            } => {
                if let Some(roster) = find_direct(root, "change_design_team/open_roster") {
                    if let Ok(bound) = instance.control(root, roster) {
                        bound.sprite = Some(b"GFX_idea_unknown".to_vec());
                    }
                    let detail = trait_count.map(|count| format!("{count} applied MIO traits"));
                    tooltips.insert(
                        roster.path.clone(),
                        GameWindowTooltip { title: format!("{NOT_RECORDED_VALUE} (MIO #{id})"), body: None, detail: detail, missing: vec![reason.clone()] },
                    );
                }
            }
            RecordedMio::None if data.teams.is_none() => hide_by_name(instance, root, "change_design_team"),
            RecordedMio::None => {}
        }
    }
}

struct SubWindowContext<'a> {
    dropdown: &'a roles::Dropdown<'a>,
    picking: &'a picker::Picking<'a>,
    data: &'a EquipmentDesignData,
    equipment_db: &'a Database,
    resource_db: &'a ResourceDatabase,
    blueprint_name: Option<&'a str>,
    equipment_icon: &'a ResolvedEquipmentIcon,
}

struct StatGridSpec<'a> {
    data: &'a EquipmentDesignData,
    stat_window_name: &'a str,
    value_child: &'a str,
    lines: &'a [StatLine],
}

fn compose_sub_windows(
    plan: &mut ComposedPlan,
    main_layout: &Layout,
    root: &Element,
    guis: &native::Guis,
    resources: &dyn Resources,
    localisation: &Localisation,
    ctx: SubWindowContext<'_>,
) -> Result<(), GameWindowError> {
    let SubWindowContext {
        dropdown,
        picking,
        data,
        equipment_db,
        resource_db,
        blueprint_name,
        equipment_icon,
    } = ctx;
    if data.kind.is_modular() {
        let _ = format_resources_text(
            data.build_resources.as_deref(),
            resource_db,
            localisation,
            &mut plan.warnings,
        );
        if let Some(bp_name) = blueprint_name
            && let Some(bp_root) = guis.template(bp_name.as_bytes())
            && let Some(preview_el) = find_direct(root, "equipment_modules/equipment_preview")
        {
            if let Some(holder) = container_holder(main_layout, &preview_el.path) {
                let bp_layout = layout_window(bp_root, resources, holder.content, |instance| {
                    configure_blueprint(bp_root, instance, &data.fitted_modules);
                })?;
                plan.sub_windows.push(ComposedSubWindow {
                    labels: Default::default(),
                    views: Default::default(),
                    before_part: holder.before,
                    parts: holder.place([0, 0], &bp_layout),
                    regions: Vec::new(),
                    diagnostics: bp_layout.diagnostics,
                    root_window: bp_name.to_owned(),
                    path_prefix: "blueprint/".to_owned(),
                    close_paths: Vec::new(),
                    tooltip_overrides: BTreeMap::new(),
                });
            }
        }

        let slot_root = guis
            .template(b"equipment_designer_module_slot_entry")
            .ok_or_else(|| {
                GameWindowError::refused(
                    "Required template 'equipment_designer_module_slot_entry' is missing from the loaded interface files.",
                )
            })?;
        compose_module_slots(
            main_layout,
            root,
            slot_root,
            resources,
            localisation,
            (data, equipment_db, picking),
            plan,
        )?;
        if let RecordedUpgrades::Available { entries, .. } = &data.upgrades {
            for (slot_idx, (key, _)) in entries.iter().enumerate() {
                let container = format!("equipment_modules/equipment_upgrade_{slot_idx}");
                stepper_links(root, &container, data.editing.steps.get(&key.to_ascii_lowercase()), None, &mut BTreeMap::new(), Some(&mut plan.view_links));
            }
        }
        picking.compose(plan, main_layout, root, guis, resources, localisation)?;
        dropdown.compose(plan, main_layout, root, guis, resources, localisation)?;

        let stat_root = guis.template(b"stat_entry").ok_or_else(|| {
            GameWindowError::refused(
                "Required template 'stat_entry' is missing from the loaded interface files.",
            )
        })?;
        let mut columns = build_stat_columns(
            data.kind,
            &data.stats,
            data.figures.clone(),
            data.manpower,
            data.design_state_reason.as_deref(),
        );
        if let Some(naval) = &data.naval && let Some(line) = columns.misc.iter_mut().find(|line| line.label_key == "STAT_NAVY_HIT_PROFILE") {
            line.raw = naval.profile.as_ref().ok().copied();
            line.value = line.raw.map(|value| format_fixed5(value, 1));
            line.detail = naval.profile.as_ref().err().cloned();
        }
        if let Some(compared) = &data.compared {
            let before = build_stat_columns(data.kind, &compared.stats, compared.figures.clone(), compared.manpower, data.design_state_reason.as_deref());
            mark_changes(&mut columns.base, &before.base);
            mark_changes(&mut columns.combat, &before.combat);
            mark_changes(&mut columns.misc, &before.misc);
        }
        for (rel_grid, lines) in [
            ("info/base_stats/stats_grid", &columns.base),
            ("info/combat_stats/stats_grid", &columns.combat),
            ("info/misc_stats/stats_grid", &columns.misc),
        ] {
            let grid_el = find_direct(root, rel_grid).ok_or_else(|| {
                GameWindowError::refused(format!(
                    "Designer window '{}' is missing required stat grid '{rel_grid}'.",
                    data.kind.window_name()
                ))
            })?;
            compose_stat_grid(
                main_layout,
                grid_el,
                stat_root,
                StatGridSpec {
                    data,
                    stat_window_name: "stat_entry",
                    value_child: "value",
                    lines,
                },
                resources,
                localisation,
                plan,
            )?;
        }

        compose_unknown_auto_upgrade(
            main_layout,
            root,
            stat_root,
            resources,
            localisation,
            data,
            plan,
        )?;
    } else if let DesignerKind::Upgrade(domain) = data.kind {
        let sub_name = domain.sub_window();
        let sub_root = guis.template(sub_name.as_bytes()).ok_or_else(|| {
            GameWindowError::refused(format!(
                "Required upgrade designer sub-window '{sub_name}' is missing from the loaded interface files."
            ))
        })?;
        let host_el = find_direct(root, "active_equipment_view").ok_or_else(|| {
            GameWindowError::refused(format!(
                "Designer window '{}' is missing required container 'active_equipment_view'.",
                data.kind.window_name()
            ))
        })?;
        let holder = container_holder(main_layout, &host_el.path).ok_or_else(|| {
            GameWindowError::refused(format!(
                "Designer window '{}' could not place 'active_equipment_view'.",
                data.kind.window_name()
            ))
        })?;
        let mut sub_tooltips = BTreeMap::new();
        let sub_layout = layout_window(sub_root, resources, holder.content, |instance| {
            configure_upgrade_view(
                sub_root,
                resources,
                localisation,
                instance,
                data,
                equipment_icon,
                &mut sub_tooltips,
            );
        })?;
        let mut views = BTreeMap::new();
        for child in sub_root.children.iter().filter(|child| child.kind == Kind::Container) {
            let name = element_name(child);
            stepper_links(sub_root, name, data.editing.steps.get(&name.to_ascii_lowercase()), None, &mut BTreeMap::new(), Some(&mut views));
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views,
            before_part: holder.before,
            parts: holder.place([0, 0], &sub_layout),
            regions: holder.place_regions([0, 0], &sub_layout.regions),
            diagnostics: sub_layout.diagnostics,
            root_window: sub_name.to_owned(),
            path_prefix: "upgrade_view/".to_owned(),
            close_paths: Vec::new(),
            tooltip_overrides: sub_tooltips,
        });
        let stat_root = guis
            .template(b"equipment_designer_stat_entry")
            .ok_or_else(|| {
                GameWindowError::refused(
                    "Required template 'equipment_designer_stat_entry' is missing from the loaded interface files.",
                )
            })?;
        let grid_el = find_direct(root, "equipment_info/equipment_info_grid").ok_or_else(|| {
            GameWindowError::refused(format!(
                "Designer window '{}' is missing required stat grid 'equipment_info/equipment_info_grid'.",
                data.kind.window_name()
            ))
        })?;
        let lines = upgrade_stat_lines(data, localisation, &mut plan.warnings);
        compose_stat_grid(
            main_layout,
            grid_el,
            stat_root,
            StatGridSpec {
                data,
                stat_window_name: "equipment_designer_stat_entry",
                value_child: "count",
                lines: &lines,
            },
            resources,
            localisation,
            plan,
        )?;
    }

    Ok(())
}

fn compose_unknown_auto_upgrade(
    main_layout: &Layout,
    root: &Element,
    stat_root: &Element,
    resources: &dyn Resources,
    localisation: &Localisation,
    data: &EquipmentDesignData,
    plan: &mut ComposedPlan,
) -> Result<(), GameWindowError> {
    if data.auto_upgraded.is_some() {
        return Ok(());
    }
    let Some(check) = find_direct(root, "auto_upgraded_checkbox_button") else {
        return Ok(());
    };
    let (Some(root_holder), Fields::Button(btn)) =
        (container_holder(main_layout, &root.path), &check.fields)
    else {
        return Ok(());
    };
    let pos = btn.position;
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let na_layout = layout_window(stat_root, resources, viewport, |instance| {
        set_text_by_name(instance, stat_root, "label", NOT_RECORDED_VALUE.to_owned());
        set_text_by_name(instance, stat_root, "value", String::new());
    })?;
    let tip = GameWindowTooltip { title: loc_or(
            localisation,
            "EQUIPMENT_DESIGNER_AUTO_UPGRADED_CHECKBOX_BUTTON_DESC",
        )
        .lines()
        .next()
        .unwrap_or("EQUIPMENT_DESIGNER_AUTO_UPGRADED_CHECKBOX_BUTTON_DESC")
        .to_owned(), body: None, detail: None, missing: vec![
            data.design_state_reason
            .clone()
            .unwrap_or_else(|| NOT_RECORDED_TOOLTIP.to_owned()),
        ] };
    plan.sub_windows.push(ComposedSubWindow {
        labels: Default::default(),
        views: Default::default(),
        before_part: root_holder.before,
        parts: root_holder.place(pos, &na_layout),
        regions: Vec::new(),
        diagnostics: na_layout.diagnostics,
        root_window: "stat_entry".to_owned(),
        path_prefix: "auto_upgraded_missing/".to_owned(),
        close_paths: Vec::new(),
        tooltip_overrides: BTreeMap::new(),
    });
    plan.extra_regions.push(GameWindowRegion {
        label: None,
        path: check.path.clone(),
        rect: [
            root_holder.origin[0] + pos[0] as f32,
            root_holder.origin[1] + pos[1] as f32,
            na_layout.size[0] as f32,
            na_layout.size[1] as f32,
        ],
        clip: root_holder.clip.map(|[l, t, r, b]| {
            [l as f32, t as f32, (r - l).max(0) as f32, (b - t).max(0) as f32]
        }),
        disabled: true,
        close: false,
        passthrough: false,
        view: None,
        preview: None,
        modified_views: Vec::new(),
        tooltip: Some(tip),
        alpha_mask: None,
        scroll: None,
    });
    Ok(())
}

fn configure_blueprint(
    bp_root: &Element,
    instance: &mut Instance,
    fitted_modules: &RecordedModules,
) {
    let Some(slots_container) = find_direct(bp_root, "module_slots") else {
        return;
    };
    let fitted_map = match fitted_modules {
        RecordedModules::Available { slots, .. } => Some(slots),
        RecordedModules::Unavailable(_) => None,
    };
    for slot_container in &slots_container.children {
        if slot_container.kind != Kind::Container {
            continue;
        }
        let slot_name = element_name(slot_container);
        let fitted = fitted_map.and_then(|map| match map.get(slot_name) {
            Some(FittedSlot::Resolved(m)) => Some(m),
            _ => None,
        });
        let mut matched_specific = false;
        if let Some(fitted) = fitted {
            for child in &slot_container.children {
                if child.kind != Kind::Container {
                    continue;
                }
                let child_name = element_name(child);
                if child_name.ends_with("@highlight") {
                    continue;
                }
                if (!fitted.gui_category.is_empty()
                    && child_name.eq_ignore_ascii_case(&fitted.gui_category))
                    || (!fitted.category.is_empty()
                        && child_name.eq_ignore_ascii_case(&fitted.category))
                    || child_name.eq_ignore_ascii_case(&fitted.module)
                {
                    matched_specific = true;
                    break;
                }
            }
        }
        for child in &slot_container.children {
            if child.kind != Kind::Container {
                continue;
            }
            let child_name = element_name(child);
            let keep = if child_name.ends_with("@highlight") {
                false
            } else if let Some(fitted) = fitted {
                if matched_specific {
                    (!fitted.gui_category.is_empty()
                        && child_name.eq_ignore_ascii_case(&fitted.gui_category))
                        || (!fitted.category.is_empty()
                            && child_name.eq_ignore_ascii_case(&fitted.category))
                        || child_name.eq_ignore_ascii_case(&fitted.module)
                } else {
                    child_name.eq_ignore_ascii_case(slot_name)
                }
            } else {
                false
            };
            if !keep {
                let _ = instance.hide(bp_root, child);
            }
        }
    }
}

fn compose_module_slots(
    main_layout: &Layout,
    root: &Element,
    slot_root: &Element,
    resources: &dyn Resources,
    localisation: &Localisation,
    (data, equipment_db, picking): (&EquipmentDesignData, &Database, &picker::Picking<'_>),
    plan: &mut ComposedPlan,
) -> Result<(), GameWindowError> {
    let modules_container = find_direct(root, "equipment_modules").ok_or_else(|| {
        GameWindowError::refused(format!(
            "Designer window '{}' is missing required container 'equipment_modules'.",
            data.kind.window_name()
        ))
    })?;
    let mut fixed_markers: Vec<(usize, &Element, [i32; 2])> = Vec::new();
    let mut custom_markers: Vec<(usize, &Element, [i32; 2])> = Vec::new();
    for child in &modules_container.children {
        let Fields::PositionType(pos) = &child.fields else {
            continue;
        };
        let name = element_name(child);
        if let Some(suffix) = name.strip_prefix("pos_fixed_module_slot_window_")
            && let Ok(index) = suffix.parse::<usize>()
        {
            fixed_markers.push((index, child, pos.position));
        } else if let Some(suffix) = name.strip_prefix("pos_custom_module_slot_window_")
            && let Ok(index) = suffix.parse::<usize>()
        {
            custom_markers.push((index, child, pos.position));
        }
    }
    fixed_markers.sort_by_key(|(index, _, _)| *index);
    custom_markers.sort_by_key(|(index, _, _)| *index);

    let assignments: Vec<(&Element, [i32; 2], SlotIcon)> = match data.kind {
        DesignerKind::Tank => {
            if data.module_slots.len() > custom_markers.len() {
                return Err(GameWindowError::refused(format!(
                    "Equipment '{}' defines {} module slots, exceeding the {} slot markers in '{}'.",
                    data.equipment_key,
                    data.module_slots.len(),
                    custom_markers.len(),
                    data.kind.window_name()
                )));
            }
            let mut out = Vec::new();
            for (idx, (_, marker, pos)) in custom_markers.iter().enumerate() {
                let icon = match data.module_slots.get(idx) {
                    Some((slot_key, slot_gfx)) => {
                        slot_icon_for(slot_key, slot_gfx, data, equipment_db, resources)
                    }
                    None => SlotIcon::Locked {
                        sprite: locked_slot_sprite().to_owned(),
                    },
                };
                out.push((*marker, *pos, icon));
            }
            out
        }
        DesignerKind::Ship | DesignerKind::Plane => {
            let fixed_slots: Vec<&(String, String)> = data
                .module_slots
                .iter()
                .filter(|(name, _)| name.starts_with("fixed_"))
                .collect();
            let custom_slots: Vec<&(String, String)> = data
                .module_slots
                .iter()
                .filter(|(name, _)| !name.starts_with("fixed_"))
                .collect();
            if fixed_slots.len() > fixed_markers.len() || custom_slots.len() > custom_markers.len()
            {
                return Err(GameWindowError::refused(format!(
                    "Equipment '{}' defines {} fixed / {} custom module slots, exceeding the {} fixed / {} custom markers in '{}'.",
                    data.equipment_key,
                    fixed_slots.len(),
                    custom_slots.len(),
                    fixed_markers.len(),
                    custom_markers.len(),
                    data.kind.window_name()
                )));
            }
            let mut out = Vec::new();
            for (idx, (_, marker, pos)) in fixed_markers.iter().enumerate() {
                let icon = match fixed_slots.get(idx) {
                    Some((slot_key, slot_gfx)) => {
                        slot_icon_for(slot_key, slot_gfx, data, equipment_db, resources)
                    }
                    None => SlotIcon::Locked {
                        sprite: locked_slot_sprite().to_owned(),
                    },
                };
                out.push((*marker, *pos, icon));
            }
            for (idx, (_, marker, pos)) in custom_markers.iter().enumerate() {
                let icon = match custom_slots.get(idx) {
                    Some((slot_key, slot_gfx)) => {
                        slot_icon_for(slot_key, slot_gfx, data, equipment_db, resources)
                    }
                    None => SlotIcon::Locked {
                        sprite: locked_slot_sprite().to_owned(),
                    },
                };
                out.push((*marker, *pos, icon));
            }
            out
        }
        DesignerKind::Upgrade(_) => Vec::new(),
    };

    let locked_slot_title = loc_or(localisation, "EQUIPMENT_DESIGNER_MODULE_SLOT_NOT_AVAILABLE");

    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    for (ordinal, (marker, position, icon)) in assignments.into_iter().enumerate() {
        let Some(holder) = main_layout
            .holders
            .iter()
            .find(|holder| holder.path == marker.path)
        else {
            continue;
        };
        let (sprite, tooltip) = match &icon {
            SlotIcon::Fitted {
                slot,
                module,
                sprite,
            } => (sprite.as_str(), picking.slot_tooltip(localisation, slot, Some(module))),
            SlotIcon::Empty { slot, sprite } => (sprite.as_str(), picking.slot_tooltip(localisation, slot, None)),
            SlotIcon::Unknown {
                slot,
                sprite,
                reason,
            } => (
                sprite.as_str(),
                GameWindowTooltip { title: loc_or(localisation, slot), body: None, detail: None, missing: vec![reason.clone()] },
            ),
            SlotIcon::Locked { sprite } => (
                sprite.as_str(),
                GameWindowTooltip { title: locked_slot_title.clone(), body: None, detail: None, missing: Vec::new() },
            ),
        };
        let slot_layout = layout_window(slot_root, resources, viewport, |instance| {
            hide_by_name(instance, slot_root, "icn_requirements");
            hide_by_name(instance, slot_root, "icn_warning");
            if let Some(button) = find_direct(slot_root, "btn_module_slot")
                && let Ok(bound) = instance.control(slot_root, button)
            {
                bound.sprite = Some(sprite.as_bytes().to_vec());
            }
        })?;
        let mut overrides = BTreeMap::new();
        let mut views = BTreeMap::new();
        if let Some(button) = find_direct(slot_root, "btn_module_slot") {
            overrides.insert(button.path.clone(), tooltip);
            if let SlotIcon::Fitted { slot, .. } | SlotIcon::Empty { slot, .. } = &icon {
                views.insert(button.path.clone(), data.editing.edit.opening(slot).view());
            }
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views,
            before_part: holder.before,
            parts: holder.place(position, &slot_layout),
            regions: holder.place_regions(position, &slot_layout.regions),
            diagnostics: slot_layout.diagnostics,
            root_window: "equipment_designer_module_slot_entry".to_owned(),
            path_prefix: format!("slot:{ordinal}/"),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

fn slot_icon_for(
    slot_key: &str,
    slot_gfx: &str,
    data: &EquipmentDesignData,
    equipment_db: &Database,
    resources: &dyn Resources,
) -> SlotIcon {
    let has_sprite = |name: &str| resources.sprite_info(name.as_bytes()).is_some();
    match &data.fitted_modules {
        RecordedModules::Unavailable(reason) => SlotIcon::Unknown {
            slot: slot_key.to_owned(),
            sprite: "GFX_EMI_unknown".to_owned(),
            reason: format!(
                "Not recorded: fitted module is unavailable at this hour ({reason})."
            ),
        },
        RecordedModules::Available {
            slots,
            unattributed_unresolved,
        } => match slots.get(slot_key) {
            Some(FittedSlot::Resolved(fitted)) => {
                let module_gfx = equipment_db
                    .module_design(&fitted.module)
                    .and_then(|design| std::str::from_utf8(&design.gfx).ok())
                    .unwrap_or("");
                let sprite = resolve_fitted_module_sprite(&fitted.module, module_gfx, has_sprite);
                SlotIcon::Fitted {
                    slot: slot_key.to_owned(),
                    module: fitted.module.clone(),
                    sprite,
                }
            }
            Some(FittedSlot::Unresolved { reason, .. }) => SlotIcon::Unknown {
                slot: slot_key.to_owned(),
                sprite: "GFX_EMI_unknown".to_owned(),
                reason: reason.clone(),
            },
            None => {
                if let Some(reason) = unattributed_unresolved {
                    SlotIcon::Unknown {
                        slot: slot_key.to_owned(),
                        sprite: "GFX_EMI_unknown".to_owned(),
                        reason: reason.clone(),
                    }
                } else {
                    let sprite = resolve_empty_slot_sprite(slot_key, slot_gfx, has_sprite);
                    SlotIcon::Empty {
                        slot: slot_key.to_owned(),
                        sprite,
                    }
                }
            }
        },
    }
}

fn configure_upgrade_view(
    sub_root: &Element,
    resources: &dyn Resources,
    localisation: &Localisation,
    instance: &mut Instance,
    data: &EquipmentDesignData,
    equipment_icon: &ResolvedEquipmentIcon,
    tooltips: &mut BTreeMap<String, GameWindowTooltip>,
) {
    apply_equipment_icon(instance, sub_root, "archetype", equipment_icon, resources);
    hide_every(instance, sub_root, &EDITING_CONTROLS);
    match &data.upgrades {
        RecordedUpgrades::Available {
            entries,
            unresolved_reason,
        } => {
            let upgrade_map: HashMap<String, (&str, Option<u8>)> = entries
                .iter()
                .map(|(key, level)| (key.to_ascii_lowercase(), (key.as_str(), *level)))
                .collect();
            for child in &sub_root.children {
                if child.kind != Kind::Container {
                    continue;
                }
                let child_name = element_name(child);
                let name_lower = child_name.to_ascii_lowercase();
                if let Some((upgrade_key, maybe_level)) = upgrade_map.get(&name_lower) {
                    let label = loc_or(localisation, upgrade_key);
                    stepper_links(sub_root, child_name, data.editing.steps.get(&name_lower), Some(&mut *instance), tooltips, None);
                    set_text_by_name(
                        instance,
                        sub_root,
                        &format!("{child_name}/label"),
                        label.clone(),
                    );
                    match maybe_level {
                        Some(level) => {
                            set_text_by_name(
                                instance,
                                sub_root,
                                &format!("{child_name}/level"),
                                level.to_string(),
                            );
                        }
                        None => {
                            set_text_by_name(
                                instance,
                                sub_root,
                                &format!("{child_name}/level"),
                                NOT_RECORDED_VALUE.to_owned(),
                            );
                            if let Some(level_el) =
                                find_direct(sub_root, &format!("{child_name}/level"))
                            {
                                tooltips.insert(
                                    level_el.path.clone(),
                                    GameWindowTooltip { title: label, body: None, detail: None, missing: vec![unresolved_reason
                                                .clone()
                                                .unwrap_or_else(|| NOT_RECORDED_TOOLTIP.to_owned()),] },
                                );
                            }
                        }
                    }
                } else {
                    let _ = instance.hide(sub_root, child);
                }
            }
        }
        RecordedUpgrades::Unavailable { keys, reason } => {
            let upgrade_map: HashMap<String, &str> = keys
                .iter()
                .map(|key| (key.to_ascii_lowercase(), key.as_str()))
                .collect();
            for child in &sub_root.children {
                if child.kind != Kind::Container {
                    continue;
                }
                let child_name = element_name(child);
                let name_lower = child_name.to_ascii_lowercase();
                if let Some(upgrade_key) = upgrade_map.get(&name_lower) {
                    let label = loc_or(localisation, upgrade_key);
                    set_text_by_name(
                        instance,
                        sub_root,
                        &format!("{child_name}/label"),
                        label.clone(),
                    );
                    set_text_by_name(
                        instance,
                        sub_root,
                        &format!("{child_name}/level"),
                        NOT_RECORDED_VALUE.to_owned(),
                    );
                    if let Some(level_el) = find_direct(sub_root, &format!("{child_name}/level")) {
                        tooltips.insert(
                            level_el.path.clone(),
                            GameWindowTooltip { title: label, body: None, detail: None, missing: vec![format!(
                                    "Not recorded: upgrade levels are unavailable at this hour ({reason})."
                                )] },
                        );
                    }
                } else {
                    let _ = instance.hide(sub_root, child);
                }
            }
        }
    }
}

fn resolve_grid_metrics(
    grid: &native::Grid,
    holder: &native_gui::Holder,
    stat_root: &Element,
) -> (usize, i32, i32, bool) {
    let default_w = stat_root
        .container()
        .map(|c| c.size.size[0].value)
        .filter(|&w| w > 0)
        .unwrap_or(100);
    let default_h = stat_root
        .container()
        .map(|c| c.size.size[1].value)
        .filter(|&h| h > 0)
        .unwrap_or(20);
    let resolve_axis = |coord: native::Coordinate, parent: i32, fallback: i32| -> i32 {
        let px = if coord.percent && parent > 0 {
            (parent as f64 * coord.value as f64 / 100.0).round() as i32
        } else {
            coord.value
        };
        if px > 0 { px } else { fallback }
    };
    let slot_width = resolve_axis(grid.slot_size.size[0], holder.content[0], default_w);
    let slot_height = resolve_axis(grid.slot_size.size[1], holder.content[1], default_h);
    let max_h = grid.max_slots[0];
    let columns = if max_h > 0 {
        max_h as usize
    } else if holder.content[0] > 0 && slot_width > 0 {
        (holder.content[0] / slot_width).max(1) as usize
    } else {
        1
    };
    (columns, slot_width, slot_height, grid.add_horizontal)
}

fn ensure_trailing_newlines(text: &mut String, count: usize) {
    if text.is_empty() {
        return;
    }
    let held = text.bytes().rev().take(count).take_while(|&byte| byte == b'\n').count();
    text.extend(std::iter::repeat_n('\n', count - held));
}

fn game_text(localisation: &Localisation, key: &str) -> Result<String, String> {
    match localisation.localise_with_fallbacks(key.as_bytes(), &[]).0 {
        Ok(text) => Ok(text),
        Err(refusal) if matches!(refusal.cause, content_reader_localisation::localisation::Cause::Withheld(_)) => Err(refusal.to_string()),
        Err(_) => Ok(key.to_owned()),
    }
}

fn source_name(name: &SourceName, data: &EquipmentDesignData, localisation: &Localisation) -> Result<String, String> {
    match name {
        SourceName::Content(key) => Ok(edit::full_name(localisation, &data.tag, key)),
        SourceName::Named { name, prefix } => {
            let text = |bytes: &[u8]| game_text(localisation, &String::from_utf8_lossy(c_string(bytes)));
            let prefix = if c_string(prefix).is_empty() { String::new() } else { text(prefix)? };
            Ok(format!("{prefix}{}", text(name)?))
        }
        SourceName::Idea(Ok(IdeaText::Key(key))) => {
            let text = game_text(localisation, key)?;
            if text.contains('[') {
                Err(format!("the idea {key}, whose name the game writes through scripted text"))
            } else {
                Ok(text)
            }
        }
        SourceName::Idea(Ok(IdeaText::Generated(name))) => Ok(name.clone()),
        SourceName::Idea(Err(why)) => Err(why.clone()),
        SourceName::Trait(name) => Ok(String::from_utf8_lossy(c_string(name)).into_owned()),
        SourceName::Team => match &data.mio {
            RecordedMio::Resolved(mio) => Ok(loc_or(localisation, &mio.name)),
            RecordedMio::None => game_text(localisation, "INDUSTRIAL_ORG_DESIGN_TEAM"),
            RecordedMio::Unresolved { reason, .. } => Err(format!("the design team, whose name is missing ({reason})")),
        },
        SourceName::Reliability => stat_metadata()
            .get(content_reader_script::equipment_stats::RELIABILITY_STAT)
            .ok_or_else(|| "reliability, which the build's stat table does not name".to_owned())
            .and_then(|&(_, label, _)| game_text(localisation, label)),
        SourceName::Unnamed(why) => Err(why.clone()),
    }
}

fn warn_once(warnings: &mut Vec<String>, warning: String) {
    if !warnings.contains(&warning) {
        warnings.push(warning);
    }
}

fn production_cost_tooltip(data: &EquipmentDesignData, localisation: &Localisation) -> GameWindowTooltip {
    let mut missing = Vec::new();
    let title = loc_or(localisation, "EQUIPMENT_DESIGNER_PRODUCTION_COST_DESC");
    let mut text = title.clone();
    ensure_trailing_newlines(&mut text, 2);
    text.push_str(&stat_breakdown(data, content_reader_script::equipment_stats::BUILD_COST_IC_STAT, false, localisation, &mut missing));
    match &data.restricted {
        None => {}
        Some(Err(why)) => missing.push(format!("The production cost's hover leaves out the game's line for a design over its production cost cap: {why}")),
        Some(Ok(cap)) => {
            let max = designer_rules::rounded_whole(cap.value);
            if max > 0 {
                ensure_trailing_newlines(&mut text, 2);
                text.push_str(&localisation.localise_with_fallbacks(b"COST_RESTRICTED_DESIGN", &[("MAX", Argument::Int32(max as i32))]).0.unwrap_or_else(|_| "COST_RESTRICTED_DESIGN".to_owned()));
                ensure_trailing_newlines(&mut text, 2);
                missing.push(format!("The production cost's hover leaves out the game's breakdown of {} by its sources: the recording holds the country's value but not its sources.", cap.modifier));
            }
        }
    }
    let body = text.get(title.len() + 1..).unwrap_or_default();
    GameWindowTooltip {
        title,
        body: (!body.trim_end_matches('\n').is_empty()).then(|| body.to_owned()),
        detail: None,
        missing,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ProductionCostCap {
    modifier: String,
    value: i64,
}

fn country_experience(frame: &DecodedFrame, country: u32, branch: edit::Experience) -> Result<i64, String> {
    let rows = frame.complete::<tables::CountryExperience>().map_err(|why| format!("The country's experience is missing at this hour: {why}"))?;
    let row = rows.iter().find(|row| row.country == country).ok_or_else(|| "The recording holds no experience for the design's country".to_owned())?;
    let raw = match branch {
        edit::Experience::Army => row.army_raw,
        edit::Experience::Navy => row.navy_raw,
        edit::Experience::Air => row.air_raw,
    };
    crate::division_designer::cost::points(raw).ok_or_else(|| "The country's recorded experience is out of range".to_owned())
}

const SAVE_BUTTON: &str = "save_button";
const SAVE_LABEL: &str = "EQUIPMENT_DESIGNER_SAVE";

fn save_label(localisation: &Localisation, branch: edit::Experience, cost: &Result<i64, String>) -> String {
    let cost = match cost {
        Ok(cost) => Argument::Fixed5(*cost),
        Err(_) => Argument::Text(super::BLANK_VALUE),
    };
    let shown = localisation.get(SAVE_LABEL).and_then(|_| localisation.localise_with_fallbacks(SAVE_LABEL.as_bytes(), &[("XPICON", Argument::Text(branch.icon())), ("XPCOST", cost)]).0.ok());
    shown.unwrap_or_else(|| SAVE_LABEL.to_owned())
}

fn spells(lexical: &[LexicalTokenRow], token: u32, name: &str) -> bool {
    lexical.binary_search_by_key(&token, |row| row.token).is_ok_and(|at| c_string(&lexical[at].literal).eq_ignore_ascii_case(name.as_bytes()))
}

fn country_modifier(frame: &DecodedFrame, lexical: &[LexicalTokenRow], country: u32, name: &str, census: bool) -> Result<i64, String> {
    let definitions = frame.complete::<tables::ModifierDefinitions>().map_err(|why| format!("the country modifier {name}, whose definition is missing at this hour ({why})"))?;
    let index = definitions.iter().find(|row| spells(lexical, row.token, name)).map(|row| row.index).ok_or_else(|| format!("the country modifier {name}, which the recording's modifier definitions do not name"))?;
    let rows = frame.complete::<tables::DesignCountryModifiers>().map_err(|why| format!("the country's {name}, missing at this hour ({why})"))?;
    let row = |key: u32| rows.binary_search_by_key(&(country, key), |row| (row.country, row.modifier)).ok().map(|at| &rows[at]);
    match row(index) {
        Some(found) => found.value.ok_or_else(|| format!("the country's {name}, which was not readable at this hour")),
        None if census && row(replay_data::rows::DesignCountryModifierRow::BRIGADE_HEIGHT).is_some() => Ok(0),
        None => Err(format!("the country's {name}, which this recording does not hold")),
    }
}

fn raisable(data: &EquipmentDesignData, database: &Database, researched: &Result<std::collections::BTreeSet<String>, String>) -> Result<bool, String> {
    let (entries, mut undecided) = match &data.upgrades {
        RecordedUpgrades::Available { entries, unresolved_reason } => (entries, unresolved_reason.clone()),
        RecordedUpgrades::Unavailable { reason, .. } => return Err(reason.clone()),
    };
    for (key, level) in entries {
        let Some(level) = *level else {
            undecided.get_or_insert_with(|| format!("the level of the upgrade {key}, which the recording does not hold"));
            continue;
        };
        match edit::can_raise(database.upgrade_design(key), level, researched) {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(why) => {
                undecided.get_or_insert(format!("whether the upgrade {key} can be raised ({why})"));
            }
        }
    }
    match undecided {
        Some(why) => Err(why),
        None => Ok(false),
    }
}

const ABSENT: &str = "missing at this hour";

struct CompanyFacts<'f> {
    frame: &'f DecodedFrame,
    lexical: &'f [LexicalTokenRow],
    layers: &'f ResolvedLayers,
    database: &'f Database,
    equipment_key: &'f str,
}

fn company_would_change(facts: &CompanyFacts<'_>, design: Option<&VariantDesignState>, open: impl FnOnce(u64, &[content_reader_parser::parser::Item], &[content_reader_parser::parser::Item]) -> Result<bool, String>) -> Result<bool, String> {
    let CompanyFacts { frame, lexical, .. } = *facts;
    let design = design.ok_or("the design's company, which is missing at this hour")?;
    let reference = design.design_team;
    if reference == 0 {
        return Ok(false);
    }
    let named = |what: &str, why: String| format!("whether the design's company would give it other bonuses than it holds, from {what} ({why})");
    let live = frame.complete::<tables::DesignOrganisationLiveness>().map_err(|why| named("whether the company still exists", why.to_string()))?;
    match live.iter().find(|row| row.organisation == reference) {
        Some(row) if !row.live => return Ok(false),
        Some(_) => {}
        None => return Err(named("whether the company still exists", ABSENT.to_owned())),
    }
    let current = company_terms(facts, reference, open)?.bonuses;
    let mut held = company::Bonuses::new();
    for entry in &design.design_team_bonus {
        let name = spell(lexical, entry.index).ok_or_else(|| named("the design's bonuses", format!("token {} has no recorded spelling", entry.index)))?;
        let value = held.entry(name.to_ascii_lowercase()).or_insert(0);
        *value = value.wrapping_add(entry.value);
    }
    Ok(held != current)
}

struct CompanyTerms {
    bonuses: company::Bonuses,
    change_xp: Result<i64, String>,
}

fn company_terms(facts: &CompanyFacts<'_>, reference: u64, open: impl FnOnce(u64, &[content_reader_parser::parser::Item], &[content_reader_parser::parser::Item]) -> Result<bool, String>) -> Result<CompanyTerms, String> {
    let CompanyFacts { frame, lexical, layers, database, equipment_key } = *facts;
    let named = |what: &str, why: String| format!("MIO {reference}: {what} ({why})");
    let organisation = witnessed_single_key::<tables::IndustrialOrganisations, _>(frame, reference, |row| row.organisation)
        .map_err(|why| named("the company", why))?
        .ok_or_else(|| named("the company", ABSENT.to_owned()))?;
    let details = witnessed_single_key::<tables::IndustrialOrganisationDetails, _>(frame, reference, |row| row.organisation)
        .map_err(|why| named("the company's traits and policy", why))?
        .ok_or_else(|| named("the company's traits and policy", ABSENT.to_owned()))?;
    let template = spell(lexical, organisation.token).ok_or_else(|| named("the company's definition", format!("token {} has no recorded spelling", organisation.token)))?;
    let catalog = super::industrial_organisation::trait_catalog(layers).map_err(|why| named("the recorded mod stack's organisations", why))?;
    let tree = catalog
        .tree(&template)
        .map_err(|why| named("the recorded mod stack's organisations", why))?
        .ok_or_else(|| named("the recorded mod stack's organisations", format!("it does not define {template}")))?;
    let mut unlocked = Vec::with_capacity(details.unlocked.len());
    for &token in &details.unlocked {
        let name = spell(lexical, token).ok_or_else(|| named("the company's traits", format!("token {token} has no recorded spelling")))?;
        if let Some(definition) = catalog.trait_definition(&template, &name).map_err(|why| named("the company's traits", why))? {
            unlocked.push(definition);
        }
    }
    let organisations;
    let policy = match super::industrial_organisation::extract_details(details, &Ok(lexical)).policy {
        None => None,
        Some(super::industrial_organisation::Spelled::Unspelled { reason, .. }) => return Err(named("the company's policy", reason)),
        Some(super::industrial_organisation::Spelled::Text(name)) => {
            organisations = super::industrial_organisation::cached_organisation_database(layers).map_err(|why| named("the recorded mod stack's policies", why))?;
            Some(organisations.policies.policy(name.as_bytes()).map_err(|why| named("the recorded mod stack's policies", why))?)
        }
    };
    let groups = content_reader_key_names::equipment::Groups::load(layers).map_err(|why| named("the recorded mod stack's equipment groups", why.to_string()))?;
    if let Some(why) = &groups.lost {
        return Err(named("the recorded mod stack's equipment groups", why.clone()));
    }
    let at = database.get(equipment_key).ok_or_else(|| named("the design's equipment", format!("{equipment_key} is not in the recorded mod stack")))?;
    let modifiers = tree.initial.into_iter().chain(unlocked.iter().copied()).map(|item| &item.organisation_modifiers)
        .chain(policy.map(|item| &item.organisation_modifiers));
    let change_xp = teams::change_xp(facts, details, modifiers);
    let source = company::Company { equipment_types: tree.equipment_types, initial: tree.initial, unlocked, policy: policy.map_or(&[], |item| item.groups.as_slice()) };
    let bonuses = source.bonuses(database, &groups, at, || open(reference, tree.visible, tree.available))?;
    Ok(CompanyTerms { bonuses, change_xp })
}

fn upgrade_save_label(localisation: &Localisation, branch: edit::Experience, choice: &Result<edit::UpgradeSave, String>, cost: &Result<i64, String>) -> Result<String, String> {
    let key = match choice.as_ref().map_err(|why| format!("The upgrade designer's Save label is not known: {why}"))? {
        edit::UpgradeSave::Rename => return Ok(loc_or(localisation, "DESIGNER_RENAME")),
        edit::UpgradeSave::Save => match branch {
            edit::Experience::Army => "DESIGNER_ARMY_SAVE",
            edit::Experience::Navy => "DESIGNER_NAVY_SAVE",
            edit::Experience::Air => "DESIGNER_AIR_SAVE",
        },
    };
    let cost = match cost {
        Ok(cost) => Argument::Fixed5(*cost),
        Err(_) => Argument::Text(super::BLANK_VALUE),
    };
    Ok(localisation.get(key).and_then(|_| localisation.localise_with_fallbacks(key.as_bytes(), &[("VALUE", cost)]).0.ok()).unwrap_or_else(|| key.to_owned()))
}

fn shown_save_label(localisation: &Localisation, data: &EquipmentDesignData) -> Option<(Result<String, String>, Option<String>)> {
    let cost = data.save.as_ref()?;
    let branch = edit::Experience::of(data.category_mask);
    let priced = |label: String| -> (Result<String, String>, Option<String>) { (Ok(label), cost.as_ref().err().cloned()) };
    Some(match &data.upgrade_save {
        None => priced(save_label(localisation, branch, cost)),
        Some(choice) => match upgrade_save_label(localisation, branch, choice, cost) {
            Ok(label) if matches!(choice, Ok(edit::UpgradeSave::Save)) => priced(label),
            Ok(label) => (Ok(label), None),
            Err(why) => (Err(why.clone()), Some(why)),
        },
    })
}

fn module_factor_name(module: &str) -> String {
    format!("module_{module}_design_cost_factor")
}

fn archetype_factor_name(archetype: &str) -> String {
    format!("{archetype}_design_cost_factor")
}

#[derive(Clone, Copy)]
struct ModuleFactors<'f> {
    frame: &'f DecodedFrame,
    lexical: &'f [LexicalTokenRow],
    country: u32,
}

impl ModuleFactors<'_> {
    fn of(&self, module: &str) -> Result<i64, String> {
        country_modifier(self.frame, self.lexical, self.country, &module_factor_name(module), true)
    }
}

fn template_discount(frame: &DecodedFrame, country: u32, equipment: [Option<u32>; 2]) -> Result<i64, String> {
    let rows = frame.complete::<tables::DesignCountryTemplates>().map_err(|why| format!("the country's design templates, missing at this hour ({why})"))?;
    let at = rows.binary_search_by_key(&country, |row| row.country).map_err(|_| "the country's design templates, which this recording does not hold".to_owned())?;
    let row = &rows[at];
    if row.failure != 0 {
        return Err("the country's design templates, which were not readable at this hour".to_owned());
    }
    let tokens = equipment.into_iter().collect::<Option<Vec<u32>>>().ok_or_else(|| "the changed design's equipment type, which has no recorded token".to_owned())?;
    let mut chosen: Option<i64> = None;
    for (_, factor, listed) in row.entries() {
        if tokens.iter().any(|token| listed.contains(token)) && chosen.is_none_or(|prior| factor > prior) {
            chosen = Some(factor);
        }
    }
    Ok(chosen.unwrap_or(0))
}

struct RecordedSaveFacts<'f> {
    frame: &'f DecodedFrame,
    lexical: &'f [LexicalTokenRow],
    layers: &'f ResolvedLayers,
    country: u32,
    equipment: [Option<u32>; 2],
}

impl edit::SaveFacts for RecordedSaveFacts<'_> {
    fn rules(&self) -> Result<(content_reader_key_names::equipment::ModuleXpRules, content_reader_key_names::equipment::UpgradeXpRules), String> {
        let defines = defines::for_layers(self.layers).map_err(|error| format!("the mod stack's defines ({error})"))?;
        let modules = content_reader_key_names::equipment::ModuleXpRules::load(&defines).map_err(|error| format!("the mod stack's NProduction EQUIPMENT_MODULE_ADD, _REPLACE, _CONVERT and _REMOVE_XP_COST ({error})"))?;
        let upgrades = content_reader_key_names::equipment::UpgradeXpRules::load(&defines)
            .map_err(|error| format!("the mod stack's NMilitary LAND, NAVAL and AIR_EQUIPMENT_BASE_COST and _RAMP_COST and NProduction LICENSE_EQUIPMENT_UPGRADE_XP_FACTOR ({error})"))?;
        Ok((modules, upgrades))
    }

    fn modifier(&self, name: &str) -> Result<i64, String> {
        country_modifier(self.frame, self.lexical, self.country, name, false)
    }

    fn module_factor(&self, module: &str) -> Result<i64, String> {
        ModuleFactors { frame: self.frame, lexical: self.lexical, country: self.country }.of(module)
    }

    fn archetype_factor(&self, archetype: &str) -> Result<i64, String> {
        country_modifier(self.frame, self.lexical, self.country, &archetype_factor_name(archetype), true)
    }

    fn discount(&self) -> Result<i64, String> {
        template_discount(self.frame, self.country, self.equipment)
    }
}

fn save_cost(data: &EquipmentDesignData, inputs: &EditInputs<'_>) -> Result<i64, String> {
    let EditInputs { frame, definition, lexical, equipment, equipment_db, layers, .. } = *inputs;
    let editing = &data.editing;
    let slots: Vec<String> = equipment.module_slots.iter().map(|slot| String::from_utf8_lossy(slot).into_owned()).collect();
    let (mut unresolved, unknown) = match &data.fitted_modules {
        RecordedModules::Available { slots: fitted, unattributed_unresolved } => (
            fitted
                .iter()
                .filter_map(|(slot, fitted)| match fitted {
                    FittedSlot::Unresolved { reason, .. } => Some((slot.clone(), reason.clone())),
                    FittedSlot::Resolved(_) => None,
                })
                .collect::<BTreeMap<String, String>>(),
            unattributed_unresolved.clone(),
        ),
        RecordedModules::Unavailable(reason) => (BTreeMap::new(), Some(reason.clone())),
    };
    if let Some(why) = unknown {
        for slot in slots.iter().filter(|slot| !editing.recorded.contains_key(*slot)) {
            unresolved.entry(slot.clone()).or_insert_with(|| why.clone());
        }
    }
    let (upgrades, upgrades_missing) = match &data.upgrades {
        RecordedUpgrades::Available { entries, unresolved_reason } => (
            entries
                .iter()
                .map(|(key, level)| {
                    let key = key.to_ascii_lowercase();
                    let recorded = editing.recorded_levels.get(&key).copied();
                    (key, recorded, *level)
                })
                .collect::<Vec<_>>(),
            unresolved_reason.clone(),
        ),
        RecordedUpgrades::Unavailable { reason, .. } => (Vec::new(), Some(reason.clone())),
    };
    let archetype = equipment
        .archetype
        .and_then(|at| equipment_db.equipment.get(at))
        .and_then(|archetype| archetype.name_str().ok())
        .map(str::to_owned)
        .or_else(|| spell(lexical, definition.archetype_token))
        .unwrap_or_default();
    let equipment_token = match equipment.name_str() {
        Ok(name) if spells(lexical, definition.equipment_token, name) => Some(definition.equipment_token),
        Ok(name) => lexical.iter().find(|row| c_string(&row.literal).eq_ignore_ascii_case(name.as_bytes())).map(|row| row.token),
        Err(_) => None,
    };
    let saving = edit::Saving {
        database: equipment_db,
        slots: &slots,
        recorded: &editing.recorded,
        unresolved: &unresolved,
        edit: &editing.edit,
        upgrades: &upgrades,
        upgrades_missing: upgrades_missing.as_deref(),
        licensed: i32::try_from(definition.origin_link).is_ok_and(|origin| origin > 0),
        category: data.category_mask,
        archetype: &archetype,
    };
    let facts = RecordedSaveFacts { frame, lexical, layers, country: definition.creator_link, equipment: [equipment_token, Some(definition.archetype_token).filter(|&token| token != 0)] };
    match data.kind {
        DesignerKind::Upgrade(_) => edit::upgrade_save_cost(&saving, &facts, inputs.dlc_mask.ok_or_else(|| "the recording's DLC is missing at this hour".to_owned())),
        _ => {
            let change_xp = match editing.edit.team {
                None => 0,
                Some(0) => {
                    let company = CompanyFacts { frame, lexical, layers, database: equipment_db, equipment_key: &data.equipment_key };
                    let id = inputs.design_state.ok_or("Missing original design team")?.design_team;
                    company_terms(&company, id, |_, _, _| Ok(true))?.change_xp?
                }
                Some(id) => teams::selected(data, id)?.change_xp.clone()?,
            };
            edit::save_cost(&saving, &facts, change_xp)
        }
    }
    .map_err(|why| format!("The experience saving this design costs is not known: {why}"))
}

fn production_cost_cap(frame: &DecodedFrame, lexical: &[LexicalTokenRow], definition: &VariantDefinitionRow) -> Option<Result<ProductionCostCap, String>> {
    let Some(archetype) = spell(lexical, definition.archetype_token) else {
        return Some(Err(format!("the design's archetype token {}, which has no recorded spelling", definition.archetype_token)));
    };
    let modifier = format!("production_cost_max_{archetype}");
    let definitions = match frame.complete::<tables::ModifierDefinitions>() {
        Ok(rows) => rows,
        Err(why) => return Some(Err(format!("the country modifier {modifier}, whose definition is missing at this hour ({why})"))),
    };
    let Some(index) = definitions.iter().find(|row| spell(lexical, row.token).is_some_and(|name| name.eq_ignore_ascii_case(&modifier))).map(|row| row.index) else {
        let ship = definition.classifier_flags & engine_executable::native_values::equipment_type::SHIP_MASK != 0;
        return ship.then(|| Err(format!("the country modifier {modifier}, which the recording's modifier definitions do not name")));
    };
    let rows = match frame.complete::<tables::DesignCountryModifiers>() {
        Ok(rows) => rows,
        Err(why) => return Some(Err(format!("the country's {modifier}, missing at this hour ({why})"))),
    };
    let value = match rows.binary_search_by_key(&(definition.creator_link, index), |row| (row.country, row.modifier)) {
        Ok(at) => rows[at].value.ok_or_else(|| format!("the country's {modifier}, which was not readable at this hour")),
        Err(_) => Err(format!("the country's {modifier}, which this recording does not hold")),
    };
    Some(value.map(|value| ProductionCostCap { modifier, value }))
}

fn subunit_lines(data: &EquipmentDesignData, index: usize, parts: &[content_reader_key_names::equipment::StatContribution], localisation: &Localisation) -> Vec<Result<(String, i64), String>> {
    let part = match &data.subunit {
        None => return Vec::new(),
        Some(Err(why)) => return vec![Err(why.clone())],
        Some(Ok(part)) => part,
    };
    let shown = match part.stat(index, None) {
        Ok(Some(shown)) => shown,
        Ok(None) => return vec![Err(format!("the sub-unit {}'s part, whose equipment value is missing at this hour", part.key))],
        Err(why) => return vec![Err(why)],
    };
    let own = content_reader_key_names::equipment::finished_stat(index, parts);
    let mut lines = vec![Ok((edit::full_name(localisation, &data.tag, &part.key), shown.wrapping_sub(own)))];
    let line = |bonus: &SubunitBonus| -> Result<(String, i64), String> {
        let value = part.stat(index, Some(bonus))?.unwrap_or(shown).wrapping_sub(shown);
        if value == 0 {
            return Ok((String::new(), 0));
        }
        match &bonus.name {
            BonusName::Key(key) => Ok((game_text(localisation, key)?, value)),
            BonusName::Country(key) => Ok((edit::full_name(localisation, &data.tag, key), value)),
            BonusName::Doctrine(key) => Ok((format!("{}{}", game_text(localisation, "MODIFIER_DOCTRINE_PREFIX")?, game_text(localisation, key)?), value)),
            BonusName::Empty => Ok((String::new(), value)),
            BonusName::Unknown(why) if value != 0 => Err(why.clone()),
            BonusName::Unknown(_) => Ok((String::new(), 0)),
        }
    };
    match &part.bonuses {
        Err(why) => lines.push(Err(why.clone())),
        Ok(bonuses) => lines.extend(bonuses.iter().map(line)),
    }
    match &part.technologies {
        Err(why) => lines.push(Err(why.clone())),
        Ok(technologies) => lines.extend(technologies.iter().map(|technology| technology.as_ref().map_err(Clone::clone).and_then(line))),
    }
    lines
}

fn stat_breakdown(data: &EquipmentDesignData, index: usize, with_subunit: bool, localisation: &Localisation, warnings: &mut Vec<String>) -> String {
    let sources = match &data.sources {
        Ok(sources) => sources,
        Err(why) => {
            warn_once(warnings, format!("The stat hovers leave out the game's breakdown of each stat by its sources: {why}"));
            return String::new();
        }
    };
    let (Some(sources), Some(&(_, label, positive))) = (sources.get(index), stat_metadata().get(index)) else { return String::new() };
    let scale = match &data.ship_scale {
        None => None,
        Some(Ok(scale)) => Some(*scale),
        Some(Err(why)) => {
            if [stat_index(b"supply_consumption"), Some(content_reader_script::equipment_stats::CARRIER_SIZE_STAT), Some(SUBMARINE_CARRIER_SIZE_STAT)].contains(&Some(index)) {
                warn_once(warnings, format!("The hover of {label} leaves out the game's breakdown by source: a ship shows it scaled by defines the mod stack does not give ({why})"));
                return String::new();
            }
            None
        }
    };
    let mut unnamed = BTreeMap::new();
    let named = sources
        .iter()
        .enumerate()
        .map(|(at, (name, part))| {
            let name = source_name(name, data, localisation).unwrap_or_else(|why| {
                let held = format!("\u{0}{at}");
                unnamed.insert(held.clone(), why);
                held
            });
            (name, part.clone())
        })
        .collect();
    let parts: Vec<_> = sources.iter().map(|(_, part)| part.clone()).collect();
    let mut after = Vec::new();
    if with_subunit && !matches!(data.kind, DesignerKind::Upgrade(_)) {
        for line in subunit_lines(data, index, &parts, localisation) {
            match line {
                Ok(line) => after.push(line),
                Err(why) => {
                    let held = format!("\u{0}{}", unnamed.len() + sources.len());
                    unnamed.insert(held.clone(), why);
                    after.push((held, 1));
                }
            }
        }
    }
    let mut text = String::new();
    for (name, value) in content_reader_key_names::equipment::ranked_lines(index, positive, named, after) {
        if let Some(why) = unnamed.get(&name) {
            warn_once(warnings, format!("The hover of {label} leaves out a line of the game's breakdown: {why}"));
            continue;
        }
        let value = scale.map_or(value, |scale| scale.shown(index, value));
        let key = format!("{label}_DIFF");
        let diff = localised_stat(localisation, &key, Some(value)).unwrap_or_else(|| {
            warn_once(warnings, format!("Localisation key '{key}' is missing from the recorded localisation."));
            format_fixed5(value, 2)
        });
        text.push_str(&format!("{name}: {diff}\n"));
    }
    text
}

fn factory_speed(layers: &ResolvedLayers, categories: u64) -> Result<i64, String> {
    let name = if categories & engine_executable::native_values::equipment_type::SHIP_MASK != 0 { "BASE_FACTORY_SPEED_NAV" } else { "BASE_FACTORY_SPEED_MIL" };
    defines::for_layers(layers)
        .map_err(|error| error.to_string())
        .and_then(|defines| defines.fixed5("NProduction", name).map_err(|error| error.to_string()))
        .map_err(|why| format!("NProduction {name}: {why}"))
}

fn stat_header(data: &EquipmentDesignData, stat: Option<usize>, label_key: &str, full_label: &str, localisation: &Localisation, warnings: &mut Vec<String>) -> (String, String, bool) {
    use engine_executable::native_values::equipment_type::{PLANE_MASK, TRAIN_MASK};
    let only = |key: String| (loc_opt(localisation, &key).unwrap_or_default(), String::new(), true);
    if stat.is_some() && stat == stat_index(b"maximum_speed") && data.category_mask & PLANE_MASK != 0 {
        return only(format!("{label_key}_AIR_DESC"));
    }
    if stat.is_some() && stat == stat_index(b"armor_value") && data.category_mask & TRAIN_MASK != 0 {
        return only(format!("{label_key}_TRAIN_DESC"));
    }
    if stat == Some(content_reader_script::equipment_stats::BUILD_COST_IC_STAT) {
        let key = format!("{label_key}_DESC");
        let speed = data.factory_speed.clone().unwrap_or_else(|why| {
            warn_once(warnings, format!("The production cost's description shows its factory speed as zero: {why}"));
            0
        });
        let text = localisation.localise_with_fallbacks(key.as_bytes(), &[("SPEED", Argument::Fixed5(speed))]).0.unwrap_or_default();
        return (text, String::new(), true);
    }
    (format!("{COLOR}Y{}{COLOR}!", full_label.replacen(':', "", 1)), loc_opt(localisation, &format!("{label_key}_DESC")).unwrap_or_default(), false)
}

fn compose_stat_grid(
    main_layout: &Layout,
    grid_el: &Element,
    stat_root: &Element,
    spec: StatGridSpec<'_>,
    resources: &dyn Resources,
    localisation: &Localisation,
    plan: &mut ComposedPlan,
) -> Result<(), GameWindowError> {
    let StatGridSpec {
        data,
        stat_window_name,
        value_child,
        lines,
    } = spec;
    let label_el = find_direct(stat_root, "label").ok_or_else(|| {
        GameWindowError::refused(format!(
            "Stat entry template '{stat_window_name}' is missing required child 'label' for grid '{}'.",
            grid_el.path
        ))
    })?;
    let val_el = find_direct(stat_root, value_child).ok_or_else(|| {
        GameWindowError::refused(format!(
            "Stat entry template '{stat_window_name}' is missing required child '{value_child}' for grid '{}'.",
            grid_el.path
        ))
    })?;
    let Some(holder) = main_layout
        .holders
        .iter()
        .find(|holder| holder.path == grid_el.path)
    else {
        return Err(GameWindowError::refused(format!(
            "Designer stat grid '{}' produced no layout holder.",
            grid_el.path
        )));
    };
    let Fields::Grid(grid) = &grid_el.fields else {
        return Err(GameWindowError::refused(format!(
            "Designer stat grid '{}' is not a gridBoxType.",
            grid_el.path
        )));
    };
    let grid_offset = [grid.position.x.value, grid.position.y.value];
    let (columns, slot_width, slot_height, add_horizontal) =
        resolve_grid_metrics(grid, holder, stat_root);
    let max_v = if grid.max_slots[1] > 0 {
        grid.max_slots[1] as usize
    } else {
        lines.len().div_ceil(columns).max(1)
    };

    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    for (index, line) in lines.iter().enumerate() {
        let (col, row) = if add_horizontal {
            ((index % columns) as i32, (index / columns) as i32)
        } else {
            ((index / max_v) as i32, (index % max_v) as i32)
        };
        let place = [
            grid_offset[0] + col * slot_width,
            grid_offset[1] + row * slot_height,
        ];
        let (full_label, missing_loc_note) = match loc_opt(localisation, line.label_key) {
            Some(text) => (text, None),
            None => {
                plan.warnings.push(format!(
                    "Localisation key '{}' is missing from the recorded localisation.",
                    line.label_key
                ));
                (
                    line.label_key.to_owned(),
                    Some(format!(
                        "Missing localisation key '{}'.",
                        line.label_key
                    )),
                )
            }
        };
        let shown_value = line
            .value
            .clone()
            .unwrap_or_else(|| NOT_RECORDED_VALUE.to_owned());

        let row_layout = layout_window(stat_root, resources, viewport, |instance| {
            set_text_by_name(instance, stat_root, "label", full_label.clone());
            set_text_by_name(instance, stat_root, value_child, shown_value);
        })?;
        let mut overrides = BTreeMap::new();
        let mut breakdown = line.stat.map(|index| stat_breakdown(data, index, true, localisation, &mut plan.warnings)).unwrap_or_default();
        if let Some(change) = &line.change {
            ensure_trailing_newlines(&mut breakdown, 2);
            breakdown.push_str(change);
        }
        let (title, mut body, only) = stat_header(data, line.stat, line.label_key, &full_label, localisation, &mut plan.warnings);
        if !breakdown.is_empty() {
            body.push_str(if only { "\n" } else { "\n\n" });
            body.push_str(&breakdown);
        }
        let tooltip = GameWindowTooltip {
            title,
            body: (!body.is_empty()).then_some(body),
            detail: None,
            missing: line.detail.clone().into_iter().chain(missing_loc_note).collect(),
        };
        let mut placed_regions = holder.place_regions(place, &row_layout.regions);
        if placed_regions.is_empty() {
            placed_regions.push(native_gui::Region {
                path: stat_root.path.clone(),
                owner: None,
                background_index: None,
                scroll: None,
                slide: None,
                rect: [
                    holder.origin[0] + place[0] as f32,
                    holder.origin[1] + place[1] as f32,
                    slot_width as f32,
                    slot_height as f32,
                ],
                clip: holder.clip,
                hit: None,
                disabled: false,
            });
        }
        overrides.insert(stat_root.path.clone(), tooltip.clone());
        overrides.insert(label_el.path.clone(), tooltip.clone());
        overrides.insert(val_el.path.clone(), tooltip);
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views: Default::default(),
            before_part: holder.before,
            parts: holder.place(place, &row_layout),
            regions: placed_regions,
            diagnostics: row_layout.diagnostics,
            root_window: stat_window_name.to_owned(),
            path_prefix: format!("stat:{}:{index}/", grid_el.path),
            close_paths: Vec::new(),
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Hash)]
struct Editing {
    edit: edit::Edit,
    unchanged_team: Option<u64>,
    recorded: BTreeMap<String, String>,
    recorded_levels: BTreeMap<String, u8>,
    recorded_flags: u64,
    original: BTreeMap<usize, i64>,
    steps: BTreeMap<String, (Option<String>, Result<String, String>)>,
    unlocked_only: bool,
    unlocked: Option<Result<Vec<String>, String>>,
    upgrade_modules: Option<Result<Option<String>, String>>,
    refused: Option<String>,
    hover: Option<edit::Hover>,
}

#[derive(Clone, Debug, Hash)]
struct Compared {
    stats: RecordedStats,
    figures: Option<SubunitFigures>,
    manpower: Option<i32>,
}

fn recorded_fit(modules: &RecordedModules) -> BTreeMap<String, String> {
    match modules {
        RecordedModules::Available { slots, .. } => slots
            .iter()
            .filter_map(|(slot, fitted)| match fitted {
                FittedSlot::Resolved(module) => Some((slot.clone(), module.module.clone())),
                FittedSlot::Unresolved { .. } => None,
            })
            .collect(),
        RecordedModules::Unavailable(_) => BTreeMap::new(),
    }
}

struct EditInputs<'a> {
    frame: &'a DecodedFrame,
    definitions: Option<&'a dataset::definitions::Definitions>,
    definition: &'a VariantDefinitionRow,
    design_state: Option<&'a VariantDesignState>,
    lexical: &'a [LexicalTokenRow],
    equipment: &'a Equipment,
    equipment_db: &'a Database,
    layers: &'a ResolvedLayers,
    dlc_mask: Option<u32>,
}

fn cached_technologies(layers: &ResolvedLayers) -> Result<Arc<content_reader_military::technology::Catalog>, String> {
    #[derive(Default)]
    struct Cached(
        content_reader_layers::content::diagnostics::Once<Result<Arc<content_reader_military::technology::Catalog>, String>>,
    );
    layers
        .derived::<Cached>()
        .0
        .get_or_init(|| {
            let names = content_reader_key_names::key_name_products::KeyNamesExt::key_names(layers, content_reader_defines::defines::read).map_err(|error| error.to_string())?;
            content_reader_military::technology::Catalog::read(layers, &names)
                .map(Arc::new)
                .map_err(|error| error.to_string())
        })
        .clone()
}

fn country_links(frame: &DecodedFrame, link: u32) -> Result<Vec<u32>, String> {
    let links = whole_rows::<tables::CountryLinks>(frame)?;
    let slot = link_slot(links, link).ok_or_else(|| format!("The design's country (link {link}) is not in CountryLinks at this hour"))?;
    Ok(links.iter().filter(|row| row.canonical_slot == slot).map(|row| row.id).collect())
}

fn researched_technologies(frame: &DecodedFrame, definition: &VariantDefinitionRow) -> Result<std::collections::BTreeSet<String>, String> {
    let links = country_links(frame, definition.creator_link)?;
    let researched: Vec<i32> = frame
        .complete::<tables::ResearchTechnologies>()
        .map_err(|error| format!("Researched technologies are missing at this hour: {error}"))?
        .iter()
        .filter(|row| row.researched != 0 && links.contains(&row.country))
        .map(|row| row.database_index)
        .collect();
    let definitions = frame.complete::<tables::TechnologyDefinitions>().map_err(|error| format!("Technology definitions are missing at this hour: {error}"))?;
    Ok(definitions
        .iter()
        .filter(|row| researched.contains(&row.database_index))
        .map(|row| String::from_utf8_lossy(c_string(&row.id)).to_ascii_lowercase())
        .collect())
}

fn recorded_modules<'a>(frame: &'a DecodedFrame, links: &[u32]) -> Result<Option<&'a CountryEquipmentModuleRow>, &'a str> {
    let rows = match &*frame.tables[TableId::CountryEquipmentModules.index()] {
        TableView::Complete(rows) => rows.rows::<tables::CountryEquipmentModules>()
            .ok_or("the unlocked equipment module view holds another table's rows")?,
        TableView::Truncated { .. } => return Err("the unlocked equipment modules were read only in part"),
        TableView::Unavailable { reason } if reason.ends_with(replay_data::scope::NOT_IN_SESSION) => return Ok(None),
        TableView::Unavailable { reason } => return Err(reason),
        TableView::NotRecorded { .. } => return Ok(None),
    };
    Ok(links.iter().find_map(|link| {
        let index = rows.binary_search_by_key(link, |row| row.country).ok()?;
        Some(&rows[index])
    }))
}

fn unlocked_modules(inputs: &EditInputs<'_>) -> Result<Vec<String>, String> {
    let EditInputs { frame, definition, lexical, layers, .. } = *inputs;
    let links = country_links(frame, definition.creator_link)?;
    if let Some(row) = recorded_modules(frame, &links)
        .map_err(|why| format!("The country's unlocked modules are missing at this hour: {why}"))?
    {
        return row.unlocked.iter()
            .map(|&token| spell(lexical, token).map(|name| name.to_ascii_lowercase()).ok_or_else(|| format!("An unlocked module (token {token}) has no recorded spelling")))
            .collect();
    }
    let researched = researched_technologies(frame, definition)?;
    let ids = researched.iter().map(String::as_bytes);
    let catalog = cached_technologies(layers)?;
    let from_research = edit::unlocked_from_technologies(ids, &catalog)?;
    let designs: Vec<u64> = whole_rows::<tables::VariantDefinitions>(frame)?
        .iter()
        .filter(|row| links.contains(&row.creator_link))
        .map(|row| row.id)
        .collect();
    let fitted = whole_rows::<tables::VariantModules>(frame)?
        .iter()
        .filter(|row| row.definition_active != 0 && designs.binary_search(&row.variant).is_ok())
        .filter_map(|row| spell(lexical, row.definition_token))
        .map(|name| name.to_ascii_lowercase());
    Ok(edit::joined(from_research, fitted))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SourceName {
    Content(String),
    Named { name: Vec<u8>, prefix: Vec<u8> },
    Idea(Result<IdeaText, String>),
    Trait(Vec<u8>),
    Team,
    Reliability,
    Unnamed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum IdeaText {
    Key(String),
    Generated(String),
}

#[derive(Clone, Debug)]
struct DesignInputs {
    bonuses: Vec<Vec<(usize, i64)>>,
    names: Vec<SourceName>,
    organisation: Vec<(usize, i64)>,
    upgrades: Vec<(String, u8)>,
    slots: Vec<(String, String)>,
    modules: Vec<String>,
}

type StatSources = Vec<Vec<(SourceName, content_reader_key_names::equipment::StatContribution)>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ShipScale {
    supply: i64,
    carrier: i64,
    submarine_carrier: i64,
}

const SUBMARINE_CARRIER_SIZE_STAT: usize = content_reader_script::equipment_stats::CARRIER_SIZE_STAT + 1;

impl ShipScale {
    fn read(layers: &ResolvedLayers) -> Result<Self, String> {
        let defines = defines::for_layers(layers).map_err(|error| error.to_string())?;
        Ok(Self {
            supply: defines.fixed5("NNavy", "SUPPLY_NEED_FACTOR").map_err(|error| error.to_string())?,
            carrier: i64::from(defines.int32("NAir", "CARRIER_SIZE_STAT_INCREMENT").map_err(|error| error.to_string())?),
            submarine_carrier: i64::from(defines.int32("NAir", "SUBMARINE_CARRIER_SIZE_STAT_INCREMENT").map_err(|error| error.to_string())?),
        })
    }

    fn shown(&self, index: usize, value: i64) -> i64 {
        if index == stat_index(b"supply_consumption").unwrap_or(usize::MAX) {
            value.wrapping_mul(self.supply) / 100_000
        } else if index == content_reader_script::equipment_stats::CARRIER_SIZE_STAT {
            value.wrapping_mul(self.carrier)
        } else if index == SUBMARINE_CARRIER_SIZE_STAT {
            value.wrapping_mul(self.submarine_carrier)
        } else {
            value
        }
    }
}

fn design_inputs(data: &EquipmentDesignData, editing: &Editing, inputs: &EditInputs<'_>) -> Result<DesignInputs, String> {
    let state = inputs.design_state.ok_or("The design's state is missing, so its stats cannot be worked out from their sources")?;
    match &data.fitted_modules {
        RecordedModules::Unavailable(reason) => return Err(reason.clone()),
        RecordedModules::Available { unattributed_unresolved: Some(reason), .. } => return Err(reason.clone()),
        RecordedModules::Available { slots, .. } => {
            if let Some((_, FittedSlot::Unresolved { reason, .. })) = slots.iter().find(|(slot, fitted)| matches!(fitted, FittedSlot::Unresolved { .. }) && !editing.edit.fit.contains_key(*slot)) {
                return Err(reason.clone());
            }
        }
    }
    let slots: Vec<(String, String)> = data
        .module_slots
        .iter()
        .filter_map(|(slot, _)| editing.edit.module(slot, editing.recorded.get(slot).map(String::as_str)).map(|module| (slot.clone(), module.to_owned())))
        .collect();
    let upgrades: Vec<(String, u8)> = match &data.upgrades {
        RecordedUpgrades::Available { entries, unresolved_reason: None } => entries
            .iter()
            .map(|(key, level)| level.map(|level| (key.to_ascii_lowercase(), level)).ok_or("An upgrade level is missing"))
            .collect::<Result<_, _>>()?,
        RecordedUpgrades::Available { unresolved_reason: Some(why), .. } => return Err(why.clone()),
        RecordedUpgrades::Unavailable { reason, .. } => return Err(reason.clone()),
    };
    let team = match editing.edit.team {
        None if data.teams.is_some() && data.category_mask != editing.recorded_flags && state.design_team != 0 => {
            Some(teams::selected(data, state.design_team)?.stats.clone())
        }
        None => None,
        Some(0) => Some(Vec::new()),
        Some(id) => Some(teams::selected(data, id)?.stats.clone()),
    };
    design_parts(inputs, state, slots, upgrades, team)
}

fn design_parts(
    inputs: &EditInputs<'_>,
    state: &VariantDesignState,
    slots: Vec<(String, String)>,
    upgrades: Vec<(String, u8)>,
    team: Option<Vec<(usize, i64)>>,
) -> Result<DesignInputs, String> {
    let EditInputs { frame, lexical, .. } = *inputs;
    let mut bonuses = Vec::new();
    let mut names = Vec::new();
    if !state.bonus_sources.is_empty() || !state.named_sources.is_empty() {
        let snapshots = frame.complete::<tables::VariantBonusSnapshots>().map_err(|error| format!("The design's bonuses are missing at this hour: {error}"))?;
        for id in state.bonus_sources.iter().chain(&state.named_sources) {
            let row = snapshots.iter().find(|row| row.id == *id).ok_or_else(|| format!("The design's bonus {id} is missing"))?;
            let source = &row.source;
            bonuses.push(source.stats.iter().map(|entry| (entry.index as usize, entry.value)).collect());
            names.push(match (&source.named, &source.idea, &row.trait_name) {
                (Some(named), _, _) => SourceName::Named { name: named.name.clone(), prefix: named.description.clone() },
                (None, Some(idea), _) => SourceName::Idea(idea_name(&String::from_utf8_lossy(c_string(idea)), inputs)),
                (None, None, Recorded::Value(Some(name))) => SourceName::Trait(name.clone()),
                (None, None, Recorded::Value(None)) => SourceName::Unnamed("an equipment bonus with neither an idea nor a trait's name".to_owned()),
                (None, None, Recorded::NotRecorded) => SourceName::Unnamed("a trait's equipment bonus, whose name the recording does not hold".to_owned()),
            });
        }
    }
    let organisation = if let Some(team) = team {
        team
    } else {
        let mut organisation = Vec::new();
        for entry in &state.design_team_bonus {
            let name = spell(lexical, entry.index).ok_or_else(|| format!("The design team's bonus {} has no recorded spelling", entry.index))?;
            let index = stat_index(name.to_ascii_lowercase().as_bytes()).ok_or_else(|| format!("The design team's bonus {name} is not an equipment stat"))?;
            organisation.push((index, entry.value));
        }
        organisation
    };
    let token = |name: &str| lexical.iter().find(|row| c_string(&row.literal).eq_ignore_ascii_case(name.as_bytes())).map(|row| row.token);
    let mut assigned: Vec<&(String, String)> = slots.iter().collect();
    assigned.sort_by_key(|(slot, _)| token(slot).unwrap_or(u32::MAX));
    let modules: Vec<String> = assigned.iter().map(|(_, module)| module.clone()).collect();
    Ok(DesignInputs { bonuses, names, organisation, upgrades, slots, modules })
}

fn idea_name(token: &str, inputs: &EditInputs<'_>) -> Result<IdeaText, String> {
    use dataset::definitions::{IdeaName, IdeaNameQuery};
    let definitions = inputs.definitions.ok_or_else(|| format!("the idea {token}, whose name the game takes from the recorded ideas, which this window has not opened"))?;
    let frame = inputs.frame;
    let links = frame.complete::<tables::CountryLinks>().map_err(|why| format!("the idea {token}, named for the design's country, whose links are missing at this hour ({why})"))?;
    let slot = link_slot(links, inputs.definition.creator_link).ok_or_else(|| format!("the idea {token}, named for the design's country, which no country link holds"))?;
    let countries = frame.complete::<tables::Countries>().map_err(|why| format!("the idea {token}, named for the design's country, which is missing at this hour ({why})"))?;
    let country = countries.iter().find(|row| row.canonical_slot == slot).ok_or_else(|| format!("the idea {token}, named for the design's country, which is missing at this hour"))?;
    let tag = std::str::from_utf8(c_string(&country.tag)).map_err(|_| format!("the idea {token}, named for a country whose tag is not text"))?;
    let appearance = frame.complete::<tables::CountryAppearance>().ok().and_then(|rows| rows.iter().find(|row| row.country == country.id));
    let naming = dashboard_text::identity::NamingCountry::read_with_appearance(frame, country, appearance);
    let look = naming.look.as_ref().ok_or_else(|| format!("the idea {token}, named for {tag}, whose name and cosmetic tags are missing at this hour"))?;
    let original = look.original_or_own_tag.as_deref().map_err(|why| format!("the idea {token}, named for {tag}, whose original tag is unknown ({why})"))?;
    let query = IdeaNameQuery {
        token,
        tag,
        slot,
        cosmetic_tag: &look.cosmetic_tag,
        name_tag: &look.name_tag,
        original_or_own_tag: original,
        civil_war: look.civil_war.as_ref().ok().copied(),
    };
    match definitions.idea_name(query) {
        Ok(Some(IdeaName::Key(key))) => Ok(IdeaText::Key(key)),
        Ok(Some(IdeaName::Generated(name))) => Ok(IdeaText::Generated(name)),
        Ok(None) => Ok(IdeaText::Key(token.to_owned())),
        Err(why) => Err(format!("the idea {token}: {why}")),
    }
}

fn stat_sources(design: &DesignInputs, inputs: &EditInputs<'_>) -> Result<StatSources, String> {
    use content_reader_key_names::equipment::{DesignParts, StatComponents, StatSource};
    let database = inputs.equipment_db;
    let upgrades = design
        .upgrades
        .iter()
        .map(|(name, level)| database.upgrade_stats(name).map(|group| (group, *level)).ok_or_else(|| format!("Upgrade {name} is not in the recorded content")))
        .collect::<Result<Vec<_>, _>>()?;
    let modules = design.modules.iter().map(|name| database.module_stats(name).ok_or_else(|| format!("Module {name} is not in the recorded content"))).collect::<Result<Vec<_>, _>>()?;
    let parts = DesignParts {
        equipment: inputs.equipment,
        stat_count: content_reader_script::equipment_stats::STAT_COUNT,
        bonuses: &design.bonuses,
        organisation: &design.organisation,
        upgrades: &upgrades,
        modules: &modules,
        plane: false,
        modular_plane: None,
        committed: false,
    };
    let equipment = inputs.equipment.name_str().map_err(|error| error.to_string())?.to_owned();
    (0..content_reader_script::equipment_stats::STAT_COUNT)
        .map(|index| {
            let sources = StatComponents::sources(&parts, index).map_err(str::to_owned)?;
            Ok(sources
                .into_iter()
                .map(|(source, part)| {
                    let name = match source {
                        StatSource::Equipment => SourceName::Content(equipment.clone()),
                        StatSource::Bonus(at) => design.names[at].clone(),
                        StatSource::DesignTeam => SourceName::Team,
                        StatSource::Upgrade(at) => SourceName::Content(design.upgrades[at].0.clone()),
                        StatSource::Module(at) => SourceName::Content(design.modules[at].clone()),
                        StatSource::Reliability => SourceName::Reliability,
                    };
                    (name, part)
                })
                .collect::<Vec<_>>())
        })
        .collect()
}

fn apply_modules(data: &mut EquipmentDesignData, equipment_db: &Database) {
    if let RecordedModules::Available { slots, .. } = &mut data.fitted_modules {
        for (slot, module) in &data.editing.edit.fit {
            match module {
                Some(module) => {
                    let design = equipment_db.module_design(module);
                    let lower = |bytes: Option<&[u8]>| bytes.map(|bytes| String::from_utf8_lossy(bytes).to_ascii_lowercase()).unwrap_or_default();
                    slots.insert(
                        slot.clone(),
                        FittedSlot::Resolved(FittedModule { module: module.clone(), category: lower(design.map(|d| d.category.as_slice())), gui_category: lower(design.map(|d| d.gui_category.as_slice())) }),
                    );
                }
                None => {
                    slots.remove(slot);
                }
            }
        }
    }
}

fn apply_edit(data: &mut EquipmentDesignData, design: &DesignInputs, inputs: &EditInputs<'_>) -> Result<(), String> {
    let EditInputs { frame, definition, design_state, lexical, equipment, equipment_db, layers, dlc_mask, .. } = *inputs;
    let state = design_state.ok_or("The design's state is missing, so a changed design cannot be worked out")?;
    let DesignInputs { bonuses, organisation, upgrades, slots: modules, modules: names, .. } = design;
    let plane_mask = engine_executable::native_values::equipment_type::PLANE_MASK;
    let plane = definition.classifier_flags & plane_mask != 0;
    let defines = defines::for_layers(layers).map_err(|error| error.to_string())?;
    let modular = dlc_mask.map(content_reader_key_names::equipment::modular_categories).transpose()?.unwrap_or(0);
    let modular_plane = if definition.classifier_flags & modular & plane_mask != 0 {
        Some(edit::Plane {
            thrust_agility: defines.fixed5("NAir", "THRUST_WEIGHT_AGILITY_FACTOR").map_err(|error| error.to_string())?,
            single_naval_armament: defines.boolean("NAir", "USE_SINGLE_NAVAL_ARMAMENT_CATEGORY").map_err(|error| error.to_string())?,
        })
    } else {
        None
    };
    let max_resources = defines.fixed5("NProduction", "MAX_EQUIPMENT_RESOURCES_NEED").map_err(|error| error.to_string())? / 100_000;
    let token = |name: &str| lexical.iter().find(|row| c_string(&row.literal).eq_ignore_ascii_case(name.as_bytes())).map(|row| row.token);
    let composed = edit::compose(&edit::Parts {
        database: equipment_db,
        equipment,
        stat_count: stat_metadata().len(),
        bonuses,
        organisation,
        upgrades,
        modules: names,
        plane,
        modular_plane,
        max_resources: usize::try_from(max_resources).unwrap_or(0),
    })?;
    let stats = composed.stats;
    let sub_unit = matches!(data.kind, DesignerKind::Tank | DesignerKind::Plane);
    data.stats = RecordedStats::Available {
        values: VariantStatsRow::LANE_STATS.map(|index| Some(stats[index as usize])),
        residuals: if sub_unit { BTreeMap::new() } else { stats.iter().copied().enumerate().collect() },
    };
    data.build_cost = Some(stats[content_reader_script::equipment_stats::BUILD_COST_IC_STAT]);
    data.build_resources = Some(
        composed
            .resources
            .iter()
            .map(|(name, amount)| RecordedResource { key: Some(name.clone()), token: token(name).unwrap_or(0), amount: *amount })
            .collect(),
    );
    let own_manpower = equipment.manpower.clone().or_else(|| equipment.archetype.and_then(|at| equipment_db.equipment.get(at)).and_then(|archetype| archetype.manpower.clone()));
    let manpower = own_manpower.unwrap_or(Ok(0))?
        + modules.iter().filter_map(|(_, module)| equipment_db.module_design(module).and_then(|design| design.manpower.clone())).collect::<Result<Vec<i64>, String>>()?.iter().sum::<i64>();
    data.manpower = i32::try_from(manpower / 100_000).ok();
    if data.kind.is_modular() {
        let definition = &VariantDefinitionRow { classifier_flags: data.category_mask, ..definition.clone() };
        let mut edited = state.clone();
        edited.stat_cache = stats.iter().enumerate().map(|(index, &value)| game_values::equipment::VariantStatEntry { index: index as u32, value }).collect();
        edited.mission_stats = composed
            .missions
            .iter()
            .map(|group| game_values::equipment::VariantMissionStats {
                mask: group.mask,
                stats: group.stats.iter().map(|&(index, value)| game_values::equipment::VariantStatEntry { index: index as u32, value }).collect(),
            })
            .collect();
        data.mission_deltas = adjusters::mission_deltas(&edited);
        edited.module_mission_exclusions = composed
            .excluded
            .iter()
            .map(|(module, mask)| game_values::equipment::VariantModuleMissionExclusion { module_token: token(module).unwrap_or(0), mask: *mask })
            .collect();
        let rows: Vec<VariantModuleRow> = modules
            .iter()
            .enumerate()
            .map(|(at, (slot, module))| VariantModuleRow { variant: definition.id, source_ordinal: at as u32, slot: token(slot).unwrap_or(0), definition_token: token(module).unwrap_or(0), definition_active: 1 })
            .collect();
        match frame.complete::<tables::SubunitDesigns>() {
            Ok(designs) => {
                let subunits = SubunitInputs { definition, design_state: Some(&edited), designs, modules: &rows, lexical, equipment_db, lanes: Some(VariantStatsRow::LANE_STATS.map(|index| Some(stats[index as usize]))) };
                data.figures = subunit_figures(data.kind, subunits, layers);
                data.subunit = subunit_part(&subunits, &SubunitSources { frame, layers, dlc_mask });
            }
            Err(why) => {
                data.figures = None;
                data.subunit = Some(Err(format!("the sub-unit the design fits, from sub-units missing at this hour ({why})")));
            }
        }
    }
    Ok(())
}
