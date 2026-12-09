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

pub const SEEN_LATE: &str = "Held when the recording first read it, at the branch's first hour or after an hour it did not read, and the game keeps no date for when a level was reached, so it was reached no later than this";
const UNPLACED_WHY: &str = "Some agency upgrades could not be placed on a country because no slot holds their agency's country at this hour";
const KEY_MISSING: &str = "The upgrade's key is not in the recorded lexicon";

pub static AGENCY_UPGRADES: Descriptor = Descriptor {
    name: "intelligence.agency-upgrades",
    version: 1,
    title: "Agency upgrade levels",
    shape: Shape::Table,
    key: "slot/branch/upgrade: the holder's canonical slot (the #slot of world.countries' TAG#slot rows, which give its name, colour and flag), then the game keys of the upgrade's branch and the upgrade, one row for every upgrade the agency holds at the hour, its level read from its first entry in the acquired list as the game reads it; slot/#ordinal for an entry whose identity the recorder refused",
    columns: &[
        ColumnSpec::new(COUNTRY, CellKind::Value, "The holder's canonical slot, matching the #slot suffix in world.countries").label("Country"),
        ColumnSpec::new(BRANCH, CellKind::Text, "The game's key of the upgrade's branch, as common/intelligence_agency_upgrades of the recorded mod stack names it; not recorded naming why when the recorder refused the upgrade's identity or its key is not in the recorded lexicon").label("Branch"),
        ColumnSpec::new(UPGRADE, CellKind::Text, "The game's key of the upgrade; not recorded as branch is").label("Upgrade"),
        ColumnSpec::new(LEVEL, CellKind::Value, "The level the agency holds of the upgrade, as recorded").label("Level"),
        ColumnSpec::new(REACHED, CellKind::Value, "The hour the agency was first read holding this level of the upgrade: exact when the hour before was read without it; partial, an upper bound, when it was already held at the branch's first hour or after an hour the recording did not read, as across a load that missed hours; carried across a load that missed none; not recorded as branch is").label("Reached"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, AgencyUpgradeLevels or LexicalTokens is not complete; an upgrade whose identity the recorder refused is shown with its level and not recorded naming why; upgrades whose country no slot holds are counted as not placed",
};

const LEVEL_FIELDS: [&str; 4] = ["level", "identity_status", "upgrade_token", "branch_token"];

pub static DATASET: Dataset = Dataset {
    descriptor: &AGENCY_UPGRADES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AgencyUpgradeLevels, columns: &LEVEL_FIELDS, keyed: false },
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identity {
    Keys { branch: Arc<str>, upgrade: Arc<str> },
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    identity: Identity,
    level: i32,
    reached: i32,
    upper_bound: bool,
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
    w.i64(i64::from(held.reached));
    w.bool(held.upper_bound);
}

fn held_of(r: &mut Reader<'_>) -> Result<Held, CodecError> {
    let identity = if r.bool()? { Identity::Keys { branch: r.str()?, upgrade: r.str()? } } else { Identity::Refused(r.str()?.to_string()) };
    let number = |n: i64| i32::try_from(n).map_err(|_| CodecError::BadNumber);
    Ok(Held { identity, level: number(r.i64()?)?, reached: number(r.i64()?)?, upper_bound: r.bool()? })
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

pub struct AgencyUpgrades {
    shown: Shown<(u32, u64)>,
    held: Kept<(u32, u64), Held>,
    lexicon: Lexicon,
    fields: [usize; 4],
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
            lexicon: Lexicon::default(),
            fields: LEVEL_FIELDS.map(|field| fold::column(TableId::AgencyUpgradeLevels, field)),
            read_before: false,
            told_read: Scalars::default(),
            refused: false,
            seen_holding: u64::MAX,
        }
    }

    fn identity(&self, levels: &In<'_>, tokens: &In<'_>, slot: u32) -> Identity {
        let [_, status, upgrade, branch] = self.fields;
        let status = levels.number(status, slot);
        if status != Some(AUTHENTICATED) {
            return Identity::Refused(format!("The recorder refused this upgrade's identity (agency upgrade identity status {})", status.map_or_else(|| "not recorded".to_owned(), |s| s.to_string())));
        }
        let spell = |column: usize| -> Result<Arc<str>, String> {
            let token = levels.number(column, slot).ok_or_else(|| KEY_MISSING.to_owned())?;
            let token = u32::try_from(token).map_err(|_| KEY_MISSING.to_owned())?;
            self.lexicon.spelling(tokens, token)?.filter(|text| !text.is_empty()).map(Arc::from).ok_or_else(|| KEY_MISSING.to_owned())
        };
        match (spell(branch), spell(upgrade)) {
            (Ok(branch), Ok(upgrade)) => Identity::Keys { branch, upgrade },
            (Err(why), _) | (_, Err(why)) => Identity::Refused(why),
        }
    }

    fn step(&mut self, hour: i32, levels: &In<'_>, tokens: &In<'_>) {
        let level_column = self.fields[0];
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
            let before = self.held.get(&at);
            if before.is_some_and(|held| held.identity == identity && held.level == level) {
                continue;
            }
            let upper_bound = !self.read_before;
            self.held.insert(at, Held { identity, level, reached: hour, upper_bound });
        }
        self.held.retain(|at, _| present.contains(at));
        self.read_before = true;
    }

    fn rebuild(&mut self, holders: &Holders) {
        let holding = holders.holding();
        let mut unplaced = 0u32;
        let mut kept = BTreeSet::new();
        for (&(country, identity), held) in self.held.iter() {
            let Some(slot) = holding.slots_of_id(country).find(|&slot| holding.held(slot)) else {
                unplaced = unplaced.saturating_add(1);
                continue;
            };
            let id = (country, identity);
            let row = match &held.identity {
                Identity::Keys { branch, upgrade } => format!("{slot}/{branch}/{upgrade}"),
                Identity::Refused(_) => format!("{slot}/#{}", identity & !REFUSED),
            };
            let (branch, upgrade, reached) = match &held.identity {
                Identity::Keys { branch, upgrade } => {
                    let text = |key: &str| Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason(KEY_MISSING)), TextValue::Known);
                    let hour = Fixed::integer(i128::from(held.reached));
                    let reached = if held.upper_bound { Value::partial(hour, reason(SEEN_LATE), Bound::Partial) } else { Value::known(hour) };
                    (text(branch), text(upgrade), reached)
                }
                Identity::Refused(why) => (TextValue::NotRecorded(reason(why)), TextValue::NotRecorded(reason(why)), Value::NotRecorded(reason(why))),
            };
            let cells = vec![
                Cell::Value(Value::known(Fixed::integer(i128::from(slot)))),
                Cell::Text(branch),
                Cell::Text(upgrade),
                Cell::Value(Value::known(Fixed::integer(i128::from(held.level)))),
                Cell::Value(reached),
            ];
            self.shown.set(id, RowKey::new(row), cells);
            kept.insert(id);
        }
        let stale: Vec<(u32, u64)> = self.shown.ids().filter(|id| !kept.contains(id)).collect();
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

impl Fold for AgencyUpgrades {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let holding = holders.holding();
        let (levels, tokens) = (at.input(2), at.input(3));
        self.lexicon.hour(&tokens);
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!levels.complete()).then(|| format!("Agency upgrade levels are not known at this hour: {}", levels.refusal(TableId::AgencyUpgradeLevels))))
            .or_else(|| (!tokens.complete()).then(|| format!("The recorded lexicon is not known at this hour: {}", tokens.refusal(TableId::LexicalTokens))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let read = levels.whole || levels.moved || !levels.quiet() || tokens.whole || tokens.moved || !tokens.quiet() || !self.read_before;
        let mut changed = read || holding.version() != self.seen_holding || !holders.changed().is_empty() || holders.renamed() || self.refused;
        self.seen_holding = holding.version();
        if read {
            self.step(at.hour, &levels, &tokens);
        }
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
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.held.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(READ_BEFORE, 0), &handover::bytes(|w| w.bool(self.read_before)));
        self.shown.export(handover::SHOWN, out) && self.held.export(HELD, out, put_held)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, HELD, READ_BEFORE])?;
        self.shown.import(handover::SHOWN, records)?;
        self.held.import(HELD, records, held_of)?;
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
        read && shown && held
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
