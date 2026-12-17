use std::fmt;
use std::sync::Arc;

use engine_reference_values::fixed_tokens::FixedToken;
use replay_data::rows::{TableId, VariantStatsRow};

use crate::fold::{In, Input};

pub use game_base::equipment::ReworkTarget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    pub name_key: Option<String>,
    pub law: bool,
    pub slot: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub category: String,
    pub state_in_title: bool,
    pub cost: Option<widget_data::Fixed>,
}

impl Decision {
    pub fn cost_of(raw: &[u8]) -> Option<widget_data::Fixed> {
        widget_data::Fixed::parse(std::str::from_utf8(raw).ok()?.trim()).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Focus {
    pub name_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub name: Result<String, String>,
    pub term: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderTrait {
    pub token: String,
    pub sprite: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierAmount {
    pub name: String,
    pub value: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModifierBlock {
    pub values: Vec<ModifierAmount>,
    pub tooltips: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatAdjuster {
    pub key: String,
    pub attack: i64,
    pub defence: i64,
    pub movement: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubUnitValues {
    pub adjuster: StatAdjuster,
    pub block: ModifierBlock,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeaderTraitValues {
    pub token: String,
    pub trait_type: Option<String>,
    pub sprite: Option<String>,
    pub override_tooltips: Vec<String>,
    pub custom_tooltips: Vec<String>,
    pub blocks: [ModifierBlock; 4],
    pub adjusters: Vec<StatAdjuster>,
    pub sub_units: Vec<SubUnitValues>,
    pub skills: [(&'static str, i32); 6],
    pub proximity_offset: i32,
    pub experience_factors: Vec<ModifierAmount>,
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderSkillValues {
    pub category: i32,
    pub skill: &'static str,
    pub level: i32,
    pub block: ModifierBlock,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub name_key: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategicRegion {
    pub name_key: String,
    pub sea: Result<bool, String>,
    pub naval_terrain: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terrain {
    pub minimum_seazone_dominance: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub name_key: Result<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    pub name_key: String,
    pub icon_frame: Option<u32>,
    pub special_icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgencyUpgradeBranch {
    pub key: String,
    pub upgrades: Vec<AgencyUpgrade>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgencyUpgrade {
    pub key: String,
    pub name_key: String,
    pub sprite: String,
    pub levels: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryBuilding {
    pub name_key: String,
    pub military_production: bool,
    pub naval_production: bool,
    pub general_production: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub texture: Option<String>,
    pub frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContinentFact {
    Token(u32),
    State(u32),
    Slot(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Continent {
    Known(Option<String>),
    OfState(u32),
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconPlace {
    pub tag: String,
    pub faction_tags: Vec<String>,
    pub capital_continent: Continent,
    pub continent_fact: Option<ContinentFact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconDesigner {
    pub place: Result<Option<IconPlace>, String>,
    pub ideology: Option<String>,
    pub culture: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconOwner {
    pub place: Result<Option<IconPlace>, String>,
    pub tag: Result<String, String>,
    pub technology_tag: Result<String, String>,
    pub culture_2d: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RecordedIcon {
    Pool,
    Sprite(String),
    Path(String),
    Inactive,
    Refused(String),
}

#[derive(Clone, Debug)]
pub struct Shared<T> {
    inner: Arc<T>,
    hash: u64,
}

impl<T: std::hash::Hash> Shared<T> {
    pub fn new(value: T) -> Self {
        use std::hash::{BuildHasher as _, Hasher as _};
        let mut h = crate::state::FastHash.build_hasher();
        value.hash(&mut h);
        Self { inner: Arc::new(value), hash: h.finish() }
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.inner
    }
}

impl<T> AsRef<T> for Shared<T> {
    #[inline]
    fn as_ref(&self) -> &T {
        &self.inner
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner) || (self.hash == other.hash && *self.inner == *other.inner)
    }
}

impl<T: Eq> Eq for Shared<T> {}

impl<T> std::hash::Hash for Shared<T> {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

impl<T: std::hash::Hash> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VariantIconQuery {
    pub equipment: String,
    pub entry: RecordedIcon,
    pub capital: bool,
    pub designer: Result<Option<Shared<IconDesigner>>, String>,
    pub owner: Result<Option<Shared<IconOwner>>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    Sprite(String),
    Path(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Always(bool),
    Governments(std::collections::BTreeSet<String>),
    Undecided,
}

impl Admission {
    pub fn of(&self, government: Option<&str>) -> Option<bool> {
        match self {
            Admission::Always(admitted) => Some(*admitted),
            Admission::Governments(groups) => government.map(|group| groups.contains(group)),
            Admission::Undecided => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccupationLaw {
    pub admission: Admission,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ideology {
    pub name_key: String,
    pub color: Result<[u8; 3], String>,
    pub order: u32,
}

impl Ideology {
    pub fn paint(&self) -> Option<widget_data::model::Paint> {
        self.color.as_ref().ok().map(|&[r, g, b]| widget_data::model::Paint::Recorded(scene_marks::Color::rgba(r, g, b, 255)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerBalanceRange {
    pub id: String,
    pub min: i64,
    pub max: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerBalance {
    pub left: Option<String>,
    pub right: Option<String>,
    pub ranges: Vec<PowerBalanceRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubUnit {
    pub group: Option<String>,
    pub order: u32,
    pub naval: Result<bool, String>,
    pub naval_order: Option<u32>,
    pub requirements: Vec<(String, i64)>,
    pub role: Result<Role, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentLogistics {
    pub category: u64,
    pub supply_truck: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentRank {
    pub depth: i32,
    pub modular: bool,
    pub plane: bool,
    pub failures: Vec<String>,
}

pub struct EquipmentRankQuery<'a> {
    pub equipment: &'a str,
    pub dlc_mask: u32,
    pub modules: &'a [(&'a str, &'a str, bool)],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentStat {
    pub keyword: String,
    pub label_key: String,
    pub higher_is_better: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub mask: u64,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdeaName {
    Key(String),
    Generated(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdeaNameQuery<'a> {
    pub token: &'a str,
    pub tag: &'a str,
    pub slot: u32,
    pub cosmetic_tag: &'a str,
    pub name_tag: &'a str,
    pub original_or_own_tag: &'a str,
    pub civil_war: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct NamingLook {
    pub tag: String,
    pub name_tag: Vec<u8>,
    pub cosmetic_tag: Vec<u8>,
    pub leader_ideology: Vec<u8>,
    pub ruling_group: Option<Vec<u8>>,
    pub autonomy: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub title_key: Result<Option<String>, String>,
    pub description_key: Result<Option<String>, String>,
    pub picture: Result<Option<String>, String>,
    pub option_keys: Vec<Result<Option<String>, String>>,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Medal {
    pub icon: Option<String>,
    pub frame: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconAsset {
    Sprite(String),
    Texture(String),
}

impl IconAsset {
    pub fn art(&self, short: impl Into<Arc<str>>) -> widget_data::Art {
        match self {
            IconAsset::Sprite(name) => crate::art::sprite(name, short),
            IconAsset::Texture(path) => crate::art::portrait(1, path, short),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusDetails {
    pub name_key: String,
    pub duration_fixed5: Result<Option<i64>, String>,
    pub icon: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaSlot {
    pub token: String,
    pub character: bool,
    pub seats: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaCategory {
    pub token: String,
    pub kind: Option<String>,
    pub hidden: bool,
    pub politics_tab: bool,
    pub slots: Vec<IdeaSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaCategories {
    pub categories: Vec<IdeaCategory>,
    pub gap: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterInfo {
    pub name_key: Result<Option<String>, String>,
    pub small_portrait: Result<Option<IconAsset>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvisorRole {
    pub character: String,
    pub slot: String,
}

pub fn focus_duration_fixed5(cost: f64, point_days: f64) -> Option<i64> {
    game_model::focus::duration_fixed5(cost, point_days)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchFolder {
    pub key: String,
    pub available: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TechnologyDetails {
    pub name_key: Result<String, String>,
    pub folder: Result<Option<String>, String>,
    pub icon: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineFolderInfo {
    pub name_key: Result<Option<String>, String>,
    pub icon: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineChoice {
    pub name_key: Result<Option<String>, String>,
    pub icon: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineReward {
    pub token: String,
    pub name_key: String,
    pub threshold_fixed5: Result<i64, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctrineSubInfo {
    pub choice: DoctrineChoice,
    pub rewards: Result<Vec<DoctrineReward>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecialProjectInfo {
    pub name_key: String,
    pub specialization: Option<String>,
    pub specialization_key: Result<Option<String>, String>,
    pub icon: Result<Option<String>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactionGoalDetails {
    pub name: Result<String, String>,
    pub description: Result<Option<String>, String>,
    pub description_scripted: bool,
    pub term: Option<String>,
    pub term_name: Option<String>,
}

pub type Hasher = blake3::Hasher;

pub type TokenOf<'a> = dyn FnMut(&[u8]) -> Result<Option<u32>, String> + 'a;

pub fn game_start_hour(text: &str) -> Option<i32> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    let number = |at: usize| parts.get(at).and_then(|part| part.parse::<u32>().ok());
    let hour = match parts.len() {
        3 => Some(1),
        4 => number(3),
        _ => None,
    }?;
    let date = game_model::calendar::GameDate { year: i32::try_from(number(0)?).ok()?, month: u8::try_from(number(1)?).ok()?, day: u8::try_from(number(2)?).ok()?, hour: u8::try_from(hour).ok()? };
    game_model::calendar::engine_hour(date)
}

pub trait DefinitionSource: Send + Sync {
    fn idea(&self, token: &str) -> Result<Option<Idea>, String>;

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String>;

    fn decision(&self, token: &str) -> Result<Option<Decision>, String>;

    fn focus(&self, token: &str) -> Result<Option<Focus>, String>;

    fn faction_template(&self, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String>;

    fn faction_goal(&self, goal: &str, token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String>;

    fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String>;

    fn operation(&self, token: &str) -> Result<Option<Operation>, String>;

    fn strategic_region(&self, _id: u32) -> Result<Option<StrategicRegion>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn strategic_region_empty(&self, _id: u32) -> Result<bool, String> {
        Ok(false)
    }

    fn terrain(&self, _name: &str) -> Result<Option<Terrain>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn state(&self, _id: u32) -> Result<Option<State>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn temperature_content(&self) -> Result<Arc<replay_data::temperature::Content>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn building(&self, _token: &str) -> Result<Option<Building>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn buildings(&self) -> Result<Vec<(String, Building)>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_fixed5(&self, _section: &str, _name: &str) -> Result<i64, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_i32(&self, _section: &str, _name: &str) -> Result<i32, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_text(&self, _section: &str, _name: &str) -> Result<String, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn game_start(&self) -> Result<i32, String> {
        let text = self.define_text("NGame", "START_DATE")?;
        game_start_hour(&text).ok_or_else(|| "The game's start date in the recording's game content is not a date".to_owned())
    }

    fn leader_skill_cost(&self, _skill: i32, _category: i32) -> Result<Option<i32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn sprite(&self, _name: &str) -> Result<Option<Sprite>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn sprite_declared(&self, name: &str) -> Result<bool, String> {
        self.sprite(name).map(|found| found.is_some())
    }

    fn ideology(&self, _token: &str) -> Result<Option<Ideology>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn autonomy_tiers(&self) -> Result<Arc<[String]>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn occupation_law(&self, _token: &str) -> Result<Option<OccupationLaw>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn power_balance(&self, _token: &str) -> Result<Option<PowerBalance>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn sub_unit(&self, _token: &str) -> Result<Option<SubUnit>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn sub_unit_name(&self, _index: u32) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_archetype(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn air_archetype_order(&self, _archetype: &str) -> Result<Option<u32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_category(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_logistics(&self, _archetype: &str) -> Result<EquipmentLogistics, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_archetypes_in_category(&self, _category: &str) -> Result<Option<Vec<String>>, String> {
        Ok(None)
    }

    fn equipment_stat(&self, _index: u32) -> Result<Option<EquipmentStat>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_rank(&self, _query: &EquipmentRankQuery<'_>) -> Result<Option<EquipmentRank>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn unit_category_mask(&self, _name: &str) -> Result<Option<u64>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_reworkable(&self, _token: &str, _target: ReworkTarget) -> Result<Option<bool>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn equipment_type_icon(&self, _archetype: &str, _tag: Option<&str>) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn variant_icon(&self, _query: &VariantIconQuery) -> Result<Option<Picture>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn gui_button_tooltip(&self, _window: &str, _button: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn idea_name(&self, _query: IdeaNameQuery<'_>) -> Result<Option<IdeaName>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn leader_trait_name_key(&self, _token: &str, _tag: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn decision_name_key(&self, _token: &str, _tag: &str, _cosmetic: &str, _ruling_group: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn faction_goal_icon(&self, _goal: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn gui_icon_sprite(&self, _window: &str, _icon: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn leader_trait_required(&self, _token: &str) -> Result<Option<i32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn country_name_with(&self, _chain: &[NamingLook], _suffix: &str) -> Result<String, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn war_goal_name_prefix(&self, _goal_type: &str) -> Result<String, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn event(&self, _token: &str) -> Result<Option<Event>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn event_hidden(&self, token: &str) -> Result<bool, String> {
        Ok(matches!(self.event(token)?, Some(event) if event.hidden))
    }

    fn ace_event(&self, _token: &str) -> Result<bool, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn decision_icon(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn division_name_group(&self, _group: &[u8], _order: i32, _ordered: bool) -> Result<String, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn medal(&self, _ordinal: i32, _token: &str) -> Result<Option<Medal>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_numbers(&self, _section: &str, _name: &str) -> Result<Vec<f64>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn define_fixed5_array(&self, _section: &str, _name: &str) -> Result<Vec<i64>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn focus_details(&self, _token: &str, _continuous: bool, _tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn idea_categories(&self) -> Result<IdeaCategories, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn idea_category_info(&self, _name: &str) -> Result<Option<IdeaCategory>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn idea_icon(&self, _token: &str, _character: Option<&str>, _tag: Option<&str>) -> Result<Option<IconAsset>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn idea_description_key(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn character_info(&self, _script_token: &str) -> Result<Option<CharacterInfo>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn advisor_character(&self, _idea_token: &str) -> Result<Option<AdvisorRole>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn province_strategic_region(&self, _province: u32) -> Result<Option<u32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn province_state(&self, _province: u32) -> Result<Option<u32>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn technology_details(&self, _token: &str, _database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn recorded_stack(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        None
    }

    fn hold_caches(&self) {}

    fn has_caches(&self) -> bool {
        false
    }

    fn release_caches(&self) {}

    fn doctrine_folders(&self) -> Result<Vec<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn doctrine_folder(&self, _token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn doctrine_grand(&self, _token: &str) -> Result<Option<DoctrineChoice>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn doctrine_track_name_key(&self, _grand_token: &str, _track_ordinal: usize) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn doctrine_sub(&self, _token: &str) -> Result<Option<DoctrineSubInfo>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn special_project(&self, _token: &str, _tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn faction_goal_details(&self, _goal: &str, _token_of: &mut TokenOf<'_>) -> Result<Option<FactionGoalDetails>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn faction_upgrade_name_key(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn ability_name_key(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn faction_upgrade_group_name_key(&self, _token: &str) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn province_terrain(&self, _province: u32) -> Result<Option<String>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn factory_buildings(&self) -> Result<Vec<FactoryBuilding>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn agency_upgrades(&self) -> Result<Vec<AgencyUpgradeBranch>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn leader_trait_values(&self) -> Result<Vec<LeaderTraitValues>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn leader_skill_values(&self) -> Result<Vec<LeaderSkillValues>, String> {
        Err(NOT_OPENED.to_owned())
    }

    fn shed_caches(&self, _evict_idle: bool) {}

    fn has_sheddable_caches(&self) -> bool {
        false
    }

    fn digest(&self, hash: &mut Hasher);
}

#[derive(Clone)]
enum Backing {
    Source(Arc<dyn DefinitionSource>),
    Unavailable(Arc<str>),
}

pub type ChoosePicture = dyn Fn(&VariantIconQuery) -> Result<Option<Picture>, String> + Send + Sync;
pub type ReleasePictures = dyn Fn() + Send + Sync;
pub type HasPictureCaches = dyn Fn() -> bool + Send + Sync;

#[derive(Clone)]
pub struct Definitions {
    backing: Backing,
    pictures: Option<Arc<ChoosePicture>>,
    design_cache: Arc<crate::designs::SharedDesignCache>,
    pictures_has_caches: Option<Arc<HasPictureCaches>>,
    pictures_release: Option<Arc<ReleasePictures>>,
    pictures_warm: Option<Arc<ReleasePictures>>,
}

pub const NOT_OPENED: &str = "The recording's game content was not read";

impl Default for Definitions {
    fn default() -> Self {
        Self::unavailable(NOT_OPENED)
    }
}

impl fmt::Debug for Definitions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.backing {
            Backing::Source(_) => f.write_str("Definitions(..)"),
            Backing::Unavailable(reason) => f.debug_tuple("Definitions::Unavailable").field(reason).finish(),
        }
    }
}

impl Definitions {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { backing: Backing::Unavailable(reason.into()), pictures: None, pictures_has_caches: None, pictures_release: None, pictures_warm: None, design_cache: Arc::new(crate::designs::SharedDesignCache::default()) }
    }

    pub fn with_source(source: Arc<dyn DefinitionSource>) -> Self {
        Self { backing: Backing::Source(source), pictures: None, pictures_has_caches: None, pictures_release: None, pictures_warm: None, design_cache: Arc::new(crate::designs::SharedDesignCache::default()) }
    }

    pub fn has_source(&self) -> bool {
        matches!(self.backing, Backing::Source(_))
    }

    pub fn choosing_pictures_with_release(&self, pictures: Arc<ChoosePicture>, has_caches: Arc<HasPictureCaches>, release: Arc<ReleasePictures>) -> Self {
        Self { backing: self.backing.clone(), pictures: Some(pictures), pictures_has_caches: Some(has_caches), pictures_release: Some(release), pictures_warm: None, design_cache: Arc::default() }
    }

    pub fn choosing_pictures_with_release_and_warm(&self, pictures: Arc<ChoosePicture>, has_caches: Arc<HasPictureCaches>, release: Arc<ReleasePictures>, warm: Arc<ReleasePictures>) -> Self {
        Self { backing: self.backing.clone(), pictures: Some(pictures), pictures_has_caches: Some(has_caches), pictures_release: Some(release), pictures_warm: Some(warm), design_cache: Arc::default() }
    }

    pub fn warm_pictures(&self) {
        if let Some(warm) = &self.pictures_warm {
            warm();
        }
    }

    pub fn has_picture_caches(&self) -> bool {
        self.pictures_has_caches.as_ref().is_some_and(|check| check())
    }

    pub(crate) fn design_cache(&self) -> &crate::designs::SharedDesignCache {
        &self.design_cache
    }

    pub fn shed_caches(&self, evict_idle: bool) {
        if evict_idle {
            self.design_cache.clear();
        }
        if let Backing::Source(source) = &self.backing {
            source.shed_caches(evict_idle);
        }
    }

    fn source(&self) -> Result<&dyn DefinitionSource, String> {
        match &self.backing {
            Backing::Source(source) => Ok(&**source),
            Backing::Unavailable(reason) => Err(reason.to_string()),
        }
    }

    pub fn idea(&self, token: &str) -> Result<Option<Idea>, String> {
        self.source()?.idea(token)
    }

    pub fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        self.source()?.idea_category(slot)
    }

    pub fn decision(&self, token: &str) -> Result<Option<Decision>, String> {
        self.source()?.decision(token)
    }

    pub fn focus(&self, token: &str) -> Result<Option<Focus>, String> {
        self.source()?.focus(token)
    }

    pub fn faction_template(&self, template: &str, lexicon: &mut Lexicon, tokens: &In<'_>) -> Result<Option<String>, String> {
        self.faction_template_with(template, &mut |name| lexicon.token_of(tokens, name))
    }

    pub fn faction_template_with(&self, template: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        self.source()?.faction_template(template, token_of)
    }

    pub fn faction_goal(&self, goal: &str, lexicon: &mut Lexicon, tokens: &In<'_>) -> Result<Option<Goal>, String> {
        self.source()?.faction_goal(goal, &mut |name| lexicon.token_of(tokens, name))
    }

    pub fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String> {
        self.source()?.leader_trait(ordinal)
    }

    pub fn operation(&self, token: &str) -> Result<Option<Operation>, String> {
        self.source()?.operation(token)
    }

    pub fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        self.source()?.strategic_region(id)
    }

    pub fn strategic_region_empty(&self, id: u32) -> Result<bool, String> {
        self.source()?.strategic_region_empty(id)
    }

    pub fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
        self.source()?.terrain(name)
    }

    pub fn temperature_content(&self) -> Result<Arc<replay_data::temperature::Content>, String> {
        self.source()?.temperature_content()
    }

    pub fn naval_terrain_minimum(&self, naval_terrain: Option<&str>) -> Result<i64, String> {
        if let Some(name) = naval_terrain
            && let Some(terrain) = self.terrain(name)?
        {
            return Ok(terrain.minimum_seazone_dominance);
        }
        match self.terrain("ocean")? {
            Some(terrain) => Ok(terrain.minimum_seazone_dominance),
            None => Err("The game's naval terrain is not in the recording's game content".to_owned()),
        }
    }

    pub fn state(&self, id: u32) -> Result<Option<State>, String> {
        self.source()?.state(id)
    }

    pub fn building(&self, token: &str) -> Result<Option<Building>, String> {
        self.source()?.building(token)
    }

    pub fn buildings(&self) -> Result<Vec<(String, Building)>, String> {
        self.source()?.buildings()
    }

    pub fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        self.source()?.define_fixed5(section, name)
    }

    pub fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        self.source()?.define_i32(section, name)
    }

    pub fn define_text(&self, section: &str, name: &str) -> Result<String, String> {
        self.source()?.define_text(section, name)
    }

    pub fn game_start(&self) -> Result<i32, String> {
        self.source()?.game_start()
    }

    pub fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        self.source()?.leader_skill_cost(skill, category)
    }

    pub fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
        self.source()?.sprite(name)
    }

    pub fn sprite_declared(&self, name: &str) -> Result<bool, String> {
        self.source()?.sprite_declared(name)
    }

    pub fn ideology(&self, token: &str) -> Result<Option<Ideology>, String> {
        self.source()?.ideology(token)
    }

    pub fn autonomy_tiers(&self) -> Result<Arc<[String]>, String> {
        self.source()?.autonomy_tiers()
    }

    pub fn occupation_law(&self, token: &str) -> Result<Option<OccupationLaw>, String> {
        self.source()?.occupation_law(token)
    }

    pub fn power_balance(&self, token: &str) -> Result<Option<PowerBalance>, String> {
        self.source()?.power_balance(token)
    }

    pub fn sub_unit(&self, token: &str) -> Result<Option<SubUnit>, String> {
        self.source()?.sub_unit(token)
    }

    pub fn sub_unit_name(&self, index: u32) -> Result<Option<String>, String> {
        self.source()?.sub_unit_name(index)
    }

    pub fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.equipment_archetype(token)
    }

    pub fn air_archetype_order(&self, archetype: &str) -> Result<Option<u32>, String> {
        self.source()?.air_archetype_order(archetype)
    }

    pub fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.equipment_category(token)
    }

    pub fn equipment_logistics(&self, archetype: &str) -> Result<EquipmentLogistics, String> {
        self.source()?.equipment_logistics(archetype)
    }

    pub fn equipment_archetypes_in_category(&self, category: &str) -> Result<Option<Vec<String>>, String> {
        self.source()?.equipment_archetypes_in_category(category)
    }

    pub fn equipment_stat(&self, index: u32) -> Result<Option<EquipmentStat>, String> {
        self.source()?.equipment_stat(index)
    }

    pub fn equipment_stats(&self) -> impl Iterator<Item = Result<Option<EquipmentStat>, String>> {
        (0..VariantStatsRow::MAX_STAT_COUNT).filter_map(|index| {
            let stat = self.equipment_stat(index as u32);
            (index < VariantStatsRow::BASE_STAT_COUNT || matches!(stat, Ok(Some(_)))).then_some(stat)
        })
    }

    pub fn equipment_rank(&self, query: &EquipmentRankQuery<'_>) -> Result<Option<EquipmentRank>, String> {
        self.source()?.equipment_rank(query)
    }

    pub fn unit_category_mask(&self, name: &str) -> Result<Option<u64>, String> {
        self.source()?.unit_category_mask(name)
    }

    pub fn equipment_reworkable(&self, token: &str, target: ReworkTarget) -> Result<Option<bool>, String> {
        self.source()?.equipment_reworkable(token, target)
    }

    pub fn equipment_type_icon(&self, archetype: &str, tag: Option<&str>) -> Result<Option<String>, String> {
        self.source()?.equipment_type_icon(archetype, tag)
    }

    pub fn variant_icon(&self, query: &VariantIconQuery) -> Result<Option<Picture>, String> {
        let source = self.source()?;
        match &self.pictures {
            Some(choose) => choose(query),
            None => source.variant_icon(query),
        }
    }

    pub fn gui_button_tooltip(&self, window: &str, button: &str) -> Result<Option<String>, String> {
        self.source()?.gui_button_tooltip(window, button)
    }

    pub fn idea_name(&self, query: IdeaNameQuery<'_>) -> Result<Option<IdeaName>, String> {
        self.source()?.idea_name(query)
    }

    pub fn leader_trait_name_key(&self, token: &str, tag: &str) -> Result<Option<String>, String> {
        self.source()?.leader_trait_name_key(token, tag)
    }

    pub fn decision_name_key(&self, token: &str, tag: &str, cosmetic: &str, ruling_group: &str) -> Result<Option<String>, String> {
        self.source()?.decision_name_key(token, tag, cosmetic, ruling_group)
    }

    pub fn faction_goal_icon(&self, goal: &str) -> Result<Option<String>, String> {
        self.source()?.faction_goal_icon(goal)
    }

    pub fn gui_icon_sprite(&self, window: &str, icon: &str) -> Result<Option<String>, String> {
        self.source()?.gui_icon_sprite(window, icon)
    }

    pub fn leader_trait_required(&self, token: &str) -> Result<Option<i32>, String> {
        self.source()?.leader_trait_required(token)
    }

    pub fn country_name_with(&self, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
        self.source()?.country_name_with(chain, suffix)
    }

    pub fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
        self.source()?.war_goal_name_prefix(goal_type)
    }

    pub fn event(&self, token: &str) -> Result<Option<Event>, String> {
        self.source()?.event(token)
    }

    pub fn event_hidden(&self, token: &str) -> bool {
        self.source().and_then(|source| source.event_hidden(token)).unwrap_or(false)
    }

    pub fn ace_event(&self, token: &str) -> Result<bool, String> {
        self.source()?.ace_event(token)
    }

    pub fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.decision_icon(token)
    }

    pub fn division_name_group(&self, group: &[u8], order: i32, ordered: bool) -> Result<String, String> {
        self.source()?.division_name_group(group, order, ordered)
    }

    pub fn medal(&self, ordinal: i32, token: &str) -> Result<Option<Medal>, String> {
        self.source()?.medal(ordinal, token)
    }

    pub fn define_numbers(&self, section: &str, name: &str) -> Result<Vec<f64>, String> {
        self.source()?.define_numbers(section, name)
    }

    pub fn define_fixed5_array(&self, section: &str, name: &str) -> Result<Vec<i64>, String> {
        self.source()?.define_fixed5_array(section, name)
    }

    pub fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<FocusDetails>, String> {
        self.source()?.focus_details(token, continuous, tag)
    }

    pub fn idea_categories(&self) -> Result<IdeaCategories, String> {
        self.source()?.idea_categories()
    }

    pub fn idea_category_info(&self, name: &str) -> Result<Option<IdeaCategory>, String> {
        self.source()?.idea_category_info(name)
    }

    pub fn idea_icon(&self, token: &str, character: Option<&str>, tag: Option<&str>) -> Result<Option<IconAsset>, String> {
        self.source()?.idea_icon(token, character, tag)
    }

    pub fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.idea_description_key(token)
    }

    pub fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
        self.source()?.character_info(script_token)
    }

    pub fn advisor_character(&self, idea_token: &str) -> Result<Option<AdvisorRole>, String> {
        self.source()?.advisor_character(idea_token)
    }

    pub fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
        self.source()?.province_strategic_region(province)
    }

    pub fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
        self.source()?.province_state(province)
    }

    pub fn research_folders(&self) -> Result<Vec<ResearchFolder>, String> {
        self.source()?.research_folders()
    }

    pub fn technology_details(&self, token: &str, database_index: Option<u32>) -> Result<Option<TechnologyDetails>, String> {
        self.source()?.technology_details(token, database_index)
    }

    pub fn recorded_stack(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.source().ok()?.recorded_stack()
    }

    pub fn hold_caches(&self) {
        if let Ok(source) = self.source() {
            source.hold_caches();
        }
    }

    pub fn has_caches(&self) -> bool {
        self.pictures_has_caches.as_ref().is_some_and(|check| check())
            || self.source().is_ok_and(DefinitionSource::has_caches)
    }

    pub fn has_sheddable_caches(&self) -> bool {
        self.source().is_ok_and(DefinitionSource::has_sheddable_caches)
    }

    pub fn release_caches(&self) {
        if let Some(release) = &self.pictures_release {
            release();
        }
        if let Ok(source) = self.source() {
            source.release_caches();
        }
    }

    pub fn doctrine_folders(&self) -> Result<Vec<String>, String> {
        self.source()?.doctrine_folders()
    }

    pub fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
        self.source()?.doctrine_folder(token)
    }

    pub fn doctrine_grand(&self, token: &str) -> Result<Option<DoctrineChoice>, String> {
        self.source()?.doctrine_grand(token)
    }

    pub fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
        self.source()?.doctrine_track_name_key(grand_token, track_ordinal)
    }

    pub fn doctrine_sub(&self, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
        self.source()?.doctrine_sub(token)
    }

    pub fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
        self.source()?.special_project(token, tag)
    }

    pub fn faction_goal_details(&self, goal: &str, lexicon: &mut Lexicon, tokens: &In<'_>) -> Result<Option<FactionGoalDetails>, String> {
        self.source()?.faction_goal_details(goal, &mut |name| lexicon.token_of(tokens, name))
    }

    pub fn faction_upgrade_name_key(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.faction_upgrade_name_key(token)
    }

    pub fn ability_name_key(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.ability_name_key(token)
    }

    pub fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
        self.source()?.faction_upgrade_group_name_key(token)
    }

    pub fn province_terrain(&self, province: u32) -> Result<Option<String>, String> {
        self.source()?.province_terrain(province)
    }

    pub fn factory_buildings(&self) -> Result<Vec<FactoryBuilding>, String> {
        self.source()?.factory_buildings()
    }

    pub fn agency_upgrades(&self) -> Result<Vec<AgencyUpgradeBranch>, String> {
        self.source()?.agency_upgrades()
    }

    pub fn leader_trait_values(&self) -> Result<Vec<LeaderTraitValues>, String> {
        self.source()?.leader_trait_values()
    }

    pub fn leader_skill_values(&self) -> Result<Vec<LeaderSkillValues>, String> {
        self.source()?.leader_skill_values()
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        match &self.backing {
            Backing::Unavailable(reason) => {
                hash.update(&[0]);
                hash.update(&(reason.len() as u64).to_le_bytes());
                hash.update(reason.as_bytes());
            }
            Backing::Source(source) => {
                hash.update(&[1]);
                source.digest(hash);
            }
        }
        if self.pictures.is_some() {
            hash.update(b"pictures chosen beside the source");
        }
    }
}

pub const LEXICON: Input = Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true };

#[derive(Default)]
pub struct Lexicon {
    spellings: Option<Result<game_model::lexicon::Spellings, String>>,
    seen_tokens: std::collections::HashSet<u32>,
}

impl Lexicon {
    pub fn hour(&mut self, tokens: &In<'_>) {
        if tokens.whole || tokens.moved || !tokens.complete() {
            self.spellings = None;
            self.seen_tokens.clear();
            return;
        }
        if tokens.quiet() {
            return;
        }
        if !tokens.deleted().is_empty() {
            self.spellings = None;
            self.seen_tokens.clear();
            return;
        }
        if let Some(Ok(map)) = &mut self.spellings {
            let literal_col = crate::fold::column(TableId::LexicalTokens, "literal");
            for (slot, key) in tokens.touched() {
                let Ok(token) = u32::try_from(key) else {
                    self.spellings = None;
                    self.seen_tokens.clear();
                    return;
                };
                if !self.seen_tokens.insert(token) {
                    self.spellings = None;
                    self.seen_tokens.clear();
                    return;
                }
                if let Some(literal) = tokens.text(literal_col, slot) {
                    match map.entry(literal.to_ascii_lowercase()) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            entry.insert(Ok(token));
                        }
                        std::collections::btree_map::Entry::Occupied(mut entry) => {
                            *entry.get_mut() = Err(format!(
                                "{} names several lexer tokens",
                                String::from_utf8_lossy(literal)
                            ));
                        }
                    }
                }
            }
        } else {
            self.spellings = None;
            self.seen_tokens.clear();
        }
    }

    pub fn forget(&mut self) {
        self.spellings = None;
        self.seen_tokens.clear();
    }

    pub fn spelling<'a>(&self, tokens: &In<'a>, token: u32) -> Result<Option<&'a str>, String> {
        if !tokens.complete() {
            return Err(refusal(tokens));
        }
        let Some(slot) = tokens.find(u128::from(token)) else { return Ok(None) };
        match tokens.text(crate::fold::column(TableId::LexicalTokens, "literal"), slot) {
            None | Some([]) => Ok(None),
            Some(text) => std::str::from_utf8(text).map(Some).map_err(|_| "This name could not be read from the recording".to_owned()),
        }
    }

    pub fn fixed(&self, tokens: &In<'_>, token: FixedToken) -> Result<u32, String> {
        let spelling = self.spelling(tokens, token.id())?.ok_or(token.unproven())?;
        token.verify(spelling.as_bytes())?;
        Ok(token.id())
    }

    pub fn fixed_all(&self, tokens: &In<'_>, rows: &[FixedToken]) -> Result<(), String> {
        rows.iter().try_for_each(|&row| self.fixed(tokens, row).map(drop))
    }

    pub fn token_of(&mut self, tokens: &In<'_>, name: &[u8]) -> Result<Option<u32>, String> {
        let seen = &mut self.seen_tokens;
        let spellings = self.spellings.get_or_insert_with(|| {
            if !tokens.complete() {
                return Err(refusal(tokens));
            }
            let literal = crate::fold::column(TableId::LexicalTokens, "literal");
            let rows = tokens.rows();
            seen.clear();
            seen.reserve(rows.len());
            Ok(game_model::lexicon::spellings(rows.iter().filter_map(|&(slot, key)| {
                let token = u32::try_from(key).ok()?;
                seen.insert(token);
                Some((token, tokens.text(literal, slot)?))
            })))
        });
        match spellings {
            Ok(spellings) => game_model::lexicon::token_of(spellings, name),
            Err(why) => Err(why.clone()),
        }
    }
}

fn refusal(tokens: &In<'_>) -> String {
    tokens.refused("Names are").to_string()
}

const STATE_NAME_NOT_TEXT: &str = "The state's recorded name is not text";

fn partial_state_name(state: u32, why: &str) -> widget_data::TextValue {
    match widget_data::Text::new(format!("State {state}")) {
        Ok(text) => widget_data::TextValue::Partial {
            text,
            reason: crate::rows::reason(why),
            bound: widget_data::Bound::Partial,
        },
        Err(_) => widget_data::TextValue::NotRecorded(crate::rows::reason(why)),
    }
}

pub fn state_template_name(state: u32, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
    match definitions.state(state) {
        Ok(Some(def)) => match def.name_key {
            Ok(key) => match names.text(&key) {
                widget_data::TextValue::Known(text) => widget_data::TextValue::Known(text),
                widget_data::TextValue::Partial { reason, .. }
                | widget_data::TextValue::NotRecorded(reason)
                | widget_data::TextValue::NotApplicable(reason)
                | widget_data::TextValue::Pending(reason) => partial_state_name(state, reason.as_str()),
            },
            Err(why) => partial_state_name(state, &why),
        },
        Ok(None) => partial_state_name(state, "This state is not in the recording's game content"),
        Err(why) => partial_state_name(state, &why),
    }
}

pub fn state_name(state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
    match [custom, owner].into_iter().flatten().find(|name| !name.is_empty()) {
        Some(name) => std::str::from_utf8(name)
            .ok()
            .and_then(|name| widget_data::Text::new(name).ok())
            .map_or_else(|| partial_state_name(state, STATE_NAME_NOT_TEXT), widget_data::TextValue::Known),
        None => state_template_name(state, names, definitions),
    }
}

const PROVINCE_NAME_NOT_TEXT: &str = "The province's recorded name is not text";

fn partial_place(shown: String, why: &str) -> widget_data::TextValue {
    match widget_data::Text::new(shown) {
        Ok(text) => widget_data::TextValue::Partial {
            text,
            reason: crate::rows::reason(why),
            bound: widget_data::Bound::Partial,
        },
        Err(_) => widget_data::TextValue::NotRecorded(crate::rows::reason(why)),
    }
}

pub fn province_region_name(province: u32, names: &crate::Names, definitions: &Definitions) -> Result<String, String> {
    let region_id = match definitions.province_strategic_region(province)? {
        Some(id) => id,
        None => return Err("This province is not in the recording's game content".to_owned()),
    };
    let Some(region) = definitions.strategic_region(region_id)? else {
        return Err("This province's strategic region is not in the recording's game content".to_owned());
    };
    if region.name_key.is_empty() {
        return Err(format!("Strategic region {region_id} has no name key in the recording's content"));
    }
    match names.text(&region.name_key) {
        widget_data::TextValue::Known(text) => Ok(text.as_str().to_owned()),
        widget_data::TextValue::Partial { reason, .. }
        | widget_data::TextValue::NotRecorded(reason)
        | widget_data::TextValue::NotApplicable(reason)
        | widget_data::TextValue::Pending(reason) => Err(reason.as_str().to_owned()),
    }
}

pub fn sea_zone_name(province: u32, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
    match province_region_name(province, names, definitions) {
        Ok(name) => match widget_data::Text::new(name) {
            Ok(text) => widget_data::TextValue::Known(text),
            Err(_) => partial_place(format!("Sea zone {province}"), "The strategic region's localised name is blank"),
        },
        Err(why) => partial_place(format!("Sea zone {province}"), &why),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProvinceNameQuery<'a> {
    pub province: u32,
    pub rename: Option<&'a [u8]>,
    pub vp_tag: Option<&'a str>,
    pub state: Option<u32>,
    pub state_custom: Option<&'a [u8]>,
    pub state_owner: Option<&'a [u8]>,
    pub provinces_refusal: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceQuery {
    pub province: u32,
    pub rename: Option<Vec<u8>>,
    pub vp_tag: Option<String>,
    pub state: Option<u32>,
    pub state_custom: Option<Vec<u8>>,
    pub state_owner: Option<Vec<u8>>,
    pub provinces_refusal: Option<String>,
}

const KEY_NONE: u8 = 0;

fn bytes_key(bytes: Option<&[u8]>) -> crate::keyed::NameKey {
    bytes.map_or(crate::keyed::NameKey::Code(KEY_NONE), |bytes| crate::keyed::NameKey::Bytes(bytes.into()))
}

fn text_key(text: Option<&str>) -> crate::keyed::NameKey {
    text.map_or(crate::keyed::NameKey::Code(KEY_NONE), |text| crate::keyed::NameKey::Recorded(Arc::from(text)))
}

fn kept_bytes(key: &crate::keyed::NameKey) -> Option<Option<Vec<u8>>> {
    match key {
        crate::keyed::NameKey::Code(KEY_NONE) => Some(None),
        crate::keyed::NameKey::Bytes(bytes) => Some(Some(bytes.to_vec())),
        _ => None,
    }
}

fn kept_text(key: &crate::keyed::NameKey) -> Option<Option<String>> {
    match key {
        crate::keyed::NameKey::Code(KEY_NONE) => Some(None),
        crate::keyed::NameKey::Recorded(text) => Some(Some(text.to_string())),
        _ => None,
    }
}

impl PlaceQuery {
    pub fn name(&self, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
        province_name(
            ProvinceNameQuery {
                province: self.province,
                rename: self.rename.as_deref(),
                vp_tag: self.vp_tag.as_deref(),
                state: self.state,
                state_custom: self.state_custom.as_deref(),
                state_owner: self.state_owner.as_deref(),
                provinces_refusal: self.provinces_refusal.as_deref(),
            },
            names,
            definitions,
        )
    }

    pub fn key(&self) -> crate::keyed::NameKey {
        use crate::keyed::NameKey;
        NameKey::List(vec![
            NameKey::Id(u64::from(self.province)),
            bytes_key(self.rename.as_deref()),
            text_key(self.vp_tag.as_deref()),
            self.state.map_or(NameKey::Code(KEY_NONE), |state| NameKey::Id(u64::from(state))),
            bytes_key(self.state_custom.as_deref()),
            bytes_key(self.state_owner.as_deref()),
            text_key(self.provinces_refusal.as_deref()),
        ])
    }

    pub fn of_key(key: &crate::keyed::NameKey) -> Option<PlaceQuery> {
        use crate::keyed::NameKey;
        let [NameKey::Id(province), rename, vp_tag, state, custom, owner, refusal] = key.list() else { return None };
        let state = match state {
            NameKey::Code(KEY_NONE) => None,
            NameKey::Id(state) => Some(u32::try_from(*state).ok()?),
            _ => return None,
        };
        Some(PlaceQuery {
            province: u32::try_from(*province).ok()?,
            rename: kept_bytes(rename)?,
            vp_tag: kept_text(vp_tag)?,
            state,
            state_custom: kept_bytes(custom)?,
            state_owner: kept_bytes(owner)?,
            provinces_refusal: kept_text(refusal)?,
        })
    }
}

pub fn province_name(query: ProvinceNameQuery<'_>, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
    let province = query.province;
    if let Some(raw) = query.rename.filter(|raw| !raw.is_empty()) {
        let Ok(raw_text) = std::str::from_utf8(raw) else {
            return partial_place(format!("Province {province}"), PROVINCE_NAME_NOT_TEXT);
        };
        return match names.get(raw_text) {
            Ok(Some(localised)) => match widget_data::Text::new(localised) {
                Ok(text) => widget_data::TextValue::Known(text),
                Err(_) => partial_place(format!("Province {province}"), PROVINCE_NAME_NOT_TEXT),
            },
            Ok(None) => match widget_data::Text::new(raw_text) {
                Ok(text) => widget_data::TextValue::Known(text),
                Err(_) => partial_place(format!("Province {province}"), PROVINCE_NAME_NOT_TEXT),
            },
            Err(why) => partial_place(raw_text.to_owned(), &why),
        };
    }

    let mut vp_err: Option<String> = None;
    let keys = game_model::place_names::victory_point_keys(province, query.vp_tag.filter(|t| !t.is_empty()));
    let generic = keys.len() - 1;
    for (at, key) in keys.iter().enumerate() {
        if at < generic && !names.holds(key) {
            continue;
        }
        match names.get(key) {
            Ok(Some(localised)) => {
                if let Ok(text) = widget_data::Text::new(localised) {
                    return widget_data::TextValue::Known(text);
                }
            }
            Ok(None) => {}
            Err(why) => {
                vp_err = Some(why);
                break;
            }
        }
    }

    let mut state_lookup_err: Option<String> = None;
    let state_id = match query.state.filter(|&s| s != 0) {
        Some(id) => Some(id),
        None => match definitions.province_state(province) {
            Ok(id) => id.filter(|&s| s != 0),
            Err(why) => {
                state_lookup_err = Some(why);
                None
            }
        },
    };
    if let Some(state_id) = state_id {
        return match state_name(state_id, query.state_custom, query.state_owner, names, definitions) {
            widget_data::TextValue::Known(text) => match vp_err {
                Some(why) => widget_data::TextValue::Partial {
                    text,
                    reason: crate::rows::reason(&why),
                    bound: widget_data::Bound::Partial,
                },
                None => widget_data::TextValue::Known(text),
            },
            widget_data::TextValue::Partial { reason, .. }
            | widget_data::TextValue::NotRecorded(reason)
            | widget_data::TextValue::NotApplicable(reason)
            | widget_data::TextValue::Pending(reason) => partial_place(format!("Province {province}"), reason.as_str()),
        };
    }

    match province_region_name(province, names, definitions) {
        Ok(name) => match widget_data::Text::new(name) {
            Ok(text) => match vp_err {
                Some(why) => widget_data::TextValue::Partial {
                    text,
                    reason: crate::rows::reason(&why),
                    bound: widget_data::Bound::Partial,
                },
                None => widget_data::TextValue::Known(text),
            },
            Err(_) => partial_place(format!("Province {province}"), "The strategic region's localised name is blank"),
        },
        Err(region_why) => {
            let why = query
                .provinces_refusal
                .map(str::to_owned)
                .or(vp_err)
                .or(state_lookup_err)
                .unwrap_or(region_why);
            partial_place(format!("Province {province}"), &why)
        }
    }
}

pub fn province_terrain_name(province: u32, names: &crate::Names, definitions: &Definitions) -> widget_data::TextValue {
    match definitions.province_terrain(province) {
        Ok(Some(category)) => names.text(&category),
        Ok(None) => widget_data::TextValue::NotRecorded(crate::rows::reason(&format!("Province {province} is not in the content map definitions"))),
        Err(why) => widget_data::TextValue::NotRecorded(crate::rows::reason(&why)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::*;

    struct Stub {
        terrains: BTreeMap<String, Terrain>,
    }

    impl DefinitionSource for Stub {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
            Ok(self.terrains.get(&name.to_ascii_lowercase()).cloned())
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"stub");
        }
    }

    struct Started(Option<&'static str>);

    impl DefinitionSource for Started {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn define_text(&self, section: &str, name: &str) -> Result<String, String> {
            match (section, name, self.0) {
                ("NGame", "START_DATE", Some(text)) => Ok(text.to_owned()),
                _ => Err(format!("NDefines.{section}.{name} is not defined")),
            }
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"started");
        }
    }

    #[test]
    fn the_game_start_is_the_hour_ngame_start_date_names() {
        let started = |text: &'static str| Definitions::with_source(Arc::new(Started(Some(text)))).game_start();
        assert_eq!(started("1936.1.1.12"), Ok(60_759_371), "the vanilla start is the hour a campaign begins at");
        assert_eq!(started("1939.8.14"), game_model::calendar::engine_hour(game_model::calendar::GameDate { year: 1939, month: 8, day: 14, hour: 1 }).ok_or_else(String::new), "a date without an hour is its first hour");
        assert!(started("soon").is_err_and(|why| why.contains("start date")), "a define that is not a date is refused by name");
        assert!(Definitions::with_source(Arc::new(Started(None))).game_start().is_err(), "an unknown start is not guessed");
    }

    #[test]
    fn naval_terrain_minimum_uses_named_terrain_then_ocean_then_refuses_by_name() {
        let with_ocean = Definitions::with_source(Arc::new(Stub {
            terrains: BTreeMap::from([
                ("zz_shoals".to_owned(), Terrain { minimum_seazone_dominance: 25_000 }),
                ("ocean".to_owned(), Terrain { minimum_seazone_dominance: 100_000 }),
            ]),
        }));
        assert_eq!(with_ocean.naval_terrain_minimum(Some("ZZ_SHOALS")), Ok(25_000));
        assert_eq!(with_ocean.naval_terrain_minimum(Some("zz_unknown")), Ok(100_000));
        assert_eq!(with_ocean.naval_terrain_minimum(None), Ok(100_000));

        let without_ocean = Definitions::with_source(Arc::new(Stub {
            terrains: BTreeMap::from([("zz_shoals".to_owned(), Terrain { minimum_seazone_dominance: 25_000 })]),
        }));
        assert_eq!(without_ocean.naval_terrain_minimum(Some("zz_shoals")), Ok(25_000));
        let err = without_ocean.naval_terrain_minimum(None).unwrap_err();
        assert!(err.contains("naval terrain is not in"), "{err}");

        let unopened = Definitions::default();
        assert!(unopened.strategic_region(1).unwrap_err().contains("was not read"));
        assert!(unopened.define_i32("NOperatives", "ZZ_ABSENT").unwrap_err().contains("was not read"));
        assert!(unopened.ideology("zz_solar").unwrap_err().contains("was not read"));
        assert!(unopened.power_balance("zz_bop").unwrap_err().contains("was not read"));
        assert!(unopened.sub_unit("zz_unit").unwrap_err().contains("was not read"));
        assert!(unopened.equipment_archetype("zz_eq").unwrap_err().contains("was not read"));
        assert!(unopened.air_archetype_order("zz_air").unwrap_err().contains("was not read"));
        assert!(unopened.equipment_type_icon("zz_eq", None).unwrap_err().contains("was not read"));
        assert!(unopened.gui_button_tooltip("zz_win", "zz_btn").unwrap_err().contains("was not read"));
        assert!(unopened.leader_trait_name_key("zz_trait", "ZZA").unwrap_err().contains("was not read"));
        assert!(unopened.decision_name_key("zz_dec", "ZZA", "", "").unwrap_err().contains("was not read"));
        assert!(unopened.faction_goal_icon("zz_goal").unwrap_err().contains("was not read"));
        assert!(unopened.gui_icon_sprite("zz_win", "zz_icon").unwrap_err().contains("was not read"));
        assert!(unopened.leader_trait_required("zz_trait").unwrap_err().contains("was not read"));
        assert!(unopened.country_name_with(&[NamingLook { tag: "ZZA".into(), ..NamingLook::default() }], "_ADJ").unwrap_err().contains("was not read"));
        assert!(unopened.war_goal_name_prefix("zz_claim").unwrap_err().contains("was not read"));
        assert!(unopened.event("zz.1").unwrap_err().contains("was not read"));
        assert!(unopened.decision_icon("zz_dec").unwrap_err().contains("was not read"));
        assert!(unopened.division_name_group(b"ZZ_GROUP", 1, true).unwrap_err().contains("was not read"));
        assert!(unopened.medal(1, "zz_medal").unwrap_err().contains("was not read"));
        assert!(unopened.define_fixed5_array("NMilitary", "UNIT_EXP_LEVELS").unwrap_err().contains("was not read"));
        assert!(unopened.province_strategic_region(1).unwrap_err().contains("was not read"));
        assert!(unopened.province_state(1).unwrap_err().contains("was not read"));
        assert!(unopened.focus_details("zz_focus", false, None).unwrap_err().contains("was not read"));
        assert!(unopened.idea_categories().unwrap_err().contains("was not read"));
        assert!(unopened.idea_category_info("zz_cat").unwrap_err().contains("was not read"));
        assert!(unopened.idea_icon("zz_idea", None, None).unwrap_err().contains("was not read"));
        assert!(unopened.idea_description_key("zz_idea").unwrap_err().contains("was not read"));
        assert!(unopened.character_info("zz_char").unwrap_err().contains("was not read"));
        assert!(unopened.advisor_character("zz_adv").unwrap_err().contains("was not read"));
        assert!(unopened.research_folders().unwrap_err().contains("was not read"));
        assert!(unopened.technology_details("zz_tech", None).unwrap_err().contains("was not read"));
        assert!(unopened.doctrine_folders().unwrap_err().contains("was not read"));
        assert!(unopened.doctrine_folder("zz_folder").unwrap_err().contains("was not read"));
        assert!(unopened.doctrine_grand("zz_grand").unwrap_err().contains("was not read"));
        assert!(unopened.doctrine_track_name_key("zz_grand", 0).unwrap_err().contains("was not read"));
        assert!(unopened.doctrine_sub("zz_sub").unwrap_err().contains("was not read"));
        assert!(unopened.special_project("zz_sp", None).unwrap_err().contains("was not read"));
        assert!(unopened.faction_upgrade_name_key("zz_upg").unwrap_err().contains("was not read"));
        assert!(unopened.faction_upgrade_group_name_key("zz_grp").unwrap_err().contains("was not read"));
    }

    #[test]
    fn event_and_decision_icon_definitions_delegate_through_source() {
        struct EventStub;
        impl DefinitionSource for EventStub {
            fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
            fn event(&self, token: &str) -> Result<Option<Event>, String> {
                match token {
                    "zz_ev.1" => Ok(Some(Event {
                        title_key: Ok(Some("zz_ev.1.t".to_owned())),
                        description_key: Ok(Some("zz_ev.1.d".to_owned())),
                        picture: Ok(Some("GFX_zz_ev_pic".to_owned())),
                        option_keys: vec![Ok(Some("zz_ev.1.a".to_owned())), Ok(None)],
                        hidden: false,
                    })),
                    "zz_ev.bad" => Err("event refused".to_owned()),
                    _ => Ok(None),
                }
            }
            fn decision_icon(&self, token: &str) -> Result<Option<String>, String> {
                match token {
                    "zz_dec" => Ok(Some("GFX_decision_zz_dec".to_owned())),
                    "zz_bad" => Err("icon refused".to_owned()),
                    _ => Ok(None),
                }
            }
            fn digest(&self, hash: &mut Hasher) {
                hash.update(b"event-stub");
            }
        }
        let defs = Definitions::with_source(Arc::new(EventStub));
        let ev = defs.event("zz_ev.1").unwrap().unwrap();
        assert_eq!(ev.title_key, Ok(Some("zz_ev.1.t".to_owned())));
        assert_eq!(ev.description_key, Ok(Some("zz_ev.1.d".to_owned())));
        assert_eq!(ev.picture, Ok(Some("GFX_zz_ev_pic".to_owned())));
        assert_eq!(ev.option_keys, vec![Ok(Some("zz_ev.1.a".to_owned())), Ok(None)]);
        assert_eq!(defs.event("zz_ev.9").unwrap(), None);
        assert_eq!(defs.event("zz_ev.bad").unwrap_err(), "event refused");
        assert_eq!(defs.decision_icon("zz_dec").unwrap().as_deref(), Some("GFX_decision_zz_dec"));
        assert_eq!(defs.decision_icon("zz_absent").unwrap(), None);
        assert_eq!(defs.decision_icon("zz_bad").unwrap_err(), "icon refused");
    }

    #[test]
    fn state_name_prefers_custom_then_owner_then_template_then_partial_id() {
        struct StateStub;
        impl DefinitionSource for StateStub {
            fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
            fn state(&self, id: u32) -> Result<Option<State>, String> {
                Ok(match id {
                    10 => Some(State { name_key: Ok("ZZ_STATE_TEN".to_owned()) }),
                    11 => Some(State { name_key: Ok("ZZ_UNLOCALISED".to_owned()) }),
                    12 => Some(State { name_key: Err("state key refused".to_owned()) }),
                    _ => None,
                })
            }
            fn digest(&self, hash: &mut Hasher) {
                hash.update(b"state-stub");
            }
        }
        let defs = Definitions::with_source(Arc::new(StateStub));
        let mut names = crate::Names::default();
        names.insert("ZZ_STATE_TEN", "Zed Valley");
        assert_eq!(state_name(10, Some(b"Custom Peak"), Some(b"Owner Vale"), &names, &defs), widget_data::TextValue::Known(widget_data::Text::new("Custom Peak").unwrap()));
        assert_eq!(state_name(10, Some(b""), Some(b"Owner Vale"), &names, &defs), widget_data::TextValue::Known(widget_data::Text::new("Owner Vale").unwrap()));
        assert_eq!(state_name(10, None, None, &names, &defs), widget_data::TextValue::Known(widget_data::Text::new("Zed Valley").unwrap()));
        assert!(matches!(state_name(10, Some(b"\xff"), None, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "State 10" && reason.as_str().contains("not text")));
        assert_eq!(state_name(11, None, None, &names, &defs), widget_data::TextValue::Known(widget_data::Text::new("ZZ_UNLOCALISED").unwrap()), "a state whose name key has no entry is shown by the key, as the game shows it");
        assert_eq!(state_name(11, None, None, &crate::Names::default(), &defs), widget_data::TextValue::Known(widget_data::Text::new("ZZ_UNLOCALISED").unwrap()), "with no localisation recorded the raw key is shown, as everywhere");
        assert!(matches!(state_name(12, None, None, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "State 12" && reason.as_str().contains("state key refused")));
        assert!(matches!(state_name(99, None, None, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "State 99" && reason.as_str().contains("game content")));
        assert!(matches!(state_template_name(10, &names, &Definitions::default()), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "State 10" && reason.as_str().contains("was not read")));
    }

    #[test]
    fn province_and_sea_zone_names_follow_recorded_renames_victory_points_states_and_regions() {
        struct PlaceStub;
        impl DefinitionSource for PlaceStub {
            fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
            fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
                Ok(match id {
                    1 => Some(StrategicRegion { name_key: "ZZ_SEA_ONE".to_owned(), sea: Ok(true), naval_terrain: None }),
                    2 => Some(StrategicRegion { name_key: "ZZ_SEA_UNLOC".to_owned(), sea: Ok(true), naval_terrain: None }),
                    _ => None,
                })
            }
            fn state(&self, id: u32) -> Result<Option<State>, String> {
                Ok(match id {
                    10 => Some(State { name_key: Ok("ZZ_STATE_TEN".to_owned()) }),
                    _ => None,
                })
            }
            fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
                match province {
                    30 => Ok(Some(1)),
                    31 => Ok(Some(2)),
                    32 => Err("Province 32 belongs to multiple content strategic regions".to_owned()),
                    _ => Ok(None),
                }
            }
            fn province_state(&self, province: u32) -> Result<Option<u32>, String> {
                Ok((province == 20).then_some(10))
            }
            fn digest(&self, hash: &mut Hasher) {
                hash.update(b"place-stub");
            }
        }
        let defs = Definitions::with_source(Arc::new(PlaceStub));
        let mut names = crate::Names::default();
        names.insert("ZZ_RENAME_KEY", "Renamed Bastion");
        names.insert("KQA_VICTORY_POINTS_15", "Korr Citadel");
        names.insert("VICTORY_POINTS_15", "Plain Citadel");
        names.insert("VICTORY_POINTS_16", "Open Harbour");
        names.insert("ZZ_STATE_TEN", "Zed Valley");
        names.insert("ZZ_SEA_ONE", "Solvik Sound");

        let known = |s: &str| widget_data::TextValue::Known(widget_data::Text::new(s).unwrap());
        assert_eq!(province_name(ProvinceNameQuery { province: 15, rename: Some(b"ZZ_RENAME_KEY"), vp_tag: Some("KQA"), ..Default::default() }, &names, &defs), known("Renamed Bastion"));
        assert_eq!(province_name(ProvinceNameQuery { province: 15, rename: Some(b"Literal Crossing"), ..Default::default() }, &names, &defs), known("Literal Crossing"));
        assert!(matches!(province_name(ProvinceNameQuery { province: 15, rename: Some(b"\xff"), ..Default::default() }, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "Province 15" && reason.as_str().contains("not text")));
        assert_eq!(province_name(ProvinceNameQuery { province: 15, vp_tag: Some("KQA"), ..Default::default() }, &names, &defs), known("Korr Citadel"));
        assert_eq!(province_name(ProvinceNameQuery { province: 15, vp_tag: Some("MNN"), ..Default::default() }, &names, &defs), known("Plain Citadel"));
        assert_eq!(province_name(ProvinceNameQuery { province: 16, ..Default::default() }, &names, &defs), known("Open Harbour"));
        assert_eq!(province_name(ProvinceNameQuery { province: 20, ..Default::default() }, &names, &defs), known("Zed Valley"));
        assert_eq!(province_name(ProvinceNameQuery { province: 20, state: Some(10), state_custom: Some(b"Custom Vale"), ..Default::default() }, &names, &defs), known("Custom Vale"));
        assert_eq!(province_name(ProvinceNameQuery { province: 30, ..Default::default() }, &names, &defs), known("Solvik Sound"));
        assert!(matches!(province_name(ProvinceNameQuery { province: 99, ..Default::default() }, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "Province 99" && reason.as_str().contains("game content")));

        assert_eq!(sea_zone_name(30, &names, &defs), known("Solvik Sound"));
        assert_eq!(sea_zone_name(31, &names, &defs), known("ZZ_SEA_UNLOC"), "a sea zone whose region name key has no entry is shown by the key, as the game shows it");
        assert_eq!(sea_zone_name(31, &crate::Names::default(), &defs), known("ZZ_SEA_UNLOC"), "with no localisation recorded the raw key is shown, as everywhere");
        assert!(matches!(sea_zone_name(32, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "Sea zone 32" && reason.as_str().contains("multiple")));
        assert!(matches!(sea_zone_name(99, &names, &defs), widget_data::TextValue::Partial { text, reason, .. } if text.as_str() == "Sea zone 99" && reason.as_str().contains("game content")));
    }
}
