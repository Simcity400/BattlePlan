use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{LEXICON, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, NumberFormat, Text, TextValue, Value};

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

pub const UNPLACED_WHY: &str = "Some doctrine folders belong to a slot no country holds at this hour";
pub const TOKEN_NOT_RECORDED: &str = "The doctrine token is not recorded in LexicalTokens";

pub static DOCTRINE: Descriptor = Descriptor {
    name: "research.doctrine",
    version: 1,
    title: "Doctrine mastery",
    shape: Shape::Table,
    key: "The country's TAG#slot, folder ordinal and track ordinal (TAG#slot/f/{folder}/t/{track}), or TAG#slot/f/{folder} for a folder with no tracks",
    columns: &[
        ColumnSpec::new(COL_FOLDER_ORDINAL, CellKind::Value, "The zero-based ordinal of the doctrine folder").label("Folder ordinal"),
        ColumnSpec::new(COL_FOLDER_ID, CellKind::Text, "The lexical token spelling of the doctrine folder").label("Folder key"),
        ColumnSpec::new(COL_FOLDER_NAME, CellKind::Text, "The doctrine folder's name from the recording's names fact, or partial with the token when unlocalised").label("Folder"),
        ColumnSpec::new(COL_GRAND_NAME, CellKind::Text, "The chosen grand doctrine's name from the recording's names fact; empty when no grand doctrine is chosen").label("Grand doctrine"),
        ColumnSpec::new(COL_TRACK_ORDINAL, CellKind::Value, "The zero-based ordinal of the doctrine track; empty on a folder-only row").label("Track ordinal"),
        ColumnSpec::new(COL_SUB_NAME, CellKind::Text, "The chosen subdoctrine's name from the recording's names fact; empty when no subdoctrine is chosen").label("Subdoctrine"),
        ColumnSpec::new(COL_UNLOCKED, CellKind::Value, "The recorded count of unlocked mastery reward steps on this track").label("Unlocked"),
        ColumnSpec::new(COL_MASTERY, CellKind::Value, "Recorded mastery on this track (fixed5)").label("Mastery"),
        ColumnSpec::new(COL_BANK, CellKind::Value, "Recorded banked mastery on this track (fixed5)").label("Banked"),
        ColumnSpec::new(COL_DAILY, CellKind::Value, "Recorded units' daily mastery gain on this track (fixed5)").label("Units' daily gain"),
        ColumnSpec::new(COL_EFFECTIVE_DAILY, CellKind::Value, "Recorded effective daily mastery gain on this track (fixed5)").label("Daily gain"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, DoctrineFolders or DoctrineTracks is not complete; missing LexicalTokens marks doctrine names not recorded while keeping mastery figures; doctrine folders whose slot no country holds are counted as not placed",
};

const FOLDER_FIELDS: [&str; 2] = ["folder", "grand_doctrine"];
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
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Doctrine::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    DOCTRINE
        .columns
        .iter()
        .map(|c| match c.key {
            COL_FOLDER_ORDINAL | COL_TRACK_ORDINAL | COL_UNLOCKED => Column::new(c.key, c.label).format(Format::Integer),
            COL_MASTERY | COL_BANK | COL_DAILY | COL_EFFECTIVE_DAILY => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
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
}

fn known_text(words: &str) -> TextValue {
    Text::new(words).map_or_else(|_| TextValue::NotRecorded(reason("Text could not be formatted")), TextValue::Known)
}

fn fixed5(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("Doctrine figure overflowed fixed range")), Value::known)
}

fn spell_name(lexicon: &Lexicon, tokens: &In<'_>, names: &Names, token: u32) -> (TextValue, TextValue) {
    match lexicon.spelling(tokens, token) {
        Ok(Some(spelling)) => (known_text(spelling), names.text(spelling)),
        Ok(None) => {
            let why = reason(&format!("{TOKEN_NOT_RECORDED} (token {token})"));
            (TextValue::NotRecorded(why.clone()), TextValue::NotRecorded(why))
        }
        Err(why) => {
            let r = reason(&why);
            (TextValue::NotRecorded(r.clone()), TextValue::NotRecorded(r))
        }
    }
}

pub struct Doctrine {
    names: Arc<Names>,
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

impl Doctrine {
    pub fn new(names: Arc<Names>) -> Self {
        Self {
            names,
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
            let (folder_id, folder_name) = spell_name(&self.lexicon, tokens, &self.names, folder.folder_token);
            let grand_cell = match folder.grand_token {
                Some(tok) => Cell::Text(spell_name(&self.lexicon, tokens, &self.names, tok).1),
                None => Cell::Empty,
            };
            let folder_ord = Cell::Value(Value::known(Fixed::integer(i128::from(folder.ordinal))));
            let tracks: Vec<TrackRow> = self.tracks.range((slot, folder.ordinal, 0)..=(slot, folder.ordinal, u32::MAX)).map(|(_, &t)| t).collect();
            if tracks.is_empty() {
                let id = RowId::Folder(slot, folder.ordinal);
                let row_key = RowKey::new(format!("{}/f/{}", country.key.as_str(), folder.ordinal));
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
                    ],
                );
                keys.push(id);
                continue;
            }
            for track in tracks {
                let sub_cell = match track.sub_token {
                    Some(tok) => Cell::Text(spell_name(&self.lexicon, tokens, &self.names, tok).1),
                    None => Cell::Empty,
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
                        Cell::Value(Value::known(Fixed::integer(i128::from(track.ordinal)))),
                        sub_cell,
                        Cell::Value(Value::known(Fixed::integer(i128::from(track.rewards)))),
                        Cell::Value(fixed5(track.mastery)),
                        Cell::Value(fixed5(track.bank)),
                        Cell::Value(fixed5(track.daily)),
                        Cell::Value(fixed5(track.effective)),
                    ],
                );
                keys.push(id);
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

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Facts, Names};
    use replay_data::rows::{DoctrineFolderRow, DoctrineTrackRow, LexicalTokenRow, TableId, TagNameRow};
    use timeline::Span;

    use super::*;

    pub(crate) fn doctrine_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("zz_land_manual", "Field Manual");
        names.insert("zz_grand_spear", "Spearhead Line");
        names.insert("zz_sub_flank", "Flank Drill");
        names.insert("zz_air_manual", "Sky Manual");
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
                    DoctrineFolderRow { slot: 0, ordinal: 0, folder: 10, grand_doctrine: Some(11), completed_subdoctrines: Vec::new() },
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
            facts: Facts { names: Arc::new(names), ..Facts::default() },
            recording: rec,
            stretches: vec![(0, 0, 35)],
            span: Span::new(0, 35).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn doctrine_fold_resolves_names_tracks_unplaced_slots_and_refusals() {
        let campaign = doctrine_campaign();
        let states = bake::testing::states(&campaign, dataset::Registration::Chain(&DATASET), &DOCTRINE.instance(DOCTRINE.defaults()));
        let s0 = &states[&0];
        assert!(s0.missing.is_none());
        assert_eq!(s0.population.unplaced, 1, "unheld slot 9 counted as unplaced");
        let col = |name: &str| s0.table.column(name).unwrap();
        let t0 = s0.table.position(&RowKey::from("KQA#0/f/0/t/0")).expect("track 0");
        assert_eq!(s0.table.cell(t0, col(COL_FOLDER_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Field Manual"));
        assert_eq!(s0.table.cell(t0, col(COL_GRAND_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Spearhead Line"));
        assert_eq!(s0.table.cell(t0, col(COL_SUB_NAME)).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Flank Drill"));
        assert_eq!(s0.table.cell(t0, col(COL_MASTERY)).value().and_then(Value::measured), Fixed::from_i64(12_500_000, 5).ok());

        let t2 = s0.table.position(&RowKey::from("KQA#0/f/0/t/2")).expect("unlocalised mod subdoctrine");
        assert!(matches!(s0.table.cell(t2, col(COL_SUB_NAME)), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "zz_mod_sub"));

        assert!(s0.table.position(&RowKey::from("KQA#0/f/1")).is_some(), "folder with no tracks gets a folder-only row");
        assert!(states[&35].missing.as_deref().is_some_and(|m| m.contains("Doctrine folders")));
    }
}
