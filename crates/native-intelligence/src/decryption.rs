use std::collections::{BTreeMap, BTreeSet, HashMap};

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover;
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_FROM: &str = "from";
pub const COL_TO: &str = "to";
pub const COL_PROGRESS: &str = "progress";
pub const COL_STATUS: &str = "status";
pub const COL_AMOUNT: &str = "amount";
pub const COL_THRESHOLD: &str = "threshold";
pub const COL_BONUS_DAYS: &str = "bonus-days";
pub const COL_STARTED: &str = "started";
pub const COL_BROKEN_AT: &str = "broken-at";

pub const STATUS_BROKEN: &str = "Broken";
pub const STATUS_DECRYPTING: &str = "Decrypting";
pub const STATUS_PAUSED: &str = "Paused";

pub const NO_ATTEMPT: &str = "No decryption attempt at this hour";
pub const NO_BONUS: &str = "No decryption bonus active";
pub const NO_CURRENT_ATTEMPT: &str = "No attempt on this cipher is under way";
pub const NOT_BROKEN: &str = "The current attempt has not broken this cipher";
pub const SEEN_LATE: &str = "The recording first saw this at this hour, after an hour it did not read or an attempt it did not see begin, so it happened no later than this";
const UNPLACED_WHY: &str = "Some ciphers could not be placed on a country at this hour";
const NO_STRENGTH: &str = "The target's cryptology strength was not recorded";
const NO_TARGET_ROW: &str = "The target's intelligence was not recorded at this hour";
const PROGRESS_OVERFLOW: &str = "Decryption progress could not be computed from this threshold";

const ATTEMPTS: u8 = handover::OWN;
const READ_BEFORE: u8 = handover::OWN + 1;

fn put_seen(seen: &Option<Seen>, w: &mut Writer) {
    w.opt(seen, |w, seen| {
        w.i64(i64::from(seen.hour));
        w.bool(seen.upper_bound);
    });
}

fn seen_of(r: &mut Reader<'_>) -> Result<Option<Seen>, CodecError> {
    r.opt(|r| Ok(Seen { hour: i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?, upper_bound: r.bool()? }))
}

fn put_attempt(attempt: &Attempt, w: &mut Writer) {
    put_seen(&attempt.started, w);
    put_seen(&attempt.broke, w);
    w.opt(&attempt.previous, |w, state| {
        w.i64(state.amount);
        w.bool(state.decrypting);
        w.bool(state.bonus_active);
        w.opt(&state.broken, |w, broken| w.bool(*broken));
    });
    w.bool(attempt.idle_known);
}

fn attempt_of(r: &mut Reader<'_>) -> Result<Attempt, CodecError> {
    let started = seen_of(r)?;
    let broke = seen_of(r)?;
    let previous = r.opt(|r| Ok(CipherState { amount: r.i64()?, decrypting: r.bool()?, bonus_active: r.bool()?, broken: r.opt(|r| r.bool())? }))?;
    Ok(Attempt { started, broke, previous, idle_known: r.bool()? })
}

const FIXED5_ONE: i64 = 100_000;
const FIXED5_HALF: i64 = 50_000;
const FIXED5_SCALE: u8 = 5;

pub static DECRYPTION: Descriptor = Descriptor {
    name: "intelligence.decryption",
    version: 3,
    title: "Decryption ciphers",
    shape: Shape::Table,
    key: "A participating country's canonical slot (from) for its coverage row, or from>to for a directed cipher with active decryption, progress, or an active decryption bonus between distinct held slots",
    columns: &[
        ColumnSpec::new(COL_FROM, CellKind::Value, "The decrypting country's canonical holder slot, matching the #slot suffix in world.countries").label("Decryptor"),
        ColumnSpec::new(COL_TO, CellKind::Value, "The target country's canonical holder slot on a cipher pair row; empty on an owner coverage row").label("Target"),
        ColumnSpec::new(COL_PROGRESS, CellKind::Value, "Decryption progress in whole percent (0 to 100): 100 times the amount over the threshold, rounded half away from zero as the game rounds it for its cipher meter, whose first frame also stands for 0; partial at 100% when broken by bonus without a known threshold; not recorded naming why when neither threshold nor bonus is known; not applicable on an owner coverage row").label("Progress").unit("%"),
        ColumnSpec::new(COL_STATUS, CellKind::Text, "Broken, Decrypting, Paused, or not recorded naming why when neither threshold nor bonus settles whether the cipher is broken; empty on an owner coverage row").label("Status"),
        ColumnSpec::new(COL_AMOUNT, CellKind::Value, "Recorded raw decryption amount in fixed5 points; empty on an owner coverage row").label("Amount").decimals(FIXED5_SCALE),
        ColumnSpec::new(COL_THRESHOLD, CellKind::Value, "Cipher strength threshold computed from CRYPTO_BASE_CRYPTO_LEVEL, CRYPTO_CRYPTO_LEVEL_PER_CRYPTO_UPGRADE and the target's recorded cryptology strength; not recorded naming why when defines or raid intel inputs are absent").label("Threshold").decimals(FIXED5_SCALE),
        ColumnSpec::new(COL_BONUS_DAYS, CellKind::Value, "Remaining decryption bonus days when the bonus is active; not applicable otherwise").label("Bonus Days"),
        ColumnSpec::new(COL_STARTED, CellKind::Value, "The hour the attempt current at this hour began: the first hour the pair was seen working (decrypting, a growing amount, or an active bonus) after it was idle; partial, an upper bound, when the attempt was already under way at the first hour of the branch or after an hour the recording did not read, as across a load that missed hours; carried across a load that missed none, or no earlier attempt was seen ending; not applicable when no attempt is under way; empty on an owner coverage row").label("Started"),
        ColumnSpec::new(COL_BROKEN_AT, CellKind::Value, "The hour the current attempt broke the cipher: the first hour it was seen broken; partial, an upper bound, when whether it was broken the hour before was not known; not applicable while it is not broken; empty on an owner coverage row").label("Broken"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or Cryptology is not complete; missing cipher defines or incomplete RaidIntelInputs keep the hour shown with thresholds and non-bonus progress marked not recorded naming why; ciphers whose decryptor or target no slot holds are counted as not placed",
};

const CRYPTO_FIELDS: [&str; 4] = ["amount_raw", "bonus_days", "bonus_active", "decrypting"];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::Cryptology, columns: &CRYPTO_FIELDS, keyed: false },
    Input { table: TableId::RaidIntelInputs, columns: &["crypto_strength"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &DECRYPTION,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(DecryptionFold::new(facts), facts, DATASET.inputs),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CipherDefines {
    pub base: i64,
    pub upgrade: i64,
}

impl CipherDefines {
    pub fn read(definitions: &Definitions) -> Result<Self, String> {
        let base = definitions.define_fixed5("NOperatives", "CRYPTO_BASE_CRYPTO_LEVEL")?;
        let upgrade = definitions.define_fixed5("NOperatives", "CRYPTO_CRYPTO_LEVEL_PER_CRYPTO_UPGRADE")?;
        Ok(Self { base, upgrade })
    }
}

pub fn fixed_round(value: i64) -> i64 {
    if value < 0 {
        value.wrapping_sub(FIXED5_HALF) / FIXED5_ONE
    } else {
        value.wrapping_add(FIXED5_HALF) / FIXED5_ONE
    }
}

pub fn threshold(strength: i64, defines: CipherDefines) -> i64 {
    (i64::from(fixed_round(strength) as i32).wrapping_mul(FIXED5_ONE).wrapping_mul(defines.upgrade) / FIXED5_ONE).wrapping_add(defines.base)
}

pub fn fully_decrypted(amount: i64, bonus_active: u8, required: Option<i64>) -> Option<bool> {
    if bonus_active != 0 {
        Some(true)
    } else {
        required.map(|threshold| amount >= threshold)
    }
}

pub fn progress_percent(amount: i64, bonus_active: u8, required: i64) -> Option<u8> {
    let ratio = if required == 0 || (amount as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc {
        0xffff_ffff
    } else {
        amount.wrapping_mul(FIXED5_ONE).checked_div(required)?
    };
    let ratio = if bonus_active != 0 { FIXED5_ONE } else { ratio };
    Some((fixed_round(ratio.wrapping_mul(100)) as i32).clamp(0, 100) as u8)
}

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(COL_FROM, "Decryptor").format(Format::Integer),
        Column::new(COL_TO, "Target").format(Format::Integer),
        Column::new(COL_PROGRESS, "Progress").format(Format::WholePercent),
        Column::new(COL_STATUS, "Status"),
        Column::new(COL_AMOUNT, "Amount").format(Format::Number(NumberFormat::new(FIXED5_SCALE))),
        Column::new(COL_THRESHOLD, "Threshold").format(Format::Number(NumberFormat::new(FIXED5_SCALE))),
        Column::new(COL_BONUS_DAYS, "Bonus Days").format(Format::Integer),
        Column::new(COL_STARTED, "Started").format(Format::Integer),
        Column::new(COL_BROKEN_AT, "Broken").format(Format::Integer),
    ]
}

fn owner_key(slot: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(u32::MAX)
}

fn pair_key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

fn fixed5(raw: i64) -> Value {
    match Fixed::from_i64(raw, FIXED5_SCALE) {
        Ok(v) => Value::known(v),
        Err(_) => Value::NotRecorded(reason("Fixed5 value is out of range")),
    }
}

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("fixed status word"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawCipher {
    amount_raw: i64,
    bonus_days: i32,
    bonus_active: u8,
    decrypting: u8,
}

impl RawCipher {
    fn shown(self) -> bool {
        self.decrypting != 0 || self.bonus_active != 0 || self.amount_raw > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    hour: i32,
    upper_bound: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CipherState {
    amount: i64,
    decrypting: bool,
    bonus_active: bool,
    broken: Option<bool>,
}

impl CipherState {
    const IDLE: CipherState = CipherState { amount: 0, decrypting: false, bonus_active: false, broken: None };

    fn works(&self) -> bool {
        self.decrypting || self.amount > 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Attempt {
    started: Option<Seen>,
    broke: Option<Seen>,
    previous: Option<CipherState>,
    idle_known: bool,
}

impl Attempt {
    fn unread(&mut self) {
        self.previous = None;
        self.idle_known = false;
    }

    fn step(&mut self, hour: i32, now: CipherState, opening: bool) {
        match self.previous {
            None => {
                self.idle_known = false;
                self.started = (now.works() || now.bonus_active).then_some(Seen { hour, upper_bound: !opening });
                self.broke = (now.broken == Some(true) && self.started.is_some()).then_some(Seen { hour, upper_bound: !opening });
            }
            Some(before) => {
                let ended = (before.bonus_active && !now.bonus_active) || (before.amount > 0 && now.amount <= 0 && !now.decrypting && !now.bonus_active);
                if ended {
                    self.idle_known = true;
                    self.started = None;
                    self.broke = None;
                }
                if self.started.is_none() && (now.decrypting || now.bonus_active || (now.amount > 0 && now.amount > before.amount)) {
                    self.started = Some(Seen { hour, upper_bound: !self.idle_known });
                }
                if self.started.is_some() && self.broke.is_none() && now.broken == Some(true) {
                    self.broke = Some(Seen { hour, upper_bound: before.broken.is_none() });
                }
            }
        }
        self.previous = Some(now);
    }

    fn forgettable(&self) -> bool {
        self.started.is_none() && self.broke.is_none() && !self.idle_known
    }
}

fn seen_cell(seen: Option<Seen>, none: &str) -> Cell {
    Cell::Value(match seen {
        Some(Seen { hour, upper_bound: false }) => Value::known(Fixed::integer(i128::from(hour))),
        Some(Seen { hour, upper_bound: true }) => Value::partial(Fixed::integer(i128::from(hour)), reason(SEEN_LATE), Bound::Partial),
        None => Value::NotApplicable(reason(none)),
    })
}

pub struct DecryptionFold {
    shown: Shown<u64>,
    defines: Result<CipherDefines, String>,
    link_col: usize,
    crypto_cols: [usize; 4],
    strength_col: usize,
    links: HashMap<u32, u32>,
    links_complete: bool,
    ciphers: BTreeMap<(u32, u32), RawCipher>,
    ciphers_complete: bool,
    strengths: HashMap<u32, Option<i64>>,
    strengths_complete: bool,
    strengths_refusal: Option<String>,
    keys: BTreeSet<u64>,
    refused: Option<String>,
    seen_holding: u64,
    attempts: BTreeMap<(u32, u32), Attempt>,
    read_before: bool,
    opening: bool,
    told: Option<BTreeMap<(u32, u32), Vec<u8>>>,
    told_read: handover::Scalars,
}

impl DecryptionFold {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            defines: CipherDefines::read(&facts.definitions).map_err(|_| "The game's cipher rules could not be read from the recording".to_owned()),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            crypto_cols: CRYPTO_FIELDS.map(|name| fold::column(TableId::Cryptology, name)),
            strength_col: fold::column(TableId::RaidIntelInputs, "crypto_strength"),
            links: HashMap::new(),
            links_complete: false,
            ciphers: BTreeMap::new(),
            ciphers_complete: false,
            strengths: HashMap::new(),
            strengths_complete: false,
            strengths_refusal: None,
            keys: BTreeSet::new(),
            refused: None,
            seen_holding: u64::MAX,
            attempts: BTreeMap::new(),
            read_before: false,
            opening: true,
            told: None,
            told_read: handover::Scalars::default(),
        }
    }

    fn resolve(&self, holding: &Holding, raw: u32) -> Option<u32> {
        let linked = self.links_complete.then(|| self.links.get(&raw).copied().filter(|&s| holding.held(s))).flatten();
        linked.or_else(|| holding.slots_of_id(raw).find(|&s| holding.held(s)))
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn update_links(&mut self, links_in: &In<'_>) -> bool {
        if !links_in.complete() {
            let changed = self.links_complete;
            self.links.clear();
            self.links_complete = false;
            return changed;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return true;
        }
        let mut changed = false;
        for &(_, key) in links_in.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in links_in.touched() {
            let next = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok());
            let id = key as u32;
            if self.links.get(&id).copied() != next {
                match next {
                    Some(v) => {
                        self.links.insert(id, v);
                    }
                    None => {
                        self.links.remove(&id);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    fn read_cipher(&self, crypto: &In<'_>, slot: u32) -> Option<RawCipher> {
        let [amount, bonus_days, bonus_active, decrypting] = self.crypto_cols;
        let amount_raw = crypto.number(amount, slot)?;
        let bonus_days = crypto.number(bonus_days, slot)? as i32;
        let bonus_active = crypto.number(bonus_active, slot)? as u8;
        let decrypting = crypto.number(decrypting, slot)? as u8;
        let raw = RawCipher { amount_raw, bonus_days, bonus_active, decrypting };
        raw.shown().then_some(raw)
    }

    fn update_ciphers(&mut self, crypto: &In<'_>) -> bool {
        if !crypto.complete() {
            let changed = self.ciphers_complete;
            self.ciphers.clear();
            self.ciphers_complete = false;
            return changed;
        }
        if crypto.whole || crypto.moved || !self.ciphers_complete {
            self.ciphers.clear();
            for (slot, key) in crypto.rows() {
                if let Some(raw) = self.read_cipher(crypto, slot) {
                    self.ciphers.insert(((key >> 32) as u32, key as u32), raw);
                }
            }
            self.ciphers_complete = true;
            return true;
        }
        let mut changed = false;
        for &(_, key) in crypto.deleted() {
            changed |= self.ciphers.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in crypto.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            let next = self.read_cipher(crypto, slot);
            if self.ciphers.get(&pair).copied() != next {
                match next {
                    Some(raw) => {
                        self.ciphers.insert(pair, raw);
                    }
                    None => {
                        self.ciphers.remove(&pair);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    fn update_strengths(&mut self, inputs: &In<'_>) -> bool {
        if !inputs.complete() {
            let why = inputs.refusal();
            let changed = self.strengths_complete || self.strengths_refusal.as_deref() != Some(why.as_str());
            self.strengths.clear();
            self.strengths_complete = false;
            self.strengths_refusal = Some(why.to_string());
            return changed;
        }
        if inputs.whole || inputs.moved || !self.strengths_complete {
            self.strengths.clear();
            for (slot, key) in inputs.rows() {
                self.strengths.insert(key as u32, inputs.number(self.strength_col, slot));
            }
            self.strengths_complete = true;
            self.strengths_refusal = None;
            return true;
        }
        let mut changed = false;
        for &(_, key) in inputs.deleted() {
            changed |= self.strengths.remove(&(key as u32)).is_some();
        }
        for (slot, key) in inputs.touched() {
            let next = inputs.number(self.strength_col, slot);
            let id = key as u32;
            if self.strengths.get(&id).copied() != Some(next) {
                self.strengths.insert(id, next);
                changed = true;
            }
        }
        changed
    }

    fn target_threshold(&self, target_raw: u32) -> Result<i64, String> {
        if !self.strengths_complete {
            return Err(self.strengths_refusal.clone().unwrap_or_else(|| "Raid intel inputs is not recorded at this hour".to_owned()));
        }
        let defines = self.defines.as_ref().map_err(Clone::clone)?;
        match self.strengths.get(&target_raw) {
            Some(Some(strength)) => Ok(threshold(*strength, *defines)),
            Some(None) => Err(NO_STRENGTH.to_owned()),
            None => Err(NO_TARGET_ROW.to_owned()),
        }
    }

    fn step_attempts(&mut self, hour: i32) -> bool {
        if !self.ciphers_complete {
            for attempt in self.attempts.values_mut() {
                attempt.unread();
            }
            self.read_before = false;
            self.opening = false;
            return false;
        }
        let pairs: BTreeSet<(u32, u32)> = self.ciphers.keys().chain(self.attempts.keys()).copied().collect();
        let mut changed = false;
        for pair in pairs {
            let raw = self.ciphers.get(&pair).copied();
            let required = self.target_threshold(pair.1).ok();
            let now = raw.map_or(CipherState { broken: fully_decrypted(0, 0, required), ..CipherState::IDLE }, |raw| CipherState {
                amount: raw.amount_raw,
                decrypting: raw.decrypting != 0,
                bonus_active: raw.bonus_active != 0,
                broken: fully_decrypted(raw.amount_raw, raw.bonus_active, required),
            });
            let read_before = self.read_before;
            let attempt = self.attempts.entry(pair).or_insert_with(|| Attempt { previous: read_before.then_some(CipherState { broken: fully_decrypted(0, 0, required), ..CipherState::IDLE }), ..Attempt::default() });
            let before = (attempt.started, attempt.broke);
            attempt.step(hour, now, self.opening);
            changed |= before != (attempt.started, attempt.broke);
            if raw.is_none() && attempt.forgettable() {
                self.attempts.remove(&pair);
            }
        }
        self.read_before = true;
        self.opening = false;
        changed
    }

    fn rebuild(&mut self, holding: &Holding) {
        let mut resolved: BTreeMap<(u32, u32), ((u32, u32), RawCipher)> = BTreeMap::new();
        let mut participants: BTreeSet<u32> = BTreeSet::new();
        let mut unplaced = 0u32;

        for (&(owner_raw, target_raw), &raw) in &self.ciphers {
            let (Some(from), Some(to)) = (self.resolve(holding, owner_raw), self.resolve(holding, target_raw)) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            if from == to {
                continue;
            }
            resolved.insert((from, to), ((owner_raw, target_raw), raw));
            participants.insert(from);
            participants.insert(to);
        }

        let mut kept: BTreeSet<u64> = BTreeSet::new();
        let no_attempt = Cell::Value(Value::NotApplicable(reason(NO_ATTEMPT)));
        for slot in participants {
            let id = owner_key(slot);
            self.shown.set(
                id,
                RowKey::new(slot.to_string()),
                vec![count(Some(i64::from(slot)), None, None), Cell::Empty, no_attempt.clone(), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty],
            );
            kept.insert(id);
        }

        for ((from, to), ((owner_raw, target_raw), raw)) in resolved {
            let id = pair_key(from, to);
            let attempt = self.attempts.get(&(owner_raw, target_raw)).copied().unwrap_or_default();
            let req = self.target_threshold(target_raw);
            let broken = fully_decrypted(raw.amount_raw, raw.bonus_active, req.as_ref().ok().copied());
            let (progress, status, threshold_cell) = match req {
                Ok(required) => {
                    let progress = match progress_percent(raw.amount_raw, raw.bonus_active, required) {
                        Some(pct) => Value::known(Fixed::integer(i128::from(pct))),
                        None => Value::NotRecorded(reason(PROGRESS_OVERFLOW)),
                    };
                    let status = if broken == Some(true) {
                        known_text(STATUS_BROKEN)
                    } else if raw.decrypting != 0 {
                        known_text(STATUS_DECRYPTING)
                    } else {
                        known_text(STATUS_PAUSED)
                    };
                    (progress, status, Cell::Value(fixed5(required)))
                }
                Err(why) => {
                    let progress = if raw.bonus_active != 0 {
                        Value::partial(Fixed::integer(100), reason(&why), Bound::Partial)
                    } else {
                        Value::NotRecorded(reason(&why))
                    };
                    let status = if broken == Some(true) {
                        known_text(STATUS_BROKEN)
                    } else {
                        TextValue::NotRecorded(reason(&why))
                    };
                    (progress, status, Cell::Value(Value::NotRecorded(reason(&why))))
                }
            };
            let bonus_days = if raw.bonus_active != 0 {
                Cell::Value(Value::known(Fixed::integer(i128::from(raw.bonus_days))))
            } else {
                Cell::Value(Value::NotApplicable(reason(NO_BONUS)))
            };
            let cells = vec![
                count(Some(i64::from(from)), None, None),
                count(Some(i64::from(to)), None, None),
                Cell::Value(progress),
                Cell::Text(status),
                Cell::Value(fixed5(raw.amount_raw)),
                threshold_cell,
                bonus_days,
                seen_cell(attempt.started, NO_CURRENT_ATTEMPT),
                seen_cell(attempt.broke, NOT_BROKEN),
            ];
            self.shown.set(id, RowKey::new(format!("{from}>{to}")), cells);
            kept.insert(id);
        }

        for old in self.keys.difference(&kept) {
            self.shown.remove(*old);
        }
        self.keys = kept;
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }
}

impl Fold for DecryptionFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let holding = at.holders().holding();
        let links_in = at.input(2);
        let crypto = at.input(3);
        let strengths = at.input(4);

        let mut changed = holding.version() != self.seen_holding;
        self.seen_holding = holding.version();
        changed |= self.update_links(&links_in);
        changed |= self.update_ciphers(&crypto);
        changed |= self.update_strengths(&strengths);
        changed |= self.step_attempts(at.hour);

        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        if !self.ciphers_complete {
            self.refuse(crypto.refused("Ciphers are"));
            return;
        }
        if self.refused.is_some() {
            self.shown.refuse(None);
            self.refused = None;
            changed = true;
        }
        if changed {
            self.rebuild(holding);
        }
    }

    fn gap(&mut self, why: &str) {
        self.links.clear();
        self.links_complete = false;
        self.ciphers.clear();
        self.ciphers_complete = false;
        self.strengths.clear();
        self.strengths_complete = false;
        self.strengths_refusal = None;
        self.attempts.clear();
        self.read_before = false;
        self.opening = false;
        self.keys.clear();
        self.seen_holding = u64::MAX;
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_owned());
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        for (&(from, to), attempt) in &self.attempts {
            out(handover::key(ATTEMPTS, (u128::from(from) << 32) | u128::from(to)), &handover::bytes(|w| put_attempt(attempt, w)));
        }
        out(handover::key(READ_BEFORE, 0), &handover::bytes(|w| w.bool(self.read_before)));
        true
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, ATTEMPTS, READ_BEFORE])?;
        self.shown.import(handover::SHOWN, records)?;
        for (low, bytes) in handover::of(records, ATTEMPTS) {
            let pair = (u32::try_from(low >> 32).map_err(|_| format!("a handed-over cipher pair {low:#x} is out of range"))?, low as u32);
            self.attempts.insert(pair, handover::read("decryption attempt", bytes, attempt_of)?);
        }
        let mut read = handover::of(records, READ_BEFORE);
        self.read_before = match (read.next(), read.next()) {
            (Some((0, bytes)), None) => handover::read("read-before flag", bytes, |r| r.bool())?,
            _ => return Err("the handed-over read-before flag is not one record".to_owned()),
        };
        self.keys = self.shown.ids().collect();
        self.refused = self.shown.missing().map(str::to_owned);
        self.opening = false;
        self.told = None;
        self.told_read.import();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = self.shown.changed(handover::SHOWN, out);
        let now: BTreeMap<(u32, u32), Vec<u8>> = self.attempts.iter().map(|(&pair, attempt)| (pair, handover::bytes(|w| put_attempt(attempt, w)))).collect();
        let key = |(from, to): (u32, u32)| handover::key(ATTEMPTS, (u128::from(from) << 32) | u128::from(to));
        let attempts = match self.told.replace(now) {
            None => false,
            Some(before) => {
                let now = self.told.as_ref().expect("just told");
                for (&pair, bytes) in now {
                    if before.get(&pair) != Some(bytes) {
                        out(key(pair), Some(bytes));
                    }
                }
                for &pair in before.keys().filter(|pair| !now.contains_key(pair)) {
                    out(key(pair), None);
                }
                true
            }
        };
        let read = self.told_read.changed(handover::key(READ_BEFORE, 0), handover::bytes(|w| w.bool(self.read_before)), out);
        shown && attempts && read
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
