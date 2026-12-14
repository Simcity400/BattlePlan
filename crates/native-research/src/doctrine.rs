use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon, NOT_OPENED};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_FOLDER_ORDINAL: &str = "folder-ordinal";
pub const COL_FOLDER_ID: &str = "folder-id";
pub const COL_FOLDER_NAME: &str = "folder-name";
pub const COL_GRAND_NAME: &str = "grand-name";
pub const COL_TRACK_ORDINAL: &str = "track-ordinal";
pub const COL_SUB_NAME: &str = "sub-name";
pub const COL_UNLOCKED: &str = "unlocked";
pub const COL_MASTERY: &str = "mastery";
pub const COL_BANK: &str = "bank";
pub const COL_DAILY: &str = "daily";
pub const COL_EFFECTIVE_DAILY: &str = "effective-daily";
pub const COL_TRACK_NAME: &str = "track-name";
pub const COL_ART: &str = "art";
pub const COL_MAX: &str = "max";
pub const COL_REWARD_COUNT: &str = "reward-count";
pub const COL_NEXT_REWARD: &str = "next-reward";
pub const COL_REWARD_ORDINAL: &str = "reward-ordinal";
pub const COL_ORDINAL: &str = "ordinal";
pub const COL_COMPLETED: &str = "completed";

pub const UNPLACED_WHY: &str = "Some doctrine folders could not be placed on a country at this hour";
pub const TOKEN_NOT_RECORDED: &str = "This doctrine's name was not recorded";

pub static DOCTRINE: Descriptor = Descriptor {
    name: "research.doctrine",
    version: 2,
    title: "Doctrine mastery",
    shape: Shape::Table,
    key: "TAG#slot/f/{folder}/t/{track} for each track, TAG#slot/f/{folder}/t/{track}/r/{reward} for each reward step, or TAG#slot/f/{folder} for a folder with no tracks",
    columns: &[
        ColumnSpec::new(COL_FOLDER_ORDINAL, CellKind::Value, "The zero-based ordinal of the doctrine folder").label("Folder Ordinal"),
        ColumnSpec::new(COL_FOLDER_ID, CellKind::Text, "The lexical token spelling of the doctrine folder").label("Folder Key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "The doctrine folder's name from the recording's definitions and names, or its name key where the localisation has no entry for it").label("Folder"),
        ColumnSpec::new(COL_GRAND_NAME, CellKind::Text, "The chosen grand doctrine's name from the recording's definitions and names; empty when no grand doctrine is chosen").label("Grand Doctrine"),
        ColumnSpec::new(COL_TRACK_ORDINAL, CellKind::Value, "The zero-based ordinal of the doctrine track; empty on a folder-only row").label("Track Ordinal"),
        ColumnSpec::new(COL_SUB_NAME, CellKind::Text, "The chosen subdoctrine's name on a track row, or the reward's name on a reward row; empty when no subdoctrine is chosen").label("Subdoctrine"),
        ColumnSpec::new(COL_UNLOCKED, CellKind::Value, "The recorded count of unlocked mastery reward steps on this track").label("Unlocked"),
        ColumnSpec::new(COL_MASTERY, CellKind::Value, "Recorded mastery on this track (fixed5), or the cumulative reward threshold (fixed5) on a reward row").label("Mastery"),
        ColumnSpec::new(COL_BANK, CellKind::Value, "Recorded banked mastery on this track (fixed5)").label("Banked"),
        ColumnSpec::new(COL_DAILY, CellKind::Value, "Recorded units' daily mastery gain on this track (fixed5)").label("Units' Daily Gain"),
        ColumnSpec::new(COL_EFFECTIVE_DAILY, CellKind::Value, "Recorded effective daily mastery gain on this track (fixed5)").label("Daily Gain"),
        ColumnSpec::new(COL_TRACK_NAME, CellKind::Text, "The authored doctrine track's name from the recording's definitions, or partial with Track N when unavailable").label("Track"),
        ColumnSpec::new(COL_ART, CellKind::Art, "The subdoctrine's sprite handle from the recording's content definitions; empty when undeclared"),
        ColumnSpec::new(COL_MAX, CellKind::Value, "The full track mastery ceiling (final cumulative reward threshold, fixed5); not recorded when reward thresholds are unavailable").label("Full Track"),
        ColumnSpec::new(COL_REWARD_COUNT, CellKind::Value, "Total number of mastery reward steps in this subdoctrine; not recorded when rewards are unavailable").label("Steps"),
        ColumnSpec::new(COL_NEXT_REWARD, CellKind::Text, "The name of the next mastery reward to unlock; empty when all steps are unlocked or no subdoctrine is chosen").label("Next Reward"),
        ColumnSpec::new(COL_REWARD_ORDINAL, CellKind::Value, "The zero-based reward step ordinal on a reward child row; empty on track and folder rows").label("Reward Ordinal"),
        ColumnSpec::new(COL_COMPLETED, CellKind::Text, "The names of the folder's recorded completed subdoctrines, in recorded order, on its folder and track rows; empty when none is completed").label("Completed Subdoctrines"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, DoctrineFolders or DoctrineTracks is not complete; missing LexicalTokens marks doctrine names not recorded while keeping mastery figures; doctrine folders whose slot no country holds are counted as not placed",
};

pub static DOCTRINE_FOLDERS: Descriptor = Descriptor {
    name: "research.doctrine-folders",
    version: 1,
    title: "Doctrine folders",
    shape: Shape::Table,
    key: "The authored doctrine folder token from the recording's content",
    columns: &[
        NAME,
        ART,
        ColumnSpec::new(COL_ORDINAL, CellKind::Value, "Authored 0-based order of the doctrine folder").label("Order"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, when the recording's content definitions are unavailable or fail to read doctrine folders",
};

const FOLDER_FIELDS: [&str; 3] = ["folder", "grand_doctrine", "completed_subdoctrines"];
const TRACK_FIELDS: [&str; 6] = ["sub_doctrine", "rewards", "mastery", "mastery_bank", "daily_mastery", "effective_daily_mastery"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DOCTRINE,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::DoctrineFolders, columns: &FOLDER_FIELDS, keyed: false },
        Input { table: TableId::DoctrineTracks, columns: &TRACK_FIELDS, keyed: false },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Doctrine::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub static DOCTRINE_FOLDERS_DATASET: Dataset = Dataset {
    descriptor: &DOCTRINE_FOLDERS,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(DoctrineFolders::new(facts)),
};

pub fn table_columns() -> Vec<Column> {
    DOCTRINE
        .columns
        .iter()
        .map(|c| match c.key {
            COL_FOLDER_ORDINAL | COL_TRACK_ORDINAL | COL_UNLOCKED | COL_REWARD_COUNT | COL_REWARD_ORDINAL => Column::new(c.key, c.label).format(Format::Integer),
            COL_MASTERY | COL_BANK | COL_DAILY | COL_EFFECTIVE_DAILY | COL_MAX => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

pub fn doctrine_folders_columns() -> Vec<Column> {
    DOCTRINE_FOLDERS
        .columns
        .iter()
        .map(|c| match c.key {
            COL_ORDINAL => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FolderRow {
    slot: u32,
    ordinal: u32,
    folder_token: u32,
    grand_token: Option<u32>,
    completed: Result<Vec<u32>, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackRow {
    slot: u32,
    folder: u32,
    ordinal: u32,
    sub_token: Option<u32>,
    rewards: i32,
    mastery: i64,
    bank: i64,
    daily: i64,
    effective: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RowId {
    Folder(u32, u32),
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
    name.text().map_or(token, |t| t.as_str()).to_owned()
}

fn fixed5(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("Doctrine figure overflowed fixed range")), Value::known)
}

fn resolve_name_key(names: &Names, fallback_token: &str, key: Result<Option<String>, String>) -> TextValue {
    match key {
        Ok(Some(k)) => names.text(&k),
        Ok(None) => names.text(fallback_token),
        Err(why) => TextValue::NotRecorded(reason(&why)),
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

pub struct Doctrine {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<RowId>,
    lexicon: Lexicon,
    folder_cols: [usize; 3],
    track_cols: [usize; 6],
    folders: BTreeMap<(u32, u32), FolderRow>,
    tracks: BTreeMap<(u32, u32, u32), TrackRow>,
    emitted: HashMap<u32, Vec<RowId>>,
    unplaced_slots: BTreeSet<u32>,
    used_tokens: HashSet<u32>,
    refused: bool,
    seen_holders: u64,
}

impl Doctrine {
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
            used_tokens: HashSet::new(),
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
        self.used_tokens.clear();
        self.seen_holders = u64::MAX;
    }

    fn read_folder(&self, table: &In<'_>, slot: u32, key: u128) -> Option<FolderRow> {
        let c_slot = (key >> 32) as u32;
        let ordinal = key as u32;
        let folder_token = table.number(self.folder_cols[0], slot).and_then(|v| u32::try_from(v).ok())?;
        let grand_token = table.number(self.folder_cols[1], slot).and_then(|v| u32::try_from(v).ok());
        let completed = match table.u32s(self.folder_cols[2], slot) {
            None => Ok(Vec::new()),
            Some(read) => read.map_err(|_| "This doctrine's completed subdoctrines could not be read from the recording".to_owned()),
        };
        Some(FolderRow { slot: c_slot, ordinal, folder_token, grand_token, completed })
    }

    fn read_track(&self, table: &In<'_>, slot: u32, key: u128) -> TrackRow {
        let c = self.track_cols;
        TrackRow {
            slot: (key >> 64) as u32,
            folder: (key >> 32) as u32,
            ordinal: key as u32,
            sub_token: table.number(c[0], slot).and_then(|v| u32::try_from(v).ok()),
            rewards: table.number(c[1], slot).and_then(|v| i32::try_from(v).ok()).unwrap_or(0),
            mastery: table.number(c[2], slot).unwrap_or(0),
            bank: table.number(c[3], slot).unwrap_or(0),
            daily: table.number(c[4], slot).unwrap_or(0),
            effective: table.number(c[5], slot).unwrap_or(0),
        }
    }

    fn remove_country(&mut self, slot: u32) {
        if let Some(keys) = self.emitted.remove(&slot) {
            for k in keys {
                self.shown.remove(k);
            }
        }
    }

    fn folder_name_and_art(&self, spelling: &str) -> (TextValue, Cell) {
        match self.definitions.doctrine_folder(spelling) {
            Ok(Some(info)) => {
                let name = resolve_name_key(&self.names, spelling, info.name_key);
                let art = resolve_art(info.icon, spelling, &name);
                (name, art)
            }
            Ok(None) => (self.names.text(spelling), Cell::Empty),
            Err(why) if why == NOT_OPENED => (self.names.text(spelling), Cell::Empty),
            Err(why) => (TextValue::NotRecorded(reason(&why)), Cell::Empty),
        }
    }

    fn grand_name_and_art(&self, spelling: &str) -> (TextValue, Cell) {
        match self.definitions.doctrine_grand(spelling) {
            Ok(Some(choice)) => {
                let name = resolve_name_key(&self.names, spelling, choice.name_key);
                let art = resolve_art(choice.icon, spelling, &name);
                (name, art)
            }
            Ok(None) => (self.names.text(spelling), Cell::Empty),
            Err(why) if why == NOT_OPENED => (self.names.text(spelling), Cell::Empty),
            Err(why) => (TextValue::NotRecorded(reason(&why)), Cell::Empty),
        }
    }

    fn track_name(&self, grand_spelling: Option<&str>, track_ordinal: u32) -> TextValue {
        let fallback = format!("Track {}", track_ordinal + 1);
        let Some(grand) = grand_spelling else {
            return partial_text(&fallback, "No grand doctrine is chosen on this folder");
        };
        match self.definitions.doctrine_track_name_key(grand, track_ordinal as usize) {
            Ok(Some(key)) => self.names.text(&key),
            Ok(None) => partial_text(&fallback, "This doctrine track's name is not in the recording's game content"),
            Err(why) => partial_text(&fallback, &why),
        }
    }

    fn sub_name(&self, spelling: &str) -> TextValue {
        match self.definitions.doctrine_sub(spelling) {
            Ok(Some(info)) => resolve_name_key(&self.names, spelling, info.choice.name_key),
            Ok(None) => self.names.text(spelling),
            Err(why) if why == NOT_OPENED => self.names.text(spelling),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn completed_names(&mut self, completed: &Result<Vec<u32>, String>, tokens: &In<'_>) -> Cell {
        let tokens_of = match completed {
            Ok(list) if list.is_empty() => return Cell::Empty,
            Ok(list) => list,
            Err(why) => return Cell::Text(TextValue::NotRecorded(reason(why))),
        };
        let mut said = Vec::with_capacity(tokens_of.len());
        let mut why: Option<String> = None;
        for &token in tokens_of {
            self.used_tokens.insert(token);
            match spell_token(&self.lexicon, tokens, token) {
                Ok(spelling) => {
                    let name = self.sub_name(spelling);
                    said.push(name.text().map_or_else(|| spelling.to_owned(), |t| t.as_str().to_owned()));
                }
                Err(not) => {
                    why.get_or_insert(not);
                }
            }
        }
        match (said.is_empty(), why) {
            (_, None) => Cell::Text(known_text(&said.join(", "))),
            (true, Some(not)) => Cell::Text(TextValue::NotRecorded(reason(&not))),
            (false, Some(not)) => Cell::Text(partial_text(&said.join(", "), &not)),
        }
    }

    fn rebuild_country(&mut self, slot: u32, holders: &Holders, tokens: &In<'_>) {
        self.remove_country(slot);
        let folders: Vec<FolderRow> = self.folders.range((slot, 0)..=(slot, u32::MAX)).map(|(_, f)| f.clone()).collect();
        if folders.is_empty() {
            self.unplaced_slots.remove(&slot);
            return;
        }
        let Some(country) = holders.country(slot) else {
            if slot != dataset::fold::ZERO_COUNTRY && !holders.vacant(slot) {
                self.unplaced_slots.insert(slot);
            }
            return;
        };
        self.unplaced_slots.remove(&slot);
        let mut keys = Vec::new();
        for folder in folders {
            self.used_tokens.insert(folder.folder_token);
            let (folder_id, folder_name, folder_art) = match spell_token(&self.lexicon, tokens, folder.folder_token) {
                Ok(spelling) => {
                    let (name, art) = self.folder_name_and_art(spelling);
                    (known_text(spelling), name, art)
                }
                Err(why) => {
                    let r = reason(&why);
                    (TextValue::NotRecorded(r.clone()), TextValue::NotRecorded(r), Cell::Empty)
                }
            };
            let (grand_spelling, grand_cell, grand_art) = match folder.grand_token {
                Some(tok) => {
                    self.used_tokens.insert(tok);
                    match spell_token(&self.lexicon, tokens, tok) {
                        Ok(spelling) => {
                            let (name, art) = self.grand_name_and_art(spelling);
                            (Some(spelling), Cell::Text(name), art)
                        }
                        Err(why) => (None, Cell::Text(TextValue::NotRecorded(reason(&why))), Cell::Empty),
                    }
                }
                None => (None, Cell::Empty, Cell::Empty),
            };
            let folder_ord = Cell::Value(Value::known(Fixed::integer(i128::from(folder.ordinal))));
            let completed_cell = self.completed_names(&folder.completed, tokens);
            let tracks: Vec<TrackRow> = self.tracks.range((slot, folder.ordinal, 0)..=(slot, folder.ordinal, u32::MAX)).map(|(_, &t)| t).collect();
            if tracks.is_empty() {
                let id = RowId::Folder(slot, folder.ordinal);
                let row_key = RowKey::new(format!("{}/f/{}", country.key.as_str(), folder.ordinal));
                let art = if matches!(grand_art, Cell::Art(_)) { grand_art } else { folder_art };
                self.shown.set(
                    id,
                    row_key,
                    vec![
                        folder_ord,
                        Cell::Text(folder_id),
                        Cell::Text(folder_name),
                        grand_cell,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        art,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        completed_cell,
                    ],
                );
                keys.push(id);
                continue;
            }
            for track in tracks {
                let track_name = self.track_name(grand_spelling, track.ordinal);
                let track_ord_cell = Cell::Value(Value::known(Fixed::integer(i128::from(track.ordinal))));
                let mut reward_rows: Vec<(u32, TextValue, Value)> = Vec::new();
                let (sub_cell, art_cell, max_cell, count_cell, next_cell) = match track.sub_token {
                    None => (
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Value(Value::NotApplicable(label("No subdoctrine chosen"))),
                        Cell::Empty,
                        Cell::Empty,
                    ),
                    Some(tok) => {
                        self.used_tokens.insert(tok);
                        match spell_token(&self.lexicon, tokens, tok) {
                        Err(why) => {
                            let r = reason(&why);
                            (
                                Cell::Text(TextValue::NotRecorded(r.clone())),
                                Cell::Empty,
                                Cell::Value(Value::NotRecorded(r.clone())),
                                Cell::Value(Value::NotRecorded(r.clone())),
                                Cell::Text(TextValue::NotRecorded(r)),
                            )
                        }
                        Ok(spelling) => match self.definitions.doctrine_sub(spelling) {
                            Ok(Some(info)) => {
                                let sub_name = resolve_name_key(&self.names, spelling, info.choice.name_key);
                                let sub_art = resolve_art(info.choice.icon, spelling, &sub_name);
                                let (max_c, count_c, next_c) = match info.rewards {
                                    Ok(rewards) => {
                                        let steps: Vec<Result<i64, String>> = rewards.iter().map(|r| r.threshold_fixed5.clone()).collect();
                                        let total = rewards.len();
                                        let next_c = if track.rewards >= 0 && (track.rewards as usize) < total {
                                            Cell::Text(self.names.text(&rewards[track.rewards as usize].name_key))
                                        } else {
                                            Cell::Empty
                                        };
                                        let count_c = Cell::Value(Value::known(Fixed::integer(total as i128)));
                                        match game_model::doctrines::cumulative_thresholds(&steps) {
                                            Ok(cum) => {
                                                for (ord, (rew, &at_val)) in rewards.iter().zip(&cum).enumerate() {
                                                    reward_rows.push((ord as u32, self.names.text(&rew.name_key), fixed5(at_val)));
                                                }
                                                let max_v = match game_model::doctrines::track_ceiling(&cum) {
                                                    Some(ceiling) => fixed5(ceiling),
                                                    None => Value::NotApplicable(reason("This subdoctrine has no mastery reward thresholds")),
                                                };
                                                (Cell::Value(max_v), count_c, next_c)
                                            }
                                            Err(why) => {
                                                let r = reason(&why);
                                                (Cell::Value(Value::NotRecorded(r)), count_c, next_c)
                                            }
                                        }
                                    }
                                    Err(why) => {
                                        let r = reason(&why);
                                        (
                                            Cell::Value(Value::NotRecorded(r.clone())),
                                            Cell::Value(Value::NotRecorded(r.clone())),
                                            Cell::Text(TextValue::NotRecorded(r)),
                                        )
                                    }
                                };
                                (Cell::Text(sub_name), sub_art, max_c, count_c, next_c)
                            }
                            Ok(None) => {
                                let r = reason("This subdoctrine is not in the recording's game content");
                                (
                                    Cell::Text(self.names.text(spelling)),
                                    Cell::Empty,
                                    Cell::Value(Value::NotRecorded(r.clone())),
                                    Cell::Value(Value::NotRecorded(r.clone())),
                                    Cell::Text(TextValue::NotRecorded(r)),
                                )
                            }
                            Err(why) => {
                                let sub_name = if why == NOT_OPENED { self.names.text(spelling) } else { TextValue::NotRecorded(reason(&why)) };
                                let r = reason(&why);
                                (
                                    Cell::Text(sub_name),
                                    Cell::Empty,
                                    Cell::Value(Value::NotRecorded(r.clone())),
                                    Cell::Value(Value::NotRecorded(r.clone())),
                                    Cell::Text(TextValue::NotRecorded(r)),
                                )
                            }
                        },
                    }
                    }
                };
                let id = RowId::Track(slot, folder.ordinal, track.ordinal);
                let row_key = RowKey::new(format!("{}/f/{}/t/{}", country.key.as_str(), folder.ordinal, track.ordinal));
                self.shown.set(
                    id,
                    row_key,
                    vec![
                        folder_ord.clone(),
                        Cell::Text(folder_id.clone()),
                        Cell::Text(folder_name.clone()),
                        grand_cell.clone(),
                        track_ord_cell.clone(),
                        sub_cell,
                        Cell::Value(Value::known(Fixed::integer(i128::from(track.rewards)))),
                        Cell::Value(fixed5(track.mastery)),
                        Cell::Value(fixed5(track.bank)),
                        Cell::Value(fixed5(track.daily)),
                        Cell::Value(fixed5(track.effective)),
                        Cell::Text(track_name),
                        art_cell,
                        max_cell,
                        count_cell,
                        next_cell,
                        Cell::Empty,
                        completed_cell.clone(),
                    ],
                );
                keys.push(id);
                for (r_ord, r_name, r_threshold) in reward_rows {
                    let r_id = RowId::Reward(slot, folder.ordinal, track.ordinal, r_ord);
                    let r_key = RowKey::new(format!("{}/f/{}/t/{}/r/{r_ord}", country.key.as_str(), folder.ordinal, track.ordinal));
                    self.shown.set(
                        r_id,
                        r_key,
                        vec![
                            folder_ord.clone(),
                            Cell::Text(folder_id.clone()),
                            Cell::Empty,
                            Cell::Empty,
                            track_ord_cell.clone(),
                            Cell::Text(r_name),
                            Cell::Empty,
                            Cell::Value(r_threshold),
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Empty,
                            Cell::Value(Value::known(Fixed::integer(i128::from(r_ord)))),
                            Cell::Empty,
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

impl Fold for Doctrine {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let folders_in = at.input(2);
        let tracks_in = at.input(3);
        let tokens = at.input(4);
        self.lexicon.hour(&tokens);

        let refusal = holders
            .holding()
            .refused()
            .cloned()
            .or_else(|| (!folders_in.complete()).then(|| folders_in.refused("Doctrine folders are")))
            .or_else(|| (!tracks_in.complete()).then(|| tracks_in.refused("Doctrine tracks are")));
        if let Some(why) = refusal {
            self.clear_cache();
            self.shown.clear();
            self.shown.populate(Population::default());
            self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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
        let tokens_dirty = tokens.whole
            || tokens.moved
            || (!tokens.quiet()
                && tokens
                    .deleted()
                    .iter()
                    .copied()
                    .chain(tokens.touched())
                    .any(|(_, key)| u32::try_from(key).is_ok_and(|token| self.used_tokens.contains(&token))));
        let rebuild_all = listing || holders.whole() || holders.renamed() || folders_in.whole || tracks_in.whole || tokens_dirty;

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
        self.shown.refuse(Some(widget_data::missing::Missing::from(reason)));
        self.refused = true;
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

pub struct DoctrineFolders {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl DoctrineFolders {
    pub fn new(facts: &Facts) -> Self {
        Self {
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            shown: Shown::new(doctrine_folders_columns()),
            populated: false,
        }
    }
}

impl Fold for DoctrineFolders {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.shown.clear();
            self.shown.refuse(None);
            self.populated = false;
        }
        if self.populated {
            return;
        }
        self.shown.refuse(None);
        self.populated = true;
        match self.definitions.doctrine_folders() {
            Ok(list) => {
                for (ord, token) in list.into_iter().enumerate() {
                    let row_id = u32::try_from(ord).unwrap_or(u32::MAX);
                    let (name, art) = match self.definitions.doctrine_folder(&token) {
                        Ok(Some(info)) => {
                            let name = resolve_name_key(&self.names, &token, info.name_key);
                            let art = resolve_art(info.icon, &token, &name);
                            (name, art)
                        }
                        Ok(None) => (self.names.text(&token), Cell::Empty),
                        Err(why) => (TextValue::NotRecorded(reason(&why)), Cell::Empty),
                    };
                    self.shown.set(
                        row_id,
                        RowKey::new(token),
                        vec![Cell::Text(name), art, Cell::Value(Value::known(Fixed::integer(ord as i128)))],
                    );
                }
                self.shown.populate(Population::default());
            }
            Err(why) => {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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
    use replay_data::rows::{DoctrineFolderRow, DoctrineTrackRow, LexicalTokenRow, TableId, TagNameRow};
    use timeline::Span;

    use super::*;

    struct DoctrineDefs;

    impl DefinitionSource for DoctrineDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn doctrine_folders(&self) -> Result<Vec<String>, String> {
            Ok(vec!["zz_land_manual".to_owned(), "zz_air_manual".to_owned()])
        }
        fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
            match token {
                "zz_land_manual" => Ok(Some(DoctrineFolderInfo {
                    name_key: Ok(Some("ZZ_LAND_MANUAL_TITLE".to_owned())),
                    icon: Ok(Some("GFX_zz_land_tab".to_owned())),
                })),
                "zz_air_manual" => Ok(Some(DoctrineFolderInfo {
                    name_key: Ok(Some("zz_air_manual".to_owned())),
                    icon: Ok(None),
                })),
                _ => Ok(None),
            }
        }
        fn doctrine_grand(&self, token: &str) -> Result<Option<DoctrineChoice>, String> {
            match token {
                "zz_grand_spear" => Ok(Some(DoctrineChoice {
                    name_key: Ok(Some("ZZ_GRAND_SPEAR_TITLE".to_owned())),
                    icon: Ok(Some("GFX_zz_grand_spear".to_owned())),
                })),
                _ => Ok(None),
            }
        }
        fn doctrine_track_name_key(&self, grand_token: &str, track_ordinal: usize) -> Result<Option<String>, String> {
            if grand_token != "zz_grand_spear" {
                return Ok(None);
            }
            Ok(match track_ordinal {
                0 => Some("ZZ_TRACK_VAN".to_owned()),
                1 => Some("ZZ_TRACK_FLANK".to_owned()),
                2 => Some("ZZ_TRACK_MOD".to_owned()),
                _ => None,
            })
        }
        fn doctrine_sub(&self, token: &str) -> Result<Option<DoctrineSubInfo>, String> {
            match token {
                "zz_sub_flank" => Ok(Some(DoctrineSubInfo {
                    choice: DoctrineChoice {
                        name_key: Ok(Some("ZZ_SUB_FLANK_TITLE".to_owned())),
                        icon: Ok(Some("GFX_zz_sub_flank".to_owned())),
                    },
                    rewards: Ok(vec![
                        DoctrineReward { token: "step_a".to_owned(), name_key: "zz_sub_flank_step_a".to_owned(), threshold_fixed5: Ok(10_000_000) },
                        DoctrineReward { token: "step_b".to_owned(), name_key: "zz_sub_flank_step_b".to_owned(), threshold_fixed5: Ok(10_000_000) },
                        DoctrineReward { token: "step_c".to_owned(), name_key: "zz_sub_flank_step_c".to_owned(), threshold_fixed5: Ok(15_000_000) },
                    ]),
                })),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-doctrine-defs");
        }
    }

    pub(crate) fn doctrine_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("ZZ_LAND_MANUAL_TITLE", "Field Manual");
        names.insert("ZZ_GRAND_SPEAR_TITLE", "Spearhead Line");
        names.insert("ZZ_SUB_FLANK_TITLE", "Flank Drill");
        names.insert("zz_air_manual", "Sky Manual");
        names.insert("ZZ_TRACK_VAN", "Vanguard Column");
        names.insert("ZZ_TRACK_FLANK", "Flank Wing");
        names.insert("ZZ_TRACK_MOD", "Reserve Column");
        names.insert("zz_sub_flank_step_a", "Rapid Advance");
        names.insert("zz_sub_flank_step_b", "Encirclement");
        names.insert("zz_sub_flank_step_c", "Deep Pursuit");
        let rec = recording(36, |s, h| {
            snapshot(
                s,
                TableId::TagNames,
                &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }],
            );
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 101)]);
            if h == 35 {
                return;
            }
            snapshot(
                s,
                TableId::LexicalTokens,
                &[
                    LexicalTokenRow { token: 10, literal: b"zz_land_manual".to_vec() },
                    LexicalTokenRow { token: 11, literal: b"zz_grand_spear".to_vec() },
                    LexicalTokenRow { token: 12, literal: b"zz_sub_flank".to_vec() },
                    LexicalTokenRow { token: 13, literal: b"zz_air_manual".to_vec() },
                    LexicalTokenRow { token: 14, literal: b"zz_mod_sub".to_vec() },
                ],
            );
            snapshot(
                s,
                TableId::DoctrineFolders,
                &[
                    DoctrineFolderRow { slot: 0, ordinal: 0, folder: 10, grand_doctrine: Some(11), completed_subdoctrines: vec![12, 14] },
                    DoctrineFolderRow { slot: 0, ordinal: 1, folder: 13, grand_doctrine: None, completed_subdoctrines: Vec::new() },
                    DoctrineFolderRow { slot: 9, ordinal: 0, folder: 10, grand_doctrine: None, completed_subdoctrines: Vec::new() },
                ],
            );
            let gain = i64::from(h / 12) * 15_000;
            snapshot(
                s,
                TableId::DoctrineTracks,
                &[
                    DoctrineTrackRow {
                        slot: 0,
                        folder: 0,
                        ordinal: 0,
                        sub_doctrine: Some(12),
                        rewards: 2,
                        mastery: 12_500_000 + gain,
                        mastery_bank: 0,
                        daily_mastery: 45_000,
                        effective_daily_mastery: 55_000,
                    },
                    DoctrineTrackRow {
                        slot: 0,
                        folder: 0,
                        ordinal: 1,
                        sub_doctrine: None,
                        rewards: 0,
                        mastery: 0,
                        mastery_bank: 3_400_000,
                        daily_mastery: 0,
                        effective_daily_mastery: 0,
                    },
                    DoctrineTrackRow {
                        slot: 0,
                        folder: 0,
                        ordinal: 2,
                        sub_doctrine: Some(14),
                        rewards: 1,
                        mastery: 5_000_000,
                        mastery_bank: 0,
                        daily_mastery: 20_000,
                        effective_daily_mastery: 20_000,
                    },
                ],
            );
        });
        Campaign {
            facts: Facts {
                names: Arc::new(names),
                definitions: Arc::new(Definitions::with_source(Arc::new(DoctrineDefs))),
                ..Facts::default()
            },
            recording: rec,
            stretches: vec![(0, 0, 35)],
            span: Span::new(0, 35).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn a_doctrine_icon_names_its_stand_in_by_the_whole_name() {
        let name = widget_data::TextValue::Known(widget_data::Text::new("Vanguard Column Doctrine").unwrap());
        let Cell::Art(art) = super::resolve_art(Ok(Some("GFX_zz_icon".to_owned())), "zz_token", &name) else { panic!("an icon") };
        assert_eq!(&*art.short, "Vanguard Column Doctrine", "the stand-in is named whole; whether it fits is the tag's own room");
    }

    #[test]
    fn doctrine_folders_of_the_zero_country_or_a_vacant_dynamic_slot_are_never_unplaced() {
        let rec = recording(2, |s, _| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"D06".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQB", 2, 1, 101), holder("D06", 3, 2, 2)]);
            snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zz_land_manual".to_vec() }]);
            snapshot(
                s,
                TableId::DoctrineFolders,
                &[
                    DoctrineFolderRow { slot: 0, ordinal: 0, folder: 10, grand_doctrine: None, completed_subdoctrines: Vec::new() },
                    DoctrineFolderRow { slot: 1, ordinal: 0, folder: 10, grand_doctrine: None, completed_subdoctrines: Vec::new() },
                    DoctrineFolderRow { slot: 2, ordinal: 0, folder: 10, grand_doctrine: None, completed_subdoctrines: Vec::new() },
                ],
            );
            snapshot::<DoctrineTrackRow>(s, TableId::DoctrineTracks, &[]);
        });
        let mut identities = dataset::Identities::default();
        identities.known(0, 1);
        identities.vacant("D06", 0);
        let mut campaign = Campaign { recording: rec, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), ..doctrine_campaign() };
        campaign.facts.identities = Arc::new(identities);
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &DOCTRINE.instance(DOCTRINE.defaults()));
        assert_eq!((states[&1].population.unplaced, states[&1].population.refused.as_ref()), (0, None), "slot 0 is the game's zero country and slot 2 a dynamic slot the game has not given a country, so their folders are no reading to place");
        assert!(states[&1].table.position(&RowKey::from("KQB#1/f/0")).is_some(), "the held country's folder is listed");
    }

    #[test]
    fn doctrine_fold_resolves_names_tracks_unplaced_slots_and_refusals() {
        let campaign = doctrine_campaign();
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &DOCTRINE.instance(DOCTRINE.defaults()));
        let s0 = &states[&0];
        assert!(s0.missing.is_none());
        assert_eq!(s0.population.unplaced, 1, "unheld slot 9 counted as unplaced");
        let col = |name: &str| s0.table.column(name).unwrap();
        let t0 = s0.table.position(&RowKey::from("KQA#0/f/0/t/0")).expect("track 0");
        assert_eq!(s0.table.cell(t0, col(COL_FOLDER_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Field Manual"));
        assert_eq!(s0.table.cell(t0, col(COL_GRAND_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Spearhead Line"));
        assert_eq!(s0.table.cell(t0, col(COL_SUB_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Drill"));
        assert_eq!(s0.table.cell(t0, col(COL_TRACK_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Vanguard Column"));
        assert!(matches!(s0.table.cell(t0, col(COL_ART)), Cell::Art(a) if a.handle.contains("GFX_zz_sub_flank")));
        assert_eq!(s0.table.cell(t0, col(COL_MASTERY)).value().and_then(Value::measured), Fixed::from_i64(12_500_000, 5).ok());
        assert_eq!(s0.table.cell(t0, col(COL_MAX)).value().and_then(Value::measured), Fixed::from_i64(35_000_000, 5).ok());
        assert_eq!(s0.table.cell(t0, col(COL_REWARD_COUNT)).value().and_then(Value::measured), Some(Fixed::integer(3)));
        assert_eq!(s0.table.cell(t0, col(COL_NEXT_REWARD)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Deep Pursuit"));

        let r2 = s0.table.position(&RowKey::from("KQA#0/f/0/t/0/r/2")).expect("reward 2 row");
        assert_eq!(s0.table.cell(r2, col(COL_SUB_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Deep Pursuit"));
        assert_eq!(s0.table.cell(r2, col(COL_MASTERY)).value().and_then(Value::measured), Fixed::from_i64(35_000_000, 5).ok());

        assert_eq!(
            s0.table.cell(t0, col(COL_COMPLETED)).text().and_then(TextValue::text).map(|t| t.as_str()),
            Some("Flank Drill, zz_mod_sub"),
            "completed subdoctrines are named in recorded order, an unlocalised one by its key"
        );
        assert!(matches!(s0.table.cell(r2, col(COL_COMPLETED)), Cell::Empty), "a reward row carries no folder facts");
        let air = s0.table.position(&RowKey::from("KQA#0/f/1")).expect("air folder row");
        assert!(matches!(s0.table.cell(air, col(COL_COMPLETED)), Cell::Empty), "no completed subdoctrines: empty");

        let t1 = s0.table.position(&RowKey::from("KQA#0/f/0/t/1")).expect("unchosen track 1");
        assert_eq!(s0.table.cell(t1, col(COL_TRACK_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Wing"));

        let t2 = s0.table.position(&RowKey::from("KQA#0/f/0/t/2")).expect("unlocalised mod subdoctrine");
        assert!(matches!(s0.table.cell(t2, col(COL_SUB_NAME)), Cell::Text(TextValue::Known(t)) if t.as_str() == "zz_mod_sub"), "a subdoctrine the localisation has no entry for is its key, as the game shows it");
        assert!(matches!(s0.table.cell(t2, col(COL_MAX)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("game content")));

        assert!(s0.table.position(&RowKey::from("KQA#0/f/1")).is_some(), "folder with no tracks gets a folder-only row");
        assert!(states[&35].missing.as_deref().is_some_and(|m| m.contains("Doctrine folders")));
        assert_eq!(states[&35].population, dataset::rows::Population::default(), "a refused hour keeps no unplaced count from the hour before it, so it reads the same however it was reached");
    }
}
