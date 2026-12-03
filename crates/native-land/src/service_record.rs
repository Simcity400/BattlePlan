use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::log::{Birth, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::LandBattleKey;
use game_model::division_career::{
    BATTLE_TITLE, HISTORY_AWARDS, HISTORY_OPERATION, HISTORY_OPERATION_EXCELLED, HISTORY_SUMMARY, STATUS_TOOK_PART, dotted_date, history_division, history_event_key, history_list, history_status,
    single_side_country,
};
use replay_data::rows::{DivisionEventRow, SunkShipEntry, TableId, TagHolderRow};
use widget_core::model::{Cell, CodecError, Reader, RowKey, Writer};
use widget_core::{Text, TextValue, Value};

use crate::division_log::{CREATED_LABEL, PlaceTables, event_status, resolve_place};
use crate::division_name;
use crate::template;

pub const DIVISION: usize = 0;
pub const KIND: usize = 1;
pub const ART: usize = 2;
pub const DATE: usize = 3;
pub const TITLE: usize = 4;
pub const STATUS: usize = 5;
pub const OWNER: usize = 6;
pub const OTHER: usize = 7;
pub const PLACE: usize = 8;
pub const BATTLE_KEY: usize = 9;

pub fn battle_key(occurrence: &dataset::log::Occurrence) -> Option<LandBattleKey> {
    match occurrence.cells.get(BATTLE_KEY) {
        Some(Cell::Key(key)) => LandBattleKey::parse(key.as_str()),
        _ => None,
    }
}

pub const KIND_BATTLE: &str = "battle";
pub const KIND_CAREER: &str = "career";
pub const KIND_AWARD: &str = "award";
pub const KIND_CREATED: &str = "created";
pub const KIND_REMOVED: &str = "removed";

pub static SERVICE_RECORD: Descriptor = Descriptor {
    name: "land.service-record",
    version: 1,
    title: "Division service record",
    shape: Shape::Log,
    key: "One occurrence for every recorded battle participation, history career entry, medal award, creation or removal of a division, indexed by division id for all, career and awards filtering",
    columns: &[
        ColumnSpec::new("division", CellKind::Text, "The division's recorded 64-bit id; indexed for filtering all entries of a division").label("Division").indexed(),
        ColumnSpec::new("kind", CellKind::Text, "Entry kind (battle, career, award, created, removed); indexed by division id on non-award entries for career filtering").label("Kind").indexed(),
        ColumnSpec::new("art", CellKind::Art, "The entry's artwork (medal sprite and frame, land battle icon, or division counter); indexed by division id on award entries for awards filtering").label("Art").indexed(),
        ColumnSpec::new("date", CellKind::Value, "The game hour the entry occurred").label("Date"),
        ColumnSpec::new("title", CellKind::Text, "The entry's title (Land battle, medal name, career event description, First seen, or Division removed)").label("Entry"),
        ColumnSpec::new("status", CellKind::Text, "The entry's status (Awarded, Took part, Cited, or removal cause)").label("Status"),
        ColumnSpec::new("owner", CellKind::Value, "The division owner's holder slot at the entry's observation hour").label("Country"),
        ColumnSpec::new("other", CellKind::Value, "The opposing, killing, or target country's holder slot when recorded").label("Other"),
        ColumnSpec::new("place", CellKind::Text, "The province or state name where the entry happened; not applicable on awards").label("Place"),
        ColumnSpec::new("battle-key", CellKind::Text, "Canonical land battle key on battle entries for battle-detail links").label("Battle"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where TagHolders, Divisions, DivisionHistory, LandCombats, LandBattles or DivisionEvents is not complete, or that no session recorded, is dark and placed as a gap; missing medal icons, localisation, opponents or places are shown as not recorded or partial naming why",
};

const LINKS: usize = 2;
const PROVINCES: usize = 3;
const PROVINCE_NAMES: usize = 4;
const STATES: usize = 5;
const DIVISIONS: usize = 6;
const HISTORY: usize = 7;
const BATTLES: usize = 8;
const COMBATS: usize = 9;
const COMBAT_SIDES: usize = 10;
const EVENTS: usize = 11;
const LEXICAL: usize = 12;

const HISTORY_FIELDS: [&str; 14] = [
    "available",
    "name",
    "custom_name",
    "kind",
    "target_country",
    "hour",
    "medal_token",
    "medal_definition",
    "medal_count",
    "medal_enabled",
    "multiplier",
    "orders",
    "provinces",
    "sunk_ship",
];

const COMBAT_FIELDS: [&str; 3] = ["province", "attackers", "defenders"];
const SIDE_FIELDS: [&str; 4] = ["attacker_primary", "attacker_secondary", "defender_primary", "defender_secondary"];
const EVENT_FIELDS: [&str; 9] = ["disposition", "cause", "slot", "native_hour", "province", "icon_unit", "icon_custom", "icon_name", "killer_slot"];

const INPUTS: [Input; 13] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
    Input { table: TableId::Divisions, columns: &["roster_owner", "expeditionary_owner"], keyed: true },
    Input { table: TableId::DivisionHistory, columns: &HISTORY_FIELDS, keyed: false },
    Input { table: TableId::LandBattles, columns: &["start_hour"], keyed: true },
    Input { table: TableId::LandCombats, columns: &COMBAT_FIELDS, keyed: true },
    Input { table: TableId::LandCombatSides, columns: &SIDE_FIELDS, keyed: true },
    Input { table: TableId::DivisionEvents, columns: &EVENT_FIELDS, keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SERVICE_RECORD,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(ServiceRecord::new(facts))
}

const BATTLE_SPRITE: &str = "GFX_landbattle_strip";
const NO_OWNER: &str = "Division owner was not recorded for this entry";
const NO_OTHER: &str = "No other country applies to this entry";
const NO_PLACE_FOR_AWARD: &str = "Does not apply to an award";
const NO_STATUS: &str = "No status applies to this entry";
const NO_MEDAL_TOKEN: &str = "The award's medal identity was not recorded";
const NO_PROVINCE: &str = "Place not recorded";

struct Fields {
    link: usize,
    province_state: usize,
    province_name: usize,
    state_owner_country: usize,
    state_custom: usize,
    state_owner: usize,
    div_roster: usize,
    div_exped: usize,
    hist: [usize; 14],
    battle_start: usize,
    combat: [usize; 3],
    sides: [usize; 4],
    event: [usize; 9],
    literal: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            province_state: fold::column(TableId::Provinces, "state"),
            province_name: fold::column(TableId::ProvinceNames, "name"),
            state_owner_country: fold::column(TableId::States, "owner"),
            state_custom: fold::column(TableId::States, "custom_name"),
            state_owner: fold::column(TableId::States, "owner_name"),
            div_roster: fold::column(TableId::Divisions, "roster_owner"),
            div_exped: fold::column(TableId::Divisions, "expeditionary_owner"),
            hist: HISTORY_FIELDS.map(|f| fold::column(TableId::DivisionHistory, f)),
            battle_start: fold::column(TableId::LandBattles, "start_hour"),
            combat: COMBAT_FIELDS.map(|f| fold::column(TableId::LandCombats, f)),
            sides: SIDE_FIELDS.map(|f| fold::column(TableId::LandCombatSides, f)),
            event: EVENT_FIELDS.map(|f| fold::column(TableId::DivisionEvents, f)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
        }
    }
}

pub struct ServiceRecord {
    out: LogOut,
    holding: Holding,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    participated: Kept<(u64, i32, u64), ()>,
    emitted_history: Kept<u128, i32>,
    was_dark: bool,
    told: handover::Scalars,
}

const SCALARS: u8 = handover::OWN;
const PARTICIPATED: u8 = handover::OWN + 1;
const EMITTED_HISTORY: u8 = handover::OWN + 2;

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn put_date(date: &i32, w: &mut Writer) {
    w.i64(i64::from(*date));
}

fn date_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

impl ServiceRecord {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&SERVICE_RECORD),
            holding: Holding::default(),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            fields: Fields::new(),
            participated: Kept::new(),
            emitted_history: Kept::new(),
            was_dark: true,
            told: handover::Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.was_dark))
    }

    fn slot_of_country(&self, raw: u32, links: &In<'_>) -> Option<u32> {
        if raw == 0 {
            return None;
        }
        if let Some(slot) = self.holding.slots_of_id(raw).find(|&slot| self.holding.held(slot)) {
            return Some(slot);
        }
        links
            .complete()
            .then(|| links.find(u128::from(raw)).and_then(|row| links.number(self.fields.link, row)).and_then(|v| u32::try_from(v).ok()))
            .flatten()
    }

    fn division_owner_slot(&self, division: u64, divisions: &In<'_>, links: &In<'_>) -> Option<u32> {
        let row = divisions.find(u128::from(division))?;
        let roster = divisions.number(self.fields.div_roster, row).unwrap_or(0);
        let exped = divisions.number(self.fields.div_exped, row).unwrap_or(0);
        let owner = u32::try_from(if i32::try_from(exped).unwrap_or(0) > 0 { exped } else { roster }).unwrap_or(0);
        self.slot_of_country(owner, links)
    }

    fn tag_of_slot(&self, slot: u32) -> Option<&str> {
        match self.holding.holder(slot)? {
            fold::Holder::One { tag, .. } => Some(tag),
            fold::Holder::Many(_) => None,
        }
    }

    fn province_list(&self, names: &[String]) -> Result<String, String> {
        match names {
            [] => Ok(String::new()),
            [one] => Ok(one.clone()),
            [first, second] => match self.names.format("HISTORY_PROVINCE_LIST_TWO_ITEMS", &[("FIRST", Arg::Text(first)), ("SECOND", Arg::Text(second))]) {
                Ok(Some(text)) => Ok(text),
                _ => Ok(format!("{first}, {second}")),
            },
            _ => {
                let sep = self.names.format("HISTORY_PROVINCE_LIST_TWO_PLUS_ITEMS_SEPARATOR", &[]).ok().flatten().unwrap_or_else(|| ", ".to_owned());
                let last_sep = self.names.format("HISTORY_PROVINCE_LIST_TWO_PLUS_ITEMS_LATTER_SEPARATOR", &[]).ok().flatten().unwrap_or_else(|| ", ".to_owned());
                let (final_item, preceding) = names.split_last().expect("at least three items");
                Ok(format!("{}{}{}", preceding.join(&sep), last_sep, final_item))
            }
        }
    }

    fn describe_career(&self, history: &In<'_>, slot: u32, links: &In<'_>, provinces: &In<'_>, province_names: &In<'_>, states: &In<'_>) -> TextValue {
        if let Some(Ok(Some(ship))) = history.opaque::<Option<SunkShipEntry>>(self.fields.hist[13], slot) {
            return match std::str::from_utf8(&ship.ship_name).ok().and_then(|s| Text::new(s).ok()) {
                Some(text) => TextValue::Known(text),
                None => TextValue::NotRecorded(reason("Sunk ship name is not valid text")),
            };
        }
        let kind = history.number(self.fields.hist[3], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(-1);
        let subject_bytes = history.text(self.fields.hist[1], slot).unwrap_or_default();
        let raw_subject = match std::str::from_utf8(subject_bytes) {
            Ok(s) => s,
            Err(_) => return TextValue::NotRecorded(reason("Entry subject is not UTF-8")),
        };
        let subject = if raw_subject.is_empty() {
            String::new()
        } else {
            self.names.text(raw_subject).text().map_or_else(|| raw_subject.to_owned(), |t| t.as_str().to_owned())
        };
        if matches!(kind, HISTORY_OPERATION | HISTORY_OPERATION_EXCELLED) && !subject.is_empty() {
            return Text::new(subject).map_or_else(|_| TextValue::NotRecorded(reason("Entry subject is blank")), TextValue::Known);
        }
        let custom_bytes = history.text(self.fields.hist[2], slot).unwrap_or_default();
        let key_bytes = match history_event_key(kind, custom_bytes) {
            Ok(bytes) => bytes,
            Err(why) => return TextValue::NotRecorded(reason(&why)),
        };
        let Ok(key) = std::str::from_utf8(key_bytes) else {
            return TextValue::NotRecorded(reason("Division history event key is not UTF-8"));
        };
        let target_raw = history.number(self.fields.hist[4], slot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
        let country = if target_raw == 0 {
            String::new()
        } else if let Some(target_slot) = self.slot_of_country(target_raw, links)
            && let Some(tag) = self.tag_of_slot(target_slot)
        {
            self.names.text(tag).text().map_or_else(|| tag.to_owned(), |t| t.as_str().to_owned())
        } else {
            return TextValue::NotRecorded(reason("The entry's country is not recorded"));
        };
        let prov_ids = match history.u32s(self.fields.hist[12], slot) {
            Some(Ok(list)) => list,
            Some(Err(why)) => return TextValue::NotRecorded(reason(&format!("History provinces are unreadable: {why}"))),
            None => Vec::new(),
        };
        let place_tables = PlaceTables {
            holding: &self.holding,
            links,
            link_col: self.fields.link,
            provinces,
            province_state_col: self.fields.province_state,
            province_names,
            province_name_col: self.fields.province_name,
            states,
            state_owner_country_col: self.fields.state_owner_country,
            state_custom_col: self.fields.state_custom,
            state_owner_col: self.fields.state_owner,
        };
        let prov_names: Vec<String> = prov_ids
            .iter()
            .map(|&id| {
                let resolved = resolve_place(Some(id), &place_tables, &self.names, &self.definitions);
                resolved.text().map_or_else(|| format!("Province {id}"), |t| t.as_str().to_owned())
            })
            .collect();
        let province = self.province_list(&prov_names).unwrap_or_default();
        let entry_hour = history.number(self.fields.hist[5], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
        let date = dotted_date(entry_hour);
        let multiplier = history.number(self.fields.hist[10], slot).unwrap_or(0);
        let medal_count = history.number(self.fields.hist[8], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
        let orders = history.number(self.fields.hist[11], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
        self.names.text_with(
            key,
            &[
                ("DATE", Arg::Text(&date)),
                ("SUBJECT", Arg::Text(&subject)),
                ("TARGET_COUNTRY", Arg::Text(&country)),
                ("PROVINCE", Arg::Text(&province)),
                ("VALUE", Arg::Fixed5(multiplier)),
                ("AMOUNT", Arg::Int(medal_count)),
                ("ORDERS", Arg::Int(orders)),
            ],
        )
    }
}

fn slot_cell(slot: Option<u32>, missing: &str) -> Cell {
    match slot {
        Some(slot) => Cell::Int(i64::from(slot)),
        None => Cell::Text(TextValue::NotRecorded(reason(missing))),
    }
}

fn other_cell(slot: Option<u32>) -> Cell {
    match slot {
        Some(slot) => Cell::Int(i64::from(slot)),
        None => Cell::Value(Value::NotApplicable(reason(NO_OTHER))),
    }
}

impl Stream for ServiceRecord {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.holding = Holding::default();
        }
        let _ = self.holding.update(&at.input(0), &at.input(1));
        let links = at.input(LINKS);
        let provinces = at.input(PROVINCES);
        let province_names = at.input(PROVINCE_NAMES);
        let states = at.input(STATES);
        let divisions = at.input(DIVISIONS);
        let history = at.input(HISTORY);
        let battles = at.input(BATTLES);
        let combats = at.input(COMBATS);
        let sides = at.input(COMBAT_SIDES);
        let events = at.input(EVENTS);
        let lexical = at.input(LEXICAL);

        if let Some(why) = self.holding.refused() {
            self.was_dark = true;
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        for (table, id) in [
            (divisions, TableId::Divisions),
            (history, TableId::DivisionHistory),
            (combats, TableId::LandCombats),
            (battles, TableId::LandBattles),
            (events, TableId::DivisionEvents),
        ] {
            if !table.complete() {
                self.was_dark = true;
                self.out.dark(Dark::Blind(Arc::from(table.refusal(id))));
                return;
            }
        }
        self.out.lit();
        let rescan = self.was_dark;
        self.was_dark = false;

        let mut pending: Vec<((i32, u8, u64, u128), Vec<(u8, u64)>, Vec<Cell>)> = Vec::new();

        let combat_keys: Vec<u128> = if rescan || (combats.whole && !combats.resumed) || combats.moved || (battles.whole && !battles.resumed) || battles.moved {
            combats.rows().into_iter().map(|(_, k)| k).collect()
        } else {
            let mut set: BTreeSet<u128> = combats.touched().into_iter().map(|(_, k)| k).collect();
            set.extend(battles.touched().into_iter().map(|(_, k)| k));
            set.into_iter().collect()
        };
        for combat_key in combat_keys {
            let (Some(combat_slot), Some(battle_slot)) = (combats.find(combat_key), battles.find(combat_key)) else {
                continue;
            };
            let Some(start_hour) = battles.number(self.fields.battle_start, battle_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let combat_id = combat_key as u64;
            let province = combats.number(self.fields.combat[0], combat_slot).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
            let (att_other, def_other) = if sides.complete()
                && let Some(side_slot) = sides.find(combat_key)
            {
                let ap = sides.u32s(self.fields.sides[0], side_slot).and_then(Result::ok).unwrap_or_default();
                let as_ = sides.u32s(self.fields.sides[1], side_slot).and_then(Result::ok).unwrap_or_default();
                let dp = sides.u32s(self.fields.sides[2], side_slot).and_then(Result::ok).unwrap_or_default();
                let ds = sides.u32s(self.fields.sides[3], side_slot).and_then(Result::ok).unwrap_or_default();
                let att = single_side_country(&ap, &as_).and_then(|c| self.slot_of_country(c, &links));
                let def = single_side_country(&dp, &ds).and_then(|c| self.slot_of_country(c, &links));
                (def, att)
            } else {
                (None, None)
            };
            let place_tables = PlaceTables {
                holding: &self.holding,
                links: &links,
                link_col: self.fields.link,
                provinces: &provinces,
                province_state_col: self.fields.province_state,
                province_names: &province_names,
                province_name_col: self.fields.province_name,
                states: &states,
                state_owner_country_col: self.fields.state_owner_country,
                state_custom_col: self.fields.state_custom,
                state_owner_col: self.fields.state_owner,
            };
            let place = resolve_place(province, &place_tables, &self.names, &self.definitions);
            let battle_key = LandBattleKey { combat: combat_id, start_hour, result_only_hour: None }.encode();
            for (col, other_slot) in [(self.fields.combat[1], att_other), (self.fields.combat[2], def_other)] {
                let Some(Ok(participants)) = combats.u64s(col, combat_slot) else { continue };
                for div_id in participants {
                    if self.participated.contains_key(&(combat_id, start_hour, div_id)) {
                        continue;
                    }
                    self.participated.insert((combat_id, start_hour, div_id), ());
                    let owner_slot = self.division_owner_slot(div_id, &divisions, &links);
                    let cells = vec![
                        Cell::Key(RowKey::new(div_id.to_string())),
                        Cell::Text(template::known(KIND_BATTLE)),
                        Cell::Art(dataset::art::sprite_frame(BATTLE_SPRITE, 0, BATTLE_TITLE)),
                        Cell::Int(i64::from(at.hour)),
                        Cell::Text(template::known(BATTLE_TITLE)),
                        Cell::Text(template::known(STATUS_TOOK_PART)),
                        slot_cell(owner_slot, NO_OWNER),
                        other_cell(other_slot),
                        Cell::Text(place.clone()),
                        Cell::Key(RowKey::new(battle_key.clone())),
                    ];
                    let index = vec![(DIVISION as u8, div_id), (KIND as u8, div_id)];
                    pending.push(((at.hour, 1, div_id, combat_key), index, cells));
                }
            }
        }

        if !rescan && (!history.whole || history.resumed) && !history.moved && !history.deleted().is_empty() {
            let available_summaries: BTreeSet<u64> = history
                .rows()
                .into_iter()
                .filter(|&(slot, key)| history_list(key) == HISTORY_SUMMARY && history.number(self.fields.hist[0], slot).unwrap_or(0) != 0)
                .map(|(_, key)| history_division(key))
                .collect();
            for &(_, key) in history.deleted() {
                let div = history_division(key);
                if history_list(key) != HISTORY_SUMMARY && divisions.find(u128::from(div)).is_some() && available_summaries.contains(&div) {
                    self.emitted_history.remove(&key);
                }
            }
        }
        let history_candidates: Vec<(u32, u128)> = if rescan || (history.whole && !history.resumed) || history.moved { history.rows() } else { history.touched() };
        for (slot, key) in history_candidates {
            let list = history_list(key);
            if list == HISTORY_SUMMARY {
                continue;
            }
            let is_award = list == HISTORY_AWARDS;
            if is_award && history.number(self.fields.hist[9], slot).unwrap_or(0) == 0 {
                continue;
            }
            let Some(date) = history.number(self.fields.hist[5], slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            if self.emitted_history.get(&key) == Some(&date) {
                continue;
            }
            self.emitted_history.insert(key, date);
            let div_id = history_division(key);
            let owner_slot = self.division_owner_slot(div_id, &divisions, &links);
            let kind_code = history.number(self.fields.hist[3], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(-1);
            let status = match history_status(is_award, kind_code) {
                Some(label) => template::known(label),
                None => TextValue::NotApplicable(reason(NO_STATUS)),
            };
            let target_raw = history.number(self.fields.hist[4], slot).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            let other_slot = self.slot_of_country(target_raw, &links);
            if is_award {
                let token_opt = history.number(self.fields.hist[6], slot).and_then(|v| i32::try_from(v).ok());
                let def_opt = history.number(self.fields.hist[7], slot).and_then(|v| i32::try_from(v).ok());
                let (title, art) = match token_opt {
                    Some(token) => match template::literal(&lexical, self.fields.literal, token as u32) {
                        Ok(spelling) => {
                            let named = self.names.text(&spelling);
                            let short = named.text().map_or(spelling.as_str(), |t| t.as_str());
                            let art = division_name::resolve_medal_art(&self.definitions, def_opt, &spelling, short).ok();
                            (named, art)
                        }
                        Err(why) => (TextValue::NotRecorded(reason(&why)), None),
                    },
                    None => (TextValue::NotRecorded(reason(NO_MEDAL_TOKEN)), None),
                };
                let cells = vec![
                    Cell::Key(RowKey::new(div_id.to_string())),
                    Cell::Text(template::known(KIND_AWARD)),
                    art.map_or(Cell::Empty, Cell::Art),
                    Cell::Int(i64::from(date)),
                    Cell::Text(title),
                    Cell::Text(status),
                    slot_cell(owner_slot, NO_OWNER),
                    other_cell(other_slot),
                    Cell::Text(TextValue::NotApplicable(reason(NO_PLACE_FOR_AWARD))),
                    Cell::Empty,
                ];
                let index = vec![(DIVISION as u8, div_id), (ART as u8, div_id)];
                pending.push(((date, 3, div_id, key), index, cells));
            } else {
                let title = self.describe_career(&history, slot, &links, &provinces, &province_names, &states);
                let first_province = history.u32s(self.fields.hist[12], slot).and_then(Result::ok).and_then(|list| list.first().copied()).filter(|&p| p != 0);
                let place_tables = PlaceTables {
                    holding: &self.holding,
                    links: &links,
                    link_col: self.fields.link,
                    provinces: &provinces,
                    province_state_col: self.fields.province_state,
                    province_names: &province_names,
                    province_name_col: self.fields.province_name,
                    states: &states,
                    state_owner_country_col: self.fields.state_owner_country,
                    state_custom_col: self.fields.state_custom,
                    state_owner_col: self.fields.state_owner,
                };
                let place = match first_province {
                    Some(p) => resolve_place(Some(p), &place_tables, &self.names, &self.definitions),
                    None => TextValue::NotRecorded(reason(NO_PROVINCE)),
                };
                let cells = vec![
                    Cell::Key(RowKey::new(div_id.to_string())),
                    Cell::Text(template::known(KIND_CAREER)),
                    Cell::Art(dataset::art::sprite_frame(BATTLE_SPRITE, 0, BATTLE_TITLE)),
                    Cell::Int(i64::from(date)),
                    Cell::Text(title),
                    Cell::Text(status),
                    slot_cell(owner_slot, NO_OWNER),
                    other_cell(other_slot),
                    Cell::Text(place),
                    Cell::Empty,
                ];
                let index = vec![(DIVISION as u8, div_id), (KIND as u8, div_id)];
                pending.push(((date, 2, div_id, key), index, cells));
            }
        }

        let event_candidates: Vec<(u32, u128)> = if events.whole { events.rows() } else { events.touched() };
        for (slot, key) in event_candidates {
            let kind = (key >> 96) as u8;
            let row_hour = (key >> 64) as u32 as i32;
            if row_hour != at.hour || kind == DivisionEventRow::VANISHED {
                continue;
            }
            let div_id = key as u64;
            let date = events.number(self.fields.event[3], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            let created = kind == DivisionEventRow::CREATED;
            let owner_slot = events.number(self.fields.event[2], slot).and_then(|v| u32::try_from(v).ok()).filter(|&s| s != TagHolderRow::NONE);
            let killer_slot = events.number(self.fields.event[8], slot).and_then(|v| u32::try_from(v).ok()).filter(|&s| s != TagHolderRow::NONE);
            let province = events.number(self.fields.event[4], slot).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
            let place_tables = PlaceTables {
                holding: &self.holding,
                links: &links,
                link_col: self.fields.link,
                provinces: &provinces,
                province_state_col: self.fields.province_state,
                province_names: &province_names,
                province_name_col: self.fields.province_name,
                states: &states,
                state_owner_country_col: self.fields.state_owner_country,
                state_custom_col: self.fields.state_custom,
                state_owner_col: self.fields.state_owner,
            };
            let place = resolve_place(province, &place_tables, &self.names, &self.definitions);
            let counter = template::counter(
                events.number(self.fields.event[5], slot).unwrap_or(0),
                events.text(self.fields.event[7], slot).unwrap_or_default(),
                events.number(self.fields.event[6], slot).unwrap_or(-1),
            );
            let (kind_label, title, status, order_group) = if created {
                (KIND_CREATED, template::known(CREATED_LABEL), TextValue::NotApplicable(reason(NO_STATUS)), 0u8)
            } else {
                (
                    KIND_REMOVED,
                    template::known("Division removed"),
                    event_status(kind, events.number(self.fields.event[0], slot), events.number(self.fields.event[1], slot)),
                    4u8,
                )
            };
            let cells = vec![
                Cell::Key(RowKey::new(div_id.to_string())),
                Cell::Text(template::known(kind_label)),
                counter.map_or(Cell::Empty, Cell::Art),
                Cell::Int(i64::from(date)),
                Cell::Text(title),
                Cell::Text(status),
                slot_cell(owner_slot, NO_OWNER),
                other_cell(killer_slot),
                Cell::Text(place),
                Cell::Empty,
            ];
            let index = vec![(DIVISION as u8, div_id), (KIND as u8, div_id)];
            pending.push(((date, order_group, div_id, key), index, cells));
        }

        pending.sort_by_key(|(sort_key, _, _)| *sort_key);
        for (ordinal, (_, index, cells)) in pending.into_iter().enumerate() {
            self.out.born_closed(Birth { id: ordinal as u64, index, cells, children: Vec::new() });
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.was_dark = true;
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.participated.settle();
        self.emitted_history.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.participated.export(PARTICIPATED, out, put_unit)
            && self.emitted_history.export(EMITTED_HISTORY, out, put_date)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, PARTICIPATED, EMITTED_HISTORY])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the service record's loose fields are not one record".to_owned());
        };
        self.was_dark = handover::read("service record's fields", bytes, |r| r.bool())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.participated.import(PARTICIPATED, records, unit_of)?;
        self.emitted_history.import(EMITTED_HISTORY, records, date_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let participated = self.participated.changed(PARTICIPATED, out, put_unit);
        let emitted_history = self.emitted_history.changed(EMITTED_HISTORY, out, put_date);
        scalars && log && participated && emitted_history
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}
