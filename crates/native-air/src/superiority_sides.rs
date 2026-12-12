use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{self, Definitions, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holder, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::air_superiority::assignment::{self, AssignedSide};
use game_model::air_superiority::compose::{self, Compose, Operands, Pair, Roster, View};
use replay_data::rows::TableId;
use views::{Choices, OptionKind, OptionSpec, Unset};
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::missions::region_name;

pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";
pub const COL_SIDE: &str = "side";
pub const COL_SIDE_NAME: &str = "side-name";
pub const COL_SIDE_PAINT: &str = "side-paint";
pub const COL_SCORE: &str = "score";
pub const COL_FACTION: &str = "faction";
pub const COL_EXCLUDED: &str = "excluded";
pub const COL_SERIES: &str = "series";

pub const SIDE_SCORE_UNKNOWN: &str = "One or more sides had unrecorded air superiority scores in this region at this hour";
pub const UNSCALED: &str = "This air superiority score is too large to show";
const FACTION_NO_ROW: &str = "This faction's name was not recorded at this hour, so it is shown by number";
const FACTION_NOT_TEXT: &str = "The faction's recorded name is not text";
const FACTION_NO_NAME: &str = "The game stored no name and no template for this faction";
const FACTION_EMPTY_TEMPLATE: &str = "The faction's template in the recording's content gives it no name";
const UNLINKED_MEMBER: &str = "Per-side air superiority is not known at this hour because a faction member's country is not known";
const UNLINKED_WAR: &str = "Per-side air superiority is not known at this hour because a country at war is not known";
pub const SIDE_ABSENT: &str = "Air superiority holds no reading for this war side in this region at this hour";
const UNKEYED: &str = "Per-side air superiority over time cannot be shown for this side at this hour";
const DUPLICATE_FACTION_MEMBER: &str = "Per-side air superiority is not known at this hour: a country belongs to more than one faction";

pub static SUPERIORITY_SIDES: Descriptor = Descriptor {
    name: "air.superiority-sides",
    version: 3,
    title: "Air superiority by region and war side",
    shape: Shape::Table,
    key: "The strategic region's recorded id and the assigned war side's key (region>side), one row per active or unknown side in each active strategic region; its companion series is keyed by (region << 32) | (kind << 30) | id, or, for an id of 30 bits or more such as a faction's handle, (1 << 63) | (region << 42) | (kind << 40) | id (kind 0 a faction's id, 1 a war leader's slot, 2 a country's slot, 3 the region's own refusal with id 0) and holds the side's friendly score in hundred-thousandths",
    columns: &[
        ColumnSpec::new(COL_REGION, CellKind::Value, "The strategic region's recorded id").label("Region ID"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Region"),
        ColumnSpec::new(COL_SIDE, CellKind::Text, "The assigned war side's key (f:<faction>, w:<tag>, or c:<tag>)").label("Side Key"),
        ColumnSpec::new(COL_SIDE_NAME, CellKind::Text, "The war side's display name (faction names joined with ' / ', coalition '<leader> and allies', or country name)").label("Side"),
        ColumnSpec::new(COL_SIDE_PAINT, CellKind::Paint, "The war side's colour from its colour faction or leading country").label("Colour"),
        ColumnSpec::new(COL_SCORE, CellKind::Value, "The war side's friendly air superiority score in the region as read from its leader or coalition representative (hundred-thousandths)").label("Air Score").unit("Air Score").decimals(5),
        ColumnSpec::new(COL_FACTION, CellKind::Value, "The war side's anchor faction id when the side is faction-backed, or empty").label("Faction ID"),
        ColumnSpec::new(COL_EXCLUDED, CellKind::Value, "The number of war sides the game's composition leaves out of the comparison at this hour, the same on every row of the hour").label("Excluded Sides"),
        ColumnSpec::new(COL_SERIES, CellKind::Value, "The side's part of its companion series key: (kind << 30) | id, or (1 << 62) | (kind << 40) | id for a wide id; empty when its id does not fit").label("Series Side"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while TagHolders, RaidAirScores, CountryLinks, Factions, FactionMembers, or WarRelations is not complete, or while holder/faction/war membership cannot be resolved; sides whose air score is unknown in a region are marked not recorded by name",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &SUPERIORITY_SIDES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::RaidAirScores, columns: &["friendly", "enemy"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::Factions, columns: &["name", "template_token"], keyed: true },
        Input { table: TableId::FactionMembers, columns: &["faction", "ordinal"], keyed: false },
        Input { table: TableId::WarRelations, columns: &["start_hour", "end_hour"], keyed: false },
        definitions::LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| fold::lent(AirSuperioritySides::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const SCORES_AT: usize = 2;
const LINKS_AT: usize = 3;
const FACTIONS_AT: usize = 4;
const MEMBERS_AT: usize = 5;
const WARS_AT: usize = 6;
const LEXICON_AT: usize = 7;

type RowId = (u32, u8, u64);

pub static SIDE_CHOICES: Choices = Choices { dataset: &SUPERIORITY_SIDES, key: COL_SIDE, label: COL_SIDE_NAME, art: None, group: None, choose: "Choose Sides", find: "Find A Side", every: None, unset: Unset::Every };

pub const SIDES_OPTION: OptionSpec = OptionSpec { name: "sides", label: "Sides Compared", kind: OptionKind::Rows(&SIDE_CHOICES) };

pub const KIND_FACTION: u8 = 0;
pub const KIND_WAR: u8 = 1;
pub const KIND_COUNTRY: u8 = 2;
pub const KIND_REASON: u8 = 3;
const ID_BITS: u32 = 30;
const WIDE_ID_BITS: u32 = 40;
const WIDE_REGION_BITS: u32 = 20;
const WIDE: u64 = 1 << 63;
const WIDE_SIDE: u64 = 1 << 62;

const fn wide(key: u64) -> bool {
    key >> 62 != 0
}

pub const fn series_key(region: u32, kind: u8, id: u64) -> Option<u64> {
    if kind > KIND_REASON {
        return None;
    }
    if id < 1 << ID_BITS && (region as u64) < 1 << 30 {
        return Some(((region as u64) << 32) | ((kind as u64) << ID_BITS) | id);
    }
    if id >= 1 << WIDE_ID_BITS || (region as u64) >= 1 << WIDE_REGION_BITS {
        return None;
    }
    Some(WIDE | ((region as u64) << (WIDE_ID_BITS + 2)) | ((kind as u64) << WIDE_ID_BITS) | id)
}

pub const fn side_part(key: u64) -> u64 {
    if wide(key) { WIDE_SIDE | (key & ((1 << (WIDE_ID_BITS + 2)) - 1)) } else { key & 0xFFFF_FFFF }
}

pub const fn split_series_key(key: u64) -> (u32, u8, u64) {
    if wide(key) {
        (((key >> (WIDE_ID_BITS + 2)) & ((1 << WIDE_REGION_BITS) - 1)) as u32, ((key >> WIDE_ID_BITS) & 0b11) as u8, key & ((1 << WIDE_ID_BITS) - 1))
    } else {
        ((key >> 32) as u32, ((key >> ID_BITS) & 0b11) as u8, key & ((1 << ID_BITS) - 1))
    }
}

fn series_cell((region, kind, id): RowId) -> Cell {
    series_key(region, kind, id).map_or(Cell::Empty, |key| count(i64::try_from(side_part(key)).ok(), None, None))
}

pub fn table_columns() -> Vec<Column> {
    SUPERIORITY_SIDES
        .columns
        .iter()
        .map(|c| match c.key {
            COL_NAME | COL_SIDE | COL_SIDE_NAME | COL_SIDE_PAINT => Column::new(c.key, c.label),
            COL_SCORE => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ => Column::new(c.key, c.label).format(Format::Integer),
        })
        .collect()
}

fn ongoing(start: i32, end: i32, hour: i32) -> bool {
    end <= start || hour < end
}

fn faction_display_name(faction: u64, stored: Option<&[u8]>, template: Option<Result<Option<String>, String>>) -> TextValue {
    let shown = |why: &str| match Text::new(format!("Faction {faction}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    };
    if let Some(name) = stored.filter(|name| !name.is_empty()) {
        return std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| shown(FACTION_NOT_TEXT), TextValue::Known);
    }
    match template {
        None => shown(FACTION_NO_ROW),
        Some(Ok(None)) => shown(FACTION_NO_NAME),
        Some(Ok(Some(name))) => Text::new(name).map_or_else(|_| shown(FACTION_EMPTY_TEMPLATE), TextValue::Known),
        Some(Err(why)) => shown(&why),
    }
}

fn clean_paint(cell: &Cell) -> Cell {
    match cell {
        Cell::Paint(Paint::Role(_)) | Cell::Empty => Cell::Empty,
        Cell::Paint(other) => Cell::Paint(*other),
        _ => Cell::Empty,
    }
}

fn side_row_id(region: u32, side: &AssignedSide, tag_slot: &HashMap<String, u32>) -> RowId {
    if let Some(id) = side.faction {
        (region, 0, id)
    } else {
        let tag = side.members.first().or(side.leader.as_ref()).map(String::as_str).unwrap_or("");
        let slot = tag_slot.get(tag).copied().unwrap_or(u32::MAX);
        let kind = if side.key.starts_with("w:") { 1 } else { 2 };
        (region, kind, u64::from(slot))
    }
}

pub struct AirSuperioritySides {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    region_names: HashMap<u32, TextValue>,
    faction_names: HashMap<u64, TextValue>,
    shown: Shown<RowId>,
    series: SeriesOut,
    friendly: usize,
    enemy: usize,
    link_slot: usize,
    faction_name_col: usize,
    faction_template_col: usize,
    member_faction: usize,
    member_ordinal: usize,
    war_start: usize,
    war_end: usize,
    deadline: Option<i32>,
    refused: bool,
    roster_valid: bool,
    cached_tag_slot: HashMap<String, u32>,
    cached_present: Arc<BTreeSet<String>>,
    cached_by_id: HashMap<u32, String>,
    cached_faction_leaders: BTreeMap<u64, (usize, String)>,
    cached_sides: Vec<AssignedSide>,
    scores_synced: bool,
    scores_map: BTreeMap<(u32, u32), (Option<i64>, Option<i64>)>,
    witnessed_counts: HashMap<String, u32>,
    invalid_counts: HashMap<String, u32>,
    unresolved_count: u32,
    region_rows: HashMap<u32, Vec<RowId>>,
    region_series: HashMap<u32, Vec<u64>>,
    last_unkeyed: bool,
}

impl AirSuperioritySides {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            lexicon: Lexicon::default(),
            region_names: HashMap::new(),
            faction_names: HashMap::new(),
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(SIDE_ABSENT),
            friendly: fold::column(TableId::RaidAirScores, "friendly"),
            enemy: fold::column(TableId::RaidAirScores, "enemy"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            faction_name_col: fold::column(TableId::Factions, "name"),
            faction_template_col: fold::column(TableId::Factions, "template_token"),
            member_faction: fold::column(TableId::FactionMembers, "faction"),
            member_ordinal: fold::column(TableId::FactionMembers, "ordinal"),
            war_start: fold::column(TableId::WarRelations, "start_hour"),
            war_end: fold::column(TableId::WarRelations, "end_hour"),
            deadline: None,
            refused: false,
            roster_valid: false,
            cached_tag_slot: HashMap::new(),
            cached_present: Arc::new(BTreeSet::new()),
            cached_by_id: HashMap::new(),
            cached_faction_leaders: BTreeMap::new(),
            cached_sides: Vec::new(),
            scores_synced: false,
            scores_map: BTreeMap::new(),
            witnessed_counts: HashMap::new(),
            invalid_counts: HashMap::new(),
            unresolved_count: 0,
            region_rows: HashMap::new(),
            region_series: HashMap::new(),
            last_unkeyed: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn faction_name_for(&mut self, factions: &In<'_>, tokens: &In<'_>, faction: u64) -> TextValue {
        if let Some(name) = self.faction_names.get(&faction) {
            return name.clone();
        }
        let row = factions.find(u128::from(faction));
        let stored = row.and_then(|at| factions.text(self.faction_name_col, at));
        let template = row.map(|at| match factions.number(self.faction_template_col, at).and_then(|token| u32::try_from(token).ok()) {
            None => Ok(None),
            Some(token) => match self.lexicon.spelling(tokens, token) {
                Ok(Some(spelling)) => match self.definitions.faction_template(spelling, &mut self.lexicon, tokens) {
                    Ok(Some(name)) => Ok(Some(name)),
                    Ok(None) => Err(dataset::faction_names::UNDEFINED_WHY.to_owned()),
                    Err(why) => Err(why),
                },
                Ok(None) => Err(dataset::faction_names::UNSPELLED_WHY.to_owned()),
                Err(why) => Err(why),
            },
        });
        let name = faction_display_name(faction, stored, template);
        self.faction_names.insert(faction, name.clone());
        name
    }

    fn side_name_and_paint(
        &mut self,
        side: &AssignedSide,
        factions: &In<'_>,
        tokens: &In<'_>,
        faction_leaders: &BTreeMap<u64, (usize, String)>,
        tag_slot: &HashMap<String, u32>,
        holders: &fold::Holders,
    ) -> (TextValue, Cell) {
        let country_text = |tag: &str| -> TextValue {
            tag_slot
                .get(tag)
                .and_then(|&slot| holders.country(slot))
                .and_then(|c| c.cells[0].text().cloned())
                .unwrap_or_else(|| TextValue::from_option(Some(tag), reason("Side country name was not recorded at this hour")))
        };
        let country_paint = |tag: &str| -> Cell {
            tag_slot
                .get(tag)
                .and_then(|&slot| holders.country(slot))
                .map_or(Cell::Empty, |c| clean_paint(&c.cells[1]))
        };

        let name = if !side.factions.is_empty() {
            let mut parts = Vec::with_capacity(side.factions.len());
            let mut partial_why: Option<widget_data::Reason> = None;
            for &id in &side.factions {
                let resolved = self.faction_name_for(factions, tokens, id);
                match &resolved {
                    TextValue::Known(t) => parts.push(t.as_str().to_owned()),
                    TextValue::Partial { text, reason, .. } => {
                        parts.push(text.as_str().to_owned());
                        partial_why.get_or_insert_with(|| reason.clone());
                    }
                    TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r) => {
                        parts.push(format!("Faction {id}"));
                        partial_why.get_or_insert_with(|| r.clone());
                    }
                }
            }
            let joined = parts.join(" / ");
            match (Text::new(joined), partial_why) {
                (Ok(text), None) => TextValue::Known(text),
                (Ok(text), Some(why)) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                (Err(_), Some(why)) => TextValue::NotRecorded(why),
                (Err(_), None) => TextValue::NotRecorded(reason("Side has no recorded name")),
            }
        } else if let Some(tag) = side.members.first().or(side.leader.as_ref()) {
            let base = country_text(tag);
            if side.key.starts_with("w:") && side.co_belligerents > 0 {
                match base {
                    TextValue::Known(text) => match Text::new(format!("{} and allies", text.as_str())) {
                        Ok(t) => TextValue::Known(t),
                        Err(_) => TextValue::Known(text),
                    },
                    TextValue::Partial { text, reason, bound } => match Text::new(format!("{} and allies", text.as_str())) {
                        Ok(t) => TextValue::Partial { text: t, reason, bound },
                        Err(_) => TextValue::Partial { text, reason, bound },
                    },
                    other => other,
                }
            } else {
                base
            }
        } else {
            TextValue::NotRecorded(reason("Side has no recorded name"))
        };

        let paint_tag = side
            .colour_faction
            .filter(|id| side.factions.contains(id))
            .or_else(|| side.faction.filter(|id| side.factions.contains(id)))
            .or_else(|| side.factions.first().copied())
            .and_then(|id| faction_leaders.get(&id).map(|(_, tag)| tag.as_str()))
            .or_else(|| side.leader.as_deref())
            .or_else(|| side.members.first().map(String::as_str));
        let paint = paint_tag.map_or(Cell::Empty, country_paint);
        (name, paint)
    }

    fn refuse(&mut self, why: String) {
        self.roster_valid = false;
        self.scores_synced = false;
        self.scores_map.clear();
        self.witnessed_counts.clear();
        self.invalid_counts.clear();
        self.unresolved_count = 0;
        self.region_rows.clear();
        self.region_series.clear();
        self.last_unkeyed = false;
        if self.refused && self.shown.missing() == Some(why.as_str()) {
            return;
        }
        self.series.dark(Dark::Blind(Arc::from(why.as_str())));
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn track_score_delta(&mut self, raw: u32, vals: (Option<i64>, Option<i64>), add: bool) -> bool {
        let invalid = vals.0.is_none_or(|v| v < 0) || vals.1.is_none_or(|v| v < 0);
        let Some(tag) = self.cached_by_id.get(&raw) else {
            let was = self.unresolved_count > 0;
            if add {
                self.unresolved_count += 1;
            } else {
                self.unresolved_count = self.unresolved_count.saturating_sub(1);
            }
            return was != (self.unresolved_count > 0);
        };
        let mut changed = false;
        if add {
            let c = self.witnessed_counts.entry(tag.clone()).or_insert(0);
            if *c == 0 {
                changed = true;
            }
            *c += 1;
            if invalid {
                let ic = self.invalid_counts.entry(tag.clone()).or_insert(0);
                if *ic == 0 {
                    changed = true;
                }
                *ic += 1;
            }
        } else {
            if let Some(c) = self.witnessed_counts.get_mut(tag) {
                *c -= 1;
                if *c == 0 {
                    self.witnessed_counts.remove(tag);
                    changed = true;
                }
            }
            if invalid
                && let Some(ic) = self.invalid_counts.get_mut(tag)
            {
                *ic -= 1;
                if *ic == 0 {
                    self.invalid_counts.remove(tag);
                    changed = true;
                }
            }
        }
        changed
    }
}

impl Fold for AirSuperioritySides {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let scores = at.input(SCORES_AT);
        let links = at.input(LINKS_AT);
        let factions = at.input(FACTIONS_AT);
        let members = at.input(MEMBERS_AT);
        let wars = at.input(WARS_AT);
        let tokens = at.input(LEXICON_AT);

        self.lexicon.hour(&tokens);
        if !factions.quiet() || factions.moved || !tokens.quiet() || tokens.moved {
            self.faction_names.clear();
        }

        let required = [
            (&scores, TableId::RaidAirScores),
            (&links, TableId::CountryLinks),
            (&factions, TableId::Factions),
            (&members, TableId::FactionMembers),
            (&wars, TableId::WarRelations),
        ];
        if let Some(_) = holding.refused() {
            self.refuse("Per-side air superiority is not known at this hour".to_owned());
            return;
        }
        if let Some((table, _)) = required.iter().find(|(table, _)| !table.complete()) {
            self.refuse(table.refused("Per-side air superiority is"));
            return;
        }

        let expired = self.deadline.is_some_and(|d| at.hour >= d);
        let quiet = !expired
            && required.iter().all(|(table, _)| table.quiet() && !table.moved)
            && tokens.quiet()
            && !tokens.moved
            && !held.whole()
            && !held.renamed()
            && held.changed().is_empty();
        if quiet && !self.refused {
            return;
        }

        if let Some(_) = holding.unresolved() {
            self.refuse("Per-side air superiority is not known at this hour".to_owned());
            return;
        }

        let roster_dirty = !self.roster_valid
            || self.refused
            || expired
            || !links.quiet()
            || links.moved
            || !factions.quiet()
            || factions.moved
            || !members.quiet()
            || members.moved
            || !wars.quiet()
            || wars.moved
            || !tokens.quiet()
            || tokens.moved
            || held.whole()
            || held.renamed()
            || !held.changed().is_empty();

        if roster_dirty {
            let mut slot_tag: HashMap<u32, String> = HashMap::new();
            let mut tag_slot: HashMap<String, u32> = HashMap::new();
            let mut present: BTreeSet<String> = BTreeSet::new();
            for slot in holding.slots() {
                match holding.holder(slot) {
                    Some(Holder::One { tag, .. }) => {
                        let owned = tag.to_owned();
                        slot_tag.insert(slot, owned.clone());
                        tag_slot.entry(owned.clone()).and_modify(|prev| *prev = (*prev).min(slot)).or_insert(slot);
                        present.insert(owned);
                    }
                    Some(Holder::Many(_)) => {
                        self.refuse("Per-side air superiority is not known at this hour because two countries could not be told apart".to_owned());
                        return;
                    }
                    None => {}
                }
            }

            let mut by_id: HashMap<u32, String> = HashMap::new();
            for (row, key) in links.rows() {
                if let Some(canonical) = links.number(self.link_slot, row).and_then(|v| u32::try_from(v).ok()) {
                    if let Some(tag) = slot_tag.get(&canonical) {
                        by_id.insert(key as u32, tag.clone());
                    }
                }
            }

            let faction_ids: HashSet<u64> = factions.rows().into_iter().map(|(_, key)| key as u64).collect();
            let mut faction_members: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
            let mut faction_leaders: BTreeMap<u64, (usize, String)> = BTreeMap::new();
            for (row, raw) in members.rows() {
                let Some(faction) = members.number(self.member_faction, row).map(|v| v as u64).filter(|&id| id != 0) else {
                    continue;
                };
                if !faction_ids.contains(&faction) {
                    continue;
                }
                let Some(tag) = by_id.get(&(raw as u32)) else {
                    self.refuse(UNLINKED_MEMBER.to_owned());
                    return;
                };
                let ordinal = members.number(self.member_ordinal, row).unwrap_or(0) as usize;
                faction_members.entry(faction).or_default().insert(tag.clone());
                if ordinal == 0 {
                    faction_leaders
                        .entry(faction)
                        .and_modify(|(_, old)| {
                            if tag.as_str() < old.as_str() {
                                *old = tag.clone();
                            }
                        })
                        .or_insert_with(|| (0, tag.clone()));
                }
            }

            let mut next_deadline: Option<i32> = None;
            let mut active_wars: Vec<(String, String)> = Vec::new();
            for (row, key) in wars.rows() {
                let (Some(start), Some(end)) = (wars.number(self.war_start, row), wars.number(self.war_end, row)) else {
                    continue;
                };
                let (start, end) = (start as i32, end as i32);
                if end > start && end > at.hour {
                    next_deadline = Some(next_deadline.map_or(end, |old| old.min(end)));
                }
                if !ongoing(start, end, at.hour) {
                    continue;
                }
                let (first_raw, second_raw) = ((key >> 32) as u32, key as u32);
                let (Some(first), Some(second)) = (by_id.get(&first_raw), by_id.get(&second_raw)) else {
                    self.refuse(UNLINKED_WAR.to_owned());
                    return;
                };
                active_wars.push((first.clone(), second.clone()));
            }
            self.deadline = next_deadline;

            let leader_refs: BTreeMap<u64, (usize, &str)> = faction_leaders.iter().map(|(&id, (ord, tag))| (id, (*ord, tag.as_str()))).collect();
            let Some(sides) = assignment::roster(faction_members, &leader_refs, active_wars, &present) else {
                self.refuse(DUPLICATE_FACTION_MEMBER.to_owned());
                return;
            };
            self.cached_tag_slot = tag_slot;
            self.cached_present = Arc::new(present);
            self.cached_by_id = by_id;
            self.cached_faction_leaders = faction_leaders;
            self.cached_sides = sides;
            self.roster_valid = true;
            self.scores_synced = false;
        }

        let mut all_regions = roster_dirty || !self.scores_synced || scores.whole || scores.moved || self.last_unkeyed;
        let mut dirty_regions: BTreeSet<u32> = BTreeSet::new();
        if all_regions {
            self.scores_map.clear();
            self.witnessed_counts.clear();
            self.invalid_counts.clear();
            self.unresolved_count = 0;
            for (row, key) in scores.rows() {
                let (raw, region) = ((key >> 32) as u32, key as u32);
                let vals = (scores.number(self.friendly, row), scores.number(self.enemy, row));
                self.scores_map.insert((region, raw), vals);
                self.track_score_delta(raw, vals, true);
            }
            self.scores_synced = true;
        } else {
            let mut operands_changed = false;
            for &(_, key) in scores.deleted() {
                let (raw, region) = ((key >> 32) as u32, key as u32);
                if let Some(old) = self.scores_map.remove(&(region, raw)) {
                    operands_changed |= self.track_score_delta(raw, old, false);
                    dirty_regions.insert(region);
                }
            }
            for (row, key) in scores.touched() {
                let (raw, region) = ((key >> 32) as u32, key as u32);
                let vals = (scores.number(self.friendly, row), scores.number(self.enemy, row));
                if let Some(old) = self.scores_map.insert((region, raw), vals) {
                    if old == vals {
                        continue;
                    }
                    operands_changed |= self.track_score_delta(raw, old, false);
                }
                operands_changed |= self.track_score_delta(raw, vals, true);
                dirty_regions.insert(region);
            }
            if operands_changed {
                all_regions = true;
            }
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }

        let operands = Operands {
            identity_known: true,
            present: Arc::clone(&self.cached_present),
            witnessed: self.witnessed_counts.keys().cloned().collect(),
            invalid: self.invalid_counts.keys().cloned().collect(),
            complete: true,
            unresolved: self.unresolved_count > 0,
        };

        let sides = std::mem::take(&mut self.cached_sides);
        let tag_slot = std::mem::take(&mut self.cached_tag_slot);
        let faction_leaders = std::mem::take(&mut self.cached_faction_leaders);
        let roster = Roster::new(&sides);
        let composed = Compose::new(Some(&roster), &operands, View::Sides);
        let excluded = count(i64::try_from(composed.excluded()).ok(), None, None);
        let mut side_meta: HashMap<u32, (TextValue, Cell)> = HashMap::new();

        if all_regions {
            let mut supplied: BTreeMap<(u32, String), (u32, i64, i64)> = BTreeMap::new();
            let mut active_regions: BTreeSet<u32> = BTreeSet::new();
            for (&(region, raw), &(friendly, enemy)) in &self.scores_map {
                let invalid = friendly.is_none_or(|v| v < 0) || enemy.is_none_or(|v| v < 0);
                let Some(tag) = self.cached_by_id.get(&raw).cloned() else {
                    continue;
                };
                if invalid {
                    active_regions.insert(region);
                    continue;
                }
                let (f, e) = (friendly.unwrap_or(0), enemy.unwrap_or(0));
                if f > 0 || e > 0 {
                    active_regions.insert(region);
                }
                supplied
                    .entry((region, tag))
                    .and_modify(|old| {
                        if raw > old.0 {
                            *old = (raw, f, e);
                        }
                    })
                    .or_insert((raw, f, e));
            }
            let mut region_pairs: BTreeMap<u32, Vec<Pair>> = BTreeMap::new();
            for ((region, tag), (raw, friendly, enemy)) in supplied {
                region_pairs.entry(region).or_default().push(Pair { tag, raw, friendly, enemy });
            }
            let mut next_rows: BTreeMap<RowId, (RowKey, Vec<Cell>)> = BTreeMap::new();
            let mut readings: BTreeMap<RowId, Reading> = BTreeMap::new();
            self.region_rows.clear();
            self.region_series.clear();
            for region in active_regions {
                let pairs = region_pairs.get(&region).map(Vec::as_slice);
                let cell = composed.cell(pairs);
                let region_label = Cell::Text(self.region_name_for(region));
                let mut r_ids = Vec::new();
                match cell {
                    compose::Cell::Sides(sides_cell) => {
                        let by_raw: HashMap<u32, &Pair> = pairs.into_iter().flatten().map(|p| (p.raw, p)).collect();
                        for (pos, _, raw) in sides_cell.parts {
                            let side = &sides[pos as usize];
                            let (side_name, side_paint) = side_meta
                                .entry(pos)
                                .or_insert_with(|| self.side_name_and_paint(side, &factions, &tokens, &faction_leaders, &tag_slot, held))
                                .clone();
                            let (score_cell, reading) = match by_raw.get(&raw) {
                                Some(pair) => (Cell::Value(Fixed::from_i64(pair.friendly, 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)), Reading::Value(pair.friendly)),
                                None => (Cell::Value(Value::NotRecorded(reason(SIDE_SCORE_UNKNOWN))), Reading::Missing(Arc::from(SIDE_SCORE_UNKNOWN))),
                            };
                            let faction_cell = side.faction.map_or(Cell::Empty, |id| count(Some(id as i64), None, None));
                            let key_cell = Text::new(side.key.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                            let id = side_row_id(region, side, &tag_slot);
                            let row_key = RowKey::new(format!("{region}>{}", side.key));
                            r_ids.push(id);
                            readings.insert(id, reading);
                            next_rows.insert(
                                id,
                                (row_key, vec![count(Some(i64::from(region)), None, None), region_label.clone(), key_cell, Cell::Text(side_name), side_paint, score_cell, faction_cell, excluded.clone(), series_cell(id)]),
                            );
                        }
                        for pos in sides_cell.unknown {
                            let side = &sides[pos as usize];
                            let (side_name, side_paint) = side_meta
                                .entry(pos)
                                .or_insert_with(|| self.side_name_and_paint(side, &factions, &tokens, &faction_leaders, &tag_slot, held))
                                .clone();
                            let faction_cell = side.faction.map_or(Cell::Empty, |id| count(Some(id as i64), None, None));
                            let key_cell = Text::new(side.key.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                            let id = side_row_id(region, side, &tag_slot);
                            let row_key = RowKey::new(format!("{region}>{}", side.key));
                            r_ids.push(id);
                            readings.insert(id, Reading::Missing(Arc::from(SIDE_SCORE_UNKNOWN)));
                            next_rows.insert(
                                id,
                                (
                                    row_key,
                                    vec![
                                        count(Some(i64::from(region)), None, None),
                                        region_label.clone(),
                                        key_cell,
                                        Cell::Text(side_name),
                                        side_paint,
                                        Cell::Value(Value::NotRecorded(reason(SIDE_SCORE_UNKNOWN))),
                                        faction_cell,
                                        excluded.clone(),
                                        series_cell(id),
                                    ],
                                ),
                            );
                        }
                    }
                    compose::Cell::Reason(why) => {
                        let key_cell = Text::new("*").map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                        let id = (region, KIND_REASON, 0);
                        r_ids.push(id);
                        readings.insert(id, Reading::Missing(Arc::from(why)));
                        next_rows.insert(
                            id,
                            (
                                RowKey::new(format!("{region}>*")),
                                vec![
                                    count(Some(i64::from(region)), None, None),
                                    region_label,
                                    key_cell,
                                    Cell::Empty,
                                    Cell::Empty,
                                    Cell::Value(Value::NotRecorded(reason(why))),
                                    Cell::Empty,
                                    excluded.clone(),
                                    series_cell(id),
                                ],
                            ),
                        );
                    }
                    compose::Cell::View { .. } => {}
                }
                if !r_ids.is_empty() {
                    r_ids.sort_unstable();
                    r_ids.dedup();
                    self.region_rows.insert(region, r_ids);
                }
            }
            let gone: Vec<RowId> = self.shown.ids().filter(|id| !next_rows.contains_key(id)).collect();
            for id in gone {
                self.shown.remove(id);
            }
            for (id, (key, cells)) in next_rows {
                self.shown.set(id, key, cells);
            }
            self.shown.populate(Population::default());
            let keyed: Option<BTreeMap<u64, Reading>> = readings.into_iter().map(|((region, kind, id), reading)| series_key(region, kind, id).map(|key| (key, reading))).collect();
            match keyed {
                None => {
                    self.last_unkeyed = true;
                    self.series.dark(Dark::Blind(Arc::from(UNKEYED)));
                }
                Some(keyed) => {
                    self.last_unkeyed = false;
                    self.series.lit();
                    let gone: Vec<u64> = self.series.keys().filter(|key| !keyed.contains_key(key)).collect();
                    for key in gone {
                        self.series.gone(key);
                    }
                    for (key, reading) in keyed {
                        self.region_series.entry(split_series_key(key).0).or_default().push(key);
                        self.series.set(key, reading);
                    }
                }
            }
        } else if !dirty_regions.is_empty() {
            let mut unkeyed = false;
            let mut region_updates: Vec<(u32, BTreeMap<RowId, (RowKey, Vec<Cell>)>, Vec<(u64, Reading)>)> = Vec::with_capacity(dirty_regions.len());
            for region in dirty_regions {
                let mut supplied: HashMap<String, (u32, i64, i64)> = HashMap::new();
                let mut active = false;
                for (&(_, raw), &(friendly, enemy)) in self.scores_map.range((region, 0)..=(region, u32::MAX)) {
                    let invalid = friendly.is_none_or(|v| v < 0) || enemy.is_none_or(|v| v < 0);
                    let Some(tag) = self.cached_by_id.get(&raw) else {
                        continue;
                    };
                    if invalid {
                        active = true;
                        continue;
                    }
                    let (f, e) = (friendly.unwrap_or(0), enemy.unwrap_or(0));
                    if f > 0 || e > 0 {
                        active = true;
                    }
                    supplied
                        .entry(tag.clone())
                        .and_modify(|old| {
                            if raw > old.0 {
                                *old = (raw, f, e);
                            }
                        })
                        .or_insert((raw, f, e));
                }
                let mut r_rows: BTreeMap<RowId, (RowKey, Vec<Cell>)> = BTreeMap::new();
                let mut r_readings: BTreeMap<RowId, Reading> = BTreeMap::new();
                if active {
                    let mut pairs: Vec<Pair> = supplied.into_iter().map(|(tag, (raw, friendly, enemy))| Pair { tag, raw, friendly, enemy }).collect();
                    pairs.sort_unstable_by(|a, b| a.tag.cmp(&b.tag));
                    let pairs_opt = (!pairs.is_empty()).then_some(pairs.as_slice());
                    let cell = composed.cell(pairs_opt);
                    let region_label = Cell::Text(self.region_name_for(region));
                    match cell {
                        compose::Cell::Sides(sides_cell) => {
                            let by_raw: HashMap<u32, &Pair> = pairs.iter().map(|p| (p.raw, p)).collect();
                            for (pos, _, raw) in sides_cell.parts {
                                let side = &sides[pos as usize];
                                let (side_name, side_paint) = side_meta
                                    .entry(pos)
                                    .or_insert_with(|| self.side_name_and_paint(side, &factions, &tokens, &faction_leaders, &tag_slot, held))
                                    .clone();
                                let (score_cell, reading) = match by_raw.get(&raw) {
                                    Some(pair) => (Cell::Value(Fixed::from_i64(pair.friendly, 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)), Reading::Value(pair.friendly)),
                                    None => (Cell::Value(Value::NotRecorded(reason(SIDE_SCORE_UNKNOWN))), Reading::Missing(Arc::from(SIDE_SCORE_UNKNOWN))),
                                };
                                let faction_cell = side.faction.map_or(Cell::Empty, |id| count(Some(id as i64), None, None));
                                let key_cell = Text::new(side.key.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                                let id = side_row_id(region, side, &tag_slot);
                                let row_key = RowKey::new(format!("{region}>{}", side.key));
                                r_readings.insert(id, reading);
                                r_rows.insert(
                                    id,
                                    (row_key, vec![count(Some(i64::from(region)), None, None), region_label.clone(), key_cell, Cell::Text(side_name), side_paint, score_cell, faction_cell, excluded.clone(), series_cell(id)]),
                                );
                            }
                            for pos in sides_cell.unknown {
                                let side = &sides[pos as usize];
                                let (side_name, side_paint) = side_meta
                                    .entry(pos)
                                    .or_insert_with(|| self.side_name_and_paint(side, &factions, &tokens, &faction_leaders, &tag_slot, held))
                                    .clone();
                                let faction_cell = side.faction.map_or(Cell::Empty, |id| count(Some(id as i64), None, None));
                                let key_cell = Text::new(side.key.as_str()).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                                let id = side_row_id(region, side, &tag_slot);
                                let row_key = RowKey::new(format!("{region}>{}", side.key));
                                r_readings.insert(id, Reading::Missing(Arc::from(SIDE_SCORE_UNKNOWN)));
                                r_rows.insert(
                                    id,
                                    (
                                        row_key,
                                        vec![
                                            count(Some(i64::from(region)), None, None),
                                            region_label.clone(),
                                            key_cell,
                                            Cell::Text(side_name),
                                            side_paint,
                                            Cell::Value(Value::NotRecorded(reason(SIDE_SCORE_UNKNOWN))),
                                            faction_cell,
                                            excluded.clone(),
                                            series_cell(id),
                                        ],
                                    ),
                                );
                            }
                        }
                        compose::Cell::Reason(why) => {
                            let key_cell = Text::new("*").map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)));
                            let id = (region, KIND_REASON, 0);
                            r_readings.insert(id, Reading::Missing(Arc::from(why)));
                            r_rows.insert(
                                id,
                                (
                                    RowKey::new(format!("{region}>*")),
                                    vec![
                                        count(Some(i64::from(region)), None, None),
                                        region_label,
                                        key_cell,
                                        Cell::Empty,
                                        Cell::Empty,
                                        Cell::Value(Value::NotRecorded(reason(why))),
                                        Cell::Empty,
                                        excluded.clone(),
                                        series_cell(id),
                                    ],
                                ),
                            );
                        }
                        compose::Cell::View { .. } => {}
                    }
                }
                let mut s_pairs = Vec::with_capacity(r_readings.len());
                for ((r, kind, id), reading) in r_readings {
                    match series_key(r, kind, id) {
                        Some(k) => s_pairs.push((k, reading)),
                        None => unkeyed = true,
                    }
                }
                region_updates.push((region, r_rows, s_pairs));
            }
            if unkeyed {
                self.last_unkeyed = true;
                self.series.dark(Dark::Blind(Arc::from(UNKEYED)));
                for (region, r_rows, _) in region_updates {
                    for old_id in self.region_rows.remove(&region).unwrap_or_default() {
                        if !r_rows.contains_key(&old_id) {
                            self.shown.remove(old_id);
                        }
                    }
                    let new_ids: Vec<RowId> = r_rows.keys().copied().collect();
                    for (id, (key, cells)) in r_rows {
                        self.shown.set(id, key, cells);
                    }
                    if !new_ids.is_empty() {
                        self.region_rows.insert(region, new_ids);
                    }
                }
            } else {
                self.series.lit();
                for (region, r_rows, s_pairs) in region_updates {
                    for old_id in self.region_rows.remove(&region).unwrap_or_default() {
                        if !r_rows.contains_key(&old_id) {
                            self.shown.remove(old_id);
                        }
                    }
                    let new_ids: Vec<RowId> = r_rows.keys().copied().collect();
                    for (id, (key, cells)) in r_rows {
                        self.shown.set(id, key, cells);
                    }
                    if !new_ids.is_empty() {
                        self.region_rows.insert(region, new_ids);
                    }
                    let new_skeys: Vec<u64> = s_pairs.iter().map(|&(k, _)| k).collect();
                    for old_k in self.region_series.remove(&region).unwrap_or_default() {
                        if !new_skeys.contains(&old_k) {
                            self.series.gone(old_k);
                        }
                    }
                    for (k, reading) in s_pairs {
                        self.series.set(k, reading);
                    }
                    if !new_skeys.is_empty() {
                        self.region_series.insert(region, new_skeys);
                    }
                }
            }
        }
        self.cached_sides = sides;
        self.cached_tag_slot = tag_slot;
        self.cached_faction_leaders = faction_leaders;
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        let series = std::mem::replace(&mut self.series, SeriesOut::new(SIDE_ABSENT));
        *self = Self::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.series = series;
        self.refused = true;
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.gap(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
