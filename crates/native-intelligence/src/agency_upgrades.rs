use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::definitions::{LEXICON, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub const COUNTRY: &str = "country";
pub const BRANCH: &str = "branch";
pub const UPGRADE: &str = "upgrade";
pub const LEVEL: &str = "level";
pub const REACHED: &str = "reached";
pub const STARTED: &str = "started";

pub const SEEN_LATE: &str = "Held when the recording first read it, at the branch's first hour or after an hour it did not read, and the game keeps no date for when a level was reached, so it was reached no later than this";
pub const WORKED_LATE: &str = "Already under way when the recording first read it, at the branch's first hour or after an hour it did not read, and the game keeps no date for when an upgrade was started, so it was started no later than this";
pub const NOT_REACHED: &str = "The agency is working toward this level and has not reached it";
pub const NOT_WORKED: &str = "The agency holds this level; the hour work began is kept only while a level is worked toward";
const UNPLACED_WHY: &str = "Some agency upgrades could not be placed on a country because no slot holds their agency's country at this hour";
const KEY_MISSING: &str = "The upgrade's key is not in the recorded lexicon";

pub static AGENCY_UPGRADES: Descriptor = Descriptor {
    name: "intelligence.agency-upgrades",
    version: 2,
    title: "Agency upgrade levels",
    shape: Shape::Table,
    key: "slot/branch/upgrade/level: the holder's canonical slot (the #slot of world.countries' TAG#slot rows, which give its name, colour and flag), then the game keys of the upgrade's branch and the upgrade, then the level, one row for every level the agency holds of every upgrade at the hour, as the first entry of the upgrade in the acquired list reads it, and one for the level it is working toward; slot/#ordinal for an acquired entry whose identity the recorder refused",
    columns: &[
        ColumnSpec::new(COUNTRY, CellKind::Value, "The holder's canonical slot, matching the #slot suffix in world.countries").label("Country"),
        ColumnSpec::new(BRANCH, CellKind::Text, "The game's key of the upgrade's branch, as common/intelligence_agency_upgrades of the recorded mod stack names it; not recorded naming why when the recorder refused the upgrade's identity or its key is not in the recorded lexicon").label("Branch"),
        ColumnSpec::new(UPGRADE, CellKind::Text, "The game's key of the upgrade; not recorded as branch is").label("Upgrade"),
        ColumnSpec::new(LEVEL, CellKind::Value, "The level: one the agency holds, or the one it is working toward; for a refused identity, the level the agency holds, as recorded").label("Level"),
        ColumnSpec::new(REACHED, CellKind::Value, "The hour the agency was first read holding this level: exact when the hour before was read without it; partial, an upper bound, when it was already held at the branch's first hour or after an hour the recording did not read, as across a load that missed hours; carried across a load that missed none; not applicable for the level being worked toward; not recorded as branch is").label("Reached"),
        ColumnSpec::new(STARTED, CellKind::Value, "For the level the agency is working toward, the first hour of the unbroken run of hours in which it was read working toward this level of this upgrade: exact when the hour before was read without it; partial, an upper bound, when the work was already under way at the branch's first hour or after an hour the recording did not read; not applicable for a level held").label("Started"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, AgencyUpgradeLevels, IntelligenceAgencies or LexicalTokens is not complete; an upgrade whose identity the recorder refused is shown with its level and not recorded naming why; the level worked toward is absent in recordings made before the upgrade in progress was read and while its identity is refused; upgrades whose country no slot holds are counted as not placed",
};

const LEVEL_FIELDS: [&str; 4] = ["level", "identity_status", "upgrade_token", "branch_token"];
const WORK_FIELDS: [&str; 4] = ["upgrade_identity_status", "upgrade_token", "upgrade_branch_token", "upgrade_level"];

pub static DATASET: Dataset = Dataset {
    descriptor: &AGENCY_UPGRADES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AgencyUpgradeLevels, columns: &LEVEL_FIELDS, keyed: false },
        Input { table: TableId::IntelligenceAgencies, columns: &WORK_FIELDS, keyed: false },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(AgencyUpgrades::new(), facts, DATASET.inputs),
};

const AUTHENTICATED: i64 = 0;
const REFUSED: u64 = 1 << 63;
const HELD: u8 = handover::OWN;
const READ_BEFORE: u8 = handover::OWN + 1;
const WORK: u8 = handover::OWN + 2;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identity {
    Keys { branch: Arc<str>, upgrade: Arc<str> },
    Refused(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Since {
    hour: i32,
    upper_bound: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    identity: Identity,
    level: i32,
    reached: Vec<Since>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Work {
    branch: Arc<str>,
    upgrade: Arc<str>,
    level: i32,
    started: Since,
}

fn put_since(since: Since, w: &mut Writer) {
    w.i64(i64::from(since.hour));
    w.bool(since.upper_bound);
}

fn since_of(r: &mut Reader<'_>) -> Result<Since, CodecError> {
    Ok(Since { hour: number(r.i64()?)?, upper_bound: r.bool()? })
}

fn number(n: i64) -> Result<i32, CodecError> {
    i32::try_from(n).map_err(|_| CodecError::BadNumber)
}

fn put_held(held: &Held, w: &mut Writer) {
    match &held.identity {
        Identity::Keys { branch, upgrade } => {
            w.bool(true);
            w.str(branch);
            w.str(upgrade);
        }
        Identity::Refused(why) => {
            w.bool(false);
            w.str(why);
        }
    }
    w.i64(i64::from(held.level));
    w.list(&held.reached, |w, since| put_since(*since, w));
}

fn held_of(r: &mut Reader<'_>) -> Result<Held, CodecError> {
    let identity = if r.bool()? { Identity::Keys { branch: r.str()?, upgrade: r.str()? } } else { Identity::Refused(r.str()?.to_string()) };
    Ok(Held { identity, level: number(r.i64()?)?, reached: r.list(since_of)? })
}

fn put_work(work: &Work, w: &mut Writer) {
    w.str(&work.branch);
    w.str(&work.upgrade);
    w.i64(i64::from(work.level));
    put_since(work.started, w);
}

fn work_of(r: &mut Reader<'_>) -> Result<Work, CodecError> {
    Ok(Work { branch: r.str()?, upgrade: r.str()?, level: number(r.i64()?)?, started: since_of(r)? })
}

fn identity_key(branch: &str, upgrade: &str) -> u64 {
    let hash = branch.bytes().chain([0]).chain(upgrade.bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    hash & !REFUSED
}

fn columns() -> Vec<Column> {
    AGENCY_UPGRADES
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn hour_value(since: Since, late: &str) -> Value {
    let hour = Fixed::integer(i128::from(since.hour));
    if since.upper_bound { Value::partial(hour, reason(late), Bound::Partial) } else { Value::known(hour) }
}

fn key_text(key: &str) -> TextValue {
    Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason(KEY_MISSING)), TextValue::Known)
}

fn whole(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

type RowId = (u32, u64, i32);

pub struct AgencyUpgrades {
    shown: Shown<RowId>,
    held: Kept<(u32, u64), Held>,
    work: Kept<u32, Work>,
    lexicon: Lexicon,
    fields: [usize; 4],
    work_fields: [usize; 4],
    read_before: bool,
    told_read: Scalars,
    refused: bool,
    seen_holding: u64,
}

impl Default for AgencyUpgrades {
    fn default() -> Self {
        Self::new()
    }
}

impl AgencyUpgrades {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns()),
            held: Kept::new(),
            work: Kept::new(),
            lexicon: Lexicon::default(),
            fields: LEVEL_FIELDS.map(|field| fold::column(TableId::AgencyUpgradeLevels, field)),
            work_fields: WORK_FIELDS.map(|field| fold::column(TableId::IntelligenceAgencies, field)),
            read_before: false,
            told_read: Scalars::default(),
            refused: false,
            seen_holding: u64::MAX,
        }
    }

    fn spell(&self, at: &In<'_>, tokens: &In<'_>, column: usize, slot: u32) -> Result<Arc<str>, String> {
        let token = at.number(column, slot).ok_or_else(|| KEY_MISSING.to_owned())?;
        let token = u32::try_from(token).map_err(|_| KEY_MISSING.to_owned())?;
        self.lexicon.spelling(tokens, token)?.filter(|text| !text.is_empty()).map(Arc::from).ok_or_else(|| KEY_MISSING.to_owned())
    }

    fn identity(&self, levels: &In<'_>, tokens: &In<'_>, slot: u32) -> Identity {
        let [_, status, upgrade, branch] = self.fields;
        let status = levels.number(status, slot);
        if status != Some(AUTHENTICATED) {
            return Identity::Refused(format!("The recorder refused this upgrade's identity (agency upgrade identity status {})", status.map_or_else(|| "not recorded".to_owned(), |s| s.to_string())));
        }
        match (self.spell(levels, tokens, branch, slot), self.spell(levels, tokens, upgrade, slot)) {
            (Ok(branch), Ok(upgrade)) => Identity::Keys { branch, upgrade },
            (Err(why), _) | (_, Err(why)) => Identity::Refused(why),
        }
    }

    fn worked(&self, agencies: &In<'_>, tokens: &In<'_>, slot: u32) -> Option<(Arc<str>, Arc<str>, i32)> {
        let [status, upgrade, branch, level] = self.work_fields;
        if !agencies.recorded(status, slot) || agencies.number(status, slot) != Some(AUTHENTICATED) {
            return None;
        }
        let level = agencies.number(level, slot).and_then(|level| i32::try_from(level).ok())?;
        Some((self.spell(agencies, tokens, branch, slot).ok()?, self.spell(agencies, tokens, upgrade, slot).ok()?, level))
    }

    fn step(&mut self, hour: i32, levels: &In<'_>, tokens: &In<'_>) {
        let level_column = self.fields[0];
        let now = Since { hour, upper_bound: !self.read_before };
        let mut present = BTreeSet::new();
        let mut rows = levels.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        for (slot, key) in rows {
            let (country, ordinal) = ((key >> 32) as u32, key as u32);
            let identity = self.identity(levels, tokens, slot);
            let at = match &identity {
                Identity::Keys { branch, upgrade } => (country, identity_key(branch, upgrade)),
                Identity::Refused(_) => (country, REFUSED | u64::from(ordinal)),
            };
            if !present.insert(at) {
                continue;
            }
            let level = levels.number(level_column, slot).map_or(0, |level| level as i32);
            let keyed = matches!(identity, Identity::Keys { .. });
            let mut reached = match self.held.get(&at) {
                Some(held) if held.identity == identity && held.level == level => continue,
                Some(held) if held.identity == identity => held.reached.clone(),
                _ => Vec::new(),
            };
            let count = if keyed { usize::try_from(level).unwrap_or(0) } else { 0 };
            reached.truncate(count);
            reached.resize(count, now);
            self.held.insert(at, Held { identity, level, reached });
        }
        self.held.retain(|at, _| present.contains(at));
    }

    fn step_work(&mut self, hour: i32, agencies: &In<'_>, tokens: &In<'_>) {
        let now = Since { hour, upper_bound: !self.read_before };
        let mut present = BTreeSet::new();
        for (slot, key) in agencies.rows() {
            let country = key as u32;
            let Some((branch, upgrade, level)) = self.worked(agencies, tokens, slot) else { continue };
            present.insert(country);
            if self.work.get(&country).is_some_and(|work| work.branch == branch && work.upgrade == upgrade && work.level == level) {
                continue;
            }
            self.work.insert(country, Work { branch, upgrade, level, started: now });
        }
        self.work.retain(|country, _| present.contains(country));
    }

    fn rebuild(&mut self, holders: &Holders) {
        let holding = holders.holding();
        let slot_of = |country: u32| holding.slots_of_id(country).find(|&slot| holding.held(slot));
        let mut unplaced = 0u32;
        let mut kept = BTreeSet::new();
        let mut rows: Vec<(RowId, String, Vec<Cell>)> = Vec::new();
        for (&(country, identity), held) in self.held.iter() {
            let Some(slot) = slot_of(country) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            let country_cell = Cell::Value(whole(i64::from(slot)));
            match &held.identity {
                Identity::Keys { branch, upgrade } => {
                    for (level, since) in (1..).zip(&held.reached) {
                        let cells = vec![
                            country_cell.clone(),
                            Cell::Text(key_text(branch)),
                            Cell::Text(key_text(upgrade)),
                            Cell::Value(whole(i64::from(level))),
                            Cell::Value(hour_value(*since, SEEN_LATE)),
                            Cell::Value(Value::NotApplicable(reason(NOT_WORKED))),
                        ];
                        rows.push(((country, identity, level), format!("{slot}/{branch}/{upgrade}/{level}"), cells));
                    }
                }
                Identity::Refused(why) => {
                    let missing = || Value::NotRecorded(reason(why));
                    let cells = vec![
                        country_cell,
                        Cell::Text(TextValue::NotRecorded(reason(why))),
                        Cell::Text(TextValue::NotRecorded(reason(why))),
                        Cell::Value(whole(i64::from(held.level))),
                        Cell::Value(missing()),
                        Cell::Value(missing()),
                    ];
                    rows.push(((country, identity, 0), format!("{slot}/#{}", identity & !REFUSED), cells));
                }
            }
        }
        for (&country, work) in self.work.iter() {
            let Some(slot) = slot_of(country) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            let (branch, upgrade, level) = (&work.branch, &work.upgrade, work.level);
            let cells = vec![
                Cell::Value(whole(i64::from(slot))),
                Cell::Text(key_text(branch)),
                Cell::Text(key_text(upgrade)),
                Cell::Value(whole(i64::from(level))),
                Cell::Value(Value::NotApplicable(reason(NOT_REACHED))),
                Cell::Value(hour_value(work.started, WORKED_LATE)),
            ];
            rows.push(((country, identity_key(branch, upgrade), level), format!("{slot}/{branch}/{upgrade}/{level}"), cells));
        }
        for (id, row, cells) in rows {
            if kept.insert(id) {
                self.shown.set(id, RowKey::new(row), cells);
            }
        }
        let stale: Vec<RowId> = self.shown.ids().filter(|id| !kept.contains(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        self.shown.populate(Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced, breakdown: None });
    }

    fn refuse(&mut self, why: String) {
        self.read_before = false;
        if !self.refused {
            self.shown.clear();
            self.shown.populate(Population::default());
            self.shown.refuse(Some(Arc::from(why)));
            self.refused = true;
        }
    }
}

fn moved(at: &In<'_>) -> bool {
    at.whole || at.moved || !at.quiet()
}

impl Fold for AgencyUpgrades {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let holding = holders.holding();
        let (levels, agencies, tokens) = (at.input(2), at.input(3), at.input(4));
        self.lexicon.hour(&tokens);
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!levels.complete()).then(|| format!("Agency upgrade levels are not known at this hour: {}", levels.refusal(TableId::AgencyUpgradeLevels))))
            .or_else(|| (!agencies.complete()).then(|| format!("Intelligence agencies are not known at this hour: {}", agencies.refusal(TableId::IntelligenceAgencies))))
            .or_else(|| (!tokens.complete()).then(|| format!("The recorded lexicon is not known at this hour: {}", tokens.refusal(TableId::LexicalTokens))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let spelled = moved(&tokens) || !self.read_before;
        let (read_levels, read_work) = (spelled || moved(&levels), spelled || moved(&agencies));
        let mut changed = read_levels || read_work || holding.version() != self.seen_holding || !holders.changed().is_empty() || holders.renamed() || self.refused;
        self.seen_holding = holding.version();
        if read_levels {
            self.step(at.hour, &levels, &tokens);
        }
        if read_work {
            self.step_work(at.hour, &agencies, &tokens);
        }
        self.read_before = true;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            changed = true;
        }
        if changed {
            self.rebuild(holders);
        }
    }

    fn gap(&mut self, why: &str) {
        self.seen_holding = u64::MAX;
        self.lexicon.forget();
        self.refuse(why.to_owned());
    }

    fn joined(&mut self, missed: bool) {
        if missed {
            self.read_before = false;
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.held.settle();
        self.work.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.held.settle();
        self.work.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(READ_BEFORE, 0), &handover::bytes(|w| w.bool(self.read_before)));
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held) && self.work.export(WORK, out, put_work)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, READ_BEFORE, WORK])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
        self.work.import(WORK, records, work_of)?;
        let mut read = handover::of(records, READ_BEFORE);
        self.read_before = match (read.next(), read.next()) {
            (Some((0, bytes)), None) => handover::read("read-before flag", bytes, |r| r.bool())?,
            _ => return Err("the handed-over read-before flag is not one record".to_owned()),
        };
        self.refused = self.shown.shown().missing.is_some();
        self.told_read.import();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let read = self.told_read.changed(handover::key(READ_BEFORE, 0), handover::bytes(|w| w.bool(self.read_before)), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let held = self.held.changed(HELD, out, put_held);
        let work = self.work.changed(WORK, out, put_work);
        read && shown && held && work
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
