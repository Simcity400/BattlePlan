
use std::time::Duration;
use std::time::Instant;
use viewer_unit_reads::naval_dominance_sources::RegionalDominanceSourcesMap as NavySources;

pub type NavySourcesOf = Arc<dyn Fn(&replay_frame::frame::DecodedFrame, u32, u32) -> NavySources + Send + Sync>;
pub(crate) type BattleTitleSource = Arc<dyn Fn(replay_data::BranchId, replay_data::Hour, Selection) -> Result<Option<String>, String> + Send + Sync>;

pub type RuleRelations = Arc<
    dyn Fn(
            &replay_frame::frame::DecodedFrame,
            &content_reader_map::adjacency_rules::AdjacencyRule,
            u32,
        ) -> Result<viewer_unit_reads::movement_reads::RuleReason, String>
        + Send
        + Sync,
>;
use viewer_engagements::engagement_history::CombatFlags;
use viewer_engagements::engagement_history::History;
use viewer_native_gui::native_gui::lifecycle;
use viewer_native_gui::native_gui::pointer::Input;
use viewer_native_gui::native_text::RESOLVED_FLAG;
use viewer_foundation::perspective::Choice;
use viewer_foundation::perspective::cached_vision;
use viewer_native_gui::sprites::gui_layer;
use viewer_foundation::visibility::FogContent;
use viewer_foundation::visibility::Relations;
use viewer_native_gui::tooltip_state::HoverState;
use viewer_native_gui::tooltip_state::TooltipDefines;
use viewer_native_gui::tooltip_state::{Explicit, TooltipPosition};
mod air_menu;
mod assets;
pub(crate) mod availability;
mod battle_name;
pub use battle_name::NavalBattleNames;
pub(crate) mod binding;
mod border_marker;
mod commander_tooltips;
pub mod confirmation;
mod content;
mod defines;
pub(crate) mod details;
mod division_icons;
mod division_tooltips;
pub mod find_view;
pub mod focus;
mod fixed;
mod gui;
mod gui_resources;
mod hq;
mod keyed;
pub(crate) mod land_details;
pub mod land_marker_tooltips;
mod land_terrain;
pub mod minimap;
pub mod modifier_text;
mod naval_air_groups;
mod naval_air_tooltips;
mod naval_anti_air;
mod naval_details;
mod naval_environment;
pub mod naval_hovers;
mod naval_escape;
pub mod naval_labels;
pub mod naval_marker_tooltips;
mod naval_positioning;
mod naval_region_view;
mod naval_results;
mod naval_screening;
mod naval_ship_tooltips;
mod naval_summary_tooltips;
mod naval_surface_detection;
pub(crate) mod naval_terrain;
mod naval_trees;
mod naval_variants;
pub mod picker;
pub mod stack;
mod presentation;
mod state_view;
mod tactics;
mod template_icons;
pub mod terrain_mode;
mod tooltips;
pub use content::{Content, Occupation};
pub use division_tooltips::division_panel;

pub use assets::Assets;
pub use assets::CombatContent;
pub use assets::PreloadedCombat;
use binding::Bindings;
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_engagements::combat_selection::Selection;
use viewer_runtime::geometry::contains;
use self::content::Content as StaticContent;
use viewer_native_gui::sprites::Batch;
use viewer_counter_products::map::province_tooltips::air_region::{RosterHistory, Sampler};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selector {
    Id(u64),
    Province(u32),
    AirRegion(u32),
    State(u32),
    NavalRegion(u32),
}

impl Selector {
    pub fn direct(self) -> Option<Selection> {
        match self {
            Self::AirRegion(region) => Some(Selection::AirRegion(region)),
            Self::State(province) => Some(Selection::State(province)),
            Self::NavalRegion(region) => Some(Selection::NavalRegion(region)),
            Self::Id(_) | Self::Province(_) => None,
        }
    }

    pub fn resolve(self, frame: &replay_frame::frame::DecodedFrame) -> io::Result<Selection> {
        if let Some(selection) = self.direct() {
            return Ok(selection);
        }
        use replay_data::rows::tables;
        use viewer_foundation::tables::rows;
        let mut matches = Vec::new();
        for row in rows::<tables::LandCombats>(frame)?.rows() {
            if match self {
                Self::Id(id) => id == row.id,
                Self::Province(id) => id == row.province,
                Self::AirRegion(_) | Self::State(_) | Self::NavalRegion(_) => unreachable!(),
            } {
                matches.push(Selection::Land(row.id));
            }
        }
        for row in rows::<tables::NavalCombats>(frame)?.rows() {
            if match self {
                Self::Id(id) => id == row.id,
                Self::Province(id) => id == row.province,
                Self::AirRegion(_) | Self::State(_) | Self::NavalRegion(_) => unreachable!(),
            } {
                matches.push(Selection::Naval(row.id));
            }
        }
        if matches.is_empty() {
            let results = rows::<tables::NavalResults>(frame)?;
            let newest = results
                .rows()
                .iter()
                .filter(|row| {
                    row.result_hour <= frame.hour
                        && match self {
                            Self::Id(id) => id == row.id,
                            Self::Province(id) => id == row.province,
                            Self::AirRegion(_) | Self::State(_) | Self::NavalRegion(_) => unreachable!(),
                        }
                })
                .max_by_key(|row| (row.result_hour, row.id));
            if let Some(row) = newest {
                matches.push(Selection::NavalResult(row.id));
            }
        }
        match matches.as_slice() {
            [selection] => Ok(*selection),
            [] => Err(invalid(format!(
                "no recorded combat matches {self:?} at hour {}",
                frame.hour
            ))),
            _ => Err(invalid(format!(
                "{self:?} matches multiple combats; use --combat with the full combat handle"
            ))),
        }
    }
}

fn keep_list_order(next: &mut [(u64, Values)], shown: &[(u64, Values)]) {
    let members = |list: &[(u64, Values)]| {
        let mut units: Vec<u64> = list.iter().map(|(unit, _)| *unit).collect();
        units.sort_unstable();
        units
    };
    if members(next) != members(shown) {
        return;
    }
    let rank: BTreeMap<u64, usize> = shown
        .iter()
        .enumerate()
        .map(|(index, (unit, _))| (*unit, index))
        .collect();
    next.sort_by_key(|(unit, _)| rank[unit]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextScale(pub f32);

impl Default for TextScale {
    fn default() -> Self {
        Self(1.0)
    }
}

pub struct TooltipView {
    pub position: TooltipPosition,
    pub extent: [f32; 2],
    pub zoom: Option<viewer_native_gui::sprites::Zoom>,
}

impl TextScale {
    pub fn tooltip(self, position: TooltipPosition, extent: [f32; 2]) -> TooltipView {
        let Self(scale) = self;
        let at = |point: [f32; 2]| point.map(|value| value / scale);
        TooltipView {
            position: TooltipPosition {
                point: at(position.point),
                anchor: position.anchor.map(|anchor| match anchor {
                    Explicit::NavalWindow(rect) => Explicit::NavalWindow(rect.map(|value| value / scale)),
                    Explicit::At { at: point, below } => Explicit::At { at: at(point), below },
                }),
            },
            extent: at(extent),
            zoom: (scale != 1.0).then_some(viewer_native_gui::sprites::Zoom { pivot: [0.0; 2], scale, shift: [0.0; 2] }),
        }
    }
}

#[derive(Default)]
pub struct Window {
    air: air_menu::State,
    playing: bool,
    rule_relations: Option<RuleRelations>,
    navy_sources_of: Option<NavySourcesOf>,
    battle_title_source: Option<BattleTitleSource>,
    settled: bool,
    strict: bool,
    pub selection: Option<Selection>,
    pub offset: [f32; 2],
    opener: Option<[f32; 2]>,
    air_offset: [f32; 2],
    pub dragging: bool,
    pub tactics_open: bool,
    result_details_open: bool,
    tactics_position: Option<[f32; 2]>,
    dragging_tactics: bool,
    hover: HoverState,
    tooltip_from_map: bool,
    cached: Option<Cached>,
    bindings_dirty: bool,
    settings: u64,
    opened: u64,
    asked: Option<Family>,
    loading: bool,
    loading_art: bool,
    pending: std::collections::VecDeque<Product>,
    closed: Option<String>,
    retired: Vec<Box<dyn Send>>,
    gui: gui::Windows,
    gui_time: Option<f32>,
    refused: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
struct Scope {
    branch: replay_data::BranchId,
    hour: i32,
    selection: Selection,
    perspective: Choice,
    viewer: u32,
    playing: bool,
    nato: bool,
}

impl Scope {
    fn matches_request(
        &self,
        branch: replay_data::BranchId,
        hour: i32,
        selection: Selection,
        perspective: &Choice,
        playing: bool,
        nato: bool,
    ) -> bool {
        self.branch == branch
            && self.hour == hour
            && self.selection == selection
            && self.perspective == *perspective
            && self.playing == playing
            && self.nato == nato
    }

    fn holds_at(&self, now: &Scope) -> bool {
        self.branch == now.branch
            && self.selection == now.selection
            && self.perspective == now.perspective
            && self.viewer == now.viewer
            && self.hour <= now.hour
    }

    fn result_ui_at(&self, now: &Scope) -> bool {
        self.branch == now.branch
            && self.selection == now.selection
            && self.perspective == now.perspective
            && self.viewer == now.viewer
            && self.hour <= now.hour
    }
}

type Contents = (Scope, Bindings);

struct Cached {
    at: Scope,
    covered: bool,
    contents: Option<Contents>,
    shown: bool,
    held: Option<String>,
    generation: u64,
    gui_assets: Option<gui_resources::GuiAssets>,
    of: Option<(Family, u64)>,
}

fn combat_flags(
    frame: &replay_frame::frame::DecodedFrame,
    ours: u32,
    engaged: Option<&History>,
) -> io::Result<CombatFlags> {
    use replay_data::rows::tables;
    use viewer_foundation::tables::rows;
    let links: BTreeMap<u32, u32> = rows::<tables::CountryLinks>(frame)?
        .rows()
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect();
    let relations = Relations::read(frame, &links);
    CombatFlags::read(
        frame,
        ours,
        &links,
        relations.as_ref().map_err(|reason| *reason),
        engaged,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Update {
    Close,
    Refresh(bool),
    Hold {
        combat: u64,
        undecided: Option<&'static str>,
    },
}

fn update(selection: Selection, flags: &CombatFlags) -> Update {
    use viewer_engagements::engaged::Engaged;
    let flag = |flags: &BTreeMap<u64, Engaged>, id| flags.get(&id).copied();
    match selection {
        Selection::Land(id) => Update::Refresh(flag(&flags.land, id) != Some(Engaged::No)),
        Selection::Naval(combat) => {
            let undecided = match flag(&flags.naval, combat) {
                Some(Engaged::Yes) => return Update::Refresh(true),
                Some(Engaged::No) => return Update::Close,
                Some(Engaged::Ambiguous(cause)) => Some(cause.reason()),
                Some(Engaged::Unknown) => Some("its engaged flag is unknown"),
                None => Some("it is absent"),
            };
            Update::Hold { combat, undecided }
        }
        Selection::NavalResult(_) => Update::Refresh(true),
        Selection::AirRegion(_) | Selection::State(_) | Selection::NavalRegion(_) => Update::Refresh(true),
    }
}

fn land_engagement_warning(selection: Selection, hour: replay_data::Hour, flags: &CombatFlags) -> Option<String> {
    use viewer_engagements::engaged::Engaged;
    let Selection::Land(combat) = selection else { return None };
    let reason = match flags.land.get(&combat)? {
        Engaged::Unknown => "its engaged flag is unknown",
        Engaged::Ambiguous(cause) => cause.reason(),
        Engaged::Yes | Engaged::No => return None,
    };
    Some(format!("Land combat {combat}: at hour {hour} {reason}."))
}

fn hold(
    previous: Option<Contents>,
    now: &Scope,
    combat: u64,
    undecided: Option<&'static str>,
) -> Option<(Option<Contents>, Option<String>)> {
    let contents = previous.filter(|(read, _)| read.holds_at(now));
    if contents.is_none() && undecided.is_none() {
        return None;
    }
    let note = undecided.map(|reason| match &contents {
        Some((read, _)) => format!(
            "Naval combat {combat}: at hour {} {reason}; the window keeps the contents it last \
             refreshed while engaged, at hour {}.",
            now.hour, read.hour
        ),
        None => format!(
            "Naval combat {combat}: at hour {} {reason}; the window opens only while the combat \
             is engaged, so it shows nothing.",
            now.hour
        ),
    });
    Some((contents, note))
}

pub(crate) type HoverHit<'a> = (&'a str, Option<&'a str>, [f32; 4], Option<u32>);

impl Window {
    pub fn set_modifiers(&mut self, shift: bool, control: bool) {
        self.air.shift = shift;
        self.air.control = control;
    }
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    pub fn set_text(&mut self, text: TextScale) {
        self.gui.set_text(text);
    }

    pub fn set_strict(&mut self, strict: bool) {
        self.strict = strict;
    }

    pub fn set_settled(&mut self, settled: bool) {
        self.settled = settled;
    }

    pub fn take_inputs(&mut self) -> impl Send + 'static {
        (self.rule_relations.take(), self.navy_sources_of.take(), self.battle_title_source.take())
    }


    fn kept(&mut self) -> (Option<RuleRelations>, Option<NavySourcesOf>, bool, bool) {
        (self.rule_relations.take(), self.navy_sources_of.take(), self.settled, self.strict)
    }

    pub fn is_open(&self) -> bool {
        self.selection.is_some()
    }

    pub fn loading_art(&self) -> bool {
        self.selection.is_some() && self.loading_art
    }

    pub fn loading_title(&self) -> bool {
        self.selection.is_some() && self.cached.as_ref().filter(|cached| cached.shown).and_then(|cached| cached.contents.as_ref()).is_some_and(|(_, bindings)| bindings.pending_title.is_some())
    }

    pub fn is_loading(&self) -> bool {
        self.selection.is_some() && self.loading
    }

    pub fn not_shown(&self) -> Option<String> {
        let Some(selection) = self.selection else {
            return Some(self.closed.clone().unwrap_or_else(|| "the window is closed".into()));
        };
        if self.showing() {
            return None;
        }
        let cached = self.cached.as_ref()?;
        Some(cached.held.clone().unwrap_or_else(|| format!("at hour {}, {selection:?}: the viewing country is not engaged in it, so the window is not shown", cached.at.hour)))
    }
    pub fn set_rule_relations(&mut self, relations: RuleRelations) {
        self.rule_relations = Some(relations);
    }

    pub fn set_navy_sources_of(&mut self, of: NavySourcesOf) {
        self.navy_sources_of = Some(of);
    }
    pub fn warnings(&self, artwork: &[String]) -> Vec<String> {
        let Some(cache) = self.cached.as_ref().filter(|_| self.selection.is_some() && !self.loading) else {
            return Vec::new();
        };
        let mut warnings: Vec<String> = cache.held.iter().cloned().collect();
        if let Some((_, bindings)) = &cache.contents {
            warnings.extend(bindings.warnings.iter().cloned());
            for (reason, &count) in bindings.refused() {
                warnings.push(match count {
                    1 => reason.clone(),
                    count => format!("{reason} ({count} times)"),
                });
            }
        }
        warnings.extend(artwork.iter().cloned());
        warnings.extend(
            self.refused
                .iter()
                .map(|(reason, count)| format!("{reason} ({count} times)")),
        );
        warnings
    }
    pub fn holding(&self) -> bool {
        self.showing() && self.gui.holding()
    }

    fn showing(&self) -> bool {
        !self.loading && self.cached.as_ref().is_some_and(|cached| cached.shown)
    }

    pub fn highlighted(&self) -> Option<&str> {
        self.showing().then(|| self.gui.highlighted()).flatten()
    }

    pub fn title(&self) -> Option<String> {
        self.cached.as_ref()?.contents.as_ref()?.1.title()
    }

    pub fn gui_active(&self) -> bool {
        self.showing() && self.gui.active()
    }
    pub fn open_at(&mut self, selection: Selection, opener: Option<[f32; 2]>) {
        self.open(selection);
        self.opener = opener;
    }

    pub fn open(&mut self, selection: Selection) {
        if matches!(self.selection, Some(Selection::AirRegion(_))) {
            self.air_offset = self.offset;
        }
        let air_offset = self.air_offset;
        let offset = if matches!(selection, Selection::AirRegion(_)) {
            air_offset
        } else {
            [0.; 2]
        };
        let opened = self.opened.wrapping_add(1);
        let retired = self.let_go();
        let (rule_relations, navy_sources_of, settled, strict) = self.kept();
        let mut air = std::mem::take(&mut self.air);
        air.initial_side = true;
        *self = Self {
            air,
            air_offset,
            offset,
            opened,
            retired,
            rule_relations,
            navy_sources_of,
            battle_title_source: self.battle_title_source.take(),
            settled,
            strict,
            selection: Some(selection),
            ..Self::default()
        };
    }
    pub fn close(&mut self) {
        if matches!(self.selection, Some(Selection::AirRegion(_))) {
            self.air_offset = self.offset;
        }
        let air_offset = self.air_offset;
        let retired = self.let_go();
        let (rule_relations, navy_sources_of, settled, strict) = self.kept();
        let air = std::mem::take(&mut self.air);
        *self = Self {
            air,
            air_offset,
            opened: self.opened,
            retired,
            rule_relations,
            navy_sources_of,
            battle_title_source: self.battle_title_source.take(),
            settled,
            strict,
            ..Self::default()
        };
    }

    fn let_go(&mut self) -> Vec<Box<dyn Send>> {
        let (cached, pending) = (self.cached.take(), self.take_pending());
        self.retire(cached);
        self.retire(pending);
        std::mem::take(&mut self.retired)
    }

    fn retire(&mut self, value: Option<impl Send + 'static>) {
        if let Some(value) = value {
            self.retired.push(Box::new(value));
        }
    }

    pub fn take_retired(&mut self) -> Option<impl Send + 'static> {
        (!self.retired.is_empty()).then(|| std::mem::take(&mut self.retired))
    }

    pub fn configure_air(&mut self, details: bool, range: usize, channels: u32) {
        self.air.details = details;
        self.air.range = range;
        self.air.channels = channels;
        self.dirty();
    }

    pub fn press(&mut self, drawn: &Drawn, key: &str) -> bool {
        let Some(target) = drawn.targets().into_iter().find(|target| target.key == key) else {
            return false;
        };
        self.click(drawn, &target.path, target.rect)
    }

    pub fn click(&mut self, drawn: &Drawn, path: &str, rect: [f32; 4]) -> bool {
        if matches!(self.selection, Some(Selection::AirRegion(_)))
            && let Some((_, action, _)) = drawn.air_controls.iter().find(|(at, _, _)| at == path)
        {
            self.air.click(action);
            self.dirty();
            return true;
        }
        if matches!(self.selection, Some(Selection::NavalResult(_)))
            && drawn.result_details_button == Some(rect)
        {
            let Some(cache) = self.cached.as_mut() else {
                return false;
            };
            let Some((_, bindings)) = cache.contents.as_mut() else {
                return false;
            };
            if bindings
                .values
                .get("open_details")
                .is_some_and(|widget| widget.enabled == Some(false))
            {
                return true;
            }
            self.result_details_open = !self.result_details_open;
            naval_results::show_details(&mut bindings.values, self.result_details_open);
            cache.generation = cache.generation.wrapping_add(1);
            return true;
        }
        if drawn.tactics_close == Some(rect) {
            self.tactics_open = false;
            return true;
        }
        if drawn.tactics_button == Some(rect) {
            self.tactics_open = !self.tactics_open;
            self.tactics_position = None;
            return true;
        }
        if drawn.close == Some(rect) || drawn.dismiss == Some(rect) {
            self.close();
            return true;
        }
        if let Some((_, target, direction)) =
            drawn.scroll_buttons.iter().find(|(at, _, _)| *at == rect)
        {
            self.scroll(target.clone(), *direction, false);
            return true;
        }
        false
    }
    pub fn start_drag(&mut self, drawn: Option<&Drawn>, point: Option<[f32; 2]>) {
        self.dragging = false;
        self.dragging_tactics = false;
        let (Some(drawn), Some(point)) = (drawn, point) else {
            return;
        };
        let title = |mut rect: [f32; 4]| {
            rect[3] = 35.0;
            contains(rect, point)
        };
        if drawn.tactics_rect.is_some_and(title) {
            self.dragging = true;
            self.dragging_tactics = true;
        } else if !drawn.tactics_rect.is_some_and(|rect| contains(rect, point)) && title(drawn.rect)
        {
            self.dragging = true;
        }
    }
    pub fn drag_by(&mut self, delta: [f32; 2]) {
        let target = if self.dragging_tactics {
            self.tactics_position.get_or_insert([0.0; 2])
        } else {
            &mut self.offset
        };
        for (position, movement) in target.iter_mut().zip(delta) {
            *position += movement;
        }
    }
    pub fn shift(&mut self, delta: [f32; 2]) {
        for position in std::iter::once(&mut self.offset).chain(self.tactics_position.as_mut()) {
            for (value, movement) in position.iter_mut().zip(delta) {
                *value += movement;
            }
        }
    }
    pub fn scroll(&mut self, target: ScrollTarget, direction: i32, wheel: bool) {
        self.gui.scroll(target, direction, wheel);
    }
    pub fn tooltip_whole(&self) -> bool {
        self.hover.whole()
    }

    pub fn tooltip_waits(&self) -> bool {
        self.hover.waits()
    }

    pub fn tooltip(
        &mut self,
        drawn: Option<&Drawn>,
        defines: Option<&TooltipDefines>,
        point: Option<[f32; 2]>,
        map: Option<HoverHit<'_>>,
        now: Instant,
    ) -> Option<(&str, TooltipPosition)> {
        let defines = defines?;
        let combat_hit = point.and_then(|point| {
            drawn?
                .tooltips
                .iter()
                .rev()
                .find(|hit| contains(hit.rect, point))
        });
        let hit = combat_hit
            .map(|hit| {
                (
                    hit.text.as_deref().unwrap_or_default(),
                    hit.description.as_deref(),
                    hit.shortcut.as_deref(),
                    hit.rect,
                    None,
                    match hit.anchor {
                        TooltipAnchor::NavalWindow => Some(Explicit::NavalWindow(
                            drawn.expect("combat hover has a drawn window").rect,
                        )),
                        TooltipAnchor::At { x, y, below } => Some(Explicit::At {
                            at: [x as f32, y as f32],
                            below,
                        }),
                        TooltipAnchor::Pointer | TooltipAnchor::Authored(_) => None,
                    },
                )
            })
            .or_else(|| {
                map.map(|(text, body, rect, province)| (text, body, None, rect, province, None))
            });
        self.hover
            .bind_province(hit.and_then(|(_, _, _, _, province, _)| province));
        if let Some((text, delayed, shortcut, _, _, window)) = hit
            && (!text.is_empty()
                || delayed.is_some_and(|text| !text.is_empty())
                || shortcut.is_some_and(|text| !text.is_empty()))
        {
            self.tooltip_from_map = combat_hit.is_none();
            self.hover.anchor = window.zip(point).map(|(window, point)| TooltipPosition {
                point,
                anchor: Some(window),
            });
        }
        let anchor = self.hover.anchor;
        self.hover
            .shown(
                hit.map(|(text, delayed, shortcut, rect, _, _)| (text, delayed, shortcut, rect)),
                point,
                now,
                defines.timing,
            )
            .map(|(text, point)| {
                (
                    text,
                    anchor.unwrap_or(TooltipPosition {
                        point,
                        anchor: None,
                    }),
                )
            })
    }
    pub fn tooltip_from_map(&self) -> bool {
        self.tooltip_from_map
    }

    pub fn tooltip_repaint_after(
        &self,
        defines: Option<&TooltipDefines>,
        now: Instant,
    ) -> Option<Duration> {
        self.hover.next_change(now, defines?.timing)
    }
    #[expect(clippy::too_many_arguments, reason = "the window's read inputs, each from another owner")]
    pub fn prepare(
        &mut self,
        document: &Arc<StaticContent>,
        rosters: &Arc<Sampler>,
        branch: replay_data::BranchId,
        hour: replay_data::Hour,
        frame: Result<Arc<replay_frame::frame::DecodedFrame>, String>,
        perspective: &Choice,
        engaged: Option<Arc<History>>,
        nato: bool,
    ) -> io::Result<Prepared> {
        let family = match self.want(branch, hour, perspective, engaged.as_deref(), nato) {
            Want::Closed => return Ok(Prepared::Closed),
            Want::Kept => return Ok(Prepared::Kept),
            Want::Read(family) => family,
        };
        self.asking_of(document, rosters, family).fresh(branch, hour, frame, engaged).map(|fresh| Prepared::Read(Box::new(fresh)))
    }

    pub fn asking(&mut self, document: &Arc<StaticContent>, rosters: &Arc<Sampler>, perspective: &Choice, nato: bool) -> Option<Asking> {
        let family = self.ask(perspective, nato)?;
        Some(self.asking_of(document, rosters, family))
    }

    fn ask(&mut self, perspective: &Choice, nato: bool) -> Option<Family> {
        let selection = self.selection?;
        let family = self.family(selection, perspective, nato);
        self.asked = Some(family.clone());
        Some(family)
    }

    pub fn offer(&mut self, made: Product) {
        let asked = self.asked.clone();
        let (kept, gone): (std::collections::VecDeque<Product>, std::collections::VecDeque<Product>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|held| held.seek == made.seek && held.hour != made.hour && asked.as_ref() == Some(&held.key.0));
        self.pending = kept;
        if !gone.is_empty() {
            self.retire(Some(gone));
        }
        let at = self.pending.partition_point(|held| held.hour < made.hour);
        self.pending.insert(at, made);
    }

    fn take_pending(&mut self) -> Option<std::collections::VecDeque<Product>> {
        (!self.pending.is_empty()).then(|| std::mem::take(&mut self.pending))
    }

    pub fn shown(&mut self, at: Option<OnScreen>) -> io::Result<Prepared> {
        if self.selection.is_none() {
            let pending = self.take_pending();
            self.retire(pending);
            return Ok(Prepared::Closed);
        }
        while let Some(made) = self.pending.pop_front() {
            let ours = self.asked.as_ref() == Some(&made.key.0);
            match at {
                Some(at) if ours && (made.branch, made.seek, made.hour) == (at.branch, at.seek, at.hour) => {
                    let of = Some((made.key.0, made.seek));
                    return made.fresh.map(|fresh| Prepared::Read(Box::new(Fresh { of, ..fresh })));
                }
                Some(at) if ours && (made.branch, made.seek) == (at.branch, at.seek) && made.hour > at.hour => {
                    self.pending.push_front(made);
                    break;
                }
                None if ours => {
                    self.pending.push_front(made);
                    break;
                }
                _ => self.retire(Some(made)),
            }
        }
        let holds = at.is_some_and(|at| {
            self.cached.as_ref().is_some_and(|cached| {
                (cached.at.branch, cached.at.hour) == (at.branch, at.hour)
                    && cached.of.as_ref().is_some_and(|(family, seek)| self.asked.as_ref() == Some(family) && *seek == at.seek)
            })
        });
        Ok(if holds { Prepared::Kept } else { Prepared::Loading })
    }

    fn want(&mut self, branch: replay_data::BranchId, hour: replay_data::Hour, perspective: &Choice, engaged: Option<&History>, nato: bool) -> Want {
        let Some(selection) = self.selection else {
            return Want::Closed;
        };
        let covered = engaged.is_some_and(|index| index.covers(branch, hour));
        if !self.bindings_dirty
            && self.cached.as_ref().is_some_and(|cached| {
                cached.covered == covered
                    && cached.at.matches_request(branch, hour, selection, perspective, self.playing, nato)
            })
        {
            return Want::Kept;
        }
        Want::Read(self.family(selection, perspective, nato))
    }

    fn family(&self, selection: Selection, perspective: &Choice, nato: bool) -> Family {
        Family { selection, perspective: perspective.clone(), playing: self.playing, nato, settings: self.settings, opened: self.opened }
    }

    fn asking_of(&self, document: &Arc<StaticContent>, rosters: &Arc<Sampler>, family: Family) -> Asking {
        Asking { content: Arc::clone(document), family, air: self.air_asking(rosters), details: self.result_details_open, rule_relations: self.rule_relations.clone(), navy_sources_of: self.navy_sources_of.clone(), battle_title_source: self.battle_title_source.clone(), strict: self.strict }
    }

    fn air_asking(&self, rosters: &Arc<Sampler>) -> AirAsking {
        AirAsking { state: self.air.clone(), rosters: Arc::clone(rosters) }
    }


    fn dirty(&mut self) {
        self.bindings_dirty = true;
        self.settings = self.settings.wrapping_add(1);
    }

    #[expect(clippy::too_many_arguments, reason = "the window's layout inputs, each from another owner")]
    pub fn draw(
        &mut self,
        document: &Arc<StaticContent>,
        prepared: Prepared,
        extent: [f32; 2],
        hovers: bool,
        time: f32,
        advance: bool,
        input: Option<Input>,
    ) -> io::Result<Option<Drawn>> {
        let Some(selection) = self.selection else {
            return Ok(None);
        };
        self.loading_art = false;
        if !self.take_in(document, prepared) || self.loading {
            return Ok(None);
        }
        let Some(cached) = self.cached.as_mut() else {
            return Ok(None);
        };
        let Some((at, bindings)) = cached.contents.as_mut().filter(|_| cached.shown) else {
            self.gui_time = None;
            self.refused.clear();
            return Ok(None);
        };
        if let Some(key) = bindings.pending_title {
            bind_title(bindings, key, at, self.battle_title_source.as_ref());
            if bindings.pending_title.is_none() { cached.generation = cached.generation.wrapping_add(1); }
        }
        let assets = document.assets.as_ref();
        let windows = document.window_cache.at(extent.map(|value| value as u32))?;
        let inventory = cached.gui_assets.as_mut().expect("refreshed with bindings");
        inventory.refresh_portraits(assets, time, document.lazy.version());
        let resources = gui_resources::GuiResources::new(
            assets,
            &windows,
            &document.localisation,
            &document.small_flags,
            &document.large_flags,
            inventory,
        )
        .with_physical_viewport(input.is_some().then(|| extent.map(|side| side as i32)));
        let tick = lifecycle::Tick {
            time,
            dt: self
                .gui_time
                .map_or(0.0, |previous| (time - previous).max(0.0)),
        };
        if advance {
            self.gui_time = Some(time);
        }
        let art_misses = assets.gui.window_art_misses();
        let drawn = self.gui.draw(
            &windows,
            &resources,
            bindings,
            cached.generation,
            selection,
            self.offset,
            self.opener,
            self.tactics_open,
            &mut self.tactics_position,
            extent,
            hovers,
            tick,
            advance,
            self.settled,
            input,
        );
        if art_misses != assets.gui.window_art_misses() {
            self.loading_art = true;
            return Ok(None);
        }
        let drawn = drawn?;
        self.refused.clone_from(&drawn.refused);
        Ok(Some(drawn))
    }

    pub fn take_in(&mut self, document: &Arc<StaticContent>, prepared: Prepared) -> bool {
        let Some(selection) = self.selection else {
            return false;
        };
        self.loading = matches!(prepared, Prepared::Loading);
        match prepared {
            Prepared::Closed => false,
            Prepared::Kept | Prepared::Loading => true,
            Prepared::Read(fresh) => self.keep(document, selection, *fresh),
        }
    }

    fn keep(&mut self, document: &Arc<StaticContent>, selection: Selection, fresh: Fresh) -> bool {
        let Fresh {
            air,
            now,
            covered,
            read,
            of,
        } = fresh;
        if let Some(air) = air {
            self.air.mission_groups = air.mission_groups;
            if let Some(enemy) = air.enemy {
                self.air.enemy = enemy;
                self.air.initial_side = false;
            }
        }
        if matches!(selection, Selection::NavalResult(_))
            && !self
                .cached
                .as_ref()
                .is_some_and(|cached| cached.at.result_ui_at(&now))
        {
            self.result_details_open = false;
            self.gui = gui::Windows::default();
            self.gui_time = None;
        }
        let cached = match read {
            Read::Close => {
                self.close();
                self.closed = Some(format!("at hour {}, {selection:?}: the viewing country is not engaged in it, so the window closes", now.hour));
                return false;
            }
            Read::Hold { combat, undecided } => {
                let (previous, gui_assets, generation) =
                    self.cached.take().map_or((None, None, 0), |cached| {
                        (cached.contents, cached.gui_assets, cached.generation)
                    });
                let (previous, gone) = match previous {
                    Some(contents) if contents.0.holds_at(&now) => (Some(contents), None),
                    gone => (None, gone),
                };
                self.retire(gone);
                let Some((contents, held)) = hold(previous, &now, combat, undecided) else {
                    self.retire(gui_assets);
                    self.close();
                    self.closed = Some(format!("at hour {}, {selection:?}: never engaged for the viewing country, so the window does not open", now.hour));
                    return false;
                };
                Cached {
                    at: now,
                    covered,
                    shown: false,
                    contents,
                    held,
                    generation,
                    gui_assets,
                    of,
                }
            }
            Read::Refresh {
                shown,
                mut bindings,
                mut gui_assets,
                details,
            } => {
                let generation = self
                    .cached
                    .as_ref()
                    .map_or(1, |cached| cached.generation.wrapping_add(1));
                if matches!(selection, Selection::NavalResult(_)) && details != self.result_details_open {
                    naval_results::show_details(&mut bindings.values, self.result_details_open);
                    gui_assets = gui_resources::GuiAssets::new(document.assets.as_ref(), &bindings);
                }
                if let Some((read, previous)) = self
                    .cached
                    .as_ref()
                    .and_then(|cached| cached.contents.as_ref())
                    && read.selection == selection
                {
                    for (next, shown) in bindings.entries.iter_mut().zip(&previous.entries) {
                        keep_list_order(next, shown);
                    }
                }
                Cached {
                    at: now.clone(),
                    covered,
                    contents: Some((now, bindings)),
                    shown,
                    held: None,
                    generation,
                    gui_assets: Some(gui_assets),
                    of,
                }
            }
        };
        let replaced = self.cached.replace(cached);
        self.retire(replaced);
        self.bindings_dirty = false;
        true
    }

    pub fn model(&self) -> Option<(replay_data::Hour, String)> {
        let cached = self.cached.as_ref()?;
        Some((
            cached.at.hour,
            format!(
                "shown {} held {:?} contents {:?}",
                cached.shown, cached.held, cached.contents
            ),
        ))
    }
}

struct Request {
    content: Arc<StaticContent>,
    branch: replay_data::BranchId,
    hour: replay_data::Hour,
    frame: Result<Arc<replay_frame::frame::DecodedFrame>, String>,
    selection: Selection,
    perspective: Choice,
    engaged: Option<Arc<History>>,
    nato: bool,
    playing: bool,
    air: AirAsking,
    details: bool,
    navy_sources_of: Option<NavySourcesOf>,
    rule_relations: Option<RuleRelations>,
    strict: bool,
}

#[derive(Clone)]
struct AirAsking {
    state: air_menu::State,
    rosters: Arc<Sampler>,
}

impl AirAsking {
    fn at(&self, branch: replay_data::BranchId, hour: replay_data::Hour, viewer: u32) -> air_menu::State {
        let pass = RosterHistory::of(Arc::clone(&self.rosters)).visiting_pass(branch, hour, viewer);
        air_menu::State { pass, ..self.state.clone() }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Family {
    selection: Selection,
    perspective: Choice,
    playing: bool,
    nato: bool,
    settings: u64,
    opened: u64,
}

#[derive(Clone)]
pub struct Asking {
    content: Arc<StaticContent>,
    family: Family,
    air: AirAsking,
    details: bool,
    rule_relations: Option<RuleRelations>,
    navy_sources_of: Option<NavySourcesOf>,
    battle_title_source: Option<BattleTitleSource>,
    strict: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadKey(Family);

impl Asking {
    pub fn key(&self) -> ReadKey {
        ReadKey(self.family.clone())
    }

    pub fn read(&self, branch: replay_data::BranchId, hour: replay_data::Hour, seek: u64, frame: Arc<replay_frame::frame::DecodedFrame>, engaged: Option<Arc<History>>) -> Product {
        Product { key: self.key(), branch, hour, seek, fresh: self.fresh(branch, hour, Ok(frame), engaged) }
    }

    fn fresh(&self, branch: replay_data::BranchId, hour: replay_data::Hour, frame: Result<Arc<replay_frame::frame::DecodedFrame>, String>, engaged: Option<Arc<History>>) -> io::Result<Fresh> {
        let mut fresh = read(&self.request(branch, hour, frame, engaged))?;
        if let Read::Refresh { bindings, .. } = &mut fresh.read {
            let key = match self.family.selection {
                Selection::NavalResult(_) => "name",
                _ => return Ok(fresh),
            };
            if bindings.values.get(key).is_some_and(|widget| widget.hidden) { return Ok(fresh); }
            bind_title(bindings, key, &fresh.now, self.battle_title_source.as_ref());
        }
        Ok(fresh)
    }

    fn request(&self, branch: replay_data::BranchId, hour: replay_data::Hour, frame: Result<Arc<replay_frame::frame::DecodedFrame>, String>, engaged: Option<Arc<History>>) -> Request {
        let Family { selection, perspective, playing, nato, .. } = &self.family;
        Request { content: Arc::clone(&self.content), branch, hour, frame, selection: *selection, perspective: perspective.clone(), engaged, nato: *nato, playing: *playing, air: self.air.clone(), details: self.details, navy_sources_of: self.navy_sources_of.clone(), rule_relations: self.rule_relations.clone(), strict: self.strict }
    }
}

fn bind_title(bindings: &mut Bindings, key: &'static str, at: &Scope, source: Option<&BattleTitleSource>) {
    let title = source.ok_or_else(|| "Battle name source unavailable".into())
        .and_then(|source| source(at.branch, at.hour, at.selection)).unwrap_or_else(|reason| {
            bindings.refuse(reason);
            Some("\u{2014}".into())
        });
    bindings.pending_title = title.is_none().then_some(key);
    bindings.bind(key, binding::TEXT, Ok(title.unwrap_or_else(|| "\u{2026}".into())));
}

#[derive(Debug)]
pub struct Product {
    key: ReadKey,
    branch: replay_data::BranchId,
    hour: replay_data::Hour,
    seek: u64,
    fresh: io::Result<Fresh>,
}

impl Product {
    pub fn hour(&self) -> replay_data::Hour {
        self.hour
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnScreen {
    pub branch: replay_data::BranchId,
    pub hour: replay_data::Hour,
    pub seek: u64,
}

enum Want {
    Closed,
    Kept,
    Read(Family),
}

fn read(request: &Request) -> io::Result<Fresh> {
    let _art = viewer_native_gui::native_resources::SynchronousWindowArt::enter();
    read_window(request)
}

fn read_window(request: &Request) -> io::Result<Fresh> {
    let Request { content: document, branch, hour, frame, selection, perspective, engaged, nato, playing, air, details, navy_sources_of, rule_relations, strict } = request;
    let frame = frame.as_deref().map_err(|why| invalid(why.clone()))?;
    let vision = cached_vision(frame, perspective, FogContent::loaded(&document.fog), &document.vision_memo)?;
    if *strict && let viewer_foundation::perspective::Resolution::Absent(country) = vision.resolution() {
        return Err(invalid(format!("{country} is not in the recording at hour {hour}, so the game shows it no battle window")));
    }
    let air = match *selection {
        Selection::AirRegion(region) => {
            let mut air = air.at(*branch, *hour, vision.ours());
            let mut enemy = None;
            air.mission_groups = mission_groups(frame);
            if air.initial_side
                && let Ok(side) = air_menu::combat::initial_side(document, frame, &vision, region, &air)
            {
                air.enemy = side;
                air.initial_side = false;
                enemy = Some(side);
            }
            Some((region, air, enemy))
        }
        _ => None,
    };
    let air_read = air.as_ref().map(|(_, air, enemy)| AirRead { mission_groups: air.mission_groups.clone(), enemy: *enemy });
    let now = Scope {
        branch: *branch,
        hour: *hour,
        selection: *selection,
        perspective: perspective.clone(),
        viewer: vision.ours(),
        playing: *playing,
        nato: *nato,
    };
    let flags = if matches!(selection, Selection::AirRegion(_) | Selection::State(_) | Selection::NavalRegion(_)) {
        CombatFlags::default()
    } else {
        combat_flags(frame, vision.ours(), engaged.as_deref())?
    };
    let read = match update(*selection, &flags) {
        Update::Close => Read::Close,
        Update::Hold { combat, undecided } => Read::Hold { combat, undecided },
        Update::Refresh(shown) => {
            let mut bindings = if let Some((region, air, _)) = &air {
                air_menu::bind(document, frame, &vision, *region, air)?
            } else {
                let sources = navy_sources(*selection, navy_sources_of.as_ref(), frame, vision.ours());
                Bindings::read(document, frame, *selection, &vision, &flags, !*playing, *nato, &sources, rule_relations.as_ref())?
            };
            bindings.warnings.extend(land_engagement_warning(*selection, *hour, &flags));
            if matches!(selection, Selection::NavalResult(_)) {
                naval_results::show_details(&mut bindings.values, *details);
            }
            let gui_assets = gui_resources::GuiAssets::new(document.assets.as_ref(), &bindings);
            Read::Refresh { shown, bindings, gui_assets, details: *details }
        }
    };
    let covered = engaged.as_ref().is_some_and(|index| index.covers(*branch, *hour));
    Ok(Fresh { air: air_read, now, covered, read, of: None })
}

fn navy_sources(selection: Selection, of: Option<&NavySourcesOf>, frame: &replay_frame::frame::DecodedFrame, ours: u32) -> NavySources {
    match (selection, of) {
        (Selection::NavalRegion(region), Some(of)) => of(frame, ours, region),
        (Selection::NavalRegion(_), None) => Err("the naval dominance sources are derived with the map's content, which this read was not given".into()),
        _ => Ok(BTreeMap::new()),
    }
}

#[derive(Debug)]
struct AirRead {
    mission_groups: Result<[u32; 3], String>,
    enemy: Option<bool>,
}

fn mission_groups(frame: &replay_frame::frame::DecodedFrame) -> Result<[u32; 3], String> {
    use replay_data::rows::*;
    match frame.complete::<tables::SimulationFeatures>() {
        Ok([features]) => {
            let when = |feature, missions| {
                if features.dlc_mask & feature != 0 {
                    missions
                } else {
                    0
                }
            };
            Ok([
                AIR_MENU_FIGHTER_MISSIONS | when(AIR_MENU_RECON_FEATURE, AIR_MENU_RECON_MISSIONS),
                AIR_MENU_NAVAL_MISSIONS | when(AIR_MENU_MINES_FEATURE, AIR_MENU_MINE_MISSIONS),
                AIR_MENU_STRATEGIC_MISSIONS
                    | when(AIR_MENU_LOGISTICS_FEATURE, AIR_MENU_LOGISTICS_MISSIONS)
                    | when(AIR_MENU_SUPPLY_FEATURE, AIR_MENU_SUPPLY_MISSIONS),
            ])
        }
        Ok(_) => Err("air mission filters need one SimulationFeatures row".into()),
        Err(why) => Err(why.to_string()),
    }
}

#[derive(Debug)]
pub enum Prepared {
    Closed,
    Kept,
    Loading,
    Read(Box<Fresh>),
}

#[derive(Debug)]
pub struct Fresh {
    air: Option<AirRead>,
    now: Scope,
    covered: bool,
    read: Read,
    of: Option<(Family, u64)>,
}

#[expect(clippy::large_enum_variant, reason = "a read is queued only until it is shown, and boxing it would add an allocation to every fresh update")]
enum Read {
    Close,
    Hold {
        combat: u64,
        undecided: Option<&'static str>,
    },
    Refresh {
        shown: bool,
        bindings: Bindings,
        gui_assets: gui_resources::GuiAssets,
        details: bool,
    },
}

impl std::fmt::Debug for Read {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Close => out.write_str("Close"),
            Self::Hold { combat, undecided } => out.debug_struct("Hold").field("combat", combat).field("undecided", undecided).finish(),
            Self::Refresh { shown, bindings, details, .. } => out.debug_struct("Refresh").field("shown", shown).field("bindings", bindings).field("details", details).finish_non_exhaustive(),
        }
    }
}

#[derive(Clone, Default)]
pub struct Drawn {
    air_controls: Vec<(String, air_menu::Action, [f32; 4])>,
    pub batch: Batch,
    pub refused: BTreeMap<String, usize>,
    pub rect: [f32; 4],
    areas: Vec<[f32; 4]>,
    pub close: Option<[f32; 4]>,
    pub dismiss: Option<[f32; 4]>,
    result_details_button: Option<[f32; 4]>,
    lists: Vec<([f32; 4], ScrollTarget)>,
    scroll_buttons: Vec<([f32; 4], ScrollTarget, i32)>,
    tooltips: Vec<TooltipHit>,
    tactics_button: Option<[f32; 4]>,
    tactics_close: Option<[f32; 4]>,
    tactics_rect: Option<[f32; 4]>,
    pub sounds: Vec<viewer_native_gui::native_gui::pointer::Played>,
    pub clicks: Vec<(String, [f32; 4], usize)>,
    pub unfitted: bool,
}
impl Drawn {
    pub fn zoom(&mut self, zoom: viewer_native_gui::sprites::Zoom) {
        let rect = |rect: &mut [f32; 4]| *rect = zoom.rect(*rect);
        rect(&mut self.rect);
        self.areas.iter_mut().for_each(rect);
        for held in [&mut self.close, &mut self.dismiss, &mut self.result_details_button, &mut self.tactics_button].into_iter().flatten() {
            rect(held);
        }
        self.lists.iter_mut().for_each(|(held, _)| rect(held));
        self.scroll_buttons.iter_mut().for_each(|(held, _, _)| rect(held));
        self.air_controls.iter_mut().for_each(|(_, _, held)| rect(held));
        self.clicks.iter_mut().for_each(|(_, held, _)| rect(held));
        for hit in &mut self.tooltips {
            rect(&mut hit.rect);
            if let TooltipAnchor::At { x, y, below } = hit.anchor {
                let [x, y] = zoom.point([x as f32, y as f32]);
                hit.anchor = TooltipAnchor::At { x: x.round() as i32, y: y.round() as i32, below };
            }
        }
        for quad in &mut self.batch.quads {
            quad.zoom = Some(zoom);
        }
    }

    pub fn targets(&self) -> Vec<focus::WindowTarget> {
        let target = |key: String, path: &str, rect: [f32; 4], name: String| focus::WindowTarget { key, path: path.to_owned(), rect, name };
        let mut first: Vec<focus::WindowTarget> = [
            (self.close, focus::CLOSE, "Close"),
            (self.dismiss, "dismiss", "Dismiss"),
            (self.tactics_close, "tactics-close", "Close Tactics"),
        ]
        .into_iter()
        .filter_map(|(rect, key, name)| Some(target(key.to_owned(), "", rect?, name.to_owned())))
        .collect();
        let mut rest: Vec<focus::WindowTarget> = [(self.tactics_button, "tactics", "Tactics"), (self.result_details_button, "details", "Details")]
            .into_iter()
            .filter_map(|(rect, key, name)| Some(target(key.to_owned(), "", rect?, name.to_owned())))
            .collect();
        rest.extend(self.air_controls.iter().map(|(path, action, rect)| {
            let name = match action {
                air_menu::Action::Details => "Details".to_owned(),
                air_menu::Action::Enemy(false) => "Our Missions".to_owned(),
                air_menu::Action::Enemy(true) => "Enemy Missions".to_owned(),
                air_menu::Action::Mission(index) => format!("Mission {}", index + 1),
                air_menu::Action::Range(0) => "Days".to_owned(),
                air_menu::Action::Range(1) => "Months".to_owned(),
                air_menu::Action::Range(_) => "Years".to_owned(),
                air_menu::Action::Channel(index) => format!("Channel {}", index + 1),
            };
            target(format!("air:{path}"), path, *rect, name)
        }));
        rest.extend(self.scroll_buttons.iter().map(|(rect, scroll, direction)| {
            let name = match (scroll.vertical, *direction > 0) {
                (true, true) => "Scroll Down",
                (true, false) => "Scroll Up",
                (false, true) => "Scroll Right",
                (false, false) => "Scroll Left",
            };
            target(format!("scroll:{}:{}:{}:{direction}", scroll.popup, scroll.path, scroll.vertical), &scroll.path, *rect, name.to_owned())
        }));
        rest.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]).then(a.rect[0].total_cmp(&b.rect[0])));
        first.append(&mut rest);
        first
    }

    pub fn missing(&self) -> Option<String> {
        if !self.batch.quads.is_empty() {
            return None;
        }
        let refused: Vec<&str> = self.refused.keys().map(String::as_str).collect();
        Some(match refused.as_slice() {
            [] => "the window drew no quads".to_owned(),
            refused => format!("the window drew no quads: {}", refused.join("; ")),
        })
    }

    pub fn hovers(&self) -> impl Iterator<Item = ([f32; 4], Option<&str>, Option<&str>)> + '_ {
        self.tooltips.iter().map(|hit| (hit.rect, hit.text.as_deref(), hit.description.as_deref()))
    }

    pub fn add_hovers(&mut self, other: &Drawn) {
        self.tooltips.extend(other.tooltips.iter().cloned());
    }

    fn again(&self) -> Self {
        Self {
            sounds: Vec::new(),
            clicks: Vec::new(),
            ..self.clone()
        }
    }
}

#[derive(Clone)]
pub struct ScrollTarget {
    popup: bool,
    path: String,
    vertical: bool,
}

pub type HoverText = Arc<str>;

#[derive(Clone, Debug, PartialEq)]
struct TooltipHit {
    rect: [f32; 4],
    text: Option<HoverText>,
    description: Option<HoverText>,
    shortcut: Option<HoverText>,
    anchor: TooltipAnchor,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipAnchor {
    #[default]
    Pointer,
    NavalWindow,
    Authored(content_reader_gui::gui::native::TooltipAnchor),
    At { x: i32, y: i32, below: bool },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint(Vec<[f32; 4]>);

impl Footprint {
    pub fn contains(&self, point: [f32; 2]) -> bool {
        self.0.iter().any(|rect| contains(*rect, point))
    }

    pub fn any(&self, test: impl Fn([f32; 4]) -> bool) -> bool {
        self.0.iter().any(|&rect| test(rect))
    }
}

impl Drawn {
    fn in_popup(&self, point: [f32; 2]) -> bool {
        self.tactics_rect.is_some_and(|rect| contains(rect, point))
    }
    pub fn contains(&self, point: [f32; 2]) -> bool {
        contains(self.rect, point)
            || self.areas.iter().any(|rect| contains(*rect, point))
            || self.in_popup(point)
    }
    pub fn drawn_at(&self, point: [f32; 2]) -> bool {
        self.batch.quads.iter().any(|quad| contains(quad.screen_bounds(), point))
    }
    pub fn footprint(&self) -> Footprint {
        Footprint(std::iter::once(self.rect).chain(self.areas.iter().copied()).chain(self.tactics_rect).collect())
    }
    pub fn closes(&self, point: [f32; 2]) -> bool {
        !self.in_popup(point)
            && (self.close.is_some_and(|rect| contains(rect, point))
                || self.dismiss.is_some_and(|rect| contains(rect, point)))
    }
    pub fn list_at(&self, point: [f32; 2]) -> Option<ScrollTarget> {
        self.lists
            .iter()
            .rev()
            .find(|(rect, target)| target.popup == self.in_popup(point) && contains(*rect, point))
            .map(|(_, target)| target.clone())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Widget {
    pub text: Option<String>,
    pub text_scroll_lines: Option<bool>,
    pub tooltip: Option<HoverText>,
    pub tooltip_description: Option<HoverText>,
    pub tooltip_shortcut: Option<HoverText>,
    pub tooltip_anchor: TooltipAnchor,
    pub hover_owned: bool,
    pub sprite: Option<String>,
    pub retain_sprite: bool,
    pub flag: Option<String>,
    pub fill: Option<f32>,
    pub progress: Option<i32>,
    pub frame: Option<u32>,
    pub rotation: Option<f32>,
    pub stretch: Option<f32>,
    pub scale: Option<f32>,
    pub caret: Option<usize>,
    pub opacity: Option<f32>,
    pub color: Option<[f32; 4]>,
    pub enabled: Option<bool>,
    pub hidden: bool,
    pub size: Option<[f32; 2]>,
    pub offset: [f32; 2],
    pub entry_template: Option<String>,
    pub entry_templates: BTreeMap<usize, String>,
    pub entries: Vec<Values>,
    pub trait_row: Option<i32>,
}
pub type Values = BTreeMap<String, Widget>;
pub(crate) const INLINE_FLAG: char = RESOLVED_FLAG;
pub(crate) fn window_layer(quads: usize) -> u64 {
    gui_layer(u32::try_from(quads).unwrap_or(u32::MAX), 0)
}

