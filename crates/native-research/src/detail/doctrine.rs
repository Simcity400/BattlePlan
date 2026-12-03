use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon, NOT_OPENED};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::doctrines::{
    DoctrineStepDetail, DoctrineTrackDetail, cumulative_thresholds, evaluate_steps, parse_doctrine_subject, remaining_for_next, track_ceiling,
};
use game_model::research::TextState;
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::doctrine::{TOKEN_NOT_RECORDED, UNPLACED_WHY};

pub const DETAIL: &str = "research:doctrine";

pub const COL_ROW_KIND: &str = "row-kind";
pub const COL_FOLDER_ORDINAL: &str = "folder-ordinal";
pub const COL_FOLDER_ID: &str = "folder-id";
pub const COL_FOLDER_NAME: &str = "folder-name";
pub const COL_GRAND_NAME: &str = "grand-name";
pub const COL_TRACK_ORDINAL: &str = "track-ordinal";
pub const COL_TRACK_NAME: &str = "track-name";
pub const COL_SUB_TOKEN: &str = "sub-token";
pub const COL_SUB_NAME: &str = "sub-name";
pub const COL_ART: &str = "art";
pub const COL_UNLOCKED: &str = "unlocked";
pub const COL_MASTERY: &str = "mastery";
pub const COL_BANK: &str = "bank";
pub const COL_DAILY: &str = "daily";
pub const COL_EFFECTIVE_DAILY: &str = "effective-daily";
pub const COL_REWARDS_STATUS: &str = "rewards-status";
pub const COL_REWARD_ORDINAL: &str = "reward-ordinal";
pub const COL_REWARD_TOKEN: &str = "reward-token";
pub const COL_REWARD_NAME: &str = "reward-name";
pub const COL_STEP_DELTA: &str = "step-delta";

pub const KIND_TRACK: &str = "track";
pub const KIND_REWARD: &str = "reward";
pub const REWARDS_OK: &str = "ok";

pub const UNLOCKED_NOT_RECORDED: &str = "Unlocked step count was not recorded for this doctrine track";
pub const MASTERY_NOT_RECORDED: &str = "Mastery score was not recorded for this doctrine track";
pub const BANK_NOT_RECORDED: &str = "Banked mastery was not recorded for this doctrine track";
pub const DAILY_NOT_RECORDED: &str = "Units' daily mastery gain was not recorded for this doctrine track";
pub const EFFECTIVE_DAILY_NOT_RECORDED: &str = "Effective daily mastery gain was not recorded for this doctrine track";

pub static DOCTRINE_DETAILS: Descriptor = Descriptor {
    name: "research.doctrine-details",
    version: 1,
    title: "Doctrine mastery detail",
    shape: Shape::Table,
    key: "TAG#slot/f/{folder}/t/{track} for each track and TAG#slot/f/{folder}/t/{track}/r/{reward} for each mastery reward step",
    columns: &[
        ColumnSpec::new(COL_ROW_KIND, CellKind::Text, "Row kind: track or reward").label("Kind"),
        ColumnSpec::new(COL_FOLDER_ORDINAL, CellKind::Value, "Zero-based ordinal of the doctrine folder").label("Folder ordinal"),
        ColumnSpec::new(COL_FOLDER_ID, CellKind::Text, "Lexical token spelling of the doctrine folder").label("Folder key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "Localised name of the doctrine folder from the recording's content").label("Folder"),
        ColumnSpec::new(COL_GRAND_NAME, CellKind::Text, "Localised name of the chosen grand doctrine, empty when none is chosen").label("Grand doctrine"),
        ColumnSpec::new(COL_TRACK_ORDINAL, CellKind::Value, "Zero-based ordinal of the doctrine track").label("Track ordinal"),
        ColumnSpec::new(COL_TRACK_NAME, CellKind::Text, "Localised name of the doctrine track, or partial Track N when absent").label("Track"),
        ColumnSpec::new(COL_SUB_TOKEN, CellKind::Text, "Lexical token spelling of the chosen subdoctrine, empty when none is chosen").label("Subdoctrine key"),
        ColumnSpec::new(COL_SUB_NAME, CellKind::Text, "Localised name of the chosen subdoctrine, empty when none is chosen").label("Subdoctrine"),
        ColumnSpec::new(COL_ART, CellKind::Art, "Subdoctrine sprite handle from the recording's content definitions; empty when undeclared"),
        ColumnSpec::new(COL_UNLOCKED, CellKind::Value, "Recorded count of unlocked reward steps; not recorded when absent").label("Unlocked"),
        ColumnSpec::new(COL_MASTERY, CellKind::Value, "Recorded mastery on this track (fixed5); not recorded when absent").label("Mastery"),
        ColumnSpec::new(COL_BANK, CellKind::Value, "Recorded banked mastery on this track (fixed5); not recorded when absent").label("Banked"),
        ColumnSpec::new(COL_DAILY, CellKind::Value, "Recorded units' daily mastery gain on this track (fixed5); not recorded when absent").label("Units' daily gain"),
        ColumnSpec::new(COL_EFFECTIVE_DAILY, CellKind::Value, "Recorded effective daily mastery gain on this track (fixed5); not recorded when absent").label("Effective daily gain"),
        ColumnSpec::new(COL_REWARDS_STATUS, CellKind::Text, "Availability of reward step definitions for this track: ok, not applicable, or not recorded with reason").label("Rewards"),
        ColumnSpec::new(COL_REWARD_ORDINAL, CellKind::Value, "Zero-based ordinal of a reward step child row").label("Reward ordinal"),
        ColumnSpec::new(COL_REWARD_TOKEN, CellKind::Text, "Script token of a reward step child row").label("Reward key"),
        ColumnSpec::new(COL_REWARD_NAME, CellKind::Text, "Localised name of a reward step child row").label("Reward"),
        ColumnSpec::new(COL_STEP_DELTA, CellKind::Value, "Per-step mastery delta (fixed5) on a reward step child row, or not recorded with reason").label("Step delta"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, DoctrineFolders or DoctrineTracks is not complete; absent numeric track fields, LexicalTokens or reward thresholds stay not recorded with their reason instead of substituting zero",
};

const FOLDER_FIELDS: [&str; 2] = ["folder", "grand_doctrine"];
const TRACK_FIELDS: [&str; 6] = ["sub_doctrine", "rewards", "mastery", "mastery_bank", "daily_mastery", "effective_daily_mastery"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DOCTRINE_DETAILS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::DoctrineFolders, columns: &FOLDER_FIELDS, keyed: false },
        Input { table: TableId::DoctrineTracks, columns: &TRACK_FIELDS, keyed: false },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(DoctrineDetails::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    DOCTRINE_DETAILS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_FOLDER_ORDINAL | COL_TRACK_ORDINAL | COL_UNLOCKED | COL_REWARD_ORDINAL => Column::new(c.key, c.label).format(Format::Integer),
            COL_MASTERY | COL_BANK | COL_DAILY | COL_EFFECTIVE_DAILY | COL_STEP_DELTA => {
                Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2)))
            }
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FolderRow {
    slot: u32,
    ordinal: u32,
    folder_token: u32,
    grand_token: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackRow {
    slot: u32,
    folder: u32,
    ordinal: u32,
    sub_token: Option<u32>,
    rewards: Option<i32>,
    mastery: Option<i64>,
    bank: Option<i64>,
    daily: Option<i64>,
    effective: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Track(u32, u32, u32),
    Reward(u32, u32, u32, u32),
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn partial_text(words: &str, why: &str) -> TextValue {
    let r = reason(why);
    match Text::new(words) {
        Ok(text) => TextValue::Partial { text, reason: r, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(r),
    }
}

fn short_of(token: &str, name: &TextValue) -> String {
    name.text().map_or(token, |t| t.as_str()).chars().take(12).collect()
}

fn fixed5(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("Doctrine figure overflowed fixed range")), Value::known)
}

fn opt_fixed5(raw: Option<i64>, why: &str) -> Value {
    match raw {
        Some(v) => fixed5(v),
        None => Value::NotRecorded(reason(why)),
    }
}

fn opt_int(raw: Option<i32>, why: &str) -> Value {
    match raw {
        Some(v) => Value::known(Fixed::integer(i128::from(v))),
        None => Value::NotRecorded(reason(why)),
    }
}

fn resolve_name_key(names: &Names, fallback_token: &str, key: Result<Option<String>, String>) -> TextValue {
    match key {
        Ok(Some(k)) => names.text(&k),
        Ok(None) => names.text(fallback_token),
        Err(why) => partial_text(fallback_token, &why),
    }
}

fn resolve_art(icon: Result<Option<String>, String>, token: &str, name: &TextValue) -> Cell {
    match icon {
        Ok(Some(sprite)) => Cell::Art(dataset::art::sprite(&sprite, short_of(token, name))),
        Ok(None) | Err(_) => Cell::Empty,
    }
}

fn spell_token<'a>(lexicon: &Lexicon, tokens: &In<'a>, token: u32) -> Result<&'a str, String> {
    match lexicon.spelling(tokens, token) {
        Ok(Some(spelling)) => Ok(spelling),
        Ok(None) => Err(format!("{TOKEN_NOT_RECORDED} (token {token})")),
        Err(why) => Err(why),
    }
}

pub struct DoctrineDetails {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<RowId>,
    lexicon: Lexicon,
    folder_cols: [usize; 2],
    track_cols: [usize; 6],
    folders: BTreeMap<(u32, u32), FolderRow>,
    tracks: BTreeMap<(u32, u32, u32), TrackRow>,
    emitted: HashMap<u32, Vec<RowId>>,
    unplaced_slots: BTreeSet<u32>,
    refused: bool,
    seen_holders: u64,
}

impl DoctrineDetails {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(table_columns()),
            lexicon: Lexicon::default(),
            folder_cols: FOLDER_FIELDS.map(|f| fold::column(TableId::DoctrineFolders, f)),
            track_cols: TRACK_FIELDS.map(|f| fold::column(TableId::DoctrineTracks, f)),
            folders: BTreeMap::new(),
            tracks: BTreeMap::new(),
            emitted: HashMap::new(),
            unplaced_slots: BTreeSet::new(),
            refused: false,
            seen_holders: u64::MAX,
        }
    }

    fn clear_cache(&mut self) {
        self.lexicon.forget();
        self.folders.clear();
        self.tracks.clear();
        self.emitted.clear();
        self.unplaced_slots.clear();
        self.seen_holders = u64::MAX;
    }

    fn read_folder(&self, table: &In<'_>, slot: u32, key: u128) -> Option<FolderRow> {
        let c_slot = (key >> 32) as u32;
        let ordinal = key as u32;
        let folder_token = table.number(self.folder_cols[0], slot).and_then(|v| u32::try_from(v).ok())?;
        let grand_token = table.number(self.folder_cols[1], slot).and_then(|v| u32::try_from(v).ok());
        Some(FolderRow { slot: c_slot, ordinal, folder_token, grand_token })
    }

    fn read_track(&self, table: &In<'_>, slot: u32, key: u128) -> TrackRow {
        let c = self.track_cols;
        TrackRow {
            slot: (key >> 64) as u32,
            folder: (key >> 32) as u32,
            ordinal: key as u32,
            sub_token: table.number(c[0], slot).and_then(|v| u32::try_from(v).ok()),
            rewards: table.number(c[1], slot).and_then(|v| i32::try_from(v).ok()),
            mastery: table.number(c[2], slot),
            bank: table.number(c[3], slot),
            daily: table.number(c[4], slot),
            effective: table.number(c[5], slot),
        }
    }

    fn remove_country(&mut self, slot: u32) {
        if let Some(keys) = self.emitted.remove(&slot) {
            for k in keys {
                self.shown.remove(k);
            }
        }
    }

    fn folder_name(&self, spelling: &str) -> TextValue {
        match self.definitions.doctrine_folder(spelling) {
            Ok(Some(info)) => resolve_name_key(&self.names, spelling, info.name_key),
            Ok(None) => self.names.text(spelling),
            Err(why) if why == NOT_OPENED => self.names.text(spelling),
            Err(why) => partial_text(spelling, &why),
        }
    }

    fn grand_name(&self, spelling: &str) -> TextValue {
        match self.definitions.doctrine_grand(spelling) {
            Ok(Some(choice)) => resolve_name_key(&self.names, spelling, choice.name_key),
            Ok(None) => self.names.text(spelling),
            Err(why) if why == NOT_OPENED => self.names.text(spelling),
            Err(why) => partial_text(spelling, &why),
        }
    }

    fn track_name(&self, grand_spelling: Option<&str>, track_ordinal: u32) -> TextValue {
        let fallback = format!("Track {}", track_ordinal + 1);
        let Some(grand) = grand_spelling else {
            return partial_text(&fallback, "No grand doctrine is chosen on this folder");
        };
        match self.definitions.doctrine_track_name_key(grand, track_ordinal as usize) {
            Ok(Some(key)) => self.names.text(&key),
            Ok(None) => partial_text(&fallback, "Doctrine track name is absent from the recording's content"),
            Err(why) => partial_text(&fallback, &why),
        }
    }

    fn rebuild_country(&mut self, slot: u32, holders: &Holders, tokens: &In<'_>) {
        self.remove_country(slot);
        let folders: Vec<FolderRow> = self.folders.range((slot, 0)..=(slot, u32::MAX)).map(|(_, &f)| f).collect();
        if folders.is_empty() {
            self.unplaced_slots.remove(&slot);
            return;
        }
        let Some(country) = holders.country(slot) else {
            self.unplaced_slots.insert(slot);
            return;
        };
        self.unplaced_slots.remove(&slot);
        let mut keys = Vec::new();
        for folder in folders {
            let (folder_id, folder_name) = match spell_token(&self.lexicon, tokens, folder.folder_token) {
                Ok(spelling) => (known_text(spelling), self.folder_name(spelling)),
                Err(why) => {
                    let r = reason(&why);
                    (TextValue::NotRecorded(r.clone()), TextValue::NotRecorded(r))
                }
            };
            let (grand_spelling, grand_cell) = match folder.grand_token {
                Some(tok) => match spell_token(&self.lexicon, tokens, tok) {
                    Ok(spelling) => (Some(spelling), Cell::Text(self.grand_name(spelling))),
                    Err(why) => (None, Cell::Text(TextValue::NotRecorded(reason(&why)))),
                },
                None => (None, Cell::Empty),
            };
            let folder_ord = Cell::Value(Value::known(Fixed::integer(i128::from(folder.ordinal))));
            let tracks: Vec<TrackRow> = self.tracks.range((slot, folder.ordinal, 0)..=(slot, folder.ordinal, u32::MAX)).map(|(_, &t)| t).collect();
            for track in tracks {
                let track_name = self.track_name(grand_spelling, track.ordinal);
                let track_ord_cell = Cell::Value(Value::known(Fixed::integer(i128::from(track.ordinal))));
                let mut reward_rows: Vec<(u32, String, TextValue, Value)> = Vec::new();
                let (sub_token_cell, sub_name_cell, art_cell, rewards_status) = match track.sub_token {
                    None => (
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        TextValue::NotApplicable(reason("No subdoctrine is chosen on this track")),
                    ),
                    Some(tok) => match spell_token(&self.lexicon, tokens, tok) {
                        Err(why) => {
                            let r = reason(&why);
                            (
                                Cell::Text(TextValue::NotRecorded(r.clone())),
                                Cell::Text(TextValue::NotRecorded(r.clone())),
                                Cell::Empty,
                                TextValue::NotRecorded(r),
                            )
                        }
                        Ok(spelling) => match self.definitions.doctrine_sub(spelling) {
                            Ok(Some(info)) => {
                                let sub_name = resolve_name_key(&self.names, spelling, info.choice.name_key);
                                let sub_art = resolve_art(info.choice.icon, spelling, &sub_name);
                                let status = match info.rewards {
                                    Ok(rewards) => {
                                        for (ord, rew) in rewards.into_iter().enumerate() {
                                            let delta_cell = match rew.threshold_fixed5 {
                                                Ok(v) => fixed5(v),
                                                Err(why) => Value::NotRecorded(reason(&why)),
                                            };
                                            reward_rows.push((ord as u32, rew.token, self.names.text(&rew.name_key), delta_cell));
                                        }
                                        known_text(REWARDS_OK)
                                    }
                                    Err(why) => TextValue::NotRecorded(reason(&why)),
                                };
                                (Cell::Text(known_text(spelling)), Cell::Text(sub_name), sub_art, status)
                            }
                            Ok(None) => {
                                let r = reason(&format!("Subdoctrine {spelling} is absent from the recording's content"));
                                (
                                    Cell::Text(known_text(spelling)),
                                    Cell::Text(self.names.text(spelling)),
                                    Cell::Empty,
                                    TextValue::NotRecorded(r),
                                )
                            }
                            Err(why) => {
                                let sub_name = if why == NOT_OPENED { self.names.text(spelling) } else { partial_text(spelling, &why) };
                                (
                                    Cell::Text(known_text(spelling)),
                                    Cell::Text(sub_name),
                                    Cell::Empty,
                                    TextValue::NotRecorded(reason(&why)),
                                )
                            }
                        },
                    },
                };

                let id = RowId::Track(slot, folder.ordinal, track.ordinal);
                let row_key = RowKey::new(format!("{}/f/{}/t/{}", country.key.as_str(), folder.ordinal, track.ordinal));
                self.shown.set(
                    id,
                    row_key,
                    vec![
                        Cell::Text(known_text(KIND_TRACK)),
                        folder_ord.clone(),
                        Cell::Text(folder_id.clone()),
                        Cell::Text(folder_name.clone()),
                        grand_cell.clone(),
                        track_ord_cell.clone(),
                        Cell::Text(track_name),
                        sub_token_cell,
                        sub_name_cell,
                        art_cell,
                        Cell::Value(opt_int(track.rewards, UNLOCKED_NOT_RECORDED)),
                        Cell::Value(opt_fixed5(track.mastery, MASTERY_NOT_RECORDED)),
                        Cell::Value(opt_fixed5(track.bank, BANK_NOT_RECORDED)),
                        Cell::Value(opt_fixed5(track.daily, DAILY_NOT_RECORDED)),
                        Cell::Value(opt_fixed5(track.effective, EFFECTIVE_DAILY_NOT_RECORDED)),
                        Cell::Text(rewards_status),
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                    ],
                );
                keys.push(id);

                for (r_ord, r_token, r_name, r_delta) in reward_rows {
                    let r_id = RowId::Reward(slot, folder.ordinal, track.ordinal, r_ord);
                    let r_key = RowKey::new(format!("{}/f/{}/t/{}/r/{r_ord}", country.key.as_str(), folder.ordinal, track.ordinal));
                    self.shown.set(
                        r_id,
                        r_key,
                        vec![
                            Cell::Text(known_text(KIND_REWARD)),
                            folder_ord.clone(),
                            Cell::Text(folder_id.clone()),
                            Cell::Empty,
                            Cell::Empty,
                            track_ord_cell.clone(),
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Value(Value::known(Fixed::integer(i128::from(r_ord)))),
                            Cell::Text(known_text(&r_token)),
                            Cell::Text(r_name),
                            Cell::Value(r_delta),
                        ],
                    );
                    keys.push(r_id);
                }
            }
        }
        self.emitted.insert(slot, keys);
    }

    fn update_population(&mut self) {
        let unplaced = u32::try_from(self.unplaced_slots.len()).unwrap_or(u32::MAX);
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }
}

impl Fold for DoctrineDetails {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let folders_in = at.input(2);
        let tracks_in = at.input(3);
        let tokens = at.input(4);
        self.lexicon.hour(&tokens);

        let refusal = holders
            .holding()
            .refused()
            .map(str::to_owned)
            .or_else(|| (!folders_in.complete()).then(|| format!("Doctrine folders are not known at this hour: {}", folders_in.refusal(TableId::DoctrineFolders))))
            .or_else(|| (!tracks_in.complete()).then(|| format!("Doctrine tracks are not known at this hour: {}", tracks_in.refusal(TableId::DoctrineTracks))));
        if let Some(why) = refusal {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(Some(Arc::from(why)));
            self.refused = true;
            return;
        }

        let listing = self.refused || at.fresh;
        if listing {
            self.clear_cache();
            self.shown.clear();
            self.shown.refuse(None);
            self.refused = false;
        }

        let mut dirty: BTreeSet<u32> = BTreeSet::new();
        let rebuild_all = listing || holders.whole() || holders.renamed() || folders_in.whole || tracks_in.whole || tokens.whole || tokens.moved || !tokens.quiet();

        if listing || folders_in.whole {
            self.folders.clear();
            for (slot, key) in folders_in.rows() {
                if let Some(row) = self.read_folder(&folders_in, slot, key) {
                    self.folders.insert((row.slot, row.ordinal), row);
                }
            }
        } else if !folders_in.quiet() {
            for &(_, key) in folders_in.deleted() {
                let c_slot = (key >> 32) as u32;
                let ord = key as u32;
                if self.folders.remove(&(c_slot, ord)).is_some() {
                    dirty.insert(c_slot);
                }
            }
            for (slot, key) in folders_in.touched() {
                let c_slot = (key >> 32) as u32;
                let ord = key as u32;
                match self.read_folder(&folders_in, slot, key) {
                    Some(row) => {
                        self.folders.insert((c_slot, ord), row);
                    }
                    None => {
                        self.folders.remove(&(c_slot, ord));
                    }
                }
                dirty.insert(c_slot);
            }
        }

        if listing || tracks_in.whole {
            self.tracks.clear();
            for (slot, key) in tracks_in.rows() {
                let row = self.read_track(&tracks_in, slot, key);
                self.tracks.insert((row.slot, row.folder, row.ordinal), row);
            }
        } else if !tracks_in.quiet() {
            for &(_, key) in tracks_in.deleted() {
                let c_slot = (key >> 64) as u32;
                let folder = (key >> 32) as u32;
                let ord = key as u32;
                if self.tracks.remove(&(c_slot, folder, ord)).is_some() {
                    dirty.insert(c_slot);
                }
            }
            for (slot, key) in tracks_in.touched() {
                let row = self.read_track(&tracks_in, slot, key);
                let c_slot = row.slot;
                self.tracks.insert((c_slot, row.folder, row.ordinal), row);
                dirty.insert(c_slot);
            }
        }

        let holders_changed = holders.holding().version() != self.seen_holders;
        self.seen_holders = holders.holding().version();
        if holders_changed {
            dirty.extend(holders.changed().iter().copied());
        }

        if rebuild_all {
            let old: Vec<u32> = self.emitted.keys().copied().collect();
            for s in old {
                self.remove_country(s);
            }
            self.unplaced_slots.clear();
            let slots: BTreeSet<u32> = self.folders.keys().map(|&(s, _)| s).collect();
            for s in slots {
                self.rebuild_country(s, holders, &tokens);
            }
        } else {
            for s in dirty {
                self.rebuild_country(s, holders, &tokens);
            }
        }
        self.update_population();
    }

    fn gap(&mut self, reason: &str) {
        self.clear_cache();
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(reason)));
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}

struct ReadCols {
    folder_id: usize,
    folder_name: usize,
    grand_name: usize,
    track_name: usize,
    sub_token: usize,
    sub_name: usize,
    art: usize,
    unlocked: usize,
    mastery: usize,
    bank: usize,
    daily: usize,
    effective: usize,
    rewards_status: usize,
    reward_ordinal: usize,
    reward_token: usize,
    reward_name: usize,
    step_delta: usize,
}

impl ReadCols {
    fn of(state: &State) -> Result<Self, String> {
        let at = |key: &str| state.table.column(key).ok_or_else(|| format!("research.doctrine-details is missing column {key}"));
        Ok(Self {
            folder_id: at(COL_FOLDER_ID)?,
            folder_name: at(COL_FOLDER_NAME)?,
            grand_name: at(COL_GRAND_NAME)?,
            track_name: at(COL_TRACK_NAME)?,
            sub_token: at(COL_SUB_TOKEN)?,
            sub_name: at(COL_SUB_NAME)?,
            art: at(COL_ART)?,
            unlocked: at(COL_UNLOCKED)?,
            mastery: at(COL_MASTERY)?,
            bank: at(COL_BANK)?,
            daily: at(COL_DAILY)?,
            effective: at(COL_EFFECTIVE_DAILY)?,
            rewards_status: at(COL_REWARDS_STATUS)?,
            reward_ordinal: at(COL_REWARD_ORDINAL)?,
            reward_token: at(COL_REWARD_TOKEN)?,
            reward_name: at(COL_REWARD_NAME)?,
            step_delta: at(COL_STEP_DELTA)?,
        })
    }
}

fn cell_text_state(cell: &Cell, fallback_reason: &str) -> TextState {
    match cell.text() {
        Some(TextValue::Known(t)) => TextState::Known(t.as_str().to_owned()),
        Some(TextValue::Partial { text, reason, .. }) => TextState::Partial { text: text.as_str().to_owned(), reason: reason.as_str().to_owned() },
        Some(TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r)) => TextState::NotRecorded(r.as_str().to_owned()),
        None => TextState::NotRecorded(fallback_reason.to_owned()),
    }
}

fn opt_text_state(cell: &Cell) -> Option<TextState> {
    match cell.text() {
        None => None,
        Some(TextValue::Known(t)) => Some(TextState::Known(t.as_str().to_owned())),
        Some(TextValue::Partial { text, reason, .. }) => Some(TextState::Partial { text: text.as_str().to_owned(), reason: reason.as_str().to_owned() }),
        Some(TextValue::NotRecorded(r) | TextValue::NotApplicable(r) | TextValue::Pending(r)) => Some(TextState::NotRecorded(r.as_str().to_owned())),
    }
}

fn value_fixed5(cell: &Cell, fallback: &str) -> Result<i64, String> {
    match cell.value() {
        Some(v) => match v.measured() {
            Some(f) => {
                let units = f.units();
                let scaled = match f.scale().cmp(&5) {
                    std::cmp::Ordering::Equal => units,
                    std::cmp::Ordering::Less => units
                        .checked_mul(10_i128.pow(u32::from(5 - f.scale())))
                        .ok_or_else(|| "Doctrine figure overflowed fixed5".to_owned())?,
                    std::cmp::Ordering::Greater => units / 10_i128.pow(u32::from(f.scale() - 5)),
                };
                i64::try_from(scaled).map_err(|_| "Doctrine figure overflowed i64".to_owned())
            }
            None => Err(v.reason().map_or_else(|| fallback.to_owned(), |r| r.as_str().to_owned())),
        },
        None => Err(fallback.to_owned()),
    }
}

fn value_i32(cell: &Cell, fallback: &str) -> Result<i32, String> {
    match cell.value() {
        Some(v) => match v.measured().and_then(|f| i32::try_from(f.trunc()).ok()) {
            Some(n) => Ok(n),
            None => Err(v.reason().map_or_else(|| fallback.to_owned(), |r| r.as_str().to_owned())),
        },
        None => Err(fallback.to_owned()),
    }
}

fn value_u32(cell: &Cell) -> Option<u32> {
    cell.value().and_then(Value::measured).and_then(|f| u32::try_from(f.trunc()).ok())
}

pub fn read_doctrine_detail(state: &State, subject: &str, hour: i32) -> Result<DoctrineTrackDetail, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let (holder_tag, holder_slot, folder_ordinal, track_ordinal) =
        parse_doctrine_subject(subject).ok_or_else(|| format!("Invalid doctrine track key: {subject}"))?;
    let c = ReadCols::of(state)?;
    let table = &state.table;
    let at = table
        .position(&RowKey::from(subject))
        .ok_or_else(|| format!("No doctrine track is recorded for {subject} at this hour."))?;
    let cells = table.rows()[at].cells.as_slice();

    let folder_id = cells[c.folder_id].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let folder_name = cell_text_state(&cells[c.folder_name], "Doctrine folder name was not recorded");
    let grand_name = opt_text_state(&cells[c.grand_name]);
    let track_name = cell_text_state(&cells[c.track_name], "Doctrine track name was not recorded");
    let sub_token = cells[c.sub_token].text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let sub_name = opt_text_state(&cells[c.sub_name]);
    let art_handle = match &cells[c.art] {
        Cell::Art(art) => Some(art.handle.to_string()),
        _ => None,
    };

    let unlocked_count = value_i32(&cells[c.unlocked], UNLOCKED_NOT_RECORDED);
    let mastery_fixed5 = value_fixed5(&cells[c.mastery], MASTERY_NOT_RECORDED);
    let bank_fixed5 = value_fixed5(&cells[c.bank], BANK_NOT_RECORDED);
    let daily_fixed5 = value_fixed5(&cells[c.daily], DAILY_NOT_RECORDED);
    let effective_daily_fixed5 = value_fixed5(&cells[c.effective], EFFECTIVE_DAILY_NOT_RECORDED);

    let (steps, ceiling_fixed5, remaining_for_next_fixed5) = match cells[c.rewards_status].text() {
        Some(TextValue::NotRecorded(why) | TextValue::Pending(why)) => {
            let err = why.as_str().to_owned();
            (Err(err.clone()), Err(err.clone()), Err(err))
        }
        Some(TextValue::NotApplicable(why)) => (Err(why.as_str().to_owned()), Ok(None), Ok(None)),
        Some(TextValue::Known(status)) if status.as_str() == REWARDS_OK => {
            let prefix = format!("{subject}/r/");
            let mut raw_steps: Vec<(u32, String, TextState, Result<i64, String>)> = Vec::new();
            for row in table.rows() {
                if !row.key.as_str().starts_with(&prefix) {
                    continue;
                }
                let rc = row.cells.as_slice();
                let ord = value_u32(&rc[c.reward_ordinal]).unwrap_or(raw_steps.len() as u32);
                let tok = rc[c.reward_token].text().and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
                let name = cell_text_state(&rc[c.reward_name], "Doctrine reward name was not recorded");
                let delta = value_fixed5(&rc[c.step_delta], "Doctrine reward mastery threshold was not recorded");
                raw_steps.push((ord, tok, name, delta));
            }
            raw_steps.sort_by_key(|(ord, _, _, _)| *ord);
            let deltas: Vec<Result<i64, String>> = raw_steps.iter().map(|(_, _, _, d)| d.clone()).collect();
            let evaluated = evaluate_steps(mastery_fixed5.as_ref().ok().copied(), unlocked_count.as_ref().ok().copied(), &deltas);
            let ceiling = cumulative_thresholds(&deltas).map(|cum| track_ceiling(&cum));
            let remaining = remaining_for_next(mastery_fixed5.as_ref().ok().copied(), &evaluated);
            let built: Vec<DoctrineStepDetail> = raw_steps
                .into_iter()
                .zip(evaluated)
                .map(|((ordinal, token, name, _), eval)| DoctrineStepDetail {
                    ordinal,
                    token,
                    name,
                    delta_fixed5: eval.delta_fixed5,
                    cumulative_fixed5: eval.cumulative_fixed5,
                    status: eval.status,
                })
                .collect();
            (Ok(built), ceiling, remaining)
        }
        _ => {
            let err = "Doctrine mastery reward steps were not recorded".to_owned();
            (Err(err.clone()), Err(err.clone()), Err(err))
        }
    };

    Ok(DoctrineTrackDetail {
        holder_tag: holder_tag.to_owned(),
        holder_slot,
        folder_ordinal,
        track_ordinal,
        as_of_hour: hour,
        folder_id,
        folder_name,
        grand_name,
        track_name,
        sub_token,
        sub_name,
        art_handle,
        mastery_fixed5,
        bank_fixed5,
        daily_fixed5,
        effective_daily_fixed5,
        unlocked_count,
        ceiling_fixed5,
        remaining_for_next_fixed5,
        steps,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{
        Decision, DefinitionSource, Definitions, DoctrineChoice, DoctrineFolderInfo, DoctrineReward, DoctrineSubInfo, Focus, Goal, Hasher, Idea,
        LeaderTrait, Operation, TokenOf,
    };
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Facts, Names};
    use game_model::doctrines::{MASTERY_SCORE_MISSING, StepStatus};
    use replay_data::rows::{DoctrineFolderRow, DoctrineTrackRow, LexicalTokenRow, TableId, TagNameRow};
    use timeline::Span;

    use super::*;
    use crate::doctrine::tests::doctrine_campaign;

    struct PartialThresholdDefs;

    impl DefinitionSource for PartialThresholdDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn doctrine_folders(&self) -> Result<Vec<String>, String> { Ok(vec!["zz_land_manual".to_owned()]) }
        fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
            Ok((token == "zz_land_manual").then(|| DoctrineFolderInfo {
                name_key: Ok(Some("ZZ_LAND_MANUAL_TITLE".to_owned())),
                icon: Ok(None),
            }))
        }
        fn doctrine_grand(&self, token: &str) -> Result<Option<DoctrineChoice>, String> {
            Ok((token == "zz_grand_spear").then(|| DoctrineChoice {
                name_key: Ok(Some("ZZ_GRAND_SPEAR_TITLE".to_owned())),
                icon: Ok(None),
            }))
        }
        fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
            Ok((grand_token == "zz_grand_spear" && track_ordinal == 0).then(|| "ZZ_TRACK_VAN".to_owned()))
        }
        fn doctrine_sub(&self, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
            Ok((token == "zz_sub_partial").then(|| DoctrineSubInfo {
                choice: DoctrineChoice { name_key: Ok(Some("ZZ_SUB_PARTIAL".to_owned())), icon: Ok(None) },
                rewards: Ok(vec![
                    DoctrineReward { token: "step_a".to_owned(), name_key: "zz_sub_partial_a".to_owned(), threshold_fixed5: Ok(10_000_000) },
                    DoctrineReward {
                        token: "step_b".to_owned(),
                        name_key: "zz_sub_partial_b".to_owned(),
                        threshold_fixed5: Err("DEFAULT_REWARD_MASTERY define is absent from the recording".to_owned()),
                    },
                    DoctrineReward { token: "step_c".to_owned(), name_key: "zz_sub_partial_c".to_owned(), threshold_fixed5: Ok(15_000_000) },
                ]),
            }))
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-doctrine-partial-defs");
        }
    }

    #[test]
    fn doctrine_detail_reads_steps_thresholds_status_and_absent_subdoctrine() {
        let campaign = doctrine_campaign();
        let instance = DOCTRINE_DETAILS.instance(DOCTRINE_DETAILS.defaults());
        let reg = dataset::Registration::Chain(&DATASET);
        bake::testing::check_dataset(&campaign, reg, &instance, &[12, 24]).unwrap();
        bake::carried::check_dataset(&campaign, reg, &instance, &[12, 24]).unwrap();

        let states = bake::testing::states(&campaign, reg, &instance);
        let d0 = read_doctrine_detail(&states[&0], "KQA#0/f/0/t/0", 0).unwrap();
        assert_eq!(d0.folder_name, TextState::Known("Field Manual".to_owned()));
        assert_eq!(d0.grand_name, Some(TextState::Known("Spearhead Line".to_owned())));
        assert_eq!(d0.track_name, TextState::Known("Vanguard Column".to_owned()));
        assert_eq!(d0.sub_token.as_deref(), Some("zz_sub_flank"));
        assert_eq!(d0.sub_name, Some(TextState::Known("Flank Drill".to_owned())));
        assert_eq!(d0.art_handle.as_deref(), Some("sprite/1/0/GFX_zz_sub_flank"));
        assert_eq!(d0.mastery_fixed5, Ok(12_500_000));
        assert_eq!(d0.bank_fixed5, Ok(0));
        assert_eq!(d0.daily_fixed5, Ok(45_000));
        assert_eq!(d0.effective_daily_fixed5, Ok(55_000));
        assert_eq!(d0.unlocked_count, Ok(2));
        assert_eq!(d0.ceiling_fixed5, Ok(Some(35_000_000)));
        assert_eq!(d0.remaining_for_next_fixed5, Ok(Some(22_500_000)));
        let steps = d0.steps.unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].status, StepStatus::Unlocked);
        assert_eq!(steps[0].cumulative_fixed5, Ok(10_000_000));
        assert_eq!(steps[1].status, StepStatus::Unlocked);
        assert_eq!(steps[1].cumulative_fixed5, Ok(20_000_000));
        assert_eq!(steps[2].status, StepStatus::Next);
        assert_eq!(steps[2].token, "step_c");
        assert_eq!(steps[2].name, TextState::Known("Deep Pursuit".to_owned()));
        assert_eq!(steps[2].cumulative_fixed5, Ok(35_000_000));

        let unchosen = read_doctrine_detail(&states[&0], "KQA#0/f/0/t/1", 0).unwrap();
        assert_eq!(unchosen.sub_token, None);
        assert_eq!(unchosen.bank_fixed5, Ok(3_400_000));
        assert!(unchosen.steps.is_err());

        let absent_sub = read_doctrine_detail(&states[&0], "KQA#0/f/0/t/2", 0).unwrap();
        assert_eq!(absent_sub.sub_token.as_deref(), Some("zz_mod_sub"));
        assert!(absent_sub.steps.unwrap_err().contains("absent from the recording's content"));
        assert!(absent_sub.ceiling_fixed5.unwrap_err().contains("absent from the recording's content"));

        assert!(read_doctrine_detail(&states[&35], "KQA#0/f/0/t/0", 35).unwrap_err().contains("Doctrine folders"));
    }

    #[test]
    fn doctrine_detail_preserves_valid_steps_on_missing_threshold_and_withholds_status_when_mastery_missing() {
        let mut names = Names::default();
        names.insert("ZZ_LAND_MANUAL_TITLE", "Field Manual");
        names.insert("ZZ_GRAND_SPEAR_TITLE", "Spearhead Line");
        names.insert("ZZ_TRACK_VAN", "Vanguard Column");
        names.insert("ZZ_SUB_PARTIAL", "Partial Drill");
        names.insert("zz_sub_partial_a", "Step Alpha");
        names.insert("zz_sub_partial_b", "Step Beta");
        names.insert("zz_sub_partial_c", "Step Gamma");

        let rec = recording(6, |s, _| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100)]);
            snapshot(
                s,
                TableId::LexicalTokens,
                &[
                    LexicalTokenRow { token: 10, literal: b"zz_land_manual".to_vec() },
                    LexicalTokenRow { token: 11, literal: b"zz_grand_spear".to_vec() },
                    LexicalTokenRow { token: 12, literal: b"zz_sub_partial".to_vec() },
                ],
            );
            snapshot(
                s,
                TableId::DoctrineFolders,
                &[DoctrineFolderRow { slot: 0, ordinal: 0, folder: 10, grand_doctrine: Some(11), completed_subdoctrines: Vec::new() }],
            );
            snapshot(
                s,
                TableId::DoctrineTracks,
                &[DoctrineTrackRow {
                    slot: 0,
                    folder: 0,
                    ordinal: 0,
                    sub_doctrine: Some(12),
                    rewards: 1,
                    mastery: 12_000_000,
                    mastery_bank: 0,
                    daily_mastery: 30_000,
                    effective_daily_mastery: 30_000,
                }],
            );
        });
        let campaign = Campaign {
            facts: Facts {
                names: Arc::new(names),
                definitions: Arc::new(Definitions::with_source(Arc::new(PartialThresholdDefs))),
                ..Facts::default()
            },
            recording: rec,
            stretches: vec![(0, 0, 5)],
            span: Span::new(0, 5).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let instance = DOCTRINE_DETAILS.instance(DOCTRINE_DETAILS.defaults());
        let states = bake::testing::states(&campaign, dataset::Registration::Chain(&DATASET), &instance);
        let detail = read_doctrine_detail(&states[&0], "KQA#0/f/0/t/0", 0).unwrap();
        let steps = detail.steps.unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].cumulative_fixed5, Ok(10_000_000));
        assert_eq!(steps[0].status, StepStatus::Unlocked);
        assert!(steps[1].cumulative_fixed5.as_ref().unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
        assert_eq!(steps[1].status, StepStatus::Next);
        assert!(steps[2].cumulative_fixed5.as_ref().unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
        assert!(detail.ceiling_fixed5.unwrap_err().contains("DEFAULT_REWARD_MASTERY"));
        assert!(detail.remaining_for_next_fixed5.unwrap_err().contains("DEFAULT_REWARD_MASTERY"));

        let mut missing_mastery_state = states[&0].clone();
        let mastery_col = missing_mastery_state.table.column(COL_MASTERY).unwrap();
        let track_pos = missing_mastery_state.table.position(&RowKey::from("KQA#0/f/0/t/0")).unwrap();
        missing_mastery_state.table.set(track_pos, mastery_col, Cell::Value(Value::NotRecorded(reason(MASTERY_NOT_RECORDED))));

        let unknown = read_doctrine_detail(&missing_mastery_state, "KQA#0/f/0/t/0", 0).unwrap();
        assert!(unknown.mastery_fixed5.is_err());
        let unknown_steps = unknown.steps.unwrap();
        assert!(unknown_steps.iter().all(|s| matches!(s.status, StepStatus::Unknown(ref why) if why == MASTERY_SCORE_MISSING)));
        assert_eq!(unknown.remaining_for_next_fixed5, Err(MASTERY_SCORE_MISSING.to_owned()));
    }
}
