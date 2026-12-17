use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::catalogue::PART;
use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::NameKey;
use dataset::rows::{Population, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, ParamSpec, Shape, Shown, State, TAG};
use game_model::naval_losses::{CONVOYS, SHIPS};
use replay_data::rows::{NavalLossTotalRow, SunkShipEntry, TableId};
use widget_data::model::{Cell, CodecError, Column, Paint, Reader, Writer};
use widget_data::{Bound, Fixed, Format, TextValue, Value};

use crate::losses::{Count, FIELDS, Holder, LOST, LossTracker, NOT_COUNTING, PERIOD_PARAM, Period, SUNK_BY};

pub const ATTRIBUTION_PARAM: ParamSpec = ParamSpec {
    name: "attribution",
    choices: &["lost", "sunkBy"],
    default: "lost",
    meaning: "Whether to count ships and convoys the country lost (lost) or enemy ships and convoys it sank (sunkBy)",
};

pub const SHIP_PART_PREFIX: &str = "part:ship:";
pub const CONVOY_PART: &str = "part:convoys";

pub const BOTH_COL: ColumnSpec = ColumnSpec::new("both", CellKind::Value, "Ships and convoys in the selected attribution and period").label("Ships And Convoys").unit("Ships And Convoys");
pub const SHIPS_COL: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "Ships in the selected attribution and period").label("Ships").unit("Ships");
pub const CONVOYS_COL: ColumnSpec = ColumnSpec::new("convoys", CellKind::Value, "Convoys in the selected attribution and period").label("Convoys").unit("Convoys");

pub static SUNK_CLASSES: Descriptor = Descriptor {
    name: "naval.sunk-classes",
    version: 7,
    title: "Naval losses by ship class",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country held at the hour, or with recorded naval loss totals",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        BOTH_COL,
        SHIPS_COL,
        CONVOYS_COL,
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "Naval losses of one ship class (part:ship:<class>, canonicalised and ordered by the recording's naval sub-unit content order) or convoys (part:convoys); class tokens without a recorded spelling remain separate")
            .unit("Ships And Convoys")
            .family()
            .words(part_words),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ATTRIBUTION_PARAM, PERIOD_PARAM],
    missing: "The hour is refused while TagHolders or NavalLossTotals is not complete, or while neither ships nor convoys are being counted; a kind whose counting has not begun is not recorded with its reason, and so is the sum of both kinds; a country whose ship-class breakdown from SunkShips is absent, unreadable, incomplete, missing its month opening, or does not reconcile with its ship total keeps its totals and holds why in its composition cell; a class token without a recorded spelling stays separate; a held country with no naval loss rows lost and sank nothing since the counting began, so each kind being counted is zero for it; sinkings the game may have forgotten or could not list make the count a lower bound (at least that many). The recorder counts each run from zero; a carried join hands this fold the branch's totals and class counts so far and the running count adds the new run's to them, at least, naming the hours, when the join missed hours or the run's first hour",
};

const TOTALS_AT: usize = 2;
const SUNK_AT: usize = 3;
const LINKS_AT: usize = 4;
const TOKENS_AT: usize = 5;

pub static DATASET: Dataset = Dataset {
    descriptor: &SUNK_CLASSES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::NavalLossTotals, columns: &FIELDS, keyed: false },
        Input { table: TableId::SunkShips, columns: &["entries"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| fold::lent(SunkClasses::new(instance, facts), facts, DATASET.inputs),
};

pub const UNAVAILABLE: &str = "Ship class name unavailable";
const CONVOYS_LABEL: &str = "Convoys";

fn part_words(key: &str) -> Option<String> {
    if key == CONVOY_PART {
        return Some(CONVOYS_LABEL.to_owned());
    }
    key.strip_prefix(PART)?.starts_with("ship::token/").then(|| UNAVAILABLE.to_owned())
}
pub const NOT_RECONCILED: &str = "Ship class breakdown does not reconcile with the recorded ship loss total at this hour";
pub const MONTH_CLASSES_MISSING: &str = "The month's opening ship class counts were not recorded";

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClassPart {
    key: String,
    label: String,
    order: Option<u32>,
    unresolved: bool,
    named: Option<NameKey>,
}

fn sort_parts(parts: &mut [Arc<ClassPart>]) {
    parts.sort_by(|a, b| (a.unresolved, a.order.is_none(), a.order, &a.key).cmp(&(b.unresolved, b.order.is_none(), b.order, &b.key)));
}

pub fn column_label(facts: &Facts, key: &NameKey) -> Option<String> {
    let [NameKey::Spelling(spelling), NameKey::Spelling(canonical)] = key.list() else { return None };
    Some(localised_label(&facts.names, spelling, canonical))
}

fn localised_label(names: &Names, spelling: &str, canonical: &str) -> String {
    if names.is_withheld(spelling) {
        return dataset::WITHHELD_LABEL.to_owned();
    }
    match names.get(spelling) {
        Ok(Some(name)) if !name.is_empty() => name,
        Err(_) => spelling.to_owned(),
        _ if canonical.is_empty() => UNAVAILABLE.to_owned(),
        _ => names.label(canonical),
    }
}

fn base_columns() -> Vec<Column> {
    vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new(BOTH_COL.key, BOTH_COL.label).format(Format::Integer),
        Column::new(SHIPS_COL.key, SHIPS_COL.label).format(Format::Integer),
        Column::new(CONVOYS_COL.key, CONVOYS_COL.label).format(Format::Integer),
        Column::new(COMPOSITION.key, COMPOSITION.label),
    ]
}

fn entry_hash(entry: &SunkShipEntry) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    };
    for text in [&entry.ship_name, &entry.attribution_name, &entry.class_name, &entry.attribution_class_name] {
        eat(&(text.len() as u64).to_le_bytes());
        eat(text);
    }
    for word in [
        entry.victim_country,
        entry.attacker_country,
        entry.sink_hour as u32,
        entry.class_token,
        entry.attribution_class_token,
        entry.model_level as u32,
        entry.province,
    ] {
        eat(&word.to_le_bytes());
    }
    for word in [entry.victim_equipment_variant, entry.damage_source_reference, entry.battle] {
        eat(&word.to_le_bytes());
    }
    eat(&[entry.attribution_class_present, entry.province_present, entry.cause_record, entry.assisted_kill]);
    hash
}

type SeenShips = HashMap<u64, Vec<(SunkShipEntry, u32)>>;

fn build_multiset(entries: Vec<SunkShipEntry>) -> SeenShips {
    let mut out: SeenShips = HashMap::new();
    for entry in entries {
        let bucket = out.entry(entry_hash(&entry)).or_default();
        if let Some((_, count)) = bucket.iter_mut().find(|(held, _)| *held == entry) {
            *count = count.saturating_add(1);
        } else {
            bucket.push((entry, 1));
        }
    }
    out
}

fn count_in(seen: &Kept<u64, Vec<(SunkShipEntry, u32)>>, hash: u64, entry: &SunkShipEntry) -> u32 {
    seen.get(&hash)
        .and_then(|bucket| bucket.iter().find(|(held, _)| held == entry))
        .map_or(0, |(_, count)| *count)
}

fn adopt(seen: &mut Kept<u64, Vec<(SunkShipEntry, u32)>>, now: SeenShips) {
    let gone: Vec<u64> = seen.keys().filter(|hash| !now.contains_key(*hash)).copied().collect();
    for hash in gone {
        seen.remove(&hash);
    }
    for (hash, bucket) in now {
        if seen.get(&hash) != Some(&bucket) {
            seen.insert(hash, bucket);
        }
    }
}

fn copy_counts(from: &Kept<Holder, BTreeMap<u32, i64>>, to: &mut Kept<Holder, BTreeMap<u32, i64>>) {
    let gone: Vec<Holder> = to.keys().filter(|holder| !from.contains_key(holder)).copied().collect();
    for holder in gone {
        to.remove(&holder);
    }
    for (&holder, counts) in from.iter() {
        if to.get(&holder) != Some(counts) {
            to.insert(holder, counts.clone());
        }
    }
}

fn note_incomplete(incomplete: &mut Kept<u32, Arc<str>>, slot: u32, why: &str) {
    if incomplete.get(&slot).map(|held| &**held) != Some(why) {
        incomplete.insert(slot, Arc::from(why));
    }
}

const SCALARS: u8 = handover::OWN;
const TRACKER: u8 = handover::OWN + 1;
const SEEN_SHIPS: u8 = handover::OWN + 7;
const CLASS_COUNTS: u8 = handover::OWN + 8;
const OPENING_CLASSES: u8 = handover::OWN + 9;
const INCOMPLETE: u8 = handover::OWN + 10;
const PARTS: u8 = handover::OWN + 11;
const CLASS_BANK: u8 = handover::OWN + 12;
const UNCOUNTED: u8 = CLASS_BANK + 3;

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: &u32) {
    w.u64(u64::from(*value));
}

fn u32_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_bytes(w: &mut Writer, bytes: &[u8]) {
    w.list(bytes, |w, byte| w.u8(*byte));
}

fn bytes_of(r: &mut Reader<'_>) -> Result<Vec<u8>, CodecError> {
    r.list(|r| r.u8())
}

pub(crate) fn put_sunk(w: &mut Writer, entry: &SunkShipEntry) {
    put_bytes(w, &entry.ship_name);
    put_bytes(w, &entry.attribution_name);
    put_bytes(w, &entry.class_name);
    put_bytes(w, &entry.attribution_class_name);
    put_u32(w, &entry.victim_country);
    put_u32(w, &entry.attacker_country);
    put_i32(w, &entry.sink_hour);
    put_u32(w, &entry.class_token);
    put_u32(w, &entry.attribution_class_token);
    w.u8(entry.attribution_class_present);
    put_i32(w, &entry.model_level);
    w.u64(entry.victim_equipment_variant);
    w.u64(entry.damage_source_reference);
    put_u32(w, &entry.province);
    w.u8(entry.province_present);
    w.u64(entry.battle);
    w.u8(entry.cause_record);
    w.u8(entry.assisted_kill);
}

pub(crate) fn sunk_of(r: &mut Reader<'_>) -> Result<SunkShipEntry, CodecError> {
    Ok(SunkShipEntry {
        ship_name: bytes_of(r)?,
        attribution_name: bytes_of(r)?,
        class_name: bytes_of(r)?,
        attribution_class_name: bytes_of(r)?,
        victim_country: u32_of(r)?,
        attacker_country: u32_of(r)?,
        sink_hour: i32_of(r)?,
        class_token: u32_of(r)?,
        attribution_class_token: u32_of(r)?,
        attribution_class_present: r.u8()?,
        model_level: i32_of(r)?,
        victim_equipment_variant: r.u64()?,
        damage_source_reference: r.u64()?,
        province: u32_of(r)?,
        province_present: r.u8()?,
        battle: r.u64()?,
        cause_record: r.u8()?,
        assisted_kill: r.u8()?,
    })
}

fn put_bucket(bucket: &Vec<(SunkShipEntry, u32)>, w: &mut Writer) {
    w.list(bucket, |w, (entry, count)| {
        put_sunk(w, entry);
        put_u32(w, count);
    });
}

fn bucket_of(r: &mut Reader<'_>) -> Result<Vec<(SunkShipEntry, u32)>, CodecError> {
    r.list(|r| Ok((sunk_of(r)?, u32_of(r)?)))
}

fn put_counts(counts: &BTreeMap<u32, i64>, w: &mut Writer) {
    w.usize(counts.len());
    for (token, n) in counts {
        put_u32(w, token);
        w.i64(*n);
    }
}

fn counts_of(r: &mut Reader<'_>) -> Result<BTreeMap<u32, i64>, CodecError> {
    Ok(r.list(|r| Ok((u32_of(r)?, r.i64()?)))?.into_iter().collect())
}

fn put_why(why: &Arc<str>, w: &mut Writer) {
    w.str(why);
}

fn why_of(r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
    r.str()
}

fn put_part(part: &ClassPart, w: &mut Writer) {
    w.str(&part.key);
    w.str(&part.label);
    w.opt(&part.order, put_u32);
    w.bool(part.unresolved);
    w.opt(&part.named, |w, key| key.put(w));
}

fn part_of(r: &mut Reader<'_>) -> Result<ClassPart, CodecError> {
    Ok(ClassPart { key: r.str()?.to_string(), label: r.str()?.to_string(), order: r.opt(u32_of)?, unresolved: r.bool()?, named: r.opt(NameKey::take)? })
}

fn sinking_refused(entry: &SunkShipEntry, hour: i32) -> bool {
    entry.sink_hour > hour
        || entry.cause_record > 1
        || entry.assisted_kill > 1
        || entry.province_present > 1
        || entry.attribution_class_present > 1
}

pub struct SunkClasses {
    attribution: u8,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    tracker: LossTracker,
    seen_holders: u64,
    refused: bool,
    mix_refused: Option<String>,
    col_entries: usize,
    col_link_slot: usize,
    col_literal: usize,
    ships_baselined: bool,
    ships_counted_from: Option<i32>,
    seen_ships: Kept<u64, Vec<(SunkShipEntry, u32)>>,
    class_counts: Kept<Holder, BTreeMap<u32, i64>>,
    class_bank: Banked<(u32, u32, u32), 1>,
    opening_classes: Kept<Holder, BTreeMap<u32, i64>>,
    opening_classes_ok: bool,
    last_sunk_ok: bool,
    sunk_unread: bool,
    sunk_decode_err: Option<String>,
    resolved: HashMap<u32, Arc<ClassPart>>,
    parts: Vec<Arc<ClassPart>>,
    index: HashMap<String, usize>,
    incomplete: Kept<u32, Arc<str>>,
    kept_parts: Kept<u32, ClassPart>,
    told: handover::Scalars,
}

impl SunkClasses {
    pub fn new(instance: &Instance, facts: &Facts) -> Self {
        let attribution = if instance.params.get(ATTRIBUTION_PARAM.name).unwrap_or(ATTRIBUTION_PARAM.default) == "sunkBy" {
            SUNK_BY
        } else {
            LOST
        };
        let period = Period::from_param(instance.params.get(PERIOD_PARAM.name).unwrap_or(PERIOD_PARAM.default));
        Self::with_params(attribution, period, Arc::clone(&facts.names), Arc::clone(&facts.definitions))
    }

    pub fn with_params(attribution: u8, period: Period, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let mut fold = Self {
            attribution,
            names,
            definitions,
            shown: Shown::new(Vec::new()),
            tracker: LossTracker::new(period),
            seen_holders: u64::MAX,
            refused: false,
            mix_refused: None,
            col_entries: fold::column(TableId::SunkShips, "entries"),
            col_link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            col_literal: fold::column(TableId::LexicalTokens, "literal"),
            ships_baselined: false,
            ships_counted_from: None,
            seen_ships: Kept::new(),
            class_counts: Kept::new(),
            class_bank: Banked::default(),
            opening_classes: Kept::new(),
            opening_classes_ok: false,
            last_sunk_ok: false,
            sunk_unread: false,
            sunk_decode_err: None,
            resolved: HashMap::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            incomplete: Kept::new(),
            kept_parts: Kept::new(),
            told: handover::Scalars::default(),
        };
        fold.shown = Shown::new(fold.columns());
        fold
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.refused);
            w.opt(&self.mix_refused, |w, why| w.str(why));
            w.bool(self.ships_baselined);
            w.opt(&self.ships_counted_from, put_i32);
            w.bool(self.opening_classes_ok);
            w.bool(self.last_sunk_ok);
            w.bool(self.sunk_unread);
            w.opt(&self.sunk_decode_err, |w, why| w.str(why));
            self.tracker.put_scalars(w);
        })
    }

    fn take_scalars(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        self.refused = r.bool()?;
        self.mix_refused = r.opt(|r| Ok(r.str()?.to_string()))?;
        self.ships_baselined = r.bool()?;
        self.ships_counted_from = r.opt(i32_of)?;
        self.opening_classes_ok = r.bool()?;
        self.last_sunk_ok = r.bool()?;
        self.sunk_unread = r.bool()?;
        self.sunk_decode_err = r.opt(|r| Ok(r.str()?.to_string()))?;
        self.tracker.take_scalars(r)
    }

    fn settle_kept(&mut self) {
        self.tracker.settle();
        self.seen_ships.settle();
        self.class_counts.settle();
        self.class_bank.settle();
        self.opening_classes.settle();
        self.incomplete.settle();
        self.kept_parts.settle();
    }

    fn mirror_parts(&mut self) {
        let len = u32::try_from(self.parts.len()).unwrap_or(u32::MAX);
        let gone: Vec<u32> = self.kept_parts.keys().filter(|&&at| at >= len).copied().collect();
        for at in gone {
            self.kept_parts.remove(&at);
        }
        for (at, part) in self.parts.iter().enumerate() {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            if self.kept_parts.get(&at) != Some(&**part) {
                self.kept_parts.insert(at, ClassPart::clone(part));
            }
        }
    }

    fn reset_ships(&mut self) {
        self.ships_baselined = false;
        self.ships_counted_from = None;
        self.seen_ships.clear();
        self.class_counts.clear();
        self.opening_classes.clear();
        self.opening_classes_ok = false;
        self.last_sunk_ok = false;
        self.sunk_unread = false;
        self.sunk_decode_err = None;
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = base_columns();
        for (i, part) in self.parts.iter().enumerate() {
            let slot = part.order.unwrap_or(i as u32);
            out.push(
                Column::new(format!("{PART}{}", part.key), part.label.as_str())
                    .format(Format::Integer)
                    .paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))),
            );
        }
        let convoy_slot = self
            .parts
            .iter()
            .filter_map(|p| p.order)
            .max()
            .map_or(self.parts.len() as u32, |m| m.saturating_add(1))
            .max(self.parts.len() as u32);
        out.push(
            Column::new(CONVOY_PART, CONVOYS_LABEL)
                .format(Format::Integer)
                .paint(Paint::Series(u8::try_from(convoy_slot % 256).unwrap_or(0))),
        );
        out
    }

    fn resolve_class(&mut self, token: u32, tokens: &In<'_>) -> Arc<ClassPart> {
        if let Some(part) = self.resolved.get(&token) {
            return Arc::clone(part);
        }
        let spelling = (token != 0)
            .then(|| tokens.find(u128::from(token)))
            .flatten()
            .and_then(|slot| tokens.text(self.col_literal, slot))
            .filter(|bytes| !bytes.is_empty())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .filter(|s| !s.starts_with(':'));
        let part = Arc::new(match spelling {
            Some(spelling) => {
                let canonical = spelling.to_ascii_lowercase();
                let order = self
                    .definitions
                    .sub_unit(spelling)
                    .ok()
                    .flatten()
                    .filter(|unit| unit.naval == Ok(true))
                    .and_then(|unit| unit.naval_order);
                let label = localised_label(&self.names, spelling, &canonical);
                let named = Some(NameKey::List(vec![NameKey::Spelling(Arc::from(spelling)), NameKey::Spelling(Arc::from(canonical.as_str()))]));
                ClassPart { key: format!("ship:{canonical}"), label, order, unresolved: false, named }
            }
            None => ClassPart { key: format!("ship::token/{token}"), label: UNAVAILABLE.to_owned(), order: None, unresolved: true, named: None },
        });
        self.resolved.insert(token, Arc::clone(&part));
        part
    }

    fn ingest_sunk(&mut self, sunk: &In<'_>, links: &In<'_>, holders: &Holders, hour: i32) -> bool {
        if !sunk.complete() {
            self.sunk_unread = true;
            self.sunk_decode_err = None;
            return false;
        }
        if self.ships_baselined && sunk.quiet() && !sunk.whole && !sunk.moved && !self.sunk_unread {
            return false;
        }
        let decoded = match sunk.rows().first() {
            None => Ok(Vec::new()),
            Some(&(slot, _)) => match sunk.opaque::<Vec<SunkShipEntry>>(self.col_entries, slot) {
                Some(Ok(list)) => Ok(list),
                Some(Err(_)) => Err("Sunk ships could not be read from the recording".to_owned()),
                None => Ok(Vec::new()),
            },
        };
        let entries = match decoded {
            Ok(list) => {
                self.sunk_decode_err = None;
                list
            }
            Err(why) => {
                self.sunk_unread = true;
                self.sunk_decode_err = Some(why);
                return true;
            }
        };
        let now = build_multiset(entries);
        if !self.ships_baselined {
            self.ships_baselined = true;
            self.ships_counted_from = Some(self.tracker.run_counted_from(SHIPS).unwrap_or(hour));
            adopt(&mut self.seen_ships, now);
            self.sunk_unread = false;
            return true;
        }
        let from = self.tracker.run_counted_from(SHIPS).or(self.ships_counted_from).unwrap_or(hour);
        let mut added = false;
        for (&hash, bucket) in &now {
            for (entry, count) in bucket {
                let before = count_in(&self.seen_ships, hash, entry);
                if *count <= before || entry.sink_hour < from || sinking_refused(entry, hour) {
                    continue;
                }
                let rise = i64::from(*count - before);
                let raw = if self.attribution == LOST {
                    Some(entry.victim_country)
                } else if entry.cause_record == 0 && entry.assisted_kill == 0 {
                    Some(entry.attacker_country)
                } else {
                    None
                };
                let Some(raw) = raw else { continue };
                if !links.complete() {
                    continue;
                }
                let Some(link_row) = links.find(u128::from(raw)) else { continue };
                let Some(slot) = links.number(self.col_link_slot, link_row).and_then(|v| u32::try_from(v).ok()) else { continue };
                let ids: Vec<u32> = holders.holding().ids_of_slot(slot).collect();
                if ids.is_empty() {
                    let count = self.class_counts.get_or_insert_with((slot, NavalLossTotalRow::NONE), BTreeMap::new).entry(entry.class_token).or_insert(0);
                    *count = count.saturating_add(rise);
                } else {
                    for id in ids {
                        let count = self.class_counts.get_or_insert_with((slot, id), BTreeMap::new).entry(entry.class_token).or_insert(0);
                        *count = count.saturating_add(rise);
                    }
                }
                added = true;
            }
        }
        adopt(&mut self.seen_ships, now);
        self.sunk_unread = false;
        added
    }

    fn period_tokens(&self, holder: Holder, hour: i32) -> Result<Vec<(u32, i64)>, &'static str> {
        match self.tracker.period() {
            Period::Running => {
                let mut tokens: BTreeMap<u32, i64> = self.class_counts.get(&holder).cloned().unwrap_or_default();
                for &(slot, id, token) in self.class_bank.banked_keys().filter(|&&(slot, id, _)| (slot, id) == holder) {
                    let [before] = self.class_bank.banked(&(slot, id, token)).copied().unwrap_or([0]);
                    let count = tokens.entry(token).or_insert(0);
                    *count = count.saturating_add(before);
                }
                Ok(tokens.into_iter().filter(|&(_, n)| n != 0).collect())
            }
            Period::Month => {
                let Some(base) = self.tracker.month_base_for(SHIPS, hour) else {
                    return Ok(Vec::new());
                };
                if base >= hour {
                    return Ok(Vec::new());
                }
                if !self.opening_classes_ok {
                    return Err(MONTH_CLASSES_MISSING);
                }
                let current = self.class_counts.get(&holder);
                let opening = self.opening_classes.get(&holder);
                let mut tokens: BTreeSet<u32> = BTreeSet::new();
                if let Some(map) = current {
                    tokens.extend(map.keys().copied());
                }
                if let Some(map) = opening {
                    tokens.extend(map.keys().copied());
                }
                let mut out = Vec::new();
                for token in tokens {
                    let now_val = current.and_then(|m| m.get(&token)).copied().unwrap_or(0);
                    let open_val = opening.and_then(|m| m.get(&token)).copied().unwrap_or(0);
                    let delta = now_val.checked_sub(open_val).ok_or(NOT_RECONCILED)?;
                    if delta < 0 {
                        return Err(NOT_RECONCILED);
                    }
                    if delta > 0 {
                        out.push((token, delta));
                    }
                }
                Ok(out)
            }
        }
    }

    fn part_set(&mut self, holders: &Holders, tokens: &In<'_>, hour: i32) -> Vec<Arc<ClassPart>> {
        if self.mix_refused.is_some() || self.tracker.counting(SHIPS, hour).is_err() {
            return Vec::new();
        }
        let slots: BTreeSet<u32> = self.tracker.slots();
        let mut active_tokens: BTreeSet<u32> = BTreeSet::new();
        for slot in slots {
            let Some((id, _)) = self.tracker.recorded(holders, slot) else { continue };
            if holders.country(slot).is_none() {
                continue;
            }
            if let Ok(list) = self.period_tokens((slot, id), hour) {
                for (token, n) in list {
                    if n > 0 {
                        active_tokens.insert(token);
                    }
                }
            }
        }
        let mut keys: BTreeMap<String, Arc<ClassPart>> = BTreeMap::new();
        for token in active_tokens {
            let part = self.resolve_class(token, tokens);
            keys.entry(part.key.clone()).or_insert(part);
        }
        let mut out: Vec<Arc<ClassPart>> = keys.into_values().collect();
        sort_parts(&mut out);
        out
    }

    fn population(&self, holders: &Holders) -> Population {
        let mut pop = self.tracker.unplaced(holders);
        pop.breakdown = match (&self.mix_refused, self.parts.is_empty()) {
            (Some(why), _) => Some(reason(why)),
            (None, true) => self.incomplete.iter().next().map(|(_, why)| reason(why)),
            (None, false) => None,
        };
        pop
    }

    fn emit(&mut self, holders: &Holders, tokens: &In<'_>, hour: i32) {
        let slots: BTreeSet<u32> = self.tracker.slots().into_iter().chain(self.shown.ids()).chain(holders.slots()).collect();
        let groups = self.parts.len();
        for slot in slots {
            let row = self.tracker.held(holders, slot).zip(holders.country(slot).cloned());
            let Some(((id, entries), country)) = row else {
                self.shown.remove(slot);
                self.incomplete.remove(&slot);
                continue;
            };
            let holder = (slot, id);
            let ships = self.tracker.count(holder, &entries, self.attribution, SHIPS, hour);
            let convoys = self.tracker.count(holder, &entries, self.attribution, CONVOYS, hour);
            let both = ships.clone().add(convoys.clone());

            let (composition, part_cells): (Cell, Vec<Cell>) = match &ships {
                Count::Missing(why) => {
                    self.incomplete.remove(&slot);
                    (Cell::Empty, vec![Cell::Value(Value::NotRecorded(reason(why))); groups])
                }
                Count::Known(ship_total, ship_partial) => {
                    if let Some(why) = &self.mix_refused {
                        note_incomplete(&mut self.incomplete, slot, why);
                        (Cell::Text(TextValue::NotRecorded(reason(why))), vec![Cell::Value(Value::NotRecorded(reason(why))); groups])
                    } else {
                        match self.period_tokens(holder, hour) {
                            Err(why) => {
                                note_incomplete(&mut self.incomplete, slot, why);
                                (Cell::Text(TextValue::NotRecorded(reason(why))), vec![Cell::Value(Value::NotRecorded(reason(why))); groups])
                            }
                            Ok(token_counts) => {
                                let mut by_part = vec![0i64; groups];
                                let mut sum: i128 = 0;
                                let mut unmapped = false;
                                for (token, n) in token_counts {
                                    let part = self.resolve_class(token, tokens);
                                    match self.index.get(&part.key) {
                                        Some(&at) => {
                                            by_part[at] = by_part[at].saturating_add(n);
                                            sum += i128::from(n);
                                        }
                                        None if n == 0 => {}
                                        None => unmapped = true,
                                    }
                                }
                                if unmapped || sum != i128::from(*ship_total) {
                                    note_incomplete(&mut self.incomplete, slot, NOT_RECONCILED);
                                    (
                                        Cell::Text(TextValue::NotRecorded(reason(NOT_RECONCILED))),
                                        vec![Cell::Value(Value::NotRecorded(reason(NOT_RECONCILED))); groups],
                                    )
                                } else {
                                    self.incomplete.remove(&slot);
                                    let cells = by_part
                                        .into_iter()
                                        .map(|n| match ship_partial {
                                            None => Cell::Value(Value::known(Fixed::integer(i128::from(n)))),
                                            Some(why) => Cell::Value(Value::partial(Fixed::integer(i128::from(n)), reason(why), Bound::AtLeast)),
                                        })
                                        .collect();
                                    (Cell::Empty, cells)
                                }
                            }
                        }
                    }
                }
            };

            let mut cells: Vec<Cell> = Vec::with_capacity(8 + groups + 1);
            cells.extend(country.cells.iter().cloned());
            cells.push(Cell::Value(both.value()));
            cells.push(Cell::Value(ships.value()));
            cells.push(Cell::Value(convoys.value()));
            cells.push(composition);
            cells.extend(part_cells);
            cells.push(Cell::Value(convoys.value()));
            self.shown.set(slot, country.key.clone(), cells);
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.parts.clear();
        self.mirror_parts();
        self.index.clear();
        self.incomplete.clear();
        self.shown.reset(self.columns());
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for SunkClasses {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let totals_in = at.input(TOTALS_AT);
        let sunk_in = at.input(SUNK_AT);
        let links_in = at.input(LINKS_AT);
        let tokens_in = at.input(TOKENS_AT);

        let mut changed = held.renamed() || held.whole() || !held.changed().is_empty() || holding.version() != self.seen_holders;
        self.seen_holders = holding.version();

        if at.fresh {
            self.reset_ships();
        }
        let roll = self.tracker.advance_month_before(at.hour, at.fresh);
        if roll.rolled {
            if roll.snapshotted_ships_from_prev {
                copy_counts(&self.class_counts, &mut self.opening_classes);
                self.opening_classes_ok = self.last_sunk_ok;
            } else {
                self.opening_classes.clear();
                self.opening_classes_ok = false;
            }
            changed = true;
        }
        if self.tracker.ingest(&totals_in) {
            changed = true;
        }
        if self.ingest_sunk(&sunk_in, &links_in, held, at.hour) {
            self.class_bank.hold_all(self.class_counts.iter().flat_map(|(&(slot, id), counts)| counts.iter().map(move |(&token, &n)| ((slot, id, token), [n]))));
            changed = true;
        }
        let sunk_ok = self.ships_baselined && sunk_in.complete() && self.sunk_decode_err.is_none();
        let after = self.tracker.update_after(at.hour, totals_in.complete());
        if after.snapshotted_ships_now {
            copy_counts(&self.class_counts, &mut self.opening_classes);
            self.opening_classes_ok = sunk_ok;
            changed = true;
        }
        if after.changed {
            changed = true;
        }
        self.last_sunk_ok = sunk_ok;

        if tokens_in.whole || tokens_in.moved || !tokens_in.quiet() {
            self.resolved.clear();
            changed = true;
        }

        let counting = self.tracker.any_counting();
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!totals_in.complete()).then(|| totals_in.refused("Naval losses are")))
            .or_else(|| ((!counting).then(|| NOT_COUNTING.to_owned())).map(widget_data::missing::Missing::from));
        if let Some(why) = why {
            if !self.refused || totals_in.moved || holders_in.moved || changed || self.shown.missing() != Some(why.as_str()) {
                self.refuse(&why);
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            changed = true;
        }

        let mix_refused = self
            .sunk_decode_err
            .clone()
            .or_else(|| ((!sunk_in.complete()).then(|| sunk_in.refused("Ship class breakdown is"))).map(String::from))
            .or_else(|| ((!tokens_in.complete()).then(|| tokens_in.refused("Ship class names are"))).map(String::from));
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            changed = true;
        }

        if changed {
            let parts = self.part_set(held, &tokens_in, at.hour);
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.parts = parts;
                self.mirror_parts();
                self.shown.clear();
                self.shown.reset(self.columns());
            }
            self.emit(held, &tokens_in, at.hour);
            let population = self.population(held);
            self.shown.populate(population);
        }
    }

    fn gap(&mut self, why: &str) {
        self.tracker.reset();
        self.reset_ships();
        self.seen_holders = u64::MAX;
        self.mix_refused = None;
        self.resolved.clear();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.settle_kept();
        self.shown.settle()

    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        let lost = self.tracker.joined(seam);
        self.class_bank.joined(lost);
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

    fn labels(&self) -> Vec<(Arc<str>, NameKey)> {
        self.parts.iter().filter_map(|part| Some((Arc::from(format!("{PART}{}", part.key)), part.named.clone()?))).collect()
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.tracker.export(TRACKER, out)
            && self.seen_ships.export(SEEN_SHIPS, out, put_bucket)
            && self.class_counts.export(CLASS_COUNTS, out, put_counts)
            && self.opening_classes.export(OPENING_CLASSES, out, put_counts)
            && self.incomplete.export(INCOMPLETE, out, put_why)
            && self.kept_parts.export(PARTS, out, put_part)
            && self.class_bank.export(CLASS_BANK, out)
            && self.tracker.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let tracker = LossTracker::parts(TRACKER);
        let own = [SCALARS, handover::SHOWN, SEEN_SHIPS, CLASS_COUNTS, OPENING_CLASSES, INCOMPLETE, PARTS, CLASS_BANK, CLASS_BANK + 1, CLASS_BANK + 2, UNCOUNTED, UNCOUNTED + 1];
        handover::claimed(records, &[&own[..], &tracker[..]].concat())?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the sunk ship classes' loose fields are not one record".to_owned());
        };
        handover::read("sunk ship classes' fields", bytes, |r| self.take_scalars(r))?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.tracker.import(TRACKER, records)?;
        self.seen_ships.import(SEEN_SHIPS, records, bucket_of)?;
        self.class_counts.import(CLASS_COUNTS, records, counts_of)?;
        self.opening_classes.import(OPENING_CLASSES, records, counts_of)?;
        self.incomplete.import(INCOMPLETE, records, why_of)?;
        self.kept_parts.import(PARTS, records, part_of)?;
        self.class_bank.import(CLASS_BANK, records)?;
        self.tracker.uncounted.import(UNCOUNTED, records)?;
        if self.kept_parts.keys().enumerate().any(|(at, &held)| usize::try_from(held).ok() != Some(at)) {
            return Err("the handed-over ship class columns are not numbered from 0 without a gap".to_owned());
        }
        self.parts = self.kept_parts.iter().map(|(_, part)| Arc::new(part.clone())).collect();
        self.index = self.parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let tracker = self.tracker.changed(TRACKER, out);
        let seen_ships = self.seen_ships.changed(SEEN_SHIPS, out, put_bucket);
        let class_counts = self.class_counts.changed(CLASS_COUNTS, out, put_counts);
        let opening_classes = self.opening_classes.changed(OPENING_CLASSES, out, put_counts);
        let incomplete = self.incomplete.changed(INCOMPLETE, out, put_why);
        let parts = self.kept_parts.changed(PARTS, out, put_part);
        let class_bank = self.class_bank.changed(CLASS_BANK, out);
        let uncounted = self.tracker.uncounted.changed(UNCOUNTED, out);
        scalars && shown && tracker && seen_ships && class_counts && opening_classes && incomplete && parts && class_bank && uncounted
    }
}
